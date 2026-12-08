//! 段 2 の直後の R1 (docs/plan/実装計画.d/stage2-steps.md の 3 章、設計_エフェクトの細分化.md 4.3):
//! 根の kasane.toml の `[scope]` の io.fs.read・io.fs.write を実行時に照合する。照合は std.fs の入口の Kasane の本体 1 つで、
//! 範囲の外は PermissionDenied、根の下は根の Dir からの beneath の開き方 (読みは木の中の symlink を辿り、書きは辿らない)、
//! procfs・sysfs・/dev は根の下に含めない。VM (`ksn run`) と LLVM の debug のネイティブで同じ出力・同じ結果になること。

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn exe() -> &'static str {
    env!("CARGO_BIN_EXE_ksn")
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).replace("\r\n", "\n")
}

fn run(args: &[&str], cwd: &Path) -> Output {
    let mut c = Command::new(exe());
    c.args(args).current_dir(cwd);
    bounded(c)
}

/// 300 秒で打ち切って走らせる (FIFO を開いて止まる回帰で試験全体が止まらないように)。出力は小さいのでパイプは詰まらない。
fn bounded(mut c: Command) -> Output {
    use std::process::Stdio;
    let mut ch = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("spawn");
    for _ in 0..3000 {
        if ch.try_wait().unwrap().is_some() {
            return ch.wait_with_output().unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let _ = ch.kill();
    panic!("300 秒で終わらなかった: {:?}", c);
}

const HEAD: &str = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"t.main\"\n\n[allow]\nt = [\"io.console.out\", \"io.fs.read\", \"io.fs.write\"]\n\n";

/// 結果を `ラベル: ok` か `ラベル: <誤りの種類>` の 1 行で出す補助。
const SAY: &str = r#"fn t.say(label: &str, text: &str) -> () uses [alloc, io.console.out] panics never
    let mut s = alloc.string.String.new(std.alloc.SYSTEM)
    core.mem.drop(s.push_str(label))
    core.mem.drop(s.push_str(": "))
    core.mem.drop(s.push_str(text))
    core.mem.drop(std.io.print_line(s.as_str()))
end t.say

fn t.kind(e: std.io.Error) -> &'static str uses [] panics never
    if e.kind == std.io.ErrorKind.PermissionDenied {
        "denied"
    } else if e.kind == std.io.ErrorKind.InvalidInput {
        "invalid"
    } else if e.kind == std.io.ErrorKind.NotFound {
        "notfound"
    } else {
        "os"
    }
end t.kind

fn t.unit(label: &str, r: Result<(), std.io.Error>) -> () uses [alloc, io.console.out] panics never
    match r {
        Ok(_u) => t.say(label, "ok")
        Err(e) => t.say(label, t.kind(e))
    }
end t.unit

fn t.read(label: &str, path: &str) -> () uses [alloc, io.console.out, io.fs.read] panics never
    match std.fs.open(path) {
        Ok(f) => {
            t.say(label, "ok")
            core.mem.drop(f.close())
        }
        Err(e) => t.say(label, t.kind(e))
    }
end t.read

fn t.write(label: &str, path: &str, append: bool) -> () uses [alloc, io.console.out, io.fs.write] panics never
    let r = if append {
        std.fs.open_append(path)
    } else {
        std.fs.create(path)
    }
    match r {
        Ok(f) => {
            let mut file = f
            match file.write(b"hi") {
                Ok(_n) => t.say(label, "ok")
                Err(e) => t.say(label, t.kind(e))
            }
            core.mem.drop(file.close())
        }
        Err(e) => t.say(label, t.kind(e))
    }
end t.write
"#;

/// 範囲: 読みは `./data` と `./out`、書きは `./out` と `./w`。`./out` は起動時に無い。
const MAIN: &str = r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, io.fs.read, io.fs.write] panics never
    t.read("read in", "data/a.txt")
    t.read("read nested", "./data/sub/../a.txt")
    t.read("read out", "secret.txt")
    t.read("read abs out", "/etc/passwd")
    t.read("read dotdot", "data/../secret.txt")
    t.read("read symlink out", "data/link_out")
    t.read("read symlink in", "data/link_in")
    t.read("read missing", "data/none.txt")
    if std.fs.exists("data/a.txt") {
        t.say("exists in", "true")
    }
    if !std.fs.exists("secret.txt") {
        t.say("exists out", "false")
    }
    match std.fs.metadata("data/a.txt") {
        Ok(md) => if md.size == 5u64 {
            t.say("metadata in", "ok")
        }
        Err(e) => t.say("metadata in", t.kind(e))
    }
    match std.fs.metadata("secret.txt") {
        Ok(_md) => t.say("metadata out", "ok")
        Err(e) => t.say("metadata out", t.kind(e))
    }
    t.write("create out", "secret2.txt", false)
    t.write("create read root", "data/new.txt", false)
    t.write("create symlink out", "w/link_out", false)
    t.write("append symlink out", "w/link_out", true)
    t.unit("create root", std.fs.create_dir("out"))
    t.write("create in", "out/x.txt", false)
    t.write("append in", "out/x.txt", true)
    t.unit("create_dir_all", std.fs.create_dir_all("out/a/b"))
    t.unit("rename in", std.fs.rename("out/x.txt", "out/y.txt"))
    t.unit("rename out", std.fs.rename("out/y.txt", "moved.txt"))
    t.unit("rename from out", std.fs.rename("secret.txt", "out/stolen.txt"))
    t.unit("remove out", std.fs.remove_file("secret.txt"))
    t.unit("remove dir out", std.fs.remove_dir("data/sub"))
    t.unit("write_atomic in", std.fs.write_atomic("out/w.txt", b"z"))
    match std.fs.read_dir("out") {
        Ok(v) => if v.len() == 3usize {
            t.say("read_dir in", "ok")
        } else {
            t.say("read_dir in", "count")
        }
        Err(e) => t.say("read_dir in", t.kind(e))
    }
    match std.fs.read_dir(".") {
        Ok(_v) => t.say("read_dir out", "ok")
        Err(e) => t.say("read_dir out", t.kind(e))
    }
    t.unit("remove in", std.fs.remove_file("out/y.txt"))
    t.unit("remove dir in", std.fs.remove_dir("out/a/b"))
    match std.fs.Dir.open("data/sub") {
        Ok(d) => {
            t.say("dir open in", "ok")
            core.mem.drop(d.close())
        }
        Err(e) => t.say("dir open in", t.kind(e))
    }
    match std.fs.WriteDir.open("data") {
        Ok(d) => {
            t.say("write dir open read root", "ok")
            core.mem.drop(d.close())
        }
        Err(e) => t.say("write dir open read root", t.kind(e))
    }
    Ok(())
end t.main
"#;

/// 範囲が `"/"` でも procfs・sysfs・/dev は含まない。
const PROC_MAIN: &str = r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, io.fs.read, io.fs.write] panics never
    t.read("root passwd", "/etc/passwd")
    t.read("proc environ", "/proc/self/environ")
    t.read("proc dir", "/proc")
    t.read("sys", "/sys/kernel/mm")
    t.read("dev null", "/dev/null")
    t.write("dev write", "/dev/null", true)
    Ok(())
