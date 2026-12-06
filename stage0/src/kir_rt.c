/* Kasane の機械語の小さな実行時補助 (設計_KIR.md 17.11)。`ksn` が生成した LLVM IR と一緒に clang へ渡す。
 * 浮動小数の表示は、木走査の `py_float` / `py_float32` (`stage0/src/interp.rs`) と同じ規則:
 * NaN は `nan`、±inf は `inf` / `-inf`、整数値で |f| < 1e16 は小数 1 桁 (`1.0`、`-0.0`)、
 * それ以外は Rust の `{}` (往復できる最短の桁を、指数表記を使わずに 10 進で書く)。 */
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(__wasm__)
/* wasm32 には TLS がない (単一スレッド)。ネイティブは従来どおりスレッドごとの領域にする。 */
#define KSN_TLS
#else
#define KSN_TLS _Thread_local
#endif

static KSN_TLS char ksn_fbuf[2][512];

/* panic の書き出し (このファイルの最後。上限と逃がしは stage0/src/diag.rs と同じ)。 */
void ksn_rt_diag_panic(const char *msg);

/* `m` (`[-]d[.ddd]e[+-]X`) を、指数表記を使わない 10 進に直して `out` に書く。 */
static void ksn_plain(const char *m, char *out) {
    char dig[32];
    int nd = 0, neg = 0;
    const char *p = m;
    if (*p == '-') {
        neg = 1;
        p++;
    }
    for (; *p && *p != 'e'; p++) {
        if (*p >= '0' && *p <= '9') dig[nd++] = *p;
    }
    int x = atoi(p + 1); /* 先頭の桁の位は 10^x */
    while (nd > 1 && dig[nd - 1] == '0') nd--; /* 末尾の 0 は桁に含めない */
    char *o = out;
    if (neg) *o++ = '-';
    if (x >= 0) {
        for (int i = 0; i <= x; i++) *o++ = i < nd ? dig[i] : '0';
        if (nd > x + 1) {
            *o++ = '.';
            for (int i = x + 1; i < nd; i++) *o++ = dig[i];
        }
    } else {
        *o++ = '0';
        *o++ = '.';
        for (int i = 0; i < -x - 1; i++) *o++ = '0';
        for (int i = 0; i < nd; i++) *o++ = dig[i];
    }
    *o = 0;
}

/* `m` (`[-]d[.ddd]e[+-]X`) の最後の桁に `dir` (±1) を足した、同じ桁数の候補を `out` に書く。
 * 桁上がりで 10.0 になれば 1.0 と指数 +1、桁下がりで 0.9.. になれば 9.9.. と指数 -1。作れなければ 0。 */
static int ksn_bump(const char *m, int dir, char *out) {
    char dig[32];
    int nd = 0, neg = 0;
    const char *p = m;
    if (*p == '-') {
        neg = 1;
        p++;
    }
    for (; *p && *p != 'e'; p++) {
        if (*p >= '0' && *p <= '9') dig[nd++] = *p;
    }
    int x = atoi(p + 1);
    int i = nd - 1;
    if (dir > 0) {
        while (i >= 0 && dig[i] == '9') dig[i--] = '0';
        if (i < 0) {
            dig[0] = '1';
            x++;
        } else {
            dig[i]++;
        }
    } else {
        while (i >= 0 && dig[i] == '0') dig[i--] = '9';
        if (i < 0) return 0;
        dig[i]--;
        if (dig[0] == '0') {
            if (nd == 1) return 0;
            memmove(dig, dig + 1, nd - 1);
            dig[nd - 1] = '9';
            x--;
        }
    }
    char *o = out;
    if (neg) *o++ = '-';
    *o++ = dig[0];
    if (nd > 1) {
        *o++ = '.';
        for (int k = 1; k < nd; k++) *o++ = dig[k];
    }
    sprintf(o, "e%d", x);
    return 1;
}

/* 往復できる最短の桁を探す。同じ桁数で往復する候補が複数あるときは、値に近い方 (snprintf の丸め) を取る。
 * snprintf の最近接の候補が往復しないとき (2 の冪の境界で区間が非対称)、同じ桁数の隣の候補も試す。 */
