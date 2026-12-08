//! 証明書 `kasane.cert` の初版 (信頼の変換 3.2、段 3)。`ksn build --release` の信頼のビルドだけが作る。
//! 事実は検算器 `kverify` が KIR の文面を読み戻した `Module` だけから出す (SOUND-9。ここは前段の木・型を見ない)。
//! 保証ごとの強さ・範囲・状態は台帳 `spec/guarantees.toml` の `stage3` から作り、段より強くは書かない。
//! 出力は deterministic (時刻・絶対パス・環境を入れない)。確かめていないことは「未」「強制なし」と書く。

use std::collections::BTreeSet;
use std::fmt::Write;

use crate::kir::{Module, Origin};
use crate::kverify::{depth, lowered, term};

pub const FILE: &str = "kasane.cert";
const MAGIC: &str = "# kasane.cert";
const LEDGER: &str = include_str!("../../spec/guarantees.toml");

/// 規則の一覧 `spec/rules/` の正規の文面 (名前順。配布物に spec/ は無いのでビルドに埋める)。信頼の変換 3.4。
const RULE_FILES: &[(&str, &str)] = &[
    ("axioms.toml", include_str!("../../spec/rules/axioms.toml")),
    ("canon.toml", include_str!("../../spec/rules/canon.toml")),
    ("effects.toml", include_str!("../../spec/rules/effects.toml")),
    ("kverify.toml", include_str!("../../spec/rules/kverify.toml")),
    ("proof.toml", include_str!("../../spec/rules/proof.toml")),
    ("ruleset.toml", include_str!("../../spec/rules/ruleset.toml")),
];

/// 規則の一覧の正規の文面の hash (ファイル名と長さで区切って 1 本にする。1 字でも変われば変わる)。
pub fn rules_hash(files: &[(&str, &str)]) -> String {
    sha(&files.iter().map(|(n, t)| format!("{}\0{}\0{}\0", n, t.len(), t)).collect::<String>())
}

/// `ruleset` の文面: edition・規則の版の番号 (`ruleset.toml`)・葉の表の版 (実装)・規則の一覧の hash。
fn ruleset_of(files: &[(&str, &str)]) -> String {
    let idx: toml::Value = files.iter().find(|(n, _)| *n == "ruleset.toml").and_then(|(_, t)| toml::from_str(t).ok()).expect("spec/rules/ruleset.toml");
    let n = |k: &str| idx.get(k).and_then(|v| v.as_integer()).unwrap_or(-1);
    format!("edition={};rules={};effect_table={};rules_hash={}", n("edition"), n("rules_version"), crate::effects::EFFECT_TABLE_VERSION, rules_hash(files))
}

/// この ksn の規則の集合の識別子 (証明書の `ident.ruleset`)。
pub fn ruleset_id() -> String {
    ruleset_of(RULE_FILES)
}

/// 証明書を読む側の最初の照合: `ident.ruleset` がこの ksn のものと同じか。違えば別の規則の集合のもので、検算に進まず止める。
pub fn check_ruleset(cert: &str) -> Result<(), String> {
    let v: toml::Value = toml::from_str(cert).map_err(|e| format!("E9068: kasane.cert cannot be read: {}", e))?;
    let theirs = v.get("ident").and_then(|i| i.get("ruleset")).and_then(|r| r.as_str()).unwrap_or("");
    let ours = ruleset_id();
    if theirs == ours {
        return Ok(());
    }
    Err(format!("E9068: kasane.cert was made under a different ruleset (certificate: {}, this ksn: {}); rebuild it with `ksn build --release`", if theirs.is_empty() { "none" } else { theirs }, ours))
}

/// 証明書に載せる、ビルドの外の入力 (cli が集める)。
pub struct Ctx {
    pub entry: String,
    pub target: String,
    /// (名前, 版, package_hash)。根が先頭、依存が名前順。
    pub packages: Vec<(String, String, String)>,
    /// (パッケージ, モジュール)。`[unsafe] modules`。
    pub unsafe_modules: Vec<(String, String)>,
    /// (依存, 項目, 差分を見た元の面の hash)。根の `[trusted]` と枠の承認。
    pub trusted: Vec<(String, String, Option<String>)>,
    pub native_libs: Vec<String>,
    /// G14 の表の hash (Linux のネイティブだけ。`None` は強制なし)。
    pub confine: Option<String>,
    pub stdlib: String,
}

