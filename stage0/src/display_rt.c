/* std.display の実行時 (段 2a の EF16、Q14)。ウィンドウ・入力・IME・クリップボード・カーソル (SDL3)、画面なしの GPU 描画
 * (wgpu-native)、文字の成形とラスタ化 (HarfBuzz と FreeType)、PNG の書き出し (自前) を、std/display.ksnl の extern
 * (`link "ksn_rt_display_*"`) に平坦な C の関数として出す。ui の C の橋 (ui/kasane/native の ksnui_*.c) をまとめて移したもの。
 *
 * 置き方: build.rs がこのファイルをビットコードにして埋め込み、ネイティブは IR に `@ksn_rt_display_` があるときだけ一緒に
 * 最適化してつなぐ (sysrt.c と同じ)。VM は build.rs が作った共有ライブラリ (`libksn_display.so`) を ksn が memfd に書き出して
 * dlopen する (ffi.rs の display_lib)。
 *
 * 外部ライブラリは、初めて要るときに系の名前で dlopen する (libSDL3.so.0・libwgpu_native.so・libfreetype.so.6・
 * libharfbuzz.so.0。std.tls が libssl.so.3 を名前で引くのと同じ形。vulkan は wgpu-native が自分で引く)。そのため見出し
 * (SDL3・webgpu.h・FreeType・HarfBuzz) は使わず、使う型と関数の型だけをここで宣言する。ksn のビルドにそれらの開発ファイルは
 * 要らず、実行ファイルもそれらを DT_NEEDED に持たない。開けなければ作る関数が NULL・失敗を返し、panic しない。
 * wgpu の型は webgpu.h (wgpu-native v29.0.1.1、webgpu-headers。Copyright 2019-2023 WebGPU-Native developers、
 * SPDX-License-Identifier: BSD-3-Clause) から、使うものだけを写した。版を変えるときはここも写し直す。
 *
 * 文字列の引数は長さつきで受け、要るところで NUL 終端の写しを作る。切れ端の長さ (rgba・画素・出力の先) は std の側が
 * 確かめてから呼ぶか、上限をここへ渡す。状態 (SDL の初期化・GPU の装置・フォントのキャッシュ) は大域で、std の安全な
 * API として複数のスレッドから呼べるので、Linux の入口はどれも 1 本の mutex (g_display_mu) で直列化する (sysrt.c の
 * ksn_dl_mu と同じ形。Linux 以外の実体は状態を持たない)。GPU の装置は 1 つだけで、使っている間の 2 つ目の作成は NULL を返す。 */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* std.display.Event (layout c) と同じ並び。 */
typedef struct ksn_display_Event {
    int32_t event_type;
    int32_t key;
    int32_t mods;
    float x;
    float y;
    float wheel_x;
    float wheel_y;
    int32_t w;
    int32_t h;
    int32_t cursor;
    uint32_t text_off;
    uint32_t text_len;
} ksn_display_Event;

/* std.display.Rect・GlyphQuad・ShapedGlyph (layout c) と同じ並び。 */
typedef struct ksn_display_Rect {
    float x, y, w, h;
    float r;
    float cr, cg, cb, ca;
} ksn_display_Rect;

typedef struct ksn_display_GlyphQuad {
    float x, y, w, h;
    float u0, v0, u1, v1;
    float cr, cg, cb, ca;
} ksn_display_GlyphQuad;

typedef struct ksn_display_ShapedGlyph {
    uint32_t glyph_id;
    uint32_t cluster;
    float x_advance;
    float y_advance;
    float x_offset;
    float y_offset;
} ksn_display_ShapedGlyph;

enum {
    EV_QUIT = 1,
    EV_KEY_DOWN = 2,
    EV_KEY_UP = 3,
    EV_POINTER_DOWN = 4,
    EV_POINTER_UP = 5,
    EV_POINTER_MOVE = 6,
    EV_WHEEL = 7,
    EV_RESIZE = 8,
    EV_TEXT_INPUT = 9,
    EV_IME_COMPOSITION = 11
};

/* 長さつきの文字列の NUL 終端の写し (free で返す)。 */
static char *dup_n(const uint8_t *p, size_t n) {
    if (!p && n) return NULL;
    char *s = (char *)malloc(n + 1);
    if (!s) return NULL;
    if (n) memcpy(s, p, n);
    s[n] = '\0';
    return s;
}

/* ---------------------------------------------------------------- PNG (外部ライブラリなし。どの OS でも使える) */
/* zlib (ストアド deflate ブロック) + PNG。libpng に依存させない最小実装。 */

static void put_be32(uint8_t *p, uint32_t v) {
    p[0] = (uint8_t)(v >> 24);
    p[1] = (uint8_t)(v >> 16);
    p[2] = (uint8_t)(v >> 8);
    p[3] = (uint8_t)v;
}

static uint32_t crc32_update(uint32_t crc, const uint8_t *data, size_t len) {
    static uint32_t table[256];
    static int table_init = 0;
    if (!table_init) {
        for (uint32_t i = 0; i < 256; i++) {
            uint32_t c = i;
            for (int j = 0; j < 8; j++)
                c = (c & 1) ? (0xEDB88320u ^ (c >> 1)) : (c >> 1);
            table[i] = c;
        }
        table_init = 1;
    }
    for (size_t i = 0; i < len; i++)
        crc = table[(crc ^ data[i]) & 0xFF] ^ (crc >> 8);
    return crc;
}

/* 1 チャンク書き出し (長さ+種別+データ+CRC)。 */
static int png_write_chunk(FILE *f, const char *type, const uint8_t *data, size_t data_len) {
    uint8_t header[8];
    put_be32(header, (uint32_t)data_len);
    memcpy(header + 4, type, 4);
    if (fwrite(header, 1, 8, f) != 8) return 1;
    if (data_len && fwrite(data, 1, data_len, f) != data_len) return 1;
    uint32_t crc = 0xFFFFFFFFu;
    crc = crc32_update(crc, (const uint8_t *)type, 4);
    if (data_len) crc = crc32_update(crc, data, data_len);
    crc ^= 0xFFFFFFFFu;
    uint8_t crcb[4];
    put_be32(crcb, crc);
    return fwrite(crcb, 1, 4, f) != 4;
}

/* deflate ストアドブロックを出力 (BFINAL=最終か, data/len)。1 バイトヘッダ + LEN(2, LE) + NLEN(2, LE) + 生データ。 */
static size_t deflate_stored_block(uint8_t *out, int final, const uint8_t *data, size_t len) {
    size_t p = 0;
    out[p++] = (uint8_t)(final ? 0x01 : 0x00); /* BFINAL + BTYPE=00 (stored) */
    out[p++] = (uint8_t)(len & 0xFF);
    out[p++] = (uint8_t)((len >> 8) & 0xFF);
    out[p++] = (uint8_t)((~len) & 0xFF);
    out[p++] = (uint8_t)((~len >> 8) & 0xFF);
    if (len) {
        memcpy(out + p, data, len);
        p += len;
    }
    return p;
}

#if defined(_WIN32)
#include <windows.h>
#include <wchar.h>
/* Windows の fopen は ANSI のコードページで読むので、UTF-8 のパスを UTF-16 にして _wfopen で開く (sysrt.c と同じ)。 */
static FILE *open_write(const char *path) {
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, NULL, 0);
    if (n <= 0) return NULL;
    wchar_t *w = (wchar_t *)malloc((size_t)n * sizeof(wchar_t));
    if (!w) return NULL;
    MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, w, n);
    FILE *f = _wfopen(w, L"wb");
    free(w);
    return f;
}
#else
static FILE *open_write(const char *path) { return fopen(path, "wb"); }
#endif

/* RGBA8 (w*h*4 バイト。長さは std が確かめる) を PNG (8 bit RGBA、無圧縮 deflate) で path に書く。成功で 0。 */
int32_t ksn_rt_display_png_write(const uint8_t *path, size_t path_len, int32_t w, int32_t h, const uint8_t *rgba) {
    if (!path || w <= 0 || h <= 0 || !rgba) return 1;
    char *cpath = dup_n(path, path_len);
    if (!cpath) return 1;
    FILE *f = open_write(cpath);
    free(cpath);
    if (!f) return 1;
    int ret = 1;
    uint8_t *filtered = NULL;
    uint8_t *idat = NULL;
    uint8_t *block = NULL;

    static const uint8_t sig[8] = {0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A};
    if (fwrite(sig, 1, 8, f) != 8) goto end;

    /* IHDR */
    {
        uint8_t ihdr[13];
        put_be32(ihdr, (uint32_t)w);
        put_be32(ihdr + 4, (uint32_t)h);
        ihdr[8] = 8;
        ihdr[9] = 6;
        ihdr[10] = 0;
        ihdr[11] = 0;
        ihdr[12] = 0;
        if (png_write_chunk(f, "IHDR", ihdr, 13)) goto end;
    }

    /* IDAT: 各行の先頭にフィルタバイト (0x00=なし) を入れた zlib (ストアド deflate ブロック) + adler32 を 1 つの IDAT チャンクにする。 */
    {
        size_t row_stride = (size_t)w * 4;
        size_t filtered_len = ((size_t)h) * (1 + row_stride);
        filtered = (uint8_t *)malloc(filtered_len);
        block = (uint8_t *)malloc(65535 + 5);
        if (!filtered || !block) goto end;
        for (int32_t y = 0; y < h; y++) {
            uint8_t *row = filtered + (size_t)y * (1 + row_stride);
            row[0] = 0; /* フィルタ: なし */
            memcpy(row + 1, rgba + (size_t)y * row_stride, row_stride);
        }

        size_t idat_cap = 0, idat_len = 0;
        int idat_ok = 1;
#define IDAT_APPEND(p, n)                                       \
    do {                                                        \
        if (idat_len + (n) > idat_cap) {                        \
            size_t nc = idat_cap ? idat_cap * 2 : 4096;         \
            while (nc < idat_len + (n)) nc *= 2;                \
            uint8_t *np = (uint8_t *)realloc(idat, nc);         \
            if (!np) {                                          \
                idat_ok = 0;                                    \
                break;                                          \
            }                                                   \
            idat = np;                                          \
            idat_cap = nc;                                      \
        }                                                       \
        memcpy(idat + idat_len, (p), (n));                      \
        idat_len += (n);                                        \
    } while (0)

        /* Adler-32: 2 つのレジスタ (s1, s2)。 */
        uint32_t adler1 = 1;
        uint32_t adler2 = 0;
        uint8_t zlib_header[2] = {0x78, 0x01};
        IDAT_APPEND(zlib_header, 2);

        size_t off = 0;
        while (idat_ok && off < filtered_len) {
            size_t chunk = filtered_len - off;
            if (chunk > 65535) chunk = 65535;
            int final = (off + chunk >= filtered_len) ? 1 : 0;
            size_t blen = deflate_stored_block(block, final ? 1 : 0, filtered + off, chunk);
            IDAT_APPEND(block, blen);
            for (size_t i = 0; i < chunk; i++) {
                adler1 = (adler1 + filtered[off + i]) % 65521u;
                adler2 = (adler2 + adler1) % 65521u;
            }
            off += chunk;
        }
        if (idat_ok) {
            uint8_t adler_buf[4];
            put_be32(adler_buf, (adler2 << 16) | adler1);
            IDAT_APPEND(adler_buf, 4);
        }
#undef IDAT_APPEND
        if (!idat_ok || !idat || png_write_chunk(f, "IDAT", idat, idat_len)) goto end;
    }

    /* IEND */
    if (png_write_chunk(f, "IEND", NULL, 0)) goto end;

    ret = 0;
end:
    free(filtered);
    free(idat);
    free(block);
    if (fclose(f) != 0) ret = 1;
    return ret;
}

#if defined(__linux__)
#include <dlfcn.h>
#include <pthread.h>

/* 入口の直列化。関数の頭で DISPLAY_LOCK() と書くと、どの return でも抜けるときに外れる (clang・gcc の cleanup)。 */
static pthread_mutex_t g_display_mu = PTHREAD_MUTEX_INITIALIZER;
static void display_unlock(int *unused) {
    (void)unused;
    pthread_mutex_unlock(&g_display_mu);
}
#define DISPLAY_LOCK()                     \
    pthread_mutex_lock(&g_display_mu);     \
    int display_guard_ __attribute__((cleanup(display_unlock))) = 0; \
    (void)display_guard_

