//! 意味の基準の 4 番 (実行時) と 5 番の N4 (浮動小数の順序): VM (`ksn run`) とネイティブ (`ksn build`) が同じに振る舞う。
//! U1 null の生ポインタの読み書きは panic (101)、P1 標準入出力の OS エラーは Err (SIGPIPE で落ちない・閉じた記述子を開き直さない)、
//! T3 join したスレッドの表の項目は使い回す (VM で通算 1024 本を超えて spawn できる)。

#![allow(dead_code, unused_imports)]

mod common;

#[path = "common/scratch.rs"]
mod scratch;

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use common::*;

fn pkg(name: &str) -> Tmp {
    let src = fs::read_to_string(root().join("stage0").join("tests").join("data").join("rt_semantics").join(format!("{}.ksnl", name))).unwrap();
    let t = Tmp::new_raw(&format!("rtsem_{}", name), &src);
    fs::write(t.0.join("kasane.toml"), TOML.replacen("[dependencies]", "[unsafe]\nmodules = [\"t\"]\n\n[dependencies]", 1)).unwrap();
    t.fmt();
    t.effects();
    t
}

/// ネイティブの実行ファイル (debug)。下ろせなければ理由つきの退避 (ランチャー) を返す。
fn build(t: &Tmp) -> PathBuf {
    let cache = scratch::Scratch::at(format!("ksn_cache_rtsem_{}_{}", std::process::id(), t.0.file_name().unwrap().to_string_lossy()));
    let o = Command::new(exe()).args(["build", "--backend", "llvm"]).current_dir(&t.0).env("KSN_CACHE_DIR", &cache).output().unwrap();
    assert_native_or_reasoned_skip(&(text(&o.stdout) + &text(&o.stderr)));
    let p = t.0.join("target").join("debug").join(if cfg!(windows) { "t.exe" } else { "t" });
    let p = native_or_launcher(p, &(text(&o.stdout) + &text(&o.stderr)));
    let _ = fs::remove_dir_all(&cache);
    p
}

/// VM とネイティブのコマンド (同じ `t` の中で走らせる)。
fn both(t: &Tmp) -> Vec<Command> {
    let mut vm = Command::new(exe());
    vm.arg("run").current_dir(&t.0);
    let mut out = vec![vm];
    if !cfg!(windows) {
        let mut n = Command::new(build(t));
        n.current_dir(&t.0);
        out.push(n);
    }
    out
}

#[test]
fn null_pointer_read_and_write_panic_in_vm_and_native() {
    for (name, what) in [("null_read", "core.ptr.read"), ("null_write", "core.ptr.write")] {
        let t = pkg(name);
        // `panics never` の関数の中の読み (null_read の t.get) も、VM で退避せずネイティブの実体に下ろせる。
        if !cfg!(windows) {
            let o = Command::new(exe()).args(["build", "--backend", "llvm"]).current_dir(&t.0).output().unwrap();
            assert!(text(&o.stdout).contains("(native)") && !text(&o.stderr).contains("skipped"), "{}{}", text(&o.stdout), text(&o.stderr));
        }
        for mut c in both(&t) {
            let r = c.output().unwrap();
            assert!(!text(&r.stderr).contains("skipped"), "{}", text(&r.stderr));
            assert_eq!(r.status.code(), Some(101), "{}: {}{}", name, text(&r.stdout), text(&r.stderr));
            assert_eq!(text(&r.stdout), "start\n");
            assert!(text(&r.stderr).contains(&format!("panic: {}: null pointer dereference", what)), "{}", text(&r.stderr));
        }
    }
}

#[cfg(unix)]
#[test]
fn stdout_to_a_closed_pipe_returns_broken_pipe_instead_of_dying() {
    // 読み手が先に閉じた管へ print_line し続ける。SIGPIPE (141) で落ちず、Err(BrokenPipe) を受けて 0 で終わる。
    let t = pkg("broken_pipe");
    for mut c in both(&t) {
        let mut ch = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        drop(ch.stdout.take());
        let r = ch.wait_with_output().unwrap();
        assert_eq!(r.status.code(), Some(0), "{}", text(&r.stderr));
        assert!(text(&r.stderr).contains("broken pipe"), "{}", text(&r.stderr));
    }
}

