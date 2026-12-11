//! 検査器・KIR 実行系が共有する組み込みの名前の表と、OS の乱数・`io::Error` の分類。
//! (木走査の実装は廃止した。VM / LLVM の実体は `kir_lower*.rs` / `vm/` / `sysrt.c`。)

pub const NATIVE_NAMES: &[&str] = &[
    "core.mem.drop", "core.mem.swap", "core.mem.replace", "core.mem.size_of", "core.panic.panic",
    "core.panic.todo", "core.panic.unreachable", "core.check.eq", "core.check.is_true", "std.io.print_line", "std.io.write_stderr", "std.io.stdin", "std.io.stdout", "std.io.stderr", "std.process.exit",
    "std.process.abort", "std.env.arg", "std.env.arg_count", "std.env.os_var", "std.env.scope_table_raw", "core.iter.range", "core.iter.map",
    "core.iter.filter", "core.iter.enumerate", "core.iter.take", "core.iter.count", "core.iter.fold",
    "core.str.from_utf8", "alloc.vec.Vec.new", "alloc.raw.Buf.new", "alloc.raw.Buf.with_capacity", "alloc.vec.Vec.with_capacity", "alloc.string.String.new",
    "alloc.string.String.from_str", "alloc.string.String.replace", "alloc.string.String.join",
    "alloc.collections.HashMap.new", "alloc.collections.BtreeMap.new",
    "alloc.boxed.Box.new", "alloc.boxed.Box.into_dyn", "alloc.closure.pack", "alloc.closure.try_clone", "std.time.Instant.now", "std.time.system_nanos", "std.time.Duration.from_millis", "std.thread.spawn", "std.thread.spawn_deep",
    "std.thread.sleep", "std.thread.yield_now", "std.sync.channel", "std.sync.Mutex.new", "std.sync.RwLock.new", "core.sync.AtomicBool.new", "core.sync.AtomicU64.new", "core.sync.AtomicUsize.new",
    "std.task.block_on", "std.task.block_on_threads", "std.task.spawn", "std.task.spawn_local", "std.task.yield_now", "std.task.await_js", "std.task.wait_io",
    "std.rand.Rng.from_seed", "std.rand.Rng.from_entropy", "std.rand.fill_secure", "std.fs.os_exists", "std.fs.os_remove_file", "std.fs.os_open", "std.fs.os_open_dir", "std.fs.os_open_write_dir", "std.fs.open_beneath_raw", "std.fs.stat_fd_raw",
    "std.fs.os_create", "std.fs.read_to_end", "std.fs.os_open_append", "std.fs.os_create_temp", "std.fs.os_rename", "std.fs.os_create_dir", "std.fs.os_remove_dir", "std.fs.os_stat", "std.fs.os_read_dir", "std.fs.os_cwd", "std.fs.scope_table_raw", "std.net.os_connect", "std.net.os_listen", "std.net.UdpSocket.os_bind", "std.net.os_resolve_raw", "std.process.Command.new",
    "std.net.os_connect_timeout", "std.net.scope_table_raw", "std.net.os_own_port",
];

const NUM_EXTRA: &[&str] = &[
    "abs", "max", "min", "count_ones", "leading_zeros", "trailing_zeros", "successor", "to_f64", "from_str_radix", "parse", "parse_decimal",
    "to_bits", "from_bits", "rem", "sqrt", "floor", "ceil", "sin", "cos", "tan", "exp", "ln", "powi", "trunc",
    "round_ties_even", "is_nan", "is_finite", "atan2", "nearest_to_f32", "then_some", "is_ascii_alphabetic",
    "is_ascii_digit", "is_ascii_whitespace", "len_utf8", "to_ascii_lowercase", "to_ascii_uppercase", "to_u32",
    "try_from_u32",
];

pub fn known_num(name: &str) -> bool {
    ["wrapping_", "checked_", "saturating_", "from_", "try_from_", "trunc_to_"].iter().any(|p| name.starts_with(p))
        || NUM_EXTRA.contains(&name)
}

/// OS の乱数で `buf` を埋める (暗号用途に使える。設計_KIR.md 26 章)。Linux は getrandom(2) (ENOSYS なら /dev/urandom)、
/// Windows は `RtlGenRandom` (`SystemFunction036`)、ほかの Unix は /dev/urandom。KIR の `ksn_rt_sys_random` (sysrt.c) と同じ源。
pub fn os_random(buf: &mut [u8]) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        #[link(name = "advapi32")]
        extern "system" {
            #[link_name = "SystemFunction036"]
            fn RtlGenRandom(buf: *mut u8, len: u32) -> u8;
        }
        for chunk in buf.chunks_mut(1 << 30) {
            // SAFETY: `chunk` は有効な書き込み可能な領域で、長さは `len` (u32) に収まる (1 GiB ずつ)。
            if unsafe { RtlGenRandom(chunk.as_mut_ptr(), chunk.len() as u32) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let mut done = 0usize;
        #[cfg(target_os = "linux")]
        {
            extern "C" {
                fn getrandom(buf: *mut u8, buflen: usize, flags: u32) -> isize;
            }
            while done < buf.len() {
                // SAFETY: `buf[done..]` は有効な書き込み可能な領域で、長さは `buflen` と一致する。
                let r = unsafe { getrandom(buf[done..].as_mut_ptr(), buf.len() - done, 0) };
                if r < 0 {
                    let e = std::io::Error::last_os_error();
                    match e.raw_os_error() {
                        Some(4) => continue, // EINTR
                        Some(38) => break,   // ENOSYS: /dev/urandom へ
                        _ => return Err(e),
                    }
                } else {
                    done += r as usize;
                }
            }
            if done == buf.len() {
                return Ok(());
            }
        }
        use std::io::Read;
        std::fs::File::open("/dev/urandom")?.read_exact(&mut buf[done..])
    }
}