/* 系の共有ライブラリを名前で開く (同じプロセスで 1 度だけ。開けなければ以後も NULL)。 */
static void *open_lib(const char *name, void **slot, int *tried) {
    if (!*tried) {
        *tried = 1;
        *slot = dlopen(name, RTLD_NOW | RTLD_LOCAL);
    }
    return *slot;
}

/* `n` を関数ポインタの変数 `n` に引く (POSIX の dlsym の書き方)。1 つでも無ければ 0。 */
#define DECL_FN(ret, n, args) static ret(*n) args;
#define LOAD_FN(ret, n, args) ok = ok && ((*(void **)(&n) = dlsym(h, #n)) != NULL);

/* ================================================================ SDL3 (窓・入力) */
typedef struct SdlRect {
    int x, y, w, h;
} SdlRect;

/* SDL3 の事象のうち使う型 (SDL_events.h の並び。共用体は 128 バイト)。 */
typedef struct SdlKeyboardEvent {
    uint32_t type, reserved;
    uint64_t timestamp;
    uint32_t windowID, which, scancode, key;
    uint16_t mod, raw;
    bool down, repeat;
} SdlKeyboardEvent;
typedef struct SdlMouseButtonEvent {
    uint32_t type, reserved;
    uint64_t timestamp;
    uint32_t windowID, which;
    uint8_t button;
    bool down;
    uint8_t clicks, padding;
    float x, y;
} SdlMouseButtonEvent;
typedef struct SdlMouseMotionEvent {
    uint32_t type, reserved;
    uint64_t timestamp;
    uint32_t windowID, which, state;
    float x, y, xrel, yrel;
} SdlMouseMotionEvent;
typedef struct SdlMouseWheelEvent {
    uint32_t type, reserved;
    uint64_t timestamp;
    uint32_t windowID, which;
    float x, y;
} SdlMouseWheelEvent;
typedef struct SdlWindowEvent {
    uint32_t type, reserved;
    uint64_t timestamp;
    uint32_t windowID;
    int32_t data1, data2;
} SdlWindowEvent;
typedef struct SdlTextInputEvent {
    uint32_t type, reserved;
    uint64_t timestamp;
    uint32_t windowID;
    const char *text;
} SdlTextInputEvent;
typedef struct SdlTextEditingEvent {
    uint32_t type, reserved;
    uint64_t timestamp;
    uint32_t windowID;
    const char *text;
    int32_t start, length;
} SdlTextEditingEvent;
typedef union SdlEvent {
    uint32_t type;
    SdlKeyboardEvent key;
    SdlMouseButtonEvent button;
    SdlMouseMotionEvent motion;
    SdlMouseWheelEvent wheel;
    SdlWindowEvent window;
    SdlTextInputEvent text;
    SdlTextEditingEvent edit;
    uint8_t padding[128];
} SdlEvent;
_Static_assert(sizeof(SdlEvent) == 128, "SDL_Event は 128 バイト");
_Static_assert(offsetof(SdlKeyboardEvent, key) == 28 && offsetof(SdlKeyboardEvent, mod) == 32, "SDL_KeyboardEvent");
_Static_assert(offsetof(SdlMouseButtonEvent, x) == 28 && offsetof(SdlMouseMotionEvent, x) == 28, "SDL_Mouse*Event");
_Static_assert(offsetof(SdlMouseWheelEvent, x) == 24 && offsetof(SdlWindowEvent, data1) == 20, "SDL_MouseWheelEvent・SDL_WindowEvent");
_Static_assert(offsetof(SdlTextEditingEvent, text) == 24 && offsetof(SdlTextEditingEvent, start) == 32, "SDL_TextEditingEvent");

#define SDL_INIT_VIDEO 0x00000020u
#define SDL_WINDOW_HIDDEN 0x0000000000000008ull
#define SDL_WINDOW_RESIZABLE 0x0000000000000020ull
#define SDL_EVENT_QUIT 0x100u
#define SDL_EVENT_WINDOW_RESIZED 0x206u
#define SDL_EVENT_KEY_DOWN 0x300u
#define SDL_EVENT_KEY_UP 0x301u
#define SDL_EVENT_TEXT_EDITING 0x302u
#define SDL_EVENT_TEXT_INPUT 0x303u
#define SDL_EVENT_MOUSE_MOTION 0x400u
#define SDL_EVENT_MOUSE_BUTTON_DOWN 0x401u
#define SDL_EVENT_MOUSE_BUTTON_UP 0x402u
#define SDL_EVENT_MOUSE_WHEEL 0x403u

#define SDL_FNS(X)                                                        \
    X(bool, SDL_Init, (uint32_t))                                         \
    X(void *, SDL_CreateWindow, (const char *, int, int, uint64_t))       \
    X(void, SDL_DestroyWindow, (void *))                                  \
    X(bool, SDL_PollEvent, (SdlEvent *))                                  \
    X(bool, SDL_SetTextInputArea, (void *, const SdlRect *, int))         \
    X(bool, SDL_StartTextInput, (void *))                                 \
    X(bool, SDL_StopTextInput, (void *))                                  \
    X(float, SDL_GetWindowDisplayScale, (void *))                         \
    X(char *, SDL_GetClipboardText, (void))                               \
    X(void, SDL_free, (void *))                                           \
    X(bool, SDL_SetClipboardText, (const char *))                         \
    X(void *, SDL_CreateSystemCursor, (int))                              \
    X(bool, SDL_SetCursor, (void *))
SDL_FNS(DECL_FN)

/* SDL を開いて初期化する。複数回呼んでも安全。使えれば 1。 */
static int sdl_ready(void) {
    static int state = 0; /* 0: まだ、1: 使える、-1: 使えない */
    static void *lib = NULL;
    static int tried = 0;
    if (state != 0) return state > 0;
    void *h = open_lib("libSDL3.so.0", &lib, &tried);
    int ok = h != NULL;
    if (ok) {
        SDL_FNS(LOAD_FN)
    }
    state = (ok && SDL_Init(SDL_INIT_VIDEO)) ? 1 : -1;
    return state > 0;
}

void *ksn_rt_display_window_create(const uint8_t *title, size_t title_len, int32_t w, int32_t h) {
    DISPLAY_LOCK();
    if (!sdl_ready()) return NULL;
    char *t = dup_n(title, title_len);
    if (!t) return NULL;
    void *win = SDL_CreateWindow(t, (int)w, (int)h, SDL_WINDOW_RESIZABLE | SDL_WINDOW_HIDDEN);
    free(t);
    return win;
}

void ksn_rt_display_window_destroy(void *win) {
    DISPLAY_LOCK();
    if (!win || !sdl_ready()) return;
    SDL_DestroyWindow(win);
}

/* 滞っている事象を最大 cap 件まで out に書き、pool (pool_cap バイト) に UTF-8 の文字列を NUL 区切りでまとめて書く。返り値は書いた件数。 */
size_t ksn_rt_display_poll_events(void *win, ksn_display_Event *out, size_t cap, uint8_t *pool, size_t pool_cap) {
    DISPLAY_LOCK();
    (void)win;
    if (!sdl_ready() || !out) return 0;
    size_t n = 0;
    size_t pool_off = 0;
    SdlEvent ev;
    while (n < cap && SDL_PollEvent(&ev)) {
        ksn_display_Event *e = &out[n];
        memset(e, 0, sizeof(*e));
        switch (ev.type) {
        case SDL_EVENT_QUIT:
            e->event_type = EV_QUIT;
            break;
        case SDL_EVENT_KEY_DOWN:
        case SDL_EVENT_KEY_UP:
            e->event_type = ev.type == SDL_EVENT_KEY_DOWN ? EV_KEY_DOWN : EV_KEY_UP;
            e->key = (int32_t)ev.key.key;
            e->mods = (int32_t)ev.key.mod;
            break;
        case SDL_EVENT_MOUSE_BUTTON_DOWN:
        case SDL_EVENT_MOUSE_BUTTON_UP:
            e->event_type = ev.type == SDL_EVENT_MOUSE_BUTTON_DOWN ? EV_POINTER_DOWN : EV_POINTER_UP;
            e->x = ev.button.x;
            e->y = ev.button.y;
            e->key = (int32_t)ev.button.button;
            break;
        case SDL_EVENT_MOUSE_MOTION:
            e->event_type = EV_POINTER_MOVE;
            e->x = ev.motion.x;
            e->y = ev.motion.y;
            break;
        case SDL_EVENT_MOUSE_WHEEL:
            e->event_type = EV_WHEEL;
            e->wheel_x = ev.wheel.x;
            e->wheel_y = ev.wheel.y;
            break;
        case SDL_EVENT_WINDOW_RESIZED:
            e->event_type = EV_RESIZE;
            e->w = ev.window.data1;
            e->h = ev.window.data2;
            break;
        case SDL_EVENT_TEXT_INPUT:
        case SDL_EVENT_TEXT_EDITING: {
            const char *s = ev.type == SDL_EVENT_TEXT_INPUT ? ev.text.text : ev.edit.text;
            size_t len = s ? strlen(s) : 0;
            if (pool && pool_off + len + 1 <= pool_cap) {
                memcpy(pool + pool_off, s ? s : "", len + 1);
                e->event_type = ev.type == SDL_EVENT_TEXT_INPUT ? EV_TEXT_INPUT : EV_IME_COMPOSITION;
                e->text_off = (uint32_t)pool_off;
                e->text_len = (uint32_t)len;
                if (ev.type == SDL_EVENT_TEXT_EDITING) e->cursor = ev.edit.start;
                pool_off += len + 1;
            }
            break;
        }
        default:
            break;
        }
        if (e->event_type != 0 || ev.type == SDL_EVENT_TEXT_INPUT || ev.type == SDL_EVENT_TEXT_EDITING) {
            n++;
        }
    }
    return n;
}

void ksn_rt_display_text_input_start(void *win, int32_t x, int32_t y, int32_t w, int32_t h) {
    DISPLAY_LOCK();
    if (!win || !sdl_ready()) return;
    SdlRect rect = {x, y, w, h};
    SDL_SetTextInputArea(win, &rect, 0);
    SDL_StartTextInput(win);
}

void ksn_rt_display_text_input_stop(void *win) {
    DISPLAY_LOCK();
    if (!win || !sdl_ready()) return;
    SDL_StopTextInput(win);
}

float ksn_rt_display_display_scale(void *win) {
    DISPLAY_LOCK();
    if (!win || !sdl_ready()) return 1.0f;
    float scale = SDL_GetWindowDisplayScale(win);
    return scale > 0.0f ? scale : 1.0f;
}

/* クリップボードの UTF-8 を buf (cap バイト) に書く。返り値は書いた長さ (終端の '\0' は含まず)。 */
size_t ksn_rt_display_clipboard_get(void *win, uint8_t *buf, size_t cap) {
    DISPLAY_LOCK();
    (void)win;
    if (!buf || cap == 0) return 0;
    buf[0] = '\0';
    if (!sdl_ready()) return 0;
    char *text = SDL_GetClipboardText();
    if (!text) return 0;
    size_t len = strlen(text);
    if (len > cap - 1) len = cap - 1;
    memcpy(buf, text, len);
    buf[len] = '\0';
    SDL_free(text);
    return len;
}

bool ksn_rt_display_clipboard_set(void *win, const uint8_t *text, size_t len) {
    DISPLAY_LOCK();
    (void)win;
    if (!sdl_ready()) return false;
    char *t = dup_n(text, len);
    if (!t) return false;
    bool ok = SDL_SetClipboardText(t);
    free(t);
    return ok;
}

/* カーソルの形状。shape は SDL_SystemCursor の値。 */
bool ksn_rt_display_cursor_set(void *win, int32_t shape) {
    DISPLAY_LOCK();
    (void)win;
    /* 形ごとに 1 つだけ作って使い回す (呼ぶたびに作ると解放されずに溜まる)。SDL_SystemCursor は 20 個より少ない。 */
    static void *cursors[32];
    if (shape < 0 || shape >= 32 || !sdl_ready()) return false;
    if (!cursors[shape]) cursors[shape] = SDL_CreateSystemCursor((int)shape);
    if (!cursors[shape]) return false;
    return SDL_SetCursor(cursors[shape]);
}