#[cfg(unix)]
#[test]
fn closed_stdout_is_not_reopened_and_writes_fail_with_ebadf() {
    // 記述子 1 を閉じて起動する。print_line・Stdout.write は /dev/null へ黙って書かず EBADF (9) の Err。
    let t = pkg("closed_stdout");
    for c in both(&t) {
        let prog = c.get_program().to_owned();
        let args: Vec<_> = c.get_args().map(|a| a.to_owned()).collect();
        let r = Command::new("sh").arg("-c").arg("exec \"$0\" \"$@\" >&-").arg(prog).args(args).current_dir(&t.0).output().unwrap();
        assert_eq!(r.status.code(), Some(0), "{}", text(&r.stderr));
        assert!(text(&r.stderr).contains("badf ok"), "{}", text(&r.stderr));
    }
}

#[test]
fn joined_threads_free_their_table_entries() {
    // spawn と join を 3000 回 (VM の表は 1024 項目)。join した項目を使い回すので満杯にならない。
    let t = pkg("thread_reuse");
    for mut c in both(&t) {
        let r = c.output().unwrap();
        assert_eq!(r.status.code(), Some(0), "{}", text(&r.stderr));
        assert_eq!(text(&r.stdout), "threads ok\n");
    }
}

#[test]
fn float_sort_is_rejected_and_points_to_total_cmp() {
    // 意味の基準 N4: 浮動小数は Ord を持たない。`v.sort()`・配列・スライスの sort と binary_search を E2030 で拒み、total_cmp を案内する。
    let t = pkg("float_sort");
    let o = run(&["check"], &t.0);
    let out = text(&o.stdout) + &text(&o.stderr);
    assert_eq!(out.matches("E2030").count(), 4, "{}", out);
    assert!(out.contains("a.total_cmp(b)"), "{}", out);
}

#[test]
fn total_cmp_orders_floats_totally_in_vm_and_native() {
    // -1 < -0 < +0 < 1 < 2.5 < NaN。VM は退避せず、ネイティブも同じ順。
    let t = pkg("total_cmp");
    for mut c in both(&t) {
        let r = c.output().unwrap();
        assert!(!text(&r.stderr).contains("skipped"), "{}", text(&r.stderr));
        assert_eq!(r.status.code(), Some(0), "{}", text(&r.stderr));
        assert_eq!(text(&r.stdout), "total_cmp ok\n");
    }
}

