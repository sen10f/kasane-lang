//! `std.process` (外部コマンドの実行) の試験。`ksn run` (木走査) と `ksn build` (LLVM ネイティブ) の出力が一致すること。
//! `/bin/echo`・`/bin/cat`・`/bin/sh` を使う (POSIX のみ)。

#![cfg(unix)]

#[path = "common/scratch.rs"]
mod scratch;
mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TOML: &str = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"t.main\"\n\n[dependencies]\n";

fn exe() -> &'static str {
    env!("CARGO_BIN_EXE_ksn")
}

fn run(args: &[&str], cwd: &Path) -> Output {
    Command::new(exe()).args(args).current_dir(cwd).output().expect("spawn ksn")
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).replace("\r\n", "\n")
}

struct Tmp(PathBuf);
impl Tmp {
    fn new(name: &str, src: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("ksn_test_{}_{}", std::process::id(), name));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("src")).unwrap();
        fs::write(d.join("kasane.toml"), TOML).unwrap();
        fs::write(d.join("kasane.lock"), "version = 1\n").unwrap();
        fs::write(d.join("src").join("t.ksn"), src).unwrap();
        // 書き方は 1 通り (E0020): 試験の入力は `ksn fmt` の出力にそろえる。
        let _ = std::process::Command::new(env!("CARGO_BIN_EXE_ksn")).arg("fmt").current_dir(&d).output();
        // 効果の宣言は本体の効果と完全に一致させる (D5・D13): 固定の見出し (`main_wrap`) などを直す。
        let _ = std::process::Command::new(env!("CARGO_BIN_EXE_ksn")).arg("fix").env("KSN_FIX_ONLY", "E4020,E4025,E2055,E2057,E2058,E2059,E2060,E2061,E2062,E2063,E2064,E2065,E2066,E2067,E2068,E2069,E2070,E2071,E2072,E2073,E2076,E2078").current_dir(&d).output();
        Tmp(d)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        scratch::remove(&self.0);
    }
}

/// `src` を `ksn run` と、`ksn build` したネイティブで走らせ、標準出力が `want` と一致すること。
/// ネイティブが作れず理由付きでバンドルに退避したときは、バンドルの起動スクリプトで確かめる。
fn both(name: &str, src: &str, want: &str) {
    both_env(name, src, want, &[]);
}

/// `both` に、`ksn run` とネイティブの実行の環境へ `envs` を足したもの。
fn both_env(name: &str, src: &str, want: &str, envs: &[(&str, &str)]) {
    both_env_toml(name, src, "", want, envs)
}