static const char *ksn_fmt(double f, int is32, char *out) {
    if (isnan(f)) return "nan";
    if (isinf(f)) return f > 0 ? "inf" : "-inf";
    if (f == trunc(f) && fabs(f) < 1e16) {
        snprintf(out, 512, "%.1f", f);
        return out;
    }
    char m[64];
    for (int p = 0; p < 17; p++) {
        snprintf(m, sizeof m, "%.*e", p, f);
        int ok = is32 ? (strtof(m, 0) == (float)f) : (strtod(m, 0) == f);
        if (!ok) {
            /* 最後の桁を 1 つ上下にずらした候補を、10 進の桁の列の上で作る (浮動小数で足すと非正規数で桁が落ちる)。 */
            for (int dir = -1; dir <= 1 && !ok; dir += 2) {
                char m2[64];
                if (ksn_bump(m, dir, m2) && (is32 ? (strtof(m2, 0) == (float)f) : (strtod(m2, 0) == f))) {
                    memcpy(m, m2, sizeof m);
                    ok = 1;
                }
            }
        }
        if (ok) {
            /* ちょうど中間 (正確な 10 進展開で、p 桁より後が 5000..) のとき、snprintf は偶数へ丸めるが、
             * Rust は絶対値の大きい方を取る。上の候補も往復するならそちらにする。 */
            static KSN_TLS char big[1200];
            snprintf(big, sizeof big, "%.*e", p + 800, f);
            char *e = strchr(big, 'e');
            char *q = strchr(big, '.');
            int tie = 0;
            if (q && e && q + 1 + p < e && q[1 + p] == '5') {
                tie = 1;
                for (char *r = q + 2 + p; r < e; r++) {
                    if (*r != '0') {
                        tie = 0;
                        break;
                    }
                }
            }
            if (tie) {
                char m2[64];
                /* m の最後の桁が、正確な値の p 桁目を切り捨てたものなら上へずらす。 */
                if (strncmp(m, big, (size_t)(q + 1 + p - big)) == 0 && ksn_bump(m, 1, m2) &&
                    (is32 ? (strtof(m2, 0) == (float)f) : (strtod(m2, 0) == f))) {
                    memcpy(m, m2, sizeof m);
                }
            }
            break;
        }
    }
    ksn_plain(m, out);
    return out;
}

const char *ksn_fmt_f64(double f) { return ksn_fmt(f, 0, ksn_fbuf[0]); }
const char *ksn_fmt_f32(float f) { return ksn_fmt((double)f, 1, ksn_fbuf[1]); }

/* 書式化した文字列を `dst` (512 バイト以上) へ複写し、長さを返す (`String` へ追記する `Display` 用)。 */
long long ksn_fmt_f64_to(double f, char *dst) {
    const char *s = ksn_fmt_f64(f);
    size_t n = strlen(s);
    memcpy(dst, s, n);
    return (long long)n;
}
long long ksn_fmt_f32_to(float f, char *dst) {
    const char *s = ksn_fmt_f32(f);
    size_t n = strlen(s);
    memcpy(dst, s, n);
    return (long long)n;
}

/* `p` から `n` バイトを UTF-8 として検証し、正しい接頭辞の長さ (Rust の `Utf8Error::valid_up_to`) を返す。
 * 全体が正しければ `n`。規則は Rust の `core::str::from_utf8` と同じ (過長な符号化・サロゲート・U+10FFFF 超を拒む)。 */
long long ksn_utf8_valid(const unsigned char *p, long long n) {
    long long i = 0;
    while (i < n) {
        unsigned char b = p[i];
        int w;
        unsigned char lo = 0x80, hi = 0xbf;
        if (b < 0x80) {
            i++;
            continue;
        } else if (b >= 0xc2 && b <= 0xdf) {
            w = 2;
        } else if (b >= 0xe0 && b <= 0xef) {
            w = 3;
            if (b == 0xe0) lo = 0xa0;
            if (b == 0xed) hi = 0x9f;
        } else if (b >= 0xf0 && b <= 0xf4) {
            w = 4;
            if (b == 0xf0) lo = 0x90;
            if (b == 0xf4) hi = 0x8f;
        } else {
            return i;
        }
        if (i + 1 >= n || p[i + 1] < lo || p[i + 1] > hi) return i;
        for (int k = 2; k < w; k++) {
            if (i + k >= n || p[i + k] < 0x80 || p[i + k] > 0xbf) return i;
        }
        i += w;
    }
    return n;
}

