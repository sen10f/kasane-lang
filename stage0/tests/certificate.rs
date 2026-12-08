//! 証明書 `kasane.cert` の初版 (段 3、設計_信頼の変換.md 3.2)。信頼のビルド (`ksn build --release`) だけが根に作り、
//! 欄は検算器 (kverify) が KIR の文面だけから出した事実と台帳 (spec/guarantees.toml) の stage3 の強さから作る。
//! 信頼しない組 (debug・`--untrusted-toolchain`) は作らず、前の生成物が残っていれば消す。同じ入力なら 2 回ビルドしてバイト一致する。

mod common;
use common::*;
use std::fs;
use std::path::Path;
use std::process::Command;

/// 関数の鎖 (再帰なし)。入口の深さの上界が出る。
const SRC: &str = "fn t.c(x: u64) -> u64 uses [] panics never\n    x.wrapping_add(1u64)\nend t.c\n\n\
fn t.b(x: u64) -> u64 uses [] panics never\n    t.c(x).wrapping_mul(2u64)\nend t.b\n\n\
fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may\n    std.io.print_line(\"hi\")?\n    core.mem.drop(t.b(1u64))\n    Ok(())\nend t.main\n";

fn build(dir: &Path, cache: &Path, extra: &[&str]) -> std::process::Output {
    let mut c = Command::new(exe());
    c.arg("build").args(extra).current_dir(dir).env("KSN_CACHE_DIR", cache);
    for n in ["KSN_CLANG", "KSN_CLANG_ARGS", "KSN_CODEGEN", "KSN_LINKER", "KSN_SYSROOT", "KSN_WASM_LD", "KSN_THREAD_MAIN"] {
        c.env_remove(n);
    }
    c.output().expect("spawn ksn")
}

fn cert(dir: &Path) -> Option<String> {
    fs::read_to_string(dir.join("kasane.cert")).ok()
}

fn parsed(s: &str) -> toml::Value {
    toml::from_str(s).unwrap_or_else(|e| panic!("kasane.cert が TOML として読めない: {}\n{}", e, s))
}

fn release(name: &str) -> (Tmp, String) {
    let t = Tmp::new(name, SRC);
    let o = build(&t.0, &t.0.join("cache"), &["--release"]);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let c = cert(&t.0).expect("信頼のビルドは kasane.cert を作る");
    (t, c)
}

fn prop<'a>(v: &'a toml::Value, id: &str) -> &'a toml::Value {
    v["property"].as_array().unwrap().iter().find(|p| p["id"].as_str() == Some(id)).unwrap()
}

#[test]
fn release_build_issues_a_certificate_with_every_field() {
    let (_t, c) = release("cert_fields");
    assert!(c.starts_with("# kasane.cert"), "{}", c);
    let v = parsed(&c);
    assert_eq!(v["trusted"].as_bool(), Some(true));
    for k in ["ksn", "build_id", "ruleset", "stdlib", "target", "sysroot"] {
        assert!(v["ident"][k].as_str().is_some_and(|s| !s.is_empty()), "ident.{}", k);
    }
    // ruleset は 4 つの要素 (edition・規則の版の番号・葉の表の版・規則の一覧の hash。3.4)。ユニット試験 cert::tests が hash の動きと不一致の停止を見る。
    let keys: Vec<&str> = v["ident"]["ruleset"].as_str().unwrap().split(';').map(|p| p.split('=').next().unwrap()).collect();
    assert_eq!(keys, ["edition", "rules", "effect_table", "rules_hash"]);
    assert!(v["ident"]["ruleset"].as_str().unwrap().split("rules_hash=").nth(1).is_some_and(|h| h.len() == 64));
    // 要約 (確かめていない性質と前提) は識別子の直後 (1a)、性質より前に置く。
    let (i_ident, i_sum, i_src, i_prop) = (c.find("[ident]").unwrap(), c.find("[summary]").unwrap(), c.find("[source]").unwrap(), c.find("[[property]]").unwrap());
    assert!(i_ident < i_sum && i_sum < i_src && i_src < i_prop);
    assert!(v["summary"]["not_done"].as_array().is_some_and(|a| !a.is_empty()));
    assert_eq!(v["source"]["kir_hash"].as_str().map(str::len), Some(64));
    assert!(v["package"][0]["hash"].as_str().is_some_and(|h| h.starts_with("sha256:")));
    // 台帳の G1〜G14 が順にそろい、各行が強さ・状態・範囲・事実・保証しないことを持つ。
    let props = v["property"].as_array().unwrap();
    let ids: Vec<&str> = props.iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(ids, (1..=14).map(|i| format!("G{}", i)).collect::<Vec<_>>());
    for p in props {
        for k in ["name", "scope", "strength", "status", "not_guaranteed"] {
            assert!(p[k].as_str().is_some_and(|s| !s.is_empty()), "{} の {}", p["id"], k);
        }
        assert!(p["facts"].as_array().is_some());
    }
    assert!(v["not_verified"]["fixed"].as_array().is_some_and(|a| a.len() >= 5));
}