/// 段 1b の DV (`KSN_1B=divlit`): `panics never` の関数の正のリテラルでの `/` `%` (負の数・型の最小値を含む) が、
/// VM と debug・release のネイティブで同じ結果になる (下ろしは前から通していた。検査だけが E4004 で止めていた)。
#[test]
fn divlit_positive_literal_division_agrees_in_vm_and_native() {
    let src = "fn t.main() -> Result<(), std.io.Error> uses [io.console] panics may\n    core.check.eq(t.q(-7i32, 0u64), -3i32 + 1i32)\n    core.check.eq(t.q(-2147483648i32, 13u64), -1073741824i32 + 5i32)\n    core.check.eq(t.q(9i32, 18446744073709551615u64), 4i32 + 7i32)\n    std.io.print_line(\"divlit ok\")?\n    Ok(())\nend t.main\n\nfn t.q(a: i32, b: u64) -> i32 uses [] panics never\n    let h = a / 2i32\n    let r = b % 8u64\n    if r == 7u64 {\n        h.wrapping_add(7i32)\n    } else if r == 5u64 {\n        h.wrapping_add(5i32)\n    } else {\n        h.wrapping_add(a % 2i32).wrapping_add(2i32)\n    }\nend t.q\n";
    let t = Tmp::new_raw("rtsem_divlit", src);
    let env = [("KSN_1B", "divlit"), ("KSN_CHECK_CACHE", "0")];
    let _ = run_with_env(&["fmt"], &t.0, &env);
    let c = run_with_env(&["check"], &t.0, &env);
    assert_eq!(c.status.code(), Some(0), "{}", text(&c.stdout));
    let vm = run_with_env(&["run"], &t.0, &env);
    assert!(!text(&vm.stderr).contains("skipped"), "{}", text(&vm.stderr));
    assert_eq!((vm.status.code(), text(&vm.stdout)), (Some(0), "divlit ok\n".to_string()), "{}", text(&vm.stderr));
    if cfg!(windows) {
        return;
    }
    for release in [false, true] {
        let cache = scratch::Scratch::at(format!("ksn_cache_rtsem_divlit_{}_{}", std::process::id(), release));
        let mut a = vec!["build"];
        if release {
            a.push("--release");
        }
        let o = Command::new(exe()).args(&a).current_dir(&t.0).env("KSN_CACHE_DIR", &cache).envs(env).output().unwrap();
        let kind = if release { "release" } else { "debug" };
        let p = t.0.join("target").join(kind).join("t");
        assert!(artifact_is_native(&p), "{}{}", text(&o.stdout), text(&o.stderr));
        let r = Command::new(&p).current_dir(&t.0).output().unwrap();
        assert_eq!((r.status.code(), text(&r.stdout)), (Some(0), "divlit ok\n".to_string()), "{}", text(&r.stderr));
    }
}

/// 段 1b の CK: const の初期化式の検査時の評価 (木走査) と KIR (VM・ネイティブ) で `core.mem.size_of` の値が違う。
/// 列挙型は木走査で 1・KIR で 8 なので、`10 / (8 - size_of::<E>())` は検査を通り、`panics never` の main が実行時に
/// 0 除算で 101 になっていた (G4 の穴)。`KSN_1B=constsize` では、値が一致すると保証できない型 (列挙型・Option・Result・
/// 総称の型とそれらを欄に持つ型) の size_of を検査時の評価で E4024 にする (fail-closed)。切 (既定) でも、段 3 の const の
/// 評価の照合 (const_xcheck.rs) が KIR の評価との食い違いを E9066 で止める (`ksn run` も実行の前に止まる)。
#[test]
fn constsize_size_of_whose_value_differs_at_runtime_is_rejected() {
    let t = pkg("const_size_of_enum");
    let o = run_with_env(&["check", "--json"], &t.0, &[("KSN_CHECK_CACHE", "0")]);
    let out = text(&o.stdout);
    assert!(o.status.code() == Some(1) && out.contains("\"code\": \"E9066\"") && out.contains("t.D"), "切は照合が止める: {}", out);
    let vm = run(&["run"], &t.0);
    assert_eq!(vm.status.code(), Some(1), "never の main を走らせる前に止まる: {}{}", text(&vm.stdout), text(&vm.stderr));
    let o = run_with_env(&["check", "--json"], &t.0, &[("KSN_CHECK_CACHE", "0"), ("KSN_1B", "constsize")]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{}", out);
    assert!(out.contains("\"code\": \"E4024\"") && out.contains("t.D") && out.contains("size_of"), "{}", out);
    // 一致する型 (基本型・参照・基本型だけの構造体) は今どおり評価する。
    let ok = "const t.N: usize = 16usize / core.mem.size_of::<t.P>()\n\ntype t.P\n    a: u32\n    b: u64\nend t.P\n\nfn t.main() -> Result<(), std.io.Error> uses [io.console] panics never\n    if t.N == 1usize {\n        std.io.print_line(\"one\")?\n    }\n    Ok(())\nend t.main\n";
    let t = Tmp::new("constsize_ok", ok);
    let env = [("KSN_CHECK_CACHE", "0"), ("KSN_1B", "constsize")];
    let o = run_with_env(&["check", "--json"], &t.0, &env);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stdout));
    let vm = run_with_env(&["run"], &t.0, &env);
    assert_eq!((vm.status.code(), text(&vm.stdout)), (Some(0), "one\n".to_string()), "{}", text(&vm.stderr));
}

