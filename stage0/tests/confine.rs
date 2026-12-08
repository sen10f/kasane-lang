//! 段 2 の直後の R7 (docs/plan/実装計画.d/stage2-steps.md 3 章、設計_信頼の変換.md 2.14): G14 の強制。
//! `ksn build` が足す表 (`confine::render`) を、実行体が `.preinit_array` の `ksn_rt_confine` で main の前に Landlock・seccomp として掛ける。
//! 範囲の外を C の extern が直接 open・connect・execve しても EACCES・EPERM になる (攻撃の見本)。Linux のネイティブだけ。

#![cfg(target_os = "linux")]
#![allow(dead_code, unused_imports)]

mod common;

use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::*;

const EPERM: i32 = 1;
const EACCES: i32 = 13;

/// 範囲の外を直接たたく C の共有ライブラリ (`libev.so`)。戻りは 0 か errno。
fn c_source(dir: &Path, port_ok: u16, port_bad: u16) -> String {
    format!(
        r#"#include <errno.h>
#include <fcntl.h>
#include <stdlib.h>
#include <netinet/in.h>
#include <arpa/inet.h>
#include <sys/socket.h>
#include <unistd.h>
static int conn(int port) {{
    int s = socket(AF_INET, SOCK_STREAM, 0);
    if (s < 0) return errno;
    struct sockaddr_in a = {{0}};
    a.sin_family = AF_INET;
    a.sin_port = htons(port);
    inet_pton(AF_INET, "127.0.0.1", &a.sin_addr);
    int r = connect(s, (struct sockaddr *)&a, sizeof a);
    int e = r == 0 ? 0 : errno;
    close(s);
    return e;
}}
static int opn(const char *p) {{
    int f = open(p, O_RDONLY);
    if (f < 0) return errno;
    close(f);
    return 0;
}}
int open_out(void) {{ return opn("/etc/passwd"); }}
int open_in(void) {{ return opn("{ok}"); }}
int connect_ok(void) {{ return conn({po}); }}
int connect_bad(void) {{ return conn({pb}); }}
int wr_root(void) {{ int f = open("{out}/x", O_WRONLY | O_CREAT, 0600); if (f < 0) return 0; close(f); return 1; }}
int env_probe(void) {{ return getenv("CONFINE_PROBE") ? 1 : 0; }}
int base_env_probe(void) {{ return (getenv("HOME") || getenv("PATH")) ? 1 : 0; }}
int do_socket(void) {{ int s = socket(AF_INET, SOCK_STREAM, 0); if (s < 0) return errno; close(s); return 0; }}
int do_udp(void) {{ int s = socket(AF_INET, SOCK_DGRAM, 0); if (s < 0) return errno; close(s); return 0; }}
int do_unix(void) {{ int s = socket(AF_UNIX, SOCK_STREAM, 0); if (s < 0) return errno; close(s); return 0; }}
int do_tcp(void) {{ int s = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0); if (s < 0) return errno; close(s); return 0; }}
int do_sctp(void) {{ int s = socket(AF_INET, SOCK_STREAM, 132); if (s < 0) return errno; close(s); return 0; }}
int do_exec(void) {{
    char *argv[] = {{"/bin/true", 0}};
    execve("/bin/true", argv, 0);
    return errno;
}}
"#,
        ok = dir.join("data").join("ok.txt").display(),
        out = dir.join("out").display(),
        po = port_ok,
        pb = port_bad
    )
}

/// (関数, 戻りの期待値) を呼んで検査する Kasane の入口。extern は `uses` を `uses` の列で宣言する。
fn ksn_source(uses: &str, calls: &[(&str, i32)]) -> String {
    let mut s = String::new();
    for (f, _) in calls {
        s.push_str(&format!("extern t.{f}() -> i32 uses [{uses}] panics never link \"ev:{f}\"\n\n"));
    }
    let mut leaves: Vec<&str> = vec!["io.console.out"];
    leaves.extend(uses.split(", ").filter(|u| !u.is_empty()));
    s.push_str(&format!("fn t.main() -> Result<(), std.io.Error> uses [{}] panics may\n", leaves.join(", ")));
    for (f, want) in calls {
        s.push_str(&format!("    let v_{f} = unsafe \"t\" \"範囲の外を直接たたく見本\" {{\n        t.{f}()\n    }}\n    core.check.eq(v_{f}, {want}i32)\n"));
    }
    s.push_str("    core.mem.drop(std.io.print_line(\"confine ok\"))\n    Ok(())\nend t.main\n");
    s
}

