//! 段 2 の直後の R6 (docs/plan/実装計画.d/stage2-steps.md 3 章、設計_信頼の変換.md 2.14): G14 の表を作る純粋な関数。
//! 効果の和・根の `[scope]` (`allow_scope` の fs・spawn の表と範囲の正規形)・基本表 (細分化 5.1)・葉が含む操作の表 (5.3) から、
//! Landlock の規則 (io.fs.* の根ごとの権利・io.net.* の TCP のポート) と seccomp の拒否表 (葉ごとの拒否と常に拒む表) を作る。
//! 許可表の方式は採らない (glibc の版でシステムコールが変わると誤って止まるため)。表は版つきで、`render` の文面の hash を
//! `.ksn-trust` の `confine` に書く (段 3 で証明書へ移す)。差し込み (`.preinit_array`) は R7 で、ここは表を作るだけ。

use std::collections::BTreeSet;
use std::fmt::Write as _;

use sha2::{Digest, Sha256};
use toml::Value;

use crate::allow_scope::{self, Item};

/// 表の版。規則・拒否表・文面の形を変えたら上げる。
pub const CONFINE_VERSION: u32 = 3;
/// 要る Landlock の ABI の下限 (TCP のポートを絞れる ABI 4)。
pub const CONFINE_ABI: u32 = 4;

/// 常に拒む (信頼の変換 2.14)。pidfd_getfd は ptrace と同じ検査で他プロセスの fd を複製できるので拒む (pidfd_open は fd を得るだけで単独では害が無いので残す)。
pub const ALWAYS_DENY: &[&str] = &[
    "ptrace", "process_vm_readv", "process_vm_writev", "pidfd_getfd", "io_uring_setup", "bpf", "mount", "unshare", "setns",
    "kexec_load", "kexec_file_load", "init_module", "finit_module", "perf_event_open",
];

/// 葉のどれも無いときに拒む (葉の集合, 拒むシステムコール)。io.display は UNIX ソケットで表示サーバへつなぐので socket を残す。
pub(crate) const DENY_WITHOUT: &[(&[&str], &[&str])] = &[
    (&["process.spawn"], &["execve", "execveat"]),
    (&["io.net.connect", "io.net.listen", "io.display"], &["socket"]),
];

/// 実行時の基本表 (細分化 5.1) のうち読みが要るもの: link のライブラリ・動的リンカの読み。
/// 標準の道の外の dlopen は `add_native_dirs` が足す。
const LIB_DIRS: &[&str] = &["/lib", "/lib64", "/usr/lib", "/usr/lib64", "/etc/ld.so.cache"];
/// process.spawn に範囲が無いときの標準の実行ファイルの置き場 (読み・実行)。
const EXEC_DIRS: &[&str] = &["/bin", "/usr/bin", "/usr/local/bin", "/sbin", "/usr/sbin"];
/// env.vars が無くても残す環境変数 (子へ渡す基本の組。sysrt.c の `ksn_child_env_base` と同じ。libc の TZ・LANG などもここ)。
const BASE_ENV: &[&str] = &["PATH", "HOME", "LANG", "LC_ALL", "LC_CTYPE", "TZ", "TMPDIR", "TERM"];
/// 葉が含む操作 (細分化 5.3) のうち絞れる道。(葉, 権利, 道)。process.spawn は子の共有ライブラリの道 (改修計画 :490)。
const LEAF_PATHS: &[(&str, &str, &str)] = &[
    ("io.net.connect", "r", "/etc/resolv.conf"),
    ("io.net.connect", "r", "/etc/hosts"),
    ("io.net.connect", "r", "/etc/nsswitch.conf"),
    ("io.net.connect", "r", "/etc/host.conf"),
    ("io.net.connect", "r", "/etc/gai.conf"),
    ("io.net.connect", "r", "/etc/ssl"),
    ("io.net.connect", "r", "/etc/pki"),
    ("io.net.connect", "r", "/etc/ca-certificates"),
    ("io.net.connect", "r", "/usr/share/ca-certificates"),
    ("rand", "r", "/dev/urandom"),
    ("process.spawn", "rx", "/lib"),
    ("process.spawn", "rx", "/lib64"),
    ("process.spawn", "rx", "/usr/lib"),
    ("process.spawn", "rx", "/usr/lib64"),
    ("io.display", "rw", "/dev/dri"),
    ("io.display", "rw", "/dev/shm"),
    ("io.display", "rw", "/tmp/.X11-unix"),
    ("io.display", "rw", "/run/user"),
    ("io.display", "r", "/sys/class/drm"),
    ("io.display", "r", "/usr/share"),
    ("io.display", "r", "/etc/fonts"),
];

