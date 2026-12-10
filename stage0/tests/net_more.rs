//! `std.net` の追加分 (`TcpStream` のタイムアウト・shutdown・アドレス、`resolve`、`UdpSocket`) の試験。
//! 127.0.0.1 の上だけで動かす (外部のネットワークには接続しない)。木走査 (`ksn run`) と、LLVM のネイティブ
//! (`ksn build` の debug / release。`--release` でも退避を許さない) の出力が一致することを確かめる。

mod common;
#[path = "common/scratch.rs"]
mod scratch;

use common::*;

use std::fs;

const SRC: &str = include_str!("data/net_more.ksn");

/// `ksn build` でネイティブを作って走らせ、標準出力を返す。退避 (バンドル) は失敗とみなす (`--release` でも `--allow-bundle` を付けない)。
fn native_output(name: &str, release: bool) -> String {
    let t = Tmp::new(name, SRC);
    let cache = scratch::Scratch::at(format!("ksn_cache_netmore_{}_{}", std::process::id(), name));
    let mut c = std::process::Command::new(exe());
    c.arg("build").current_dir(&t.0).env("KSN_CACHE_DIR", &cache);
    if release {
        c.arg("--release");
    }
    let o = c.output().expect("spawn ksn build");
    let log = text(&o.stdout) + &text(&o.stderr);
    let _ = fs::remove_dir_all(&cache);
    assert_eq!(o.status.code(), Some(0), "ksn build が失敗:\n{}", log);
    assert!(!log.contains("skipped"), "ネイティブに下ろせず退避した (退避は許さない):\n{}", log);
    let kind = if release { "release" } else { "debug" };
    let p = t.0.join("target").join(kind).join(if cfg!(windows) { "t.exe" } else { "t" });
    assert!(crate::common::artifact_is_native(&p), "ネイティブの実行ファイルがない:\n{}", log);
    let o = std::process::Command::new(&p).current_dir(&t.0).output().expect("run native");
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    text(&o.stdout)
}