/* ================================================================ wgpu-native (画面なしの GPU 描画) */
/* webgpu.h (v29.0.1.1) から使う型だけを写した。列挙は uint32_t で持ち、使う値だけを名前にする。 */
typedef uint64_t WGPUFlags;
typedef uint32_t WGPUBool;
typedef struct WGPUInstanceImpl *WGPUInstance;
typedef struct WGPUAdapterImpl *WGPUAdapter;
typedef struct WGPUDeviceImpl *WGPUDevice;
typedef struct WGPUQueueImpl *WGPUQueue;
typedef struct WGPUBufferImpl *WGPUBuffer;
typedef struct WGPUTextureImpl *WGPUTexture;
typedef struct WGPUTextureViewImpl *WGPUTextureView;
typedef struct WGPUSamplerImpl *WGPUSampler;
typedef struct WGPUBindGroupLayoutImpl *WGPUBindGroupLayout;
typedef struct WGPUBindGroupImpl *WGPUBindGroup;
typedef struct WGPUShaderModuleImpl *WGPUShaderModule;
typedef struct WGPUPipelineLayoutImpl *WGPUPipelineLayout;
typedef struct WGPURenderPipelineImpl *WGPURenderPipeline;
typedef struct WGPUCommandEncoderImpl *WGPUCommandEncoder;
typedef struct WGPUCommandBufferImpl *WGPUCommandBuffer;
typedef struct WGPURenderPassEncoderImpl *WGPURenderPassEncoder;

typedef struct WGPUStringView {
    char const *data;
    size_t length;
} WGPUStringView;
typedef struct WGPUChainedStruct {
    struct WGPUChainedStruct *next;
    uint32_t sType;
} WGPUChainedStruct;
typedef struct WGPUFuture {
    uint64_t id;
} WGPUFuture;

#define WGPUSType_ShaderSourceWGSL 0x00000002u
#define WGPUCallbackMode_AllowProcessEvents 0x00000002u
static const WGPUFlags WGPUBufferUsage_MapRead = 0x1, WGPUBufferUsage_MapWrite = 0x2, WGPUBufferUsage_CopySrc = 0x4,
                       WGPUBufferUsage_CopyDst = 0x8, WGPUBufferUsage_Vertex = 0x20;
static const WGPUFlags WGPUMapMode_Read = 0x1;
static const WGPUFlags WGPUTextureUsage_CopySrc = 0x1, WGPUTextureUsage_CopyDst = 0x2, WGPUTextureUsage_TextureBinding = 0x4,
                       WGPUTextureUsage_RenderAttachment = 0x10;
static const WGPUFlags WGPUShaderStage_Fragment = 0x2;
static const WGPUFlags WGPUColorWriteMask_All = 0xF;
#define WGPU_DEPTH_SLICE_UNDEFINED (UINT32_MAX)
#define WGPUAddressMode_ClampToEdge 0x00000001u
#define WGPUBlendFactor_One 0x00000002u
#define WGPUBlendFactor_SrcAlpha 0x00000005u
#define WGPUBlendFactor_OneMinusSrcAlpha 0x00000006u
#define WGPUBlendOperation_Add 0x00000001u
#define WGPUFilterMode_Linear 0x00000002u
#define WGPULoadOp_Load 0x00000001u
#define WGPULoadOp_Clear 0x00000002u
#define WGPUMipmapFilterMode_Linear 0x00000002u
#define WGPUPrimitiveTopology_TriangleList 0x00000004u
#define WGPUSamplerBindingType_Filtering 0x00000002u
#define WGPUStoreOp_Store 0x00000001u
#define WGPUTextureDimension_2D 0x00000002u
#define WGPUTextureFormat_R8Unorm 0x00000001u
#define WGPUTextureFormat_RGBA8Unorm 0x00000016u
#define WGPUTextureSampleType_Float 0x00000002u
#define WGPUTextureViewDimension_2D 0x00000002u
#define WGPUVertexFormat_Float32 0x0000001Cu
#define WGPUVertexStepMode_Vertex 0x00000001u

typedef void (*WGPUBufferMapCallback)(uint32_t status, WGPUStringView message, void *userdata1, void *userdata2);
typedef void (*WGPURequestAdapterCallback)(uint32_t status, WGPUAdapter adapter, WGPUStringView message, void *userdata1, void *userdata2);
typedef void (*WGPURequestDeviceCallback)(uint32_t status, WGPUDevice device, WGPUStringView message, void *userdata1, void *userdata2);
typedef void (*WGPUUncapturedErrorCallback)(WGPUDevice const *device, uint32_t type, WGPUStringView message, void *userdata1, void *userdata2);
typedef void (*WGPUDeviceLostCallback)(WGPUDevice const *device, uint32_t reason, WGPUStringView message, void *userdata1, void *userdata2);

typedef struct WGPUBufferDescriptor {
    WGPUChainedStruct *nextInChain;
    WGPUStringView label;
    WGPUFlags usage;
    uint64_t size;
    WGPUBool mappedAtCreation;
} WGPUBufferDescriptor;
typedef struct WGPUBufferMapCallbackInfo {
    WGPUChainedStruct *nextInChain;
    uint32_t mode;
    WGPUBufferMapCallback callback;
    void *userdata1;
    void *userdata2;
} WGPUBufferMapCallbackInfo;
typedef struct WGPURequestAdapterCallbackInfo {
    WGPUChainedStruct *nextInChain;
    uint32_t mode;
    WGPURequestAdapterCallback callback;
    void *userdata1;
    void *userdata2;
} WGPURequestAdapterCallbackInfo;
typedef struct WGPURequestDeviceCallbackInfo {
    WGPUChainedStruct *nextInChain;
    uint32_t mode;
    WGPURequestDeviceCallback callback;
    void *userdata1;
    void *userdata2;
} WGPURequestDeviceCallbackInfo;
typedef struct WGPUUncapturedErrorCallbackInfo {
    WGPUChainedStruct *nextInChain;
    WGPUUncapturedErrorCallback callback;
    void *userdata1;
    void *userdata2;
} WGPUUncapturedErrorCallbackInfo;
typedef struct WGPUDeviceLostCallbackInfo {
    WGPUChainedStruct *nextInChain;
    uint32_t mode;
    WGPUDeviceLostCallback callback;
    void *userdata1;
    void *userdata2;
} WGPUDeviceLostCallbackInfo;
typedef struct WGPUQueueDescriptor {
    WGPUChainedStruct *nextInChain;
    WGPUStringView label;
} WGPUQueueDescriptor;
typedef struct WGPUDeviceDescriptor {
    WGPUChainedStruct *nextInChain;
    WGPUStringView label;
    size_t requiredFeatureCount;
    void const *requiredFeatures;
    void const *requiredLimits;
    WGPUQueueDescriptor defaultQueue;
    WGPUDeviceLostCallbackInfo deviceLostCallbackInfo;
    WGPUUncapturedErrorCallbackInfo uncapturedErrorCallbackInfo;
} WGPUDeviceDescriptor;
typedef struct WGPUExtent3D {
    uint32_t width;
    uint32_t height;
    uint32_t depthOrArrayLayers;
} WGPUExtent3D;
typedef struct WGPUOrigin3D {
    uint32_t x;
    uint32_t y;
    uint32_t z;
} WGPUOrigin3D;
typedef struct WGPUTextureDescriptor {
    WGPUChainedStruct *nextInChain;
    WGPUStringView label;
    WGPUFlags usage;
    uint32_t dimension;
    WGPUExtent3D size;
    uint32_t format;
    uint32_t mipLevelCount;
    uint32_t sampleCount;
    size_t viewFormatCount;
    uint32_t const *viewFormats;
} WGPUTextureDescriptor;
typedef struct WGPUTextureViewDescriptor {
    WGPUChainedStruct *nextInChain;
    WGPUStringView label;
    uint32_t format;
    uint32_t dimension;
    uint32_t baseMipLevel;
    uint32_t mipLevelCount;
    uint32_t baseArrayLayer;
    uint32_t arrayLayerCount;
    uint32_t aspect;
    WGPUFlags usage;
} WGPUTextureViewDescriptor;
typedef struct WGPUSamplerDescriptor {
    WGPUChainedStruct *nextInChain;
    WGPUStringView label;
    uint32_t addressModeU;
    uint32_t addressModeV;
    uint32_t addressModeW;
    uint32_t magFilter;
    uint32_t minFilter;
    uint32_t mipmapFilter;
    float lodMinClamp;
    float lodMaxClamp;
    uint32_t compare;
    uint16_t maxAnisotropy;
} WGPUSamplerDescriptor;
typedef struct WGPUBufferBindingLayout {
    WGPUChainedStruct *nextInChain;
    uint32_t type;
    WGPUBool hasDynamicOffset;
    uint64_t minBindingSize;
} WGPUBufferBindingLayout;
typedef struct WGPUSamplerBindingLayout {
    WGPUChainedStruct *nextInChain;
    uint32_t type;
} WGPUSamplerBindingLayout;
typedef struct WGPUTextureBindingLayout {
    WGPUChainedStruct *nextInChain;
    uint32_t sampleType;
    uint32_t viewDimension;
    WGPUBool multisampled;
} WGPUTextureBindingLayout;
typedef struct WGPUStorageTextureBindingLayout {
    WGPUChainedStruct *nextInChain;
    uint32_t access;
    uint32_t format;
    uint32_t viewDimension;
} WGPUStorageTextureBindingLayout;
typedef struct WGPUBindGroupLayoutEntry {
    WGPUChainedStruct *nextInChain;
    uint32_t binding;
    WGPUFlags visibility;
    uint32_t bindingArraySize;
    WGPUBufferBindingLayout buffer;
    WGPUSamplerBindingLayout sampler;
    WGPUTextureBindingLayout texture;
    WGPUStorageTextureBindingLayout storageTexture;
} WGPUBindGroupLayoutEntry;
typedef struct WGPUBindGroupLayoutDescriptor {
    WGPUChainedStruct *nextInChain;
    WGPUStringView label;
    size_t entryCount;
    WGPUBindGroupLayoutEntry const *entries;
} WGPUBindGroupLayoutDescriptor;
typedef struct WGPUBindGroupEntry {
    WGPUChainedStruct *nextInChain;
    uint32_t binding;
    WGPUBuffer buffer;
    uint64_t offset;
    uint64_t size;
    WGPUSampler sampler;
    WGPUTextureView textureView;
} WGPUBindGroupEntry;
typedef struct WGPUBindGroupDescriptor {
    WGPUChainedStruct *nextInChain;
    WGPUStringView label;
    WGPUBindGroupLayout layout;
    size_t entryCount;
    WGPUBindGroupEntry const *entries;
} WGPUBindGroupDescriptor;
typedef struct WGPUShaderSourceWGSL {
    WGPUChainedStruct chain;
    WGPUStringView code;
} WGPUShaderSourceWGSL;
typedef struct WGPUShaderModuleDescriptor {
    WGPUChainedStruct *nextInChain;
    WGPUStringView label;
} WGPUShaderModuleDescriptor;
typedef struct WGPUVertexAttribute {
    WGPUChainedStruct *nextInChain;
    uint32_t format;
    uint64_t offset;
    uint32_t shaderLocation;
} WGPUVertexAttribute;
typedef struct WGPUVertexBufferLayout {
    WGPUChainedStruct *nextInChain;
    uint32_t stepMode;
    uint64_t arrayStride;
    size_t attributeCount;
    WGPUVertexAttribute const *attributes;
} WGPUVertexBufferLayout;
typedef struct WGPUVertexState {
    WGPUChainedStruct *nextInChain;
    WGPUShaderModule module;
    WGPUStringView entryPoint;
    size_t constantCount;
    void const *constants;
    size_t bufferCount;
    WGPUVertexBufferLayout const *buffers;
} WGPUVertexState;
typedef struct WGPUBlendComponent {
    uint32_t operation;
    uint32_t srcFactor;
    uint32_t dstFactor;
} WGPUBlendComponent;
typedef struct WGPUBlendState {
    WGPUBlendComponent color;
    WGPUBlendComponent alpha;
} WGPUBlendState;
typedef struct WGPUColorTargetState {
    WGPUChainedStruct *nextInChain;
    uint32_t format;
    WGPUBlendState const *blend;
    WGPUFlags writeMask;
} WGPUColorTargetState;
typedef struct WGPUFragmentState {
    WGPUChainedStruct *nextInChain;
    WGPUShaderModule module;
    WGPUStringView entryPoint;
    size_t constantCount;
    void const *constants;
    size_t targetCount;
    WGPUColorTargetState const *targets;
} WGPUFragmentState;
typedef struct WGPUPrimitiveState {
    WGPUChainedStruct *nextInChain;
    uint32_t topology;
    uint32_t stripIndexFormat;
    uint32_t frontFace;
    uint32_t cullMode;
    WGPUBool unclippedDepth;
} WGPUPrimitiveState;
typedef struct WGPUMultisampleState {
    WGPUChainedStruct *nextInChain;
    uint32_t count;
    uint32_t mask;
    WGPUBool alphaToCoverageEnabled;
} WGPUMultisampleState;
typedef struct WGPUPipelineLayoutDescriptor {
    WGPUChainedStruct *nextInChain;
    WGPUStringView label;
    size_t bindGroupLayoutCount;
    WGPUBindGroupLayout const *bindGroupLayouts;
    uint32_t immediateSize;
} WGPUPipelineLayoutDescriptor;
typedef struct WGPURenderPipelineDescriptor {
    WGPUChainedStruct *nextInChain;
    WGPUStringView label;
    WGPUPipelineLayout layout;
    WGPUVertexState vertex;
    WGPUPrimitiveState primitive;
    void const *depthStencil;
    WGPUMultisampleState multisample;
    WGPUFragmentState const *fragment;
} WGPURenderPipelineDescriptor;
typedef struct WGPUColor {
    double r;
    double g;
    double b;
    double a;
} WGPUColor;
typedef struct WGPURenderPassColorAttachment {
    WGPUChainedStruct *nextInChain;
    WGPUTextureView view;
    uint32_t depthSlice;
    WGPUTextureView resolveTarget;
    uint32_t loadOp;
    uint32_t storeOp;
    WGPUColor clearValue;
} WGPURenderPassColorAttachment;
typedef struct WGPURenderPassDescriptor {
    WGPUChainedStruct *nextInChain;
    WGPUStringView label;
    size_t colorAttachmentCount;
    WGPURenderPassColorAttachment const *colorAttachments;
    void const *depthStencilAttachment;
    void *occlusionQuerySet;
    void const *timestampWrites;
} WGPURenderPassDescriptor;
typedef struct WGPUTexelCopyTextureInfo {
    WGPUTexture texture;
    uint32_t mipLevel;
    WGPUOrigin3D origin;
    uint32_t aspect;
} WGPUTexelCopyTextureInfo;
typedef struct WGPUTexelCopyBufferLayout {
    uint64_t offset;
    uint32_t bytesPerRow;
    uint32_t rowsPerImage;
} WGPUTexelCopyBufferLayout;
typedef struct WGPUTexelCopyBufferInfo {
    WGPUTexelCopyBufferLayout layout;
    WGPUBuffer buffer;
} WGPUTexelCopyBufferInfo;

