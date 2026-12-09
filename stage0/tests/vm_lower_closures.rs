//! 閉包の取り込みの KIR 下ろし: 木走査・VM・ネイティブが同じ出力になり、VM が木走査へ退避しないこと。
//!
//! - `capture [move g]` のロックのガード: 下ろさない (理由を出して木走査で走らせる。木走査はクロージャを捨ててもガードを外さない)。
//! - `capture [&r]` の `&String` の変数 (スタックに置かれた借用の変数の値を読んで渡す)。

#[allow(dead_code, unused_imports)]
mod common;

use common::{build_native_strict, run, text, Tmp};
use std::process::Command;

fn three_way(name: &str, src: &str) -> String {
    let t = Tmp::new(name, src);
    let tree = run(&["run", "--engine=tree"], &t.0);
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(!vm_err.contains("vm engine skipped"), "{}: VM が木走査へ退避した: {}", name, vm_err);
    assert_eq!(vm.status.code(), tree.status.code(), "{}: 終了コード", name);
    assert_eq!(text(&vm.stdout), text(&tree.stdout), "{}: VM と木走査の標準出力が違う", name);
    assert_eq!(vm_err, text(&tree.stderr), "{}: VM と木走査の標準エラーが違う", name);
    let (bt, exe, out) = build_native_strict(&format!("{}_native", name), src, true);
    let exe = exe.unwrap_or_else(|| panic!("{}: ネイティブの実行ファイルがない: {}", name, out));
    let nat = Command::new(&exe).current_dir(&bt.0).output().unwrap();
    assert_eq!(nat.status.code(), tree.status.code(), "{}: ネイティブの終了コード", name);
    assert_eq!(text(&nat.stdout), text(&tree.stdout), "{}: ネイティブと木走査の出力が違う", name);
    text(&tree.stdout)
}

/// ロックのガードを move で取り込むクロージャは下ろさない (木走査はクロージャを捨ててもガードを外さないので、外す時点を
/// 合わせられない)。既定の run は理由を出して木走査で走り、`build --release` は E9040 で止まる。
#[test]
fn guard_moved_into_closure_is_refused() {
    let src = include_str!("data/check_ok/lock_guard_closure_called_before_suspend.ksn");
    refused("vlc_guard_drop_c", src, "done\n", "ロックのガード g を move で取り込むクロージャ");
    refused("vlc_guard_body", GUARD_BODY, "in c\nafter drop g\nrelocked\nd unused\n", "ロックのガード");
    refused("vlc_guard_fn", GUARD_FN, "fn c\nfn c\nb locked\ndone\n", "ロックのガード g を move で取り込むクロージャ");
}

#[test]
fn shared_capture_of_string_ref() {
    let src = include_str!("data/check_ok/c4_closure_capture_shared_dead_before_mut_ok.ksn");
    three_way("vlc_str_ref", src);
    assert_eq!(three_way("vlc_str_ref_len", STR_REF), "ok\n");
}

/// FnOnce の本体の `drop(g)` で外れる (呼んだ後に取り直せる)。呼ばれない閉包のガードはスコープの終わりで外れる。
const GUARD_BODY: &str = r#"static t.S: std.sync.Mutex<u32> = std.sync.Mutex.new(0u32)

fn t.main() -> () uses [io.console.out, thread] panics never
    let g = t.S.lock()
    let c = fn() -> () capture [move g] {
        core.mem.drop(std.io.print_line("in c"))
        core.mem.drop(g)
        core.mem.drop(std.io.print_line("after drop g"))
    }
    c()
    let g2 = t.S.lock()
    core.mem.drop(std.io.print_line("relocked"))
    core.mem.drop(g2)
    let h = t.S.lock()
    let _ = fn() -> () capture [move h] {
        core.mem.drop(h)
    }
    core.mem.drop(std.io.print_line("d unused"))
end t.main
"#;

/// Fn の閉包は呼んでもガードを持ち続け、別名へ移した閉包の `drop` で外れる。
const GUARD_FN: &str = r#"static t.S: std.sync.Mutex<u32> = std.sync.Mutex.new(0u32)

fn t.main() -> () uses [alloc, io.console.out, state, suspend] panics may
    std.task.block_on(fn() -> () capture [] {
        let a = std.task.spawn_local(fn() -> () capture [] {
            t.w()
        })
        a.join_task()
        core.mem.drop(std.io.print_line("done"))
    })
end t.main

fn t.w() -> () uses [alloc, io.console.out, state, suspend] panics may
    let g = t.S.lock()
    let c = fn() -> () capture [move g] {
        core.mem.drop(std.io.print_line("fn c"))
    }
    c()
    c()
    let b = std.task.spawn_local(fn() -> () capture [] {
        let g2 = t.S.lock()
        core.mem.drop(std.io.print_line("b locked"))
        core.mem.drop(g2)
    })
    let d = c
    core.mem.drop(d)
    b.join_task()
end t.w
"#;

const STR_REF: &str = r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut s = std.string.String.new()
    core.mem.drop(s.push_str("abc"))
    let ra = &s
    let f = fn(_k: u32) -> usize capture [&ra] {
        ra.len()
    }
    core.check.eq(f(1u32), 3usize)
    std.io.print_line("ok")?
    Ok(())
end t.main
"#;

