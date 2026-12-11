//! 証明書 `kasane.cert` の初版 (段 3、設計_信頼の変換.md 3.2)。信頼のビルド (`ksn build --release`) だけが根に作り、
//! 欄は検算器 (kverify) が KIR の文面だけから出した事実と台帳 (spec/guarantees.toml) の stage3 の強さから作る。
//! 信頼しない組 (debug・`--untrusted-toolchain`) は作らず、前の生成物が残っていれば消す。同じ入力なら 2 回ビルドしてバイト一致する。

mod common;
use common::*;
use std::fs;
use std::path::Path;
use std::process::Command;

/// 関数の鎖 (再帰なし)。入口の深さの上界が出る。
const SRC: &str = "fn t.b(x: u64) -> u64 uses [] panics never\n    (core.num.Wrapping.new(t.c(x)) * core.num.Wrapping.new(2u64)).get()\nend t.b\n\nfn t.c(x: u64) -> u64 uses [] panics never\n    (core.num.Wrapping.new(x) + core.num.Wrapping.new(1u64)).get()\nend t.c\n\nfn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may\n    std.io.print_line(\"hi\")?\n    core.mem.drop(t.b(1u64))\n    Ok(())\nend t.main\n";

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
        // G2・G6 は、帰属が照合済みなら段 5 の列 (名前による免除は無い)。この試験の入力は [trusted] を持たない。
        let col = if matches!(p["id"].as_str(), Some("G2" | "G6")) { "stage5" } else { "stage3" };
        assert_eq!(p["strength"], g["strength"][col], "{}: 強さは台帳の {} を超えない", p["id"], col);
    }
    // 未の保証は未と書く (G10 は初版では未)。
    assert!(prop(&v, "G10")["strength"].as_str().unwrap().starts_with('未'));
}