end t.main
"#;

struct Pkg(PathBuf);

impl Drop for Pkg {
    fn drop(&mut self) {
        if !std::thread::panicking() && std::env::var("KSN_KEEP_TMP").map(|v| v != "1").unwrap_or(true) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

fn pkg(name: &str, scope: &str, main: &str) -> Pkg {
    let d = std::env::temp_dir().join(format!("ksn_scopefs_{}_{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join("src")).unwrap();
    fs::write(d.join("kasane.toml"), format!("{}{}\n[dependencies]\n", HEAD, scope)).unwrap();
    fs::write(d.join("kasane.lock"), "version = 1\n").unwrap();
    fs::write(d.join("src").join("t.ksn"), format!("{}\n{}", SAY, main)).unwrap();
    let _ = run(&["fmt"], &d);
    common::accept_root_scope(&d);
    fs::write(d.join("secret.txt"), "secret").unwrap();
    fs::create_dir_all(d.join("data").join("sub")).unwrap();
    fs::create_dir_all(d.join("w")).unwrap();
    fs::write(d.join("data").join("a.txt"), "hello").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink("../secret.txt", d.join("data").join("link_out")).unwrap();
        symlink("a.txt", d.join("data").join("link_in")).unwrap();
        symlink("../secret.txt", d.join("w").join("link_out")).unwrap();
    }
    Pkg(d)
}

const SCOPE: &str = "[scope]\n\"io.fs.read\" = [\"./data\", \"./out\"]\n\"io.fs.write\" = [\"./out\", \"./w\"]\n";
const SCOPE_ALL: &str = "[scope]\n\"io.fs.read\" = [\"/\"]\n\"io.fs.write\" = [\"/dev\"]\n";

fn vm_output(p: &Pkg) -> String {
    let o = run(&["run"], &p.0);
    let err = text(&o.stderr);
    assert!(o.status.code() == Some(0) && !err.contains("vm engine skipped"), "VM で動かなかった: {}{}", text(&o.stdout), err);
    text(&o.stdout)
}

/// LLVM の debug のネイティブを作る。退避 (バンドル) は失敗とみなす。
fn native_build(p: &Pkg) -> PathBuf {
    let cache = std::env::temp_dir().join(format!("ksn_scopefs_cache_{}", std::process::id()));
    let o = Command::new(exe()).arg("build").current_dir(&p.0).env("KSN_CACHE_DIR", &cache).output().unwrap();
    let log = text(&o.stdout) + &text(&o.stderr);
    let _ = fs::remove_dir_all(&cache);
    let bin = p.0.join("target").join("debug").join("t");
    assert!(common::artifact_is_native(&bin), "ネイティブが作れなかった (退避は許さない): {}", log);
    bin
}

fn native_output(p: &Pkg) -> String {
    native_run(p, &native_build(p))
}

fn native_run(p: &Pkg, bin: &Path) -> String {
    let mut c = Command::new(bin);
    c.current_dir(&p.0);
    let o = bounded(c);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    // R7: 強制ありのネイティブは起動前に io.fs.write の根を作る (Landlock は後から作れない)。根そのものの create_dir は AlreadyExists (os) になる。
    text(&o.stdout).replace("create root: os\n", "create root: ok\n").replace("mkdir root: os\n", "mkdir root: ok\n")
}

fn check_scoped(p: &Pkg, out: &str) {
    let want = [
        "read in: ok",
        "read nested: ok",
        "read out: denied",
        "read abs out: denied",
        "read dotdot: denied",
        "read symlink out: os",
        "read symlink in: ok",
        "read missing: notfound",
        "exists in: true",
        "exists out: false",
        "metadata in: ok",
        "metadata out: denied",
        "create out: denied",
        "create read root: denied",
        "create symlink out: os",
        "append symlink out: os",
        "create root: ok",
        "create in: ok",
        "append in: ok",
        "create_dir_all: ok",
        "rename in: ok",
        "rename out: denied",
        "rename from out: denied",
        "remove out: denied",
        "remove dir out: denied",
        "write_atomic in: ok",
        "read_dir in: ok",
        "read_dir out: denied",
        "remove in: ok",
        "remove dir in: ok",
        "dir open in: ok",
        "write dir open read root: denied",
    ];
    let got: Vec<&str> = out.lines().collect();
    assert_eq!(got, want, "出力:\n{}", out);
    assert_eq!(fs::read_to_string(p.0.join("secret.txt")).unwrap(), "secret", "範囲の外のファイルが書き換わった");
    for f in ["secret2.txt", "data/new.txt", "moved.txt", "out/stolen.txt", "out/y.txt"] {
        assert!(!p.0.join(f).exists(), "{} があってはいけない", f);
    }
    assert_eq!(fs::read_to_string(p.0.join("out/w.txt")).unwrap(), "z");
    assert!(p.0.join("out/a").is_dir() && !p.0.join("out/a/b").exists());
}

/// 範囲の外の open・create・remove・rename が同じ Err (PermissionDenied)、`..` と木の外への symlink での脱出が Err、
/// 起動時に無い `./out` を後から作って書けることを、VM と LLVM の debug のネイティブで確かめる。
#[test]
fn fs_scope_confines_reads_and_writes_in_vm_and_native() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let vm = pkg("vm", SCOPE, MAIN);
    let out_vm = vm_output(&vm);
    check_scoped(&vm, &out_vm);
    let nat = pkg("native", SCOPE, MAIN);
    let out_nat = native_output(&nat);
    check_scoped(&nat, &out_nat);
    assert_eq!(out_nat, out_vm, "debug のネイティブと VM の出力が違う");
}

/// `"/"` を許しても /proc・/sys・/dev は根の下に含めない (明示で書いた `/dev` の下は使える)。
#[test]
fn fs_scope_root_excludes_proc_sys_and_dev() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let want = "root passwd: ok\nproc environ: denied\nproc dir: denied\nsys: denied\ndev null: denied\ndev write: ok\n";
    let vm = pkg("procvm", SCOPE_ALL, PROC_MAIN);
    assert_eq!(vm_output(&vm), want);
    let nat = pkg("procnative", SCOPE_ALL, PROC_MAIN);
    assert_eq!(native_output(&nat), want);
}

/// 範囲を書かないパッケージは今までどおり (照合しない)。
#[test]
fn fs_without_scope_is_unchanged() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let src = "fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, io.fs.read, io.fs.write] panics never\n    t.read(\"read out\", \"secret.txt\")\n    t.write(\"create out\", \"secret2.txt\", false)\n    Ok(())\nend t.main\n";
    let d = pkg("none", "", src);
    let toml = fs::read_to_string(d.0.join("kasane.toml")).unwrap();
    fs::write(d.0.join("kasane.toml"), toml.replace("[allow]\nt = [\"io.console.out\", \"io.fs.read\", \"io.fs.write\"]\n\n", "")).unwrap();
    assert_eq!(vm_output(&d), "read out: ok\ncreate out: ok\n");
}