/// 下ろさない形。既定の run は理由を出して木走査へ退避し、`build --release` は E9040 で止まる。
fn refused(name: &str, src: &str, tree_out: &str, reason: &str) {
    let t = Tmp::new(name, src);
    let tree = run(&["run", "--engine=tree"], &t.0);
    assert_eq!((tree.status.code(), text(&tree.stdout).as_str()), (Some(0), tree_out), "{}: 木走査", name);
    let fb = run(&["run"], &t.0);
    let err = text(&fb.stderr);
    assert!(err.contains("vm engine skipped") && err.contains("falling back to the tree walker") && err.contains(reason), "{}: {}", name, err);
    assert_eq!(text(&fb.stdout), tree_out, "{}: 退避した木走査の出力", name);
    let b = Command::new(common::exe()).args(["build", "--release"]).current_dir(&t.0).output().unwrap();
    let out = text(&b.stdout) + &text(&b.stderr);
    assert!(!b.status.success() && out.contains("E9040") && out.contains(reason), "{}: {}", name, out);
}

/// ブロック・if・match の値になるクロージャ (取り込みなし) は関数の番地の値として下りる。木走査・VM・ネイティブが同じ出力になる。
/// 取り込みを持つクロージャは `alloc.closure.pack(f)?` を通して値にする (そうでない形は検査器が E4040 で拒む)。
#[test]
fn closure_as_block_if_match_value_lowers() {
    assert_eq!(three_way("vlc_block_val", BLOCK_VAL), "after block\nin c\n");
    assert_eq!(three_way("vlc_if_val", IF_VAL), "big\n");
    assert_eq!(three_way("vlc_match_val", MATCH_VAL), "m1\n");
}

/// `alloc.closure.pack(f)`: 環境 (`String` の move・スカラー・`&str`) をヒープに置いた型を消した関数値を、関数から返す・
/// 分岐で選ぶ・関数の項目と混ぜて呼ぶ。
#[test]
fn closure_pack_lowers_with_heap_env() {
    assert_eq!(three_way("vlc_pack", PACK), "ok\n");
}

/// 包んだ閉包は所有の値: 複製は明示の `alloc.closure.try_clone` で、複製は元とは別の環境を持つ (元を先に解放しても呼べる)。
#[test]
fn closure_pack_try_clone_owns_a_separate_env() {
    assert_eq!(three_way("vlc_pack_clone", PACK_CLONE), "ok\n");
}

const PACK_CLONE: &str = r#"fn t.dup() -> Result<alloc.closure.Closure<fn() -> usize uses [] panics never>, alloc.alloc.AllocError> uses [alloc] panics never
    let mut s = std.string.String.new()
    core.mem.drop(s.push_str("hello"))
    let f = alloc.closure.pack(fn() -> usize capture [move s] {
        s.len()
    })?
    let g = alloc.closure.try_clone(&f)?
    Ok(g)
end t.dup

fn t.main() -> () uses [alloc, io.console.out] panics may
    match t.dup() {
        Ok(g) => core.check.eq(g(), 5usize)
        Err(_) => core.mem.drop(std.io.print_line("alloc"))
    }
    core.mem.drop(std.io.print_line("ok"))
end t.main
"#;

const PACK: &str = r#"fn t.main() -> () uses [alloc, io.console.out] panics may
    match t.pick(true) {
        Ok(g) => {
            core.check.eq(g(), 13usize)
            core.check.eq(g(), 13usize)
        }
        Err(_) => core.mem.drop(std.io.print_line("alloc"))
    }
    match t.pick(false) {
        Ok(g) => core.check.eq(g(), 5usize)
        Err(_) => core.mem.drop(std.io.print_line("alloc"))
    }
    core.mem.drop(std.io.print_line("ok"))
end t.main

fn t.owned(n: u32, name: &str) -> Result<alloc.closure.Closure<fn() -> usize uses [] panics never>, alloc.alloc.AllocError> uses [alloc] panics never
    let s = std.string.String.new()
    let f = fn() -> usize capture [move n, move name, move s] {
        let v4 = core.num.Wrapping.new(s.len())
        (v4 + core.num.Wrapping.new(usize.from_u32(n)) + core.num.Wrapping.new(name.len())).get()
    }
    let g = alloc.closure.pack(f)?
    Ok(g)
end t.owned

fn t.pick(k: bool) -> Result<alloc.closure.Closure<fn() -> usize uses [] panics never>, alloc.alloc.AllocError> uses [alloc] panics never
    if k {
        t.owned(10u32, "abc")
    } else {
        alloc.closure.pack(t.plain)
    }
end t.pick

fn t.plain() -> usize uses [] panics never
    5usize
end t.plain
"#;

const BLOCK_VAL: &str = r#"fn t.main() -> () uses [io.console.out] panics never
    let c = {
        let n = 5u32
        core.mem.drop(n)
        fn() -> () capture [] {
            core.mem.drop(std.io.print_line("in c"))
        }
    }
    core.mem.drop(std.io.print_line("after block"))
    c()
end t.main
"#;

const IF_VAL: &str = r#"fn t.main() -> () uses [io.console.out] panics never
    let k = 3u32
    let c = if k > 1u32 {
        fn() -> () capture [] {
            core.mem.drop(std.io.print_line("big"))
        }
    } else {
        fn() -> () capture [] {
            core.mem.drop(std.io.print_line("small"))
        }
    }
    c()
end t.main
"#;

const MATCH_VAL: &str = r#"fn t.main() -> () uses [io.console.out] panics never
    let d = match 1u32 {
        1u32 => fn() -> () capture [] {
            core.mem.drop(std.io.print_line("m1"))
        },
        _ => fn() -> () capture [] {
            core.mem.drop(std.io.print_line("m2"))
        },
    }
    d()
end t.main
"#;
