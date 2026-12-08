//! G8 (下ろしきり) の検算 (設計_信頼の変換.md 2.7・3.3)。入力は KIR の文面を読み戻した `Module` だけ (SOUND-9)。
//! 下ろせなかった関数は `Module::unlowered` (文面では `unlowered <鍵> <理由>` の行) に載る。ここでは
//! (1) 印と本体・呼び先の食い違い (印を消した/偽った文面) を挙げ、(2) 根ごとに、根から届く未下ろしの関数・本体のない呼び先を挙げる。
//! 根の結果が `Ok(())` なら、その根は下ろしきり (退避 0)。`Unsupported` の命令は KIR に無い (下ろせない形は関数ごと印になる)。

use std::collections::{HashMap, HashSet};

use crate::kir::{Module, Op};

fn targets(f: &crate::kir::Func) -> impl Iterator<Item = &str> {
    f.blocks.iter().flat_map(|b| &b.insts).filter_map(|i| match &i.op {
        Op::Call { callee, .. } | Op::FnPtr { callee } | Op::FnAddr { callee } => Some(callee.as_str()),
        _ => None,
    })
}

/// 印と本体・呼び先の食い違い。`builtin` は本体を持たない実行時の補助 (VM・ネイティブが与える鍵)。
/// 本体のある関数に未下ろしの印がある / 本体も印も組み込みでもない呼び先がある、の 2 つ。
pub fn mismatches(m: &Module, builtin: &dyn Fn(&str) -> bool) -> Vec<String> {
    let defs: HashSet<&str> = m.funcs.iter().map(|f| f.key.as_str()).collect();
    let marks: HashSet<&str> = m.unlowered.iter().map(|u| u.0.as_str()).collect();
    let mut out: Vec<String> = m.unlowered.iter().filter(|u| defs.contains(u.0.as_str())).map(|u| format!("both:{}", u.0)).collect();
    for f in &m.funcs {
        for t in targets(f) {
            if !defs.contains(t) && !marks.contains(t) && !builtin(t) {
                out.push(format!("missing:{} (from {})", t, f.key));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// 根ごとの下ろしきり。`Ok(())` は根から届く全部が本体を持つ (または組み込み)。`Err` は `unlowered:<鍵>`・`missing:<鍵>`・`both:<鍵>` (本体と印の両方。偽の印) の整列した一覧。
pub fn roots(m: &Module, roots: &[&str], builtin: &dyn Fn(&str) -> bool) -> Vec<Result<(), Vec<String>>> {
    let idx: HashMap<&str, &crate::kir::Func> = m.funcs.iter().map(|f| (f.key.as_str(), f)).collect();
    let marks: HashSet<&str> = m.unlowered.iter().map(|u| u.0.as_str()).collect();
    roots
        .iter()
        .map(|&r| {
            let (mut seen, mut todo, mut why): (HashSet<&str>, Vec<&str>, Vec<String>) = (HashSet::new(), vec![r], vec![]);
            while let Some(k) = todo.pop() {
                if !seen.insert(k) {
                    continue;
                }
                match idx.get(k) {
                    Some(f) => {
                        if marks.contains(k) {
                            why.push(format!("both:{}", k));
                        }
                        todo.extend(targets(f))
                    }
                    None if marks.contains(k) => why.push(format!("unlowered:{}", k)),
                    None if builtin(k) => {}
                    None => why.push(format!("missing:{}", k)),
                }
            }
            why.sort();
            if why.is_empty() { Ok(()) } else { Err(why) }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kir::{parse_module, print_module};

    const SRC: &str = "kir 1\nunlowered t.bad 引数の型が対象外\n\nfn t.ok key=t.ok uses=[] panics=never stack=- ret=u64\nb0(%0: u64):\n  ret %0\nend t.ok\n\nfn t.root key=t.root uses=[] panics=never stack=- ret=u64\nb0(%0: u64):\n  %1: u64 = call t.bad(%0)\n  ret %1\nend t.root\n";

    fn no(_: &str) -> bool {
        false
    }

    #[test]
    fn marks_round_trip_and_are_counted() {
        let m = parse_module(SRC).unwrap();
        assert_eq!(m.unlowered, vec![("t.bad".to_string(), "引数の型が対象外".to_string())]);
        assert_eq!(parse_module(&print_module(&m)).unwrap(), m);
        assert!(mismatches(&m, &no).is_empty());
        assert_eq!(roots(&m, &["t.ok", "t.root", "t.bad"], &no), vec![Ok(()), Err(vec!["unlowered:t.bad".into()]), Err(vec!["unlowered:t.bad".into()])]);
    }

    #[test]
    fn a_removed_mark_is_a_mismatch_and_a_false_mark_is_too() {
        let removed = parse_module(&SRC.replace("unlowered t.bad 引数の型が対象外\n", "")).unwrap();
        assert_eq!(mismatches(&removed, &no), vec!["missing:t.bad (from t.root)".to_string()]);
        assert_eq!(roots(&removed, &["t.root"], &no), vec![Err(vec!["missing:t.bad".to_string()])]);
        let fake = parse_module(&SRC.replace("unlowered t.bad", "unlowered t.ok")).unwrap();
        assert!(mismatches(&fake, &no).contains(&"both:t.ok".to_string()));
        assert_eq!(roots(&fake, &["t.ok"], &no), vec![Err(vec!["both:t.ok".to_string()])]);
    }

    #[test]
    fn malformed_marks_are_refused() {
        assert!(parse_module("kir 1\nunlowered t.b\n").is_err());
        assert!(parse_module("kir 1\nunlowered t.b x\nunlowered t.a y\n").is_err());
        assert!(parse_module("kir 1\nunlowered t.a x\nunlowered t.a y\n").is_err());
    }
}
