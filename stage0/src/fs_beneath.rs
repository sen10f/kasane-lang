//! `std.fs.Dir` (ディレクトリの取っ手) と `open_file_beneath`、書きの Dir `std.fs.WriteDir` の `create_beneath`・`append_beneath` の本体。
//! 参照実行器・木走査の実行器・バイトコードの VM が同じものを呼ぶ (結果がそろうように)。
//!
//! 規則: `rel` は相対パスだけ。空・`/` で始まる・NUL を含む・`..` を含むものは拒む (InvalidInput)。
//! 途中のどの成分も symlink なら拒む (ELOOP)。Linux は `openat2` (`RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS`) を使い、
//! カーネルが無い (ENOSYS) ときだけ成分ごとの `openat(O_NOFOLLOW)` に落ちる。他の Unix も成分ごとの検査。
//! Windows は未対応 (Unsupported) で、黙ってリンクを辿ることはしない。
//! 書きは最後の成分だけを `O_WRONLY | O_CREAT` (と `O_TRUNC` か `O_APPEND`) で開き、規則は読みと同じ。

use std::fs::File;
use std::io;

/// R1: パスで取る std.fs の関数の、範囲の照合をしない OS の取得 (`std.fs.os_*`、fs.sig) と公開の名前 (fs.ksnl の照合の本体) を、
/// 下ろしと木走査が使う 1 つの名前 (前の公開の原始操作の名前) に写す。どちらでもなければ None。
pub(crate) fn fs_os_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "std.fs.os_open" | "std.fs.open" => "std.fs.open",
        "std.fs.os_create" | "std.fs.create" => "std.fs.create",
        "std.fs.os_open_append" | "std.fs.open_append" => "std.fs.open_append",
        "std.fs.os_exists" | "std.fs.exists" => "std.fs.exists",
        "std.fs.os_remove_file" | "std.fs.remove_file" => "std.fs.remove_file",
        "std.fs.os_rename" | "std.fs.rename" => "std.fs.rename",
        "std.fs.os_create_dir" | "std.fs.create_dir" => "std.fs.create_dir",
        "std.fs.os_remove_dir" | "std.fs.remove_dir" => "std.fs.remove_dir",
        "std.fs.os_stat" | "std.fs.stat_raw" => "std.fs.stat_raw",
        "std.fs.os_read_dir" | "std.fs.read_dir_raw" => "std.fs.read_dir_raw",
        "std.fs.os_open_dir" | "std.fs.open_dir_raw" | "std.fs.Dir.open" => "std.fs.open_dir_raw",
        "std.fs.os_open_write_dir" | "std.fs.WriteDir.open" => "std.fs.WriteDir.open",
        "std.fs.os_create_temp" | "std.fs.create_temp_raw" => "std.fs.create_temp_raw",
        _ => return None,
    })
}

