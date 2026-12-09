//! intrinsic が使うシステムコールと、効果の葉・G14 の拒否表の照合 (改修計画 D4、信頼の変換 2.2 の 2・4.3)。試験だけ。
//! 標準ライブラリの intrinsic の表 (`kir_intrinsics`、`spec/stdlib/**/*.sigx` の印 `//@ sys=` から生成) は、各行が使いうる Linux x86_64 の
//! システムコールを申告する。ここで照らす 4 つ: (A) 申告したシステムコールが、行の葉が許す表 (`LEAF_SYS`) か実行時の基本表 (`BASE_SYS`) に入る。
//! (B) 常に拒むシステムコール (`confine::ALWAYS_DENY`) を申告しない。(C) 葉が無いと seccomp が拒む組 (`confine::DENY_WITHOUT`) の拒む
//! システムコールを申告する行は、その葉を持つ。(D) `LEAF_SYS` が、拒む組の拒む側のシステムコールを持たない葉に許していない。
//! 実際に起きるシステムコールの記録との照合 (`strace`) は `stage0/tests/intrinsic_syscalls.rs`。

use crate::confine::{ALWAYS_DENY, DENY_WITHOUT};
use ksn_verify::kir_intrinsics::INTRINSICS;

/// 実行時の基本表 (G2 の (c)): 葉と関係なく起きうるシステムコール (確保・ロックの待ち・シグナル・終了・単調時計)。
pub const BASE_SYS: &[&str] = &[
    "brk", "mmap", "munmap", "mremap", "mprotect", "madvise", "futex", "sched_yield", "rt_sigaction", "rt_sigprocmask", "sigaltstack", "exit", "exit_group",
    "getpid", "gettid", "tgkill", "set_robust_list", "rseq", "clock_gettime", "clock_nanosleep", "nanosleep",
];

const HANDLE: &[&str] = &[
    "read", "write", "readv", "writev", "pread64", "pwrite64", "close", "fstat", "newfstatat", "fcntl", "lseek", "fsync", "fdatasync", "getdents64", "openat", "openat2",
    "mkdirat", "unlinkat", "renameat", "renameat2", "getcwd", "poll", "ppoll", "accept", "accept4", "getsockname", "getpeername", "setsockopt", "getsockopt",
    "shutdown", "sendto", "recvfrom", "recvmsg", "sendmsg", "kill", "wait4", "waitid", "getrandom", "epoll_create1", "epoll_ctl", "epoll_wait", "eventfd2",
];

/// 葉 → その葉の関数が使ってよいシステムコール (基本表に無い分)。io.handle は取っ手 (fd) への操作と、取っ手を開く相対 (`*at`) の操作。
pub const LEAF_SYS: &[(&str, &[&str])] = &[
    ("io.handle", HANDLE),
    ("io.fs.read", &["openat", "newfstatat", "stat", "fstat", "getdents64", "read", "close", "lseek"]),
    ("io.fs.write", &["openat", "mkdir", "mkdirat", "rmdir", "unlink", "unlinkat", "rename", "renameat", "renameat2", "getrandom", "newfstatat", "fstat", "write", "close"]),
    ("io.console.in", &["read"]),
    ("io.console.out", &["write"]),
    ("io.console.err", &["write"]),
    (
        "io.net.connect",
        &[
            "socket", "connect", "bind", "getsockname", "getpeername", "setsockopt", "getsockopt", "fcntl", "ioctl", "poll", "ppoll", "sendto", "recvfrom", "recvmsg",
            "sendmsg", "openat", "newfstatat", "fstat", "read", "close", "lseek", "uname",
        ],
    ),
    ("io.net.listen", &["socket", "bind", "listen", "setsockopt", "getsockname", "fcntl", "close"]),
    (
        "process.spawn",
        &[
            "pipe", "pipe2", "clone", "clone3", "vfork", "execve", "execveat", "wait4", "waitid", "dup2", "dup3", "fcntl", "chdir", "fchdir", "read", "write", "poll",
            "close", "openat", "prlimit64",
        ],
    ),
    ("process.exit", &[]),
    ("rand", &["getrandom", "openat", "read", "close"]),
    ("time.mono", &[]),
    ("time.wall", &["gettimeofday"]),
    ("thread", &["clone3", "clone", "epoll_create1", "epoll_ctl", "epoll_wait", "eventfd2", "poll"]),
    ("env.args", &[]),
    ("env.vars", &[]),
];

fn allowed(leaf: &str) -> &'static [&'static str] {
    LEAF_SYS.iter().find(|(l, _)| *l == leaf).map_or(&[], |(_, s)| *s)
}

#[test]
fn declared_syscalls_fit_the_leaves_and_the_g14_tables() {
    for r in INTRINSICS {
        for s in r.sys {
            assert!(!ALWAYS_DENY.contains(s), "{}: 常に拒むシステムコール {} を申告している", r.key, s);
            let by_leaf = r.uses.iter().any(|u| allowed(u).contains(s));
            assert!(by_leaf || BASE_SYS.contains(s), "{}: システムコール {} は葉 {:?} も基本表も許さない", r.key, s, r.uses);
            for (leaves, denied) in DENY_WITHOUT {
                if denied.contains(s) {
                    assert!(r.uses.iter().any(|u| leaves.contains(u)), "{}: {} は葉 {:?} が無いと seccomp が拒む", r.key, s, leaves);
                }
            }
        }
    }
}

#[test]
fn leaf_table_does_not_grant_what_g14_denies() {
    for (leaf, syscalls) in LEAF_SYS {
        for s in *syscalls {
            assert!(!ALWAYS_DENY.contains(s), "葉 {} が常に拒む {} を許している", leaf, s);
            for (leaves, denied) in DENY_WITHOUT {
                assert!(!denied.contains(s) || leaves.contains(leaf), "葉 {} が {} を許すが、拒む組 {:?} に葉が入っていない", leaf, s, leaves);
            }
        }
    }
    for (_, denied) in DENY_WITHOUT {
        for s in *denied {
            assert!(!BASE_SYS.contains(s) && !HANDLE.contains(s), "拒む組の {} が基本表か io.handle に入っている", s);
        }
    }
}

/// 葉の無い (純粋な) intrinsic が OS に触る名前を持たない: 申告が空で、書く引数だけが記憶域の前提になる。
#[test]
fn pure_intrinsics_declare_no_syscalls() {
    let pure = INTRINSICS.iter().filter(|r| r.uses.is_empty()).count();
    assert!(pure > 500, "葉の無い行が少なすぎる: {}", pure);
    assert!(INTRINSICS.iter().filter(|r| r.uses.is_empty()).all(|r| r.sys.is_empty()));
}