/* `core.num.<int>.from_str_radix(text, radix)` の実行時補助。
 * 規則は `stage0/src/natives.rs` の from_str_radix / parse と同一:
 *   - 空文字列、符号だけの文字列は kind 0。
 *   - 符号なし型は先頭の '-' ("-0" も含む) を kind 0 で拒む。'+' は両方受け付ける。
 *   - 各桁は 0-9 / a-z (A-Z も可)。radix (2..=36) 以上の桁・不正文字は kind 0。
 *   - 128 ビットで `v = v * radix + d` を累積。桁あふれは bits==128 なら kind 0、
 *     それ以外は kind 1 (範囲外)。
 *   - 符号付き: '-' なら |v| <= 2^(bits-1)、そうでなければ <= 2^(bits-1)-1。
 *     違反は kind 1。符号なし: v <= 2^bits-1 (bits>=64 なら常に範囲内)。違反は kind 1。
 * 戻り値: 0 = 成功 (out_lo/out_hi に 128 ビットの値)、1 = kind 0、2 = kind 1。 */
int ksn_parse_int(const unsigned char *p, long len, unsigned radix,
                  int bits, int is_signed, int strict,
                  unsigned long long *out_lo, unsigned long long *out_hi) {
    if (strict) {
        /* parse_decimal: 符号つきの型だけ先頭の `-`、その後に 1 桁以上の ASCII 数字。先頭の 0 は "0" のときだけ、-0 は拒む。 */
        long s = (is_signed && len > 0 && p[0] == '-') ? 1 : 0;
        long nd = len - s;
        if (nd == 0) return 1;
        if (nd > 1 && p[s] == '0') return 1;
        if (s == 1 && nd == 1 && p[s] == '0') return 1; /* -0 */
        for (long i = s; i < len; i++) {
            if (p[i] < '0' || p[i] > '9') return 1;
        }
    }
    if (radix < 2 || radix > 36) return 1;
    if (len == 0) return 1;
    int is_minus = p[0] == '-';
    int is_plus = p[0] == '+';
    if (!is_signed && is_minus) return 1;
    int has_sign = is_minus || is_plus;
    long start = has_sign ? 1 : 0;
    if (start == len) return 1;
    if (bits <= 64) {
        /* 速い経路: 64 ビットの累積。溢れ・不正文字は下の 128 ビットの経路に任せる (結果と種類の優先順を変えない)。 */
        uint64_t w = 0;
        long i = start;
        for (; i < len; i++) {
            unsigned c = p[i];
            unsigned d;
            if (c >= '0' && c <= '9') d = c - '0';
            else if ((c | 0x20) >= 'a' && (c | 0x20) <= 'z') d = (c | 0x20) - 'a' + 10;
            else break;
            if (d >= radix) break;
            if (__builtin_mul_overflow(w, (uint64_t)radix, &w) || __builtin_add_overflow(w, (uint64_t)d, &w)) break;
        }
        if (i == len) {
            uint64_t bound;
            if (is_signed) {
                uint64_t half = (uint64_t)1 << (bits - 1);
                bound = is_minus ? half : half - 1;
            } else {
                bound = bits == 64 ? ~(uint64_t)0 : (((uint64_t)1 << bits) - 1);
            }
            if (w > bound) return 2;
            if (is_minus && is_signed) w = 0 - w;
            *out_lo = (unsigned long long)w;
            *out_hi = (is_minus && is_signed && w != 0) ? ~0ULL : 0ULL;
            return 0;
        }
    }
    unsigned __int128 v = 0;
    unsigned __int128 lim = ~(unsigned __int128)0;
    for (long i = start; i < len; i++) {
        /* 数字の判定は元のバイトで行い、英字のときだけ小文字に寄せる (`| 0x20` を先にすると 0x10〜0x19 が数字になる)。 */
        unsigned c = p[i];
        unsigned d;
        if (c >= '0' && c <= '9') d = c - '0';
        else if ((c | 0x20) >= 'a' && (c | 0x20) <= 'z') d = (c | 0x20) - 'a' + 10;
        else return 1;
        if (d >= radix) return 1;
        if (v > (lim - (unsigned __int128)d) / (unsigned __int128)radix) {
            return 2; /* 溢れは型の幅によらず種類 1 (Rust の PosOverflow / NegOverflow と同じ) */
        }
        v = v * (unsigned __int128)radix + (unsigned __int128)d;
    }
    if (is_signed) {
        unsigned __int128 half = (unsigned __int128)1 << (bits - 1);
        unsigned __int128 bound = is_minus ? half : half - 1;
        if (v > bound) return 2;
    } else if (bits < 128) {
        unsigned __int128 bound = ((unsigned __int128)1 << bits) - 1;
        if (v > bound) return 2;
    }
    if (is_minus && is_signed) v = 0 - v;
    *out_lo = (unsigned long long)(uint64_t)v;
    *out_hi = (unsigned long long)(uint64_t)(v >> 64);
    return 0;
}

