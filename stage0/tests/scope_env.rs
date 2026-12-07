//! 段 2 の直後の R4 (docs/plan/実装計画.d/stage2-steps.md の 3 章、設計_エフェクトの細分化.md 4.3):
//! 根の kasane.toml の `[scope]` の env.vars を実行時に照合する。照合は std.env.var の Kasane の本体 1 つで、範囲の外の
//! 名前は (変数があっても) None、`{ prefix = "…" }` は前置きで通す。VM (`ksn run`) と LLVM の debug のネイティブで同じ出力。

mod common;

use common::*;
use std::fs;

const SRC: &str = r#"fn t.show(name: &str) -> () uses [alloc, env.vars, io.console.out] panics never
    let mut s = std.string.String.new()
    core.mem.drop(s.push_str(name))
    match std.env.var(name) {
        Some(v) => {
            core.mem.drop(s.push_str("="))
            core.mem.drop(s.push_str(v))
        }
        None => core.mem.drop(s.push_str(": none"))
    }
    core.mem.drop(std.io.print_line(s.as_str()))
end t.show

fn t.main() -> () uses [alloc, env.vars, io.console.out] panics never
    t.show("KSNR4_EXACT")
    t.show("KSNR4_EXACTX")
    t.show("KSNR4_OUT")
    t.show("MYAPP_A")
    t.show("MYAPP_")
    t.show("MYAPP")
    t.show("KSNC_ROOT")
    t.show("KSN_R4_PREFIXED")
end t.main
"#;

const ENV: &[(&str, &str)] = &[
    ("KSNR4_EXACT", "1"),
    ("KSNR4_EXACTX", "2"),
    ("KSNR4_OUT", "3"),
    ("MYAPP_A", "4"),
    ("MYAPP_", "5"),
    ("MYAPP", "6"),
    ("KSNC_ROOT", "/r"),
    ("KSN_R4_PREFIXED", "/s"),
];

fn pkg(name: &str, scope: Option<&str>) -> Tmp {
    let t = Tmp::new(name, SRC);
    if let Some(sc) = scope {
        let allow = "[allow]\nt = [\"io.console.out\", \"env.vars\"]\n\n[scope]\n\"env.vars\" = ";
        fs::write(t.0.join("kasane.toml"), TOML.replacen("[dependencies]", &format!("{}{}\n\n[dependencies]", allow, sc), 1)).unwrap();
        accept_root_scope(&t.0);
    }
    t
}

fn vm(t: &Tmp) -> String {
    let o = run_with_env(&["run"], &t.0, ENV);
    let err = text(&o.stderr);
    assert!(o.status.code() == Some(0) && !err.contains("vm engine skipped"), "VM で動かなかった: {}{}", text(&o.stdout), err);
    text(&o.stdout)
}

fn native(t: &Tmp) -> String {
    let cache = scratch::Scratch::at(format!("ksn_cache_envscope_{}", std::process::id()));
    let o = std::process::Command::new(exe()).arg("build").current_dir(&t.0).env("KSN_CACHE_DIR", &cache).output().unwrap();
    let log = text(&o.stdout) + &text(&o.stderr);
    let _ = fs::remove_dir_all(&cache);
    let p = t.0.join("target").join("debug").join("t");
    assert!(artifact_is_native(&p), "ネイティブが作れなかった (退避は許さない): {}", log);
    let mut c = std::process::Command::new(&p);
    c.current_dir(&t.0);
    for (k, v) in ENV {
        c.env(k, v);
    }
    let o = c.output().unwrap();
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    text(&o.stdout)
}

/// 名前は完全一致、`{ prefix = "MYAPP_" }` は前置きで通し、範囲の外は変数があっても None。
/// selfhost/driver の読む名前 (KSNC_ROOT と前置き KSN_ の KSN_STDLIB など) も範囲に書けば読める
/// (KSN_STDLIB そのものは ksn の標準ライブラリの置き場を変えるので、試験では同じ前置きの別の名前で見る)。
#[test]
fn env_scope_confines_var_by_name_and_prefix() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let t = pkg("envscope", Some("[\"KSNR4_EXACT\", { prefix = \"MYAPP_\" }, \"KSNC_ROOT\", { prefix = \"KSN_\" }]"));
    let out = vm(&t);
    assert_eq!(
        out,
        "KSNR4_EXACT=1\nKSNR4_EXACTX: none\nKSNR4_OUT: none\nMYAPP_A=4\nMYAPP_=5\nMYAPP: none\nKSNC_ROOT=/r\nKSN_R4_PREFIXED=/s\n"
    );
    assert_eq!(native(&t), out, "VM とネイティブの出力が違う");
}

/// `"env.vars" = []` は何も読ませない。範囲を書かなければ今までどおり。範囲を書いたパッケージは木走査で照合なしに走らない。
#[test]
fn env_scope_empty_denies_all_and_no_scope_is_unchanged() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let t = pkg("envscope_none", None);
    assert_eq!(vm(&t), "KSNR4_EXACT=1\nKSNR4_EXACTX=2\nKSNR4_OUT=3\nMYAPP_A=4\nMYAPP_=5\nMYAPP=6\nKSNC_ROOT=/r\nKSN_R4_PREFIXED=/s\n");
    let t = pkg("envscope_empty", Some("[]"));
    assert!(vm(&t).lines().all(|l| l.ends_with(": none")), "範囲が空なのに読めた");
    let o = run_with_env(&["run", "--engine=tree"], &t.0, ENV);
    let log = text(&o.stdout) + &text(&o.stderr);
    assert_ne!(o.status.code(), Some(0), "{}", log);
    assert!(log.contains("do not enforce the [scope]"), "{}", log);
}