/// `both_env` の、kasane.toml の `[package]` の後に `mid` (`[scope]` など) を挟んだもの。
fn both_env_toml(name: &str, src: &str, mid: &str, want: &str, envs: &[(&str, &str)]) {
    let t = Tmp::new(name, src);
    if !mid.is_empty() {
        fs::write(t.0.join("kasane.toml"), TOML.replace("

[dependencies]
", &format!("
{}
[dependencies]
", mid))).unwrap();
        // L5: 根の `[scope]` の写しの広がりは lock の承認が要る (人の代わりに今の差分のトークンで承認する)。
        common::accept_root_scope(&t.0);
    }
    // VM と木走査。範囲のあるパッケージの木走査は R1〜R4 で止まる (scope_env.rs・scope_fs.rs が確かめる) ので VM だけ。
    let engines: &[&[&str]] = if mid.is_empty() { &[&["run"], &["run", "--engine=tree"]] } else { &[&["run"]] };
    for args in engines.iter().copied() {
        let o = Command::new(exe()).args(args).envs(envs.iter().copied()).current_dir(&t.0).output().expect("spawn ksn");
        assert_eq!(o.status.code(), Some(0), "{name} {args:?}: {}\n{}", text(&o.stdout), text(&o.stderr));
        assert_eq!(text(&o.stdout), want, "{name} {args:?} output");
    }
    let b = run(&["build", "--backend", "llvm"], &t.0);
    let bout = text(&b.stdout) + &text(&b.stderr);
    assert_eq!(b.status.code(), Some(0), "{name} build: {bout}");
    let native = t.0.join("target").join("debug").join("t");
    let prog = if std::fs::read_to_string(&native.parent().unwrap().join(".ksn-artifact")).map_or(false, |m| m.trim() == "native") {
        native
    } else {
        assert!(bout.contains("skipped"), "{name}: ネイティブもバンドルの退避の表示もない: {bout}");
        t.0.join("target").join("debug").join("t")
    };
    let n = Command::new(&prog).envs(envs.iter().copied()).current_dir(&t.0).output().expect("spawn native");
    assert_eq!(n.status.code(), Some(0), "{name} native: {}\n{}", text(&n.stdout), text(&n.stderr));
    assert_eq!(text(&n.stdout), want, "{name} native output");
}

#[test]
fn echo_output_is_captured() {
    let src = r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, process.spawn] panics may
    let mut c = std.process.Command.new("/bin/echo")
    c.arg("hello")
    c.arg("world")
    let mut out = alloc.vec.Vec.new(std.alloc.SYSTEM)
    let mut er = alloc.vec.Vec.new(std.alloc.SYSTEM)
    let st = c.output(&mut out, &mut er)?
    core.check.eq(st.code, 0i32)
    core.check.eq(st.signal, 0i32)
    core.check.eq(out.len(), 12usize)
    core.check.eq(er.len(), 0usize)
    core.mem.drop(std.io.print_line("echo ok"))
    Ok(())
end t.main
"#;
    both("proc_echo", src, "echo ok\n");
}

#[test]
fn shell_exit_code_stderr_env_and_cwd() {
    let src = r#"fn t.run_sh(script: &str, key: &str, value: &str, dir: &str) -> Result<(i32, usize, usize), std.io.Error> uses [alloc, process.spawn] panics never
    let mut c = std.process.Command.new("/bin/sh")
    c.arg("-c")
    c.arg(script)
    c.env(key, value)
    c.env("KSN_REMOVED", "x")
    c.env_remove("KSN_REMOVED")
    c.current_dir(dir)
    let mut out = alloc.vec.Vec.new(std.alloc.SYSTEM)
    let mut er = alloc.vec.Vec.new(std.alloc.SYSTEM)
    let st = c.output(&mut out, &mut er)?
    Ok((st.code, out.len(), er.len()))
end t.run_sh

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, process.spawn] panics may
    let (a, ao, ae) = t.run_sh("printf abc; printf xy >&2; exit 3", "KSN_A", "1", "/")?
    core.check.eq(a, 3i32)
    core.check.eq(ao, 3usize)
    core.check.eq(ae, 2usize)
    let (b, bo, be) = t.run_sh("printf \"$KSN_A\"; printf \"[$KSN_REMOVED]\"; pwd", "KSN_A", "valuevalue", "/")?
    core.check.eq(b, 0i32)
    core.check.eq(bo, 14usize)
    core.check.eq(be, 0usize)
    core.mem.drop(std.io.print_line("sh ok"))
    Ok(())
end t.main
"#;
    // 2 回目の標準出力: "valuevalue" (10) + "[]" (2) + "/\n" (2) = 14
    both("proc_sh", src, "sh ok\n");
}