#define WGPU_FNS(X)                                                                                                       \
    X(WGPUInstance, wgpuCreateInstance, (void const *))                                                                   \
    X(WGPUFuture, wgpuInstanceRequestAdapter, (WGPUInstance, void const *, WGPURequestAdapterCallbackInfo))               \
    X(void, wgpuInstanceProcessEvents, (WGPUInstance))                                                                    \
    X(void, wgpuInstanceRelease, (WGPUInstance))                                                                          \
    X(WGPUFuture, wgpuAdapterRequestDevice, (WGPUAdapter, WGPUDeviceDescriptor const *, WGPURequestDeviceCallbackInfo))  \
    X(void, wgpuAdapterRelease, (WGPUAdapter))                                                                            \
    X(WGPUQueue, wgpuDeviceGetQueue, (WGPUDevice))                                                                        \
    X(WGPUBuffer, wgpuDeviceCreateBuffer, (WGPUDevice, WGPUBufferDescriptor const *))                                     \
    X(WGPUCommandEncoder, wgpuDeviceCreateCommandEncoder, (WGPUDevice, void const *))                                     \
    X(WGPUTexture, wgpuDeviceCreateTexture, (WGPUDevice, WGPUTextureDescriptor const *))                                  \
    X(WGPUSampler, wgpuDeviceCreateSampler, (WGPUDevice, WGPUSamplerDescriptor const *))                                  \
    X(WGPUBindGroupLayout, wgpuDeviceCreateBindGroupLayout, (WGPUDevice, WGPUBindGroupLayoutDescriptor const *))          \
    X(WGPUBindGroup, wgpuDeviceCreateBindGroup, (WGPUDevice, WGPUBindGroupDescriptor const *))                            \
    X(WGPUShaderModule, wgpuDeviceCreateShaderModule, (WGPUDevice, WGPUShaderModuleDescriptor const *))                   \
    X(WGPUPipelineLayout, wgpuDeviceCreatePipelineLayout, (WGPUDevice, WGPUPipelineLayoutDescriptor const *))             \
    X(WGPURenderPipeline, wgpuDeviceCreateRenderPipeline, (WGPUDevice, WGPURenderPipelineDescriptor const *))             \
    X(void, wgpuDeviceRelease, (WGPUDevice))                                                                              \
    X(void *, wgpuBufferGetMappedRange, (WGPUBuffer, size_t, size_t))                                                     \
    X(void, wgpuBufferUnmap, (WGPUBuffer))                                                                                \
    X(void, wgpuBufferRelease, (WGPUBuffer))                                                                              \
    X(void, wgpuBufferDestroy, (WGPUBuffer))                                                                              \
    X(WGPUFuture, wgpuBufferMapAsync, (WGPUBuffer, WGPUFlags, size_t, size_t, WGPUBufferMapCallbackInfo))                 \
    X(void, wgpuCommandEncoderCopyBufferToBuffer, (WGPUCommandEncoder, WGPUBuffer, uint64_t, WGPUBuffer, uint64_t, uint64_t)) \
    X(void, wgpuCommandEncoderCopyTextureToBuffer,                                                                        \
      (WGPUCommandEncoder, WGPUTexelCopyTextureInfo const *, WGPUTexelCopyBufferInfo const *, WGPUExtent3D const *))      \
    X(WGPUCommandBuffer, wgpuCommandEncoderFinish, (WGPUCommandEncoder, void const *))                                    \
    X(WGPURenderPassEncoder, wgpuCommandEncoderBeginRenderPass, (WGPUCommandEncoder, WGPURenderPassDescriptor const *))   \
    X(void, wgpuCommandEncoderRelease, (WGPUCommandEncoder))                                                              \
    X(void, wgpuCommandBufferRelease, (WGPUCommandBuffer))                                                                \
    X(void, wgpuQueueSubmit, (WGPUQueue, size_t, WGPUCommandBuffer const *))                                              \
    X(void, wgpuQueueWriteTexture,                                                                                        \
      (WGPUQueue, WGPUTexelCopyTextureInfo const *, void const *, size_t, WGPUTexelCopyBufferLayout const *, WGPUExtent3D const *)) \
    X(void, wgpuQueueRelease, (WGPUQueue))                                                                                \
    X(WGPUTextureView, wgpuTextureCreateView, (WGPUTexture, WGPUTextureViewDescriptor const *))                           \
    X(void, wgpuTextureRelease, (WGPUTexture))                                                                            \
    X(void, wgpuTextureViewRelease, (WGPUTextureView))                                                                    \
    X(void, wgpuSamplerRelease, (WGPUSampler))                                                                            \
    X(void, wgpuBindGroupLayoutRelease, (WGPUBindGroupLayout))                                                            \
    X(void, wgpuBindGroupRelease, (WGPUBindGroup))                                                                        \
    X(void, wgpuShaderModuleRelease, (WGPUShaderModule))                                                                  \
    X(void, wgpuPipelineLayoutRelease, (WGPUPipelineLayout))                                                              \
    X(void, wgpuRenderPipelineRelease, (WGPURenderPipeline))                                                              \
    X(void, wgpuRenderPassEncoderSetPipeline, (WGPURenderPassEncoder, WGPURenderPipeline))                                \
    X(void, wgpuRenderPassEncoderSetBindGroup, (WGPURenderPassEncoder, uint32_t, WGPUBindGroup, size_t, uint32_t const *)) \
    X(void, wgpuRenderPassEncoderSetViewport, (WGPURenderPassEncoder, float, float, float, float, float, float))          \
    X(void, wgpuRenderPassEncoderSetScissorRect, (WGPURenderPassEncoder, uint32_t, uint32_t, uint32_t, uint32_t))         \
    X(void, wgpuRenderPassEncoderSetVertexBuffer, (WGPURenderPassEncoder, uint32_t, WGPUBuffer, uint64_t, uint64_t))      \
    X(void, wgpuRenderPassEncoderDraw, (WGPURenderPassEncoder, uint32_t, uint32_t, uint32_t, uint32_t))                   \
    X(void, wgpuRenderPassEncoderEnd, (WGPURenderPassEncoder))                                                            \
    X(void, wgpuRenderPassEncoderRelease, (WGPURenderPassEncoder))
WGPU_FNS(DECL_FN)

static int wgpu_loaded(void) {
    static int state = 0;
    static void *lib = NULL;
    static int tried = 0;
    if (state != 0) return state > 0;
    void *h = open_lib("libwgpu_native.so", &lib, &tried);
    int ok = h != NULL;
    if (ok) {
        WGPU_FNS(LOAD_FN)
    }
    state = ok ? 1 : -1;
    return ok;
}

typedef struct {
    WGPUInstance instance;
    WGPUAdapter adapter;
    WGPUDevice device;
    WGPUQueue queue;
    WGPUTexture offscreen; /* 描画先 (RGBA8Unorm) */
    WGPUTexture atlas;     /* グリフアトラス (R8Unorm, 1024x1024) */
    WGPUTextureView atlas_view;
    WGPUSampler sampler;
    WGPUBindGroupLayout bgl;
    WGPUBindGroup bind_group;
    WGPURenderPipeline rect_pipe;
    WGPURenderPipeline glyph_pipe;
    int32_t width, height;
    WGPUColor clear;   /* begin の背景色 */
    int pending_clear; /* begin の後、まだ背景で塗っていない */
} DisplayGpu;

static DisplayGpu g_gpu;
static int g_gpu_ready = 0;

/* 非同期の完了を同期風に待つ旗とコールバック。 */
static int g_sync_flag = 0;

static void on_adapter(uint32_t status, WGPUAdapter adapter, WGPUStringView message, void *u1, void *u2) {
    (void)status;
    (void)message;
    (void)u1;
    (void)u2;
    g_gpu.adapter = adapter;
    g_sync_flag = 1;
}

static void on_device(uint32_t status, WGPUDevice device, WGPUStringView message, void *u1, void *u2) {
    (void)status;
    (void)message;
    (void)u1;
    (void)u2;
    g_gpu.device = device;
    g_sync_flag = 1;
}

static void on_map_done(uint32_t status, WGPUStringView message, void *u1, void *u2) {
    (void)status;
    (void)message;
    (void)u1;
    (void)u2;
    g_sync_flag = 1;
}

static void on_uncaptured_error(WGPUDevice const *dev, uint32_t type, WGPUStringView msg, void *u1, void *u2) {
    (void)dev;
    (void)u1;
    (void)u2;
    fprintf(stderr, "[wgpu error] type=%d msg=%.*s\n", (int)type, (int)msg.length, msg.data ? msg.data : "");
}

/* コールバックが立つまで wgpuInstanceProcessEvents を回す (同期風の待ち)。呼び出し元が要求の直前に g_sync_flag = 0 にする。
   成功で 0、時間切れで -1。 */
static int wait_sync(WGPUInstance inst) {
    for (int i = 0; i < 200000; i++) {
        wgpuInstanceProcessEvents(inst);
        if (g_sync_flag) return 0;
    }
    return -1;
}

static WGPUStringView sv(const char *s) {
    return (WGPUStringView){.data = s, .length = strlen(s)};
}

/* 頂点を GPU のバッファに載せる (mappedAtCreation のステージングから copyBufferToBuffer し、同期バッファの MapRead で完了を待つ。
   wgpuQueueWriteBuffer はコマンドバッファの提出との順序が不確かなため)。 */
