//! 効果の名前の表 (段 2a の EF1、docs/plan/実装計画.d/stage2-steps.md・設計_エフェクトの細分化.md の 2 章・5.3・6.3)。
//! 効果の名前・包含・約め・名前の検査はすべてこの表から引く (前は文法・kir_lower・lsp に一覧が 3 つ、包含の前方一致が
//! check.rs と lockapi.rs に、約めが effects_exact.rs と infer.rs に写しがあった)。
//! 版 1 は前の 11 個の名前、版 2 は細分化の 22 葉。今の版は `EFFECT_TABLE_VERSION` (2。段 2a の EF4 で版 2 に移った)。
//! 版 1 の列は、旧い申告を版 2 に写す展開表 (b) と、版 1 の判定を残す単体の試験だけが引く (旧い表へ戻す道は無い)。

use std::collections::BTreeSet;

/// 今の葉の表の版。lock 版 4 の `effect_table` に書く (段 2b)。
pub const EFFECT_TABLE_VERSION: u32 = 2;

/// spawn の子に既定で渡す環境の基本の組 (細分化 4.4、段 2a の EF13)。`CHILD_ENV_VERSION`・`CHILD_ENV_BASE`・
/// `CHILD_ENV_WINDOWS` (Windows でだけ足す組)。正本は sysrt.c の表で、build.rs が写す (Rust と C で同じ表)。
#[allow(dead_code)]
mod child_env {
    include!(concat!(env!("OUT_DIR"), "/child_env.rs"));
}
pub use child_env::*;

/// 実行時の基本表の版 (細分化 5.1、段 2a の EF15)。表を変えたら上げる (G14 の R6 と証明書に版と要約の hash で載せる)。
#[allow(dead_code)]
pub const RUNTIME_BASE_VERSION: u32 = 1;
/// 実行時の基本表 (細分化 5.1): どのプログラムでも uses に関係なく起きる固定の OS 操作。(置き場, 操作)。
/// 葉が暗に行う操作 (細分化 5.3) は `TABLE` の `ops` の列 (版は `EFFECT_TABLE_VERSION`)。
#[allow(dead_code)]
pub const RUNTIME_BASE: &[(&str, &str)] = &[
    ("native-entry", "signal(SIGPIPE, SIG_IGN)。プロセス大域の状態を書き換えるのは入口 (kir_llvm.rs の main の頭) の 1 か所だけ"),
    ("native-entry", "main のスタックの mmap・mprotect・getcontext/makecontext/swapcontext、または pthread_create"),
    ("native-entry", "argc・argv の保存"),
    ("vm-entry", ".init_array での fd 0〜2 の fcntl (vm/run.rs)"),
    ("exit", "atexit と stdio の flush"),
    ("runtime", "実行時の内部の futex と pthread_mutex (プロセスの表・期限の表)、実行器の epoll・eventfd"),
    ("runtime", "malloc・free・munmap、取っ手の close"),
    ("link", "link のライブラリの dlopen・dlsym (lock に載せた名前と版の分だけ)"),
    ("panic", "panic と入口の Err の fd 2 への書き出し (1 回の実行で 1 件・256 バイト) と exit(101) (細分化 5.2)"),
];

// 効果の名前の定数 (処理系の中で名前を直に書く所はこれを使う)。
pub const ALLOC: &str = "alloc";
pub const SUSPEND: &str = "suspend";
pub const THREAD: &str = "thread";
pub const TIME: &str = "time";
pub const RAND: &str = "rand";
pub const ENV: &str = "env";
pub const PROCESS: &str = "process";
pub const IO: &str = "io";
pub const IO_FS: &str = "io.fs";
pub const IO_NET: &str = "io.net";
pub const IO_CONSOLE: &str = "io.console";
// 版 2 だけの葉。
pub const TIME_MONO: &str = "time.mono";
pub const IO_HANDLE: &str = "io.handle";
pub const STATE: &str = "state";