/// CK の続き: 木走査が 8 と数える太い参照 (`&str`・`&[T]`。KIR は 16) と、木走査が整列を 8 にする i128・u128 を欄に持つ型
/// (KIR は 16 に揃える) も、検査時と実行時で size_of が違う。`10 / (<KIR の大きさ> - size_of::<T>())` は、切では段 3 の照合が
/// KIR の評価 (0 除算) との食い違いを E9066 で止め、constsize では E4024 にする。細い参照 (`&u64`) は今どおり評価する。
#[test]
fn constsize_rejects_fat_refs_and_128_bit_fields() {
    let src = |k: u32, ty: &str| {
        format!(
            "const t.D: usize = 10usize / ({}usize - core.mem.size_of::<{}>())\n\ntype t.P\n    a: u8\n    b: u128\nend t.P\n\n\
             fn t.main() -> Result<(), std.io.Error> uses [io.console] panics never\n    if t.D == 1usize {{\n        std.io.print_line(\"one\")?\n    }}\n    Ok(())\nend t.main\n",
            k, ty
        )
    };
    let env = [("KSN_CHECK_CACHE", "0"), ("KSN_1B", "constsize")];
    for (i, (k, ty)) in [(16, "&str"), (16, "&[u8]"), (24, "(&str, u64)"), (32, "t.P"), (32, "(u8, u128)")].into_iter().enumerate() {
        let t = Tmp::new(&format!("constsize_fat{}", i), &src(k, ty));
        // 切でも照合が KIR の評価 (実行時の大きさ k なので 0 除算) との食い違いを E9066 で止める。
        let o = run_with_env(&["check", "--json"], &t.0, &[("KSN_CHECK_CACHE", "0")]);
        let out = text(&o.stdout);
        assert!(o.status.code() == Some(1) && out.contains("\"code\": \"E9066\"") && out.contains("divide by zero"), "{}: 実行時の大きさが {} でない: {}", ty, k, out);
        let o = run_with_env(&["check", "--json"], &t.0, &env);
        let out = text(&o.stdout);
        assert!(o.status.code() == Some(1) && out.contains("\"code\": \"E4024\""), "{}: {}", ty, out);
    }
    let t = Tmp::new("constsize_thin", &src(16, "&u64"));
    let o = run_with_env(&["check", "--json"], &t.0, &env);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stdout));
    let vm = run_with_env(&["run"], &t.0, &env);
    assert_eq!((vm.status.code(), text(&vm.stdout)), (Some(0), "one\n".to_string()), "{}", text(&vm.stderr));
}

#[test]
fn float_min_and_max_order_signed_zeros_and_skip_nan_in_every_engine() {
    // 意味の基準 N2: min・max は minimumNumber・maximumNumber (-0 < +0、NaN は他方)。定数 (畳み込み) と実行時の値、f64 と f32。
    let t = pkg("minmax_zero");
    for (engine, mut c) in all3(&t) {
        let r = c.output().unwrap();
        assert!(!text(&r.stderr).contains("skipped"), "{}: {}", engine, text(&r.stderr));
        assert_eq!(r.status.code(), Some(0), "{}: {}", engine, text(&r.stderr));
        assert_eq!(text(&r.stdout), "minmax ok\n", "{}", engine);
    }
}

/// ネイティブの実行ファイル (debug)。バンドルへ退避したら試験を失敗にする。
fn build_strict(t: &Tmp) -> PathBuf {
    let cache = scratch::Scratch::at(format!("ksn_cache_rtsem_{}_{}", std::process::id(), t.0.file_name().unwrap().to_string_lossy()));
    let o = Command::new(exe()).args(["build", "--backend", "llvm"]).current_dir(&t.0).env("KSN_CACHE_DIR", &cache).output().unwrap();
    let _ = fs::remove_dir_all(&cache);
    let p = t.0.join("target").join("debug").join("t");
    assert!(artifact_is_native(&p), "ネイティブに下ろせず退避した (退避は許さない): {}{}", text(&o.stdout), text(&o.stderr));
    p
}