static WGPUBuffer upload_vertices(const float *data, size_t size) {
    WGPUBuffer staging = wgpuDeviceCreateBuffer(g_gpu.device, &(WGPUBufferDescriptor){
        .size = size, .usage = WGPUBufferUsage_MapWrite | WGPUBufferUsage_CopySrc, .mappedAtCreation = 1});
    if (!staging) return NULL;
    void *smap = wgpuBufferGetMappedRange(staging, 0, size);
    if (!smap) {
        wgpuBufferRelease(staging);
        return NULL;
    }
    memcpy(smap, data, size);
    wgpuBufferUnmap(staging);

    WGPUBuffer vbuf = wgpuDeviceCreateBuffer(g_gpu.device, &(WGPUBufferDescriptor){
        .size = size, .usage = WGPUBufferUsage_Vertex | WGPUBufferUsage_CopyDst | WGPUBufferUsage_CopySrc});
    if (!vbuf) {
        wgpuBufferRelease(staging);
        return NULL;
    }

    WGPUCommandEncoder enc = wgpuDeviceCreateCommandEncoder(g_gpu.device, NULL);
    wgpuCommandEncoderCopyBufferToBuffer(enc, staging, 0, vbuf, 0, size);
    WGPUCommandBuffer cmd = wgpuCommandEncoderFinish(enc, NULL);
    wgpuQueueSubmit(g_gpu.queue, 1, &cmd);
    wgpuCommandBufferRelease(cmd);
    wgpuCommandEncoderRelease(enc);

    /* 完了待ち: vb の先頭 4 バイトを sync バッファへコピーして MapRead する。 */
    WGPUBuffer sync = wgpuDeviceCreateBuffer(g_gpu.device, &(WGPUBufferDescriptor){
        .size = 4, .usage = WGPUBufferUsage_MapRead | WGPUBufferUsage_CopyDst});
    WGPUCommandEncoder enc2 = wgpuDeviceCreateCommandEncoder(g_gpu.device, NULL);
    wgpuCommandEncoderCopyBufferToBuffer(enc2, vbuf, 0, sync, 0, 4);
    WGPUCommandBuffer cmd2 = wgpuCommandEncoderFinish(enc2, NULL);
    wgpuQueueSubmit(g_gpu.queue, 1, &cmd2);
    wgpuCommandBufferRelease(cmd2);
    wgpuCommandEncoderRelease(enc2);

    g_sync_flag = 0;
    wgpuBufferMapAsync(sync, WGPUMapMode_Read, 0, 4,
                       (WGPUBufferMapCallbackInfo){.mode = WGPUCallbackMode_AllowProcessEvents, .callback = on_map_done});
    int ws = wait_sync(g_gpu.instance);
    if (ws < 0) {
        wgpuBufferDestroy(sync);
        wgpuBufferRelease(sync);
        wgpuBufferRelease(staging);
        wgpuBufferRelease(vbuf);
        return NULL;
    }
    wgpuBufferUnmap(sync);
    wgpuBufferDestroy(sync);
    wgpuBufferRelease(sync);
    wgpuBufferRelease(staging);
    return vbuf;
}

/* ---- シェーダー (WGSL)。論理 px は C の側で NDC (-1..1) に変換して頂点バッファに入れる。 */
static const char *vs_rect_wgsl =
    "struct VertexOut {\n"
    "  @builtin(position) position : vec4<f32>,\n"
    "  @location(0) rmin_x : f32,\n"
    "  @location(1) rmin_y : f32,\n"
    "  @location(2) rmax_x : f32,\n"
    "  @location(3) rmax_y : f32,\n"
    "  @location(4) radius : f32,\n"
    "  @location(5) cr : f32,\n"
    "  @location(6) cg : f32,\n"
    "  @location(7) cb : f32,\n"
    "  @location(8) ca : f32,\n"
    "}\n"
    "@vertex\n"
    "fn vs_main(@location(0) x : f32, @location(1) y : f32,\n"
    "           @location(2) rmin_x : f32, @location(3) rmin_y : f32,\n"
    "           @location(4) rmax_x : f32, @location(5) rmax_y : f32,\n"
    "           @location(6) r : f32,\n"
    "           @location(7) cr : f32, @location(8) cg : f32,\n"
    "           @location(9) cb : f32, @location(10) ca : f32) -> VertexOut {\n"
    "  var out : VertexOut;\n"
    "  out.position = vec4<f32>(x, y, 0.0, 1.0);\n"
    "  out.rmin_x = rmin_x; out.rmin_y = rmin_y;\n"
    "  out.rmax_x = rmax_x; out.rmax_y = rmax_y;\n"
    "  out.radius = r;\n"
    "  out.cr = cr; out.cg = cg; out.cb = cb; out.ca = ca;\n"
    "  return out;\n"
    "}\n";

static const char *fs_rect_wgsl =
    "@fragment\n"
    "fn fs_main(@builtin(position) frag_pos : vec4<f32>,\n"
    "           @location(0) rmin_x : f32, @location(1) rmin_y : f32,\n"
    "           @location(2) rmax_x : f32, @location(3) rmax_y : f32,\n"
    "           @location(4) radius : f32,\n"
    "           @location(5) cr : f32, @location(6) cg : f32,\n"
    "           @location(7) cb : f32, @location(8) ca : f32) -> @location(0) vec4<f32> {\n"
    "  let p = frag_pos.xy;\n"
    "  let rect_min = vec2<f32>(rmin_x, rmin_y);\n"
    "  let rect_max = vec2<f32>(rmax_x, rmax_y);\n"
    "  let color = vec4<f32>(cr, cg, cb, ca);\n"
    "  if (p.x < rect_min.x || p.x > rect_max.x || p.y < rect_min.y || p.y > rect_max.y) {\n"
    "    discard;\n"
    "  }\n"
    "  if (radius > 0.0) {\n"
    "    if (p.x < rect_min.x + radius && p.y < rect_min.y + radius) {\n"
    "      if (distance(p, rect_min + vec2<f32>(radius, radius)) > radius) { discard; }\n"
    "    }\n"
    "    if (p.x > rect_max.x - radius && p.y < rect_min.y + radius) {\n"
    "      if (distance(p, vec2<f32>(rect_max.x - radius, rect_min.y + radius)) > radius) { discard; }\n"
    "    }\n"
    "    if (p.x < rect_min.x + radius && p.y > rect_max.y - radius) {\n"
    "      if (distance(p, vec2<f32>(rect_min.x + radius, rect_max.y - radius)) > radius) { discard; }\n"
    "    }\n"
    "    if (p.x > rect_max.x - radius && p.y > rect_max.y - radius) {\n"
    "      if (distance(p, rect_max - vec2<f32>(radius, radius)) > radius) { discard; }\n"
    "    }\n"
    "  }\n"
    "  return color;\n"
    "}\n";

static const char *vs_glyph_wgsl =
    "struct VertexOut {\n"
    "  @builtin(position) position : vec4<f32>,\n"
    "  @location(0) uv : vec2<f32>,\n"
    "  @location(1) color : vec4<f32>,\n"
    "}\n"
    "@vertex\n"
    "fn vs_main(@location(0) x : f32, @location(1) y : f32,\n"
    "           @location(2) u0 : f32, @location(3) v0 : f32,\n"
    "           @location(4) u1 : f32, @location(5) v1 : f32,\n"
    "           @location(6) cr : f32, @location(7) cg : f32,\n"
    "           @location(8) cb : f32, @location(9) ca : f32) -> VertexOut {\n"
    "  var out : VertexOut;\n"
    "  out.position = vec4<f32>(x, y, 0.0, 1.0);\n"
    "  out.uv = vec2<f32>(u0, v0);\n"
    "  out.color = vec4<f32>(cr, cg, cb, ca);\n"
    "  return out;\n"
    "}\n";

static const char *fs_glyph_wgsl =
    "@group(0) @binding(0) var atlas_texture : texture_2d<f32>;\n"
    "@group(0) @binding(1) var atlas_sampler : sampler;\n"
    "@fragment\n"
    "fn fs_main(@builtin(position) frag_pos : vec4<f32>,\n"
    "           @location(0) uv : vec2<f32>,\n"
    "           @location(1) color : vec4<f32>) -> @location(0) vec4<f32> {\n"
    "  let a = textureSample(atlas_texture, atlas_sampler, uv).r;\n"
    "  return vec4<f32>(color.rgb, color.a * a);\n"
    "}\n";

static WGPUShaderModule make_shader(WGPUDevice dev, const char *wgsl) {
    WGPUShaderSourceWGSL wgsl_src = {0};
    wgsl_src.chain.next = NULL;
    wgsl_src.chain.sType = WGPUSType_ShaderSourceWGSL;
    wgsl_src.code = (WGPUStringView){.data = wgsl, .length = strlen(wgsl)};
    WGPUShaderModuleDescriptor desc = {0};
    desc.nextInChain = &wgsl_src.chain;
    return wgpuDeviceCreateShaderModule(dev, &desc);
}

/* 頂点の属性が nattr 個の float の管路。bgl があればグリフ用 (アトラスとサンプラーを束ねる)。 */
static WGPURenderPipeline make_pipeline(WGPUDevice dev, const char *vs_src, const char *fs_src, int nattr, WGPUBindGroupLayout bgl) {
    WGPUShaderModule vs_mod = make_shader(dev, vs_src);
    WGPUShaderModule fs_mod = make_shader(dev, fs_src);

    WGPUVertexAttribute attrs[11] = {0};
    for (int i = 0; i < nattr; i++) {
        attrs[i].format = WGPUVertexFormat_Float32;
        attrs[i].offset = (uint64_t)(i * 4);
        attrs[i].shaderLocation = (uint32_t)i;
    }
    WGPUVertexBufferLayout layout = {0};
    layout.arrayStride = (uint64_t)nattr * 4;
    layout.stepMode = WGPUVertexStepMode_Vertex;
    layout.attributeCount = (size_t)nattr;
    layout.attributes = attrs;

    WGPUVertexState vs = {0};
    vs.module = vs_mod;
    vs.entryPoint = sv("vs_main");
    vs.bufferCount = 1;
    vs.buffers = &layout;

    WGPUColorTargetState target = {0};
    target.format = WGPUTextureFormat_RGBA8Unorm;
    WGPUBlendState blend_state = {
        .color = {.srcFactor = WGPUBlendFactor_SrcAlpha, .dstFactor = WGPUBlendFactor_OneMinusSrcAlpha, .operation = WGPUBlendOperation_Add},
        .alpha = {.srcFactor = WGPUBlendFactor_One, .dstFactor = WGPUBlendFactor_OneMinusSrcAlpha, .operation = WGPUBlendOperation_Add},
    };
    target.blend = &blend_state;
    target.writeMask = WGPUColorWriteMask_All;

    WGPUFragmentState fs = {0};
    fs.module = fs_mod;
    fs.entryPoint = sv("fs_main");
    fs.targetCount = 1;
    fs.targets = &target;

    WGPUPrimitiveState prim = {0};
    prim.topology = WGPUPrimitiveTopology_TriangleList;

    WGPUMultisampleState ms = {.count = 1, .mask = 0xFFFFFFFF};

    WGPURenderPipelineDescriptor desc = {0};
    desc.vertex = vs;
    desc.fragment = &fs;
    desc.primitive = prim;
    desc.multisample = ms;
    desc.layout = NULL;
    if (bgl) {
        WGPUPipelineLayoutDescriptor pl_desc = {0};
        pl_desc.bindGroupLayoutCount = 1;
        pl_desc.bindGroupLayouts = &bgl;
        desc.layout = wgpuDeviceCreatePipelineLayout(dev, &pl_desc);
    }

    WGPURenderPipeline pipe = wgpuDeviceCreateRenderPipeline(dev, &desc);
    wgpuShaderModuleRelease(vs_mod);
    wgpuShaderModuleRelease(fs_mod);
    if (desc.layout) wgpuPipelineLayoutRelease(desc.layout);
    return pipe;
}

/* 論理 px (左上原点, Y 下方向) → NDC (-1..1, Y 上方向)。 */
static void to_ndc(int32_t w, int32_t h, float x, float y, float *out_x, float *out_y) {
    *out_x = (2.0f * x / (float)w) - 1.0f;
    *out_y = 1.0f - (2.0f * y / (float)h);
}

