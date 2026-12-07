//! 段 2a の EF16 (std.display): ui の C の橋を std へ移した display_rt.c を、VM (ksn が埋め込んだ共有ライブラリを memfd から
//! dlopen) とネイティブ (IR に `@ksn_rt_display_` があるときだけビットコードをつなぐ) の両方で呼べる。利用者のパッケージは
//! `[unsafe]`・`[native]` 無しで std.display を使える。外部ライブラリ (wgpu-native など) が無い環境でも panic せず Err を返す。

#![allow(dead_code, unused_imports)]

mod common;

#[path = "common/scratch.rs"]
mod scratch;

use common::*;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const SRC: &str = "fn t.main() -> () uses [alloc, io.console.out, io.display, io.fs.read, io.fs.write] panics may
    let mut rgba = [0u8; 16]
    rgba[0usize] = 255u8
    rgba[3usize] = 255u8
    rgba[6usize] = 128u8
    rgba[15usize] = 7u8
    match std.display.png_write(\"out.png\", 2i32, 2i32, &rgba) {
        Ok(_) => core.mem.drop(std.io.print_line(\"png ok\"))
        Err(_) => core.mem.drop(std.io.print_line(\"png err\"))
    }
    match std.display.png_write(\"short.png\", 4i32, 4i32, &rgba) {
        Ok(_) => core.mem.drop(std.io.print_line(\"short accepted\"))
        Err(e) => if e == std.display.Error.BadSize {
            core.mem.drop(std.io.print_line(\"short rejected\"))
        }
    }
    let mut glyphs = [t.zero(); 4]
    let n = std.display.shape_text(\"/nonexistent/font.ttf\", 0u32, 12.0f32, \"abc\", &mut glyphs)
    if n == 0usize {
        core.mem.drop(std.io.print_line(\"no font\"))
    }
    match std.display.Gpu.create(16i32, 8i32) {
        Ok(g) => {
            let mut gpu = g
            core.mem.drop(gpu.begin(0.0f32, 0.0f32, 0.0f32, 1.0f32))
            let mut small = [0u8; 8]
            if gpu.readback(&mut small) == 0usize {
                core.mem.drop(std.io.print_line(\"gpu ok\"))
            }
            gpu.close()
        }
        Err(e) => if e == std.display.Error.Unavailable {
            core.mem.drop(std.io.print_line(\"gpu ok\"))
        }
    }
end t.main

fn t.zero() -> std.display.ShapedGlyph uses [] panics never
    std.display.ShapedGlyph {
        glyph_id: 0u32
        cluster: 0u32
        x_advance: 0.0f32
        y_advance: 0.0f32
        x_offset: 0.0f32
        y_offset: 0.0f32
    }
end t.zero
";

const WANT: &str = "png ok\nshort rejected\nno font\ngpu ok\n";

/// PNG の頭 (署名と IHDR の 2x2・8 bit RGBA)。
fn png_head_ok(b: &[u8]) -> bool {
    b.len() > 33 && b[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] && b[12..16] == *b"IHDR" && b[16..24] == [0, 0, 0, 2, 0, 0, 0, 2] && b[24] == 8 && b[25] == 6
}

#[test]
fn std_display_runs_without_unsafe_or_native_in_vm_and_native() {
    let t = Tmp::new("display_png", SRC);
    let o = run(&["check"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let toml = fs::read_to_string(t.0.join("kasane.toml")).unwrap();
    assert!(!toml.contains("[unsafe]") && !toml.contains("[native]"), "{}", toml);
    // 外部ライブラリを引かない環境にそろえる (SDL3・wgpu-native が系にあっても結果の行は同じ)。
    let r = Command::new(exe()).args(["run", "--engine=vm"]).current_dir(&t.0).env("LD_LIBRARY_PATH", "/nonexistent").output().unwrap();
    assert_eq!(r.status.code(), Some(0), "vm: {}", text(&r.stderr));
    assert_eq!(text(&r.stdout), WANT, "vm: {}", text(&r.stderr));
    let vm_png = fs::read(t.0.join("out.png")).unwrap();
    assert!(png_head_ok(&vm_png), "{:?}", &vm_png[..vm_png.len().min(40)]);
    assert!(!t.0.join("short.png").exists());
    if cfg!(windows) {
        return;
    }
    let _ = fs::remove_file(t.0.join("out.png"));
    let cache = scratch::Scratch::at(format!("ksn_cache_display_{}", std::process::id()));
    let o = Command::new(exe()).args(["build", "--backend", "llvm"]).current_dir(&t.0).env("KSN_CACHE_DIR", &cache).output().unwrap();
    let p: PathBuf = t.0.join("target").join("debug").join("t");
    assert!(artifact_is_native(&p), "ネイティブに下ろせず退避した: {}{}", text(&o.stdout), text(&o.stderr));
    // ビットコードをつなぐ道では実行時の C (.display.c など) を書き出さない (書いても消す)。
    let left: Vec<String> = fs::read_dir(t.0.join("target").join("debug")).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".c")).collect();
    assert!(left.is_empty(), "実行時の C が残った: {:?}", left);
    let r = Command::new(&p).current_dir(&t.0).env("LD_LIBRARY_PATH", "/nonexistent").output().unwrap();
    assert_eq!(r.status.code(), Some(0), "native: {}", text(&r.stderr));
    assert_eq!(text(&r.stdout), WANT, "native: {}", text(&r.stderr));
    assert_eq!(fs::read(t.0.join("out.png")).unwrap(), vm_png, "VM とネイティブの PNG が違う");
    // 外部ライブラリは実行時に名前で dlopen するので、実行ファイルの DT_NEEDED には載らない。
    let bin = fs::read(&p).unwrap();
    for lib in ["libSDL3.so", "libwgpu_native.so", "libfreetype.so", "libharfbuzz.so"] {
        let needle = lib.as_bytes();
        let n = bin.windows(needle.len()).filter(|w| *w == needle).count();
        assert!(n <= 1, "{} が 2 回以上ある (DT_NEEDED に載った?)", lib);
    }
}

/// GPU の描画の位置と覆い (C8-1〜C8-4) と行の高さ (C8-5b)。32x16 に描いて画素を確かめ、違った項目の名前だけを書く。
/// 背景は begin の色 (赤) で 1 度だけ塗る (2 回目の draw_rects で前の四角が消えない)。四角を 1 回の draw で並べても、
/// 四角の間につなぎの三角形を描かない。グリフはアトラスの値 (.r) で覆い、(x, y) から w×h に描く (右下へずれない)。
/// 何も描かずに readback したフレームも begin の色 (青) で塗られる (前のフレームの絵が残らない)。
const GPU_SRC: &str = "fn t.main() -> () uses [@USES@] panics may
@LH@    let mut gpu = match std.display.Gpu.create(32i32, 16i32) {
        Ok(g) => g
        Err(_) => {
            core.mem.drop(std.io.print_line(\"no gpu\"))
            return
        }
    }
    core.mem.drop(gpu.begin(1.0f32, 0.0f32, 0.0f32, 1.0f32))
    let a = t.rect(0.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32)
    let b = t.rect(28.0f32, 12.0f32, 0.0f32, 0.0f32, 1.0f32)
    gpu.draw_rects(&[a, b])
    let c = t.rect(0.0f32, 12.0f32, 0.0f32, 1.0f32, 0.0f32)
    gpu.draw_rects(&[c])
    let mut atlas = [0u8; 64]
    let mut row = 0usize
    while row < 8usize {
        let mut col = 0usize
        while col < 4usize {
            atlas[row * 8usize + col] = 255u8
            col = col + 1usize
        }
        row = row + 1usize
    }
    core.mem.drop(gpu.atlas_upload(8i32, 8i32, &atlas))
    let one = 1.0f32
    let q = std.display.GlyphQuad {
        x: 8.0f32
        y: 0.0f32
        w: 8.0f32
        h: 8.0f32
        u0: 0.0f32
        v0: 0.0f32
        u1: 8.0f32 / 1024.0f32
        v1: 8.0f32 / 1024.0f32
        cr: one
        cg: one
        cb: one
        ca: one
    }
    gpu.draw_glyphs(&[q])
    gpu.finish()
    let mut rgba = [0u8; 2048]
    let got = gpu.readback(&mut rgba)
    core.mem.drop(gpu.begin(0.0f32, 0.0f32, 1.0f32, 1.0f32))
    gpu.finish()
    let mut empty = [0u8; 2048]
    let got2 = gpu.readback(&mut empty)
    gpu.close()
    if got != 2048usize || got2 != 2048usize {
        core.mem.drop(std.io.print_line(\"bad readback\"))
        return
    }
    t.want(&rgba, 30usize, 1usize, 255u8, 0u8, 0u8, \"background\")
    t.want(&rgba, 1usize, 1usize, 0u8, 0u8, 255u8, \"rect a kept\")
    t.want(&rgba, 30usize, 14usize, 0u8, 0u8, 255u8, \"rect b\")
    t.want(&rgba, 1usize, 14usize, 0u8, 255u8, 0u8, \"rect c\")
    t.want(&rgba, 20usize, 10usize, 255u8, 0u8, 0u8, \"no bridge\")
    t.want(&rgba, 9usize, 4usize, 255u8, 255u8, 255u8, \"glyph ink\")
    t.want(&rgba, 14usize, 4usize, 255u8, 0u8, 0u8, \"glyph blank\")
    t.want(&rgba, 18usize, 12usize, 255u8, 0u8, 0u8, \"glyph not shifted\")
    t.want(&empty, 30usize, 1usize, 0u8, 0u8, 255u8, \"empty frame cleared\")
    core.mem.drop(std.io.print_line(\"done\"))
end t.main

fn t.rect(x: f32, y: f32, r: f32, g: f32, b: f32) -> std.display.Rect uses [] panics never
    std.display.Rect {
        x: x
        y: y
        w: 4.0f32
        h: 4.0f32
        r: 0.0f32
        cr: r
        cg: g
        cb: b
        ca: 1.0f32
    }
end t.rect

fn t.want(rgba: &[u8], x: usize, y: usize, r: u8, g: u8, b: u8, what: &str) -> () uses [io.console.out] panics may
    let i = (y * 32usize + x) * 4usize
    if rgba[i] != r || rgba[i + 1usize] != g || rgba[i + 2usize] != b {
        core.mem.drop(std.io.print_line(what))
    }
end t.want
";

/// 行の高さが文字の大きさに比例するか (直す前は大きさによらず face->height / 64 だった)。フォントが無ければ line_height は
/// size_px を返して比が 4 のまま素通りするので、そのときは入れずに SKIP と書く。
const LH_SRC: &str = "    let h10 = std.display.line_height(\"@FONT@\", 0u32, 10.0f32)
    let h40 = std.display.line_height(\"@FONT@\", 0u32, 40.0f32)
    let ratio = h40 / h10
    if ratio < 3.5f32 || ratio > 4.5f32 {
        core.mem.drop(std.io.print_line(\"bad line_height\"))
    }
";

#[test]
fn gpu_draws_quads_in_place_and_line_height_scales() {
    if cfg!(windows) {
        return;
    }
    let font = ["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", "/mnt/c/Windows/Fonts/msgothic.ttc"]
        .into_iter()
        .find(|p| std::path::Path::new(p).exists());
    let (lh, uses) = match font {
        Some(f) => (LH_SRC.replace("@FONT@", f), "alloc, io.console.out, io.display, io.fs.read"),
        None => {
            eprintln!("SKIP: フォントが無いので line_height は確かめない");
            (String::new(), "io.console.out, io.display")
        }
    };
    let t = Tmp::new("display_gpu", &GPU_SRC.replace("@LH@", &lh).replace("@USES@", uses));
    let o = run(&["check"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    // wgpu-native は ui/tools/fetch_wgpu.sh の置き場 (KSN_DEPS、既定 ~/ksn-deps) からも引く。無ければ "no gpu" で GPU の側は飛ばす。
    let deps = std::env::var("KSN_DEPS").unwrap_or_else(|_| format!("{}/ksn-deps", std::env::var("HOME").unwrap_or_default()));
    let ld = format!("{}/wgpu-native-29.0.1.1/lib:{}", deps, std::env::var("LD_LIBRARY_PATH").unwrap_or_default());
    let r = Command::new(exe()).args(["run", "--engine=vm"]).current_dir(&t.0).env("LD_LIBRARY_PATH", &ld).output().unwrap();
    let out = text(&r.stdout);
    assert_eq!(r.status.code(), Some(0), "vm: {}{}", out, text(&r.stderr));
    if out.ends_with("no gpu\n") {
        assert_eq!(out, "no gpu\n", "vm: {}", text(&r.stderr));
        eprintln!("SKIP: wgpu-native が無いので GPU の描画は確かめない");
        return;
    }
    assert_eq!(out, "done\n", "vm: {}", text(&r.stderr));
    let cache = scratch::Scratch::at(format!("ksn_cache_display_gpu_{}", std::process::id()));
    let o = Command::new(exe()).args(["build", "--backend", "llvm"]).current_dir(&t.0).env("KSN_CACHE_DIR", &cache).output().unwrap();
    let p: PathBuf = t.0.join("target").join("debug").join("t");
    assert!(artifact_is_native(&p), "ネイティブに下ろせず退避した: {}{}", text(&o.stdout), text(&o.stderr));
    let r = Command::new(&p).current_dir(&t.0).env("LD_LIBRARY_PATH", &ld).output().unwrap();
    assert_eq!(text(&r.stdout), "done\n", "native: {}", text(&r.stderr));
}
