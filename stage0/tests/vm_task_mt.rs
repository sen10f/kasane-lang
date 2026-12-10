//! `std.task.block_on_threads` と非同期ソケットを VM (`--engine=vm`) とネイティブで比べる (設計_VM一本化.md 6 章)。
//! 同じプログラムの標準出力と終了コードがそろうこと。VM はワーカー 1 本の協調実行、ネイティブは複数スレッド。

#![allow(dead_code, unused_imports)]

mod common;

use common::*;
use std::process::Command;

fn data(name: &str) -> String {
    std::fs::read_to_string(root().join("stage0/tests/data").join(name)).unwrap()
}

/// VM で走らせた (標準出力, 終了コード)。VM が退避していたら失敗にする。
fn vm_run(name: &str, src: &str) -> (String, Option<i32>) {
    let t = Tmp::new(name, src);
    let o = run(&["run", "--engine=vm"], &t.0);
    let err = text(&o.stderr);
    assert!(!err.contains("vm engine skipped"), "{}: VM が退避した: {}", name, err);
    (text(&o.stdout), o.status.code())
}

fn native_run(name: &str, src: &str) -> (String, Option<i32>) {
    let (t, bin, log) = build_native_strict(name, src, true);
    let Some(bin) = bin else {
        if cfg!(target_os = "linux") {
            panic!("ネイティブが作れない: {}", log);
        }
        return (String::new(), None);
    };
    let o = Command::new(&bin).current_dir(&t.0).output().unwrap();
    (text(&o.stdout), o.status.code())
}

fn same(name: &str, src: &str) {
    let v = vm_run(&format!("vmmt_{}_vm", name), src);
    let n = native_run(&format!("vmmt_{}_nat", name), src);
    if cfg!(target_os = "linux") {
        assert_eq!(v, n, "{}: VM とネイティブの出力・終了コードが違う", name);
    }
}

#[test]
fn async_echo_256_vm_matches_native() {
    same("net_async", &data("net_async.ksn"));
}

#[test]
fn threads_echo_256_vm_matches_native() {
    same("echo", &data("net_async_mt_echo.ksn"));
}

#[test]
fn threads_stress_100k_tasks_vm_matches_native() {
    same("stress", &data("net_async_mt_stress.ksn"));
}

#[test]
fn threads_cancel_storm_vm_matches_native() {
    same("cancel", &data("net_async_mt_cancel.ksn"));
}

#[test]
fn threads_semantics_vm_matches_native() {
    for n in ["nested", "panic", "spawn_join_loop", "spawn_local", "stale_task"] {
        same(n, &data(&format!("net_async_mt_{}.ksn", n)));
    }
}

/// ワーカーが複数いることに頼る形 (あるタスクが待つ・回る間、別のタスクが進まねばならない)。VM は協調ワーカーで切り替えるので、
/// ネイティブと同じ出力・終了コードになる (木走査は 1 本のワーカーなので止まる)。
fn vm_blocking(name: &str, file: &str, want: &str) {
    let src = data(file);
    let (o, code) = native_run(&format!("vmmt_{}_nat", name), &src);
    assert_eq!((o.trim(), code), (want, Some(0)), "ネイティブ");
    let t = Tmp::new(&format!("vmmt_{}_vm", name), &src);
    let o = Command::new("timeout").arg("30").arg(exe()).args(["run", "--engine=vm"]).current_dir(&t.0).output().unwrap();
    let err = text(&o.stderr);
    assert!(!err.contains("vm engine skipped"), "VM が退避した: {}", err);
    assert_eq!((text(&o.stdout).trim().to_string(), o.status.code()), (want.to_string(), Some(0)), "VM: {}", err);
}

#[test]
fn blocking_sleep_vm_matches_native() {
    vm_blocking("blk_sleep", "vm_mt_blocking_sleep.ksn", "8");
}

#[test]
fn mutex_spin_poll_vm_matches_native() {
    vm_blocking("blk_spin", "vm_mt_spin_poll.ksn", "8");
}

#[test]
fn many_waiters_on_a_mutex_flag_vm_matches_native() {
    vm_blocking("blk_waiters", "vm_mt_waiters.ksn", "63");
}

/// チャネルの端をタスクの閉包 (根の閉包・`std.task.spawn` の閉包) へ move で取り込む形 (7.5)。VM は退避せず、
/// 送り手と受け手が別のタスクとして切り替わり、ネイティブと同じ 15 になる。
#[test]
fn chan_ends_in_task_closures_vm_matches_native() {
    vm_blocking("chan_cap", "vm_mt_chan_capture.ksn", "15");
}