/// OS の乱数源が読めないときの文言 (KIR の `Eprint` と同じ文字列)。
pub const ENTROPY_FAILED: &str = "ksn: std.rand.Rng.from_entropy: OS の乱数源が読めない\n";

/// `std::io::Error` に対応する `std.io.ErrorKind` の変種名 (KIR の `write` も同じ対応を使う。設計_KIR.md 12.2)。
pub fn io_kind_name(e: &std::io::Error) -> &'static str {
    use std::io::ErrorKind as K;
    match e.kind() {
        K::NotFound => "NotFound",
        K::PermissionDenied => "PermissionDenied",
        K::AlreadyExists => "AlreadyExists",
        K::InvalidInput => "InvalidInput",
        K::UnexpectedEof => "UnexpectedEof",
        K::BrokenPipe => "BrokenPipe",
        K::Interrupted => "Interrupted",
        K::OutOfMemory => "OutOfMemory",
        K::TimedOut | K::WouldBlock => "TimedOut",
        _ => "Other",
    }
}

pub const DEADLOCK_JOIN: &str = "deadlock: a thread waits for itself, or two threads wait for each other (the interpreter runs each thread to completion and cannot suspend one)";
pub const DEADLOCK_LOCK: &str = "deadlock: lock() on a Mutex that another thread holds, and every live thread is waiting";
// 全員待ちの文言は書き出しの上限 (256 バイト。diag.rs) に収め、後ろの直し方の案内が切れないようにする (rt_semantics.rs で固定)。
pub const DEADLOCK_RECV: &str =
    "deadlock: recv() on an empty channel whose Sender is still alive, and no other thread can run. Drop the Sender when done sending";

pub const DEADLOCK_SEND: &str = "deadlock: send() on a full channel whose Receiver is still alive, and no other thread can run. \
Receive before sending more, or give the channel a larger capacity";

pub fn py_float32(f: f32) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if f == f.trunc() && f.abs() < 1e16 {
        return format!("{:.1}", f);
    }
    format!("{}", f)
}

pub fn py_float(f: f64) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if f == f.trunc() && f.abs() < 1e16 {
        return format!("{:.1}", f);
    }
    format!("{}", f)
}

pub(crate) fn unhex(s: &str) -> String {
    let bytes: Vec<u8> = (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap_or(0)).collect();
    String::from_utf8_lossy(&bytes).to_string()
}

pub(crate) fn parse_int(s: &str) -> i128 {
    s.parse::<i128>().unwrap_or_else(|_| s.parse::<u128>().map(|u| u as i128).unwrap_or(0))
}

/// 生ポインタの値の型名 (`Val::Int` の型名) と要素型の対応。扱うのはスカラーだけ。
const PTR_TAGS: &[(&str, &str)] = &[
    ("i8", "*i8"),
    ("i16", "*i16"),
    ("i32", "*i32"),
    ("i64", "*i64"),
    ("isize", "*isize"),
    ("u8", "*u8"),
    ("u16", "*u16"),
    ("u32", "*u32"),
    ("u64", "*u64"),
    ("usize", "*usize"),
    ("f32", "*f32"),
    ("f64", "*f64"),
    ("bool", "*bool"),
];

pub(crate) fn ptr_tag(elem: &str) -> Option<&'static str> {
    PTR_TAGS.iter().find(|(e, _)| *e == elem).map(|(_, t)| *t)
}

/// `alloc/vec.ksn` が Kasane で書いた `Vec` の基本メソッド (`Vec` の値は構造体 `{ buf }`)。
pub const KASANE_VEC_BASE: &[&str] = &["as_mut_slice", "as_slice", "capacity", "clear", "insert", "is_empty", "len", "pop", "push", "remove", "reserve", "truncate"];

/// `alloc/string.ksn` が Kasane で書いた `String` の基本メソッド (`Buf<u8>` の上)。
pub const KASANE_STRING_BASE: &[&str] = &["clear", "is_empty", "len", "push", "push_bytes", "push_i64", "push_str", "push_u64", "reserve_bytes"];