/// R1: procfs・sysfs・/dev を範囲の根の下に含めない (設計_エフェクトの細分化.md 4.3)。`f` (根の Dir `dir` の下で開いたもの) が
/// そこにあり、根そのものが同じ所に無ければ EACCES。/dev は devtmpfs が tmpfs と同じ印なので /dev の st_dev で見る。
#[cfg(target_os = "linux")]
pub(crate) fn check_special(dir: &File, f: &File) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::io::AsRawFd;
    // procfs・sysfs と、その下と /dev の下に mount される擬似 FS (sysrt.c の special_fs と同じ表):
    // binfmt_misc・cgroup・cgroup2・debugfs・tracefs・securityfs・bpf・pstore・efivarfs・configfs・fusectl・devpts・mqueue・hugetlbfs。
    const SPECIAL: [i64; 16] = [
        0x9fa0, 0x6265_6572, 0x4249_4e4d, 0x0027_e0eb, 0x6367_7270, 0x6462_6720, 0x7472_6163, 0x7363_6673, 0xcafe_4a11, 0x6165_676c, 0xde5e_81e4, 0x6265_6570, 0x6573_5543, 0x1cd1,
        0x1980_0202, 0x9584_58f6,
    ];
    let fstype = |fd: i32| -> io::Result<i64> {
        // SAFETY: statfs は書き込み先の構造体だけを満たす。fd は開いている記述子。
        let mut st: libc::statfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstatfs(fd, &mut st) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(st.f_type as i64)
    };
    let (ft, dt) = (fstype(f.as_raw_fd())?, fstype(dir.as_raw_fd())?);
    let dev = std::fs::metadata("/dev").map(|m| m.dev()).ok();
    let (fd_dev, dir_dev) = (f.metadata()?.dev(), dir.metadata()?.dev());
    let special = |t: i64, d: u64| SPECIAL.contains(&t) || Some(d) == dev;
    if special(ft, fd_dev) && !(ft == dt && fd_dev == dir_dev) {
        return Err(io::Error::from_raw_os_error(libc::EACCES));
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn check_special(_dir: &File, _f: &File) -> io::Result<()> {
    Ok(())
}

/// `File` を開いている記述子の道 (`/proc/self/fd/N`)。開いている Dir の中身を読むのに使う (`ReadDirAt`)。
/// shortcut: Linux の /proc に頼る。/proc の無い系では Err (範囲で絞ったときの read_dir だけ)、要れば fdopendir に替える。
#[cfg(unix)]
pub(crate) fn fd_path(f: &File) -> String {
    use std::os::unix::io::AsRawFd;
    format!("/proc/self/fd/{}", f.as_raw_fd())
}

#[cfg(not(unix))]
pub(crate) fn fd_path(_f: &File) -> String {
    String::new()
}

/// `ReadDir` の並び (`[種別 1 バイト][名前][0]` を名前のバイト順に)。
pub(crate) fn list_dir(path: &str) -> io::Result<Vec<u8>> {
    let mut ents: Vec<(Vec<u8>, u8)> = Vec::new();
    for ent in std::fs::read_dir(path)? {
        let ent = ent?;
        let name = crate::kir_exec::dir_entry_name(&ent).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        let kd = match std::fs::metadata(ent.path()) {
            Ok(md) if md.is_file() => 0u8,
            Ok(md) if md.is_dir() => 1u8,
            _ => 2u8,
        };
        ents.push((name, kd));
    }
    ents.sort();
    let mut out = Vec::new();
    for (n, kd) in &ents {
        out.push(*kd);
        out.extend_from_slice(n);
        out.push(0);
    }
    Ok(out)
}

/// 今の作業ディレクトリ (`Cwd`)。
pub(crate) fn cwd_bytes() -> io::Result<Vec<u8>> {
    let d = std::env::current_dir()?;
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(d.as_os_str().as_bytes().to_vec())
    }
    #[cfg(not(unix))]
    {
        Ok(d.to_string_lossy().into_owned().into_bytes())
    }
}

/// `std.fs.write_atomic` の一時名 (KIR の `fs.create_temp`。段 2a の EF15、細分化 5.5)。`template` の末尾の `X` (6 個以上) を
/// OS の乱数の英小文字と数字で埋め、O_CREAT|O_EXCL で書き込み専用に作る (あれば埋め直してやり直す。最後の成分の symlink は
/// 辿らない)。埋めた名前は `template` に残る。sysrt.c・wasi.c の `ksn_rt_sys_open` の create = 3 と同じ規則。
pub(crate) fn create_temp(template: &mut [u8]) -> io::Result<File> {
    const CH: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let n = template.iter().rev().take_while(|&&b| b == b'X').count();
    if n < 6 || template.contains(&0) || std::str::from_utf8(template).is_err() {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let start = template.len() - n;
    for _ in 0..100 {
        let mut r = vec![0u8; n];
        crate::natives::os_random(&mut r)?;
        for (i, b) in r.iter().enumerate() {
            template[start + i] = CH[*b as usize % CH.len()];
        }
        let path = std::str::from_utf8(template).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            r => return r,
        }
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists))
}