/// 版の中での名前の役割。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// その版に無い名前。
    No,
    /// uses に書ける名前 (版 1 は親の `io` も書ける)。
    Leaf,
    /// 親。版 2 では uses に書けず、`[allow]` の略記と lock の要約だけに使う。
    Parent,
}

/// 版 2 の葉の種類 (細分化 2.1・2.2)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 要承認の葉 (`[allow]` に書く)。
    Approve,
    /// 性質の葉 (承認の対象外。行に関係なく許す)。
    Prop,
    /// 葉でないもの (親・版 1 だけの名前)。
    None,
}

pub struct Row {
    pub name: &'static str,
    pub v1: Role,
    pub v2: Role,
    pub kind: Kind,
    /// 範囲 (`[scope]`) を付ける葉か (細分化 4.1 の 6 葉)。
    pub scoped: bool,
    /// 木の親 (版 2)。
    pub parent: Option<&'static str>,
    /// その葉が暗に行う OS 操作 (細分化 5.3)。空なら表に行が無い。
    pub ops: &'static str,
}

use Kind::{Approve, Prop};
use Role::{Leaf, No, Parent};

macro_rules! row {
    ($n:expr, $v1:expr, $v2:expr, $k:expr, $s:expr, $p:expr, $ops:expr) => {
        Row { name: $n, v1: $v1, v2: $v2, kind: $k, scoped: $s, parent: $p, ops: $ops }
    };
}

/// 表。版 1 の 11 名と版 2 の 22 葉・8 親。
pub const TABLE: &[Row] = &[
    row!("io", Parent, Parent, Kind::None, false, None, ""),
    row!("io.fs", Leaf, Parent, Kind::None, false, Some("io"), ""),
    row!("io.fs.read", No, Leaf, Approve, true, Some("io.fs"), ""),
    row!("io.fs.write", No, Leaf, Approve, true, Some("io.fs"), "write_atomic の一時名の getrandom (O_EXCL の乱数の名前)"),
    row!("io.net", Leaf, Parent, Kind::None, false, Some("io"), ""),
    row!("io.net.connect", No, Leaf, Approve, true, Some("io.net"),
        "/etc/resolv.conf・/etc/hosts・nsswitch.conf の読み、NSS の dlopen、系の CA 束の固定パスの読み、単調時計 (期限)"),
    row!("io.net.listen", No, Leaf, Approve, true, Some("io.net"), "数値の字面だけを受ける getaddrinfo (AI_NUMERICHOST)、WSAStartup (Windows)"),
    row!("io.console", Leaf, Parent, Kind::None, false, Some("io"), ""),
    row!("io.console.in", No, Leaf, Approve, false, Some("io.console"), ""),
    row!("io.console.out", No, Leaf, Approve, false, Some("io.console"), ""),
    row!("io.console.err", No, Leaf, Approve, false, Some("io.console"), ""),
    row!("io.display", No, Leaf, Approve, false, Some("io"),
        "表示サーバの UNIX ソケット・/dev/dri・ドライバの dlopen・DISPLAY と SDL_* の getenv・ドライバのスレッド"),
    row!("io.clipboard", No, Parent, Kind::None, false, Some("io"), ""),
    row!("io.clipboard.read", No, Leaf, Approve, false, Some("io.clipboard"), ""),
    row!("io.clipboard.write", No, Leaf, Approve, false, Some("io.clipboard"), ""),
    row!("io.handle", No, Leaf, Prop, false, Some("io"), "期限の単調時計、setsockopt"),
    row!("process", Leaf, Parent, Kind::None, false, None, ""),
    row!("process.spawn", No, Leaf, Approve, true, Some("process"), "pipe2・/dev/null の open・posix_spawn_file_actions"),
    row!("process.exit", No, Leaf, Prop, false, Some("process"), ""),
    row!("env", Leaf, Parent, Kind::None, false, None, ""),
    row!("env.args", No, Leaf, Approve, false, Some("env"), ""),
    row!("env.vars", No, Leaf, Approve, true, Some("env"), ""),
    row!("time", Leaf, Parent, Kind::None, false, None, ""),
    row!("time.mono", No, Leaf, Prop, false, Some("time"), ""),
    row!("time.wall", No, Leaf, Prop, false, Some("time"), ""),
    row!("rand", Leaf, Leaf, Prop, false, None, "getrandom が無いときの /dev/urandom の open"),
    row!("thread", Leaf, Leaf, Prop, false, None, ""),
    row!("state", No, Leaf, Prop, false, None, ""),
    row!("suspend", Leaf, Leaf, Prop, false, None, ""),
    row!("alloc", Leaf, Leaf, Prop, false, None, ""),
];