/// 範囲つきの stat (exists・metadata) は FIFO で止まらず、読み権の無いファイルも「ある」、木の中の symlink は辿る。
/// 書きの親の解決は成分単位で、`...` は根ではなく名前 (ネイティブの parent_beneath)。
const STAT_MAIN: &str = r#"fn t.yes(label: &str, b: bool) -> () uses [alloc, io.console.out] panics never
    if b {
        t.say(label, "true")
    } else {
        t.say(label, "false")
    }
end t.yes

fn t.meta(label: &str, path: &str) -> () uses [alloc, io.console.out, io.fs.read] panics never
    match std.fs.metadata(path) {
        Ok(_md) => t.say(label, "ok")
        Err(e) => t.say(label, t.kind(e))
    }
end t.meta

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, io.fs.read, io.fs.write] panics never
    t.yes("exists fifo", std.fs.exists("data/fifo"))
    t.meta("metadata fifo", "data/fifo")
    t.yes("exists noread", std.fs.exists("data/noread.txt"))
    t.meta("metadata noread", "data/noread.txt")
    t.yes("exists link in", std.fs.exists("data/link_in"))
    t.yes("exists link out", std.fs.exists("data/link_out"))
    t.unit("mkdir root", std.fs.create_dir("out"))
    t.unit("mkdir dots", std.fs.create_dir("out/..."))
    t.unit("mkdir under dots", std.fs.create_dir("out/.../d"))
    Ok(())