/* 四角の 4 隅 (左上, 左下, 右上, 右下 の順) を TriangleList の 2 枚の三角形の 6 頂点に並べる順。 */
static const int QUAD_ORDER[6] = {0, 1, 2, 2, 1, 3};

static WGPUTexture make_offscreen(int32_t w, int32_t h) {
    WGPUTextureDescriptor tex_desc = {0};
    tex_desc.size.width = (uint32_t)w;
    tex_desc.size.height = (uint32_t)h;
    tex_desc.size.depthOrArrayLayers = 1;
    tex_desc.mipLevelCount = 1;
    tex_desc.sampleCount = 1;
    tex_desc.dimension = WGPUTextureDimension_2D;
    tex_desc.format = WGPUTextureFormat_RGBA8Unorm;
    tex_desc.usage = WGPUTextureUsage_RenderAttachment | WGPUTextureUsage_CopySrc;
    return wgpuDeviceCreateTexture(g_gpu.device, &tex_desc);
}

static void gpu_destroy_unlocked(void *dev);

/* 画面なしの GPU の装置を作る。w, h は描画先の大きさ (論理 px)。使えない・既に作ってあるときは NULL。 */
void *ksn_rt_display_gpu_create(int32_t w, int32_t h) {
    DISPLAY_LOCK();
    if (g_gpu_ready || w <= 0 || h <= 0 || !wgpu_loaded()) return NULL;
    memset(&g_gpu, 0, sizeof(g_gpu));
    g_gpu.width = w;
    g_gpu.height = h;

    g_gpu.instance = wgpuCreateInstance(NULL);
    if (!g_gpu.instance) return NULL;
    /* ここから先の失敗は作りかけを片づける。 */
    g_gpu_ready = 1;

    WGPURequestAdapterCallbackInfo acb = {0};
    acb.mode = 0;
    acb.callback = on_adapter;
    g_sync_flag = 0;
    wgpuInstanceRequestAdapter(g_gpu.instance, NULL, acb);
    if (wait_sync(g_gpu.instance) < 0 || !g_gpu.adapter) goto fail;

    WGPURequestDeviceCallbackInfo dcb = {0};
    dcb.mode = 0;
    dcb.callback = on_device;
    g_sync_flag = 0;
    /* 捕まえない誤りのコールバックを置き、管路の作成の失敗などを見えるようにする。 */
    WGPUDeviceDescriptor ddesc = {0};
    ddesc.uncapturedErrorCallbackInfo = (WGPUUncapturedErrorCallbackInfo){.callback = on_uncaptured_error};
    wgpuAdapterRequestDevice(g_gpu.adapter, &ddesc, dcb);
    if (wait_sync(g_gpu.instance) < 0 || !g_gpu.device) goto fail;

    g_gpu.queue = wgpuDeviceGetQueue(g_gpu.device);
    g_gpu.offscreen = make_offscreen(w, h);

    WGPUTextureDescriptor atlas_desc = {0};
    atlas_desc.size.width = 1024;
    atlas_desc.size.height = 1024;
    atlas_desc.size.depthOrArrayLayers = 1;
    atlas_desc.mipLevelCount = 1;
    atlas_desc.sampleCount = 1;
    atlas_desc.dimension = WGPUTextureDimension_2D;
    atlas_desc.format = WGPUTextureFormat_R8Unorm;
    atlas_desc.usage = WGPUTextureUsage_TextureBinding | WGPUTextureUsage_CopyDst;
    g_gpu.atlas = wgpuDeviceCreateTexture(g_gpu.device, &atlas_desc);

    WGPUTextureViewDescriptor view_desc = {0};
    view_desc.format = WGPUTextureFormat_R8Unorm;
    view_desc.dimension = WGPUTextureViewDimension_2D;
    view_desc.baseMipLevel = 0;
    view_desc.mipLevelCount = 1;
    view_desc.baseArrayLayer = 0;
    view_desc.arrayLayerCount = 1;
    g_gpu.atlas_view = wgpuTextureCreateView(g_gpu.atlas, &view_desc);

    WGPUSamplerDescriptor samp_desc = {0};
    samp_desc.magFilter = WGPUFilterMode_Linear;
    samp_desc.minFilter = WGPUFilterMode_Linear;
    samp_desc.mipmapFilter = WGPUMipmapFilterMode_Linear;
    samp_desc.maxAnisotropy = 1;
    samp_desc.addressModeU = WGPUAddressMode_ClampToEdge;
    samp_desc.addressModeV = WGPUAddressMode_ClampToEdge;
    samp_desc.addressModeW = WGPUAddressMode_ClampToEdge;
    g_gpu.sampler = wgpuDeviceCreateSampler(g_gpu.device, &samp_desc);

    WGPUBindGroupLayoutEntry entries[2] = {0};
    entries[0].binding = 0;
    entries[0].visibility = WGPUShaderStage_Fragment;
    entries[0].texture = (WGPUTextureBindingLayout){.sampleType = WGPUTextureSampleType_Float, .viewDimension = WGPUTextureViewDimension_2D};
    entries[1].binding = 1;
    entries[1].visibility = WGPUShaderStage_Fragment;
    entries[1].sampler = (WGPUSamplerBindingLayout){.type = WGPUSamplerBindingType_Filtering};
    WGPUBindGroupLayoutDescriptor bgl_desc = {0};
    bgl_desc.entryCount = 2;
    bgl_desc.entries = entries;
    g_gpu.bgl = wgpuDeviceCreateBindGroupLayout(g_gpu.device, &bgl_desc);

    WGPUBindGroupEntry bgentries[2] = {0};
    bgentries[0].binding = 0;
    bgentries[0].textureView = g_gpu.atlas_view;
    bgentries[1].binding = 1;
    bgentries[1].sampler = g_gpu.sampler;
    WGPUBindGroupDescriptor bgdesc = {0};
    bgdesc.entryCount = 2;
    bgdesc.entries = bgentries;
    bgdesc.layout = g_gpu.bgl;
    g_gpu.bind_group = wgpuDeviceCreateBindGroup(g_gpu.device, &bgdesc);

    g_gpu.rect_pipe = make_pipeline(g_gpu.device, vs_rect_wgsl, fs_rect_wgsl, 11, NULL);
    g_gpu.glyph_pipe = make_pipeline(g_gpu.device, vs_glyph_wgsl, fs_glyph_wgsl, 10, g_gpu.bgl);
    if (!g_gpu.offscreen || !g_gpu.atlas || !g_gpu.atlas_view || !g_gpu.sampler || !g_gpu.bgl || !g_gpu.bind_group || !g_gpu.rect_pipe || !g_gpu.glyph_pipe)
        goto fail;
    return &g_gpu;
fail:
    gpu_destroy_unlocked(&g_gpu);
    return NULL;
}

void ksn_rt_display_gpu_destroy(void *dev) {
    DISPLAY_LOCK();
    gpu_destroy_unlocked(dev);
}

static void gpu_destroy_unlocked(void *dev) {
    if (!g_gpu_ready || dev != &g_gpu) return;
    if (g_gpu.bind_group) wgpuBindGroupRelease(g_gpu.bind_group);
    if (g_gpu.rect_pipe) wgpuRenderPipelineRelease(g_gpu.rect_pipe);
    if (g_gpu.glyph_pipe) wgpuRenderPipelineRelease(g_gpu.glyph_pipe);
    if (g_gpu.bgl) wgpuBindGroupLayoutRelease(g_gpu.bgl);
    if (g_gpu.atlas_view) wgpuTextureViewRelease(g_gpu.atlas_view);
    if (g_gpu.atlas) wgpuTextureRelease(g_gpu.atlas);
    if (g_gpu.offscreen) wgpuTextureRelease(g_gpu.offscreen);
    if (g_gpu.sampler) wgpuSamplerRelease(g_gpu.sampler);
    if (g_gpu.queue) wgpuQueueRelease(g_gpu.queue);
    if (g_gpu.device) wgpuDeviceRelease(g_gpu.device);
    if (g_gpu.adapter) wgpuAdapterRelease(g_gpu.adapter);
    if (g_gpu.instance) wgpuInstanceRelease(g_gpu.instance);
    memset(&g_gpu, 0, sizeof(g_gpu));
    g_gpu_ready = 0;
}

/* 描画先の大きさを変える (画面なしのテクスチャを作り直す)。成功で 0。 */
int32_t ksn_rt_display_gpu_resize(void *dev, int32_t w, int32_t h) {
    DISPLAY_LOCK();
    if (!g_gpu_ready || dev != &g_gpu || w <= 0 || h <= 0) return 1;
    WGPUTexture t = make_offscreen(w, h);
    if (!t) return 1;
    if (g_gpu.offscreen) wgpuTextureRelease(g_gpu.offscreen);
    g_gpu.offscreen = t;
    g_gpu.width = w;
    g_gpu.height = h;
    return 0;
}

/* 1 フレームを始める。begin の後の最初の draw_rects / draw_glyphs が、先に描画先を色 (r, g, b, a) で塗る
   (何も描かずに readback したときは readback が塗る)。成功で 0。 */
int32_t ksn_rt_display_gpu_begin(void *dev, float r, float g, float b, float a) {
    DISPLAY_LOCK();
    if (!g_gpu_ready || dev != &g_gpu) return 1;
    g_gpu.clear = (WGPUColor){.r = r, .g = g, .b = b, .a = a};
    g_gpu.pending_clear = 1;
    return 0;
}

static WGPUTextureView offscreen_view(void) {
    return wgpuTextureCreateView(g_gpu.offscreen, &(WGPUTextureViewDescriptor){
        .format = WGPUTextureFormat_RGBA8Unorm,
        .dimension = WGPUTextureViewDimension_2D,
        .baseMipLevel = 0,
        .mipLevelCount = 1,
        .baseArrayLayer = 0,
        .arrayLayerCount = 1,
    });
}

/* 6 頂点 × n 個の頂点列 vb (TriangleList) を、管路 pipe で描画先に描く。begin の後の最初の描画なら先に背景で塗る。
   n == 0 なら塗るだけ (readback の前に、描くものの無かったフレームの背景を塗る)。 */
static void draw_quads(float *vb, size_t vbuf_size, size_t n, WGPURenderPipeline pipe) {
    int clear = g_gpu.pending_clear;
    WGPUBuffer vb_handle = n ? upload_vertices(vb, vbuf_size) : NULL;
    if (n && !vb_handle) return;
    WGPUCommandEncoder encoder = wgpuDeviceCreateCommandEncoder(g_gpu.device, NULL);

    WGPURenderPassColorAttachment att = {0};
    att.view = offscreen_view();
    att.depthSlice = WGPU_DEPTH_SLICE_UNDEFINED;
    att.loadOp = clear ? WGPULoadOp_Clear : WGPULoadOp_Load;
    att.storeOp = WGPUStoreOp_Store;
    att.clearValue = clear ? g_gpu.clear : (WGPUColor){0};

    WGPURenderPassDescriptor rp_desc = {0};
    rp_desc.colorAttachmentCount = 1;
    rp_desc.colorAttachments = &att;

    WGPURenderPassEncoder pass = wgpuCommandEncoderBeginRenderPass(encoder, &rp_desc);
    wgpuRenderPassEncoderSetPipeline(pass, pipe);
    if (pipe == g_gpu.glyph_pipe) wgpuRenderPassEncoderSetBindGroup(pass, 0, g_gpu.bind_group, 0, NULL);
    wgpuRenderPassEncoderSetViewport(pass, 0.0f, 0.0f, (float)g_gpu.width, (float)g_gpu.height, 0.0f, 1.0f);
    wgpuRenderPassEncoderSetScissorRect(pass, 0, 0, (uint32_t)g_gpu.width, (uint32_t)g_gpu.height);
    if (n) {
        wgpuRenderPassEncoderSetVertexBuffer(pass, 0, vb_handle, 0, vbuf_size);
        wgpuRenderPassEncoderDraw(pass, (uint32_t)(n * 6), 1, 0, 0);
    }
    wgpuRenderPassEncoderEnd(pass);
    wgpuRenderPassEncoderRelease(pass);

    WGPUCommandBuffer cmd = wgpuCommandEncoderFinish(encoder, NULL);
    wgpuQueueSubmit(g_gpu.queue, 1, &cmd);
    wgpuCommandBufferRelease(cmd);
    wgpuCommandEncoderRelease(encoder);
    if (vb_handle) wgpuBufferRelease(vb_handle);
    wgpuTextureViewRelease(att.view);
    g_gpu.pending_clear = 0;
}

