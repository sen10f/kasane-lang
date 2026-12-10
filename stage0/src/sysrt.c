/* ネイティブ生成 (LLVM) の OS ランタイム (std.fs / std.net / std.process)。
 * cli.rs (`runtime_c_args`) がこのファイルを `include_str!` で埋め込み、IR が `ksn_rt_sys_` の関数を
 * 参照するときだけ、リンク時に C コンパイラで一緒にコンパイルする (kir_rt.c と同じ仕組み)。
 *
 * 規約: 戻り値は i64。0 以上なら成功 (値は関数ごと)、-1 なら失敗で、エラーを e[0..2] に書く。
 *   e[0] = std.io.ErrorKind のバリアント番号 (spec/stdlib/std/io.sig の宣言順)、e[1] = 発生源の OS エラー番号。
 * std.net.Error は e[1] だけを使う (OS エラー番号が無いときは -1)。
 * 振る舞いはインタプリタ (natives.rs / net.rs) と同じにする。 */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#ifdef _WIN32
#define _CRT_RAND_S /* rand_s (乱数の OS 源) を出す */
#endif
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <errno.h>
#include <fcntl.h>
#include <sys/types.h>
#include <sys/stat.h>
#if defined(__linux__)
#include <sys/random.h> /* getrandom(2) */
#endif
#if defined(__APPLE__)
#include <mach/mach_time.h> /* mach_absolute_time */
#endif

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <winsock2.h>
#include <ws2tcpip.h>
#include <io.h>
#include <direct.h>
#include <windows.h>
#else
#include <unistd.h>
#if defined(__linux__)
#include <sys/syscall.h>
#include <sys/vfs.h> /* fstatfs (R1 の procfs・sysfs の除外) */
#include <linux/futex.h>
#endif
#include <signal.h>
#include <spawn.h>
#include <sys/wait.h>
#include <sys/mman.h>
#include <poll.h>
#include <netinet/tcp.h>
#include <time.h>
#include <pthread.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <netdb.h>
#include <netinet/in.h>
#include <arpa/inet.h>
#include <sys/un.h>
#endif

typedef uint8_t u8;
typedef uint64_t u64;
typedef int64_t i64;
typedef int32_t i32;

/* std.io.ErrorKind のバリアント番号 (spec/stdlib/std/io.sig の宣言順。TimedOut は Other の前)。 */
enum { K_NOT_FOUND = 0, K_PERMISSION_DENIED, K_ALREADY_EXISTS, K_INVALID_INPUT, K_UNEXPECTED_EOF, K_BROKEN_PIPE, K_INTERRUPTED, K_OUT_OF_MEMORY, K_TIMED_OUT, K_OTHER };

/* errno から ErrorKind を決める (Rust の標準ライブラリと同じ対応。タイムアウトの EAGAIN は WouldBlock だが、木走査と同じく TimedOut にする)。 */
static i32 kind_of(int err) {
    switch (err) {
    case ENOENT: return K_NOT_FOUND;
    case EACCES:
    case EPERM: return K_PERMISSION_DENIED;
    case EEXIST: return K_ALREADY_EXISTS;
    case EINVAL: return K_INVALID_INPUT;
    case EPIPE: return K_BROKEN_PIPE;
    case EINTR: return K_INTERRUPTED;
    case ENOMEM: return K_OUT_OF_MEMORY;
    case EAGAIN:
    case ETIMEDOUT: return K_TIMED_OUT;
    default: return K_OTHER;
    }
}

static i64 fail(i32 *e, int err) {
    e[0] = kind_of(err);
    e[1] = (i32)err;
    return -1;
}

/* OS エラー番号を持たない std.io.Error (InvalidInput、番号 0)。 */
static i64 fail_invalid(i32 *e) {
    e[0] = K_INVALID_INPUT;
    e[1] = 0;
    return -1;
}

/* OS エラー番号を持たない std.net.Error (番号 -1)。 */
static i64 fail_net(i32 *e) {
    e[0] = K_OTHER;
    e[1] = -1;
    return -1;
}

/* panic の書き出し。ksn のビルドは kir_rt.c を必ず一緒にリンクし、その定義 (上限と逃がしは stage0/src/diag.rs と同じ) が勝つ。
 * これは sysrt.c だけを単独で試す C の試験のための代わり (上限なしでそのまま書く)。 */
__attribute__((weak)) void ksn_rt_diag_panic(const char *msg) {
    fputs(msg, stderr);
    fputc('\n', stderr);
    exit(101);
}

/* OS の乱数で `n` バイトを `p` に書く (std.rand.fill_secure と Rng.from_entropy の源。設計_KIR.md 26 章)。
 * Linux は getrandom(2) (無ければ /dev/urandom)、Windows は rand_s、ほかの Unix は /dev/urandom。
 * 成功は 0、失敗は -1 (e[0..2] にエラー)。インタプリタの natives.rs の os_random と同じ源。 */
/* 失敗: `e` が NULL なら (致命的な形。`Rng.from_entropy`) 文言を出して終了コード 101 で終わる。そうでなければ Err にする。 */
static i64 random_fail(i32 *e, int err) {
    if (!e) {
        fputs("ksn: std.rand.Rng.from_entropy: OS の乱数源が読めない\n", stderr);
        exit(101);
    }
    return fail(e, err);
}

i64 ksn_rt_sys_random(u8 *p, u64 n, i32 *e) {
#ifdef _WIN32
    u64 i = 0;
    while (i < n) {
        unsigned int w;
        if (rand_s(&w) != 0) return random_fail(e, EIO);
        for (int k = 0; k < 4 && i < n; k++) p[i++] = (u8)(w >> (8 * k));
    }
    return 0;
#else
#if defined(__linux__)
    u64 got = 0;
    while (got < n) {
        ssize_t r = getrandom(p + got, (size_t)(n - got), 0);
        if (r < 0) {
            if (errno == EINTR) continue;
            if (errno == ENOSYS) break; /* 古いカーネル: /dev/urandom へ */
            return random_fail(e, errno);
        }
        got += (u64)r;
    }
    if (got == n) return 0;
    p += got;
    n -= got;
#endif
    int fd = open("/dev/urandom", O_RDONLY | O_CLOEXEC);
    if (fd < 0) return random_fail(e, errno);
    u64 k = 0;
    while (k < n) {
        ssize_t r = read(fd, p + k, (size_t)(n - k));
        if (r < 0) {
            if (errno == EINTR) continue;
            int err = errno;
            close(fd);
            return random_fail(e, err);
        }
        if (r == 0) {
            close(fd);
            return random_fail(e, EIO);
        }
        k += (u64)r;
    }
    close(fd);
    return 0;
#endif
}

/* str を NUL 終端の C 文字列にする。NUL を含むなら NULL (*nul = 1)、確保に失敗しても NULL (*nul = 0)。 */
static char *cstr(const u8 *p, u64 n, int *nul) {
    *nul = 0;
    if (n > 0 && memchr(p, 0, n) != NULL) { *nul = 1; return NULL; }
    char *s = (char *)malloc(n + 1);
    if (!s) return NULL;
    if (n > 0) memcpy(s, p, n);
    s[n] = 0;
    return s;
}

/* ---------------------------------------------------------------- std.fs */

/* `p` の末尾の `X` の数 (create = 3 の埋める幅)。埋めた後は `X` でなくなるので、埋める前に 1 度だけ数える。64 で頭打ち。 */
static u64 temp_name_width(const u8 *p, u64 n) {
    u64 k = 0;
    while (k < n && k < 64 && p[n - 1 - k] == 'X') k++;
    return k;
}

/* `p` の末尾の `k` バイトを OS の乱数の英小文字と数字で埋める (create = 3)。`path` は同じ中身の C 文字列で、同じ所を埋める。
 * EEXIST でやり直すときも同じ `k` で埋め直す (幅を数え直すと 2 回目で 0 になる)。 */
#ifndef KSN_TEMP_RANDOM
#define KSN_TEMP_RANDOM ksn_rt_sys_random /* 試験 (tests/rt_c.rs) だけが決め打ちの乱数に差し替えて衝突の道を通す */
#else
i64 KSN_TEMP_RANDOM(u8 *p, u64 n, i32 *e);
#endif
static int fill_temp_name(u8 *p, char *path, u64 n, u64 k, i32 *e) {
    static const char ch[] = "abcdefghijklmnopqrstuvwxyz0123456789";
    u8 r[64];
    if (KSN_TEMP_RANDOM(r, k, e) != 0) return -1;
    for (u64 i = 0; i < k; i++) p[n - k + i] = (u8)(path[n - k + i] = ch[r[i] % 36]);
    return 0;
}

/* create = 2: 追記で開く (なければ作る) std.fs.open_append。
 * create = 0: 読み取り専用で開く (std.fs.open)。create = 1: 作成して切り詰め、書き込み専用 (std.fs.create)。
 * create = 3: `p` の末尾の `X` を乱数で埋めて O_EXCL で新しく作る (あれば埋め直す。std.fs.write_atomic の一時名、KIR の
 * fs.create_temp。段 2a の EF15)。埋めた名前は `p` に残る (fs_beneath.rs の create_temp と同じ規則)。戻り値は記述子。 */
i64 ksn_rt_sys_open(const u8 *p, u64 n, i32 create, i32 *e) {
    int nul;
    char *path = cstr(p, n, &nul);
    if (!path) return nul ? fail_invalid(e) : fail(e, ENOMEM);
    int fd;
    if (create == 3) {
        u64 k = temp_name_width(p, n);
        if (k < 6) { free(path); return fail_invalid(e); }
        for (int tries = 0; tries < 100; tries++) {
            if (fill_temp_name((u8 *)p, path, n, k, e) != 0) { free(path); return -1; }
#ifdef _WIN32
            fd = _open(path, _O_WRONLY | _O_CREAT | _O_EXCL | _O_BINARY, _S_IREAD | _S_IWRITE);
#else
            fd = open(path, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0666);
#endif
            if (fd >= 0 || errno != EEXIST) break;
        }
        int err = fd < 0 ? errno : 0;
        free(path);
        if (fd < 0) return fail(e, err);
        return fd;
    }
#ifdef _WIN32
    fd = create == 2 ? _open(path, _O_WRONLY | _O_CREAT | _O_APPEND | _O_BINARY, _S_IREAD | _S_IWRITE) : create ? _open(path, _O_WRONLY | _O_CREAT | _O_TRUNC | _O_BINARY, _S_IREAD | _S_IWRITE) : _open(path, _O_RDONLY | _O_BINARY);
#else
    fd = create == 2 ? open(path, O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC, 0666) : create ? open(path, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0666) : open(path, O_RDONLY | O_CLOEXEC);
#endif
    int err = errno;
    free(path);
    if (fd < 0) return fail(e, err);
    return fd;
}

/* 存在すれば 1 (リンクは辿る)。 */
i64 ksn_rt_sys_exists(const u8 *p, u64 n) {
    int nul;
    char *path = cstr(p, n, &nul);
    if (!path) return 0;
    struct stat st;
    int r = stat(path, &st);
    free(path);
    return r == 0;
}

i64 ksn_rt_sys_remove(const u8 *p, u64 n, i32 *e) {
    int nul;
    char *path = cstr(p, n, &nul);
    if (!path) return nul ? fail_invalid(e) : fail(e, ENOMEM);
#ifdef _WIN32
    int r = _unlink(path);
#else
    int r = unlink(path);
#endif
    int err = errno;
    free(path);
    if (r != 0) return fail(e, err);
    return 0;
}


i64 ksn_rt_sys_rename(const u8 *p, u64 n, const u8 *q, u64 m, i32 *e) {
    int nul, nul2;
    char *a = cstr(p, n, &nul);
    if (!a) return nul ? fail_invalid(e) : fail(e, ENOMEM);
    char *b = cstr(q, m, &nul2);
    if (!b) {
        free(a);
        return nul2 ? fail_invalid(e) : fail(e, ENOMEM);
    }
    int r = rename(a, b);
    int err = errno;
    free(a);
    free(b);
    if (r != 0) return fail(e, err);
    return 0;
}

i64 ksn_rt_sys_mkdir(const u8 *p, u64 n, i32 *e) {
    int nul;
    char *path = cstr(p, n, &nul);
    if (!path) return nul ? fail_invalid(e) : fail(e, ENOMEM);
#ifdef _WIN32
    int r = _mkdir(path);
#else
    int r = mkdir(path, 0777);
#endif
    int err = errno;
    free(path);
    if (r != 0) return fail(e, err);
    return 0;
}

i64 ksn_rt_sys_rmdir(const u8 *p, u64 n, i32 *e) {
    int nul;
    char *path = cstr(p, n, &nul);
    if (!path) return nul ? fail_invalid(e) : fail(e, ENOMEM);
#ifdef _WIN32
    int r = _rmdir(path);
#else
    int r = rmdir(path);
#endif
    int err = errno;
    free(path);
    if (r != 0) return fail(e, err);
    return 0;
}

/* リンクを辿る。field 0 = 大きさ、1 = 種別 (0 ファイル / 1 ディレクトリ / 2 それ以外)、2 = 更新時刻 (UNIX 時刻からのナノ秒。範囲外は 0)。 */
static int kind_of_mode(unsigned mode) {
    if ((mode & S_IFMT) == S_IFREG) return 0;
    if ((mode & S_IFMT) == S_IFDIR) return 1;
    return 2;
}

i64 ksn_rt_sys_stat(const u8 *p, u64 n, i32 field, i32 *e) {
    int nul;
    char *path = cstr(p, n, &nul);
    if (!path) return nul ? fail_invalid(e) : fail(e, ENOMEM);
    struct stat st;
    int r = stat(path, &st);
    int err = errno;
    free(path);
    if (r != 0) return fail(e, err);
    if (field == 0) return (i64)st.st_size;
    if (field == 1) return kind_of_mode((unsigned)st.st_mode);
#ifdef _WIN32
    i64 secs = (i64)st.st_mtime, ns = 0;
#elif defined(__APPLE__)
    i64 secs = (i64)st.st_mtimespec.tv_sec, ns = (i64)st.st_mtimespec.tv_nsec;
#else
    i64 secs = (i64)st.st_mtim.tv_sec, ns = (i64)st.st_mtim.tv_nsec;
#endif
    if (secs < 0 || secs > 9223372035LL) return 0;
    return secs * 1000000000LL + ns;
}

/* std.fs.Dir と open_file_beneath、書きの Dir (std.fs.WriteDir) の create_beneath・append_beneath (fs_beneath.rs と同じ規則)。
 * 相対パスだけ。空・`/` で始まる・NUL・`..` の成分は拒む。Linux は openat2 で、読みは RESOLVE_BENEATH だけ (木の中の symlink は
 * 辿る)、書きは RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS (R1)。カーネルに無い (ENOSYS) ときと他の Unix は成分ごとの
 * openat(O_NOFOLLOW) (読みも辿らない側に倒れる)。開いた後に procfs・sysfs・/dev を拒む (special_fs)。Windows は ENOSYS。 */
static int beneath_has_dotdot(const u8 *p, u64 n) {
    u64 s = 0;
    for (u64 i = 0; i <= n; i++) {
        if (i == n || p[i] == '/') {
            if (i - s == 2 && p[s] == '.' && p[s + 1] == '.') return 1;
            s = i + 1;
        }
    }
    return 0;
}

i64 ksn_rt_sys_opendir(const u8 *p, u64 n, i32 *e) {
    int nul;
    char *path = cstr(p, n, &nul);
    if (!path) return nul ? fail_invalid(e) : fail(e, ENOMEM);
#ifdef _WIN32
    free(path);
    return fail(e, ENOSYS);
#else
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    int err = errno;
    free(path);
    if (fd < 0) return fail(e, err);
    struct stat st;
    if (fstat(fd, &st) != 0) { err = errno; close(fd); return fail(e, err); }
    if (!S_ISDIR(st.st_mode)) { close(fd); return fail(e, ENOTDIR); }
    return fd;
#endif
}

#ifndef _WIN32
/* 範囲つきの stat が使う開き方 (fstat だけ。FIFO で止まらず読み権も要らない)。 */
#ifdef O_PATH
#define KSN_PATH_ACC O_PATH
#else
#define KSN_PATH_ACC (O_RDONLY | O_NONBLOCK)
#endif

/* acc は最後の成分を開く旗 (O_RDONLY か書きの旗)。 */
static i64 beneath_slow(int dirfd, const u8 *p, u64 n, int acc, i32 *e) {
    char *buf = (char *)malloc(n + 1);
    if (!buf) return fail(e, ENOMEM);
    memcpy(buf, p, n);
    buf[n] = 0;
    int cur = dirfd, owned = 0, err = 0;
    char *save = NULL;
    char *tok = strtok_r(buf, "/", &save);
    while (tok) {
        char *next = strtok_r(NULL, "/", &save);
        while (next && strcmp(next, ".") == 0) next = strtok_r(NULL, "/", &save);
        if (strcmp(tok, ".") == 0) { tok = next; continue; }
        int flags = O_CLOEXEC | O_NOFOLLOW | (next ? O_RDONLY | O_DIRECTORY : acc);
        int fd = openat(cur, tok, flags, 0666);
        if (fd < 0) { err = errno; break; }
        if (owned) close(cur);
        cur = fd;
        owned = 1;
        tok = next;
    }
    free(buf);
    if (err) {
        if (owned) close(cur);
        return fail(e, err);
    }
    if (!owned) return fail_invalid(e);
    /* O_PATH|O_NOFOLLOW は最後の symlink そのものを開くので、他の成分と同じく ELOOP にそろえる。 */
    struct stat st;
    if (acc == KSN_PATH_ACC && (fstat(cur, &st) != 0 || S_ISLNK(st.st_mode))) {
        close(cur);
        return fail(e, ELOOP);
    }
    return cur;
}
#endif