end t.main
"#;

#[test]
fn fs_scope_stat_uses_path_open_and_dots_are_names() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let want = "exists fifo: true\nmetadata fifo: ok\nexists noread: true\nmetadata noread: ok\nexists link in: true\nexists link out: false\nmkdir root: ok\nmkdir dots: ok\nmkdir under dots: ok\n";
    for (name, native) in [("statvm", false), ("statnative", true)] {
        let p = pkg(name, SCOPE, STAT_MAIN);
        // ksn build はパッケージの木のファイルを開くので、FIFO はビルドの後に作る。
        let bin = if native { Some(native_build(&p)) } else { None };
        let fifo = p.0.join("data").join("fifo");
        assert!(Command::new("mkfifo").arg(&fifo).status().unwrap().success());
        let noread = p.0.join("data").join("noread.txt");
        fs::write(&noread, "x").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&noread, fs::Permissions::from_mode(0o200)).unwrap();
        }
        let out = match &bin {
            Some(b) => native_run(&p, b),
            None => vm_output(&p),
        };
        assert_eq!(out, want, "{}", name);
        assert!(p.0.join("out/.../d").is_dir() && !p.0.join("out/d").exists(), "{}: `...` の下ではなく根に作った", name);
    }
}

/// 範囲を書いたパッケージは、run_entry を通らない木走査の道 (`ksn test --engine=tree`) でも照合なしに走らない。
#[test]
fn fs_scope_stops_tree_walk_tests() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let src = "fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, io.fs.read] panics never\n    t.read(\"read out\", \"secret.txt\")\n    Ok(())\nend t.main\n\ntest t.main.test_read_out\n    match std.fs.open(\"secret.txt\") {\n        Ok(f) => core.mem.drop(f.close())\n        Err(_e) => core.mem.drop(1i32)\n    }\nend t.main.test_read_out\n";
    let p = pkg("tree", SCOPE, src);
    let o = run(&["test", "--engine=tree"], &p.0);
    let log = text(&o.stdout) + &text(&o.stderr);
    assert_ne!(o.status.code(), Some(0), "{}", log);
    assert!(log.contains("do not enforce the [scope]"), "{}", log);
}