#[test]
fn pipes_feed_cat_through_stdin_and_stdout() {
    let src = r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, process.spawn] panics may
    let mut c = std.process.Command.new("/bin/cat")
    c.stdin_piped()
    c.stdout_piped()
    let mut child = c.spawn()?
    let n = match child.write_stdin(b"hello, pipe") {
        Ok(n) => n
        Err(e) => {
            core.mem.drop(child.wait())
            return Err(e)
        }
    }
    core.check.eq(n, 11usize)
    match child.close_stdin() {
        Ok(()) => {
        }
        Err(e) => {
            core.mem.drop(child.wait())
            return Err(e)
        }
    }
    let mut total = 0usize
    let mut buf = [0u8; 4]
    loop {
        match child.read_stdout(&mut buf) {
            Ok(k) => {
                if k == 0usize {
                    break
                }
                total = total + k
            }
            Err(e) => {
                core.mem.drop(child.wait())
                return Err(e)
            }
        }
    }
    core.check.eq(total, 11usize)
    let st = child.wait()?
    core.check.eq(st.code, 0i32)
    core.mem.drop(std.io.print_line("pipes ok"))
    Ok(())
end t.main
"#;
    both("proc_pipes", src, "pipes ok\n");
}

#[test]
fn wait_reports_exit_code_and_signal() {
    let src = r#"fn t.status(script: &str) -> Result<std.process.ExitStatus, std.io.Error> uses [alloc, process.spawn] panics never
    let mut c = std.process.Command.new("/bin/sh")
    c.arg("-c")
    c.arg(script)
    c.stdout_null()
    c.stderr_null()
    let child = c.spawn()?
    child.wait()
end t.status

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, process.spawn] panics may
    let a = t.status("exit 7")?
    core.check.eq(a.code, 7i32)
    core.check.eq(a.signal, 0i32)
    let b = t.status("kill -9 $$")?
    core.check.eq(b.code, -1i32)
    core.check.eq(b.signal, 9i32)
    core.mem.drop(std.io.print_line("status ok"))
    Ok(())
end t.main
"#;
    both("proc_status", src, "status ok\n");
}

#[test]
fn missing_program_is_an_error_value() {
    let src = r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, process.spawn] panics may
    let c = std.process.Command.new("/no/such/ksn-program")
    core.mem.drop(match c.spawn() {
        Ok(child) => {
            core.mem.drop(child.wait())
            std.io.print_line("spawned")
        }
        Err(e) => {
            core.check.eq(e.kind, std.io.ErrorKind.NotFound)
            std.io.print_line("not found")
        }
    })
    let mut d = std.process.Command.new("/no/such/ksn-program")
    let mut out = alloc.vec.Vec.new(std.alloc.SYSTEM)
    let mut er = alloc.vec.Vec.new(std.alloc.SYSTEM)
    core.mem.drop(match d.output(&mut out, &mut er) {
        Ok(_st) => std.io.print_line("ran")
        Err(e) => {
            core.check.eq(e.kind, std.io.ErrorKind.NotFound)
            std.io.print_line("output: not found")
        }
    })
    let mut w = std.process.Command.new("/bin/echo")
    w.current_dir("/no/such/ksn-dir")
    core.mem.drop(match w.spawn() {
        Ok(child) => {
            core.mem.drop(child.wait())
            std.io.print_line("spawned")
        }
        Err(e) => {
            core.check.eq(e.kind, std.io.ErrorKind.NotFound)
            std.io.print_line("dir: not found")
        }
    })
    Ok(())
end t.main
"#;
    both("proc_missing", src, "not found\noutput: not found\ndir: not found\n");
}