#ifndef _WIN32
#ifdef __linux__
/* R1: `fd` (根の Dir `dirfd` の下で開いたもの) が procfs・sysfs・その下と /dev の下の擬似 FS か /dev にあり、根そのものが
 * 同じ所に無ければ 1 (fs_beneath.rs の check_special と同じ表)。/dev は devtmpfs が tmpfs と同じ印なので /dev の st_dev で見る。 */
static int special_fs(int dirfd, int fd) {
    static const long magic[] = {0x9fa0, 0x62656572, 0x42494e4d, 0x0027e0eb, 0x63677270, 0x64626720, 0x74726163, 0x73636673,
                                 (long)0xcafe4a11, 0x6165676c, (long)0xde5e81e4, 0x62656570, 0x65735543, 0x1cd1, 0x19800202, (long)0x958458f6};
    struct statfs a, b;
    struct stat sa, sb, sd;
    if (fstatfs(fd, &a) != 0 || fstatfs(dirfd, &b) != 0 || fstat(fd, &sa) != 0 || fstat(dirfd, &sb) != 0) return 1;
    int dev_ok = stat("/dev", &sd) == 0;
    int special = dev_ok && sa.st_dev == sd.st_dev;
    for (size_t i = 0; i < sizeof magic / sizeof magic[0]; i++)
        if ((long)a.f_type == magic[i]) special = 1;
    return special && !((long)a.f_type == (long)b.f_type && sa.st_dev == sb.st_dev);
}
#else
static int special_fs(int dirfd, int fd) {
    (void)dirfd;
    (void)fd;
    return 0;
}
#endif
#endif

#ifndef _WIN32
/* 開いた `fd` を procfs・sysfs・/dev なら閉じて EACCES にする。 */
static i64 beneath_checked(int dirfd, i64 fd, i32 *e) {
    if (fd >= 0 && special_fs(dirfd, (int)fd)) {
        close((int)fd);
        return fail(e, EACCES);
    }
    return fd;
}
#endif

static i64 beneath_open(i32 dirfd, const u8 *p, u64 n, int acc, int nofollow, i32 *e) {
#ifdef _WIN32
    (void)dirfd;
    (void)p;
    (void)n;
    (void)acc;
    (void)nofollow;
    return fail(e, ENOSYS);
#else
    if (n == 0 || p[0] == '/' || memchr(p, 0, n) != NULL || beneath_has_dotdot(p, n)) return fail_invalid(e);
#if defined(__linux__) && (defined(__x86_64__) || defined(__aarch64__))
    {
        struct { u64 flags, mode, resolve; } how;
        int nul;
        char *path = cstr(p, n, &nul);
        if (!path) return fail(e, ENOMEM);
        how.flags = (u64)(acc | O_CLOEXEC);
        how.mode = (acc & O_CREAT) ? 0666 : 0; /* openat2 は O_CREAT の無いときの mode を EINVAL で拒む */
        how.resolve = nofollow ? (0x08 | 0x04) : 0x08; /* RESOLVE_BENEATH (| RESOLVE_NO_SYMLINKS) */
        long fd = syscall(437 /* openat2 */, dirfd, path, &how, sizeof how);
        int err = errno;
        free(path);
        if (fd >= 0) return beneath_checked(dirfd, (i64)fd, e);
        if (err != ENOSYS) return fail(e, err);
    }
#else
    (void)nofollow;
#endif
    i64 fd = beneath_slow(dirfd, p, n, acc, e);
    return fd < 0 ? fd : beneath_checked(dirfd, fd, e);
#endif
}

i64 ksn_rt_sys_openbeneath(i32 dirfd, const u8 *p, u64 n, i32 *e) {
#ifdef _WIN32
    return beneath_open(dirfd, p, n, 0, 0, e);
#else
    return beneath_open(dirfd, p, n, O_RDONLY, 0, e);
#endif
}

/* append が 0 なら作る (あれば切り詰める)、1 なら追記で開く (なければ作る)。 */
i64 ksn_rt_sys_writebeneath(i32 dirfd, const u8 *p, u64 n, i32 append, i32 *e) {
#ifdef _WIN32
    (void)append;
    return beneath_open(dirfd, p, n, 0, 1, e);
#else
    return beneath_open(dirfd, p, n, O_WRONLY | O_CREAT | (append ? O_APPEND : O_TRUNC), 1, e);
#endif
}

/* R1: 範囲の照合 (fs.ksn) の後の beneath の操作。`write` が 1 なら symlink を辿らない。 */
/* `write` が 2 なら種別を問わず fstat だけに使う形で開く (読みの規則。範囲つきの stat。fs_beneath.rs の open_dir_beneath)。 */
i64 ksn_rt_sys_opendirbeneath(i32 dirfd, const u8 *p, u64 n, i32 write, i32 *e) {
#ifdef _WIN32
    return beneath_open(dirfd, p, n, 0, write, e);
#else
    if (write == 2) return beneath_open(dirfd, p, n, KSN_PATH_ACC, 0, e);
    return beneath_open(dirfd, p, n, O_RDONLY | O_DIRECTORY, write, e);
#endif
}

#ifndef _WIN32
/* `p` の親を書きの規則で開き (親が `dirfd` そのものなら dirfd)、最後の成分を `*name` (malloc) に入れる。失敗は -1。 */
static int parent_beneath(i32 dirfd, const u8 *p, u64 n, char **name, i32 *e) {
    if (n == 0 || p[0] == '/' || memchr(p, 0, n) != NULL || beneath_has_dotdot(p, n)) return (int)fail_invalid(e);
    while (n > 0 && p[n - 1] == '/') n--;
    u64 s = n;
    while (s > 0 && p[s - 1] != '/') s--;
    u64 ln = n - s;
    if (ln == 0 || (ln == 1 && p[s] == '.')) return (int)fail_invalid(e);
    *name = (char *)malloc(ln + 1);
    if (!*name) return (int)fail(e, ENOMEM);
    memcpy(*name, p + s, ln);
    (*name)[ln] = 0;
    /* 親が根そのものか (どの成分も空か `.`)。成分単位で見る (`...` は名前)。 */
    int only_dots = 1;
    for (u64 i = 0, c = 0; i <= s; i++) {
        if (i < s && p[i] != '/') continue;
        if (!(i == c || (i - c == 1 && p[c] == '.'))) only_dots = 0;
        c = i + 1;
    }
    if (only_dots) return dirfd;
    i64 fd = beneath_open(dirfd, p, s, O_RDONLY | O_DIRECTORY, 1, e);
    if (fd < 0) {
        free(*name);
        *name = NULL;
        return -1;
    }
    return (int)fd;
}
#endif

/* op 0: unlinkat、1: unlinkat(AT_REMOVEDIR)、2: mkdirat。 */
i64 ksn_rt_sys_atbeneath(i32 dirfd, const u8 *p, u64 n, i32 op, i32 *e) {
#ifdef _WIN32
    (void)dirfd; (void)p; (void)n; (void)op;
    return fail(e, ENOSYS);
#else
    char *name = NULL;
    int pd = parent_beneath(dirfd, p, n, &name, e);
    if (pd < 0) return -1;
    int r = op == 2 ? mkdirat(pd, name, 0777) : unlinkat(pd, name, op == 1 ? AT_REMOVEDIR : 0);
    int err = errno;
    free(name);
    if (pd != dirfd) close(pd);
    if (r != 0) return fail(e, err);
    return 0;
#endif
}

i64 ksn_rt_sys_renamebeneath(i32 dirfd, const u8 *p, u64 n, const u8 *q, u64 m, i32 *e) {
#ifdef _WIN32
    (void)dirfd; (void)p; (void)n; (void)q; (void)m;
    return fail(e, ENOSYS);
#else
    char *a = NULL, *b = NULL;
    int pa = parent_beneath(dirfd, p, n, &a, e);
    if (pa < 0) return -1;
    int pb = parent_beneath(dirfd, q, m, &b, e);
    if (pb < 0) {
        free(a);
        if (pa != dirfd) close(pa);
        return -1;
    }
    int r = renameat(pa, a, pb, b);
    int err = errno;
    free(a);
    free(b);
    if (pa != dirfd) close(pa);
    if (pb != dirfd) close(pb);
    if (r != 0) return fail(e, err);
    return 0;
#endif
}

/* create_temp (ksn_rt_sys_open の create = 3) と同じ規則で書きの Dir の下に作る。最後の成分の symlink も辿らない。 */
i64 ksn_rt_sys_tempbeneath(i32 dirfd, const u8 *p, u64 n, i32 *e) {
#ifdef _WIN32
    (void)dirfd; (void)p; (void)n;
    return fail(e, ENOSYS);
#else
    u64 k = temp_name_width(p, n);
    if (k < 6) return fail_invalid(e);
    char *name = NULL;
    int pd = parent_beneath(dirfd, p, n, &name, e);
    if (pd < 0) return -1;
    u64 ln = strlen(name);
    if (ln < k) {
        free(name);
        if (pd != dirfd) close(pd);
        return fail_invalid(e);
    }
    int fd = -1, err = 0;
    for (int tries = 0; tries < 100; tries++) {
        static const char ch[] = "abcdefghijklmnopqrstuvwxyz0123456789";
        u8 r[64];
        if (KSN_TEMP_RANDOM(r, k, e) != 0) { err = -1; break; }
        for (u64 i = 0; i < k; i++) ((u8 *)p)[n - k + i] = (u8)(name[ln - k + i] = ch[r[i] % 36]);
        fd = openat(pd, name, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0666);
        if (fd >= 0 || errno != EEXIST) break;
    }
    if (fd < 0 && err == 0) err = errno;
    free(name);
    if (pd != dirfd) close(pd);
    if (err == -1) return -1;
    if (fd < 0) return fail(e, err);
    return fd;
#endif
}

/* 今の作業ディレクトリを buf (容量 cap) に書き、長さを返す (cap を超えるなら書かない)。 */
i64 ksn_rt_sys_cwd(u8 *buf, u64 cap, i32 *e) {
#ifdef _WIN32
    (void)buf; (void)cap;
    return fail(e, ENOSYS);
#else
    char tmp[4096];
    if (getcwd(tmp, sizeof tmp) == NULL) return fail(e, errno);
    u64 l = strlen(tmp);
    if (l <= cap) memcpy(buf, tmp, l);
    return (i64)l;
#endif
}

i64 ksn_rt_sys_fstat(i32 fd, i32 field, i32 *e) {
#ifdef _WIN32
    (void)fd;
    (void)field;
    return fail(e, ENOSYS);
#else
    struct stat st;
    if (fstat(fd, &st) != 0) return fail(e, errno);
    if (field == 0) return (i64)st.st_size;
    if (field == 1) return kind_of_mode((unsigned)st.st_mode);
#if defined(__APPLE__)
    i64 secs = (i64)st.st_mtimespec.tv_sec, ns = (i64)st.st_mtimespec.tv_nsec;
#else
    i64 secs = (i64)st.st_mtim.tv_sec, ns = (i64)st.st_mtim.tv_nsec;
#endif
    if (secs < 0 || secs > 9223372035LL) return 0;
    return secs * 1000000000LL + ns;
#endif
}

#ifndef _WIN32
#include <dirent.h>
struct dent { u8 *name; int kind; };
static int dent_cmp(const void *x, const void *y) {
    const struct dent *a = (const struct dent *)x, *b = (const struct dent *)y;
    size_t la = strlen((const char *)a->name), lb = strlen((const char *)b->name);
    int c = memcmp(a->name, b->name, la < lb ? la : lb);
    if (c != 0) return c;
    return la < lb ? -1 : la > lb ? 1 : 0;
}

/* ディレクトリの列挙。名前のバイト順に整列した `[種別][名前][0]` の並びを buf (容量 cap) に書き、必要な総バイト数を返す
 * (cap を超えるときは書かない)。種別は stat (リンクを辿る) の結果。 */
i64 ksn_rt_sys_readdir(const u8 *p, u64 n, u8 *buf, u64 cap, i32 *e) {
    int nul;
    char *path = cstr(p, n, &nul);
    if (!path) return nul ? fail_invalid(e) : fail(e, ENOMEM);
    DIR *d = opendir(path);
    if (!d) {
        int err = errno;
        free(path);
        return fail(e, err);
    }
    size_t plen = strlen(path), count = 0, room = 16;
    struct dent *ents = (struct dent *)malloc(room * sizeof(struct dent));
    int err = 0;
    if (!ents) err = ENOMEM;
    struct dirent *de;
    while (!err && (errno = 0, de = readdir(d)) != NULL) {
        if (strcmp(de->d_name, ".") == 0 || strcmp(de->d_name, "..") == 0) continue;
        size_t nl = strlen(de->d_name);
        char *full = (char *)malloc(plen + nl + 2);
        u8 *nm = (u8 *)malloc(nl + 1);
        if (!full || !nm) {
            free(full);
            free(nm);
            err = ENOMEM;
            break;
        }
        memcpy(full, path, plen);
        full[plen] = '/';
        memcpy(full + plen + 1, de->d_name, nl + 1);
        memcpy(nm, de->d_name, nl + 1);
        struct stat st;
        int kind = stat(full, &st) == 0 ? kind_of_mode((unsigned)st.st_mode) : 2;
        free(full);
        if (count == room) {
            struct dent *g = (struct dent *)realloc(ents, room * 2 * sizeof(struct dent));
            if (!g) {
                free(nm);
                err = ENOMEM;
                break;
            }
            ents = g;
            room *= 2;
        }
        ents[count].name = nm;
        ents[count].kind = kind;
        count++;
    }
    if (!err && errno != 0) err = errno;
    closedir(d);
    free(path);
    u64 total = 0;
    if (!err) {
        if (count > 1) qsort(ents, count, sizeof(struct dent), dent_cmp);
        for (size_t i = 0; i < count; i++) total += 2 + strlen((const char *)ents[i].name);
        if (total <= cap) {
            u8 *w = buf;
            for (size_t i = 0; i < count; i++) {
                size_t l = strlen((const char *)ents[i].name);
                *w++ = (u8)ents[i].kind;
                memcpy(w, ents[i].name, l);
                w += l;
                *w++ = 0;
            }
        }
    }
    for (size_t i = 0; i < count; i++) free(ents[i].name);
    free(ents);
    if (err) return fail(e, err);
    return (i64)total;
}
#else
i64 ksn_rt_sys_readdir(const u8 *p, u64 n, u8 *buf, u64 cap, i32 *e) {
    (void)p; (void)n; (void)buf; (void)cap;
    return fail(e, ENOSYS);
}
#endif

/* R1: 開いている Dir の中身 (readdir と同じ並び)。
 * shortcut: /proc/self/fd/N を通す (Linux だけ)。他の系は ENOSYS、要れば fdopendir に替える。 */
i64 ksn_rt_sys_readdirat(i32 dirfd, u8 *buf, u64 cap, i32 *e) {
#if defined(__linux__)
    char path[64];
    int l = snprintf(path, sizeof path, "/proc/self/fd/%d", (int)dirfd);
    return ksn_rt_sys_readdir((const u8 *)path, (u64)l, buf, cap, e);
#else
    (void)dirfd; (void)buf; (void)cap;
    return fail(e, ENOSYS);
#endif
}

/* 一度の read。戻り値は読んだバイト数 (0 は終端)。 */
i64 ksn_rt_sys_read(i32 fd, u8 *buf, u64 len, i32 *e) {
#ifdef _WIN32
    int r = _read(fd, buf, len > 0x7fffffffu ? 0x7fffffffu : (unsigned)len);
#else
    ssize_t r = read(fd, buf, len);
#endif
    if (r < 0) return fail(e, errno);
    return (i64)r;
}

/* 全部書く (write_all)。戻り値は len。 */
i64 ksn_rt_sys_write(i32 fd, const u8 *buf, u64 len, i32 *e) {
    u64 done = 0;
    while (done < len) {
        u64 want = len - done;
#ifdef _WIN32
        int w = _write(fd, buf + done, want > 0x7fffffffu ? 0x7fffffffu : (unsigned)want);
#else
        ssize_t w = write(fd, buf + done, want);
#endif
        if (w < 0) {
            if (errno == EINTR) continue;
            return fail(e, errno);
        }
        if (w == 0) { e[0] = K_OTHER; e[1] = 0; return -1; } /* WriteZero */
        done += (u64)w;
    }
    return (i64)len;
}

/* 記述子を閉じる。失敗は無視する (インタプリタが drop するだけなのと同じ)。 */
i64 ksn_rt_sys_close(i32 fd) {
#ifdef _WIN32
    _close(fd);
#else
    close(fd);
#endif
    return 0;
}

/* 書き込んだ内容を OS に永続化させる (POSIX は fsync、Windows は FlushFileBuffers)。成功は 0。 */
i64 ksn_rt_sys_sync(i32 fd, i32 *e) {
#ifdef _WIN32
    HANDLE h = (HANDLE)_get_osfhandle(fd);
    if (h == INVALID_HANDLE_VALUE || !FlushFileBuffers(h)) return fail(e, EIO);
    return 0;
#else
    int r;
    do { r = fsync(fd); } while (r < 0 && errno == EINTR);
    if (r < 0) return fail(e, errno);
    return 0;
#endif
}