/// 3 つの実行系 (VM・木走査・ネイティブ) のコマンドと名前 (同じ `t` の中で走らせる)。VM の列は `--engine=vm` で木走査へ退避せず、
/// ネイティブの列はバンドルへの退避を失敗にする (退避すると、その列が別の実行系の結果で通ってしまう)。
fn all3(t: &Tmp) -> Vec<(&'static str, Command)> {
    let mut vm = Command::new(exe());
    vm.args(["run", "--engine=vm"]).current_dir(&t.0);
    let mut tree = Command::new(exe());
    tree.args(["run", "--engine=tree"]).current_dir(&t.0);
    let mut out = vec![("vm", vm), ("tree", tree)];
    if !cfg!(windows) {
        let mut n = Command::new(build_strict(t));
        n.current_dir(&t.0);
        out.push(("native", n));
    }
    out
}

/// stderr の診断の行 (`panic: ` か `Error: ` で始まる行)。
fn diag_lines(r: &Output) -> Vec<String> {
    text(&r.stderr).lines().filter(|l| l.starts_with("panic: ") || l.starts_with("Error: ")).map(str::to_string).collect()
}

const TRUNC: &str = " ...[truncated]";
const SUPPRESSED: &str = "panic: (a further panic or error message was suppressed)";

#[test]
fn panic_and_entry_err_are_escaped_and_capped_the_same_in_every_engine() {
    // 段 1c の PL0 の形: 制御文字・DEL・bidi・ゼロ幅を 1 バイトごとに `\xNN` に逃がし、逃がした後で 256 バイトまで。
    // 切るのは文字の境目で、` ...[truncated]` を付ける。check.eq の文言も、入口の Err の Debug 表示も同じ規則。
    let eq = format!("assertion failed: left: \"{}", "0123456789".repeat(30));
    let err = format!("\"{}", "abcdefghij".repeat(30));
    let cases = [
        ("cap_check_eq", 101, "start\n", format!("panic: {}{}", &eq[..256], TRUNC)),
        ("cap_entry_err", 1, "", format!("Error: {}{}", &err[..256], TRUNC)),
        ("cap_escape", 101, "start\n", "panic: bell\\x07esc\\x1b[2Jrlo\\xe2\\x80\\xaezw\\xe2\\x80\\x8bdel\\x7fnl\\x0aend".to_string()),
    ];
    for (name, code, out, line) in cases {
        let t = pkg(name);
        for (engine, mut c) in all3(&t) {
            let r = c.output().unwrap();
            assert_eq!(r.status.code(), Some(code), "{} ({}): {}", name, engine, text(&r.stderr));
            assert_eq!(text(&r.stdout), out, "{} ({})", name, engine);
            assert_eq!(diag_lines(&r), vec![line.clone()], "{} ({}): {}", name, engine, text(&r.stderr));
        }
    }
}

/// 剰余の 0 除算の文言は 3 つの実行系で同じ (意味の基準 P4。誤字 `divisor of by zero` を直した。spec/conformance/P4/rem_zero と同じ期待値)。
#[test]
fn remainder_by_zero_panics_with_the_same_message_in_every_engine() {
    let t = pkg("rem_zero");
    for (engine, mut c) in all3(&t) {
        let r = c.output().unwrap();
        assert_eq!(r.status.code(), Some(101), "{}: {}", engine, text(&r.stderr));
        assert_eq!(diag_lines(&r), vec!["panic: attempt to calculate the remainder with a divisor of zero".to_string()], "{}", engine);
    }
}