#[test]
fn certificate_never_claims_more_than_the_ledger() {
    let (_t, c) = release("cert_ledger");
    let v = parsed(&c);
    let ledger: toml::Value = toml::from_str(&fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../spec/guarantees.toml")).unwrap()).unwrap();
    for (p, g) in v["property"].as_array().unwrap().iter().zip(ledger["guarantee"].as_array().unwrap()) {
        assert_eq!(p["id"], g["id"]);
        assert_eq!(p["status"], g["status"], "{}: 状態は台帳のまま", p["id"]);
        // G14 は対象が Linux のネイティブでなければ「強制なし」に下げる。この試験はホスト (Linux) のビルド。
        assert_eq!(p["strength"], g["strength"]["stage3"], "{}: 強さは台帳の stage3 を超えない", p["id"]);
    }
    // 未の保証は未と書く (G10 は初版では未)。
    assert!(prop(&v, "G10")["strength"].as_str().unwrap().starts_with('未'));
}

#[test]
fn assumptions_are_listed_by_name() {
    let (_t, c) = release("cert_assume");
    let v = parsed(&c);
    let kinds: Vec<&str> = v["assumption"].as_array().unwrap().iter().map(|a| a["kind"].as_str().unwrap()).collect();
    for k in ["generated_helper", "std_instance_origin", "exemption", "stdlib_axiom", "toolchain"] {
        assert!(kinds.contains(&k), "前提 {} が載っていない: {:?}", k, kinds);
    }
    for a in v["assumption"].as_array().unwrap() {
        assert!(a["name"].as_str().is_some() && a["detail"].as_str().is_some_and(|d| !d.is_empty()));
    }
    assert_eq!(v["summary"]["assumptions"]["unsafe_module"].as_integer(), Some(0));
}

#[test]
fn certificate_facts_agree_with_the_verifier() {
    let (t, c) = release("cert_agree");
    let v = parsed(&c);
    // G12: 入口の深さ。隠しの計測 (KSN_DEPTH_STATS) と同じ検算器の部品なので同じ値。
    let o = run_with_env(&["check"], &t.0, &[("KSN_DEPTH_STATS", "1"), ("KSN_CHECK_CACHE", "0")]);
    let err = text(&o.stderr);
    let line = err.lines().find(|l| l.starts_with("DEPTH\t") && l.contains("\tentry\t")).expect("DEPTH の行");
    let d = line.rsplit('\t').next().unwrap();
    let root = &v["root"][0];
    assert_eq!(root["kind"].as_str(), Some("entry"));
    assert_eq!(root["depth"].as_str(), Some(format!("depth {}", d).as_str()), "{}", line);
    assert_eq!(root["lowered"].as_str(), Some("ok"));
    // G8: 下ろしきりの事実 (計測の LOWERED が ok の根)。
    let o = run_with_env(&["check"], &t.0, &[("KSN_LOWERED_STATS", "1"), ("KSN_CHECK_CACHE", "0")]);
    assert!(text(&o.stderr).lines().any(|l| l.starts_with("LOWERED\t") && l.ends_with("\tok")), "{}", text(&o.stderr));
    let f = |id: &str| prop(&v, id)["facts"][0].as_str().unwrap().to_string();
    assert!(f("G8").contains("未下ろし 0"), "{}", f("G8"));
    assert!(f("G2").contains("io.console.out"), "{}", f("G2"));
    assert!(f("G12").contains("上界のある根 1/1"), "{}", f("G12"));
}

#[test]
fn untrusted_builds_issue_no_certificate_and_drop_a_stale_one() {
    let t = Tmp::new("cert_untrusted", SRC);
    let cache = t.0.join("cache");
    assert_eq!(build(&t.0, &cache, &[]).status.code(), Some(0));
    assert!(cert(&t.0).is_none(), "debug は証明書を出さない");
    // 信頼のビルドで作った後の debug は、古い証明書を残さない。
    assert_eq!(build(&t.0, &cache, &["--release"]).status.code(), Some(0));
    assert!(cert(&t.0).is_some());
    assert_eq!(build(&t.0, &cache, &[]).status.code(), Some(0));
    assert!(cert(&t.0).is_none(), "古い証明書が残っている");
    // `--untrusted-toolchain` のリリースも出さない。
    let o = build(&t.0, &cache, &["--release", "--untrusted-toolchain"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert!(cert(&t.0).is_none());
    // 手書きの kasane.cert (生成の印が無い) は消さない。
    fs::write(t.0.join("kasane.cert"), "mine\n").unwrap();
    assert_eq!(build(&t.0, &cache, &[]).status.code(), Some(0));
    assert_eq!(cert(&t.0).as_deref(), Some("mine\n"));
}

#[test]
fn same_input_gives_byte_identical_certificate() {
    let (t, a) = release("cert_repro");
    // キャッシュの再利用 (同じ cache) でも、別の cache で作り直しても、同じ文面。
    assert_eq!(build(&t.0, &t.0.join("cache"), &["--release"]).status.code(), Some(0));
    assert_eq!(cert(&t.0).as_deref(), Some(a.as_str()), "cache hit");
    let o = build(&t.0, &t.0.join("cache2"), &["--release"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert_eq!(cert(&t.0).as_deref(), Some(a.as_str()), "別のキャッシュで作り直し");
}