/* 終端まで読んで vec (= {ptr, len, cap} の Vec<u8>) の後ろに足す。戻り値は足したバイト数。失敗時は vec の長さを変えない。 */
i64 ksn_rt_sys_read_to_end(i32 fd, u64 *vec, i32 *e) {
    u8 *ptr = (u8 *)(uintptr_t)vec[0];
    u64 len = vec[1], cap = vec[2], got = 0;
    for (;;) {
        if (cap - len - got < 32) {
            u64 ncap = cap * 2 > len + got + 32 ? cap * 2 : len + got + 32;
            u8 *np = (u8 *)realloc(ptr, ncap);
            if (!np) return fail(e, ENOMEM);
            ptr = np; cap = ncap;
            vec[0] = (u64)(uintptr_t)ptr; vec[2] = cap;
        }
        u64 room = cap - len - got;
#ifdef _WIN32
        int r = _read(fd, ptr + len + got, room > 0x7fffffffu ? 0x7fffffffu : (unsigned)room);
#else
        ssize_t r = read(fd, ptr + len + got, room);
#endif
        if (r < 0) {
            if (errno == EINTR) continue;
            return fail(e, errno);
        }
        if (r == 0) break;
        got += (u64)r;
    }
    vec[1] = len + got;
    return (i64)got;
}

/* ---------------------------------------------------------------- std.net (POSIX と Windows の winsock) */
#ifdef _WIN32
#define net_close closesocket
#define SHUT_RD SD_RECEIVE
#define SHUT_WR SD_SEND
#define SHUT_RDWR SD_BOTH
typedef int ksn_sl;
/* winsock のエラーを errno の番号に写す (std.io.ErrorKind の対応 `kind_of` を共有する)。 */
static int net_errno(void) {
    switch (WSAGetLastError()) {
    case WSAECONNRESET: return ECONNRESET;
    case WSAECONNABORTED: return ECONNABORTED;
    case WSAECONNREFUSED: return ECONNREFUSED;
    case WSAEADDRINUSE: return EADDRINUSE;
    case WSAENOTCONN: return ENOTCONN;
    case WSAETIMEDOUT: case WSAEWOULDBLOCK: return ETIMEDOUT;
    case WSAEINTR: return EINTR;
    case WSAEINVAL: return EINVAL;
    case WSAEACCES: return EACCES;
    default: return EIO;
    }
}
#else
#define net_close close
typedef socklen_t ksn_sl;
static int net_errno(void) { return errno; }
#endif


/* SIGPIPE の無視はネイティブの入口 (kir_llvm.rs の main の頭) の 1 か所で行う (細分化 5.1・5.5。プロセス大域の状態を
 * 書き換える所を散らさない)。ここは Windows の WSAStartup だけ。 */
static void init_net(void) {
#ifdef _WIN32
    static int done;
    if (!done) {
        WSADATA wd;
        WSAStartup(MAKEWORD(2, 2), &wd);
        done = 1;
    }
#endif
}

/* "host:port" を分けて、getaddrinfo で解決する (socktype は SOCK_STREAM / SOCK_DGRAM)。失敗は fail_net。 */
static int resolve_t(const u8 *a, u64 n, int socktype, struct addrinfo **out, i32 *e) {
    int nul;
    char *s = cstr(a, n, &nul);
    if (!s) { fail_net(e); return 0; }
    char *colon = strrchr(s, ':');
    if (!colon) { free(s); fail_net(e); return 0; }
    *colon = 0;
    const char *host = s, *port = colon + 1;
    /* ポートは u16 (10 進、先頭の + は許す)。 */
    const char *q = port;
    if (*q == '+') q++;
    if (*q == 0) { free(s); fail_net(e); return 0; }
    unsigned long pv = 0;
    for (; *q; q++) {
        if (*q < '0' || *q > '9') { free(s); fail_net(e); return 0; }
        pv = pv * 10 + (unsigned long)(*q - '0');
        if (pv > 65535) { free(s); fail_net(e); return 0; }
    }
    char portbuf[8];
    portbuf[0] = 0;
    {
        unsigned long v = pv; char t[8]; int k = 0;
        do { t[k++] = (char)('0' + v % 10); v /= 10; } while (v);
        for (int i = 0; i < k; i++) portbuf[i] = t[k - 1 - i];
        portbuf[k] = 0;
    }
    /* "[::1]" の角括弧は、中身が IPv6 リテラルのときだけ外す。 */
    size_t hl = strlen(host);
    char *inner = NULL;
    if (hl >= 2 && host[0] == '[' && host[hl - 1] == ']') {
        inner = (char *)malloc(hl);
        if (inner) {
            memcpy(inner, host + 1, hl - 2);
            inner[hl - 2] = 0;
            struct in6_addr tmp;
            if (inet_pton(AF_INET6, inner, &tmp) == 1) host = inner;
        }
    }
    struct addrinfo hints;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = socktype;
    int rc = getaddrinfo(host, portbuf, &hints, out);
    free(inner);
    free(s);
    if (rc != 0 || *out == NULL) { fail_net(e); return 0; }
    return 1;
}

static int resolve(const u8 *a, u64 n, struct addrinfo **out, i32 *e) {
    return resolve_t(a, n, SOCK_STREAM, out, e);
}

static void set_cloexec(int fd) {
#ifdef _WIN32
    (void)fd;
#else
    int fl = fcntl(fd, F_GETFD);
    if (fl >= 0) fcntl(fd, F_SETFD, fl | FD_CLOEXEC);
#endif
}

/* "unix:/絶対パス" の宛先 (パス名の UNIX ソケット。抽象ソケットは書けない)。`unix:` で始まらなければ 0。
 * 始まれば 1 を返し、*out に fd か -1 (失敗は e)。照合は std.net の入口が済ませている。 */
static int unix_open(const u8 *a, u64 n, int listen_side, i64 *out, i32 *e) {
    if (n < 5 || memcmp(a, "unix:", 5) != 0) return 0;
#ifdef _WIN32
    (void)listen_side;
    *out = fail_net(e);
#else
    a += 5; n -= 5;
    struct sockaddr_un sa;
    memset(&sa, 0, sizeof sa);
    sa.sun_family = AF_UNIX;
    if (n == 0 || a[0] != '/' || n >= sizeof sa.sun_path || memchr(a, 0, n) != NULL) { *out = fail_net(e); return 1; }
    memcpy(sa.sun_path, a, n);
    int s = socket(AF_UNIX, SOCK_STREAM, 0);
    if (s < 0) { e[0] = K_OTHER; e[1] = (i32)errno; *out = -1; return 1; }
    set_cloexec(s);
    int rc = listen_side ? (bind(s, (struct sockaddr *)&sa, sizeof sa) == 0 && listen(s, 1024) == 0 ? 0 : -1) : connect(s, (struct sockaddr *)&sa, sizeof sa);
    if (rc != 0) {
        e[0] = K_OTHER;
        e[1] = (i32)errno;
        net_close(s);
        *out = -1;
        return 1;
    }
    *out = s;
#endif
    return 1;
}

i64 ksn_rt_sys_connect(const u8 *a, u64 n, i32 *e) {
    init_net();
    { i64 u; if (unix_open(a, n, 0, &u, e)) return u; }
    struct addrinfo *res;
    if (!resolve(a, n, &res, e)) return -1;
    int last = 0;
    for (struct addrinfo *ai = res; ai; ai = ai->ai_next) {
        int s = socket(ai->ai_family, ai->ai_socktype, ai->ai_protocol);
        if (s < 0) { last = net_errno(); continue; }
        set_cloexec(s);
        if (connect(s, ai->ai_addr, ai->ai_addrlen) == 0) { freeaddrinfo(res); return s; }
        last = net_errno();
        net_close(s);
    }
    freeaddrinfo(res);
    e[0] = K_OTHER;
    e[1] = (i32)last;
    return -1;
}

