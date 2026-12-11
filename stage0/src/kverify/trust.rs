//! `user <パッケージ>` の関数の帰属の照合 (信頼の変換 2.2 の 2、段 5)。
//! `[trusted]` の項目を持つパッケージ X は、信頼の表 (`Module::trust`) に「X だけを下ろしたときの総称でない関数の KIR の hash の一覧」を持つ。
//! 前段が `origin = user X` と付けた関数 (`Module::owners`) のうち総称でないものをこの一覧と照らし、一覧に無いものは trust = none の
//! `user` として扱う (誤りではなく格下げ。区域 0 と申告の扱いは受けない)。総称のインスタンスは hash で照らせないので前提に残る。

use std::collections::BTreeMap;

use crate::kir::{Module, Origin};

/// 関数の信頼の立場。`Trusted` と `Instance` だけが `[trusted]` の項目の持ち主の扱いを受けられる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// 総称でない関数が X の一覧に載っている。
    Trusted,
    /// 総称のインスタンス (hash で照らせない。前提 `user_generic_instance_origin`)。
    Instance,
    /// X の関数と名乗るが一覧に無い。trust = none として検算する。
    Demoted,
}

/// 関数の文面の、下ろす範囲で変わる添字を正す: 集合型の `agg#N` の N はモジュール全体の型表の番号、型つきの Ptr の区域 `ptr#N` の N は
/// プログラム全体で採番した区域の番号なので、どちらも (別々に) 関数の中の現れた順の番号に振り直す。一対一の改名なので、構造の違いは hash に残る。
pub fn stable_text(text: &str) -> String {
    let (mut out, mut seen) = (String::with_capacity(text.len()), [Vec::<&str>::new(), Vec::new()]);
    let mut rest = text;
    while let Some((i, w)) = [("agg#", 0usize), ("ptr#", 1)].iter().filter_map(|(t, w)| rest.find(t).map(|i| (i, *w))).min() {
        out.push_str(&rest[..i + 4]);
        rest = &rest[i + 4..];
        let n = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let id = &rest[..n];
        let k = seen[w].iter().position(|s| *s == id).unwrap_or_else(|| {
            seen[w].push(id);
            seen[w].len() - 1
        });
        out.push_str(&k.to_string());
        rest = &rest[n..];
    }
    out + rest
}

/// 関数の KIR の hash (sha256 の 16 進。lock の `api.kir` と信頼の表の一覧が同じ取り方)。
pub fn func_hash(f: &crate::kir::Func) -> String {
    crate::sha256::hex(stable_text(&crate::kir::print_func(f)).as_bytes())
}

/// 鍵が総称のインスタンスか (単相化の鍵は型引数を `<` で持つ)。
pub fn is_instance(key: &str) -> bool {
    key.contains('<')
}

/// 関数の鍵ごとの立場。`owners` に載る関数だけで、無いものは trust = none (載らない)。
pub fn standing(m: &Module) -> BTreeMap<&str, Standing> {
    let mut out = BTreeMap::new();
    for (k, p) in &m.owners {
        let (Some(f), Some((_, hs))) = (m.funcs.iter().find(|f| &f.key == k), m.trust.iter().find(|t| &t.0 == p)) else { continue };
        if f.origin != Origin::User {
            continue;
        }
        let s = if is_instance(k) {
            Standing::Instance
        } else if hs.binary_search(&func_hash(f)).is_ok() {
            Standing::Trusted
        } else {
            Standing::Demoted
        };
        out.insert(k.as_str(), s);
    }
    out
}

/// 表の形の検査 (照合の結果ではなく、表そのものの誤り)。誤りは (鍵, 理由)。
pub fn check(m: &Module) -> Vec<(String, String)> {
    let mut out = vec![];
    for (k, p) in &m.owners {
        match m.funcs.iter().find(|f| &f.key == k) {
            None => out.push((k.clone(), format!("{}: owner の関数が無い", k))),
            Some(f) if f.origin != Origin::User => out.push((k.clone(), format!("{}: owner を持てるのは origin=user の関数だけ", k))),
            Some(_) if !m.trust.iter().any(|t| &t.0 == p) => out.push((k.clone(), format!("{}: owner のパッケージ {} に信頼の表の行が無い", k, p))),
            Some(_) => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kir::{parse_module, print_module};

    /// `agg#N`・`ptr#N` は別々に、現れた順へ振り直す (番号の違う同じ形は同じ文面、形の違いは残る)。
    #[test]
    fn stable_text_renumbers_agg_and_ptr_separately() {
        let a = "%0: ptr#15 = f agg#7 ptr#3 ptr#15 agg#2";
        let b = "%0: ptr#20 = f agg#1 ptr#5 ptr#20 agg#9";
        assert_eq!(stable_text(a), "%0: ptr#0 = f agg#0 ptr#1 ptr#0 agg#1");
        assert_eq!(stable_text(a), stable_text(b));
        assert_ne!(stable_text(a), stable_text("%0: ptr#15 = f agg#7 ptr#15 ptr#3 agg#2"));
    }

    fn module(keys: &[(&str, &str)]) -> Module {
        let text = format!(
            "kir 2\n{}",
            keys.iter()
                .map(|(k, v)| format!("\nfn {k} key={k} uses=[] panics=never stack=- ret=i64\n  b0():\n    %0: i64 = const.i64 {v}\n    ret %0\nend {k}\n"))
                .collect::<String>()
        );
        parse_module(&text).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    #[test]
    fn standing_follows_the_hash_list() {
        let mut m = module(&[("d.a", "1"), ("d.b", "2"), ("d.g<i32>", "3"), ("r.main", "4")]);
        let ha = func_hash(m.funcs.iter().find(|f| f.key == "d.a").unwrap());
        m.trust = vec![("d".into(), vec![ha])];
        m.owners = vec![("d.a".into(), "d".into()), ("d.b".into(), "d".into()), ("d.g<i32>".into(), "d".into())];
        let s = standing(&m);
        assert_eq!(s["d.a"], Standing::Trusted);
        assert_eq!(s["d.b"], Standing::Demoted, "一覧に無い関数は格下げ");
        assert_eq!(s["d.g<i32>"], Standing::Instance);
        assert!(!s.contains_key("r.main"));
        assert!(check(&m).is_empty());
        let t = print_module(&m);
        assert!(t.contains("trust d ") && t.contains("owner d.a d\n"), "{}", t);
        assert_eq!(parse_module(&t).expect("往復"), m);
    }

    #[test]
    fn a_changed_body_is_demoted_and_bad_tables_are_errors() {
        let mut m = module(&[("d.a", "1")]);
        let h = func_hash(&m.funcs[0]);
        m.trust = vec![("d".into(), vec![h])];
        m.owners = vec![("d.a".into(), "d".into())];
        assert_eq!(standing(&m)["d.a"], Standing::Trusted);
        m.funcs = module(&[("d.a", "2")]).funcs;
        assert_eq!(standing(&m)["d.a"], Standing::Demoted, "本体が変われば一覧から外れる");
        m.owners.push(("d.zz".into(), "d".into()));
        assert!(check(&m).iter().any(|(_, e)| e.contains("関数が無い")));
        let mut m2 = module(&[("d.a", "1")]);
        m2.owners = vec![("d.a".into(), "e".into())];
        assert!(check(&m2).iter().any(|(_, e)| e.contains("信頼の表の行が無い")));
    }
}