/// 全員待ちの deadlock の文言は、書き出しの上限 (256 バイト) で切れずに直し方の案内まで出る (3 つの実行系で同じ)。
#[test]
fn deadlock_messages_fit_the_cap_with_the_hint_in_every_engine() {
    let cases = [
        ("deadlock_recv", "panic: deadlock: recv() on an empty channel whose Sender is still alive, and no other thread can run. Drop the Sender when done sending"),
        ("deadlock_send", "panic: deadlock: send() on a full channel whose Receiver is still alive, and no other thread can run. Receive before sending more, or give the channel a larger capacity"),
    ];
    for (name, line) in cases {
        assert!(line.len() - "panic: ".len() <= 256, "{}", name);
        let t = pkg(name);
        for (engine, mut c) in all3(&t) {
            let r = c.output().unwrap();
            assert_eq!(r.status.code(), Some(101), "{} ({}): {}", name, engine, text(&r.stderr));
            assert_eq!(diag_lines(&r), vec![line.to_string()], "{} ({})", name, engine);
        }
    }
}

#[test]
fn only_the_first_of_two_thread_panics_is_written() {
    // 2 つのスレッドが panic しても、書く診断は 1 件。2 件目が書かれるなら固定の 1 行 (ネイティブは先に書き始めたスレッドが勝つ)。
    let t = pkg("cap_two_threads");
    for (engine, mut c) in all3(&t) {
        let r = c.output().unwrap();
        assert_eq!(r.status.code(), Some(101), "{}: {}", engine, text(&r.stderr));
        let ls = diag_lines(&r);
        assert!(!ls.is_empty() && ls.len() <= 2, "{}: {:?}", engine, ls);
        assert!(ls[0] == "panic: thread one" || ls[0] == "panic: thread two", "{}: {:?}", engine, ls);
        assert!(ls[1..].iter().all(|l| l == SUPPRESSED), "{}: {:?}", engine, ls);
    }
}

/// all3 は、ネイティブの列のバンドルへの退避も、VM の列の木走査への退避も受け入れない (段 1c の検証の直し)。
/// `&mut &mut u32` は KIR に下ろせないので、退避を受け入れると VM とネイティブの列が木走査・バンドルの結果で通ってしまう。
#[test]
fn all3_does_not_accept_a_fallback() {
    let src = "fn t.main() -> Result<(), std.io.Error> uses [io.console] panics may\n    core.check.eq(t.spin(), 2u32)\n    std.io.print_line(\"ran\")?\n    Ok(())\nend t.main\n\nfn t.spin() -> u32 uses [] panics never\n    let mut a = 1u32\n    let mut b = 2u32\n    let mut q = &mut a\n    let mut r = &mut b\n    core.mem.swap(&mut q, &mut r)\n    *q\nend t.spin\n";
    let t = Tmp::new("rtsem_all3_fallback", src);
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| all3(&t))) {
        // ネイティブの列 (Linux) はバンドルへの退避で失敗する。
        Err(_) => assert!(!cfg!(windows)),
        Ok(cs) => {
            for (engine, mut c) in cs.into_iter().filter(|(e, _)| *e != "tree") {
                let r = c.output().unwrap();
                assert_ne!(r.status.code(), Some(0), "{}: 退避した実行を受け入れた: {}", engine, text(&r.stderr));
            }
        }
    }
}

/// panic の文言の NUL (`\0`) も 3 つの実行系で同じに逃がす (段 1c の検証の直し: ネイティブは文言を strlen で測っていたので
/// `panic: a` で切れていた。今は長さで渡す)。
#[test]
fn a_nul_in_a_panic_message_is_escaped_the_same_in_every_engine() {
    let src = "fn t.main() -> Result<(), std.io.Error> uses [io.console] panics may\n    std.io.print_line(\"start\")?\n    core.panic.panic(\"a\\0b\")\nend t.main\n";
    let t = Tmp::new("rtsem_panic_nul", src);
    for (engine, mut c) in all3(&t) {
        let r = c.output().unwrap();
        assert_eq!(r.status.code(), Some(101), "{}: {}", engine, text(&r.stderr));
        assert_eq!(text(&r.stdout), "start\n", "{}", engine);
        assert_eq!(diag_lines(&r), vec!["panic: a\\x00b".to_string()], "{}: {}", engine, text(&r.stderr));
    }
}

