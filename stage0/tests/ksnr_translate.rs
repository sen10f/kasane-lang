//! `.ksnr` → 生の正規形の写しの核 (`ksnr.rs`) の通し試験。写した結果を既存の `ksn fix` (接尾辞・uses・panics を埋める) と
//! `ksn fmt` に通し、`ksn check`・`ksn run` が通ることを見る。写しの規則ごとの単体試験は `src/ksnr/tests.rs`。

#![allow(dead_code, unused_imports)]

mod common;

use common::*;
use std::fs;
use std::path::Path;

fn translate(file: &str, module: &str) -> (bool, String, String) {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/ksnr").join(file);
    let o = run(&["ksnr-translate", p.to_str().unwrap(), module], Path::new(env!("CARGO_MANIFEST_DIR")));
    (o.status.success(), text(&o.stdout), text(&o.stderr))
}

#[test]
fn basic_translates_checks_and_runs() {
    let (ok, raw, err) = translate("basic.ksnr", "t");
    assert!(ok, "{}", err);
    let t = Tmp::new_raw("ksnr_basic", &raw);
    let fix = run(&["fix"], &t.0);
    assert_eq!(fix.status.code(), Some(0), "{}{}", text(&fix.stdout), text(&fix.stderr));
    let chk = run(&["check"], &t.0);
    assert_eq!(chk.status.code(), Some(0), "{}{}\n--- fixed:\n{}", text(&chk.stdout), text(&chk.stderr), fs::read_to_string(t.0.join("src/t.ksnl")).unwrap());
    let r = run(&["run"], &t.0);
    assert_eq!(r.status.code(), Some(0), "{}{}", text(&r.stdout), text(&r.stderr));
    // 写した結果は fmt の不動点 (`ksn fix` が整える)。
    assert_eq!(run(&["fmt", "--check"], &t.0).status.code(), Some(0));
}

#[test]
fn semantic_choice_stops_at_ksnr_position() {
    let dir = std::env::temp_dir().join(format!("ksnr_sem_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let f = dir.join("max.ksnr");
    fs::write(&f, "pub fn f(a: u32) -> u32 {\n    a << 3\n}\n").unwrap();
    let o = run(&["ksnr-translate", f.to_str().unwrap(), "t"], &dir);
    assert_eq!(o.status.code(), Some(1));
    let e = text(&o.stderr);
    assert!(e.contains("max.ksnr:2:5: E0072"), "{}", e);
    assert!(e.contains("wrapping_shl"), "{}", e);
    let _ = fs::remove_dir_all(&dir);
}
