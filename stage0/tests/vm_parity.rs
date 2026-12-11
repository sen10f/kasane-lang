//! `ksn run` / `ksn test` (VM) が examples・perf で退避せずに通ること、`ksn test --engine=both` (= `--both`) が VM とネイティブ (LLVM) で一致すること
//! (M-last: 基準は木走査ではなくなった。VM と参照実行器 kir_exec の一致は `tests/engine_compare.py` が全群で見る)。

#[allow(dead_code, unused_imports)]
mod common;

#[path = "common/scratch.rs"]
mod scratch;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn exe() -> &'static str {
    env!("CARGO_BIN_EXE_ksn")
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

struct Res {
    code: Option<i32>,
    out: String,
    err: String,
}

/// `ksn <args>` を `cwd` で走らせる (標準入力は空、`secs` 秒で打ち切る)。
fn ksn(args: &[&str], cwd: &Path, secs: u64) -> Res {
    let mut child = Command::new(exe())
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn ksn");
    // 出力が詰まらないように別スレッドで読む。
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let t1 = std::thread::spawn(move || {
        let mut b = vec![];
        std::io::Read::read_to_end(&mut so, &mut b).ok();
        b
    });
    let t2 = std::thread::spawn(move || {
        let mut b = vec![];
        std::io::Read::read_to_end(&mut se, &mut b).ok();
        b
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait().expect("wait") {
            Some(s) => break Some(s),
            None if start.elapsed() > Duration::from_secs(secs) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    };
    let (o, e) = (t1.join().unwrap(), t2.join().unwrap());
    Res {
        code: status.and_then(|s| s.code()),
        out: String::from_utf8_lossy(&o).replace("\r\n", "\n"),
        err: String::from_utf8_lossy(&e).replace("\r\n", "\n"),
    }
}


/// `jobs` を最大 8 本の並列で処理する。
fn parallel<T: Sync>(jobs: &[T], f: impl Fn(&T) -> Option<String> + Sync) -> Vec<String> {
    let next = AtomicUsize::new(0);
    let fails = std::sync::Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..8.min(jobs.len().max(1)) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= jobs.len() {
                    break;
                }
                if let Some(m) = f(&jobs[i]) {
                    fails.lock().unwrap().push(m);
                }
            });
        }
    });
    fails.into_inner().unwrap()
}

const PKGS: &[&str] = &[
    "perf/closure",
    "perf/fib",
    "perf/hashmap",
    "perf/loops",
    "perf/noop",
    "perf/strcat",
    "perf/structs",
    "perf/vecops",
    "examples/demo",
    "examples/native",
    "examples/realtime",
    "examples/json",
    "examples/more_coll",
    "examples/more_str",
    "examples/ffi",
];

#[test]
fn vm_runs_perf_and_lowerable_examples_without_stopping() {
    let fails = parallel(PKGS, |p| {
        let r = ksn(&["run"], &root().join(p), 120);
        (r.code != Some(0) || r.err.contains("E9040")).then(|| format!("run {}: {:?}\n{}{}", p, r.code, r.out, r.err))
    });
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn vm_test_runs_examples_without_stopping() {
    let pkgs = ["examples/demo", "examples/native", "examples/realtime", "examples/json", "examples/more_coll", "examples/more_str", "examples/features", "examples/tour"];
    let fails = parallel(&pkgs, |p| {
        let r = ksn(&["test"], &root().join(p), 120);
        (r.code != Some(0) || r.out.contains("E9040") || !r.out.contains("0 failed")).then(|| format!("test {}: {:?}\n{}{}", p, r.code, r.out, r.err))
    });
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn test_engine_both_compares_vm_and_native() {
    if !common::clang_available() {
        return;
    }
    // `ksn test --engine=both` は `--both` と同じ (VM とネイティブ)。examples の全パッケージで不一致が出ない。
    let pkgs = ["examples/demo", "examples/native", "examples/realtime", "examples/json", "examples/more_coll", "examples/more_str", "examples/features", "examples/tour"];
    let fails = parallel(&pkgs, |p| {
        let r = ksn(&["test", "--engine=both"], &root().join(p), 300);
        if r.code == Some(0) && r.out.contains("compared with: llvm") && !r.out.contains("disagree") {
            None
        } else {
            Some(format!("{}: {:?}\n{}{}", p, r.code, r.out, r.err))
        }
    });
    assert!(fails.is_empty(), "{}", fails.join("\n"));
    // `ksn run` では使えない。
    let r = ksn(&["run", "--engine=both"], &root().join("examples/demo"), 120);
    assert_eq!(r.code, Some(2), "{}{}", r.out, r.err);
}

#[test]
fn std_net_runs_in_the_vm() {
    // `std.net` の命令 (listen / connect / accept / read / write / close / local_port) は VM で実際に走る。
    let dir = scratch::Scratch::at(format!("ksn_vm_net_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("kasane.toml"), "[package]\nname = \"vmnet\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"t.main\"\n\n[dependencies]\n").unwrap();
    fs::write(dir.join("kasane.lock"), "version = 1\n").unwrap();
    fs::copy(root().join("stage0/tests/data/vm/net_loopback.ksn"), dir.join("src/t.ksn")).unwrap();
    let vm = ksn(&["run", "--engine=vm"], &dir, 60);
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(vm.code, Some(0), "{}{}", vm.out, vm.err);
    assert!(!vm.err.contains("E9040"), "{}", vm.err);
}