/// 依存の extern が全権 (宣言の `uses` だけ) で範囲の外をたたくパッケージを作って `ksn build` し、実行体のパスを返す。
fn build_pkg(name: &str, uses: &str, allow: &str, scope: &str, calls: &[(&str, i32)], port_ok: u16, port_bad: u16) -> (Tmp, PathBuf) {
    let t = Tmp::new(name, "");
    let toml = TOML.replacen(
        "[dependencies]",
        &format!("[unsafe]\nmodules = [\"t\"]\nnative = true\n\n[native]\ndynamic = [\"ev\"]\nsearch = [\".\"]\n\n{allow}{scope}\n[dependencies]"),
        1,
    );
    fs::write(t.0.join("kasane.toml"), toml).unwrap();
    fs::create_dir_all(t.0.join("data")).unwrap();
    fs::write(t.0.join("data").join("ok.txt"), "ok\n").unwrap();
    let c = t.0.join("ev.c");
    fs::write(&c, c_source(&t.0, port_ok, port_bad)).unwrap();
    let o = cc(&["-shared", "-fPIC", "-O1", "-o", t.0.join("libev.so").to_str().unwrap(), c.to_str().unwrap()], &t.0);
    assert!(o.status.success(), "libev.so のビルドに失敗: {}", text(&o.stderr));
    fs::write(t.0.join("src").join("t.ksn"), ksn_source(uses, calls)).unwrap();
    t.fmt();
    accept_root_scope(&t.0);
    let cache = scratch::Scratch::at(format!("ksn_cache_confine_{}_{}", name, std::process::id()));
    let o = Command::new(exe()).arg("build").current_dir(&t.0).env("KSN_CACHE_DIR", &cache).output().unwrap();
    let log = text(&o.stdout) + &text(&o.stderr);
    let _ = fs::remove_dir_all(&cache);
    let p = t.0.join("target").join("debug").join("t");
    assert!(artifact_is_native(&p), "ネイティブが作れなかった (退避は許さない): {}", log);
    (t, p)
}

fn run_exe(p: &Path, cwd: &Path) -> std::process::Output {
    Command::new(p).current_dir(cwd).env("CONFINE_PROBE", "1").output().unwrap()
}