#[test]
fn child_gets_only_the_base_environment_and_explicit_env() {
    // 段 2a の EF13 (細分化 4.4): 子に渡る親の環境は基本の組 (PATH・HOME など) だけ。Command.env は足し、env_clear は基本の組も消す。
    let src = r#"fn t.say(b: bool, yes: &str, no: &str) -> Result<(), std.io.Error> uses [io.console.out] panics never
    if b {
        std.io.print_line(yes)?
    } else {
        std.io.print_line(no)?
    }
    Ok(())
end t.say

fn t.show(clear: bool) -> Result<(), std.io.Error> uses [alloc, io.console.out, process.spawn] panics may
    let mut c = std.process.Command.new("/usr/bin/env")
    if clear {
        c.env_clear()
    }
    c.env("KSN_A", "1")
    let mut out = alloc.vec.Vec.new(std.alloc.SYSTEM)
    let mut er = alloc.vec.Vec.new(std.alloc.SYSTEM)
    let st = c.output(&mut out, &mut er)?
    core.check.eq(st.code, 0i32)
    let text = match core.str.from_utf8(out.as_slice()) {
        Ok(s) => s
        Err(_) => ""
    }
    t.say(text.contains("KSN_SECRET_X="), "secret", "no secret")?
    t.say(text.contains("PATH="), "path", "no path")?
    t.say(text.contains("KSN_A=1"), "a", "no a")?
    Ok(())
end t.show

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, process.spawn] panics may
    t.show(false)?
    t.show(true)?
    Ok(())
end t.main
"#;
    both_env("proc_env_base", src, "no secret\npath\na\nno secret\nno path\na\n", &[("KSN_SECRET_X", "s3cret")]);
}

#[test]
fn child_gets_the_scope_env_vars_names() {
    // 段 2b の L2b (細分化 4.4): 根の `[scope]` の env.vars の名前と前置きの変数も子に渡る。書いていない親の変数は渡らない。
    let src = r#"fn t.say(b: bool, yes: &str, no: &str) -> Result<(), std.io.Error> uses [io.console.out] panics never
    if b {
        std.io.print_line(yes)?
    } else {
        std.io.print_line(no)?
    }
    Ok(())
end t.say

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, process.spawn] panics may
    let mut c = std.process.Command.new("/usr/bin/env")
    let mut out = alloc.vec.Vec.new(std.alloc.SYSTEM)
    let mut er = alloc.vec.Vec.new(std.alloc.SYSTEM)
    let st = c.output(&mut out, &mut er)?
    core.check.eq(st.code, 0i32)
    let text = match core.str.from_utf8(out.as_slice()) {
        Ok(s) => s
        Err(_) => ""
    }
    t.say(text.contains("KSN_L2B_NAME=n"), "name", "no name")?
    t.say(text.contains("KSN_L2B_PRE_X=p"), "prefix", "no prefix")?
    t.say(text.contains("KSN_L2B_OTHER="), "other", "no other")?
    t.say(text.contains("PATH="), "path", "no path")?
    Ok(())
end t.main
"#;
    let mid = "
[scope]
\"env.vars\" = [\"KSN_L2B_NAME\", { prefix = \"KSN_L2B_PRE_\" }]
";
    let envs = [("KSN_L2B_NAME", "n"), ("KSN_L2B_PRE_X", "p"), ("KSN_L2B_OTHER", "o")];
    both_env_toml("proc_env_scope", src, mid, "name
prefix
no other
path
", &envs);
}

#[test]
fn env_rejects_bad_keys_and_keeps_good_ones() {
    // O-07: `=` を含む鍵や空の鍵は `spawn`/`output` が `InvalidInput` で拒む (interp もネイティブも同じ)。
    let src = r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, process.spawn] panics may
    let mut out = alloc.vec.Vec.new(std.alloc.SYSTEM)
    let mut er = alloc.vec.Vec.new(std.alloc.SYSTEM)
    let mut c = std.process.Command.new("/bin/echo")
    c.env("LD_PRELOAD=/evil/x.so:", "1")
    core.mem.drop(match c.output(&mut out, &mut er) {
        Ok(_st) => std.io.print_line("env: accepted")
        Err(e) => {
            core.check.eq(e.kind, std.io.ErrorKind.InvalidInput)
            std.io.print_line("env: rejected")
        }
    })
    let mut d = std.process.Command.new("/bin/echo")
    d.env("", "empty")
    core.mem.drop(match d.output(&mut out, &mut er) {
        Ok(_st) => std.io.print_line("env: accepted")
        Err(e) => {
            core.check.eq(e.kind, std.io.ErrorKind.InvalidInput)
            std.io.print_line("env: rejected")
        }
    })
    let mut e = std.process.Command.new("/bin/echo")
    e.env("HOME", "/h")
    core.mem.drop(match e.output(&mut out, &mut er) {
        Ok(_st) => std.io.print_line("env: ok")
        Err(_e) => std.io.print_line("env: failed")
    })
    Ok(())