/* ---- std.env (LLVM バックエンド用) ---- */
typedef int64_t i64;
typedef uint8_t u8;
/* `ksn_rt_argc` / `ksn_rt_argv` は、LLVM の `emit_program_main` (ksn build --backend llvm) が
 * IR のグローバル `@ksn_rt_argc/@ksn_rt_argv` として強く定義する。`ksn kir --native` は
 * IR 側で定義しないため、ここで弱いデフォルト定義 (argc=0, argv=null) を置き、リンクを
 * 通す (std.env は常に arg_count=0 / arg=None / var=None を返す)。 */
#if defined(__GNUC__)
__attribute__((weak))
#endif
int ksn_rt_argc = 0;
#if defined(__GNUC__)
__attribute__((weak))
#endif
char **ksn_rt_argv = 0;
#define g_argc ksn_rt_argc
#define g_argv ksn_rt_argv

i64 ksn_rt_sys_arg_count(void) { return g_argc > 0 ? (i64)(g_argc - 1) : 0; }

/* `std.env.arg(i)`: 範囲内なら NUL 終端の文字列 (長さは *len)、範囲外なら 0。 */
i64 ksn_rt_sys_arg(i64 i, i64 *len) {
    if (i < 0 || i >= ksn_rt_sys_arg_count()) return 0;
    char *s = g_argv[i + 1];
    *len = (i64)strlen(s);
    return (i64)(intptr_t)s;
}

/* `std.env.var(name)`: 見つかれば値 (長さは *len)、なければ 0。 */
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

#if defined(_WIN32)
/* Windows (MinGW-w64、`x86_64-windows-gnu`): IR が直接呼ぶ POSIX の libc を、ここの殻 (`ksn_w_*`) へ向けてある (kir_llvm.rs `windows_shims`)。
 * `write` / `read` は Win64 では `int` を返し長さは `unsigned` なので、`ssize_t` の戻りに直す。ソケットは別の記述子の空間なので、
 * まずソケットとして試し、ソケットでなければ CRT の記述子として扱う。 */
#include <winsock2.h>
#include <ws2tcpip.h>
#include <io.h>
#include <errno.h>
#include <stdarg.h>
#include <windows.h>

/* 標準出力・ファイルは既定でバイナリ (Linux と同じバイト列。`\n` を `\r\n` にしない)。mingw の crt が起動時に読む。 */
int _CRT_fmode = 0x8000; /* _O_BINARY */
#include <fcntl.h>
__attribute__((constructor)) static void ksn_w_binary(void) {
    _setmode(0, _O_BINARY);
    _setmode(1, _O_BINARY);
    _setmode(2, _O_BINARY);
    _fmode = _O_BINARY;
}

