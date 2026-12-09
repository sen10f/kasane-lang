//! 入口の `heap M` (信頼の変換 2.4・G5): 入口から使う `alloc.raw.Buf` のヒープの合計 (生きている要求バイト) が M を超える確保は、
//! panic ではなく `Err(AllocError)` (値) になる。解放した分は戻る。省けば上限なし。数えるのはプロセス全体 (スレッドを跨ぐ)。
//! VM とネイティブ (debug / release) が同じ結果になる (木走査 `--engine=tree` は廃止予定で、`heap` は強制しない)。

mod common;
use common::*;
use std::process::Command;

fn src(header_tail: &str) -> String {
    format!(
        "fn t.make(cap: usize) -> Result<alloc.raw.Buf<u8, std.alloc.System>, alloc.alloc.AllocError> uses [alloc] panics never\n    alloc.raw.Buf.with_capacity(std.alloc.SYSTEM, cap)\nend t.make\n\n\
         fn t.report(label: &str, cap: usize) -> Result<(), std.io.Error> uses [alloc, io.console.out] panics never\n    match t.make(cap) {{\n        Ok(_) => std.io.print_line(label)?\n        Err(_) => std.io.print_line(\"alloc error\")?\n    }}\n    Ok(())\nend t.report\n\n\
         fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may{}\n    let a = match t.make(600_000usize) {{\n        Ok(b) => b\n        Err(_) => core.panic.panic(\"first\")\n    }}\n    t.report(\"second: ok\", 500_000usize)?\n    core.mem.drop(a)\n    t.report(\"after drop: ok\", 900_000usize)?\n    t.report(\"huge: ok\", 2_000_000usize)?\n    Ok(())\nend t.main\n",
        header_tail
    )
}

/// VM と、ネイティブ (debug / release。作れる環境だけ) で走らせて (終了コード, 標準出力, 標準エラー) を並べる。VM が先頭。
fn run_engines(name: &str, source: &str) -> Vec<(Option<i32>, String, String)> {
    let t = Tmp::new(name, source);
    let vm = run(&["run", "--engine=vm"], &t.0);
    let mut v = vec![(vm.status.code(), text(&vm.stdout), text(&vm.stderr))];
    if clang_available() && !cfg!(windows) {
        for release in [false, true] {
            let mut c = Command::new(exe());
            c.args(["build", "--backend", "llvm"]).current_dir(&t.0);
            if release {
                c.args(["--release", "--allow-bundle"]);
            }
            let o = c.output().unwrap();
            let out = text(&o.stdout) + &text(&o.stderr);
            assert_native_or_reasoned_skip(&out);
            let p = t.0.join("target").join(if release { "release" } else { "debug" }).join("t");
            let p = native_or_launcher(p, &out);
            let r = Command::new(&p).output().unwrap();
            v.push((r.status.code(), text(&r.stdout), text(&r.stderr)));
        }
    }
    v
}

#[test]
fn over_the_entry_heap_is_an_alloc_error_value_on_every_engine() {
    for got in run_engines("heap_over", &src(" heap 1000000")) {
        assert_eq!(got, (Some(0), "alloc error\nafter drop: ok\nalloc error\n".to_string(), String::new()));
    }
}

#[test]
fn without_heap_there_is_no_limit() {
    for got in run_engines("heap_none", &src("")) {
        assert_eq!(got, (Some(0), "second: ok\nafter drop: ok\nhuge: ok\n".to_string(), String::new()));
    }
}

/// 上限ちょうどまでは通る (合計が M 以下)。VM とネイティブは要求バイトで数えるので、境界が一致する。
#[test]
fn exactly_the_limit_is_allowed_and_one_more_byte_is_not() {
    let s = "fn t.make(cap: usize) -> Result<alloc.raw.Buf<u8, std.alloc.System>, alloc.alloc.AllocError> uses [alloc] panics never\n    alloc.raw.Buf.with_capacity(std.alloc.SYSTEM, cap)\nend t.make\n\n\
             fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may heap 4096\n    let a = match t.make(4096usize) {\n        Ok(b) => b\n        Err(_) => core.panic.panic(\"exact\")\n    }\n    let r = t.make(1usize)\n    std.io.print_line(match r {\n        Ok(_) => \"room\"\n        Err(_) => \"full\"\n    })?\n    core.mem.drop(a)\n    let b = match t.make(4097usize) {\n        Ok(_) => \"ok\"\n        Err(_) => \"over\"\n    }\n    std.io.print_line(b)?\n    Ok(())\nend t.main\n";
    for got in run_engines("heap_exact", s) {
        assert_eq!(got, (Some(0), "full\nover\n".to_string(), String::new()));
    }
}