fn q(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

fn qs<S: AsRef<str>>(v: impl IntoIterator<Item = S>) -> String {
    format!("[{}]", v.into_iter().map(|s| q(s.as_ref())).collect::<Vec<_>>().join(", "))
}

pub fn sha(s: &str) -> String {
    use sha2::{Digest, Sha256};
    crate::parser::hex(&Sha256::digest(s.as_bytes()))
}

/// 検算器の入力から外した「実行系が枠を積まずに処理する呼び先」(`kir_term`・この出力で同じ表を使う)。
pub fn builtin(c: &str) -> bool {
    use crate::kir_lower::{PTR_CHECK_READ, PTR_CHECK_WRITE, PTR_PIN};
    crate::vm::bc::Rt::of(c).is_some() || [PTR_CHECK_READ, PTR_CHECK_WRITE, PTR_PIN].contains(&c)
}

/// 証明書の文面を作る。`text` は検算した KIR の文面 (呼び出し側が印字して読み戻した `m` の元)。
/// 検算器が拒む・下ろしきりでない・根の深さが出せない形は fail-closed で `Err` (理由の一覧)。
pub fn make(m: &Module, text: &str, c: &Ctx) -> Result<String, Vec<String>> {
    let mut bad: Vec<String> = crate::kir::verify_module(m).into_iter().map(|(f, e)| format!("verify {}: {}", f, e)).collect();
    bad.extend(lowered::mismatches(m, &builtin));
    let site: Vec<&str> = m.funcs.iter().filter(|f| f.key.starts_with("ksn.thr.site.")).map(|f| f.key.as_str()).collect();
    let roots: Vec<&str> = std::iter::once(c.entry.as_str()).chain(site.iter().copied()).collect();
    for (r, k) in lowered::roots(m, &roots, &builtin).into_iter().zip(&roots) {
        if let Err(w) = r {
            bad.extend(w.into_iter().map(|w| format!("lowered {}: {}", k, w)));
        }
    }
    if !bad.is_empty() {
        return Err(bad);
    }
    let ledger: toml::Value = toml::from_str(LEDGER).map_err(|e| vec![format!("ledger: {}", e)])?;
    let rows = ledger["guarantee"].as_array().cloned().unwrap_or_default();
    let get = |r: &toml::Value, k: &str| r.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();

    let judged = term::judge(m);
    let by_origin = |o: Origin| m.funcs.iter().filter(move |f| f.origin == o);
    let user = by_origin(Origin::User).count();
    let user_total = by_origin(Origin::User).filter(|f| judged.get(&f.key).is_some_and(|w| w.is_empty())).count();
    let all_total = m.funcs.iter().filter(|f| judged.get(&f.key).is_some_and(|w| w.is_empty())).count();
    let user_never = by_origin(Origin::User).filter(|f| !f.may_panic).count();
    let verified: BTreeSet<&str> = m.funcs.iter().filter(|f| f.link.is_none()).flat_map(|f| f.uses.iter().map(|s| s.as_str())).collect();
    let declared: BTreeSet<&str> = m.funcs.iter().filter(|f| f.link.is_some()).flat_map(|f| f.uses.iter().map(|s| s.as_str())).collect();
    let externs: Vec<(&str, &str)> = m.funcs.iter().filter_map(|f| f.link.as_deref().map(|l| (f.key.as_str(), l))).collect();
    let pure_user = by_origin(Origin::User).filter(|f| f.uses.iter().all(|u| u == "alloc")).count();
    let inst = by_origin(Origin::Stdlib).filter(|f| f.key.contains('<')).count();
    let dbound = depth::bounds(m, &roots, &builtin);
    let dstr = |b: &Result<usize, Vec<String>>| match b {
        Ok(d) => format!("depth {}", d),
        Err(w) => format!("unbounded {}", w.join(",")),
    };
    let entry_depth = dstr(&dbound[0]);
    let bounded = dbound.iter().filter(|b| b.is_ok()).count();
    let full: BTreeSet<&str> = c.trusted.iter().map(|t| t.0.as_str()).chain(c.unsafe_modules.iter().map(|u| u.0.as_str())).collect();

    // 保証ごとの、検算器の事実 (文字列の行)。台帳に無い事実は書かない。
    let fact = |id: &str| -> Vec<String> {
        match id {
            "G1" => vec![format!("KIR の型・SSA・支配の検査を通過 (関数 {})", m.funcs.len())],
            "G2" => vec![
                format!("検証した葉の和 (検算器が命令から集計) = {}", qs(verified.iter())),
                format!("申告の葉の和 (extern {} 本。検算なし) = {}", externs.len(), qs(declared.iter())),
                format!("[scope] の行 {} 本 (実行系ごとの強制の有無は G14)", m.scope.len()),
            ],
            "G4" => vec![format!("利用者の関数 {} のうち panics never は {} (範囲は宣言した関数だけ)", user, user_never)],
            "G6" => vec![format!("利用者の関数 {} のうち uses が alloc だけ以下のもの {}", user, pure_user)],
            "G8" => vec![format!("下ろしきり: 根 {} 本から届く未下ろし 0・印と本体の食い違い 0 (全体の未下ろしの印 {})", roots.len(), m.unlowered.len())],
            "G12" => vec![format!("上界のある根 {}/{}。入口 {}。バイト数 (s) は未", bounded, roots.len(), entry_depth)],
            "G13" => vec![format!("total と判定した関数: 利用者 {}/{}、全体 {}/{}", user_total, user, all_total, m.funcs.len())],
            "G14" => vec![match &c.confine {
                Some(h) => format!("強制の表の hash {}", h),
                None => "強制なし (対象が Linux のネイティブでない)".into(),
            }],
            _ => vec![],
        }
    };

    let mut o = String::new();
    let w = &mut o;
    let _ = writeln!(w, "{}: 機械が書く生成物。手で書き換えない (`ksn build --release` が作り直す)。", MAGIC);
    let _ = writeln!(w, "format = 1\ntrusted = true\n");
    let _ = writeln!(w, "[ident]");
    let _ = writeln!(w, "ksn = {}\nbuild_id = {}", q(crate::cli::VERSION), q(env!("KSN_BUILD_ID")));
    let _ = writeln!(w, "ruleset = {}", q(&ruleset_id()));
    let _ = writeln!(w, "stdlib = {}\ntarget = {}\nsysroot = \"未記録\"\n", q(&c.stdlib), q(&c.target));

    // 1a: 確かめていない性質と前提の要約を識別子の直後に置く。
    let unverified: Vec<String> = rows.iter().filter(|r| get(r, "strength").contains("未") || get(r, "status") != "済").map(|r| format!("{} {}", get(r, "id"), get(r, "status"))).collect();
    let _ = writeln!(w, "[summary]\nnot_done = {}", qs(unverified));
    let _ = writeln!(w, "full_power_packages = {}", qs(full.iter()));
    let _ = writeln!(w, "assumptions = {{ unsafe_module = {}, trusted_item = {}, extern = {}, native_lib = {}, generated_helper = {}, std_instance = {} }}\n", c.unsafe_modules.len(), c.trusted.len(), externs.len(), c.native_libs.len(), m.gen.len(), inst);

    let _ = writeln!(w, "[source]\nkir_hash = {}", q(&sha(text)));
    let _ = writeln!(w, "funcs = {{ user = {}, stdlib = {}, rt = {} }}", user, by_origin(Origin::Stdlib).count(), by_origin(Origin::Rt).count());
    for (n, v, h) in &c.packages {
        let _ = writeln!(w, "\n[[package]]\nname = {}\nversion = {}\nhash = {}", q(n), q(v), q(h));
    }

    for r in &rows {
        let id = get(r, "id");
        let mut strength = r["strength"].get("stage3").and_then(|v| v.as_str()).unwrap_or("未").to_string();
        if id == "G14" && c.confine.is_none() {
            strength = "未 (強制なし)".into();
        }
        let _ = writeln!(w, "\n[[property]]\nid = {}\nname = {}\nscope = {}\nstrength = {}\nstatus = {}", q(&id), q(&get(r, "name")), q(&get(r, "scope")), q(&strength), q(&get(r, "status")));
        let reason = get(r, "reason");
        if !reason.is_empty() {
            let _ = writeln!(w, "reason = {}", q(&reason));
        }
        let _ = writeln!(w, "facts = {}", qs(fact(&id)));
        let _ = writeln!(w, "not_guaranteed = {}", q(&get(r, "not_guaranteed")));
    }

    let mut asm = |kind: &str, name: String, detail: String| {
        let _ = writeln!(w, "\n[[assumption]]\nkind = {}\nname = {}\ndetail = {}", q(kind), q(&name), q(&detail));
    };
    for (p, md) in &c.unsafe_modules {
        asm("unsafe_module", format!("{} {}", p, md), "封じ込めの前提 (unsafe のモジュールの外の safe なコードは pub の API を通してだけ触れる)".into());
    }
    for (d, item, from) in &c.trusted {
        asm("trusted", format!("{} {}", d, item), from.as_ref().map_or("差分の記録なし".into(), |h| format!("差分を見た承認 (元の面の hash {})", h)));
    }
    for (k, l) in &externs {
        asm("extern", (*k).to_string(), format!("link {} (申告の葉。強制の範囲は G14)", l));
    }
    for l in &c.native_libs {
        asm("native_lib", l.clone(), "ホストのライブラリ (hash 未記録)".into());
    }
    asm("generated_helper", format!("{} 本", m.gen.len()), "下ろしが作る生成の補助の効果の注釈 (前段)".into());
    asm("std_instance_origin", format!("{} 本", inst), "総称の std のインスタンスの origin は照らせない".into());
    asm("exemption", "CONST_FN・STATIC_FN".into(), "名前による効果・panic の免除 (段 5 まで)".into());
    asm("exemption", "user のパッケージの帰属".into(), "KIR の user の関数のパッケージは前段の下ろしが決める (段 5 で照合)".into());
    asm("stdlib_axiom", "未整備".into(), "標準ライブラリの公理の表・証明書は段 5 (4.3)".into());
    asm("toolchain", "C ランタイム・LLVM・lld・glibc".into(), "版の記録は build_id に含まれるだけ。個別の版は未記録".into());

    for ((k, b), kind) in roots.iter().zip(&dbound).zip(std::iter::once("entry").chain(site.iter().map(|_| "spawn"))) {
        let _ = writeln!(w, "\n[[root]]\nkey = {}\nkind = {}\nlowered = \"ok\"\ndepth = {}\nstack_bytes = \"未\"", q(k), q(kind), q(&dstr(b)));
    }

    let _ = writeln!(w, "\n[not_verified]\nfixed = {}", qs([
        "停止のうち G13 の外 (may_diverge の停止・時間の上界)",
        "可用性 (101・102 の fail-stop は DoS を防がない)",
        "ヒープの量の静的な上界と G12 の外のスタックの上界",
        "検査のときに走る const の評価の上限 (E9066 の照合は通過済みだが評価の打ち切りは範囲外)",
        "下ろしの正しさ (適合試験と差分の網で担保。検算器は確かめない)",
        "再現 (--rebuild のバイト一致) と sysroot の固定 (証明書の hash の埋め込みと出どころの記録は済。G10 は一部)",
    ]));
    Ok(o)
}

/// 手書きの `kasane.cert` を消さないための印 (先頭の行)。
pub fn is_generated(s: &str) -> bool {
    s.starts_with(MAGIC)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(name: &str, f: impl Fn(&str) -> String) -> Vec<(&'static str, String)> {
        RULE_FILES.iter().map(|(n, t)| (*n, if *n == name { f(t) } else { t.to_string() })).collect()
    }

    fn id_of(v: &[(&'static str, String)]) -> String {
        ruleset_of(&v.iter().map(|(n, t)| (*n, t.as_str())).collect::<Vec<_>>())
    }

    #[test]
    fn ruleset_has_four_elements() {
        let r = ruleset_id();
        let k: Vec<&str> = r.split(';').map(|p| p.split('=').next().unwrap()).collect();
        assert_eq!(k, ["edition", "rules", "effect_table", "rules_hash"], "{}", r);
        assert!(r.contains(&format!("effect_table={}", crate::effects::EFFECT_TABLE_VERSION)), "{}", r);
        assert!(r.ends_with(&rules_hash(RULE_FILES)) && rules_hash(RULE_FILES).len() == 64, "{}", r);
    }

    #[test]
    fn effects_table_file_agrees_with_the_implementation() {
        let t = RULE_FILES.iter().find(|(n, _)| *n == "effects.toml").unwrap().1;
        let v: toml::Value = toml::from_str(t).unwrap();
        assert_eq!(v["version"].as_integer(), Some(crate::effects::EFFECT_TABLE_VERSION as i64));
    }

    #[test]
    fn changing_one_char_of_any_rule_file_changes_the_ruleset() {
        let base = ruleset_id();
        for (n, _) in RULE_FILES {
            assert_ne!(id_of(&with(n, |t| format!("{} ", t))), base, "{}", n);
            assert_ne!(id_of(&with(n, |t| t.replacen('e', "f", 1))), base, "{}", n);
        }
    }

    #[test]
    fn a_certificate_of_another_ruleset_is_refused_first() {
        let ok = format!("[ident]\nruleset = {}\n", q(&ruleset_id()));
        assert!(check_ruleset(&ok).is_ok());
        let other = format!("[ident]\nruleset = {}\n", q(&id_of(&with("proof.toml", |t| format!("{}#\n", t)))));
        let e = check_ruleset(&other).unwrap_err();
        assert!(e.starts_with("E9068") && e.contains("different ruleset"), "{}", e);
        assert!(check_ruleset("[ident]\nksn = \"x\"\n").unwrap_err().contains("none"));
        assert!(check_ruleset("not toml [").unwrap_err().starts_with("E9068"));
    }
}