static int ksn_w_wsa_ready;
static void ksn_w_wsa(void) {
    if (!ksn_w_wsa_ready) {
        WSADATA d;
        WSAStartup(MAKEWORD(2, 2), &d);
        ksn_w_wsa_ready = 1;
    }
}
static int ksn_w_is_sock(int fd) {
    if (fd <= 2) return 0;
    int t = 0, n = sizeof t;
    return getsockopt((SOCKET)fd, SOL_SOCKET, SO_TYPE, (char *)&t, &n) == 0;
}
static void ksn_w_sockerr(void) {
    switch (WSAGetLastError()) {
    case WSAECONNRESET: errno = 104; break;
    case WSAECONNABORTED: errno = 103; break;
    case WSAEWOULDBLOCK: case WSAETIMEDOUT: errno = 11; break;
    case WSAECONNREFUSED: errno = 111; break;
    case WSAEADDRINUSE: errno = 98; break;
    case WSAEINTR: errno = 4; break;
    case WSAENOTCONN: errno = 107; break;
    default: errno = 5; break;
    }
}
int *ksn_w___errno_location(void) { return _errno(); }
long long ksn_w_write(int fd, const void *p, unsigned long long n) {
    if (n > 0x40000000ULL) n = 0x40000000ULL;
    if (ksn_w_is_sock(fd)) {
        int r = send((SOCKET)fd, (const char *)p, (int)n, 0);
        if (r < 0) ksn_w_sockerr();
        return r;
    }
    return _write(fd, p, (unsigned)n);
}
long long ksn_w_read(int fd, void *p, unsigned long long n) {
    if (n > 0x40000000ULL) n = 0x40000000ULL;
    if (ksn_w_is_sock(fd)) {
        int r = recv((SOCKET)fd, (char *)p, (int)n, 0);
        if (r < 0) ksn_w_sockerr();
        return r;
    }
    return _read(fd, p, (unsigned)n);
}
int ksn_w_close(int fd) {
    if (ksn_w_is_sock(fd)) return closesocket((SOCKET)fd);
    return _close(fd);
}
int ksn_w_socket(int a, int t, int pr) {
    ksn_w_wsa();
    SOCKET s = socket(a, t, pr);
    if (s == INVALID_SOCKET) { ksn_w_sockerr(); return -1; }
    return (int)s;
}
int ksn_w_accept(int fd, void *a, int *l) {
    SOCKET s = accept((SOCKET)fd, (struct sockaddr *)a, l);
    if (s == INVALID_SOCKET) { ksn_w_sockerr(); return -1; }
    return (int)s;
}
int ksn_w_getsockname(int fd, void *a, int *l) { return getsockname((SOCKET)fd, (struct sockaddr *)a, l); }
int ksn_w_dprintf(int fd, const char *fmt, ...) {
    char buf[1024];
    va_list ap;
    va_start(ap, fmt);
    int n = vsnprintf(buf, sizeof buf, fmt, ap);
    va_end(ap);
    if (n < 0) return n;
    if (n >= (int)sizeof buf) n = (int)sizeof buf - 1;
    return (int)_write(fd, buf, (unsigned)n);
}

/* `extern` の動的ロード (`link "lib.dll:名前"`): `LoadLibraryA` / `GetProcAddress`。読めなければ panic と同じ文言で終了コード 101。 */
void *ksn_ext_resolve(const char *lib, const char *sym, void **slot) {
    if (*slot) return *slot;
    HMODULE h = LoadLibraryA(lib);
    if (!h) {
        char m[512];
        snprintf(m, sizeof m, "panic: cannot load the shared library `%s`: error %lu", lib, (unsigned long)GetLastError());
        ksn_rt_diag_panic(m);
    }
    void *p = (void *)GetProcAddress(h, sym);
    if (!p) {
        char m[512];
        snprintf(m, sizeof m, "panic: symbol `%s` was not found in `%s`", sym, lib);
        ksn_rt_diag_panic(m);
    }
    *slot = p;
    return p;
}
#elif !defined(__wasm__)
#include <dlfcn.h>
/* `extern` の動的ロード (`link "ライブラリ:名前"`、3.8): 初回の呼び出しで `dlopen` / `dlsym` して、
 * 関数ポインタを `slot` に覚える。読めなければ、インタプリタと同じ panic の文言で終了コード 101。 */