i64 ksn_rt_sys_listen(const u8 *a, u64 n, i32 *e) {
    init_net();
    { i64 u; if (unix_open(a, n, 1, &u, e)) return u; }
    struct addrinfo *res;
    if (!resolve(a, n, &res, e)) return -1;
    int last = 0;
    for (struct addrinfo *ai = res; ai; ai = ai->ai_next) {
        int s = socket(ai->ai_family, ai->ai_socktype, ai->ai_protocol);
        if (s < 0) { last = net_errno(); continue; }
        set_cloexec(s);
        int one = 1;
        setsockopt(s, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
        if (bind(s, ai->ai_addr, ai->ai_addrlen) == 0 && listen(s, 1024) == 0) { freeaddrinfo(res); return s; }
        last = net_errno();
        net_close(s);
    }
    freeaddrinfo(res);
    e[0] = K_OTHER;
    e[1] = (i32)last;
    return -1;
}

i64 ksn_rt_sys_accept(i32 lfd, i32 *e) {
    init_net();
    for (;;) {
        int s = accept(lfd, NULL, NULL);
        if (s >= 0) { set_cloexec(s); return s; }
        if (net_errno() == EINTR) continue;
        e[0] = K_OTHER;
        e[1] = (i32)net_errno();
        return -1;
    }
}

/* 期限つきの読み書き・受理・接続 (std.net の set_read_deadline など)。期限は fd ごとの表に絶対時刻 (単調時計、ミリ秒) で持つ。
   期限が無いときの読み書きは普通の recv / send (Windows も同じ)。Windows の SO_RCVTIMEO は DWORD のミリ秒。 */
#define KSN_DL_MAX 256
typedef struct { i32 fd; int used; int has_rd; int has_wr; i64 rd_at; i64 wr_at; } ksn_dl;
static ksn_dl ksn_dls[KSN_DL_MAX];
/* 使用中の枠の数。0 の間は読み書きが表の錠も走査も飛ばす (期限を使わない普通の接続を全スレッドで錠に並ばせない)。 */
static int ksn_dl_live;
#define KSN_DL_ANY() (__atomic_load_n(&ksn_dl_live, __ATOMIC_ACQUIRE) > 0)
#ifndef _WIN32
static pthread_mutex_t ksn_dl_mu = PTHREAD_MUTEX_INITIALIZER;
#define KSN_DL_LOCK() pthread_mutex_lock(&ksn_dl_mu)
#define KSN_DL_UNLOCK() pthread_mutex_unlock(&ksn_dl_mu)
#else
#define KSN_DL_LOCK() ((void)0)
#define KSN_DL_UNLOCK() ((void)0)
#endif
/* set_read_timeout / set_write_timeout (または期限つきの読み書き) を一度でも使ったか (0 = 読み、1 = 書き)。非同期ソケットが SO_*TIMEO を調べる要否を決める。 */
static int ksn_to_set[2];
#define KSN_TO_SET(i) __atomic_load_n(&ksn_to_set[i], __ATOMIC_RELAXED)
#define KSN_TO_MARK(i) __atomic_store_n(&ksn_to_set[i], 1, __ATOMIC_RELAXED)

#ifdef _WIN32
#define KSN_SOCK(fd) ((SOCKET)(fd))
#else
#define KSN_SOCK(fd) (fd)
#endif

static i64 ksn_mono_ms(void) {
#ifdef _WIN32
    return (i64)GetTickCount64();
#else
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (i64)ts.tv_sec * 1000 + (i64)(ts.tv_nsec / 1000000);
#endif
}

/* 残りのミリ秒 (過ぎていれば 0)。 */
static i64 ksn_remain(i64 at) {
    i64 r = at - ksn_mono_ms();
    return r < 0 ? 0 : r;
}

static ksn_dl *ksn_dl_find(i32 fd, int create) {
    ksn_dl *free_slot = NULL;
    for (int i = 0; i < KSN_DL_MAX; i++) {
        if (ksn_dls[i].used && ksn_dls[i].fd == fd) return &ksn_dls[i];
        if (!ksn_dls[i].used && !free_slot) free_slot = &ksn_dls[i];
    }
    if (!create || !free_slot) return NULL;
    free_slot->used = 1;
    __atomic_add_fetch(&ksn_dl_live, 1, __ATOMIC_RELEASE);
    free_slot->fd = fd;
    free_slot->has_rd = 0;
    free_slot->has_wr = 0;
    return free_slot;
}

/* write_side = 0 で読み、1 で書きの期限を「今から ms」に置く。 */
i64 ksn_rt_sys_net_deadline(i32 fd, i32 write_side, u64 ms, i32 *e) {
    KSN_DL_LOCK();
    ksn_dl *d = ksn_dl_find(fd, 1);
    if (!d) { KSN_DL_UNLOCK(); return fail(e, ENOBUFS); }
    i64 at = ksn_mono_ms() + (i64)ms;
    if (write_side) { d->has_wr = 1; d->wr_at = at; }
    else { d->has_rd = 1; d->rd_at = at; }
    KSN_DL_UNLOCK();
    return 0;
}

i64 ksn_rt_sys_net_clear_deadlines(i32 fd, i32 *e) {
    (void)e;
    if (!KSN_DL_ANY()) return 0;
    KSN_DL_LOCK();
    ksn_dl *d = ksn_dl_find(fd, 0);
    if (d) { d->used = 0; __atomic_sub_fetch(&ksn_dl_live, 1, __ATOMIC_RELEASE); }
    KSN_DL_UNLOCK();
    return 0;
}

/* 期限を SO_RCVTIMEO / SO_SNDTIMEO に入れる (rem ミリ秒、1 以上)。 */
static void ksn_set_timeout(i32 fd, int write_side, i64 rem) {
    KSN_TO_MARK(write_side ? 1 : 0);
#ifdef _WIN32
    DWORD tv = (DWORD)rem;
    setsockopt(KSN_SOCK(fd), SOL_SOCKET, write_side ? SO_SNDTIMEO : SO_RCVTIMEO, (const char *)&tv, sizeof tv);
#else
    struct timeval tv;
    tv.tv_sec = (time_t)(rem / 1000);
    tv.tv_usec = (suseconds_t)((rem % 1000) * 1000);
    setsockopt(fd, SOL_SOCKET, write_side ? SO_SNDTIMEO : SO_RCVTIMEO, &tv, sizeof tv);
#endif
}

/* 待たずに 1 回だけ読み (write_side = 0) か書き (1)。待つことになるなら EAGAIN (番号 11)。非同期ソケットが使う。 */
i64 ksn_rt_sys_net_try(i32 fd, i32 write_side, u8 *p, u64 n, i32 *e) {
    for (;;) {
#ifdef _WIN32
        int r = write_side ? send((SOCKET)fd, (const char *)p, (int)n, 0) : recv((SOCKET)fd, (char *)p, (int)n, 0);
#else
        ssize_t r = write_side ? send(fd, p, n, MSG_DONTWAIT | MSG_NOSIGNAL) : recv(fd, p, n, MSG_DONTWAIT);
#endif
        if (r >= 0) return (i64)r;
        if (net_errno() == EINTR) continue;
        return fail(e, net_errno());
    }
}

/* 期限切れ・待ちきれなかったときの番号 (Windows は WSAETIMEDOUT / WSAEWOULDBLOCK が net_errno で ETIMEDOUT になる)。 */
static int ksn_is_wait_timeout(void) {
#ifdef _WIN32
    return net_errno() == ETIMEDOUT;
#else
    return net_errno() == EAGAIN || net_errno() == EWOULDBLOCK;
#endif
}

/* 期限つきの読み (write_side = 0) か書き (1)。期限が無ければ普通の recv / send。期限を過ぎたら ETIMEDOUT。 */
i64 ksn_rt_sys_net_rw(i32 fd, i32 write_side, u8 *p, u64 n, i32 *e) {
    int has = 0;
    i64 at = 0;
    if (KSN_DL_ANY()) {
        KSN_DL_LOCK();
        ksn_dl *d = ksn_dl_find(fd, 0);
        has = d && (write_side ? d->has_wr : d->has_rd);
        at = d ? (write_side ? d->wr_at : d->rd_at) : 0;
        KSN_DL_UNLOCK();
    }
    for (;;) {
        if (has) {
            i64 rem = ksn_remain(at);
            if (rem <= 0) return fail(e, ETIMEDOUT);
            ksn_set_timeout(fd, write_side, rem);
        }
#ifdef _WIN32
        int r = write_side ? send((SOCKET)fd, (const char *)p, (int)n, 0) : recv((SOCKET)fd, (char *)p, (int)n, 0);
#else
        ssize_t r = write_side ? send(fd, p, n, 0) : recv(fd, p, n, 0);
#endif
        if (r >= 0) return (i64)r;
        if (net_errno() == EINTR) continue;
        if (has && ksn_is_wait_timeout()) return fail(e, ETIMEDOUT);
        return fail(e, net_errno());
    }
}

i64 ksn_rt_sys_net_nodelay(i32 fd, i32 on, i32 *e) {
    int v = on ? 1 : 0;
    if (setsockopt(KSN_SOCK(fd), IPPROTO_TCP, TCP_NODELAY, (const char *)&v, sizeof v) != 0) return fail(e, net_errno());
    return 0;
}

/* 1 つの fd を poll (Windows は WSAPoll)。戻りは poll と同じ (0 = 期限切れ、負 = 失敗)。 */
static int ksn_poll_one(i32 fd, int events, int ms) {
#ifdef _WIN32
    WSAPOLLFD pf;
    pf.fd = (SOCKET)fd;
    pf.events = (SHORT)events;
    pf.revents = 0;
    return WSAPoll(&pf, 1, ms);
#else
    struct pollfd pf;
    pf.fd = fd;
    pf.events = (short)events;
    pf.revents = 0;
    return poll(&pf, 1, ms);
#endif
}

/* 非ブロッキングの切り替え (接続の期限のため)。 */
static void ksn_set_nonblock(i32 s, int on) {
#ifdef _WIN32
    u_long m = on ? 1 : 0;
    ioctlsocket((SOCKET)s, FIONBIO, &m);
#else
    int fl = fcntl(s, F_GETFL, 0);
    fcntl(s, F_SETFL, on ? (fl | O_NONBLOCK) : (fl & ~O_NONBLOCK));
#endif
}

/* 非ブロッキングの接続が「まだ途中」か。 */
static int ksn_in_progress(void) {
#ifdef _WIN32
    return WSAGetLastError() == WSAEWOULDBLOCK;
#else
    return errno == EINPROGRESS;
#endif
}

/* 期限つきの受理。待ちは poll、受理は普通の accept。期限を過ぎたら ETIMEDOUT。 */
i64 ksn_rt_sys_accept_timeout(i32 lfd, u64 ms, i32 *e) {
    init_net();
    i64 at = ksn_mono_ms() + (i64)ms;
    for (;;) {
        int pr = ksn_poll_one(lfd, POLLIN, (int)ksn_remain(at));
        if (pr < 0) {
            if (net_errno() == EINTR) continue;
            return fail(e, net_errno());
        }
        if (pr == 0) return fail(e, ETIMEDOUT);
        int s = accept(KSN_SOCK(lfd), NULL, NULL);
        if (s >= 0) { set_cloexec(s); return s; }
        if (net_errno() == EINTR || ksn_is_wait_timeout()) continue;
        return fail(e, net_errno());
    }
}

/* 期限つきの接続。各候補を非ブロッキングで接続し、poll で残りの時間だけ待つ。 */
i64 ksn_rt_sys_connect_timeout(const u8 *a, u64 n, u64 ms, i32 *e) {
    init_net();
    struct addrinfo *res;
    if (!resolve(a, n, &res, e)) return -1;
    i64 at = ksn_mono_ms() + (i64)ms;
    int last = ETIMEDOUT;
    for (struct addrinfo *ai = res; ai; ai = ai->ai_next) {
        int s = socket(ai->ai_family, ai->ai_socktype, ai->ai_protocol);
        if (s < 0) { last = net_errno(); continue; }
        set_cloexec(s);
        ksn_set_nonblock(s, 1);
        int rc = connect(KSN_SOCK(s), ai->ai_addr, (ksn_sl)ai->ai_addrlen);
        if (rc != 0 && ksn_in_progress()) {
            int pr = ksn_poll_one(s, POLLOUT, (int)ksn_remain(at));
            if (pr == 0) { last = ETIMEDOUT; net_close(s); break; }
            if (pr < 0) { last = net_errno(); net_close(s); continue; }
            int soerr = 0;
            ksn_sl sl = sizeof soerr;
            getsockopt(KSN_SOCK(s), SOL_SOCKET, SO_ERROR, (char *)&soerr, &sl);
            rc = soerr == 0 ? 0 : -1;
            if (soerr) {
#ifdef _WIN32
                WSASetLastError(soerr);
                last = net_errno();
#else
                last = soerr;
#endif
            }
        }
        if (rc == 0) {
            ksn_set_nonblock(s, 0);
            freeaddrinfo(res);
            return s;
        }
        if (rc != 0 && !ksn_in_progress()) last = net_errno();
        net_close(s);
    }
    freeaddrinfo(res);
    e[0] = kind_of(last);
    e[1] = (i32)last;
    return -1;
}

i64 ksn_rt_sys_local_port(i32 fd, i32 *e) {
    struct sockaddr_storage ss;
    ksn_sl len = sizeof ss;
    if (getsockname(fd, (struct sockaddr *)&ss, &len) != 0) { e[0] = K_OTHER; e[1] = (i32)net_errno(); return -1; }
    if (ss.ss_family == AF_INET) return ntohs(((struct sockaddr_in *)&ss)->sin_port);
    if (ss.ss_family == AF_INET6) return ntohs(((struct sockaddr_in6 *)&ss)->sin6_port);
    return fail_net(e);
}

/* R5 (ksn test の自動の範囲): key が port ならポート port で listen 中の TCP、65536 + port なら bind した UDP のソケットが
   このプロセスにあり、127.0.0.1 から届く (bind 先が 127.0.0.1 か全アドレス) か。TCP と UDP の口は別の空間なので混ぜない。
   記述子を順に getsockname で見る (試験の connect の照合のときだけ呼ばれる)。Windows はソケットが記述子でないので常に 0。 */
i32 ksn_rt_sys_net_own_port(i64 key) {
#ifdef _WIN32
    (void)key;
    return 0;
#else
    int udp = key > 65535;
    i64 port = udp ? key - 65536 : key;
    if (port <= 0 || port > 65535) return 0;
    long max = sysconf(_SC_OPEN_MAX);
    if (max < 0 || max > 65536) max = 65536;
    for (int fd = 0; fd < max; fd++) {
        struct sockaddr_storage ss;
        ksn_sl len = sizeof ss;
        if (getsockname(fd, (struct sockaddr *)&ss, &len) != 0) continue;
        int p = -1, reach = 0;
        if (ss.ss_family == AF_INET) {
            struct sockaddr_in *a4 = (struct sockaddr_in *)&ss;
            uint32_t ip = ntohl(a4->sin_addr.s_addr);
            p = ntohs(a4->sin_port);
            reach = ip == 0x7f000001u || ip == 0;
        } else if (ss.ss_family == AF_INET6) {
            struct sockaddr_in6 *a6 = (struct sockaddr_in6 *)&ss;
            static const unsigned char any6[16] = {0}, lo4[16] = {0,0,0,0,0,0,0,0,0,0,0xff,0xff,127,0,0,1};
            p = ntohs(a6->sin6_port);
            reach = memcmp(&a6->sin6_addr, any6, 16) == 0 || memcmp(&a6->sin6_addr, lo4, 16) == 0;
        }
        if (p != port || !reach) continue;
        int v = 0;
        ksn_sl vl = sizeof v;
        if (getsockopt(fd, SOL_SOCKET, SO_TYPE, &v, &vl) != 0) continue;
        if (udp) {
            if (v == SOCK_DGRAM) return 1;
            continue;
        }
        if (v != SOCK_STREAM) continue;
        vl = sizeof v;
        if (getsockopt(fd, SOL_SOCKET, SO_ACCEPTCONN, &v, &vl) == 0 && v) return 1;
    }
    return 0;
#endif
}

/* ---- std.net の追加分 (タイムアウト・shutdown・アドレス・resolve・UDP)。木走査 net.rs と同じ結果にする。 */

/* ソケットアドレスを "ip:port" (IPv6 は "[ip]:port") の文字列にする。 */
static int format_addr(const struct sockaddr *sa, char *txt, size_t cap) {
    char ip[INET6_ADDRSTRLEN];
    if (sa->sa_family == AF_INET) {
        const struct sockaddr_in *s4 = (const struct sockaddr_in *)sa;
        if (!inet_ntop(AF_INET, &s4->sin_addr, ip, sizeof ip)) return -1;
        snprintf(txt, cap, "%s:%u", ip, (unsigned)ntohs(s4->sin_port));
        return 0;
    }
    if (sa->sa_family == AF_INET6) {
        const struct sockaddr_in6 *s6 = (const struct sockaddr_in6 *)sa;
        if (!inet_ntop(AF_INET6, &s6->sin6_addr, ip, sizeof ip)) return -1;
        snprintf(txt, cap, "[%s]:%u", ip, (unsigned)ntohs(s6->sin6_port));
        return 0;
    }
    return -1;
}

/* 0 = 秒 (ms = 0 はタイムアウトなし)。SO_RCVTIMEO (読み) / SO_SNDTIMEO (書き)。 */
i64 ksn_rt_sys_net_timeout(i32 fd, i32 write_side, u64 ms, i32 *e) {
    KSN_TO_MARK(write_side ? 1 : 0);
#ifdef _WIN32
    DWORD tv = (DWORD)ms; /* winsock はミリ秒の DWORD */
    if (setsockopt((SOCKET)fd, SOL_SOCKET, write_side ? SO_SNDTIMEO : SO_RCVTIMEO, (const char *)&tv, sizeof tv) != 0)
#else
    struct timeval tv;
    tv.tv_sec = (time_t)(ms / 1000);
    tv.tv_usec = (suseconds_t)((ms % 1000) * 1000);
    if (setsockopt(fd, SOL_SOCKET, write_side ? SO_SNDTIMEO : SO_RCVTIMEO, &tv, sizeof tv) != 0)
#endif
        return fail(e, net_errno());
    return 0;
}

/* how: 0 = 読み、1 = 書き、2 = 両方。 */
i64 ksn_rt_sys_net_shutdown(i32 fd, i32 how, i32 *e) {
    int h = how == 0 ? SHUT_RD : (how == 1 ? SHUT_WR : SHUT_RDWR);
    if (shutdown(fd, h) != 0) return fail(e, net_errno());
    return 0;
}

/* 相手 (peer != 0) か自分のアドレスを "ip:port" で out へ書く。入りきらなければ InvalidInput。書いたバイト数。 */
i64 ksn_rt_sys_net_addr(i32 fd, i32 peer, u8 *out, u64 cap, i32 *e) {
    struct sockaddr_storage ss;
    ksn_sl len = sizeof ss;
    int rc = peer ? getpeername(fd, (struct sockaddr *)&ss, &len) : getsockname(fd, (struct sockaddr *)&ss, &len);
    if (rc != 0) return fail(e, net_errno());
    char txt[80];
    if (format_addr((struct sockaddr *)&ss, txt, sizeof txt) != 0) return fail_invalid(e);
    u64 n = strlen(txt);
    if (n > cap) return fail_invalid(e);
    memcpy(out, txt, n);
    return (i64)n;
}

/* host (ポートは 10 進の文字列) を getaddrinfo で解決し、"アドレス\0" の並びを out へ書く。 */
i64 ksn_rt_sys_net_resolve(const u8 *host, u64 hn, i32 port, u8 *out, u64 cap, i32 *e) {
    init_net();
    int nul;
    char *h = cstr(host, hn, &nul);
    if (!h) { e[0] = K_OTHER; e[1] = 0; return -1; }
    char portbuf[8];
    snprintf(portbuf, sizeof portbuf, "%d", (int)port);
    struct addrinfo hints, *res = NULL;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    int rc = getaddrinfo(h, portbuf, &hints, &res);
    free(h);
    if (rc != 0 || res == NULL) {
        /* 解決の失敗は OS の番号を持たない (Other、番号 0)。 */
        if (res) freeaddrinfo(res);
        e[0] = K_OTHER;
        e[1] = 0;
        return -1;
    }
    u64 total = 0;
    for (struct addrinfo *ai = res; ai; ai = ai->ai_next) {
        char txt[80];
        if (format_addr(ai->ai_addr, txt, sizeof txt) != 0) continue;
        u64 len = strlen(txt) + 1;
        if (total + len > cap) { freeaddrinfo(res); return fail_invalid(e); }
        memcpy(out + total, txt, len);
        total += len;
    }
    freeaddrinfo(res);
    return (i64)total;
}

/* UDP の束縛。"host:port" (`resolve` と同じ書き方) を読んで、最初に束縛できたソケットを返す。 */
i64 ksn_rt_sys_net_udp_bind(const u8 *a, u64 n, i32 *e) {
    init_net();
    struct addrinfo *res;
    if (!resolve_t(a, n, SOCK_DGRAM, &res, e)) return -1;
    int last = 0;
    for (struct addrinfo *ai = res; ai; ai = ai->ai_next) {
        int s = socket(ai->ai_family, ai->ai_socktype, ai->ai_protocol);
        if (s < 0) { last = net_errno(); continue; }
        set_cloexec(s);
        if (bind(s, ai->ai_addr, ai->ai_addrlen) == 0) { freeaddrinfo(res); return s; }
        last = net_errno();
        net_close(s);
    }
    freeaddrinfo(res);
    e[0] = K_OTHER;
    e[1] = (i32)last;
    return -1;
}

/* UDP の送信。宛先 "host:port" を解決して、最初に送れたアドレスへ送る。送ったバイト数。 */
i64 ksn_rt_sys_net_sendto(i32 fd, const u8 *buf, u64 n, const u8 *a, u64 an, i32 *e) {
    init_net();
    struct addrinfo *res;
    if (!resolve_t(a, an, SOCK_DGRAM, &res, e)) { e[0] = K_OTHER; e[1] = 0; return -1; }
    i64 r = -1;
    int last = 0;
    for (struct addrinfo *ai = res; ai; ai = ai->ai_next) {
        ssize_t k = sendto(fd, buf, n, 0, ai->ai_addr, ai->ai_addrlen);
        if (k >= 0) { r = (i64)k; break; }
        last = net_errno();
    }
    freeaddrinfo(res);
    if (r < 0) return fail(e, last);
    return r;
}

/* UDP の受信。受けたバイト数を返し、送り元を "ip:port\0" で from へ書く。 */
i64 ksn_rt_sys_net_recvfrom(i32 fd, u8 *buf, u64 n, u8 *from, u64 fcap, i32 *e) {
    init_net();
    struct sockaddr_storage ss;
    memset(&ss, 0, sizeof ss);
    ksn_sl sl = sizeof ss;
    ssize_t got;
    for (;;) {
        got = recvfrom(fd, buf, n, 0, (struct sockaddr *)&ss, &sl);
        if (got >= 0) break;
        if (net_errno() == EINTR) continue;
        return fail(e, net_errno());
    }
    char txt[80];
    /* カーネルが送信元を書かなかった (接続済みの socket など。sl が family の分も無い) ときは、空の文字列を返す。読み捨てたデータを失わない。 */
    if (sl < offsetof(struct sockaddr_storage, ss_family) + sizeof ss.ss_family) {
        txt[0] = 0;
    } else if (format_addr((struct sockaddr *)&ss, txt, sizeof txt) != 0) {
        return fail_invalid(e);
    }
    u64 tl = strlen(txt) + 1;
    if (tl > fcap) return fail_invalid(e);
    memcpy(from, txt, tl);
    return (i64)got;
}


/* ---- std.env / std.time ---- */
#include <time.h>
#ifndef _WIN32
#include <sched.h>
#endif
#ifdef _WIN32
#include <windows.h>
#endif

/* `main` の引数は rt.c が覚える。引数 0 (プログラム名) は `std.env` の見える範囲に含めない。 */
extern int ksn_rt_argc;
extern char **ksn_rt_argv;
#define g_argc ksn_rt_argc
#define g_argv ksn_rt_argv

/* LLVM パスでは kir_rt.c もリンクされ、そこで同名の強い定義がある。弱いシンボルにして競合を避ける (clif パスでは sysrt.c のみリンクするため、ここで定義が必要)。 */
#if defined(__GNUC__)
__attribute__((weak))
#endif
i64 ksn_rt_sys_arg_count(void) { return g_argc > 0 ? (i64)(g_argc - 1) : 0; }

/* `std.env.arg(i)`: 範囲内なら NUL 終端の文字列 (長さは *len)、範囲外なら 0。 */
#if defined(__GNUC__)
__attribute__((weak))
#endif
i64 ksn_rt_sys_arg(i64 i, i64 *len) {
    if (i < 0 || i >= ksn_rt_sys_arg_count()) return 0;
    char *s = g_argv[i + 1];
    *len = (i64)strlen(s);
    return (i64)(intptr_t)s;
}

/* `std.env.var(name)`: 見つかれば値 (長さは *len)、なければ 0。 */
#if defined(__GNUC__)
__attribute__((weak))
#endif
i64 ksn_rt_sys_var(const u8 *name, i64 nlen, i64 *len) {
    char buf[1024];
    if (nlen < 0 || nlen >= (i64)sizeof buf) return 0;
    memcpy(buf, name, (size_t)nlen);
    buf[nlen] = 0;
    char *v = getenv(buf);
    if (!v) return 0;
    *len = (i64)strlen(v);
    return (i64)(intptr_t)v;
}

/* 実時刻 (UNIX 時刻からのナノ秒、`std.time.system_nanos`)。失敗したら 0 (木走査と同じ)。 */
i64 ksn_rt_sys_wall_ns(void) {
#ifdef _WIN32
    FILETIME ft;
    GetSystemTimeAsFileTime(&ft);
    u64 t = ((u64)ft.dwHighDateTime << 32) | (u64)ft.dwLowDateTime; /* 1601 年からの 100 ns */
    return (i64)((t - 116444736000000000ULL) * 100ULL);
#elif defined(__APPLE__)
    /* macOS は CLOCK_REALTIME が古い版で無いことがあるので gettimeofday を使う。 */
    struct timeval tv;
    if (gettimeofday(&tv, NULL) != 0) return 0;
    return (i64)tv.tv_sec * 1000000000LL + (i64)tv.tv_usec * 1000LL;
#else
    struct timespec ts;
    if (clock_gettime(CLOCK_REALTIME, &ts) != 0) return 0;
    return (i64)ts.tv_sec * 1000000000LL + (i64)ts.tv_nsec;
#endif
}

/* 単調時計 (ナノ秒)。`std.time.Instant.ticks`。 */
u64 ksn_rt_sys_now_ns(void) {
#ifdef _WIN32
    LARGE_INTEGER f, c;
    QueryPerformanceFrequency(&f);
    QueryPerformanceCounter(&c);
    return (u64)((c.QuadPart / f.QuadPart) * 1000000000ULL + (c.QuadPart % f.QuadPart) * 1000000000ULL / f.QuadPart);
#elif defined(__APPLE__)
    /* macOS で単調時計。mach_timebase_info は初回だけ呼ぶ。 */
    static mach_timebase_info_data_t tb;
    if (tb.denom == 0) {
        mach_timebase_info(&tb);
    }
    return (u64)mach_absolute_time() * (u64)tb.numer / (u64)tb.denom;
#else
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (u64)ts.tv_sec * 1000000000ULL + (u64)ts.tv_nsec;
#endif
}

/* ---------------------------------------------------------------- std.task の非同期ソケット (Linux の epoll リアクター、単一スレッド)
   `ksn.io.*` (実行器 `kir_suspend_exec.kir` が呼ぶ) の実体。ユーザーに fd 番号・EAGAIN は見えない。スレッドごとに別の epoll を持つ。
   park: fd を epoll (ONESHOT) に登録して、待ちの印をつける。poll: epoll_wait で準備完了の fd に印を付ける (期限が切れた fd は期限切れの印)。
   take: 印を読んで消す (0 = 準備完了、1 = 期限切れ)。 */
#if defined(__linux__)
#include <sys/epoll.h>
#include <sys/eventfd.h>
typedef struct { i64 at; i64 task; int st; int reg; int dir; int rdy[2]; } ksn_io_slot; /* st: 0 なし / 1 待ち / 2 準備完了 / 3 期限切れ。reg: epoll に載せた。rdy[d]: 待ち手がいない間に端が来た */
static __thread int ksn_io_ep = -1;
static __thread ksn_io_slot *ksn_io_tab;
static __thread i64 ksn_io_cap;
static __thread i64 ksn_io_nparked;
static __thread unsigned ksn_io_tickn;
static __thread i64 ksn_io_nfired; /* 印が 2 / 3 になって take されていない数 */
static __thread int ksn_io_dl_used; /* 期限つきの待ちを一度でも載せたか (無ければ poll は期限の表を走査しない) */
static __thread i32 *ksn_io_dl; /* 期限つきで待っている fd の一覧 (古い項は走査のときに捨てる)。全表は走査しない */
static __thread i64 ksn_io_dl_n, ksn_io_dl_cap;
static __thread int ksn_io_efd = -1; /* 複数スレッドの実行器: 他のワーカーが起こすための eventfd */
static __thread uint64_t ksn_io_efd_gen;
static __thread i64 *ksn_io_fq; /* 印が付いた待ちのタスク番号 (bind された物) の列。io_wake が next で読む */
static __thread i64 ksn_io_fq_h, ksn_io_fq_n, ksn_io_fq_cap;
static void ksn_io_fq_push(i64 task) {
    if (task < 0) return;
    if (ksn_io_fq_h == ksn_io_fq_n) ksn_io_fq_h = ksn_io_fq_n = 0;
    if (ksn_io_fq_n == ksn_io_fq_cap) {
        i64 nc = ksn_io_fq_cap ? ksn_io_fq_cap * 2 : 256;
        i64 *t = (i64 *)realloc(ksn_io_fq, (size_t)nc * sizeof(i64));
        if (!t) return;
        ksn_io_fq = t;
        ksn_io_fq_cap = nc;
    }
    ksn_io_fq[ksn_io_fq_n++] = task;
}
#define KSN_IO_EFD_TAG ((uint64_t)1 << 32)

static ksn_io_slot *ksn_io_slot_of(i32 fd) {
    if (fd < 0) return NULL;
    if ((i64)fd >= ksn_io_cap) {
        i64 nc = ksn_io_cap ? ksn_io_cap : 1024;
        while (nc <= (i64)fd) nc *= 2;
        ksn_io_slot *t = (ksn_io_slot *)realloc(ksn_io_tab, (size_t)nc * sizeof(ksn_io_slot));
        if (!t) return NULL;
        for (i64 i = ksn_io_cap; i < nc; i++) { memset(&t[i], 0, sizeof t[i]); t[i].at = -1; }
        ksn_io_tab = t;
        ksn_io_cap = nc;
    }
    return &ksn_io_tab[fd];
}

/* fd の読み / 書きの期限 (単調時計のミリ秒の絶対時刻、無ければ -1)。set_*_deadline の表と、SO_RCVTIMEO / SO_SNDTIMEO を見る。 */
static i64 ksn_io_deadline(i32 fd, int write_side) {
    i64 at = -1;
    if (KSN_DL_ANY()) {
        KSN_DL_LOCK();
        ksn_dl *d = ksn_dl_find(fd, 0);
        if (d && (write_side ? d->has_wr : d->has_rd)) at = write_side ? d->wr_at : d->rd_at;
        KSN_DL_UNLOCK();
    }
    struct timeval tv;
    socklen_t l = sizeof tv;
    if (KSN_TO_SET(write_side ? 1 : 0) > 0 && getsockopt(fd, SOL_SOCKET, write_side ? SO_SNDTIMEO : SO_RCVTIMEO, &tv, &l) == 0 && (tv.tv_sec || tv.tv_usec)) {
        i64 t = ksn_mono_ms() + (i64)tv.tv_sec * 1000 + (i64)(tv.tv_usec / 1000);
        if (at < 0 || t < at) at = t;
    }
    return at;
}

/* fd を閉じる前に呼ぶ: 登録の記録と期限の枠を消す (OS は close で epoll から外す。同じ番号の別の fd に引き継がない)。 */
void ksn_rt_sys_io_forget(i32 fd) {
    ksn_rt_sys_net_clear_deadlines(fd, NULL);
    if (fd < 0 || (i64)fd >= ksn_io_cap) return;
    ksn_io_slot *s = &ksn_io_tab[fd];
    if (s->st == 1) ksn_io_nparked--;
    if (s->st >= 2) { ksn_io_nparked--; ksn_io_nfired--; }
    memset(s, 0, sizeof *s);
    s->at = -1;
}

/* 読み書きが EAGAIN だった fd を待つ。fd は最初の 1 回だけ、端起こし (EPOLLET) で読み・書きの両方を epoll に載せ、以後は載せ直さない。
   待ち手がいない間に端が来ていれば (rdy)、待たずに 0 を返す (呼び出し側は読み書きを試し直す)。待つなら 1。epoll が使えなければ 0。 */
i32 ksn_rt_sys_io_park(i32 fd, i32 write_side) {
    ksn_io_slot *s = ksn_io_slot_of(fd);
    if (!s) return 0;
    int d = write_side ? 1 : 0;
    if (ksn_io_ep < 0) {
        ksn_io_ep = epoll_create1(EPOLL_CLOEXEC);
        if (ksn_io_ep < 0) return 0;
    }
    if (!s->reg) {
        struct epoll_event ev;
        ev.events = EPOLLIN | EPOLLOUT | EPOLLRDHUP | EPOLLET;
        ev.data.u64 = (uint32_t)fd;
        if (epoll_ctl(ksn_io_ep, EPOLL_CTL_ADD, fd, &ev) != 0) return 0;
        s->reg = 1;
    }
    if (s->rdy[d]) { s->rdy[d] = 0; return 0; }
    if (s->st == 0) ksn_io_nparked++;
    s->st = 1;
    s->dir = d;
    s->at = ksn_io_deadline(fd, d);
    if (s->at >= 0) {
        ksn_io_dl_used = 1;
        if (ksn_io_dl_n == ksn_io_dl_cap) {
            i64 nc = ksn_io_dl_cap ? ksn_io_dl_cap * 2 : 256;
            i32 *t = (i32 *)realloc(ksn_io_dl, (size_t)nc * sizeof(i32));
            if (!t) { s->at = -1; return 1; }
            ksn_io_dl = t;
            ksn_io_dl_cap = nc;
        }
        ksn_io_dl[ksn_io_dl_n++] = fd;
    }
    return 1;
}

static int ksn_mt_efd_register(int efd); /* 下 (複数スレッドの実行器) */
static uint64_t ksn_mt_gen(void);

/* 期限の一覧を走査する。now 以前は印 3 にして数を返し、残りの最も近い期限を *best に入れる (best は NULL でもよい)。 */
static i32 ksn_io_scan_dl(i64 now, i64 *best) {
    i32 got = 0;
    i64 w = 0;
    for (i64 i = 0; i < ksn_io_dl_n; i++) {
        i32 fd = ksn_io_dl[i];
        if ((i64)fd >= ksn_io_cap) continue;
        ksn_io_slot *s = &ksn_io_tab[fd];
        if (s->st != 1 || s->at < 0) continue; /* 古い項 */
        if (s->at <= now) { s->st = 3; got++; ksn_io_nfired++; ksn_io_fq_push(s->task); continue; }
        if (best && (*best < 0 || s->at < *best)) *best = s->at;
        ksn_io_dl[w++] = fd;
    }
    ksn_io_dl_n = w;
    return got;
}

/* epoll_wait。block = 0 なら待たず (8 回に 1 回だけ実際に呼ぶ)、1 なら準備完了か最も近い期限まで待つ。
   block = 2 (複数スレッドの実行器) は 1 と同じだが、他のワーカーの出来事 (注入列・完了・取り消し・止め) は eventfd で起こされるので、短い見直しの待ちは要らない。
   新しく印が付いた数を返す。 */
i32 ksn_rt_sys_io_poll(i32 block) {
    if (ksn_io_ep < 0 || ksn_io_nparked == 0) return 0;
    if (!block && (++ksn_io_tickn & 7) != 0) return 0;
    int cap_ms = -1; /* 待ちの上限 (eventfd が使えないときだけ 1 ms) */
    if (block == 2) {
        uint64_t g = ksn_mt_gen();
        if (ksn_io_efd < 0 || ksn_io_efd_gen != g) {
            int efd = eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK);
            struct epoll_event ev;
            ev.events = EPOLLIN;
            ev.data.u64 = KSN_IO_EFD_TAG | (uint32_t)efd;
            if (efd >= 0 && epoll_ctl(ksn_io_ep, EPOLL_CTL_ADD, efd, &ev) == 0 && ksn_mt_efd_register(efd)) {
                if (ksn_io_efd >= 0) close(ksn_io_efd); /* 前の世代の物 (リストからは mt_begin で外れている) */
                ksn_io_efd = efd;
                ksn_io_efd_gen = g;
                block = 0; /* 登録の前に起きた出来事を取りこぼさないよう、登録した回は待たずに戻って走査し直させる */
            } else {
                if (efd >= 0) close(efd);
                cap_ms = 1;
            }
        }
    }
    i32 got = 0;
    int timeout = 0;
    if (block) {
        i64 best = -1;
        if (ksn_io_dl_used) got += ksn_io_scan_dl(ksn_mono_ms(), &best);
        if (got > 0) {
            timeout = 0;
        } else {
            i64 now = ksn_mono_ms();
            timeout = best < 0 ? -1 : (int)(best > now ? best - now : 0);
            if (cap_ms >= 0 && (timeout < 0 || timeout > cap_ms)) timeout = cap_ms;
        }
    }
    struct epoll_event evs[256];
    int n = epoll_wait(ksn_io_ep, evs, 256, timeout);
    for (int k = 0; k < n; k++) {
        if (evs[k].data.u64 & KSN_IO_EFD_TAG) {
            uint64_t junk;
            ssize_t r = read((int)(uint32_t)evs[k].data.u64, &junk, sizeof junk);
            (void)r;
            continue;
        }
        ksn_io_slot *s = ksn_io_slot_of((i32)(uint32_t)evs[k].data.u64);
        if (!s) continue;
        uint32_t e = evs[k].events;
        int hit[2];
        hit[0] = (e & (EPOLLIN | EPOLLRDHUP | EPOLLHUP | EPOLLERR)) != 0;
        hit[1] = (e & (EPOLLOUT | EPOLLHUP | EPOLLERR)) != 0;
        for (int d = 0; d < 2; d++) {
            if (!hit[d]) continue;
            if (s->st == 1 && s->dir == d) { s->st = 2; got++; ksn_io_nfired++; ksn_io_fq_push(s->task); }
            else s->rdy[d] = 1;
        }
    }
    /* 期限切れ (まだ起きていない待ちがあるときだけ、期限つきの待ちの一覧を見る) */
    if (ksn_io_dl_used && ksn_io_nparked > ksn_io_nfired) got += ksn_io_scan_dl(ksn_mono_ms(), NULL);
    return got;
}

