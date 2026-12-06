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

#[cfg(unix)]
pub(crate) fn open_beneath(dir: &File, rel: &str) -> io::Result<File> {
    beneath(dir, rel, libc::O_RDONLY)
}

/// 書きの Dir の下に作る (`append` が偽なら切り詰める) か、追記で開く。
#[cfg(unix)]
pub(crate) fn write_beneath(dir: &File, rel: &str, append: bool) -> io::Result<File> {
    beneath(dir, rel, libc::O_WRONLY | libc::O_CREAT | if append { libc::O_APPEND } else { libc::O_TRUNC })
}

/// `acc` は最後の成分を開く旗 (`O_RDONLY` か書きの旗)。
#[cfg(unix)]
fn beneath(dir: &File, rel: &str, acc: i32) -> io::Result<File> {
    use std::os::unix::io::AsRawFd;
    check_rel(rel)?;
    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        match openat2_beneath(dir.as_raw_fd(), rel, acc) {
            Err(e) if e.raw_os_error() == Some(libc::ENOSYS) => {}
            other => return other,
        }
    }
    componentwise(dir.as_raw_fd(), rel, acc)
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

#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
fn openat2_beneath(dirfd: i32, rel: &str, acc: i32) -> io::Result<File> {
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
        resolve: RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS,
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
    cur.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))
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