void *ksn_ext_resolve(const char *lib, const char *sym, void **slot) {
    if (*slot) {
        return *slot;
    }
    void *h = dlopen(lib, RTLD_NOW | RTLD_LOCAL);
    if (!h) {
        char m[512];
        snprintf(m, sizeof m, "panic: cannot load the shared library `%s`: %s", lib, dlerror());
        ksn_rt_diag_panic(m);
    }
    void *p = dlsym(h, sym);
    if (!p) {
        char m[512];
        snprintf(m, sizeof m, "panic: symbol `%s` was not found in `%s`", sym, lib);
        ksn_rt_diag_panic(m);
    }
    *slot = p;
    return p;
}
#else
/* wasm32 には共有ライブラリの読み込みがない。`extern` は wasm32 では下ろさない (ksn の検査が理由を出す) ので、ここには来ない。 */
void *ksn_ext_resolve(const char *lib, const char *sym, void **slot) {
    (void)lib;
    (void)sym;
    (void)slot;
    return 0;
}
#endif


#if defined(__wasm__)
/* wasm32 には libm が無い。LLVM は `llvm.minnum`/`maxnum` (`f64.min`/`max` は NaN の扱いが違う) を、
 * 最適化の度合いや関数の印によって `fmin`/`fmax` の呼び出しに下ろすので、ここで IEEE の minNum/maxNum として定義する
 * (片方が NaN なら他方。±0 は min が -0、max が +0)。 */
double fmin(double a, double b) {
    if (a != a) return b;
    if (b != b) return a;
    if (a == b) return __builtin_signbit(a) ? a : b;
    return a < b ? a : b;
}
double fmax(double a, double b) {
    if (a != a) return b;
    if (b != b) return a;
    if (a == b) return __builtin_signbit(a) ? b : a;
    return a > b ? a : b;
}
#endif

#if defined(__wasm__) && !defined(KSN_WASI)
/* wasm には OS の乱数源が無い (WASI の random_get は未対応)。`sysrt.c` の `ksn_rt_sys_random` と同じ規約で、
 * 失敗 (ENOSYS = 38、ErrorKind の Other = 9) を返す。`std.rand.fill_secure` は Err になり、`Rng.from_entropy` は終了する。
 * ネイティブでは `sysrt.c` の定義を使う (両方をリンクするので、ここでは wasm だけに置く)。 */
i64 ksn_rt_sys_random(unsigned char *p, unsigned long long n, int *e) {
    (void)p;
    (void)n;
    if (!e) __builtin_trap(); /* 致命的な形 (`Rng.from_entropy`): 0 の種で続けない */
    e[0] = 9;
    e[1] = 38;
    return -1;
}
#endif

/* panic と入口の Err の書き出しの上限 (段 1c の PL2。規則は stage0/src/diag.rs と同じで、形は docs/decisions/README.md の 2 章の PL0)。
 * 1 回の実行で書く診断は 1 件。文言は逃がした後で 256 バイトまでにし、文字の境目で切って ` ...[truncated]` を付ける。
 * 逃がすのは制御文字・DEL・C1・bidi・ゼロ幅と不正な UTF-8 で、1 バイトごとに `\xNN` にする。
 * 最初の文言を書き始めたスレッドが書き手になり (atomic xchg)、ほかのスレッドの 2 件目以降は、書き手が書き終えるのを待って固定の 1 行にする。 */
#if defined(_WIN32)
long long ksn_w_write(int fd, const void *p, unsigned long long n);
#define KSN_DIAG_WRITE(p, n) ksn_w_write(2, (p), (n))
#elif defined(__wasm__)
int ksn_write(int fd, const void *p, size_t n);
#define KSN_DIAG_WRITE(p, n) ksn_write(2, (p), (n))
#else
#include <unistd.h>
#define KSN_DIAG_WRITE(p, n) write(2, (p), (n))
#endif