/* 角丸四角を n 枚描く。前に描いたものの上に重ねる (begin の後の最初の描画なら先に背景で塗る)。 */
void ksn_rt_display_gpu_draw_rects(void *dev, const ksn_display_Rect *rects, size_t n) {
    DISPLAY_LOCK();
    if (!g_gpu_ready || dev != &g_gpu || !rects || n == 0) return;
    /* 1 四角 = 6 頂点 (TriangleList の 2 枚)、11 float/頂点: 位置 (x, y)、範囲 (rmin_x, rmin_y, rmax_x, rmax_y)、radius、RGBA。
       断片シェーダーは frag_pos.xy (画素の空間) と範囲を比べるので、範囲と半径は画素で渡す。 */
    size_t vbuf_size = n * 6 * 11 * 4;
    float *vb = (float *)malloc(vbuf_size);
    if (!vb) return;
    size_t vi = 0;
    for (size_t i = 0; i < n; i++) {
        const ksn_display_Rect *rc = &rects[i];
        float x0, y0;
        to_ndc(g_gpu.width, g_gpu.height, rc->x, rc->y, &x0, &y0);
        float nx = (2.0f * rc->w / (float)g_gpu.width);
        float ny = (2.0f * rc->h / (float)g_gpu.height);
        float rmin_x = rc->x, rmin_y = rc->y;
        float rmax_x = rc->x + rc->w, rmax_y = rc->y + rc->h;
        float r_px = rc->r;
        /* 左上, 左下, 右上, 右下。 */
        float v[4][11] = {
            {x0, y0, rmin_x, rmin_y, rmax_x, rmax_y, r_px, rc->cr, rc->cg, rc->cb, rc->ca},
            {x0, y0 - ny, rmin_x, rmin_y, rmax_x, rmax_y, r_px, rc->cr, rc->cg, rc->cb, rc->ca},
            {x0 + nx, y0, rmin_x, rmin_y, rmax_x, rmax_y, r_px, rc->cr, rc->cg, rc->cb, rc->ca},
            {x0 + nx, y0 - ny, rmin_x, rmin_y, rmax_x, rmax_y, r_px, rc->cr, rc->cg, rc->cb, rc->ca},
        };
        for (int k = 0; k < 6; k++)
            for (int j = 0; j < 11; j++) vb[vi++] = v[QUAD_ORDER[k]][j];
    }
    draw_quads(vb, vbuf_size, n, g_gpu.rect_pipe);
    free(vb);
}

/* グリフのアトラスに載せる。pixels は w*h バイトの 8 bit 灰色 (行は w バイト詰め。長さは std が確かめる)。アトラスの (0, 0) から書く。 */
void ksn_rt_display_gpu_atlas_upload(void *dev, int32_t w, int32_t h, const uint8_t *pixels) {
    DISPLAY_LOCK();
    if (!g_gpu_ready || dev != &g_gpu || !pixels || w <= 0 || h <= 0 || w > 1024 || h > 1024) return;
    WGPUTexelCopyTextureInfo dst = {0};
    dst.texture = g_gpu.atlas;
    WGPUTexelCopyBufferLayout layout = {0};
    layout.offset = 0;
    layout.bytesPerRow = (uint32_t)w;
    layout.rowsPerImage = (uint32_t)h;
    WGPUExtent3D size = {0};
    size.width = (uint32_t)w;
    size.height = (uint32_t)h;
    size.depthOrArrayLayers = 1;
    wgpuQueueWriteTexture(g_gpu.queue, &dst, pixels, (size_t)w * (size_t)h, &layout, &size);
}

/* グリフを n 枚描く (atlas_upload の後)。前に描いたものの上に重ねる (begin の後の最初の描画なら先に背景で塗る)。 */
void ksn_rt_display_gpu_draw_glyphs(void *dev, const ksn_display_GlyphQuad *quads, size_t n) {
    DISPLAY_LOCK();
    if (!g_gpu_ready || dev != &g_gpu || !quads || n == 0) return;
    size_t vbuf_size = n * 6 * 10 * 4;
    float *vb = (float *)malloc(vbuf_size);
    if (!vb) return;
    size_t vi = 0;
    for (size_t i = 0; i < n; i++) {
        const ksn_display_GlyphQuad *q = &quads[i];
        float x0, y0;
        to_ndc(g_gpu.width, g_gpu.height, q->x, q->y, &x0, &y0);
        float nx = (2.0f * q->w / (float)g_gpu.width);
        float ny = (2.0f * q->h / (float)g_gpu.height);
        /* 左上, 左下, 右上, 右下。UV はアトラス (Y 下方向)。 */
        float vs[4][10] = {
            {x0, y0, q->u0, q->v0, q->u1, q->v1, q->cr, q->cg, q->cb, q->ca},
            {x0, y0 - ny, q->u0, q->v1, q->u1, q->v1, q->cr, q->cg, q->cb, q->ca},
            {x0 + nx, y0, q->u1, q->v0, q->u1, q->v1, q->cr, q->cg, q->cb, q->ca},
            {x0 + nx, y0 - ny, q->u1, q->v1, q->u1, q->v1, q->cr, q->cg, q->cb, q->ca},
        };
        for (int k = 0; k < 6; k++)
            for (int j = 0; j < 10; j++) vb[vi++] = vs[QUAD_ORDER[k]][j];
    }
    draw_quads(vb, vbuf_size, n, g_gpu.glyph_pipe);
    free(vb);
}

/* 1 フレームを閉じる (画面なしでは何もしない)。 */
void ksn_rt_display_gpu_end(void *dev) {
    DISPLAY_LOCK();
    (void)dev;
}

/* 描画先を RGBA8 (w*h*4 バイト、行は w*4 バイト詰め) で out に読み戻す。書いたバイト数を返す。cap が足りなければ 0。 */
size_t ksn_rt_display_gpu_readback(void *dev, uint8_t *out, size_t cap) {
    DISPLAY_LOCK();
    if (!g_gpu_ready || dev != &g_gpu || !out) return 0;
    if (g_gpu.pending_clear) draw_quads(NULL, 0, 0, g_gpu.rect_pipe);
    size_t width = (size_t)g_gpu.width;
    size_t height = (size_t)g_gpu.height;
    size_t need = width * height * 4;
    if (cap < need) return 0;

    /* wgpu のコピーは bytesPerRow を 256 バイトにそろえる。 */
    size_t row_pitch = (width * 4 + 255) & ~(size_t)255;
    size_t rb_size = row_pitch * height;

    WGPUBufferDescriptor rb_desc = {0};
    rb_desc.size = rb_size;
    rb_desc.usage = WGPUBufferUsage_CopyDst | WGPUBufferUsage_MapRead;
    rb_desc.mappedAtCreation = 0;
    WGPUBuffer rb = wgpuDeviceCreateBuffer(g_gpu.device, &rb_desc);
    if (!rb) return 0;

    WGPUCommandEncoder encoder = wgpuDeviceCreateCommandEncoder(g_gpu.device, NULL);
    wgpuCommandEncoderCopyTextureToBuffer(
        encoder, &(WGPUTexelCopyTextureInfo){.texture = g_gpu.offscreen},
        &(WGPUTexelCopyBufferInfo){
            .layout = (WGPUTexelCopyBufferLayout){.offset = 0, .bytesPerRow = (uint32_t)row_pitch, .rowsPerImage = (uint32_t)height},
            .buffer = rb,
        },
        &(WGPUExtent3D){.width = (uint32_t)width, .height = (uint32_t)height, .depthOrArrayLayers = 1});
    WGPUCommandBuffer cmd = wgpuCommandEncoderFinish(encoder, NULL);
    wgpuQueueSubmit(g_gpu.queue, 1, &cmd);
    wgpuCommandBufferRelease(cmd);
    wgpuCommandEncoderRelease(encoder);

    g_sync_flag = 0;
    wgpuBufferMapAsync(rb, WGPUMapMode_Read, 0, rb_size, (WGPUBufferMapCallbackInfo){.mode = 0, .callback = on_map_done});
    if (wait_sync(g_gpu.instance) < 0) {
        wgpuBufferDestroy(rb);
        wgpuBufferRelease(rb);
        return 0;
    }

    void *mapped = wgpuBufferGetMappedRange(rb, 0, rb_size);
    if (mapped) {
        /* row_pitch で詰め物の入った行を width*4 に詰めて out へ。 */
        uint8_t *dst = out;
        uint8_t *src = (uint8_t *)mapped;
        for (size_t y = 0; y < height; y++) {
            memcpy(dst, src, width * 4);
            dst += width * 4;
            src += row_pitch;
        }
        wgpuBufferUnmap(rb);
    }
    wgpuBufferDestroy(rb);
    wgpuBufferRelease(rb);
    return mapped ? need : 0;
}

/* ================================================================ FreeType + HarfBuzz (文字) */
/* FreeType の公開の構造体のうち、読む欄までの並び (freetype.h。LP64)。 */
typedef struct FtGeneric {
    void *data;
    void *finalizer;
} FtGeneric;
typedef struct FtBitmap {
    unsigned int rows;
    unsigned int width;
    int pitch;
    unsigned char *buffer;
    unsigned short num_grays;
    unsigned char pixel_mode; /* FT_PIXEL_MODE_MONO = 1、FT_PIXEL_MODE_GRAY = 2 */
    unsigned char palette_mode;
    void *palette;
} FtBitmap;
typedef struct FtGlyphSlotRec {
    void *library;
    void *face;
    void *next;
    unsigned int glyph_index;
    FtGeneric generic;
    long metrics[8];
    long linearHoriAdvance;
    long linearVertAdvance;
    long advance[2];
    uint32_t format;
    FtBitmap bitmap;
    int bitmap_left;
    int bitmap_top;
} FtGlyphSlotRec;
typedef struct FtFaceRec {
    long num_faces;
    long face_index;
    long face_flags;
    long style_flags;
    long num_glyphs;
    char *family_name;
    char *style_name;
    int num_fixed_sizes;
    void *available_sizes;
    int num_charmaps;
    void *charmaps;
    FtGeneric generic;
    long bbox[4];
    unsigned short units_per_EM;
    short ascender;
    short descender;
    short height;
    short max_advance_width;
    short max_advance_height;
    short underline_position;
    short underline_thickness;
    FtGlyphSlotRec *glyph;
    struct FtSizeRec *size;
} FtFaceRec;
/* FT_SizeRec と FT_Size_Metrics (大きさに合わせた 26.6 の値)。 */
typedef struct FtSizeMetrics {
    unsigned short x_ppem;
    unsigned short y_ppem;
    long x_scale;
    long y_scale;
    long ascender;
    long descender;
    long height;
    long max_advance;
} FtSizeMetrics;
typedef struct FtSizeRec {
    void *face;
    FtGeneric generic;
    FtSizeMetrics metrics;
} FtSizeRec;
_Static_assert(sizeof(long) != 8 || offsetof(FtFaceRec, height) == 142, "FT_FaceRec.height");
_Static_assert(sizeof(long) != 8 || offsetof(FtFaceRec, glyph) == 152, "FT_FaceRec.glyph");
_Static_assert(sizeof(long) != 8 || offsetof(FtFaceRec, size) == 160, "FT_FaceRec.size");
_Static_assert(sizeof(long) != 8 || offsetof(FtSizeRec, metrics) + offsetof(FtSizeMetrics, height) == 64, "FT_SizeRec.metrics.height");
_Static_assert(sizeof(long) != 8 || offsetof(FtGlyphSlotRec, bitmap) == 152, "FT_GlyphSlotRec.bitmap");
_Static_assert(sizeof(long) != 8 || offsetof(FtGlyphSlotRec, bitmap_left) == 192, "FT_GlyphSlotRec.bitmap_left");
#define FT_LOAD_RENDER (1L << 2)

/* HarfBuzz の hb_glyph_info_t・hb_glyph_position_t (hb-buffer.h)。 */
typedef struct HbGlyphInfo {
    uint32_t codepoint;
    uint32_t mask;
    uint32_t cluster;
    uint32_t var1;
    uint32_t var2;
} HbGlyphInfo;
typedef struct HbGlyphPosition {
    int32_t x_advance;
    int32_t y_advance;
    int32_t x_offset;
    int32_t y_offset;
    uint32_t var;
} HbGlyphPosition;