end t.main
"#;
    both("proc_env_bad_keys", src, "env: rejected\nenv: rejected\nenv: ok\n");
}

#[test]
fn inherited_stdout_reaches_the_parent_in_order() {
    let src = r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, process.spawn] panics may
    core.mem.drop(std.io.print_line("before"))
    let mut c = std.process.Command.new("/bin/echo")
    c.arg("child")
    let child = c.spawn()?
    let st = child.wait()?
    core.check.eq(st.code, 0i32)
    core.mem.drop(std.io.print_line("after"))
    Ok(())
end t.main
"#;
    both("proc_inherit", src, "before\nchild\nafter\n");
}


#[test]
fn cancel_discards_a_command_and_threads_spawn_concurrently() {
    // 実スレッド (ネイティブ) と併用しても、設定表と起動が安全なこと。4 本のスレッドがそれぞれ 20 回 `/bin/echo` を起動して出力を数える。
    let src = r#"fn t.job(n: u32) -> u64 uses [alloc, process.spawn] panics may
    let mut sum = 0u64
    let mut i = 0u32
    while i < n {
        let mut d = std.process.Command.new("/bin/echo")
        d.arg("xy")
        let mut out = alloc.vec.Vec.new(std.alloc.SYSTEM)
        let mut er = alloc.vec.Vec.new(std.alloc.SYSTEM)
        core.mem.drop(match d.output(&mut out, &mut er) {
            Ok(st) => {
                if st.code == 0i32 {
                    sum = sum + 1u64
                }
            }
            Err(_e) => {
            }
        })
        if out.len() == 3usize {
            sum = sum + 100u64
        }
        i = i + 1u32
    }
    sum
end t.job

fn t.spawn_job() -> std.thread.JoinHandle<u64, std.alloc.System> uses [alloc, process.spawn, thread] panics may
    match std.thread.spawn(std.alloc.SYSTEM, fn() -> u64 capture [] {
        t.job(20u32)
    }) {
        Ok(h) => h
        Err(_e) => core.panic.panic("spawn failed")
    }
end t.spawn_job

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, process.spawn, state, thread] panics may
    let mut c = std.process.Command.new("/bin/echo")
    c.arg("never runs")
    c.cancel()
    let a = t.spawn_job()
    let b = t.spawn_job()
    let c2 = t.spawn_job()
    let d = t.spawn_job()
    let total = a.join() + b.join() + c2.join() + d.join()
    core.check.eq(total, 8080u64)
    core.mem.drop(std.io.print_line("threads ok"))
    Ok(())
end t.main
"#;
    both("proc_threads", src, "threads ok\n");
}

/// G11 (段 1c の H6): 300 回、パイプをつないだ子の読み切りと wait、読まずに wait、kill、output、cancel、無いプログラムの
/// spawn・output の Err の道を通し、記述子の上限 40 の下でも VM と debug のネイティブ (退避は失敗) が同じに走りきる。
#[test]
fn processes_do_not_leak_descriptors_in_vm_and_native() {
    common::no_descriptor_leak_in_vm_and_native("g11_fd_process", include_str!("data/g11_fd_process.ksn"), &[], "process handles ok\n");
}