fn interp_output(name: &str) -> String {
    let t = Tmp::new(name, SRC);
    let o = run(&["run"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    text(&o.stdout)
}

/// 木走査の出力が期待どおり (タイムアウトは TimedOut、shutdown の EOF、UDP の往復、resolve)。
#[test]
fn std_net_more_interpreter_output_is_as_expected() {
    if !cfg!(unix) {
        return;
    }
    let out = interp_output("netm_interp");
    let has = |l: &str| assert!(out.lines().any(|x| x == l), "出力に `{}` がない:\n{}", l, out);
    // 相手と自分のアドレス (ポートは実行ごとに違うので、一致の判定だけを見る)
    has("client peer is listener: 1");
    has("server local is listener: 1");
    has("client local is server peer: 1");
    has("connect by name ok: 1");
    // タイムアウト: 何も届かない読み出しは TimedOut (kind 9)。code は EAGAIN (Linux の 11)。
    has("set_read_timeout ok: 1");
    assert!(out.lines().any(|l| l.starts_with("read timeout: kind 9 code ")), "TimedOut になっていない:\n{}", out);
    has("clear read timeout ok: 1");
    has("set_write_timeout ok: 1");
    // shutdown: 書きを閉じると相手の読みは 0 (EOF)。読みは閉じても書きは届く。
    has("client shutdown write ok: 1");
    has("server read after client shutdown: 0");
    has("server wrote: 4");
    has("client read: 4");
    has("client first byte: 112");
    has("client shutdown read ok: 1");
    has("client read after shutdown read: 0");
    // UDP の往復 (送り元の文字列も確かめる)
    has("udp sent: 5");
    has("udp received: 5");
    has("udp from is a: 1");
    has("udp reply sent: 4");
    has("udp reply received: 4");
    has("udp reply from is b: 1");
    // resolve: 数値の表記と localhost (IPv4 の 127.0.0.1 は必ず含まれる)
    has("numeric: 1");
    has("numeric: 127.0.0.1:80");
    has("localhost: 127.0.0.1:9");
}

/// 木走査と LLVM のネイティブ (debug / release) の出力が同じ。release は退避しない。
#[test]
fn std_net_more_agrees_between_interpreter_and_the_native_build() {
    if !cfg!(unix) {
        return;
    }
    let interp = interp_output("netm_agree_interp");
    assert_eq!(native_output("netm_agree_debug", false), interp, "debug のネイティブと木走査の出力が違う");
    assert_eq!(native_output("netm_agree_release", true), interp, "release のネイティブと木走査の出力が違う");
}

/// 新しい命令は KIR に下りる (`ksn kir` が検証を通り、`net.*` の命令を出す)。
#[test]
fn std_net_more_lowers_to_kir() {
    let t = Tmp::new("netm_kir", SRC);
    let mut all = String::new();
    for f in ["t.timeouts", "t.shutdowns", "t.udp", "t.udp_pair", "std.net.TcpStream.peer_addr", "std.net.resolve"] {
        let o = run(&["kir", f], &t.0);
        let out = text(&o.stdout) + &text(&o.stderr);
        assert_eq!(o.status.code(), Some(0), "{}: {}", f, out);
        all.push_str(&out);
    }
    for op in ["net.set_read_timeout", "net.shutdown", "net.peer_addr", "net.udp_bind", "net.udp_send_to", "net.udp_recv_from", "net.resolve"] {
        assert!(all.contains(op), "KIR に {} がない", op);
    }
}

/// G11 (段 1c の H5): `TcpListener` と `UdpSocket` を 600 回作って閉じ (使用中のポートへの bind・不正なアドレス・閉じた
/// 待ち受けへの connect の Err の道を含む)、記述子の上限 40 の下でも VM と debug のネイティブ (退避は失敗) が同じに走りきる。
#[cfg(unix)]
#[test]
fn listeners_and_udp_sockets_do_not_leak_descriptors_in_vm_and_native() {
    no_descriptor_leak_in_vm_and_native("g11_fd_net", include_str!("data/g11_fd_net.ksn"), &[], "net handles ok\n");
}

// ---- R2: [scope] の io.net.connect・io.net.listen の実行時の照合 (stage2-steps.md 3 章、細分化 4.3) ----

const SCOPE_SRC: &str = include_str!("data/net_scope.ksn");

/// 範囲つきのパッケージ (`scope` は `[scope]` の節)。範囲を書けば `[allow]` も要る (E9046 の対)。
fn scoped_pkg(name: &str, scope: &str) -> Tmp {
    let t = Tmp::new(name, SCOPE_SRC);
    let allow = "[allow]\nt = [\"io.console.out\", \"io.net.connect\", \"io.net.listen\"]\n\n";
    fs::write(t.0.join("kasane.toml"), TOML.replacen("[dependencies]", &format!("{}{}\n[dependencies]", allow, scope), 1)).unwrap();
    accept_root_scope(&t.0);
    t
}

fn scoped_vm(t: &Tmp) -> String {
    let o = run(&["run"], &t.0);
    let err = text(&o.stderr);
    assert!(o.status.code() == Some(0) && !err.contains("vm engine skipped"), "VM で動かなかった: {}{}", text(&o.stdout), err);
    text(&o.stdout)
}

fn scoped_native(t: &Tmp) -> String {
    let cache = scratch::Scratch::at(format!("ksn_cache_netscope_{}", std::process::id()));
    let o = std::process::Command::new(exe()).arg("build").current_dir(&t.0).env("KSN_CACHE_DIR", &cache).output().unwrap();
    let log = text(&o.stdout) + &text(&o.stderr);
    let _ = fs::remove_dir_all(&cache);
    let p = t.0.join("target").join("debug").join("t");
    assert!(artifact_is_native(&p), "ネイティブが作れなかった (退避は許さない): {}", log);
    let o = std::process::Command::new(&p).current_dir(&t.0).output().unwrap();
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    text(&o.stdout)
}

fn expect_lines(out: &str, want: &[&str]) {
    for w in want {
        assert!(out.lines().any(|l| l == *w), "出力に `{}` がない:\n{}", w, out);
    }
}

/// 名前は解決の前に照合し、IP は CIDR とポートの範囲で、IPv4 を写した IPv6 は IPv4 として照合する。listen は IP の字面だけ
/// (名前は InvalidInput)。send_to と resolve は呼び出しごと。VM と debug のネイティブで同じ出力。
#[test]
fn net_scope_confines_connect_listen_send_to_and_resolve() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let t = scoped_pkg("netscope", "[scope]\n\"io.net.connect\" = [\"127.0.0.0/8:1-65535\", \"localhost:1-65535\"]\n\"io.net.listen\" = [\"127.0.0.1:0\"]\n");
    let vm = scoped_vm(&t);
    expect_lines(
        &vm,
        &[
            "listen loopback port 0: ok",
            "connect loopback ip: ok",
            "connect localhost: ok",
            "connect LocalHost: ok",
            "listen any: denied",
            "listen fixed port: denied",
            "listen name: invalid",
            "listen bad port: invalid",
            "connect outside ip: denied",
            "connect mapped outside: denied",
            "connect compat: invalid",
            "connect other name: denied",
            "connect v6 loopback: denied",
            "connect no port: invalid",
            "udp bind loopback: ok",
            "udp send loopback: ok",
            "udp send outside: denied",
            "udp bind any: denied",
            "resolve localhost: ok",
            "resolve loopback ip: ok",
            "resolve other name: denied",
            "resolve outside ip: denied",
        ],
    );
    assert_eq!(scoped_native(&t), vm, "VM とネイティブの出力が違う");
}

/// 範囲が CIDR だけなら名前は解決せずに拒む (DNS の問い合わせを起こさない)。
#[test]
fn net_scope_with_only_cidrs_refuses_names() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let t = scoped_pkg("netscope_cidr", "[scope]\n\"io.net.connect\" = [\"127.0.0.0/8:1-65535\"]\n\"io.net.listen\" = [\"127.0.0.1:0\"]\n");
    let vm = scoped_vm(&t);
    expect_lines(&vm, &["connect loopback ip: ok", "connect localhost: denied", "resolve localhost: denied", "resolve loopback ip: ok"]);
    // 範囲が IP・CIDR だけのネイティブは seccomp で UDP の socket そのものを拒む (G14 の `sock udp`。w-g14net.md)。VM は宛先で照合する
    // ので UDP の行だけが違う (ネイティブは bind が OS の誤りになり、その先の送信は走らない)。UDP 以外の行は同じ。
    let native = scoped_native(&t);
    expect_lines(&native, &["udp bind loopback: os", "udp bind any: denied"]);
    let no_udp = |s: &str| s.lines().filter(|l| !l.starts_with("udp ")).collect::<Vec<_>>().join("\n");
    assert_eq!(no_udp(&native), no_udp(&vm), "UDP 以外の行で VM とネイティブの出力が違う");
}

