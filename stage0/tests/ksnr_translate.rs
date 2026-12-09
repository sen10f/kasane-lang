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
    assert_eq!(chk.status.code(), Some(0), "{}{}\n--- fixed:\n{}", text(&chk.stdout), text(&chk.stderr), fs::read_to_string(t.0.join("src/t.ksn")).unwrap());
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
    // 複合代入のシフト `<<=` は Kasane に無い (シフト演算子は `core::num::Wrapping<T>` だけ。決定 29)。
    fs::write(&f, "pub fn f(mut a: u32) -> u32 {\n    a <<= 3;\n    a\n}\n").unwrap();
    let o = run(&["ksnr-translate", f.to_str().unwrap(), "t"], &dir);
    assert_eq!(o.status.code(), Some(1));
    let e = text(&o.stderr);
    assert!(e.contains("max.ksnr:2:5: E0072"), "{}", e);
    assert!(e.contains("x = x << n"), "{}", e);
    let _ = fs::remove_dir_all(&dir);
}

/// `Wrapping<T>` の `<<` `>>` と `+` は .ksnr からそのまま写る (素の整数のシフトの誤りは検査が E2092 で出す)。
#[test]
fn wrapping_shift_and_add_translate_as_operators() {
    let dir = std::env::temp_dir().join(format!("ksnr_wrap_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let f = dir.join("w.ksnr");
    fs::write(&f, "pub fn f(a: u32) -> u32 {\n    ((core::num::Wrapping::new(a) << 3u32) + core::num::Wrapping::new(1u32)).get()\n}\n").unwrap();
    let o = run(&["ksnr-translate", f.to_str().unwrap(), "t"], &dir);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let out = text(&o.stdout);
    assert!(out.contains("core.num.Wrapping.new(a) << 3u32") && out.contains("core.num.Wrapping.new(1u32)"), "{}", out);
    let _ = fs::remove_dir_all(&dir);
}

/// 生の正規形の診断の行を、`--map` の表で `.ksnr` の行へ戻せる (設計 6.2 のソースマップの 1 段目)。
#[test]
fn check_diagnostic_lines_map_back_to_ksnr() {
    let dir = std::env::temp_dir().join(format!("ksnr_map_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let f = dir.join("m.ksnr");
    // 未使用の束縛 (E1020) の行が `.ksnr` の fn の頭か束縛の行 (4〜5) に戻る。
    fs::write(&f, "pub fn main() {\n}\n\npub fn g() -> u32 {\n    let unused = 1u32;\n    let ok = 2u32;\n    ok\n}\n").unwrap();
    let o = run(&["ksnr-translate", f.to_str().unwrap(), "t", "--map"], &dir);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let map: Vec<usize> = text(&o.stderr).lines().filter_map(|l| l.strip_prefix("map ")).map(|l| l.split(' ').nth(1).unwrap().split(':').next().unwrap().parse().unwrap()).collect();
    let t = Tmp::new_raw("ksnr_map", &text(&o.stdout));
    let chk = run(&["check"], &t.0);
    let out = format!("{}{}", text(&chk.stdout), text(&chk.stderr));
    let mut seen = false;
    for l in out.lines().filter(|l| l.starts_with("src/t.ksn:")) {
        let raw_line: usize = l.split(':').nth(1).unwrap().parse().unwrap();
        let ksnr_line = map[raw_line - 1];
        assert!((1..=8).contains(&ksnr_line), "{} -> {}", l, ksnr_line);
        if l.contains("E1020") {
            assert!((4..=5).contains(&ksnr_line), "{}", l); // 診断の位置は fn の頭 (4) か束縛 (5)
            seen = true;
        }
    }
    assert!(seen, "E1020 が出ない:\n{}", out);
    let _ = fs::remove_dir_all(&dir);
}

/// 整数 1 つのタプル構造体は区別型に写る (改修計画 C1)。`new`・`get` は処理系が足すので書かない。
#[test]
fn integer_tuple_struct_translates_to_a_distinct_type() {
    let dir = std::env::temp_dir().join(format!("ksnr_distinct_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let f = dir.join("d.ksnr");
    fs::write(&f, "pub struct NodeId(usize);\n\npub fn later(a: NodeId, b: NodeId) -> bool {\n    a < b\n}\n").unwrap();
    let o = run(&["ksnr-translate", f.to_str().unwrap(), "t"], &dir);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let raw = text(&o.stdout);
    assert!(raw.starts_with("type t.NodeId = usize pub\n"), "{}", raw);
    let t = Tmp::new_raw("ksnr_distinct", &raw);
    assert_eq!(run(&["fix"], &t.0).status.code(), Some(0));
    let chk = run(&["check"], &t.0);
    assert_eq!(chk.status.code(), Some(0), "{}{}", text(&chk.stdout), text(&chk.stderr));
    let _ = fs::remove_dir_all(&dir);
}

/// `#[range(lo, hi)]` を付けた整数 1 つのタプル構造体は範囲型に写り、範囲のパターン `lo..=hi` はそのまま通る (段 6)。
/// 名前つきの欄・浮動小数・半開区間は E0070。
#[test]
fn range_attribute_translates_to_a_range_type() {
    let dir = std::env::temp_dir().join(format!("ksnr_range_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let f = dir.join("r.ksnr");
    fs::write(&f, "#[range(0, 100)]\npub struct Pct(u8);\n\npub fn grade(p: Pct) -> u8 {\n    match p {\n        0..=49 => 0u8,\n        50..=100 => 1u8,\n    }\n}\n").unwrap();
    let o = run(&["ksnr-translate", f.to_str().unwrap(), "t"], &dir);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let raw = text(&o.stdout);
    assert!(raw.starts_with("type t.Pct = u8 range 0..=100 pub\n"), "{}", raw);
    let t = Tmp::new_raw("ksnr_range", &raw);
    assert_eq!(run(&["fix"], &t.0).status.code(), Some(0));
    let chk = run(&["check"], &t.0);
    assert_eq!(chk.status.code(), Some(0), "{}{}", text(&chk.stdout), text(&chk.stderr));
    for (name, src) in [
        ("on_named", "#[range(0, 1)]\npub struct P {\n    x: u8,\n}\n"),
        ("float", "#[range(0, 1)]\npub struct P(f64);\n"),
        ("half_open", "pub fn f(n: u8) -> u8 {\n    match n {\n        0..10 => 0u8,\n        _ => 1u8,\n    }\n}\n"),
    ] {
        let g = dir.join(format!("{name}.ksnr"));
        fs::write(&g, src).unwrap();
        let o = run(&["ksnr-translate", g.to_str().unwrap(), "t"], &dir);
        assert!(text(&o.stderr).contains("E0070") || text(&o.stdout).contains("E0070"), "{name}: {}{}", text(&o.stdout), text(&o.stderr));
    }
    let _ = fs::remove_dir_all(&dir);
}