/// 2 つのスレッドを障壁でそろえてから panic させる (ネイティブだけ。VM と木走査のスレッドは協調なので最初の panic で終わり、
/// 2 件目の道を通らない)。書くのは 1 件で、2 件目は固定の行だけ。障壁が無いと 2 本目が panic に届く前に終わることが多く、
/// 2 件目の道 (書き手を待って固定の行を書く) を確かめられなかった (段 1c の検証の直し)。20 回のうち 1 回はその道を通る。
#[cfg(unix)]
#[test]
fn two_thread_panics_at_once_write_one_diagnostic_and_then_the_fixed_line_natively() {
    let t = pkg("cap_two_threads_barrier");
    let p = build_strict(&t);
    let mut second = 0;
    for _ in 0..20 {
        let r = Command::new(&p).current_dir(&t.0).output().unwrap();
        assert_eq!(r.status.code(), Some(101), "{}", text(&r.stderr));
        let ls = diag_lines(&r);
        assert!(!ls.is_empty() && ls.len() <= 2, "{:?}", ls);
        assert!(ls[0] == "panic: thread one" || ls[0] == "panic: thread two", "{:?}", ls);
        assert!(ls[1..].iter().all(|l| l == SUPPRESSED), "{:?}", ls);
        second += (ls.len() == 2) as u32;
    }
    assert!(second > 0, "20 回とも 2 件目の道を通らなかった");
}

/// 段 2a の EF15 (細分化 5.5・手順書 0.2 の 5): `std.process.abort` の終了コードは 3 つの実行系で 101 (木走査は前は 134)。
#[test]
fn abort_exits_with_101_in_every_engine() {
    let t = pkg("abort_code");
    for (engine, mut c) in all3(&t) {
        let r = c.output().unwrap();
        assert_eq!(r.status.code(), Some(101), "{}: {}", engine, text(&r.stderr));
        assert_eq!(text(&r.stdout), "start\n", "{}", engine);
    }
}

/// 段 2a の EF15 (細分化 5.5): `write_atomic` の一時名は乱数で O_EXCL で作る。2 本のスレッドが同じパスへ同時に書いても
/// どれも失敗せず (前は固定の `<path>.ksn-tmp` を取り合い、片方の rename が落ちた)、決まった名前に置いた symlink を辿らず、
/// 一時ファイルを残さない (3 つの実行系で同じ)。
#[cfg(unix)]
#[test]
fn write_atomic_uses_a_fresh_exclusive_temporary_name_in_every_engine() {
    let t = pkg("atomic_race");
    for (engine, mut c) in all3(&t) {
        for f in ["out.txt", "out.txt.ksn-tmp", "race.txt"] {
            let _ = fs::remove_file(t.0.join(f));
        }
        fs::write(t.0.join("victim.txt"), "orig").unwrap();
        std::os::unix::fs::symlink("victim.txt", t.0.join("out.txt.ksn-tmp")).unwrap();
        let r = c.output().unwrap();
        assert_eq!(r.status.code(), Some(0), "{}: {}", engine, text(&r.stderr));
        assert_eq!(text(&r.stdout), "written\n", "{}", engine);
        assert_eq!(fs::read_to_string(t.0.join("victim.txt")).unwrap(), "orig", "{}: symlink を辿った", engine);
        assert_eq!(fs::read_to_string(t.0.join("out.txt")).unwrap(), "new", "{}", engine);
        let race = fs::read_to_string(t.0.join("race.txt")).unwrap();
        assert!(race == "a".repeat(64) || race == "b".repeat(64), "{}: {:?}", engine, race);
        let left: Vec<String> =
            fs::read_dir(&t.0).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".ksn-tmp-")).collect();
        assert!(left.is_empty(), "{}: 一時ファイルが残った: {:?}", engine, left);
    }
}