fn role(r: &Row, ver: u32) -> Role {
    if ver >= 2 {
        r.v2
    } else {
        r.v1
    }
}

pub fn row(name: &str) -> Option<&'static Row> {
    TABLE.iter().find(|r| r.name == name)
}

/// 版 `ver` で uses に書ける名前 (表の順)。
pub fn leaves(ver: u32) -> Vec<&'static str> {
    TABLE.iter().filter(|r| role(r, ver) == Leaf).map(|r| r.name).collect()
}

/// 版 `ver` で知っている名前 (葉と親、表の順)。文法の `effect_name` は今の版のこの一覧と一致する (spec/tools/check_all.py)。
pub fn names(ver: u32) -> Vec<&'static str> {
    TABLE.iter().filter(|r| role(r, ver) != No).map(|r| r.name).collect()
}

/// `test` の入口が持つ効果 (kir_lower の `lower_test`): 版の葉のうち中断点 (`suspend`) を除いた全部。入口は async でない。
pub fn entry_effects(ver: u32) -> Vec<&'static str> {
    leaves(ver).into_iter().filter(|n| *n != SUSPEND).collect()
}

/// 名前の検査の答え。
#[derive(Debug, PartialEq, Eq)]
pub enum NameCheck {
    Ok,
    /// 版 2 で親を書いた (E4032)。子の葉の一覧 (表の順)。
    Parent(Vec<&'static str>),
    /// 知らない名前 (E4033)。近い名前の候補 (近い順)。
    Unknown(Vec<&'static str>),
}

/// uses・効果の並びに書いた名前を版 `ver` の表で検査する。効果変数 (大文字で始まる名前) は Ok。
pub fn check_name(name: &str, ver: u32) -> NameCheck {
    if name.chars().next().map_or(false, |c| c.is_uppercase()) {
        return NameCheck::Ok;
    }
    match row(name).map(|r| role(r, ver)) {
        Some(Leaf) => NameCheck::Ok,
        Some(Parent) if ver >= 2 => NameCheck::Parent(children(name, ver)),
        Some(Parent) => NameCheck::Ok,
        _ => NameCheck::Unknown(candidates(name, ver)),
    }
}

/// 親 `p` の下の版 `ver` の葉 (孫を含む、表の順)。
pub fn children(p: &str, ver: u32) -> Vec<&'static str> {
    TABLE.iter().filter(|r| role(r, ver) == Leaf && is_below(r.name, p)).map(|r| r.name).collect()
}

fn is_below(n: &str, p: &str) -> bool {
    n.len() > p.len() && n.starts_with(p) && n.as_bytes()[p.len()] == b'.'
}

fn dist(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + usize::from(a[i - 1] != b[j - 1]));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// 知らない名前に近い葉の候補: 綴りの距離が 2 以下か、最後の区切り (`.` の後) が同じ葉。距離の近い順。
pub fn candidates(name: &str, ver: u32) -> Vec<&'static str> {
    let last = name.rsplit('.').next().unwrap_or(name);
    let mut c: Vec<(usize, &'static str)> = leaves(ver)
        .into_iter()
        .map(|l| (dist(name, l), l))
        .filter(|(d, l)| *d <= 2 || l.rsplit('.').next() == Some(last))
        .collect();
    c.sort();
    c.into_iter().map(|(_, l)| l).collect()
}

/// 版 `ver` の包含: `by` の名前が `eff` を覆うか。版 1 は今の前方一致 (`io` は `io.fs` を覆う)。
/// 版 2 は前方一致に加えて、io.handle 以外の io.* の葉と process.spawn が io.handle を覆う (細分化 2.3)。
pub fn covers_v(ver: u32, by: &[String], eff: &str) -> bool {
    by.iter().any(|o| {
        o == eff
            || is_below(eff, o)
            || (ver >= 2 && eff == IO_HANDLE && row(o).map_or(false, |r| r.v2 == Leaf) && (is_below(o, IO) || o == "process.spawn"))
            // 版 2 で拒む親 (E4032) は、直すまでの間だけ旧い意味 (展開表 (b)) で覆う。`io.net` の関数が取っ手の操作
            // (io.handle) を呼んでも E4001 にせず、`ksn fix` の E4025 と E4032 の直しが葉に移す (`thread` は版 2 でも葉なので
            // `state` を覆わない。新しく要る性質の葉は `--weaken` で足す)。
            || (ver >= 2 && row(o).map_or(false, |r| r.v2 == Parent) && v1_to_v2(o).contains(&eff))
    })
}

/// 今の版の包含。
pub fn covers(by: &[String], eff: &str) -> bool {
    covers_v(EFFECT_TABLE_VERSION, by, eff)
}

/// 約め (版 `ver`): 重複を除いて並べ、ほかの要素に覆われる要素を落とす。効果変数 (大文字で始まる名前) は、ほかに要素が
/// あれば落とす (check.rs の `covers` が効果変数をいつも覆われるとみなすのと同じ扱い。呼ぶ側が変数を先に外すことが多い)。
pub fn reduce_v(ver: u32, v: &[String]) -> Vec<String> {
    let s: BTreeSet<&String> = v.iter().collect();
    let var = |e: &str| e.chars().next().map_or(false, |c| c.is_uppercase());
    s.iter()
        .filter(|e| !s.iter().any(|o| o != *e && (var(e) || covers_v(ver, &[(*o).clone()], e))))
        .map(|e| (*e).clone())
        .collect()
}

/// 今の版の約め。
pub fn reduce(v: &[String]) -> Vec<String> {
    reduce_v(EFFECT_TABLE_VERSION, v)
}

/// 細分化 6.3 の展開表 (a): `[allow]` の親の略記を、要承認の子の葉に展開する (版 2)。葉はそのまま。
/// 子に要承認の葉が無い親 (`time`) と、知らない名前・性質の葉は空 (`[allow]` には書けない)。
pub fn expand_allow(name: &str) -> Vec<&'static str> {
    match row(name) {
        Some(r) if r.v2 == Leaf => {
            if r.kind == Approve {
                vec![r.name]
            } else {
                vec![]
            }
        }
        Some(r) if r.v2 == Parent => children(r.name, 2).into_iter().filter(|c| row(c).map_or(false, |x| x.kind == Approve)).collect(),
        _ => vec![],
    }
}