/// `path` をディレクトリとして開く。ディレクトリでなければ ENOTDIR。
pub(crate) fn open_dir(path: &str) -> io::Result<File> {
    if path.contains('\0') {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let f = File::open(path)?;
    if !f.metadata()?.is_dir() {
        return Err(io::Error::from_raw_os_error(not_dir_code()));
    }
    Ok(f)
}

fn not_dir_code() -> i32 {
    #[cfg(unix)]
    {
        libc::ENOTDIR
    }
    #[cfg(not(unix))]
    {
        20
    }
}

/// `rel` の形を検査する。拒むのは空・絶対・NUL・`..` と、`.` だけの成分列。
fn check_rel(rel: &str) -> io::Result<()> {
    let bad = rel.is_empty() || rel.starts_with('/') || rel.contains('\0') || rel.split('/').any(|c| c == "..");
    let has_name = rel.split('/').any(|c| !c.is_empty() && c != ".");
    if bad || !has_name {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    Ok(())
}

/// 読み: 木の中で閉じる symlink は辿り、木の外へ出るものはカーネルが拒む (RESOLVE_BENEATH だけ。R1)。
#[cfg(unix)]
pub(crate) fn open_beneath(dir: &File, rel: &str) -> io::Result<File> {
    beneath(dir, rel, libc::O_RDONLY, false)
}

/// 書きの Dir の下に作る (`append` が偽なら切り詰める) か、追記で開く。どの symlink も辿らない。
#[cfg(unix)]
pub(crate) fn write_beneath(dir: &File, rel: &str, append: bool) -> io::Result<File> {
    beneath(dir, rel, libc::O_WRONLY | libc::O_CREAT | if append { libc::O_APPEND } else { libc::O_TRUNC }, true)
}

/// R1: `dir` の下のディレクトリを開く (`mode` 1 は書き: symlink を辿らない)。`mode` 2 は種別を問わず fstat だけに使う形で
/// 開く (読みの規則。Linux は O_PATH、他は O_RDONLY|O_NONBLOCK。範囲つきの stat が FIFO で止まらず、読み権も要らない)。
#[cfg(unix)]
pub(crate) fn open_dir_beneath(dir: &File, rel: &str, mode: u64) -> io::Result<File> {
    if mode == 2 {
        return beneath(dir, rel, PATH_ACC, false);
    }
    beneath(dir, rel, libc::O_RDONLY | libc::O_DIRECTORY, mode != 0)
}

#[cfg(target_os = "linux")]
const PATH_ACC: i32 = libc::O_PATH;
#[cfg(all(unix, not(target_os = "linux")))]
const PATH_ACC: i32 = libc::O_RDONLY | libc::O_NONBLOCK;

/// `rel` の親 (書きの規則で開いた Dir。親が `dir` そのものなら None) と最後の成分。最後の成分は名前だけ (`.` は拒む)。
#[cfg(unix)]
fn parent_beneath(dir: &File, rel: &str) -> io::Result<(Option<File>, std::ffi::CString)> {
    check_rel(rel)?;
    let t = rel.trim_end_matches('/');
    let (head, last) = match t.rsplit_once('/') {
        Some((h, l)) => (h, l),
        None => ("", t),
    };
    if last.is_empty() || last == "." {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let name = std::ffi::CString::new(last).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let parent = if head.split('/').all(|c| c.is_empty() || c == ".") { None } else { Some(open_dir_beneath(dir, head, 1)?) };
    Ok((parent, name))
}

/// R1: 書きの Dir の下の unlinkat (`op` 0)・rmdir (1)・mkdirat (2)。
#[cfg(unix)]
pub(crate) fn at_beneath(dir: &File, rel: &str, op: u64) -> io::Result<()> {
    use std::os::unix::io::AsRawFd;
    let (parent, name) = parent_beneath(dir, rel)?;
    let fd = parent.as_ref().unwrap_or(dir).as_raw_fd();
    // SAFETY: fd は開いている記述子、name は NUL 終端の名前 1 つ。
    let r = unsafe {
        match op {
            0 => libc::unlinkat(fd, name.as_ptr(), 0),
            1 => libc::unlinkat(fd, name.as_ptr(), libc::AT_REMOVEDIR),
            _ => libc::mkdirat(fd, name.as_ptr(), 0o777),
        }
    };
    if r != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// R1: 書きの Dir の下の renameat。
#[cfg(unix)]
pub(crate) fn rename_beneath(dir: &File, from: &str, to: &str) -> io::Result<()> {
    use std::os::unix::io::AsRawFd;
    let (pa, na) = parent_beneath(dir, from)?;
    let (pb, nb) = parent_beneath(dir, to)?;
    let (fa, fb) = (pa.as_ref().unwrap_or(dir).as_raw_fd(), pb.as_ref().unwrap_or(dir).as_raw_fd());
    // SAFETY: 記述子は開いていて、名前は NUL 終端。
    if unsafe { libc::renameat(fa, na.as_ptr(), fb, nb.as_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// R1: 書きの Dir の下に `create_temp` と同じ規則で作る (最後の成分の symlink も辿らない)。埋めた名前は `template` に残る。
#[cfg(unix)]
pub(crate) fn temp_beneath(dir: &File, template: &mut [u8]) -> io::Result<File> {
    use std::os::unix::io::{AsRawFd, FromRawFd};
    const CH: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let n = template.iter().rev().take_while(|&&b| b == b'X').count();
    let rel = std::str::from_utf8(template).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?.to_string();
    if n < 6 {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let (parent, name) = parent_beneath(dir, &rel)?;
    let fd = parent.as_ref().unwrap_or(dir).as_raw_fd();
    let mut nm = name.into_bytes();
    let (start, nstart) = (template.len() - n, nm.len() - n);
    for _ in 0..100 {
        let mut r = vec![0u8; n];
        crate::natives::os_random(&mut r)?;
        for (i, b) in r.iter().enumerate() {
            template[start + i] = CH[*b as usize % CH.len()];
            nm[nstart + i] = template[start + i];
        }
        let c = std::ffi::CString::new(nm.clone()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        // SAFETY: fd は開いている記述子、c は NUL 終端の名前。
        let f = unsafe { libc::openat(fd, c.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o666 as libc::c_uint) };
        if f >= 0 {
            // SAFETY: 成功した openat の戻り値は新しい記述子で、この File だけが持つ。
            return Ok(unsafe { File::from_raw_fd(f) });
        }
        let e = io::Error::last_os_error();
        if e.raw_os_error() != Some(libc::EEXIST) {
            return Err(e);
        }
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists))
}

/// `acc` は最後の成分を開く旗 (`O_RDONLY` か書きの旗)。`nofollow` なら途中も最後もどの symlink も辿らない (書き)、
/// 偽なら木の中の symlink は辿る (読み。カーネルが無い経路は成分ごとに辿らない側に倒れる)。開いた後に procfs・sysfs・/dev を拒む。
#[cfg(unix)]
fn beneath(dir: &File, rel: &str, acc: i32, nofollow: bool) -> io::Result<File> {
    use std::os::unix::io::AsRawFd;
    check_rel(rel)?;
    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        match openat2_beneath(dir.as_raw_fd(), rel, acc, nofollow) {
            Err(e) if e.raw_os_error() == Some(libc::ENOSYS) => {}
            Err(e) => return Err(e),
            Ok(f) => {
                check_special(dir, &f)?;
                return Ok(f);
            }
        }
    }
    let f = componentwise(dir.as_raw_fd(), rel, acc)?;
    check_special(dir, &f)?;
    Ok(f)
}

#[cfg(not(unix))]
pub(crate) fn open_beneath(_dir: &File, rel: &str) -> io::Result<File> {
    check_rel(rel)?;
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(not(unix))]
pub(crate) fn write_beneath(_dir: &File, rel: &str, _append: bool) -> io::Result<File> {
    check_rel(rel)?;
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(not(unix))]
pub(crate) fn open_dir_beneath(_dir: &File, _rel: &str, _mode: u64) -> io::Result<File> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(not(unix))]
pub(crate) fn at_beneath(_dir: &File, _rel: &str, _op: u64) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(not(unix))]
pub(crate) fn rename_beneath(_dir: &File, _from: &str, _to: &str) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(not(unix))]
pub(crate) fn temp_beneath(_dir: &File, _template: &mut [u8]) -> io::Result<File> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
fn openat2_beneath(dirfd: i32, rel: &str, acc: i32, nofollow: bool) -> io::Result<File> {
    use std::ffi::CString;
    use std::os::unix::io::FromRawFd;
    // openat2(2) の番号は x86_64 と aarch64 で 437。RESOLVE_* の値はカーネルの uapi (linux/openat2.h) と同じ。
    const SYS_OPENAT2: libc::c_long = 437;
    const RESOLVE_NO_SYMLINKS: u64 = 0x04;
    const RESOLVE_BENEATH: u64 = 0x08;
    #[repr(C)]
    struct OpenHow {
        flags: u64,
        mode: u64,
        resolve: u64,
    }
    let cpath = CString::new(rel).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let how = OpenHow {
        flags: (acc | libc::O_CLOEXEC) as u64,
        // openat2 は O_CREAT の無いときの mode を EINVAL で拒む
        mode: if acc & libc::O_CREAT != 0 { 0o666 } else { 0 },
        resolve: if nofollow { RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS } else { RESOLVE_BENEATH },
    };
    // SAFETY: cpath は NUL 終端の有効な文字列、how は openat2 の期待する並びの構造体で、大きさも正しく渡す。
    let fd = unsafe { libc::syscall(SYS_OPENAT2, dirfd, cpath.as_ptr(), &how as *const OpenHow, std::mem::size_of::<OpenHow>()) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: 成功した openat2 の戻り値は新しい記述子で、この File だけが持つ。
    Ok(unsafe { File::from_raw_fd(fd as i32) })
}

/// 成分ごとに `openat(O_NOFOLLOW)` で下る。途中の成分は `O_DIRECTORY` で開き、どれも symlink なら ELOOP。
#[cfg(unix)]
fn componentwise(dirfd: i32, rel: &str, acc: i32) -> io::Result<File> {
    use std::ffi::CString;
    use std::os::unix::io::{AsRawFd, FromRawFd};
    let comps: Vec<&str> = rel.split('/').filter(|c| !c.is_empty() && *c != ".").collect();
    let mut cur: Option<File> = None;
    let last = comps.len() - 1;
    for (i, c) in comps.iter().enumerate() {
        let cname = CString::new(*c).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        let base = cur.as_ref().map_or(dirfd, |f| f.as_raw_fd());
        let flags = libc::O_CLOEXEC | libc::O_NOFOLLOW | if i != last { libc::O_RDONLY | libc::O_DIRECTORY } else { acc };
        // SAFETY: base は開いている記述子 (dirfd か cur)、cname は NUL 終端。mode は O_CREAT のときだけ読まれる。
        let fd = unsafe { libc::openat(base, cname.as_ptr(), flags, 0o666 as libc::c_uint) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: 成功した openat の戻り値は新しい記述子で、この File だけが持つ。
        cur = Some(unsafe { File::from_raw_fd(fd) });
    }
    let f = cur.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    // O_PATH|O_NOFOLLOW は最後の symlink そのものを開くので、他の成分と同じく ELOOP にそろえる。
    if acc == PATH_ACC && f.metadata()?.file_type().is_symlink() {
        return Err(io::Error::from_raw_os_error(libc::ELOOP));
    }
    Ok(f)
}

/// `fstat` の field (0 大きさ、1 種別 (0 ファイル / 1 ディレクトリ / 2 それ以外)、2 更新時刻 (UNIX からのナノ秒、範囲外は 0))。
pub(crate) fn stat_field(f: &File, field: u64) -> io::Result<u64> {
    let md = f.metadata()?;
    Ok(match field {
        0 => md.len(),
        1 => {
            if md.is_file() {
                0
            } else if md.is_dir() {
                1
            } else {
                2
            }
        }
        _ => md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos().min(u64::MAX as u128) as u64)
            .unwrap_or(0),
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::io::AsRawFd;

    /// `openat2` を使わない成分ごとの経路 (他の Unix と、カーネルに無い Linux の経路) も、symlink を拒み、通常の入れ子を開くこと。
    #[test]
    fn componentwise_refuses_symlinks_and_opens_nested_files() {
        let d = std::env::temp_dir().join(format!("ksn_fsbeneath_unit_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("sub").join("f.txt"), "x").unwrap();
        std::os::unix::fs::symlink("sub/f.txt", d.join("ln")).unwrap();
        std::os::unix::fs::symlink("sub", d.join("dl")).unwrap();
        let root = open_dir(d.to_str().unwrap()).unwrap();
        let rd = libc::O_RDONLY;
        let wr = libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC;
        assert!(componentwise(root.as_raw_fd(), "sub/f.txt", rd).is_ok());
        assert!(componentwise(root.as_raw_fd(), "ln", rd).is_err());
        assert!(componentwise(root.as_raw_fd(), "dl/f.txt", rd).is_err());
        assert!(open_beneath(&root, "../x").is_err());
        // 書きの経路も、symlink (ファイル・ディレクトリ経由) を拒み、入れ子に作る
        assert!(componentwise(root.as_raw_fd(), "sub/new.txt", wr).is_ok());
        assert!(d.join("sub").join("new.txt").exists());
        assert!(componentwise(root.as_raw_fd(), "ln", wr).is_err());
        assert!(componentwise(root.as_raw_fd(), "dl/g.txt", wr).is_err());
        assert!(!d.join("sub").join("g.txt").exists());
        assert!(write_beneath(&root, "../x", false).is_err());
        assert_eq!(std::fs::read_to_string(d.join("sub").join("f.txt")).unwrap(), "x");
        drop(root);
        let _ = std::fs::remove_dir_all(&d);
    }
}