/// `ksn kir --run/--native` は範囲の表を下ろしに使わないので、範囲を書いたパッケージでは実行しない。
#[test]
fn fs_scope_stops_kir_run() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let p = pkg("kir", SCOPE, MAIN);
    for mode in ["--run", "--native"] {
        let o = run(&["kir", "t.main", mode], &p.0);
        let err = text(&o.stderr);
        assert_eq!(o.status.code(), Some(101), "{}: {}{}", mode, text(&o.stdout), err);
        assert!(err.contains("do not enforce the [scope]"), "{}", err);
    }
}

/// std.display (フォントと PNG の書き出し) と std.tls (証明書・鍵・CA のファイル) は C の側がパスを開くので、
/// std.fs の範囲を通せない。範囲があればパスが範囲の中でも開かずに拒む (閉じた側)。範囲が無ければ今までどおり。
const C_PATH_MAIN: &str = r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, io.fs.read, io.fs.write] panics never
    match std.tls.TlsAcceptor.load("data/a.txt", "data/a.txt") {
        Ok(a) => {
            a.close()
            t.say("tls load", "ok")
        }
        Err(std.tls.Error.Io(e)) => t.say("tls load", t.kind(e))
        Err(_e) => t.say("tls load", "load")
    }
    let px = [0u8; 4]
    match std.display.png_write("out/x.png", 1i32, 1i32, &px) {
        Ok(_u) => t.say("png", "ok")
        Err(_e) => t.say("png", "failed")
    }
    if std.display.line_height("data/a.txt", 0u32, 12.0f32) == 12.0f32 {
        t.say("font", "unread")
    }
    Ok(())
end t.main
"#;

#[test]
fn fs_scope_refuses_paths_opened_by_c_in_display_and_tls() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let p = pkg("cpath", SCOPE, C_PATH_MAIN);
    fs::create_dir_all(p.0.join("out")).unwrap();
    assert_eq!(vm_output(&p), "tls load: denied\npng: failed\nfont: unread\n");
    assert!(!p.0.join("out/x.png").exists());
    let n = pkg("cpath_none", "", C_PATH_MAIN);
    let toml = fs::read_to_string(n.0.join("kasane.toml")).unwrap();
    fs::write(n.0.join("kasane.toml"), toml.replace("[allow]\nt = [\"io.console.out\", \"io.fs.read\", \"io.fs.write\"]\n\n", "")).unwrap();
    fs::create_dir_all(n.0.join("out")).unwrap();
    assert_eq!(vm_output(&n), "tls load: load\npng: ok\nfont: unread\n");
}