/// 網の規則。`Any` は葉があって `[scope]` のキーが無い (絞らない)。`Ports` は TCP のポートの範囲 (空なら全部拒む)。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Net {
    Any,
    Ports(Vec<(u16, u16)>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// (絶対パス, 権利の文字 `r`・`w`・`x` の組)。`/` は根そのもの。道の順。
    pub fs: Vec<(String, String)>,
    /// 起動時に作る io.fs.write の根 (無い根は mkdirat。`/` を除く)。
    pub mkdirs: Vec<String>,
    pub connect: Net,
    pub listen: Net,
    pub deny: Vec<&'static str>,
    /// socket の引数 (domain・type) で拒む組 (seccomp は sockaddr の中身を見られないので、宛先でなく socket の型で絞る)。
    /// `unix` = AF_UNIX を拒む、`udp` = AF_INET・AF_INET6 の TCP 以外 (UDP・SCTP・MPTCP など。protocol も照らす) を拒む、
    /// `inet` = AF_INET・AF_INET6 を全部拒む (表示の葉だけで網の葉が無いとき。画面に要るのは UNIX ソケットだけ)。
    pub deny_sock: Vec<&'static str>,
    pub clear_args: bool,
    pub clear_env: bool,
    /// `clear_env` でも残す環境変数 (`=名前` か `*前置き`。基本の組と、根の `[scope]` の env.vars は子に渡るので残す)。
    pub keep_env: Vec<String>,
    pub null_stdin: bool,
    pub null_stdout: bool,
}

/// 根のパッケージと依存の uses (関数と extern の宣言) の和 (葉だけ)。lock の `effects` の `verified`・`declared` と同じ材料で、
/// 非公開の入口の uses も含める (強制は 1 プロセスに表 1 つなので、実際に起きうる葉の上界を取る)。
/// `with_tests`: `ksn test` のネイティブ用。試験の本体は `uses` を書かず (効果は本体から求まる)、利用者の道具が何を使うかも
/// 試験の中身次第なので、葉は全部あるものとする。強制が残るのは `[scope]` のキーがある葉の根と常に拒む表 (R5 と同じく範囲は R1〜R4 の実行時の照合が主)。
pub fn effect_sum<'a>(pkgs: impl IntoIterator<Item = &'a crate::project::Package>, with_tests: bool) -> BTreeSet<String> {
    if with_tests {
        return crate::effects::leaves(crate::effects::EFFECT_TABLE_VERSION).into_iter().map(String::from).collect();
    }
    pkgs.into_iter()
        .flat_map(|p| p.sources.iter().filter(|s| !s.is_test).flat_map(|s| s.defs.iter()))
        .filter(|d| d.kw == "fn" || d.kw == "extern")
        .flat_map(|d| d.uses.iter())
        .filter(|u| crate::effects::row(u).is_some_and(|r| r.v2 == crate::effects::Role::Leaf))
        .cloned()
        .collect()
}

fn is_ip_host(h: &str) -> bool {
    let h = h.split('/').next().unwrap_or(h).trim_matches(['[', ']']);
    h.parse::<std::net::IpAddr>().is_ok()
}

fn is_unix(s: &str) -> bool {
    s.starts_with(allow_scope::UNIX_PREFIX)
}