/// 範囲を書かないパッケージは今までどおり (名前の listen も通る)。範囲を書いたパッケージは木走査の試験で照合なしに走らない。
#[test]
fn net_without_scope_is_unchanged_and_tree_walk_stops_with_scope() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let src = "fn t.main() -> () uses [alloc, io.console.out, io.net.listen] panics never\n    match std.net.listen(\"localhost:0\") {\n        Ok(l) => {\n            core.mem.drop(l.close())\n            core.mem.drop(std.io.print_line(\"listen name: ok\"))\n        }\n        Err(_e) => core.mem.drop(std.io.print_line(\"listen name: err\"))\n    }\nend t.main\n\ntest t.main.test_listen\n    match std.net.listen(\"127.0.0.1:0\") {\n        Ok(l) => core.mem.drop(l.close())\n        Err(_e) => core.mem.drop(1i32)\n    }\nend t.main.test_listen\n";
    let t = Tmp::new("netscope_none", src);
    let o = run(&["run"], &t.0);
    assert_eq!(text(&o.stdout), "listen name: ok\n", "{}", text(&o.stderr));
    let allow = "[allow]\nt = [\"io.console.out\", \"io.net.listen\"]\n\n[scope]\n\"io.net.listen\" = [\"127.0.0.1:0\"]\n\n";
    fs::write(t.0.join("kasane.toml"), TOML.replacen("[dependencies]", &format!("{}[dependencies]", allow), 1)).unwrap();
    accept_root_scope(&t.0);
    let o = run(&["run"], &t.0);
    assert_eq!(text(&o.stdout), "listen name: err\n", "{}", text(&o.stderr));
    let o = run(&["test", "--engine=tree"], &t.0);
    let log = text(&o.stdout) + &text(&o.stderr);
    assert_ne!(o.status.code(), Some(0), "{}", log);
    assert!(log.contains("do not enforce the [scope]"), "{}", log);
}

/// `unix:/絶対パス` の宛先 (パス名の UNIX ソケット)。範囲に書いたパスだけ通り、他のパス・`..`・相対・末尾の `/` は照合で拒む。
/// 範囲の外の TCP は拒まれたまま。VM とネイティブで同じ出力。
#[test]
fn net_scope_unix_socket_destinations() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let pid = std::process::id();
    let (sock, other) = (format!("/tmp/ksn_unix_{}.sock", pid), format!("/tmp/ksn_unix_other_{}.sock", pid));
    let src = include_str!("data/net_unix.ksn").replace("@SOCK@", &sock).replace("@OTHER@", &other);
    let t = Tmp::new("netunix", &src);
    let allow = "[allow]\nt = [\"io.console.out\", \"io.fs.write\", \"io.net.connect\", \"io.net.listen\"]\n\n";
    let scope = format!("[scope]\n\"io.fs.write\" = [\"/tmp\"]\n\"io.net.connect\" = [\"unix:{}\"]\n\"io.net.listen\" = [\"unix:{}\"]\n", sock, sock);
    fs::write(t.0.join("kasane.toml"), TOML.replacen("[dependencies]", &format!("{}{}\n[dependencies]", allow, scope), 1)).unwrap();
    accept_root_scope(&t.0);
    let vm = scoped_vm(&t);
    expect_lines(
        &vm,
        &[
            "unix listen: ok",
            "unix roundtrip: ok",
            "unix connect no listener: os",
            "unix connect other path: denied",
            "unix listen other path: denied",
            "unix connect dotdot: invalid",
            "unix connect relative: invalid",
            "unix connect trailing slash: invalid",
            "tcp still denied: denied",
        ],
    );
    assert_eq!(scoped_native(&t), vm, "VM とネイティブの出力が違う");
    let _ = fs::remove_file(&sock);
}