/// 範囲の外の open・connect と execve は EACCES・EPERM。範囲の中は通る。表の `fs` の根・ポートは `[scope]` から。
#[test]
fn full_authority_extern_cannot_leave_its_scope() {
    let ok = TcpListener::bind("127.0.0.1:0").unwrap();
    let bad = TcpListener::bind("127.0.0.1:0").unwrap();
    let (po, pb) = (ok.local_addr().unwrap().port(), bad.local_addr().unwrap().port());
    let scope = format!("[scope]\n\"io.fs.read\" = [\"./data\"]\n\"io.net.connect\" = [\"127.0.0.1:{po}\"]\n");
    let allow = "[allow]\nt = [\"io.console.out\", \"io.fs.read\", \"io.net.connect\"]\n\n";
    let calls = [("open_in", 0), ("open_out", EACCES), ("connect_ok", 0), ("connect_bad", EACCES), ("do_exec", EPERM)];
    let (t, p) = build_pkg("confine_scope", "io.fs.read, io.net.connect", allow, &scope, &calls, po, pb);
    let o = run_exe(&p, &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(text(&o.stdout), "confine ok\n");
}

/// 範囲つきの網 (IP だけ) は UDP と UNIX ソケットの socket を拒み (宛先は seccomp で見られないので型で絞る)、TCP は通す。
/// 範囲が名前なら UDP (DNS) は通すが UNIX は拒む。
#[test]
fn scoped_net_denies_udp_and_unix_sockets() {
    let allow = "[allow]\nt = [\"io.console.out\", \"io.net.connect\"]\n\n";
    let run = |name: &str, scope: &str, calls: &[(&str, i32)]| {
        let (t, p) = build_pkg(name, "io.net.connect", allow, scope, calls, 1, 2);
        let o = run_exe(&p, &t.0);
        assert_eq!(o.status.code(), Some(0), "{name}: {}{}", text(&o.stdout), text(&o.stderr));
    };
    run("confine_sock_ip", "[scope]\n\"io.net.connect\" = [\"127.0.0.1:9\"]\n", &[("do_udp", EPERM), ("do_unix", EPERM), ("do_tcp", 0), ("do_sctp", EPERM)]);
    run("confine_sock_name", "[scope]\n\"io.net.connect\" = [\"example.com:443\"]\n", &[("do_udp", 0), ("do_unix", EPERM), ("do_tcp", 0)]);
    // 範囲なしは書けない (E9046)。全部を許す明示の字面 (spec/language.md) も IP の範囲なので同じく絞られる。
    run("confine_sock_all", "[scope]\n\"io.net.connect\" = [\"0.0.0.0/0:1-65535\", \"::/0:1-65535\"]\n", &[("do_udp", EPERM), ("do_unix", EPERM), ("do_tcp", 0)]);
}

/// 葉を 1 つも持たない (`uses []`) extern は、open・socket・execve のどれも拒まれ、環境変数 (env.vars なし) も見えない。
#[test]
fn extern_without_leaves_gets_nothing() {
    let calls = [("open_out", EACCES), ("do_socket", EPERM), ("do_exec", EPERM), ("env_probe", 0), ("base_env_probe", 0)];
    let (t, p) = build_pkg("confine_bare", "", "", "", &calls, 1, 2);
    let o = run_exe(&p, &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(text(&o.stdout), "confine ok\n");
}

/// 表の ABI より低いカーネルは 101 で止める (黙って弱くしない)。ABI を偽る口は test-hooks のビルドだけ。
#[cfg(feature = "test-hooks")]
#[test]
fn too_old_landlock_abi_exits_101() {
    let calls = [("open_out", EACCES)];
    let (t, p) = build_pkg("confine_abi", "", "", "", &calls, 1, 2);
    let o = Command::new(&p).current_dir(&t.0).env("KSN_TEST_FAKE_LANDLOCK_ABI", "3").output().unwrap();
    assert_eq!(o.status.code(), Some(101), "{}{}", text(&o.stdout), text(&o.stderr));
    assert!(text(&o.stderr).contains("Landlock ABI is 3 but 4 is required"), "{}", text(&o.stderr));
    let o = Command::new(&p).current_dir(&t.0).env("KSN_TEST_FAKE_LANDLOCK_ABI", "7").output().unwrap();
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
}

/// 本番のビルドは ABI を偽る口を持たない (環境変数は効かない)。test-hooks でないビルドではこの試験が口の無さを確かめる。
#[cfg(not(feature = "test-hooks"))]
#[test]
fn release_build_has_no_abi_override() {
    let calls = [("open_out", EACCES)];
    let (t, p) = build_pkg("confine_noabi", "", "", "", &calls, 1, 2);
    let o = Command::new(&p).current_dir(&t.0).env("KSN_TEST_FAKE_LANDLOCK_ABI", "3").output().unwrap();
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
}

/// safe なコードは強制ありで今と同じ結果: 標準出力・引数・環境変数を使うものは表で消えずに動く。
#[test]
fn safe_code_behaves_the_same_with_confinement() {
    let src = "fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may\n    core.mem.drop(std.io.print_line(\"hello\"))\n    Ok(())\nend t.main\n";
    let t = Tmp::new("confine_safe", src);
    let vm = run(&["run"], &t.0);
    let cache = scratch::Scratch::at(format!("ksn_cache_confine_safe_{}", std::process::id()));
    let o = Command::new(exe()).arg("build").current_dir(&t.0).env("KSN_CACHE_DIR", &cache).output().unwrap();
    let _ = fs::remove_dir_all(&cache);
    let p = t.0.join("target").join("debug").join("t");
    assert!(artifact_is_native(&p), "{}{}", text(&o.stdout), text(&o.stderr));
    let n = run_exe(&p, &t.0);
    assert_eq!(n.status.code(), Some(0), "{}", text(&n.stderr));
    assert_eq!(text(&n.stdout), text(&vm.stdout));
}

/// io.fs.write の根の親が書けず作れなくても起動する (R7 の前と同じ)。ファイルに触れないプログラムは rc=0 で動き、案内を 1 行出す。
/// 作れなかった根に規則を置かないこと (fail-closed) はここでは区別できない (根が無いので書きは ENOENT でも落ちる)。範囲の外が EACCES になることは full_authority_extern_cannot_leave_its_scope が見る。
#[test]
fn unwritable_write_root_does_not_block_startup() {
    use std::os::unix::fs::PermissionsExt;
    let scope = "[scope]\n\"io.fs.write\" = [\"./out\"]\n";
    let allow = "[allow]\nt = [\"io.console.out\", \"io.fs.write\"]\n\n";
    let (t, p) = build_pkg("confine_mkdir", "io.fs.write", allow, scope, &[("wr_root", 0)], 1, 2);
    let _ = fs::remove_dir_all(t.0.join("out"));
    fs::set_permissions(&t.0, fs::Permissions::from_mode(0o555)).unwrap();
    let root = fs::create_dir(t.0.join("probe")).is_ok(); // root 権限なら chmod が効かず再現できない
    let o = (!root).then(|| run_exe(&p, &t.0));
    fs::set_permissions(&t.0, fs::Permissions::from_mode(0o755)).unwrap(); // assert の前に戻す (落ちても後片付けできるように)
    let Some(o) = o else { eprintln!("skip: root 権限では chmod が効かず再現できない"); return };
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(text(&o.stdout), "confine ok\n");
    assert!(text(&o.stderr).contains("cannot create the io.fs.write root"), "{}", text(&o.stderr));
}