/* 待ちの fd にタスク番号を結び付ける (park の直後)。印が付いたら io_wake が next でそのタスクだけを起こす。 */
void ksn_rt_sys_io_bind(i32 fd, u64 task) {
    ksn_io_slot *s = ksn_io_slot_of(fd);
    if (s) s->task = (i64)task;
}
i32 ksn_rt_sys_io_nfired(void) { return ksn_io_fq_h < ksn_io_fq_n; }
u64 ksn_rt_sys_io_next(void) {
    if (ksn_io_fq_h >= ksn_io_fq_n) return 0;
    return (u64)ksn_io_fq[ksn_io_fq_h++];
}

/* 印の確認 (消さない)。0 = まだ、1 = 準備完了か期限切れ。 */
i32 ksn_rt_sys_io_ready(i32 fd) {
    ksn_io_slot *s = ksn_io_slot_of(fd);
    return s && s->st >= 2;
}

/* 印を読んで消す。0 = 準備完了、1 = 期限切れ。 */
i32 ksn_rt_sys_io_take(i32 fd) {
    ksn_io_slot *s = ksn_io_slot_of(fd);
    if (!s || s->st == 0) return 0;
    i32 r = s->st == 3 ? 1 : 0;
    if (s->st >= 2) ksn_io_nfired--;
    ksn_io_nparked--;
    s->st = 0;
    return r;
}

/* 待っている fd の数 (0 なら実行器は待ち合わせを要しない)。 */
i32 ksn_rt_sys_io_pending(void) {
    return ksn_io_nparked > 0;
}
#else
/* epoll の記録は無いが、期限の枠は同じ番号の別の fd に引き継がないよう消す。 */
void ksn_rt_sys_io_forget(i32 fd) { ksn_rt_sys_net_clear_deadlines(fd, NULL); }
i32 ksn_rt_sys_io_park(i32 fd, i32 write_side) { (void)fd; (void)write_side; return 0; }
void ksn_rt_sys_io_bind(i32 fd, u64 task) { (void)fd; (void)task; }
i32 ksn_rt_sys_io_nfired(void) { return 0; }
u64 ksn_rt_sys_io_next(void) { return 0; }
i32 ksn_rt_sys_io_poll(i32 block) { (void)block; return 0; }
i32 ksn_rt_sys_io_ready(i32 fd) { (void)fd; return 1; }
i32 ksn_rt_sys_io_take(i32 fd) { (void)fd; return 0; }
i32 ksn_rt_sys_io_pending(void) { return 0; }
#endif

/* `std.task.block_on` / `block_on_threads` のセッション番号の源泉 (プロセス全体で一意)。
   別スレッド・以前の `block_on` で作った `Task` の取っ手は、`join_task` / `cancel` でこの番号の不一致として必ず拒む。 */
static uint64_t ksn_task_sess;
static uint64_t ksn_task_sess_next(void) {
    return __atomic_fetch_add(&ksn_task_sess, 1, __ATOMIC_SEQ_CST) + 1;
}

/* 複数スレッドの実行器 (`std.task.block_on_threads`、設計_多重化したネット.md 9〜17 章) の共有の核。
   ワーカーごとの実行器 (タスクの表・リアクター) はスレッドごとで、ここは「まだ始まっていないタスク」の注入列と、完了の印、眠りと全員待ちの検出だけを持つ。
   状態はすべて 1 本の mutex の下 (正しさを優先する)。`epoch` は「何か起きた」の世代で、ワーカーは走査の前に読み、眠るときに同じ値を渡す
   (走査と眠りの間の出来事を取りこぼさない)。 */
#if defined(__linux__)
typedef struct ksn_mt_item {
    struct ksn_mt_item *qnext;
    struct ksn_mt_item *all;
    void *fp;
    uint32_t tag;
    uint32_t state; /* 0 = 待ち (注入列)、1 = 走行中、2 = 終わり、3 = 取り消し */
    uint32_t cancel; /* 走行中の取り消しの印 */
} ksn_mt_item;

static struct {
    pthread_mutex_t mu;
    pthread_cond_t cv;
    ksn_mt_item *qh, *qt, *all;
    i64 unfinished;
    uint64_t epoch;
    int stop, on;
    i64 n, idle;
    i64 idle_ep; /* idle を数えた世代 (mu の下)。世代が進んだら数え直す */
    i64 nthr;
    i64 thr[64];
    i64 nsleep; /* cond で眠っている (眠ろうとしている) ワーカーの数 */
    i32 efd[64]; /* epoll で待つワーカーの起こし用 eventfd (登録順) */
    i32 nefd;
    i64 qlen; /* 注入列の長さの目安 (ロック無しで空かを見る) */
    uint64_t gen; /* mt_begin ごとに増える (eventfd の登録の世代) */
    uint64_t sess; /* この block_on_threads のセッション番号 (ksn_task_sess から取る) */
} ksn_mt = {PTHREAD_MUTEX_INITIALIZER, PTHREAD_COND_INITIALIZER, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, {0}, 0, {0}, 0, 0, 0, 0};

#define KSN_MT_MARK ((uint64_t)1 << 62)
#define KSN_MT_IT(id) ((ksn_mt_item *)(uintptr_t)((uint64_t)(id) & ~KSN_MT_MARK))