#define KSN_DIAG_CAP 256
static const char ksn_diag_trunc[] = " ...[truncated]";
static const char ksn_diag_suppressed[] = "panic: (a further panic or error message was suppressed)\n";
static int ksn_diag_used;
static int ksn_diag_done;
static KSN_TLS int ksn_diag_mine; /* 0 = 未定、1 = 書き手、2 = 2 件目以降 */
static char ksn_diag_buf[4 * KSN_DIAG_CAP];
static size_t ksn_diag_len;

static void ksn_diag_out(const char *p, size_t n) {
    while (n > 0) {
        long long w = (long long)KSN_DIAG_WRITE(p, n);
        if (w <= 0) {
            return;
        }
        p += w;
        n -= (size_t)w;
    }
}

static int ksn_diag_claim(void) {
    if (ksn_diag_mine == 0) {
        ksn_diag_mine = __atomic_exchange_n(&ksn_diag_used, 1, __ATOMIC_SEQ_CST) ? 2 : 1;
    }
    return ksn_diag_mine == 1;
}

/* `p[0..n)` の先頭の妥当な UTF-8 の 1 文字の長さ (不正なら 0)。`*cp` に符号位置を入れる。 */
static size_t ksn_diag_utf8(const unsigned char *p, size_t n, uint32_t *cp) {
    unsigned char b = p[0];
    size_t len;
    unsigned char lo = 0x80, hi = 0xbf;
    if (b < 0x80) {
        *cp = b;
        return 1;
    } else if (b >= 0xc2 && b <= 0xdf) {
        len = 2;
        *cp = b & 0x1f;
    } else if (b >= 0xe0 && b <= 0xef) {
        len = 3;
        *cp = b & 0x0f;
        if (b == 0xe0) lo = 0xa0;
        if (b == 0xed) hi = 0x9f;
    } else if (b >= 0xf0 && b <= 0xf4) {
        len = 4;
        *cp = b & 0x07;
        if (b == 0xf0) lo = 0x90;
        if (b == 0xf4) hi = 0x8f;
    } else {
        return 0;
    }
    if (n < len || p[1] < lo || p[1] > hi) {
        return 0;
    }
    for (size_t i = 1; i < len; i++) {
        if (i > 1 && (p[i] < 0x80 || p[i] > 0xbf)) {
            return 0;
        }
        *cp = (*cp << 6) | (p[i] & 0x3f);
    }
    return len;
}

static int ksn_diag_must_escape(uint32_t u) {
    return u < 0x20 || u == 0x7f || (u >= 0x80 && u <= 0x9f) || u == 0x061c || (u >= 0x200b && u <= 0x200f) || (u >= 0x202a && u <= 0x202e) || u == 0x2060 ||
           (u >= 0x2066 && u <= 0x2069) || u == 0xfeff;
}

/* `kind: <逃がした文言>\n` を書く。 */
static void ksn_diag_line(const char *kind, const unsigned char *p, size_t n) {
    char out[64 + KSN_DIAG_CAP + sizeof ksn_diag_trunc + 1];
    size_t o = 0, k = strlen(kind);
    if (k > 60) k = 60;
    memcpy(out, kind, k);
    o = k;
    out[o++] = ':';
    out[o++] = ' ';
    size_t used = 0, i = 0;
    static const char hx[] = "0123456789abcdef";
    while (i < n) {
        char piece[16];
        size_t pl = 0;
        uint32_t cp = 0;
        size_t len = ksn_diag_utf8(p + i, n - i, &cp);
        if (len == 0 || ksn_diag_must_escape(cp)) {
            size_t m = len ? len : 1;
            for (size_t j = 0; j < m; j++) {
                piece[pl++] = '\\';
                piece[pl++] = 'x';
                piece[pl++] = hx[p[i + j] >> 4];
                piece[pl++] = hx[p[i + j] & 15];
            }
            i += m;
        } else {
            memcpy(piece, p + i, len);
            pl = len;
            i += len;
        }
        if (used + pl > KSN_DIAG_CAP) {
            memcpy(out + o, ksn_diag_trunc, sizeof ksn_diag_trunc - 1);
            o += sizeof ksn_diag_trunc - 1;
            break;
        }
        memcpy(out + o, piece, pl);
        o += pl;
        used += pl;
    }
    out[o++] = '\n';
    ksn_diag_out(out, o);
}