#define FT_FNS(X)                                                 \
    X(int, FT_Init_FreeType, (void **))                           \
    X(int, FT_New_Face, (void *, const char *, long, FtFaceRec **)) \
    X(int, FT_Set_Char_Size, (FtFaceRec *, long, long, unsigned int, unsigned int)) \
    X(int, FT_Done_Face, (FtFaceRec *))                           \
    X(int, FT_Load_Glyph, (FtFaceRec *, unsigned int, int32_t))
#define HB_FNS(X)                                                                  \
    X(void *, hb_buffer_create, (void))                                            \
    X(void, hb_buffer_add_utf8, (void *, const char *, int, unsigned int, int))   \
    X(void, hb_buffer_guess_segment_properties, (void *))                          \
    X(void, hb_shape, (void *, void *, const void *, unsigned int))                \
    X(HbGlyphInfo *, hb_buffer_get_glyph_infos, (void *, unsigned int *))          \
    X(HbGlyphPosition *, hb_buffer_get_glyph_positions, (void *, unsigned int *))  \
    X(void, hb_buffer_destroy, (void *))                                           \
    X(void *, hb_ft_font_create_referenced, (FtFaceRec *))
FT_FNS(DECL_FN)
HB_FNS(DECL_FN)

static void *ft_lib = NULL;

/* FreeType と HarfBuzz を開いて FreeType を初期化する。使えれば 1。 */
static int text_ready(void) {
    static int state = 0;
    static void *ft = NULL, *hb = NULL;
    static int ft_tried = 0, hb_tried = 0;
    if (state != 0) return state > 0;
    int ok = 1;
    void *h = open_lib("libfreetype.so.6", &ft, &ft_tried);
    ok = h != NULL;
    if (ok) {
        FT_FNS(LOAD_FN)
    }
    if (ok) {
        h = open_lib("libharfbuzz.so.0", &hb, &hb_tried);
        ok = h != NULL;
        if (ok) {
            HB_FNS(LOAD_FN)
        }
    }
    state = (ok && FT_Init_FreeType(&ft_lib) == 0) ? 1 : -1;
    return state > 0;
}

/* フォントのキャッシュ: 同じ (path, size, face_index) なら FT_Face を使い回す。 */
typedef struct FontEntry {
    char *path;
    float size;
    uint32_t face_index;
    FtFaceRec *face;
    void *hb_font;
    struct FontEntry *next;
} FontEntry;

static FontEntry *font_list = NULL;

static FontEntry *load_font(const uint8_t *path, size_t path_len, float size_px, uint32_t face_index) {
    if (!text_ready()) return NULL;
    char *cpath = dup_n(path, path_len);
    if (!cpath) return NULL;
    for (FontEntry *f = font_list; f; f = f->next) {
        if (strcmp(f->path, cpath) == 0 && f->size == size_px && f->face_index == face_index) {
            free(cpath);
            return f;
        }
    }
    FontEntry *f = (FontEntry *)calloc(1, sizeof(FontEntry));
    if (!f) {
        free(cpath);
        return NULL;
    }
    f->path = cpath;
    f->size = size_px;
    f->face_index = face_index;
    if (FT_New_Face(ft_lib, cpath, (long)face_index, &f->face) != 0) {
        free(f->path);
        free(f);
        return NULL;
    }
    FT_Set_Char_Size(f->face, 0, (long)(size_px * 64.0f), 0, 0);
    f->hb_font = hb_ft_font_create_referenced(f->face);
    if (!f->hb_font) {
        FT_Done_Face(f->face);
        free(f->path);
        free(f);
        return NULL;
    }
    f->next = font_list;
    font_list = f;
    return f;
}

/* utf8 (utf8_len バイト) を font_path の face_index 番の面を size_px で成形し、最大 cap 個まで out に書く。返り値は書いた数。 */
size_t ksn_rt_display_text_shape(const uint8_t *font_path, size_t font_len, float size_px, uint32_t face_index, const uint8_t *utf8,
                                 size_t utf8_len, ksn_display_ShapedGlyph *out, size_t cap) {
    DISPLAY_LOCK();
    if (!utf8 || !out || cap == 0 || utf8_len > (size_t)INT32_MAX) return 0;
    FontEntry *f = load_font(font_path, font_len, size_px, face_index);
    if (!f) return 0;
    void *buf = hb_buffer_create();
    hb_buffer_add_utf8(buf, (const char *)utf8, (int)utf8_len, 0, (int)utf8_len);
    hb_buffer_guess_segment_properties(buf);
    hb_shape(f->hb_font, buf, NULL, 0);
    unsigned int glyph_count = 0;
    HbGlyphInfo *info = hb_buffer_get_glyph_infos(buf, &glyph_count);
    HbGlyphPosition *pos = hb_buffer_get_glyph_positions(buf, &glyph_count);
    size_t n = 0;
    for (unsigned int i = 0; i < glyph_count && n < cap; i++) {
        out[n].glyph_id = info[i].codepoint;
        out[n].cluster = info[i].cluster;
        out[n].x_advance = pos[i].x_advance / 64.0f;
        out[n].y_advance = pos[i].y_advance / 64.0f;
        out[n].x_offset = pos[i].x_offset / 64.0f;
        out[n].y_offset = pos[i].y_offset / 64.0f;
        n++;
    }
    hb_buffer_destroy(buf);
    return n;
}

enum { FT_PIXEL_MODE_MONO = 1, FT_PIXEL_MODE_GRAY = 2 };

/* グリフ 1 個を 8 bit 灰色でラスタ化して bitmap (cap バイト) に行は w バイト詰めで書く。left / top はベースラインからのずれ (px)。
   成功で 0、失敗で 0 以外。 */
int32_t ksn_rt_display_text_raster(const uint8_t *font_path, size_t font_len, float size_px, uint32_t face_index, uint32_t glyph_id,
                                   int32_t *out_w, int32_t *out_h, int32_t *out_left, int32_t *out_top, uint8_t *bitmap, size_t cap) {
    DISPLAY_LOCK();
    if (!out_w || !out_h || !out_left || !out_top || !bitmap) return 1;
    FontEntry *f = load_font(font_path, font_len, size_px, face_index);
    if (!f) return 1;
    if (FT_Load_Glyph(f->face, glyph_id, (int32_t)FT_LOAD_RENDER) != 0) return 1;
    FtBitmap *bm = &f->face->glyph->bitmap;
    *out_w = (int32_t)bm->width;
    *out_h = (int32_t)bm->rows;
    *out_left = (int32_t)f->face->glyph->bitmap_left;
    *out_top = (int32_t)f->face->glyph->bitmap_top;
    size_t bytes = (size_t)bm->width * (size_t)bm->rows;
    if (bytes > cap) return 1;
    /* FT_LOAD_RENDER でも埋め込みのビットマップ・PCF などは 1 bit (MONO、行は ceil(width/8) バイト) のまま返る。 */
    if (bm->pixel_mode == FT_PIXEL_MODE_GRAY) {
        for (size_t i = 0; i < (size_t)bm->rows; i++) {
            memcpy(bitmap + i * (size_t)bm->width, bm->buffer + (ptrdiff_t)i * bm->pitch, (size_t)bm->width);
        }
    } else if (bm->pixel_mode == FT_PIXEL_MODE_MONO) {
        for (size_t i = 0; i < (size_t)bm->rows; i++) {
            const unsigned char *row = bm->buffer + (ptrdiff_t)i * bm->pitch;
            for (size_t x = 0; x < (size_t)bm->width; x++) {
                bitmap[i * (size_t)bm->width + x] = (row[x >> 3] >> (7 - (x & 7))) & 1 ? 255 : 0;
            }
        }
    } else {
        return 1;
    }
    return 0;
}

/* 行の高さ (size_px に合わせた FT_Size_Metrics の height。26.6 なので 64 で割る)。フォントが読めなければ size_px。 */
float ksn_rt_display_text_line_height(const uint8_t *font_path, size_t font_len, float size_px, uint32_t face_index) {
    DISPLAY_LOCK();
    FontEntry *f = load_font(font_path, font_len, size_px, face_index);
    if (!f) return size_px;
    return (float)f->face->size->metrics.height / 64.0f;
}

#else /* Linux 以外: 窓・GPU・文字はまだ無い。作る関数は失敗を返す (png_write だけは上で使える)。 */

void *ksn_rt_display_window_create(const uint8_t *title, size_t title_len, int32_t w, int32_t h) {
    (void)title; (void)title_len; (void)w; (void)h;
    return NULL;
}
void ksn_rt_display_window_destroy(void *win) { (void)win; }
size_t ksn_rt_display_poll_events(void *win, ksn_display_Event *out, size_t cap, uint8_t *pool, size_t pool_cap) {
    (void)win; (void)out; (void)cap; (void)pool; (void)pool_cap;
    return 0;
}
void ksn_rt_display_text_input_start(void *win, int32_t x, int32_t y, int32_t w, int32_t h) {
    (void)win; (void)x; (void)y; (void)w; (void)h;
}
void ksn_rt_display_text_input_stop(void *win) { (void)win; }
float ksn_rt_display_display_scale(void *win) {
    (void)win;
    return 1.0f;
}
size_t ksn_rt_display_clipboard_get(void *win, uint8_t *buf, size_t cap) {
    (void)win;
    if (buf && cap) buf[0] = 0;
    return 0;
}
bool ksn_rt_display_clipboard_set(void *win, const uint8_t *text, size_t len) {
    (void)win; (void)text; (void)len;
    return false;
}
bool ksn_rt_display_cursor_set(void *win, int32_t shape) {
    (void)win; (void)shape;
    return false;
}
void *ksn_rt_display_gpu_create(int32_t w, int32_t h) {
    (void)w; (void)h;
    return NULL;
}
void ksn_rt_display_gpu_destroy(void *dev) { (void)dev; }
int32_t ksn_rt_display_gpu_resize(void *dev, int32_t w, int32_t h) {
    (void)dev; (void)w; (void)h;
    return 1;
}
int32_t ksn_rt_display_gpu_begin(void *dev, float r, float g, float b, float a) {
    (void)dev; (void)r; (void)g; (void)b; (void)a;
    return 1;
}
void ksn_rt_display_gpu_draw_rects(void *dev, const ksn_display_Rect *rects, size_t n) {
    (void)dev; (void)rects; (void)n;
}
void ksn_rt_display_gpu_atlas_upload(void *dev, int32_t w, int32_t h, const uint8_t *pixels) {
    (void)dev; (void)w; (void)h; (void)pixels;
}
void ksn_rt_display_gpu_draw_glyphs(void *dev, const ksn_display_GlyphQuad *quads, size_t n) {
    (void)dev; (void)quads; (void)n;
}
void ksn_rt_display_gpu_end(void *dev) { (void)dev; }
size_t ksn_rt_display_gpu_readback(void *dev, uint8_t *out, size_t cap) {
    (void)dev; (void)out; (void)cap;
    return 0;
}
size_t ksn_rt_display_text_shape(const uint8_t *font_path, size_t font_len, float size_px, uint32_t face_index, const uint8_t *utf8,
                                 size_t utf8_len, ksn_display_ShapedGlyph *out, size_t cap) {
    (void)font_path; (void)font_len; (void)size_px; (void)face_index; (void)utf8; (void)utf8_len; (void)out; (void)cap;
    return 0;
}
int32_t ksn_rt_display_text_raster(const uint8_t *font_path, size_t font_len, float size_px, uint32_t face_index, uint32_t glyph_id,
                                   int32_t *out_w, int32_t *out_h, int32_t *out_left, int32_t *out_top, uint8_t *bitmap, size_t cap) {
    (void)font_path; (void)font_len; (void)size_px; (void)face_index; (void)glyph_id;
    (void)out_w; (void)out_h; (void)out_left; (void)out_top; (void)bitmap; (void)cap;
    return 1;
}
float ksn_rt_display_text_line_height(const uint8_t *font_path, size_t font_len, float size_px, uint32_t face_index) {
    (void)font_path; (void)font_len; (void)face_index;
    return size_px;
}
#endif