fn port_ranges(items: &[Item]) -> Vec<(u16, u16)> {
    let mut v: Vec<(u16, u16)> = items
        .iter()
        .filter_map(|i| match i {
            Item::Lit(s) if !is_unix(s) => Some(allow_scope::hostport_parts(s).1),
            _ => None,
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

/// `fs`・`spawn` は `allow_scope::fs_table`・`spawn_table` の文字列 (範囲の正規化と絶対パスの解決はそちらが 1 か所で持つ)。
pub fn plan(effects: &BTreeSet<String>, m: &Value, fs: &str, spawn: &str) -> Plan {
    let has = |l: &str| effects.contains(l);
    let mut rules: std::collections::BTreeMap<String, BTreeSet<char>> = Default::default();
    let mut add = |p: &str, rights: &str| rules.entry(if p.is_empty() { "/".into() } else { p.to_string() }).or_default().extend(rights.chars());
    for p in LIB_DIRS {
        add(p, "r");
    }
    add("/dev/null", "rw");
    for (leaf, rights, p) in LEAF_PATHS {
        if has(leaf) {
            add(p, rights);
        }
    }
    // io.fs.read・io.fs.write: キーがあれば根ごと、葉があってキーが無ければ全体 (Q18: 行の無い葉は絞らない)。
    let mut lines = fs.lines();
    let head = lines.next().unwrap_or("");
    let keyed = |i: usize| head.as_bytes().get(i).is_some_and(|b| *b != b'-');
    let roots: Vec<&str> = lines.collect();
    let mut mkdirs = BTreeSet::new();
    for (leaf, tag, i, rights) in [("io.fs.read", 'r', 0, "r"), ("io.fs.write", 'w', 1, "w")] {
        if !has(leaf) {
            continue;
        }
        if keyed(i) {
            for r in roots.iter().filter(|r| r.starts_with(tag)) {
                add(&r[1..], rights);
                if tag == 'w' && r.len() > 1 {
                    mkdirs.insert(r[1..].to_string());
                }
            }
        } else {
            add("/", rights);
        }
    }
    if has("process.spawn") {
        if spawn.is_empty() {
            // 根に r を足すと io.fs.read の [scope] の絞りが規則の和で無効になるので、根は x だけにする。ただし execve は
            // 起動する実行ファイルの読み (READ_FILE) も要る (R7 の実測、Linux 6.18) ので、標準の実行ファイルの置き場には rx を足す。
            add("/", "x");
            for d in EXEC_DIRS {
                add(d, "rx");
            }
        } else {
            for p in spawn.lines().skip(1) {
                add(p, "rx");
            }
        }
    }
    let sc = allow_scope::scope_of(m);
    let net = |leaf: &str| {
        if !has(leaf) {
            Net::Ports(vec![])
        } else {
            sc.get(leaf).map_or(Net::Any, |it| Net::Ports(port_ranges(it)))
        }
    };
    let mut deny: Vec<&'static str> = ALWAYS_DENY.to_vec();
    for (leaves, calls) in DENY_WITHOUT {
        if !leaves.iter().any(|l| has(l)) {
            deny.extend(*calls);
        }
    }
    // Landlock (ABI 4) は TCP しか絞らず UDP・UNIX ソケットの宛先を見ない。網の葉がすべて範囲つきなら、範囲に書けない型の socket を拒む (fail-closed)。
    // UNIX: 表示の葉 (io.display は UNIX で表示サーバへつなぐ) が無いとき。UDP: 範囲が IP・CIDR だけのとき (名前の解決は UDP の DNS を使うので、名前があれば拒めない)。
    let net_leaves: Vec<&str> = ["io.net.connect", "io.net.listen"].into_iter().filter(|l| has(l)).collect();
    let scoped = !net_leaves.is_empty() && net_leaves.iter().all(|l| sc.contains_key(*l));
    let mut deny_sock: Vec<&'static str> = vec![];
    if net_leaves.is_empty() && has("io.display") {
        deny_sock.push("inet");
    }
    if scoped {
        // 範囲に `unix:` の宛先を書いたら AF_UNIX の socket は拒めない (宛先のパスは Landlock ABI 4 も seccomp も見られない。
        // 入口 (std.net) の照合だけが守る)。
        let unix_dest = net_leaves.iter().any(|l| sc[*l].iter().any(|i| matches!(i, Item::Lit(s) if is_unix(s))));
        if !has("io.display") && !unix_dest {
            deny_sock.push("unix");
        }
        let ip_only = |i: &Item| matches!(i, Item::Lit(s) if is_unix(s) || is_ip_host(allow_scope::hostport_parts(s).0));
        if net_leaves.iter().all(|l| sc[*l].iter().all(ip_only)) {
            deny_sock.push("udp");
        }
    }
    Plan {
        deny_sock,
        fs: rules.into_iter().map(|(p, r)| (p, ['r', 'w', 'x'].iter().filter(|c| r.contains(c)).collect())).collect(),
        mkdirs: mkdirs.into_iter().collect(),
        connect: net("io.net.connect"),
        listen: net("io.net.listen"),
        deny,
        clear_args: !has("env.args"),
        clear_env: !has("env.vars"),
        // 基本の組は子へ渡すためだけに残す (process.spawn が無ければ HOME・PATH も見せない)。
        keep_env: BASE_ENV
            .iter()
            .filter(|_| has("process.spawn"))
            .map(|n| format!("={}", n))
            .chain(sc.get("env.vars").into_iter().flatten().map(|i| match i {
                Item::Lit(s) => format!("={}", s),
                Item::Prefix(s) => format!("*{}", s),
            }))
            .filter(|e| !e.contains('\n'))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        null_stdin: !has("io.console.in"),
        null_stdout: !has("io.console.out"),
    }
}

/// R7: 根の `[native] dynamic` を dlopen する探索先 (絶対パス) の読みと実行を表に足す (R6 の shortcut の解消)。
/// 探索先の中の依存ライブラリも読めるよう、ファイルでなくディレクトリで足す。
pub fn add_native_dirs(p: &mut Plan, dirs: &[String]) {
    for d in dirs {
        match p.fs.iter_mut().find(|(x, _)| x == d) {
            Some((_, r)) => *r = ['r', 'w', 'x'].iter().filter(|c| r.contains(**c) || "rx".contains(**c)).collect(),
            None => p.fs.push((d.clone(), "rx".into())),
        }
    }
    p.fs.sort();
}

/// 表の正規の文面 (1 項目 1 行。hash の元)。
pub fn render(p: &Plan) -> String {
    let mut s = format!("confine v{} abi {}\n", CONFINE_VERSION, CONFINE_ABI);
    for (path, r) in &p.fs {
        let _ = writeln!(s, "fs {} {}", r, path);
    }
    for d in &p.mkdirs {
        let _ = writeln!(s, "mkdir {}", d);
    }
    for (tag, n) in [("connect", &p.connect), ("listen", &p.listen)] {
        match n {
            Net::Any => {
                let _ = writeln!(s, "net {} any", tag);
            }
            Net::Ports(v) => {
                let _ = writeln!(s, "net {} ports {}", tag, v.iter().map(|(a, b)| if a == b { a.to_string() } else { format!("{}-{}", a, b) }).collect::<Vec<_>>().join(","));
            }
        }
    }
    let mut deny = p.deny.clone();
    deny.sort();
    deny.dedup();
    for d in deny {
        let _ = writeln!(s, "deny {}", d);
    }
    let mut ds = p.deny_sock.clone();
    ds.sort();
    ds.dedup();
    for d in ds {
        let _ = writeln!(s, "sock {}", d);
    }
    if p.clear_env {
        for e in &p.keep_env {
            let _ = writeln!(s, "keep-env {}", e);
        }
    }
    for (k, on) in [("clear-args", p.clear_args), ("clear-env", p.clear_env), ("null-stdin", p.null_stdin), ("null-stdout", p.null_stdout)] {
        if on {
            let _ = writeln!(s, "{}", k);
        }
    }
    s
}

pub fn hash(p: &Plan) -> String {
    Sha256::digest(render(p).as_bytes()).iter().map(|b| format!("{:02x}", b)).collect()
}

/// `.ksn-trust` に足す行 (`confine`・`confine_abi`・`confine_version`)。
pub fn trust_lines(p: &Plan) -> String {
    format!("confine = \"sha256:{}\"\nconfine_abi = {}\nconfine_version = {}\n", hash(p), CONFINE_ABI, CONFINE_VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eff(v: &[&str]) -> BTreeSet<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    fn mk(effects: &[&str], toml: &str) -> Plan {
        let m: Value = toml::from_str(toml).unwrap();
        let fs = allow_scope::fs_table(&m, std::path::Path::new("/p"));
        plan(&eff(effects), &m, &fs, &allow_scope::spawn_table(&m, Some("/bin"), "/p"))
    }
    fn fs_of<'a>(p: &'a Plan, path: &str) -> Option<&'a str> {
        p.fs.iter().find(|(x, _)| x == path).map(|(_, r)| r.as_str())
    }

    #[test]
    fn env_scope_and_base_names_survive_the_clear() {
        let p = mk(&["process.spawn"], "[scope]\n\"env.vars\" = [\"HOME\", { prefix = \"MYAPP_\" }]\n");
        assert!(p.clear_env);
        for k in ["=PATH", "=HOME", "*MYAPP_"] {
            assert!(p.keep_env.iter().any(|e| e == k), "{k}");
        }
        assert!(render(&p).contains("keep-env *MYAPP_\n"));
        let q = mk(&[], "[scope]\n\"env.vars\" = [\"HOME\"]\n");
        assert_eq!(q.keep_env, vec!["=HOME".to_string()], "process.spawn が無ければ基本の組は残さない");
    }

    #[test]
    fn native_dirs_join_the_table() {
        let mut p = mk(&[], "");
        add_native_dirs(&mut p, &["/p/lib".into(), "/dev/null".into()]);
        assert_eq!(fs_of(&p, "/p/lib"), Some("rx"));
        assert_eq!(fs_of(&p, "/dev/null"), Some("rwx"));
    }

    #[test]
    fn bare_plan_denies_everything_leaf_gated() {
        let p = mk(&[], "");
        for d in ALWAYS_DENY.iter().chain(&["execve", "execveat", "socket"]) {
            assert!(p.deny.contains(d), "{d}");
        }
        assert!(p.deny.contains(&"pidfd_getfd") && !p.deny.contains(&"pidfd_open"));
        assert_eq!(p.connect, Net::Ports(vec![]));
        assert!(p.clear_args && p.clear_env && p.null_stdin && p.null_stdout);
        assert_eq!(fs_of(&p, "/"), None);
        assert_eq!(fs_of(&p, "/dev/null"), Some("rw"));
        assert_eq!(fs_of(&p, "/etc/hosts"), None);
    }

    #[test]
    fn each_leaf_lifts_its_denials_and_adds_rules() {
        let p = mk(&["process.spawn"], "");
        assert!(!p.deny.contains(&"execve") && p.deny.contains(&"socket"));
        assert_eq!(fs_of(&p, "/"), Some("x"));
        assert_eq!(fs_of(&p, "/usr/lib"), Some("rx"));
        let p = mk(&["io.net.connect"], "");
        assert!(!p.deny.contains(&"socket") && p.deny.contains(&"execve"));
        assert_eq!(p.connect, Net::Any);
        assert_eq!(p.listen, Net::Ports(vec![]));
        assert_eq!(fs_of(&p, "/etc/resolv.conf"), Some("r"));
        let p = mk(&["io.display"], "");
        assert!(!p.deny.contains(&"socket"));
        assert_eq!(fs_of(&p, "/dev/dri"), Some("rw"));
        let p = mk(&["env.args", "env.vars", "io.console.in", "io.console.out", "rand"], "");
        assert!(!p.clear_args && !p.clear_env && !p.null_stdin && !p.null_stdout);
        assert_eq!(fs_of(&p, "/dev/urandom"), Some("r"));
        for always in ALWAYS_DENY {
            assert!(p.deny.contains(always));
        }
    }

    #[test]
    fn scope_roots_become_rules() {
        let p = mk(&["io.fs.read", "io.fs.write"], "[scope]\n\"io.fs.read\" = [\"./in\", \"/usr/share\"]\n\"io.fs.write\" = [\"./out\"]\n");
        assert_eq!(fs_of(&p, "/p/in"), Some("r"));
        assert_eq!(fs_of(&p, "/usr/share"), Some("r"));
        assert_eq!(fs_of(&p, "/p/out"), Some("w"));
        assert_eq!(fs_of(&p, "/"), None);
        assert_eq!(p.mkdirs, vec!["/p/out".to_string()]);
        // 葉があってキーが無ければ全体。write の "/" は mkdir しない。
        let p = mk(&["io.fs.read", "io.fs.write"], "[scope]\n\"io.fs.write\" = [\"/\"]\n");
        assert_eq!(fs_of(&p, "/"), Some("rw"));
        assert!(p.mkdirs.is_empty());
        // 葉が無ければ範囲があっても規則を置かない。
        assert_eq!(fs_of(&mk(&[], "[scope]\n\"io.fs.read\" = [\"/x\"]\n"), "/x"), None);
    }

    #[test]
    fn net_ports_and_spawn_paths() {
        let p = mk(&["io.net.connect", "io.net.listen"], "[scope]\n\"io.net.connect\" = [\"example.com:443\", \"10.0.0.0/8:8000-8002\"]\n\"io.net.listen\" = [\"127.0.0.1:0\"]\n");
        assert_eq!(p.connect, Net::Ports(vec![(443, 443), (8000, 8002)]));
        assert_eq!(p.listen, Net::Ports(vec![(0, 0)]));
        // spawn に範囲が無くても io.fs.read の [scope] は根に読みを広げない。
        let p = mk(&["io.fs.read", "process.spawn"], "[scope]\n\"io.fs.read\" = [\"./data\"]\n");
        assert_eq!(fs_of(&p, "/"), Some("x"));
        assert_eq!(fs_of(&p, "/p/data"), Some("r"));
        if std::path::Path::new("/bin/sh").is_file() {
            let p = mk(&["process.spawn"], "[scope]\n\"process.spawn\" = [\"sh\"]\n");
            assert_eq!(fs_of(&p, "/bin/sh"), Some("rx"));
            assert_eq!(fs_of(&p, "/"), None);
        }
    }

    #[test]
    fn scoped_net_denies_unix_and_udp_sockets() {
        let sock = |p: &Plan| render(p).lines().filter(|l| l.starts_with("sock ")).collect::<Vec<_>>().join("|");
        let ips = "[scope]\n\"io.net.connect\" = [\"10.0.0.0/8:80\", \"::1:443\"]\n";
        assert_eq!(sock(&mk(&["io.net.connect"], ips)), "sock udp|sock unix");
        // 名前の範囲は UDP の DNS を使うので UDP は拒めない。表示の葉があれば UNIX も拒めない。
        let name = "[scope]\n\"io.net.connect\" = [\"example.com:443\"]\n";
        assert_eq!(sock(&mk(&["io.net.connect"], name)), "sock unix");
        assert_eq!(sock(&mk(&["io.net.connect", "io.display"], ips)), "sock udp");
        // 範囲が無い (絞らない) 葉があれば何も足さない。網の葉が無いときは socket ごと拒む。
        assert_eq!(sock(&mk(&["io.net.connect"], "")), "");
        assert_eq!(sock(&mk(&["io.net.connect", "io.net.listen"], ips)), "");
        assert_eq!(sock(&mk(&[], ips)), "");
        assert_eq!(sock(&mk(&["io.display"], "")), "sock inet");
        // `unix:` の宛先を書いたら AF_UNIX は拒めない。UDP は IP・unix だけなら拒む。ポートの表には入らない。
        let uds = "[scope]\n\"io.net.connect\" = [\"unix:/run/app.sock\", \"10.0.0.0/8:80\"]\n";
        assert_eq!(sock(&mk(&["io.net.connect"], uds)), "sock udp");
        assert_eq!(mk(&["io.net.connect"], uds).connect, Net::Ports(vec![(80, 80)]));
    }

    #[test]
    fn hash_is_stable_and_follows_content() {
        let a = mk(&["io.fs.read"], "[scope]\n\"io.fs.read\" = [\"/a\"]\n");
        assert_eq!(hash(&a), hash(&mk(&["io.fs.read"], "[scope]\n\"io.fs.read\" = [\"/a\"]\n")));
        assert_ne!(hash(&a), hash(&mk(&["io.fs.read"], "[scope]\n\"io.fs.read\" = [\"/b\"]\n")));
        assert!(render(&a).starts_with("confine v3 abi 4\n"));
        assert!(trust_lines(&a).contains("confine_abi = 4"));
    }
}