/// 段 2 の直後の R3 (stage2-steps.md の 3 章、Q21): 根の `[scope]` の process.spawn を絶対パスの完全一致で照合する。
/// 名前は PATH から、`/` を含む名前は current_dir (無ければ作業ディレクトリ) から絶対パスにして字面を成分単位で畳み、範囲
/// (名前はビルドの時の PATH で絶対パスにしたもの) と比べ、通れば PATH を見ない posix_spawn でその絶対パスを起動する。
const SCOPE_SRC: &str = r#"fn t.try(program: &str, dir: &str) -> Result<(), std.io.Error> uses [alloc, io.console.out, process.spawn] panics never
    let mut c = std.process.Command.new(program)
    if dir.len() > 0usize {
        c.current_dir(dir)
    }
    c.stdin_null()
    c.stdout_null()
    c.stderr_null()
    let r = match c.spawn() {
        Ok(child) => match child.wait() {
            Ok(_st) => "ok"
            Err(_e) => "wait failed"
        }
        Err(e) => if e.kind == std.io.ErrorKind.PermissionDenied {
            "denied"
        } else if e.kind == std.io.ErrorKind.NotFound {
            "not found"
        } else {
            "other"
        }
    }
    let mut s = std.string.String.new()
    core.mem.drop(s.push_str(program))
    core.mem.drop(s.push_str(" "))
    core.mem.drop(s.push_str(dir))
    core.mem.drop(s.push_str(": "))
    core.mem.drop(s.push_str(r))
    std.io.print_line(s.as_str())?
    Ok(())
end t.try

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, process.spawn] panics may
    t.try("echo", "")?
    t.try("/usr/bin/echo", "")?
    t.try("/usr/bin/../bin//echo", "")?
    t.try("./echo", "/usr/bin")?
    t.try("/bin/sh", "")?
    t.try("./sh", "/usr/bin")?
    t.try("cat", "")?
    t.try("no-such-ksn-program", "")?
    let mut c = std.process.Command.new("echo")
    let mut out = alloc.vec.Vec.new(std.alloc.SYSTEM)
    let mut er = alloc.vec.Vec.new(std.alloc.SYSTEM)
    let st = c.output(&mut out, &mut er)?
    core.check.eq(st.code, 0i32)
    core.mem.drop(std.io.print_line("output ok"))
    let d = std.process.Command.new("cat")
    let mut out2 = alloc.vec.Vec.new(std.alloc.SYSTEM)
    let mut er2 = alloc.vec.Vec.new(std.alloc.SYSTEM)
    core.mem.drop(match d.output(&mut out2, &mut er2) {
        Ok(_st) => std.io.print_line("output cat: ran")
        Err(e) => if e.kind == std.io.ErrorKind.PermissionDenied {
            std.io.print_line("output cat: denied")
        } else {
            std.io.print_line("output cat: other")
        }
    })
    Ok(())
end t.main
"#;

fn scoped_toml(scope: &str) -> String {
    TOML.replacen("[dependencies]", &format!("[allow]\nt = [\"io.console.out\", \"process.spawn\"]\n\n[scope]\n\"process.spawn\" = {}\n\n[dependencies]", scope), 1)
}

