//! 標準ライブラリの公開関数 (総称でないもの) の KIR の hash の固定 (段 5 の 31)。利用者の lock の `api.kir` と同じ取り方
//! (`kverify::trust` の `stable_text`・`func_hash`) の hash を `spec/stdlib_kir.pins` に置き、標準ライブラリの KIR (標準ライブラリの
//! 文面か下ろしの変更) が変わったら、この試験が落ちて受け入れ (固定の更新) を要する。
//! 更新 (人が走らせる。変えた関数の一覧を読んでから):
//!   `cd stage0 && KSN_ACCEPT_STD_KIR=1 cargo test --release --test stdlib_kir_pins`
//! 一覧は `ksn kir --std-pins` が出す (`鍵<TAB>hash` の行、鍵の順)。

mod common;
use common::*;
use std::fs;
use std::path::Path;

const SRC: &str = "fn t.main() -> () uses [] panics never\n    ()\nend t.main\n";

#[test]
fn stdlib_public_kir_is_pinned() {
    let t = Tmp::new("std_kir_pins", SRC);
    let o = run(&["kir", "--std-pins"], &t.0);
    assert!(o.status.success(), "{}{}", text(&o.stdout), text(&o.stderr));
    let now = text(&o.stdout);
    assert!(now.lines().count() > 100, "固定の対象が少なすぎる: {} 行", now.lines().count());
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../spec/stdlib_kir.pins");
    if std::env::var("KSN_ACCEPT_STD_KIR").is_ok_and(|v| v == "1") {
        fs::write(&path, &now).unwrap();
        return;
    }
    let want = fs::read_to_string(&path).unwrap_or_default();
    if want == now {
        return;
    }
    let rows = |s: &str| -> std::collections::BTreeMap<String, String> { s.lines().filter_map(|l| l.split_once('\t')).map(|(k, h)| (k.to_string(), h.to_string())).collect() };
    let (w, n) = (rows(&want), rows(&now));
    let mut diff: Vec<String> = n.iter().filter(|(k, h)| w.get(*k) != Some(*h)).map(|(k, _)| format!("変更・追加 {}", k)).collect();
    diff.extend(w.keys().filter(|k| !n.contains_key(*k)).map(|k| format!("削除 {}", k)));
    panic!(
        "標準ライブラリの公開関数の KIR が固定 (spec/stdlib_kir.pins) と違う ({} 件)。意図した変更なら、一覧を読んで `cd stage0 && KSN_ACCEPT_STD_KIR=1 cargo test --release --test stdlib_kir_pins` で受け入れる:\n{}",
        diff.len(),
        diff.iter().take(40).cloned().collect::<Vec<_>>().join("\n")
    );
}