/* 世代を進め、眠っているワーカーと epoll で待つワーカーを起こす。mu は持たずに呼ぶ (cond で眠る者がいるときだけ mu を取る)。 */
static void ksn_mt_bump(void) {
    __atomic_fetch_add(&ksn_mt.epoch, 1, __ATOMIC_SEQ_CST);
    if (__atomic_load_n(&ksn_mt.nsleep, __ATOMIC_SEQ_CST) > 0) {
        pthread_mutex_lock(&ksn_mt.mu);
        pthread_cond_broadcast(&ksn_mt.cv);
        pthread_mutex_unlock(&ksn_mt.mu);
    }
    int ne = __atomic_load_n(&ksn_mt.nefd, __ATOMIC_ACQUIRE);
    for (int i = 0; i < ne; i++) {
        uint64_t one = 1;
        ssize_t w = write(ksn_mt.efd[i], &one, sizeof one);
        (void)w;
    }
}

i64 ksn_rt_sys_mt_begin(i64 n) {
    pthread_mutex_lock(&ksn_mt.mu);
    if (n > 64) n = 64;
    ksn_mt.qh = ksn_mt.qt = ksn_mt.all = NULL;
    ksn_mt.unfinished = 0;
    ksn_mt.stop = 0;
    ksn_mt.idle = 0;
    ksn_mt.idle_ep = 0;
    ksn_mt.nthr = 0;
    ksn_mt.nsleep = 0;
    ksn_mt.qlen = 0;
    ksn_mt.nefd = 0;
    ksn_mt.gen++;
    ksn_mt.sess = ksn_task_sess_next();
    ksn_mt.n = n;
    ksn_mt.on = n > 1;
    i64 r = ksn_mt.on ? n : 0;
    pthread_mutex_unlock(&ksn_mt.mu);
    return r;
}

static uint64_t ksn_mt_gen(void) { return __atomic_load_n(&ksn_mt.gen, __ATOMIC_ACQUIRE); }
static int ksn_mt_efd_register(int efd) {
    int ok = 0;
    pthread_mutex_lock(&ksn_mt.mu);
    if (ksn_mt.nefd < 64) {
        ksn_mt.efd[ksn_mt.nefd] = efd;
        __atomic_store_n(&ksn_mt.nefd, ksn_mt.nefd + 1, __ATOMIC_RELEASE);
        ok = 1;
    }
    pthread_mutex_unlock(&ksn_mt.mu);
    return ok;
}

i32 ksn_rt_sys_mt_on(void) { return __atomic_load_n(&ksn_mt.on, __ATOMIC_ACQUIRE); }

i64 ksn_rt_sys_mt_push(uint32_t tag, void *fp) {
    ksn_mt_item *it = (ksn_mt_item *)calloc(1, sizeof *it);
    if (!it) ksn_rt_diag_panic("panic: std.task.spawn: out of memory");
    it->fp = fp;
    it->tag = tag;
    pthread_mutex_lock(&ksn_mt.mu);
    it->all = ksn_mt.all;
    ksn_mt.all = it;
    if (ksn_mt.qt) ksn_mt.qt->qnext = it; else ksn_mt.qh = it;
    ksn_mt.qt = it;
    __atomic_fetch_add(&ksn_mt.unfinished, 1, __ATOMIC_SEQ_CST);
    __atomic_fetch_add(&ksn_mt.qlen, 1, __ATOMIC_SEQ_CST);
    pthread_mutex_unlock(&ksn_mt.mu);
    ksn_mt_bump();
    return (i64)((uintptr_t)it | KSN_MT_MARK);
}

/* 注入列の先頭を取って「走行中」にする。取り消し済みは捨てる。無ければ NULL。 */
i64 ksn_rt_sys_mt_take(void) {
    ksn_mt_item *it = NULL;
    if (__atomic_load_n(&ksn_mt.qlen, __ATOMIC_ACQUIRE) <= 0) return 0; /* 空なら mu を取らない */
    pthread_mutex_lock(&ksn_mt.mu);
    while (ksn_mt.qh) {
        ksn_mt_item *c = ksn_mt.qh;
        ksn_mt.qh = c->qnext;
        if (!ksn_mt.qh) ksn_mt.qt = NULL;
        c->qnext = NULL;
        __atomic_fetch_sub(&ksn_mt.qlen, 1, __ATOMIC_SEQ_CST);
        if (__atomic_load_n(&c->state, __ATOMIC_ACQUIRE) == 0) {
            __atomic_store_n(&c->state, 1, __ATOMIC_RELEASE);
            it = c;
            break;
        }
    }
    pthread_mutex_unlock(&ksn_mt.mu);
    return it ? (i64)((uintptr_t)it | KSN_MT_MARK) : 0;
}

void ksn_rt_sys_mt_finish(i64 id, uint32_t cancelled) {
    ksn_mt_item *it = KSN_MT_IT(id);
    __atomic_store_n(&it->state, cancelled ? 3 : 2, __ATOMIC_RELEASE);
    __atomic_fetch_sub(&ksn_mt.unfinished, 1, __ATOMIC_SEQ_CST);
    ksn_mt_bump();
}

uint32_t ksn_rt_sys_mt_state(i64 id) { return __atomic_load_n(&KSN_MT_IT(id)->state, __ATOMIC_ACQUIRE); }
void *ksn_rt_sys_mt_fp(i64 id) { return KSN_MT_IT(id)->fp; }
uint32_t ksn_rt_sys_mt_tag(i64 id) { return KSN_MT_IT(id)->tag; }
uint32_t ksn_rt_sys_mt_cancelled(i64 id) { return __atomic_load_n(&KSN_MT_IT(id)->cancel, __ATOMIC_ACQUIRE); }

/* 取り消し: 始まる前なら 1 を返して枠は呼び出し側が捨てる (item の fp は外す)。走行中なら印だけ立てて 0。 */
uint32_t ksn_rt_sys_mt_cancel(i64 id) {
    ksn_mt_item *it = KSN_MT_IT(id);
    uint32_t r = 0;
    pthread_mutex_lock(&ksn_mt.mu);
    uint32_t cur = __atomic_load_n(&it->state, __ATOMIC_ACQUIRE);
    if (cur == 0) {
        __atomic_store_n(&it->state, 3, __ATOMIC_RELEASE);
        __atomic_fetch_sub(&ksn_mt.unfinished, 1, __ATOMIC_SEQ_CST);
        r = 1;
    } else if (cur == 1) {
        __atomic_store_n(&it->cancel, 1, __ATOMIC_RELEASE);
        r = 2;
    }
    pthread_mutex_unlock(&ksn_mt.mu);
    if (r) ksn_mt_bump();
    return r == 1;
}

void ksn_rt_sys_mt_clear_fp(i64 id) { KSN_MT_IT(id)->fp = NULL; }

i64 ksn_rt_sys_mt_epoch(void) {
    return (i64)__atomic_load_n(&ksn_mt.epoch, __ATOMIC_SEQ_CST) + 1; /* 0 を「未取得」の印に使えるよう 1 から */
}

/* 眠る。世代が `seen` のままなら、起きる出来事 (push・finish・cancel・stop) まで待つ。0 = 起きた、2 = 止めの旗、3 = 全員待ち (deadlock)。 */
uint32_t ksn_rt_sys_mt_sleep(i64 seen) {
    uint32_t r = 0;
#define KSN_MT_EP() ((i64)__atomic_load_n(&ksn_mt.epoch, __ATOMIC_SEQ_CST) + 1)
    pthread_mutex_lock(&ksn_mt.mu);
    __atomic_fetch_add(&ksn_mt.nsleep, 1, __ATOMIC_SEQ_CST); /* 先に眠る印を立ててから世代を見直す (起こす側と取りこぼさない) */
    if (KSN_MT_EP() == seen && !ksn_mt.stop) {
        /* 数えるのは「今の世代を読んでから探し直して何も無かった」者だけ。世代が進んでいたら数え直す (古い世代の眠りを混ぜない) */
        if (ksn_mt.idle_ep != seen) {
            ksn_mt.idle = 0;
            ksn_mt.idle_ep = seen;
        }
        ksn_mt.idle++;
        if (ksn_mt.idle >= ksn_mt.n) {
            r = 3;
        } else {
            while (KSN_MT_EP() == seen && !ksn_mt.stop) pthread_cond_wait(&ksn_mt.cv, &ksn_mt.mu);
        }
    }
    __atomic_fetch_sub(&ksn_mt.nsleep, 1, __ATOMIC_SEQ_CST);
    if (r == 0 && ksn_mt.stop) r = 2;
    pthread_mutex_unlock(&ksn_mt.mu);
    return r;
}

void ksn_rt_sys_mt_stop(void) {
    pthread_mutex_lock(&ksn_mt.mu);
    ksn_mt.stop = 1;
    pthread_mutex_unlock(&ksn_mt.mu);
    ksn_mt_bump();
}

uint32_t ksn_rt_sys_mt_stopped(void) {
    pthread_mutex_lock(&ksn_mt.mu);
    uint32_t r = (uint32_t)ksn_mt.stop;
    pthread_mutex_unlock(&ksn_mt.mu);
    return r;
}

i64 ksn_rt_sys_mt_unfinished(void) {
    return __atomic_load_n(&ksn_mt.unfinished, __ATOMIC_SEQ_CST);
}

void ksn_rt_sys_mt_reg(i64 idx) {
    pthread_mutex_lock(&ksn_mt.mu);
    if (ksn_mt.nthr < 64) ksn_mt.thr[ksn_mt.nthr++] = idx;
    pthread_mutex_unlock(&ksn_mt.mu);
}
i64 ksn_rt_sys_mt_nthr(void) {
    pthread_mutex_lock(&ksn_mt.mu);
    i64 r = ksn_mt.nthr;
    pthread_mutex_unlock(&ksn_mt.mu);
    return r;
}
i64 ksn_rt_sys_mt_thr(i64 k) {
    pthread_mutex_lock(&ksn_mt.mu);
    i64 r = ksn_mt.thr[k];
    pthread_mutex_unlock(&ksn_mt.mu);
    return r;
}

/* 終わり: 項目を捨てて、実行器を切る。ワーカーは join 済み。 */
void ksn_rt_sys_mt_end(void) {
    pthread_mutex_lock(&ksn_mt.mu);
    ksn_mt_item *it = ksn_mt.all;
    ksn_mt.all = ksn_mt.qh = ksn_mt.qt = NULL;
    __atomic_store_n(&ksn_mt.on, 0, __ATOMIC_RELEASE);
    int ne = ksn_mt.nefd;
    __atomic_store_n(&ksn_mt.nefd, 0, __ATOMIC_RELEASE);
    for (int i = 0; i < ne; i++) { /* ワーカーは join 済み: 起こし用の eventfd を閉じる (呼び出しスレッドの物は印も消す) */
        if (ksn_mt.efd[i] == ksn_io_efd) ksn_io_efd = -1;
        close(ksn_mt.efd[i]);
    }
    pthread_mutex_unlock(&ksn_mt.mu);
    while (it) {
        ksn_mt_item *n = it->all;
        free(it);
        it = n;
    }
}
#endif

/* 実行器 (`std.task.block_on` / `block_on_threads`) のセッション番号。プロセス全体で一意になる原子カウンタから取る。
   `block_on_threads` の実行中は共有の核のセッション番号を返す (根もワーカーも同じ番号を取っ手に刻む)。
   別スレッド・以前の `block_on` で作った `Task` の取っ手は、`join_task` / `cancel` でこの番号の不一致として必ず拒む。 */
i64 ksn_rt_sys_task_session(void) {
#if defined(__linux__)
    if (__atomic_load_n(&ksn_mt.on, __ATOMIC_ACQUIRE)) return (i64)ksn_mt.sess;
#endif
    return (i64)ksn_task_sess_next();
}

/* `std.thread.sleep(ms)` / `std.thread.yield_now()` (スレッドが無くても使える) */
void ksn_rt_sys_sleep_ms(u64 ms) {
#ifdef _WIN32
    Sleep((DWORD)ms);
#else
    struct timespec ts;
    ts.tv_sec = (time_t)(ms / 1000);
    ts.tv_nsec = (long)((ms % 1000) * 1000000);
    while (nanosleep(&ts, &ts) != 0) {
    }
#endif
}

/* Mutex の待ち。語 `a` が `expect` のままなら最大 `ms` ミリ秒眠る (Linux は futex、それ以外は ms 眠るだけ)。
 * 戻り値は時間切れなら 1。起こされた・語が違った場合も戻る (呼び出し側が語を見直す)。 */
uint32_t ksn_rt_sys_futex_wait(uint32_t *a, uint32_t expect, u64 ms) {
#if defined(__linux__)
    struct timespec ts;
    ts.tv_sec = (time_t)(ms / 1000);
    ts.tv_nsec = (long)((ms % 1000) * 1000000);
    long r = syscall(SYS_futex, a, FUTEX_WAIT_PRIVATE, expect, &ts, NULL, 0);
    return (r == -1 && errno == ETIMEDOUT) ? 1 : 0;
#else
    (void)expect;
    (void)a;
    (void)ms;
    ksn_rt_sys_sleep_ms(ms);
    return 1;
#endif
}

void ksn_rt_sys_futex_wake(uint32_t *a) {
#if defined(__linux__)
    syscall(SYS_futex, a, FUTEX_WAKE_PRIVATE, 1, NULL, NULL, 0);
#else
    (void)a;
#endif
}

void ksn_rt_sys_yield(void) {
#ifdef _WIN32
    SwitchToThread();
#else
    sched_yield();
#endif
}

/* ---- FFI の動的ロード: `extern ... link "lib:name"` (3.8) ----
 * 共有ライブラリを `dlopen` (Windows は `LoadLibraryA`) して、シンボルを引く。同じ (ライブラリ, 名前) は 1 度だけ引く。
 * 読み込めない・見つからないときは panic と同じ扱い: メッセージを標準エラーに出して終了コード 101 (インタプリタと同じ)。 */
#ifndef _WIN32
#include <dlfcn.h>
#endif
#include <stdio.h>