/// `grow` (再確保) も数える: 広げる先が上限を超えるなら `Err(AllocError)` で、元のバッファは使えたまま。
#[test]
fn growing_a_buffer_past_the_limit_fails_and_keeps_the_old_one() {
    let s = "fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may heap 10000\n    let mut b = match alloc.raw.Buf.with_capacity::<u8, std.alloc.System>(std.alloc.SYSTEM, 1000usize) {\n        Ok(b) => b\n        Err(_) => core.panic.panic(\"first\")\n    }\n    let up = match b.grow(9000usize) {\n        Ok(_) => \"grown\"\n        Err(_) => \"grow failed\"\n    }\n    let over = match b.grow(20000usize) {\n        Ok(_) => \"grown\"\n        Err(_) => \"grow failed\"\n    }\n    std.io.print_line(up)?\n    std.io.print_line(over)?\n    core.check.eq(b.cap(), 9000usize)\n    Ok(())\nend t.main\n";
    for got in run_engines("heap_grow", s) {
        assert_eq!(got, (Some(0), "grown\ngrow failed\n".to_string(), String::new()));
    }
}

/// 数えるのはプロセス全体: 主スレッドが持っている分も、`spawn` したスレッドの確保から見える。
#[test]
fn the_count_is_process_wide_across_threads() {
    let s = "fn t.make(cap: usize) -> bool uses [alloc] panics never\n    match alloc.raw.Buf.with_capacity::<u8, std.alloc.System>(std.alloc.SYSTEM, cap) {\n        Ok(_) => true\n        Err(_) => false\n    }\nend t.make\n\n\
             fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, thread] panics may heap 1000000\n    let held = alloc.raw.Buf.with_capacity::<u8, std.alloc.System>(std.alloc.SYSTEM, 600000usize)\n    let spawned = std.thread.spawn(\n        std.alloc.SYSTEM,\n        fn() -> bool capture [] {\n            t.make(500000usize)\n        },\n    )\n    let h = match spawned {\n        Ok(handle) => handle\n        Err(_e) => core.panic.panic(\"spawn failed\")\n    }\n    let fit = h.join()\n    core.mem.drop(held)\n    match fit {\n        true => std.io.print_line(\"thread fit\")?\n        false => std.io.print_line(\"thread over\")?\n    }\n    Ok(())\nend t.main\n";
    for got in run_engines("heap_threads", s) {
        assert_eq!(got, (Some(0), "thread over\n".to_string(), String::new()));
    }
}

#[test]
fn heap_is_only_allowed_on_the_entry_and_must_be_positive() {
    let t = Tmp::new_raw("heap_diag", "fn t.helper() -> () uses [] panics never heap 100\nend t.helper\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    t.helper()\n    Ok(())\nend t.main\n");
    let o = run(&["check"], &t.0);
    assert!(text(&o.stdout).contains("E4014") || text(&o.stderr).contains("E4014"), "{}{}", text(&o.stdout), text(&o.stderr));
    let t = Tmp::new_raw("heap_zero", "fn t.main() -> Result<(), std.io.Error> uses [] panics never heap 0\n    Ok(())\nend t.main\n");
    let o = run(&["check"], &t.0);
    assert!(text(&o.stdout).contains("E4015") || text(&o.stderr).contains("E4015"), "{}{}", text(&o.stdout), text(&o.stderr));
}

#[test]
fn fmt_puts_heap_after_stack_and_depth() {
    let t = Tmp::new_raw(
        "heap_fmt",
        "fn t.main() -> Result<(), std.io.Error> uses [] panics never heap 4096 depth 5000 stack 4096\n    Ok(())\nend t.main\n",
    );
    run(&["fmt"], &t.0);
    let s = std::fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(s.contains("panics never stack 4096 depth 5000 heap 4096\n"), "{}", s);
    let t = Tmp::new_raw("heap_fmt2", "fn t.main() -> Result<(), std.io.Error> uses [] panics never heap 4096 stack 4096\n    Ok(())\nend t.main\n");
    run(&["fmt"], &t.0);
    let s = std::fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(s.contains("panics never stack 4096 heap 4096\n"), "{}", s);
}