/// 細分化 6.3 の展開表 (b): 版 1 の名前を版 2 の葉の集合に写す (旧い申告から写す位置だけに使う)。知らない名前は空。
pub fn v1_to_v2(name: &str) -> Vec<&'static str> {
    match name {
        "io" => TABLE.iter().filter(|r| r.v2 == Leaf && is_below(r.name, IO)).map(|r| r.name).collect(),
        "io.fs" => vec!["io.fs.read", "io.fs.write", IO_HANDLE],
        "io.net" => vec!["io.net.connect", "io.net.listen", IO_HANDLE],
        "io.console" => vec!["io.console.in", "io.console.out", "io.console.err", IO_HANDLE],
        "process" => vec!["process.spawn", "process.exit", IO_HANDLE],
        "thread" => vec![THREAD, STATE],
        "time" => vec!["time.mono", "time.wall"],
        "env" => vec!["env.args", "env.vars"],
        "rand" => vec![RAND],
        "alloc" => vec![ALLOC],
        "suspend" => vec![SUSPEND],
        _ => vec![],
    }
}

/// KIR の命令ごとの葉の表 (段 2a の EF3、kir.rs の `verify_func` が引く)。命令が関数の `uses` に求める名前 (どれか 1 つ)
/// と、足りないときの文面。効果を求めない命令は None。
/// 版 1 の列は前の verify_func の判定をそのまま写したもの (名前の完全一致。FsRead・FsWrite は io.fs・process・io.console の
/// どれでも通す、など)。版 2 の列は細分化 3 章・5.3 の葉で、包含 (`covers_v`) で照らす (io.fs.read は io.handle を含む)。
/// TimeNowNs は時計の種類 (EF15) で分け、単調時計は time.mono、実時刻は time.wall。
pub fn op_rule(op: &crate::kir::Op, ver: u32) -> Option<(&'static [&'static str], String)> {
    use crate::kir::{FsK, NetK, Op, ProcFn};
    if ver >= 2 {
        let need: &'static [&'static str] = match op {
            Op::HeapAlloc(_) | Op::HeapRealloc { .. } | Op::HeapAllocL(_) | Op::HeapReallocL { .. } => &[ALLOC],
            Op::NetListen { .. } => &["io.net.listen"],
            Op::NetConnect { .. } => &["io.net.connect"],
            Op::NetSys { kind: NetK::Resolve | NetK::UdpSendTo | NetK::ConnectTimeout, .. } => &["io.net.connect"],
            Op::NetSys { kind: NetK::UdpBind, .. } => &["io.net.listen"],
            Op::Write { .. }
            | Op::NetAccept { .. }
            | Op::NetFlush { .. }
            | Op::NetLocalPort { .. }
            | Op::NetRead { .. }
            | Op::NetWrite { .. }
            | Op::NetSys { .. }
            | Op::FsFlush { .. }
            | Op::FsSync { .. }
            | Op::FsRead { .. }
            | Op::FsWrite { .. }
            | Op::FsSys {
                kind: FsK::OpenBeneath | FsK::CreateBeneath | FsK::AppendBeneath | FsK::FStat | FsK::OpenDirBeneath | FsK::AtBeneath | FsK::RenameBeneath | FsK::ReadDirAt | FsK::Cwd | FsK::TempBeneath,
                ..
            }
            | Op::Proc { f: ProcFn::Wait | ProcFn::Kill, .. } => &[IO_HANDLE],
            Op::Proc { f: ProcFn::Spawn | ProcFn::Output, .. } => &["process.spawn"],
            Op::Proc { .. } => &[ALLOC],
            Op::FsOpen { .. } | Op::FsExists { .. } | Op::FsSys { kind: FsK::Stat | FsK::ReadDir | FsK::OpenDir, .. } => &["io.fs.read"],
            Op::FsCreate { .. } | Op::FsRemove { .. } | Op::FsSys { .. } => &["io.fs.write"],
            Op::RandFill { .. } => &[RAND],
            Op::EnvArgCount | Op::EnvArg { .. } => &["env.args"],
            Op::EnvVar { .. } => &["env.vars"],
            Op::TimeNowNs { mono: true } => &["time.mono"],
            Op::TimeNowNs { mono: false } => &["time.wall"],
            Op::Exit { .. } => &["process.exit"],
            // close は葉を持たない (細分化 3 章・6.1。linear の後始末で、取っ手の型を持つ者だけが呼べる)。
            Op::NetClose { .. } | Op::FsClose { .. } => return None,
            _ => return None,
        };
        // 版 2 の文面は呼ぶ側 (kir.rs) が命令の文面から作る。
        return Some((need, String::new()));
    }
    let (need, msg): (&'static [&'static str], String) = match op {
        Op::HeapAlloc(_) | Op::HeapAllocL(_) => (&[ALLOC], "確保 (malloc) は uses [alloc] の関数だけ".into()),
        Op::HeapRealloc { .. } | Op::HeapReallocL { .. } => (&[ALLOC], "再確保 (realloc) は uses [alloc] の関数だけ".into()),
        Op::Write { .. } => (&[IO_CONSOLE], "write は uses [io.console] の関数だけ".into()),
        Op::NetListen { .. } | Op::NetConnect { .. } => (&[IO_NET], "net.listen / net.connect は uses [io.net] の関数だけ".into()),
        Op::NetAccept { .. } | Op::NetFlush { .. } | Op::NetClose { .. } | Op::NetLocalPort { .. } => {
            (&[IO_NET], "net.accept / net.flush / net.close / net.local_port は uses [io.net] の関数だけ".into())
        }
        Op::Proc { .. } => (&[PROCESS], "std.process の命令は uses [process] の関数だけ".into()),
        Op::FsCreate { .. } | Op::FsOpen { .. } => (&[IO_FS, PROCESS], "std.fs.create / std.fs.open は uses [io.fs] の関数だけ".into()),
        Op::FsExists { .. } => (&[IO_FS, PROCESS], "std.fs.exists は uses [io.fs] の関数だけ".into()),
        Op::NetSys { kind, .. } => (&[IO_NET], format!("net.{} は uses [io.net] の関数だけ", kind.name())),
        Op::FsRemove { .. } => (&[IO_FS, PROCESS], "std.fs.remove_file は uses [io.fs] の関数だけ".into()),
        Op::FsSys { .. } => (&[IO_FS], "std.fs の原始操作は uses [io.fs] の関数だけ".into()),
        Op::FsClose { .. } | Op::FsFlush { .. } | Op::FsSync { .. } => (&[IO_FS, PROCESS], "std.fs.File.{close,flush,sync} は uses [io.fs] の関数だけ".into()),
        // `std.process.Child` の read/write は `process`、`std.io.write_stderr` (fd 2 への書き込み) は `io.console` で使える。
        Op::FsRead { .. } | Op::FsWrite { .. } => (&[IO_FS, PROCESS, IO_CONSOLE], "std.fs.File.{read,write} は uses [io.fs] の関数だけ".into()),
        Op::RandFill { .. } => (&[RAND], "std.rand.fill_secure は uses [rand] の関数だけ".into()),
        Op::EnvArgCount => (&[ENV], "std.env.arg_count は uses [env] の関数だけ".into()),
        Op::EnvArg { .. } | Op::EnvVar { .. } => (&[ENV], "std.env.arg / std.env.var は uses [env] の関数だけ".into()),
        Op::TimeNowNs { .. } => (&[TIME], "std.time.system_nanos は uses [time] の関数だけ".into()),
        Op::NetRead { .. } | Op::NetWrite { .. } => (&[IO_NET], "net.read / net.write は uses [io.net] の関数だけ".into()),
        Op::Exit { .. } => (&[PROCESS], "std.process.exit は uses [process] の関数だけ".into()),
        _ => return None,
    };
    Some((need, msg))
}

