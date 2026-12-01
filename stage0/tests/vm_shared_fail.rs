//! `ksn test` の VM: 全試験の共有のバイトコードが作れなかったとき、試験ごとに作り直して VM で走らせる。
//! そのとき試験ごとのバイトコードが確保した文字列リテラル・`static` を、試験の前の確保領域の巻き戻しで消さないこと。
//! 共有の失敗は隠しの切り替え `KSN_TEST_VM_SHARED_FAIL` で起こす (配布ビルドでは効かない):
//! `cargo test --release --features test-hooks --test vm_shared_fail` で回す。
#![cfg(feature = "test-hooks")]
#![allow(dead_code, unused_imports)]

mod common;

use common::*;
use std::fs;

const SRC: &str = "fn t.main() -> () uses [] panics never
    core.mem.drop(t.first(1u8))
end t.main

fn t.first(n: u8) -> u8 uses [] panics never
    n
end t.first

test t.first.test_a_literal_bytes
    let s = \"abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ\"
    core.check.eq(s.as_bytes().get(0usize), Some(&97u8))
    core.check.eq(s.as_bytes().get(60usize), Some(&89u8))
end t.first.test_a_literal_bytes

test t.first.test_b_literals_differ
    core.check.is_true(\"abcdefgh\" != \"stuvwxyz\")
end t.first.test_b_literals_differ

test t.first.test_c_prints
    std.io.print_line(\"literal-survives-the-arena-restore\")?
end t.first.test_c_prints
";

#[test]
fn per_test_bytecode_keeps_its_literals_after_a_shared_compile_failure() {
    let t = Tmp::new("vm_shared_fail", SRC);
    let o = run_with_env(&["test", "--engine=vm"], &t.0, &[("KSN_TEST_VM_SHARED_FAIL", "1")]);
    let (out, err) = (text(&o.stdout), text(&o.stderr));
    let _ = fs::remove_dir_all(&t.0);
    assert_eq!(o.status.code(), Some(0), "out: {}\nerr: {}", out, err);
    // 共有の失敗で全試験が木走査へ回る (`--engine=vm` なら失敗する) のではなく、試験ごとに VM で走る。
    assert!(!out.contains("vm engine skipped") && !err.contains("vm engine skipped"), "out: {}\nerr: {}", out, err);
    assert!(out.contains("3 passed; 0 failed"), "{}", out);
    assert!(out.contains("literal-survives-the-arena-restore\n"), "{}", out);
}