#ifndef _WIN32
#include <pthread.h>
static pthread_mutex_t ksn_dlsym_mu = PTHREAD_MUTEX_INITIALIZER;
static void *ksn_rt_sys_dlsym_locked(const char *lib, const char *sym);
/* 表と dlopen の再入を 1 本の mutex で守る (実スレッドから同時に呼ばれうる)。 */
void *ksn_rt_sys_dlsym(const char *lib, const char *sym) {
    pthread_mutex_lock(&ksn_dlsym_mu);
    void *r = ksn_rt_sys_dlsym_locked(lib, sym);
    pthread_mutex_unlock(&ksn_dlsym_mu);
    return r;
}
static void *ksn_rt_sys_dlsym_locked(const char *lib, const char *sym) {
#else
void *ksn_rt_sys_dlsym(const char *lib, const char *sym) {
#endif
    enum { N = 64 };
    static struct { const char *lib; const char *sym; void *h; void *p; } tab[N];
    static int n = 0;
    for (int i = 0; i < n; i++) {
        if (strcmp(tab[i].lib, lib) == 0 && strcmp(tab[i].sym, sym) == 0) return tab[i].p;
    }
    void *h = 0;
    for (int i = 0; i < n; i++) {
        if (strcmp(tab[i].lib, lib) == 0) h = tab[i].h;
    }
    void *p = 0;
#ifdef _WIN32
    if (!h) h = (void *)LoadLibraryA(lib);
    if (!h) {
        char m[512];
        snprintf(m, sizeof m, "panic: cannot load the shared library `%s`", lib);
        ksn_rt_diag_panic(m);
    }
    p = (void *)GetProcAddress((HMODULE)h, sym);
#else
    if (!h) h = dlopen(lib, RTLD_NOW);
    if (!h) {
        const char *why = dlerror();
        char m[512];
        snprintf(m, sizeof m, "panic: cannot load the shared library `%s`%s%s", lib, why ? ": " : "", why ? why : "");
        ksn_rt_diag_panic(m);
    }
    p = dlsym(h, sym);
#endif
    if (!p) {
        char m[512];
        snprintf(m, sizeof m, "panic: symbol `%s` was not found in `%s`", sym, lib);
        ksn_rt_diag_panic(m);
    }
    if (n < N) {
        tab[n].lib = lib;
        tab[n].sym = sym;
        tab[n].h = h;
        tab[n].p = p;
        n++;
    }
    return p;
}

/* ---------------------------------------------------------------- std.process (POSIX は posix_spawnp、Windows は CreateProcessW)
 * Command の設定は、この表のハンドル (i32) で持つ。spawn / output / cancel が消費して表から外す。
 * 起動は posix_spawnp (複数スレッドから呼んでも安全。パイプの親側の記述子は O_CLOEXEC)。
 * 命令の番号は kir.rs の `ProcFn::ALL` の並び。 */
#ifdef _WIN32
static SRWLOCK plock = SRWLOCK_INIT;
#define PLOCK() AcquireSRWLockExclusive(&plock)
#define PUNLOCK() ReleaseSRWLockExclusive(&plock)
#else
extern char **environ;
static pthread_mutex_t plock = PTHREAD_MUTEX_INITIALIZER;
#define PLOCK() pthread_mutex_lock(&plock)
#define PUNLOCK() pthread_mutex_unlock(&plock)
#endif

/* spawn の子に既定で渡す環境の基本の組 (細分化 4.4。段 2a の EF13)。env_clear でないとき、親の環境のうちこの名前だけを
 * 子に渡し、Command.env の分を当てる。env_clear は基本の組も消す。表は版つきで、build.rs がこの 2 行 (配列は 1 行に書く)
 * から Rust の表 (main.rs の child_env の CHILD_ENV_*) を作り、VM と木走査も同じ表を使う。
 * Windows の子は SystemRoot などが無いと Winsock や多くの道具が動かないので、Windows でだけ 2 つ目の組を足す。 */
#define KSN_CHILD_ENV_VERSION 1
static const char *const ksn_child_env_base[] = { "PATH", "HOME", "LANG", "LC_ALL", "LC_CTYPE", "TZ", "TMPDIR", "TERM", NULL };
#ifdef _WIN32
static const char *const ksn_child_env_windows[] = { "SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "COMSPEC", "PATHEXT", "TEMP", "TMP", "USERPROFILE", NULL };
#endif

enum { P_NEW = 0, P_ARG, P_ENV_REMOVE, P_DIR, P_ENV, P_ENV_CLEAR, P_IN_PIPED, P_IN_NULL, P_OUT_PIPED, P_OUT_NULL, P_ERR_PIPED, P_ERR_NULL, P_CANCEL, P_SCOPE = 17 /* ProcFn::Scope (Spawn..Kill の後) */ };
enum { IO_INHERIT = 0, IO_NULL, IO_PIPED };

typedef struct { int set; char *k; char *v; } penv;
typedef struct {
    char *prog;
    char **args; u64 nargs, capargs;
    penv *env; u64 nenv, capenv;
    int clear;
    char *dir;
    int io[3];
    int bad; /* NUL を含む文字列が渡された (spawn は InvalidInput) */
    char *scope; /* R3: process.spawn の範囲の表 (`X` の行と絶対パスの行)。NULL なら照合しない */
} pcmd;

static pcmd **ptab;
static u64 pcap;
static char *pdup(const u8 *p, u64 n, int *bad) {
    if (n > 0 && memchr(p, 0, n) != NULL) { *bad = 1; n = (u64)((const u8 *)memchr(p, 0, n) - p); }
    char *s = (char *)malloc(n + 1);
    if (!s) { *bad = 1; return NULL; }
    if (n > 0) memcpy(s, p, n);
    s[n] = 0;
    return s;
}

static pcmd *pget(i32 id) {
    pcmd *c = NULL;
    PLOCK();
    if (id >= 0 && (u64)id < pcap) c = ptab[id];
    PUNLOCK();
    return c;
}

static void pfree(pcmd *c) {
    if (!c) return;
    free(c->prog);
    for (u64 i = 0; i < c->nargs; i++) free(c->args[i]);
    free(c->args);
    for (u64 i = 0; i < c->nenv; i++) { free(c->env[i].k); free(c->env[i].v); }
    free(c->env);
    free(c->dir);
    free(c->scope);
    free(c);
}

/* 表から外して返す。 */
static pcmd *ptake(i32 id) {
    pcmd *c = NULL;
    PLOCK();
    if (id >= 0 && (u64)id < pcap) { c = ptab[id]; ptab[id] = NULL; }
    PUNLOCK();
    return c;
}

/* Command.new。戻り値はハンドル (確保に失敗したら -1。spawn が ENOMEM で失敗する)。 */
i32 ksn_rt_sys_proc_new(const u8 *p, u64 n) {
    pcmd *c = (pcmd *)calloc(1, sizeof(pcmd));
    if (!c) return -1;
    c->prog = pdup(p, n, &c->bad);
    PLOCK();
    u64 id = 0;
    while (id < pcap && ptab[id]) id++;
    if (id == pcap) {
        u64 nc = pcap ? pcap * 2 : 8;
        pcmd **nt = (pcmd **)realloc(ptab, nc * sizeof(pcmd *));
        if (!nt) { PUNLOCK(); pfree(c); return -1; }
        memset(nt + pcap, 0, (nc - pcap) * sizeof(pcmd *));
        ptab = nt; pcap = nc;
    }
    ptab[id] = c;
    PUNLOCK();
    return (i32)id;
}

void ksn_rt_sys_proc_cmd(i32 id, i32 sel, const u8 *a, u64 an, const u8 *b, u64 bn) {
    if (sel == P_CANCEL) { pfree(ptake(id)); return; }
    pcmd *c = pget(id);
    if (!c) return;
    switch (sel) {
    case P_ARG: {
        if (c->nargs == c->capargs) {
            u64 nc = c->capargs ? c->capargs * 2 : 8;
            char **na = (char **)realloc(c->args, nc * sizeof(char *));
            if (!na) { c->bad = 1; return; }
            c->args = na; c->capargs = nc;
        }
        c->args[c->nargs] = pdup(a, an, &c->bad);
        if (c->args[c->nargs]) c->nargs++;
        break;
    }
    case P_ENV:
    case P_ENV_REMOVE: {
        if (c->nenv == c->capenv) {
            u64 nc = c->capenv ? c->capenv * 2 : 8;
            penv *ne = (penv *)realloc(c->env, nc * sizeof(penv));
            if (!ne) { c->bad = 1; return; }
            c->env = ne; c->capenv = nc;
        }
        penv *x = &c->env[c->nenv++];
        x->set = sel == P_ENV;
        x->k = pdup(a, an, &c->bad);
        x->v = sel == P_ENV ? pdup(b, bn, &c->bad) : NULL;
        if (x->k != NULL && (strlen(x->k) == 0 || memchr(x->k, '=', strlen(x->k)) != NULL)) c->bad = 1;
        break;
    }
    case P_ENV_CLEAR:
        c->clear = 1;
        for (u64 i = 0; i < c->nenv; i++) { free(c->env[i].k); free(c->env[i].v); }
        c->nenv = 0;
        break;
    case P_DIR: free(c->dir); c->dir = pdup(a, an, &c->bad); break;
    case P_SCOPE: free(c->scope); c->scope = pdup(a, an, &c->bad); break;
    case P_IN_PIPED: c->io[0] = IO_PIPED; break;
    case P_IN_NULL: c->io[0] = IO_NULL; break;
    case P_OUT_PIPED: c->io[1] = IO_PIPED; break;
    case P_OUT_NULL: c->io[1] = IO_NULL; break;
    case P_ERR_PIPED: c->io[2] = IO_PIPED; break;
    case P_ERR_NULL: c->io[2] = IO_NULL; break;
    default: break;
    }
}

/* 根の `[scope]` の env.vars の名前と前置き (`=P`) の NULL 終端の表 (段 2b の L2b)。ネイティブの IR が spawn の前に
 * ksn_rt_sys_scope_env で渡す (渡さないプログラムでは NULL)。子には基本の組とこの表に当たる変数を渡す。 */
static const char *const *ksn_scope_env_tbl = NULL;
void ksn_rt_sys_scope_env(const char *const *t) { ksn_scope_env_tbl = t; }

#ifndef _WIN32
/* `KEY=VALUE` の KEY が `[scope]` の env.vars の名前 (完全一致) か前置きに当たるか。 */
static int child_env_scope(const char *e) {
    if (!ksn_scope_env_tbl) return 0;
    const char *eq = strchr(e, '=');
    if (!eq) return 0;
    size_t kl = (size_t)(eq - e);
    for (const char *const *s = ksn_scope_env_tbl; *s; s++) {
        if ((*s)[0] == '=') { size_t pl = strlen(*s + 1); if (pl <= kl && strncmp(e, *s + 1, pl) == 0) return 1; }
        else if (strlen(*s) == kl && strncmp(e, *s, kl) == 0) return 1;
    }
    return 0;
}

/* `KEY=VALUE` の KEY が基本の組の名前か。 */
static int child_env_base(const char *e) {
    for (const char *const *b = ksn_child_env_base; *b; b++) {
        size_t l = strlen(*b);
        if (strncmp(e, *b, l) == 0 && e[l] == '=') return 1;
    }
    return 0;
}

/* 子の環境 (`KEY=VALUE` の NULL 終端配列)。`own` には新しく確保した文字列を足す。 */
static char **build_env(pcmd *c, char ***own, u64 *nown) {
    u64 base = 0;
    if (!c->clear) while (environ && environ[base]) base++;
    u64 cap = base + c->nenv + 1, n = 0;
    char **ev = (char **)calloc(cap, sizeof(char *));
    *own = (char **)calloc(c->nenv + 1, sizeof(char *));
    *nown = 0;
    if (!ev || !*own) { free(ev); free(*own); *own = NULL; return NULL; }
    if (!c->clear) for (u64 i = 0; i < base; i++) if (child_env_base(environ[i]) || child_env_scope(environ[i])) ev[n++] = environ[i];
    for (u64 i = 0; i < c->nenv; i++) {
        penv *x = &c->env[i];
        size_t kl = strlen(x->k);
        for (u64 j = 0; j < n; ) {
            if (strncmp(ev[j], x->k, kl) == 0 && ev[j][kl] == '=') { memmove(ev + j, ev + j + 1, (n - j - 1) * sizeof(char *)); n--; }
            else j++;
        }
        if (x->set) {
            size_t vl = strlen(x->v);
            char *s = (char *)malloc(kl + vl + 2);
            if (!s) { free(ev); return NULL; }
            memcpy(s, x->k, kl); s[kl] = '='; memcpy(s + kl + 1, x->v, vl + 1);
            (*own)[(*nown)++] = s;
            ev[n++] = s;
        }
    }
    ev[n] = NULL;
    return ev;
}

/* R3: 字面の絶対パス (`p` が相対なら `base` から)。成分単位で `.`・`..`・重なった `/` を畳む (symlink は辿らない)。
 * allow_scope.rs の lex_abs と同じ規則。戻り値は malloc したもの (失敗は NULL)。 */
static char *spawn_abs(const char *base, const char *p) {
    size_t bl = p[0] == '/' ? 0 : strlen(base), pl = strlen(p);
    char *j = (char *)malloc(bl + pl + 2), *o = (char *)malloc(bl + pl + 2);
    if (!j || !o) { free(j); free(o); return NULL; }
    if (bl) { memcpy(j, base, bl); j[bl] = '/'; memcpy(j + bl + 1, p, pl + 1); } else memcpy(j, p, pl + 1);
    size_t n = 0;
    for (char *c = j; *c; ) {
        char *e = strchr(c, '/');
        size_t l = e ? (size_t)(e - c) : strlen(c);
        if (l == 2 && c[0] == '.' && c[1] == '.') { while (n > 0 && o[n - 1] != '/') n--; if (n > 0) n--; }
        else if (l > 0 && !(l == 1 && c[0] == '.')) { o[n++] = '/'; memcpy(o + n, c, l); n += l; }
        c += l + (e ? 1 : 0);
    }
    if (n == 0) o[n++] = '/';
    o[n] = 0;
    free(j);
    return o;
}

/* R3 (Q21): 起動するプログラムの絶対パス。`/` を含む名前は作業ディレクトリ (current_dir。相対なら getcwd から。無ければ getcwd)
 * から、含まない名前は親の PATH (無ければ /bin:/usr/bin。空の成分は `.`、相対の成分は作業ディレクトリから) の順に、実行できる
 * 通常ファイルの最初のもの。allow_scope.rs の resolve_prog と同じ規則。見つからなければ NULL で *err (ENOENT など)。 */
static char *spawn_resolve(pcmd *c, int *err) {
    char *cwd = getcwd(NULL, 0);
    if (!cwd) { *err = errno; return NULL; }
    char *base = spawn_abs(cwd, c->dir ? c->dir : ".");
    free(cwd);
    if (!base) { *err = ENOMEM; return NULL; }
    char *r = NULL;
    *err = ENOENT;
    if (strchr(c->prog, '/')) {
        r = spawn_abs(base, c->prog);
        if (!r) *err = ENOMEM;
    } else if (c->prog[0]) {
        const char *path = getenv("PATH");
        if (!path) path = "/bin:/usr/bin";
        for (const char *s = path; ; s++) {
            const char *e = strchr(s, ':');
            size_t l = e ? (size_t)(e - s) : strlen(s);
            char *d = (char *)malloc(l + 2);
            if (!d) { *err = ENOMEM; break; }
            if (l) memcpy(d, s, l); else d[l++] = '.';
            d[l] = 0;
            char *dd = spawn_abs(base, d);
            char *cand = dd ? spawn_abs(dd, c->prog) : NULL;
            free(d); free(dd);
            struct stat st;
            if (cand && stat(cand, &st) == 0 && S_ISREG(st.st_mode) && (st.st_mode & 0111)) { r = cand; break; }
            free(cand);
            if (!e) break;
            s = e;
        }
    }
    free(base);
    return r;
}

/* R3: 表 (`X` の行に続く絶対パスの行) が `abs` を許すか (完全一致)。 */
static int spawn_allowed(const char *table, const char *abs) {
    size_t al = strlen(abs);
    for (const char *l = strchr(table, '\n'); l; ) {
        l++;
        const char *e = strchr(l, '\n');
        if (!e) break;
        if ((size_t)(e - l) == al && memcmp(l, abs, al) == 0) return 1;
        l = e;
    }
    return 0;
}

/* G14 の案内 (決定 49): 起動が EACCES で拒まれたら、子に要る道が [scope] に無いことを標準エラーに 1 行で知らせる。 */
static void spawn_denied_hint(const char *prog) {
    fprintf(stderr, "ksn: process.spawn of %s was refused (EACCES). The program or a path its child needs is outside [scope]; add it to [scope] \"process.spawn\" (programs) or \"io.fs.read\" (libraries and data) in kasane.toml.\n", prog);
}

/* 無名の一時ファイル (output の受け皿)。 */
static int anon_file(void) {
    int fd = -1;
#if defined(__linux__) && defined(MFD_CLOEXEC)
    fd = memfd_create("ksn-output", MFD_CLOEXEC);
    if (fd >= 0) return fd;
#endif
    char t[] = "/tmp/ksn_out_XXXXXX";
    fd = mkstemp(t);
    if (fd < 0) return -1;
    unlink(t);
    fcntl(fd, F_SETFD, FD_CLOEXEC);
    return fd;
}

static void decode_status(int st, i32 *code, i32 *sig) {
    if (WIFEXITED(st)) { *code = WEXITSTATUS(st); *sig = 0; }
    else if (WIFSIGNALED(st)) { *code = -1; *sig = WTERMSIG(st); }
    else { *code = -1; *sig = 0; }
}

static int wait_pid(i32 pid, int *st) {
    for (;;) {
        pid_t r = waitpid(pid, st, 0);
        if (r >= 0) return 0;
        if (errno != EINTR) return errno;
    }
}

/* spawn (capture = 0) は out[0..4] = { pid, stdin, stdout, stderr } (パイプの親側。ないものは -1)。
 * output (capture = 1) は out[0..4] = { 終了コード, シグナル, 標準出力の記述子, 標準エラーの記述子 } (先頭へ巻き戻し済み)。 */
i64 ksn_rt_sys_proc_spawn(i32 id, i32 capture, i32 *out, i32 *e) {
    pcmd *c = ptake(id);
    if (!c) return fail(e, ENOMEM);
    if (c->bad || !c->prog) { pfree(c); return fail_invalid(e); }
    /* R3: 範囲があれば絶対パスにして照合し、PATH を見ない posix_spawn でその字面を起動する (範囲の外は EACCES)。 */
    char *abs = NULL;
    if (c->scope) {
        int rerr = 0;
        abs = spawn_resolve(c, &rerr);
        if (!abs) { pfree(c); return fail(e, rerr); }
        if (!spawn_allowed(c->scope, abs)) { spawn_denied_hint(abs); free(abs); pfree(c); return fail(e, EACCES); }
    }
    int io[3] = { c->io[0], c->io[1], c->io[2] };
    if (capture) { io[0] = IO_NULL; io[1] = io[2] = IO_PIPED; }
    int parent[3] = { -1, -1, -1 }, child[3] = { -1, -1, -1 };
    int err = 0;
    for (int i = 0; i < 3 && !err; i++) {
        if (io[i] != IO_PIPED) continue;
        if (capture) {
            int f = anon_file();
            if (f < 0) { err = errno; break; }
            parent[i] = f; child[i] = f;
        } else {
            int p[2];
            if (pipe2(p, O_CLOEXEC) < 0) { err = errno; break; }
            parent[i] = i == 0 ? p[1] : p[0];
            child[i] = i == 0 ? p[0] : p[1];
        }
    }
    posix_spawn_file_actions_t fa;
    posix_spawnattr_t at;
    int have_fa = 0, have_at = 0;
    char **argv = NULL, **ev = NULL, **own = NULL;
    u64 nown = 0;
    pid_t pid = 0;
    if (!err) { err = posix_spawn_file_actions_init(&fa); have_fa = err == 0; }
    if (!err) { err = posix_spawnattr_init(&at); have_at = err == 0; }
    if (!err) {
        sigset_t none, dfl;
        sigemptyset(&none);
        sigemptyset(&dfl);
        sigaddset(&dfl, SIGPIPE);
        posix_spawnattr_setsigmask(&at, &none);
        posix_spawnattr_setsigdefault(&at, &dfl);
        posix_spawnattr_setflags(&at, POSIX_SPAWN_SETSIGMASK | POSIX_SPAWN_SETSIGDEF);
        for (int i = 0; i < 3 && !err; i++) {
            if (io[i] == IO_NULL) err = posix_spawn_file_actions_addopen(&fa, i, "/dev/null", i == 0 ? O_RDONLY : O_WRONLY, 0);
            else if (io[i] == IO_PIPED && child[i] != i) err = posix_spawn_file_actions_adddup2(&fa, child[i], i);
        }
    }
    if (!err && c->dir) {
#if (defined(__GLIBC__) && (__GLIBC__ > 2 || (__GLIBC__ == 2 && __GLIBC_MINOR__ >= 29))) || defined(__APPLE__)
        err = posix_spawn_file_actions_addchdir_np(&fa, c->dir);
#else
        err = ENOSYS;
#endif
    }
    if (!err) {
        argv = (char **)calloc(c->nargs + 2, sizeof(char *));
        ev = build_env(c, &own, &nown);
        if (!argv || !ev) err = ENOMEM;
    }
    if (!err) {
        argv[0] = c->prog;
        for (u64 i = 0; i < c->nargs; i++) argv[i + 1] = c->args[i];
        err = abs ? posix_spawn(&pid, abs, &fa, &at, argv, ev) : posix_spawnp(&pid, c->prog, &fa, &at, argv, ev);
    }
    if (err == EACCES) spawn_denied_hint(abs ? abs : c->prog);
    free(abs);
    if (have_fa) posix_spawn_file_actions_destroy(&fa);
    if (have_at) posix_spawnattr_destroy(&at);
    free(argv); free(ev);
    for (u64 i = 0; i < nown; i++) free(own[i]);
    free(own);
    pfree(c);
    if (err) {
        for (int i = 0; i < 3; i++) {
            if (parent[i] >= 0) close(parent[i]);
            if (child[i] >= 0 && child[i] != parent[i]) close(child[i]);
        }
        return fail(e, err);
    }
    /* 子の側の端は親では不要 */
    for (int i = 0; i < 3; i++) if (child[i] >= 0 && child[i] != parent[i]) close(child[i]);
    if (!capture) {
        out[0] = (i32)pid;
        for (int i = 0; i < 3; i++) out[1 + i] = parent[i];
        return 0;
    }
    int st = 0;
    int werr = wait_pid((i32)pid, &st);
    if (werr) {
        close(parent[1]); close(parent[2]);
        return fail(e, werr);
    }
    decode_status(st, &out[0], &out[1]);
    lseek(parent[1], 0, SEEK_SET);
    lseek(parent[2], 0, SEEK_SET);
    out[2] = parent[1];
    out[3] = parent[2];
    return 0;
}

/* st[0] = 終了コード (シグナルで死んだら -1)、st[1] = シグナル (なければ 0)。 */
i64 ksn_rt_sys_proc_wait(i32 pid, i32 *st2, i32 *e) {
    int st = 0;
    int err = wait_pid(pid, &st);
    if (err) return fail(e, err);
    decode_status(st, &st2[0], &st2[1]);
    return 0;
}

i64 ksn_rt_sys_proc_kill(i32 pid, i32 *e) {
    if (kill((pid_t)pid, SIGKILL) < 0) return fail(e, errno);
    return 0;
}
#else
/* ---- Windows: CreateProcessW。文字列は UTF-8 → UTF-16。パイプ・一時ファイルのハンドルは CRT の記述子 (`_open_osfhandle`) にして返す
 * (std.fs / ソケットの read・write・close と同じ経路で読み書きできる)。pid はプロセス ID で、ハンドルは表に持つ。 */
#include <wchar.h>

static wchar_t *wdup(const char *s) {
    int n = MultiByteToWideChar(CP_UTF8, 0, s, -1, NULL, 0);
    if (n <= 0) return NULL;
    wchar_t *w = (wchar_t *)malloc((size_t)n * sizeof(wchar_t));
    if (w) MultiByteToWideChar(CP_UTF8, 0, s, -1, w, n);
    return w;
}

/* 引数 1 つを MSVCRT の規則で引用符で囲んで `out` (wchar の可変長) へ足す。 */
typedef struct { wchar_t *p; size_t n, cap; } wbuf;
static int wput(wbuf *b, wchar_t c) {
    if (b->n + 2 > b->cap) {
        size_t nc = b->cap ? b->cap * 2 : 256;
        wchar_t *np = (wchar_t *)realloc(b->p, nc * sizeof(wchar_t));
        if (!np) return 0;
        b->p = np; b->cap = nc;
    }
    b->p[b->n++] = c;
    b->p[b->n] = 0;
    return 1;
}
static int quote_arg(wbuf *b, const wchar_t *a) {
    int need = a[0] == 0;
    for (const wchar_t *q = a; *q; q++) if (*q == L' ' || *q == L'\t' || *q == L'\n' || *q == L'\v' || *q == L'"') { need = 1; break; }
    if (!need) { for (; *a; a++) if (!wput(b, *a)) return 0; return 1; }
    if (!wput(b, L'"')) return 0;
    for (;; a++) {
        size_t bs = 0;
        while (*a == L'\\') { bs++; a++; }
        if (*a == 0) {
            for (size_t i = 0; i < bs * 2; i++) if (!wput(b, L'\\')) return 0;
            break;
        } else if (*a == L'"') {
            for (size_t i = 0; i < bs * 2 + 1; i++) if (!wput(b, L'\\')) return 0;
            if (!wput(b, L'"')) return 0;
        } else {
            for (size_t i = 0; i < bs; i++) if (!wput(b, L'\\')) return 0;
            if (!wput(b, *a)) return 0;
        }
    }
    return wput(b, L'"');
}

static int wenv_cmp(const void *x, const void *y) { return _wcsicmp(*(wchar_t *const *)x, *(wchar_t *const *)y); }

/* `K=V` の K が基本の組か Windows の組の名前か (大文字小文字を区別しない)。 */
static int wchild_env_base(const wchar_t *e) {
    const char *const *lists[2] = { ksn_child_env_base, ksn_child_env_windows };
    for (int t = 0; t < 2; t++) for (const char *const *b = lists[t]; *b; b++) {
        size_t l = strlen(*b), i = 0;
        for (; i < l; i++) {
            wchar_t ch = e[i];
            if (ch >= L'a' && ch <= L'z') ch -= L'a' - L'A';
            if (ch != (wchar_t)(unsigned char)(*b)[i]) break;
        }
        if (i == l && e[l] == L'=') return 1;
    }
    /* 根の `[scope]` の env.vars (段 2b の L2b)。名前は大文字小文字を区別せず ASCII の範囲で比べる。
     * shortcut: ASCII でない名前は UTF-16 と UTF-8 を字ごとに比べないので当たらない。要るなら名前を UTF-16 に変換して比べる。 */
    if (ksn_scope_env_tbl) for (const char *const *s = ksn_scope_env_tbl; *s; s++) {
        int pre = (*s)[0] == '=';
        const char *b = *s + pre;
        size_t l = strlen(b), i = 0;
        for (; i < l; i++) {
            wchar_t ch = e[i], bc = (wchar_t)(unsigned char)b[i];
            if (ch >= L'a' && ch <= L'z') ch -= L'a' - L'A';
            if (bc >= L'a' && bc <= L'z') bc -= L'a' - L'A';
            if (ch != bc || ch == L'=' || ch == 0) break;
        }
        if (i == l && (pre ? 1 : e[l] == L'=')) return 1;
    }
    return 0;
}

/* 子の環境ブロック (UTF-16、`K=V\0...\0\0`)。親の環境の基本の組 (clear でなければ) に c->env を当てる。名前は大文字小文字を区別しない。 */
static wchar_t *build_wenv(pcmd *c) {
    wchar_t **ent = NULL; u64 n = 0, cap = 0;
    wchar_t *base = c->clear ? NULL : GetEnvironmentStringsW();
    wchar_t **own = NULL; u64 nown = 0;
    int ok = 1;
#define ADD(ptr) do { if (n == cap) { cap = cap ? cap * 2 : 64; wchar_t **t = (wchar_t **)realloc(ent, cap * sizeof *t); if (!t) { ok = 0; break; } ent = t; } ent[n++] = (ptr); } while (0)
    if (base) for (wchar_t *q = base; *q && ok; q += wcslen(q) + 1) if (wchild_env_base(q)) ADD(q);
    own = (wchar_t **)calloc(c->nenv + 1, sizeof *own);
    if (!own) ok = 0;
    for (u64 i = 0; i < c->nenv && ok; i++) {
        penv *x = &c->env[i];
        wchar_t *k = wdup(x->k);
        if (!k) { ok = 0; break; }
        size_t kl = wcslen(k);
        for (u64 j = 0; j < n; ) {
            if (_wcsnicmp(ent[j], k, kl) == 0 && ent[j][kl] == L'=') { memmove(ent + j, ent + j + 1, (n - j - 1) * sizeof *ent); n--; }
            else j++;
        }
        if (x->set) {
            wchar_t *v = wdup(x->v);
            if (!v) { free(k); ok = 0; break; }
            size_t vl = wcslen(v);
            wchar_t *e = (wchar_t *)malloc((kl + vl + 2) * sizeof(wchar_t));
            if (!e) { free(k); free(v); ok = 0; break; }
            memcpy(e, k, kl * sizeof(wchar_t)); e[kl] = L'='; memcpy(e + kl + 1, v, (vl + 1) * sizeof(wchar_t));
            free(v);
            own[nown++] = e;
            ADD(e);
        }
        free(k);
    }
    wchar_t *blk = NULL;
    if (ok) {
        qsort(ent, n, sizeof *ent, wenv_cmp);
        size_t total = 1;
        for (u64 i = 0; i < n; i++) total += wcslen(ent[i]) + 1;
        blk = (wchar_t *)malloc((total + 1) * sizeof(wchar_t));
        if (blk) {
            size_t o = 0;
            for (u64 i = 0; i < n; i++) { size_t l = wcslen(ent[i]) + 1; memcpy(blk + o, ent[i], l * sizeof(wchar_t)); o += l; }
            if (o == 0) blk[o++] = 0;
            blk[o] = 0;
        }
    }
    for (u64 i = 0; i < nown; i++) free(own[i]);
    free(own); free(ent);
    if (base) FreeEnvironmentStringsW(base);
    return blk;
#undef ADD
}

/* pid → プロセスのハンドル */
typedef struct { DWORD pid; HANDLE h; } wproc;
static wproc *wprocs; static u64 nwprocs, capwprocs;

static int werr_to_errno(DWORD g) {
    switch (g) {
    case ERROR_FILE_NOT_FOUND: case ERROR_PATH_NOT_FOUND: return ENOENT;
    case ERROR_ACCESS_DENIED: return EACCES;
    case ERROR_NOT_ENOUGH_MEMORY: case ERROR_OUTOFMEMORY: return ENOMEM;
    case ERROR_INVALID_PARAMETER: case ERROR_BAD_EXE_FORMAT: return EINVAL;
    default: return EIO;
    }
}

static HANDLE open_nul(int write) {
    SECURITY_ATTRIBUTES sa = { sizeof sa, NULL, TRUE };
    return CreateFileW(L"NUL", write ? GENERIC_WRITE : GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, &sa, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
}

/* output の受け皿: 閉じると消える一時ファイル (子へ継承できる)。 */
static HANDLE anon_file(void) {
    wchar_t dir[MAX_PATH + 1], name[MAX_PATH + 1];
    if (!GetTempPathW(MAX_PATH, dir) || !GetTempFileNameW(dir, L"ksn", 0, name)) return INVALID_HANDLE_VALUE;
    SECURITY_ATTRIBUTES sa = { sizeof sa, NULL, TRUE };
    return CreateFileW(name, GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, &sa, CREATE_ALWAYS, FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE, NULL);
}

i64 ksn_rt_sys_proc_spawn(i32 id, i32 capture, i32 *out, i32 *e) {
    pcmd *c = ptake(id);
    if (!c) return fail(e, ENOMEM);
    if (c->bad || !c->prog) { pfree(c); return fail_invalid(e); }
    if (c->scope) { pfree(c); return fail(e, ENOSYS); } /* R3: Windows の範囲の照合は未実装 (ksn build も止める) */
    int io[3] = { c->io[0], c->io[1], c->io[2] };
    if (capture) { io[0] = IO_NULL; io[1] = io[2] = IO_PIPED; }
    HANDLE parent[3] = { NULL, NULL, NULL }, child[3] = { NULL, NULL, NULL };
    int own_child[3] = { 0, 0, 0 };
    int err = 0;
    SECURITY_ATTRIBUTES sa = { sizeof sa, NULL, TRUE };
    for (int i = 0; i < 3 && !err; i++) {
        if (io[i] == IO_NULL) {
            child[i] = open_nul(i != 0);
            if (child[i] == INVALID_HANDLE_VALUE) { err = werr_to_errno(GetLastError()); child[i] = NULL; }
            own_child[i] = 1;
        } else if (io[i] == IO_PIPED) {
            if (capture) {
                HANDLE f = anon_file();
                if (f == INVALID_HANDLE_VALUE) { err = werr_to_errno(GetLastError()); break; }
                parent[i] = f; child[i] = f;
            } else {
                HANDLE r, w;
                if (!CreatePipe(&r, &w, &sa, 0)) { err = werr_to_errno(GetLastError()); break; }
                parent[i] = i == 0 ? w : r;
                child[i] = i == 0 ? r : w;
                SetHandleInformation(parent[i], HANDLE_FLAG_INHERIT, 0);
                own_child[i] = 1;
            }
        } else {
            child[i] = GetStdHandle(i == 0 ? STD_INPUT_HANDLE : i == 1 ? STD_OUTPUT_HANDLE : STD_ERROR_HANDLE);
            if (child[i] == INVALID_HANDLE_VALUE) child[i] = NULL;
        }
    }
    wchar_t *wprog = NULL, *wdir = NULL, *wenv = NULL;
    wbuf cl = { NULL, 0, 0 };
    PROCESS_INFORMATION pi;
    memset(&pi, 0, sizeof pi);
    if (!err) {
        wprog = wdup(c->prog);
        if (!wprog || !quote_arg(&cl, wprog)) err = ENOMEM;
        for (u64 i = 0; i < c->nargs && !err; i++) {
            wchar_t *wa = wdup(c->args[i]);
            if (!wa || !wput(&cl, L' ') || !quote_arg(&cl, wa)) err = ENOMEM;
            free(wa);
        }
    }
    if (!err && c->dir) { wdir = wdup(c->dir); if (!wdir) err = ENOMEM; }
    if (!err) { wenv = build_wenv(c); if (!wenv) err = ENOMEM; }
    if (!err) {
        STARTUPINFOW si;
        memset(&si, 0, sizeof si);
        si.cb = sizeof si;
        si.dwFlags = STARTF_USESTDHANDLES;
        si.hStdInput = child[0]; si.hStdOutput = child[1]; si.hStdError = child[2];
        if (!CreateProcessW(NULL, cl.p, NULL, NULL, TRUE, CREATE_UNICODE_ENVIRONMENT, wenv, wdir, &si, &pi)) err = werr_to_errno(GetLastError());
    }
    free(wprog); free(wdir); free(wenv); free(cl.p);
    pfree(c);
    for (int i = 0; i < 3; i++) if (own_child[i] && child[i]) CloseHandle(child[i]);
    if (err) {
        for (int i = 0; i < 3; i++) if (parent[i]) CloseHandle(parent[i]);
        return fail(e, err);
    }
    CloseHandle(pi.hThread);
    int fd[3] = { -1, -1, -1 };
    for (int i = 0; i < 3; i++) if (parent[i]) fd[i] = _open_osfhandle((intptr_t)parent[i], _O_BINARY | (i == 0 ? _O_WRONLY : _O_RDONLY));
    if (!capture) {
        PLOCK();
        if (nwprocs == capwprocs) { u64 nc = capwprocs ? capwprocs * 2 : 8; wproc *np = (wproc *)realloc(wprocs, nc * sizeof *np); if (np) { wprocs = np; capwprocs = nc; } }
        if (nwprocs < capwprocs) { wprocs[nwprocs].pid = pi.dwProcessId; wprocs[nwprocs].h = pi.hProcess; nwprocs++; }
        else CloseHandle(pi.hProcess);
        PUNLOCK();
        out[0] = (i32)pi.dwProcessId;
        for (int i = 0; i < 3; i++) out[1 + i] = fd[i];
        return 0;
    }
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD code = 0;
    GetExitCodeProcess(pi.hProcess, &code);
    CloseHandle(pi.hProcess);
    out[0] = (i32)code;
    out[1] = 0;
    if (fd[1] >= 0) _lseeki64(fd[1], 0, SEEK_SET);
    if (fd[2] >= 0) _lseeki64(fd[2], 0, SEEK_SET);
    out[2] = fd[1];
    out[3] = fd[2];
    return 0;
}

static HANDLE proc_handle(i32 pid, int remove) {
    HANDLE h = NULL;
    PLOCK();
    for (u64 i = 0; i < nwprocs; i++) {
        if (wprocs[i].pid == (DWORD)pid) {
            h = wprocs[i].h;
            if (remove) wprocs[i] = wprocs[--nwprocs];
            break;
        }
    }
    PUNLOCK();
    return h;
}

i64 ksn_rt_sys_proc_wait(i32 pid, i32 *st2, i32 *e) {
    HANDLE h = proc_handle(pid, 1);
    if (!h) return fail(e, ECHILD);
    WaitForSingleObject(h, INFINITE);
    DWORD code = 0;
    GetExitCodeProcess(h, &code);
    CloseHandle(h);
    st2[0] = (i32)code;
    st2[1] = 0;
    return 0;
}

i64 ksn_rt_sys_proc_kill(i32 pid, i32 *e) {
    HANDLE h = proc_handle(pid, 0);
    if (!h) return fail(e, ESRCH);
    if (!TerminateProcess(h, 1)) return fail(e, werr_to_errno(GetLastError()));
    return 0;
}
#endif