/// 関数の `uses` が命令の求める名前のどれかを満たすか。版 1 は名前の完全一致 (前の判定のまま)、版 2 は包含。
pub fn op_allowed(uses: &[String], need: &[&str], ver: u32) -> bool {
    if ver >= 2 {
        need.iter().any(|n| covers_v(2, uses, n))
    } else {
        need.iter().any(|n| uses.iter().any(|u| u == n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn version_1_is_the_eleven_names_of_the_grammar() {
        assert_eq!(names(1), ["io", "io.fs", "io.net", "io.console", "process", "env", "time", "rand", "thread", "suspend", "alloc"]);
        // kir_lower の `test` の入口が持っていた 9 個 (前の `ALL_EFFECTS`)。
        let mut e = entry_effects(1);
        e.sort();
        assert_eq!(e, ["alloc", "env", "io.console", "io.fs", "io.net", "process", "rand", "thread", "time"]);
    }

    #[test]
    fn version_2_has_22_leaves_13_to_approve_and_9_properties() {
        let l = leaves(2);
        assert_eq!(l.len(), 22);
        assert_eq!(l.iter().filter(|n| row(n).unwrap().kind == Approve).count(), 13);
        assert_eq!(l.iter().filter(|n| row(n).unwrap().kind == Prop).count(), 9);
        let sc: Vec<&str> = l.iter().copied().filter(|n| row(n).unwrap().scoped).collect();
        assert_eq!(sc, ["io.fs.read", "io.fs.write", "io.net.connect", "io.net.listen", "process.spawn", "env.vars"]);
        // 版 2 の葉の親は表にある親。
        for r in TABLE.iter().filter(|r| r.v2 == Leaf) {
            if let Some(p) = r.parent {
                assert_eq!(row(p).unwrap().v2, Parent, "{}", r.name);
            }
        }
    }

    #[test]
    fn covers_is_the_old_prefix_match_in_version_1() {
        assert!(covers_v(1, &s(&["io"]), "io.fs"));
        assert!(covers_v(1, &s(&["io.fs"]), "io.fs"));
        assert!(!covers_v(1, &s(&["io.fs"]), "io"));
        assert!(!covers_v(1, &s(&["io.f"]), "io.fs"));
        assert!(!covers_v(1, &s(&["io.fs.read"]), "io.handle"));
    }

    #[test]
    fn covers_includes_io_handle_in_version_2() {
        assert!(covers_v(2, &s(&["io.fs.read"]), "io.handle"));
        assert!(covers_v(2, &s(&["process.spawn"]), "io.handle"));
        assert!(covers_v(2, &s(&["io.display"]), "io.handle"));
        assert!(!covers_v(2, &s(&["process.exit"]), "io.handle"));
        assert!(!covers_v(2, &s(&["io.handle"]), "io.fs.read"));
        assert!(!covers_v(2, &s(&["state"]), "io.handle"));
        assert!(covers_v(2, &s(&["io"]), "io.fs.read"));
        // 親は直すまでの間だけ旧い意味で覆う (io.net は取っ手の操作も)。thread は葉なので state を覆わない。
        assert!(covers_v(2, &s(&["io.net"]), "io.handle"));
        assert!(covers_v(2, &s(&["process"]), "process.exit"));
        assert!(!covers_v(2, &s(&["thread"]), "state"));
    }

    #[test]
    fn reduce_keeps_the_widest() {
        assert_eq!(reduce(&s(&["io.fs", "io", "alloc", "alloc"])), ["alloc", "io"]);
        assert_eq!(reduce_v(2, &s(&["io.handle", "io.fs.read", "alloc"])), ["alloc", "io.fs.read"]);
        assert_eq!(reduce_v(2, &s(&["io.handle", "process.exit"])), ["io.handle", "process.exit"]);
        // 効果変数はほかに要素があれば落ちる (infer.rs の前の約めと同じ)。
        assert_eq!(reduce(&s(&["E", "alloc"])), ["alloc"]);
        assert_eq!(reduce(&s(&["E"])), ["E"]);
    }

    #[test]
    fn check_name_by_version() {
        assert_eq!(check_name("io", 1), NameCheck::Ok);
        assert_eq!(check_name("io.fs", 1), NameCheck::Ok);
        assert_eq!(check_name("E", 2), NameCheck::Ok);
        assert_eq!(check_name("io.fs", 2), NameCheck::Parent(vec!["io.fs.read", "io.fs.write"]));
        assert_eq!(check_name("time", 2), NameCheck::Parent(vec!["time.mono", "time.wall"]));
        assert_eq!(check_name("alloc", 2), NameCheck::Ok);
        assert_eq!(check_name("io.fs.read", 1), NameCheck::Unknown(vec![]));
        assert_eq!(check_name("aloc", 2), NameCheck::Unknown(vec!["alloc"]));
        assert_eq!(check_name("io.file.read", 2), NameCheck::Unknown(vec!["io.fs.read", "io.clipboard.read"]));
        assert_eq!(check_name("network", 2), NameCheck::Unknown(vec![]));
    }

    /// 段 2a の EF4: 標準ライブラリの宣言は版 2 の葉だけを書き (親・知らない名前が無い)、主な関数は細分化 3 章の表の葉を持つ
    /// (前は spec/stdlib/leaves_v2.toml の行で照らした。EF4 で .sig・.ksn に写して表を消した)。
    #[test]
    fn stdlib_headers_use_version_2_leaves() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../spec/stdlib");
        let mut heads: std::collections::HashMap<String, Vec<String>> = Default::default();
        let mut stack = vec![root];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                if !matches!(p.extension().and_then(|x| x.to_str()), Some("sig" | "ksn" | "ksnh")) {
                    continue;
                }
                for l in std::fs::read_to_string(&p).unwrap().lines() {
                    for part in l.split("uses [").skip(1) {
                        let names = part.split(']').next().unwrap_or("");
                        for n in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                            assert_eq!(check_name(n, 2), NameCheck::Ok, "{}: {}", p.display(), l);
                        }
                    }
                    let Some(rest) = l.trim_start().strip_prefix("fn ") else { continue };
                    let name: String = rest.chars().take_while(|c| *c != '(' && *c != '[').collect();
                    if let Some(u) = l.rsplit(" uses [").next().and_then(|x| x.split(']').next()) {
                        heads.insert(name, u.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect());
                    }
                }
            }
        }
        let g = |k: &str| heads.get(k).unwrap_or_else(|| panic!("{} が無い", k)).join(",");
        assert_eq!(g("std.fs.open"), "io.fs.read");
        assert_eq!(g("std.fs.File.read"), "io.handle");
        assert_eq!(g("std.process.Command.new"), "alloc");
        assert_eq!(g("std.process.Command.spawn"), "process.spawn");
        assert_eq!(g("std.process.exit"), "process.exit");
        assert_eq!(g("std.io.print_line"), "io.console.out");
        assert_eq!(g("std.io.stdin"), "io.console.in");
        assert_eq!(g("std.env.arg"), "env.args");
        assert_eq!(g("std.env.var"), "env.vars");
        assert_eq!(g("std.time.Instant.now"), "time.mono");
        assert_eq!(g("std.time.system_nanos"), "time.wall");
        assert_eq!(g("std.log.info"), "alloc,io.console.err,time.wall");
        assert_eq!(g("std.display.Window.open"), "io.display");
        assert_eq!(g("std.display.clipboard_get"), "io.clipboard.read");
        assert_eq!(g("std.display.png_write"), "io.fs.write");
        assert_eq!(g("std.display.shape_text"), "alloc,io.fs.read");
        assert_eq!(g("std.tls.connect"), "alloc,io.net.connect");
    }

    #[test]
    fn expansion_tables_a_and_b() {
        assert_eq!(expand_allow("io").len(), 10);
        assert_eq!(expand_allow("io.fs"), ["io.fs.read", "io.fs.write"]);
        assert_eq!(expand_allow("process"), ["process.spawn"]);
        assert_eq!(expand_allow("env"), ["env.args", "env.vars"]);
        assert!(expand_allow("time").is_empty());
        assert!(expand_allow("thread").is_empty());
        assert_eq!(expand_allow("io.console.out"), ["io.console.out"]);
        assert_eq!(v1_to_v2("io").len(), 11);
        assert_eq!(v1_to_v2("io.fs"), ["io.fs.read", "io.fs.write", "io.handle"]);
        assert_eq!(v1_to_v2("thread"), ["thread", "state"]);
        assert_eq!(v1_to_v2("alloc"), ["alloc"]);
        for n in names(1) {
            assert!(!v1_to_v2(n).is_empty() || n == "io", "{}", n);
            for l in v1_to_v2(n) {
                assert_eq!(row(l).unwrap().v2, Leaf, "{} -> {}", n, l);
            }
        }
    }
}
