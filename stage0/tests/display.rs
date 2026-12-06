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

const SRC: &str = "fn t.main() -> () uses [alloc, io.console, io.fs] panics may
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