/* panic の文言の一部 (`eprint`) をためる。書き手でなければ捨てる。 */
void ksn_rt_diag_put(const char *p, size_t n) {
    if (!ksn_diag_claim()) {
        return;
    }
    size_t room = sizeof ksn_diag_buf - ksn_diag_len;
    if (n > room) n = room;
    memcpy(ksn_diag_buf + ksn_diag_len, p, n);
    ksn_diag_len += n;
}

/* ためた文言を `kind` の 1 行として書く (`panic` なら頭の `panic: ` を除いて数える。末尾の改行は除く)。終わらない。 */
void ksn_rt_diag_end(const char *kind) {
    if (!ksn_diag_claim()) {
        while (!__atomic_load_n(&ksn_diag_done, __ATOMIC_SEQ_CST)) {
        }
        ksn_diag_out(ksn_diag_suppressed, sizeof ksn_diag_suppressed - 1);
        return;
    }
    const unsigned char *b = (const unsigned char *)ksn_diag_buf;
    size_t n = ksn_diag_len;
    if (n > 0 && b[n - 1] == '\n') n--;
    if (strncmp(kind, "panic", 6) == 0 && n >= 7 && memcmp(b, "panic: ", 7) == 0) {
        b += 7;
        n -= 7;
    }
    ksn_diag_line(kind, b, n);
    ksn_diag_len = 0;
    __atomic_store_n(&ksn_diag_done, 1, __ATOMIC_SEQ_CST);
}

/* `eprint` で文言を書いた後の終わり (`abort`)。文言が無ければ何も書かない。 */
void ksn_rt_diag_abort(void) {
    /* VM と同じに、文言を書いていない (ためていない) abort は何も書かない。 */
    if (ksn_diag_mine == 2 || (ksn_diag_mine == 1 && ksn_diag_len > 0)) {
        ksn_rt_diag_end("panic");
    }
    exit(101);
}

/* 固定の文言 (`panic: ...\n` の形の NUL で終わる文字列) で panic する。 */
void ksn_rt_diag_panic(const char *msg) {
    ksn_rt_diag_put(msg, strlen(msg));
    ksn_rt_diag_end("panic");
    exit(101);
}

/* `a` に `b` を続けた文言で panic する (`b` は strerror などの NUL で終わる文字列)。 */
void ksn_rt_diag_panic2(const char *a, const char *b) {
    ksn_rt_diag_put(a, strlen(a));
    ksn_rt_diag_put(b, strlen(b));
    ksn_rt_diag_end("panic");
    exit(101);
}

/* 長さ `n` の文言で panic する (Op::Panic の文言は利用者の文字列リテラルで NUL を含みうるので strlen で測らない)。 */
void ksn_rt_diag_panic_n(const char *msg, size_t n) {
    ksn_rt_diag_put(msg, n);
    ksn_rt_diag_end("panic");
    exit(101);
}

/* 長さ `n` の `msg` に `: <値>` を続けた panic (値は 10 進。`is_unsigned` なら符号なしで読む)。 */
void ksn_rt_diag_panic_num(const char *msg, size_t n, long long v, int is_unsigned) {
    char num[32];
    if (is_unsigned) {
        snprintf(num, sizeof num, ": %llu", (unsigned long long)v);
    } else {
        snprintf(num, sizeof num, ": %lld", v);
    }
    ksn_rt_diag_put(msg, n);
    ksn_rt_diag_panic2("", num);
}

void ksn_rt_diag_panic_index(unsigned long long len, unsigned long long ix) {
    char m[96];
    snprintf(m, sizeof m, "panic: index out of bounds: the len is %llu but the index is %llu", len, ix);
    ksn_rt_diag_panic(m);
}