/// static の場所の初期化 (`ksn.static.*`) も普通の関数として検算を受け、名前による免除は前提に載らず G2・G6 は段 5 の列のまま (w/s5c)。
#[test]
fn place_static_gets_no_name_exemption() {
    let src = "static t.A: (u64, u64) = t.mk()\n\nfn t.mk() -> (u64, u64) const uses [] panics never\n    (1u64, 2u64)\nend t.mk\n\nfn t.get() -> &'static (u64, u64) uses [] panics never\n    &t.A\nend t.get\n\nfn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never\n    std.io.print_line(\"hi\")?\n    core.mem.drop(t.get())\n    Ok(())\nend t.main\n";
    let t = Tmp::new("cert_static", src);
    let o = build(&t.0, &t.0.join("cache"), &["--release"]);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let v = parsed(&cert(&t.0).unwrap());
    assert!(!v["assumption"].as_array().unwrap().iter().any(|a| a["name"].as_str() == Some("STATIC_FN")));
    let ledger: toml::Value = toml::from_str(&fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../spec/guarantees.toml")).unwrap()).unwrap();
    let g2 = ledger["guarantee"].as_array().unwrap().iter().find(|g| g["id"].as_str() == Some("G2")).unwrap();
    assert_eq!(prop(&v, "G2")["strength"], g2["strength"]["stage5"]);
}

/// const 評価に頼る添字を持つ static の初期化 (`[1, 2][1]`) は、K12 の証明の免除を前提に載せ、G2・G6 は段 3 の列に下げる (w/s5c)。
#[test]
fn static_with_const_index_lists_the_k12_exemption() {
    let src = "static t.S: u32 = [1u32, 2u32][1usize]\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.S)\n    Ok(())\nend t.main\n";
    let t = Tmp::new("cert_static_k12", src);
    let o = build(&t.0, &t.0.join("cache"), &["--release"]);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let v = parsed(&cert(&t.0).unwrap());
    assert!(v["assumption"].as_array().unwrap().iter().any(|a| a["name"].as_str() == Some("STATIC_FN")));
    let ledger: toml::Value = toml::from_str(&fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../spec/guarantees.toml")).unwrap()).unwrap();
    let g2 = ledger["guarantee"].as_array().unwrap().iter().find(|g| g["id"].as_str() == Some("G2")).unwrap();
    assert_eq!(prop(&v, "G2")["strength"], g2["strength"]["stage3"]);
}

#[test]
fn assumptions_are_listed_by_name() {
    let (_t, c) = release("cert_assume");
    let v = parsed(&c);
    let kinds: Vec<&str> = v["assumption"].as_array().unwrap().iter().map(|a| a["kind"].as_str().unwrap()).collect();
    // [trusted] の依存が無ければ帰属は照合済み (総称のインスタンスの分だけ前提に残る)。STATIC_FN の免除は static を使うときだけ載る。
    for k in ["generated_helper", "std_instance_origin", "user_generic_instance_origin", "stdlib_axiom", "toolchain"] {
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

/// 根の `stack_bytes` と G4 の 102 の除外の行の数 (panics never の数, 外れる数)。
fn stack_facts(c: &str) -> (String, (u64, u64), Vec<String>) {
    let v = parsed(c);
    let root = v["root"][0]["stack_bytes"].as_str().unwrap().to_string();
    let g4 = facts(&v, "G4");
    let line = g4.iter().find(|f| f.contains("102 (G5) の除外")).unwrap_or_else(|| panic!("G4 の除外の行が無い: {:?}", g4));
    let n = |after: &str, before: &str| line.split(after).nth(1).unwrap().split(before).next().unwrap().trim().parse::<u64>().unwrap();
    (root, (n("利用者の関数 ", " のうち"), n("だけから届く ", " は")), facts(&v, "G12"))
}

#[test]
fn stack_bound_is_a_certificate_fact_and_lifts_the_102_exclusion_for_bounded_roots() {
    let (_t, c) = release("cert_stack_bounded");
    let (root, (never, free), g12) = stack_facts(&c);
    let s: u64 = root.strip_prefix("bytes ").unwrap_or_else(|| panic!("上界が示せるはず: {}", root)).parse().unwrap();
    assert!(s > 0 && s < 1 << 20, "{}", s);
    assert!(g12.iter().any(|f| f.contains("枠の表") && f.contains("sha256:")), "{:?}", g12);
    assert!(parsed(&c)["assumption"].as_array().unwrap().iter().any(|a| a["kind"].as_str() == Some("frame_table")));
    // 入口 1 本だけで上界が示せるので、panics never の関数 (t.b・t.c は入口から届く) はみな除外から外れる。
    assert!(never > 0 && free == never, "{} / {}", free, never);
}

#[test]
fn unbounded_roots_keep_the_102_exclusion() {
    // 再帰: 上界なし → 外れない (fail-closed)。
    let rec = "fn t.down(n: u64) -> u64 uses [] panics never stack 4096\n    if n == 0u64 {\n        return 0u64\n    }\n    let w20 = (core.num.Wrapping.new(n) - core.num.Wrapping.new(1u64)).get()\n    (core.num.Wrapping.new(t.down(w20)) + core.num.Wrapping.new(1u64)).get()\nend t.down\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.down(3u64))\n    Ok(())\nend t.main\n";
    // 間接呼び出し: 上界なし。
    let ind = "type t.Op pub\n    f: fn(i32) -> i32 uses [] panics never\nend t.Op\n\nfn t.add(x: i32) -> i32 uses [] panics never\n    (core.num.Wrapping.new(x) + core.num.Wrapping.new(7i32)).get()\nend t.add\n\nfn t.apply(o: t.Op, x: i32) -> i32 uses [] panics never\n    let f = o.f\n    f(x)\nend t.apply\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    let o = t.Op {\n        f: t.add\n    }\n    core.mem.drop(t.apply(o, 3i32))\n    Ok(())\nend t.main\n";
    for (name, src, why) in [("cert_stack_rec", rec, "recursion:"), ("cert_stack_ind", ind, "indirect:")] {
        let t = Tmp::new(name, src);
        let o = build(&t.0, &t.0.join("cache"), &["--release"]);
        assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
        let (root, (never, free), _) = stack_facts(&cert(&t.0).unwrap());
        assert!(root.starts_with("unbounded ") && root.contains(why), "{}: {}", name, root);
        assert!(never > 0 && free == 0, "{}: {} / {}", name, free, never);
    }
}

#[test]
fn functions_reached_from_a_spawn_root_keep_the_102_exclusion() {
    // spawn の根は深さの上限が実行時の値で示せない。t.shared は入口とスレッドの両方から、t.only は入口だけから届く。
    let src = "fn t.shared(x: u64) -> u64 uses [] panics never\n    (core.num.Wrapping.new(x) + core.num.Wrapping.new(1u64)).get()\nend t.shared\n\nfn t.only(x: u64) -> u64 uses [] panics never\n    (core.num.Wrapping.new(x) + core.num.Wrapping.new(2u64)).get()\nend t.only\n\nfn t.main() -> Result<(), std.io.Error> uses [alloc, thread] panics may\n    let spawned = std.thread.spawn(\n        std.alloc.SYSTEM,\n        fn() -> u64 capture [] {\n            t.shared(3u64)\n        },\n    )\n    let h = spawned\n    core.mem.drop(t.shared(1u64))\n    core.mem.drop(t.only(1u64))\n    core.mem.drop(h.join())\n    Ok(())\nend t.main\n";
    let t = Tmp::new("cert_stack_spawn", src);
    let o = build(&t.0, &t.0.join("cache"), &["--release"]);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let c = cert(&t.0).unwrap();
    let (root, (never, free), _) = stack_facts(&c);
    assert!(root.starts_with("bytes "), "{}", root);
    assert!(parsed(&c)["root"].as_array().unwrap().iter().any(|r| r["kind"].as_str() == Some("spawn") && r["stack_bytes"].as_str().is_some_and(|s| s.starts_with('未'))));
    assert!(free < never, "spawn から届く関数は外れない: {} / {}", free, never);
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

#[path = "common/first.rs"]
mod first;

fn facts(v: &toml::Value, id: &str) -> Vec<String> {
    prop(v, id)["facts"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_string()).collect()
}

#[test]
fn g1_g4_g7_g9_g14_carry_facts_from_the_verifier_and_the_build() {
    let (t, c) = release("cert_facts");
    let v = parsed(&c);
    // G1: 型・SSA・支配の通過のほかに、生のメモリ命令を持つ関数の数 (origin ごと) と全権の印のパッケージ数。
    let g1 = facts(&v, "G1");
    assert!(g1.len() >= 3 && g1[1].contains("mem.load") && g1[1].contains("利用者") && g1[2].contains("全権の印"), "{:?}", g1);
    // G4: panics may の利用者の関数に残る panic の点。算術の証明は検算器が確かめた `+` / `-` だけで、確かめた段は構文のままと書く (証明とは書かない)。
    let g4 = facts(&v, "G4");
    assert!(g4.iter().any(|f| f.contains("panic の点")) && g4.iter().any(|f| f.contains("検算器が確かめた分だけ")), "{:?}", g4);
    // G7: 受理の条件 fmt(s) == s の根のソース数と、D5 の uncertain の数 (この入力は 0)。
    let g7 = facts(&v, "G7");
    assert!(g7[0].contains("根の .ksn 1 本が fmt(s) == s"), "{:?}", g7);
    assert!(g7.iter().any(|f| f.contains("D5 の uncertain") && f.contains(": 0 ")), "{:?}", g7);
    assert!(prop(&v, "G7")["strength"].as_str().unwrap().starts_with("前段"), "強さは台帳のまま");
    // G9: lock の照合の結果。依存の無いパッケージは対象なしと書く。
    assert!(facts(&v, "G9")[0].contains("依存 0 本"), "{:?}", facts(&v, "G9"));
    // G14: confine の行を証明書へ移した。`.ksn-trust` の値と同じ (Linux のネイティブ)。`.ksn-trust` は残す (debug の理由の印と試験が読む)。
    let trust = fs::read_to_string(t.0.join("target/release/.ksn-trust")).unwrap();
    let g14 = prop(&v, "G14");
    let line = |k: &str| trust.lines().find_map(|l| l.strip_prefix(&format!("{} = ", k))).map(|x| x.trim_matches('"').to_string());
    assert_eq!(g14["confine"].as_str().map(String::from), line("confine"), "{}", trust);
    assert_eq!(g14["confine_abi"].as_integer().map(|n| n.to_string()), line("confine_abi"));
    assert_eq!(g14["confine_version"].as_integer().map(|n| n.to_string()), line("confine_version"));
}

#[test]
fn non_canonical_source_stops_the_trusted_build_and_leaves_no_certificate() {
    // 余分な空行 (fmt(s) != s)。検査の E0020 が先に止めるので、証明書は出ず、前の証明書も残さない。
    let t = Tmp::new_raw("cert_noncanon", &format!("{}\n", SRC));
    let o = build(&t.0, &t.0.join("cache"), &["--release"]);
    assert_ne!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    assert!(cert(&t.0).is_none());
}

const PL: &str = "fn pl.div(a: u32, b: u32) -> u32 uses [] panics may pub\n    a / b\nend pl.div\n\nfn pl.one() -> u32 uses [] panics never pub\n    1u32\nend pl.one\n";
const APP: &str = "fn app.main() -> Result<(), std.io.Error> uses [io.console.out] panics may\n    core.check.eq(pl.one(), 1u32)\n    core.mem.drop(pl.div(4u32, 2u32))\n    std.io.print_line(\"ok\")\nend app.main\n";

/// 根 `app` と path の依存 `pl`。`ksn update` で lock を書く。
fn with_dep(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ksn_cert2_{}_{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&dir);
    for (p, s) in [
        ("pl/kasane.toml", "[package]\nname = \"pl\"\nversion = \"0.1.0\"\nedition = 1\n\n[dependencies]\n"),
        ("pl/src/pl.ksn", PL),
        ("app/kasane.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"app.main\"\n\n[allow]\npl = []\n\n[dependencies]\npl = { path = \"../pl\" }\n"),
        ("app/kasane.lock", "version = 1\n"),
        ("app/src/app.ksn", APP),
    ] {
        fs::create_dir_all(dir.join(p).parent().unwrap()).unwrap();
        fs::write(dir.join(p), s).unwrap();
    }
    let run = |a: &[&str]| Command::new(exe()).args(a).current_dir(dir.join("app")).env("KSN_CACHE_DIR", dir.join("cache")).output().unwrap();
    let o = first::update(&run);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    dir
}

#[test]
fn lock_v4_carries_the_stage3_keys_and_the_certificate_reports_the_lock_check() {
    let dir = with_dep("lock");
    let app = dir.join("app");
    let lock = fs::read_to_string(app.join("kasane.lock")).unwrap();
    let v = parsed(&lock);
    // 最上位の ruleset は証明書の ident.ruleset と同じ。
    let ruleset = v["ruleset"].as_str().expect("ruleset");
    assert!(ruleset.starts_with("edition=") && ruleset.contains(";rules_hash="), "{}", ruleset);
    let pl = &v["package"][0];
    // panic_points: panics may の pub の関数だけ (a / b の溢れ・ゼロ割りの点)。
    assert!(pl["panic_points"]["pl.div"].as_integer().is_some_and(|n| n >= 1), "{}", lock);
    assert!(pl["panic_points"].get("pl.one").is_none(), "{}", lock);
    // api.kir: 総称でない pub の関数ごとの KIR の hash。
    let kirs: Vec<(&str, &str)> = pl["api"].as_array().unwrap().iter().filter_map(|a| Some((a["fqn"].as_str()?, a["kir"].as_str()?))).collect();
    assert!(kirs.len() == 2 && kirs.iter().all(|(_, h)| h.starts_with("sha256:") && h.len() == 71), "{}", lock);
    // props: 台帳の stage3 の強さ (全権の印の無い依存は G1・G2 もそのまま) と前提の一覧。
    assert!(pl["props"]["strength"]["G13"].as_str().is_some_and(|s| s.starts_with("検算")), "{}", lock);
    assert!(pl["props"]["assumptions"].as_array().is_some_and(|a| a.is_empty()), "{}", lock);
    // 正規形の不動点で、check も通る。省かれた段 3 の鍵 (古い版 4) も受ける。
    let ksn = |a: &[&str]| Command::new(exe()).args(a).current_dir(&app).env("KSN_CACHE_DIR", dir.join("cache")).output().unwrap();
    let o = ksn(&["check"]);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let o = ksn(&["fmt", "--check"]);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    // `ruleset` が無い lock (依存あり) も E9048 で止まり、省かれた段 3 のキー (panic_points・props・kir) は受ける。
    let no_ruleset: String = lock.lines().filter(|l| !l.starts_with("ruleset = ")).map(|l| format!("{}\n", l)).collect();
    fs::write(app.join("kasane.lock"), &no_ruleset).unwrap();
    let o = ksn(&["check"]);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert!(all.contains("E9048") && all.contains("ruleset missing"), "{}", all);
    let stripped: String = lock.lines().filter(|l| !l.starts_with("panic_points = ") && !l.starts_with("props = ") && !l.starts_with("kir = ")).map(|l| format!("{}\n", l)).collect();
    fs::write(app.join("kasane.lock"), &stripped).unwrap();
    let o = ksn(&["check"]);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    // `ksn lock --upgrade` は ruleset と段 3 のキーを埋め直し、承認は要らない。
    fs::write(app.join("kasane.lock"), &no_ruleset).unwrap();
    let o = ksn(&["lock", "--upgrade"]);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(fs::read_to_string(app.join("kasane.lock")).unwrap(), lock, "upgrade restores ruleset and stage 3 keys");
    let o = ksn(&["check"]);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    // 別の ruleset の lock は E9048 で止まり、`ksn lock --upgrade` に案内する。
    fs::write(app.join("kasane.lock"), lock.replace(ruleset, "edition=1;rules=0;effect_table=0;rules_hash=x")).unwrap();
    let o = ksn(&["check"]);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert!(all.contains("E9048") && all.contains("ruleset"), "{}", all);
    fs::write(app.join("kasane.lock"), &lock).unwrap();
    // 信頼のビルドの証明書の G9 は lock の照合の結果と ruleset の一致を書く。
    let o = ksn(&["build", "--release"]);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let c = parsed(&cert(&app).expect("cert"));
    let g9 = facts(&c, "G9");
    assert!(g9[0].contains("照合済み") && g9[0].contains("依存 1 本") && g9[0].contains("この ksn と一致"), "{:?}", g9);
    assert_eq!(c["ident"]["ruleset"].as_str(), Some(ruleset));
    let _ = fs::remove_dir_all(&dir);
}

/// const の評価 (kir_exec) が手数の上限に届くと、信頼のビルドも検査の E4024 で止まる。
/// 隠しの KSN_CONST_KIR_STEP_LIMIT で上限を下げて作る。
#[test]
fn const_cut_off_in_the_kir_executor_stops_the_trusted_build() {
    let src = "const t.L: i64 = t.sum(2000i64)\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.L)\n    Ok(())\nend t.main\n\nfn t.sum(n: i64) -> i64 const uses [] panics may\n    let mut s = 0i64\n    let mut i = 0i64\n    while i < n {\n        s = s + i\n        i = i + 1i64\n    }\n    s\nend t.sum\n";
    let t = Tmp::new("cert_constcut", src);
    let cache = t.0.join("cache");
    let go = |args: &[&str], limit: Option<&str>| {
        let mut c = Command::new(exe());
        c.args(args).current_dir(&t.0).env("KSN_CACHE_DIR", &cache).env("KSN_CHECK_CACHE", "0");
        if let Some(l) = limit {
            c.env("KSN_CONST_KIR_STEP_LIMIT", l);
        }
        c.output().unwrap()
    };
    // 既定の上限なら信頼のビルドは通り、証明書が出る。
    let ok = go(&["build", "--release"], None);
    assert_eq!(ok.status.code(), Some(0), "{}{}", text(&ok.stdout), text(&ok.stderr));
    assert!(cert(&t.0).is_some());
    // 打ち切られると検査の E4024 で止まる (証明書の出力まで進まない)。
    let o = go(&["build", "--release"], Some("100"));
    let err = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(1), "{}{}", text(&o.stdout), err);
    assert!(err.contains("E4024") && err.contains("evaluation steps"), "{}", err);
    assert!(!err.contains("E0020"), "{}", err);
}

/// D5 の uncertain (効果の決まらない呼び出し E4035) を根に持つ入力 (`clone` の受け手が組み込みの `Option` / `&String`。ネイティブに下ろせる) の
/// 信頼のビルドは止まらず、証明書の G7 の欄にその数 (1 以上) が載る。0 のままなら数え方 (cli.rs の ROOT_UNCERTAIN) が壊れている。
#[test]
fn g7_counts_root_functions_with_an_undetermined_call() {
    let src = "type t.P derive [Clone, Copy]\n    x: u32\nend t.P\n\nfn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics never\n    let mut s = std.string.String.new()\n    core.mem.drop(s.push_str(\"hello clone\"))\n    let mut owned: Option<std.string.String> = None\n    let f = fn(sl: &mut Option<std.string.String>) -> () capture [&s] {\n        *sl = Some(s.clone())\n    }\n    f(&mut owned)\n    if let Some(c) = owned {\n        std.io.print_line(c.as_str())?\n    }\n    Ok(())\nend t.main\n";
    let t = Tmp::new("cert_uncertain", src);
    let chk = text(&run(&["check"], &t.0).stdout);
    assert!(chk.contains("E4035"), "前提: この入力は E4035 を持つ: {}", chk);
    let o = build(&t.0, &t.0.join("cache"), &["--release"]);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let v = parsed(&cert(&t.0).expect("uncertain は証明書を止めない"));
    let g7 = facts(&v, "G7");
    let f = g7.iter().find(|f| f.contains("D5 の uncertain")).unwrap_or_else(|| panic!("{:?}", g7));
    let n: usize = f.split("根の関数: ").nth(1).and_then(|r| r.split(' ').next()).and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("{}", f));
    assert!(n >= 1, "{}", f);
}