#[test]
fn spawn_scope_matches_absolute_paths_and_ignores_a_shadowing_path() {
    if !cfg!(target_os = "linux") || !Path::new("/usr/bin/echo").exists() || !Path::new("/usr/bin/sh").exists() {
        return;
    }
    let t = Tmp::new("proc_scope", SCOPE_SRC);
    fs::write(t.0.join("kasane.toml"), scoped_toml("[\"echo\", \"/bin/sh\"]")).unwrap();
    common::accept_root_scope(&t.0);
    let path = "/usr/bin:/bin";
    let want = "echo : ok\n/usr/bin/echo : ok\n/usr/bin/../bin//echo : ok\n./echo /usr/bin: ok\n/bin/sh : ok\n./sh /usr/bin: denied\n\
                cat : denied\nno-such-ksn-program : not found\noutput ok\noutput cat: denied\n";
    let o = Command::new(exe()).arg("run").env("PATH", path).current_dir(&t.0).output().unwrap();
    assert_eq!(o.status.code(), Some(0), "run: {}\n{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(text(&o.stdout), want, "VM の出力");
    let b = Command::new(exe()).args(["build", "--backend", "llvm"]).env("PATH", path).current_dir(&t.0).output().unwrap();
    let blog = text(&b.stdout) + &text(&b.stderr);
    let native = t.0.join("target").join("debug").join("t");
    assert!(common::artifact_is_native(&native), "ネイティブが作れなかった: {blog}");
    let trust = fs::read_to_string(t.0.join("target").join("debug").join(".ksn-trust")).unwrap_or_default();
    assert!(trust.contains("spawn = [\"/usr/bin/echo\", \"/bin/sh\"]"), ".ksn-trust に解決した絶対パスが無い: {trust}");
    let n = Command::new(&native).env("PATH", path).current_dir(&t.0).output().unwrap();
    assert_eq!((n.status.code(), text(&n.stdout)), (Some(0), want.to_string()), "ネイティブの出力: {}", text(&n.stderr));
    // 範囲の外で拒まれたら、子に要る道を `[scope]` に足させる案内が標準エラーに出る (G14、決定 49)。
    assert!(text(&n.stderr).contains("ksn: process.spawn of /usr/bin/cat was refused (EACCES)") && text(&n.stderr).contains("[scope]"), "{}", text(&n.stderr));
    // 実行の時の PATH の先頭に同名の別の道具を置いても、ビルドの時に解決した絶対パスと違うので通らない。
    let fake = t.0.join("fake");
    fs::create_dir_all(&fake).unwrap();
    fs::write(fake.join("echo"), "#!/bin/sh\necho FAKE\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(fake.join("echo"), fs::Permissions::from_mode(0o755)).unwrap();
    let shadow = format!("{}:{}", fake.display(), path);
    let n = Command::new(&native).env("PATH", &shadow).current_dir(&t.0).output().unwrap();
    assert_ne!(n.status.code(), Some(0), "output の echo も拒まれて Err で終わるはず: {}\n{}", text(&n.stdout), text(&n.stderr));
    assert!(text(&n.stdout).starts_with("echo : denied\n/usr/bin/echo : ok\n"), "PATH の先頭の別の echo が通った: {}", text(&n.stdout));
    // 範囲を書いたパッケージは、照合しない木走査では走らない。
    let o = Command::new(exe()).args(["run", "--engine=tree"]).env("PATH", path).current_dir(&t.0).output().unwrap();
    let log = text(&o.stdout) + &text(&o.stderr);
    assert_ne!(o.status.code(), Some(0), "{log}");
    assert!(log.contains("do not enforce the [scope]"), "{log}");
}

/// bench/tasks/process_status の参照解は、範囲に使う道具を書けば `ksn test` が通り、空の範囲なら通らない。
#[test]
fn spawn_scope_lets_the_process_status_reference_pass_when_listed() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let src = format!(
        "{}\n{}",
        include_str!("../../bench/tasks/process_status/reference.ksn"),
        include_str!("../../bench/tasks/process_status/tests.ksn")
    )
    .replace("bench.", "t.");
    let t = Tmp::new("proc_scope_bench", &src);
    let toml = |scope: &str| scoped_toml(scope).replace("entry = \"t.main\"\n", "").replace("\"io.console.out\", ", "");
    fs::write(t.0.join("kasane.toml"), toml("[\"/bin/true\", \"/bin/false\"]")).unwrap();
    common::accept_root_scope(&t.0);
    let o = run(&["test"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}\n{}", text(&o.stdout), text(&o.stderr));
    fs::write(t.0.join("kasane.toml"), toml("[]")).unwrap();
    common::accept_root_scope(&t.0);
    let o = run(&["test"], &t.0);
    assert_ne!(o.status.code(), Some(0), "空の範囲で /bin/true が起動できた: {}", text(&o.stdout));
}
