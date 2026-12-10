//! 段 5 M3 の残り: 定数パラメータ (`fn t.fill[const M: usize]`) の単相化と、`[T; N]` を値で返す関数。
//! VM が木走査へ退避せず、VM とネイティブの出力が一致すること (木走査は `M` を解決できないので比べない)。

#[allow(dead_code, unused_imports)]
mod common;

use common::{build_native_strict, run, text, Tmp};
use std::process::Command;

const SRC: &str = r#"fn t.fill[const M: usize](x: u8) -> [u8; M] uses [] panics never
    [x; M]
end t.fill

fn t.mk(x: u8) -> [u8; 2] uses [] panics never
    [x; 2]
end t.mk

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    let f = t.fill::<2>(9u8)
    let g = t.fill::<3>(4u8)
    let h = t.mk(7u8)
    if f[1usize] == 9u8 && g[2usize] == 4u8 && h[1usize] == 7u8 {
        std.io.print_line("ok")?
    }
    Ok(())
end t.main
"#;

#[test]
fn const_param_mono_and_array_return() {
    let t = Tmp::new("s5m56_const_param", SRC);
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(!vm_err.contains("vm engine skipped"), "VM が退避した: {}", vm_err);
    assert_eq!(text(&vm.stdout), "ok\n");
    let (bt, exe, out) = build_native_strict("s5m56_const_param_native", SRC, true);
    let exe = exe.unwrap_or_else(|| panic!("ネイティブの実行ファイルがない: {}", out));
    let nat = Command::new(&exe).current_dir(&bt.0).output().unwrap();
    assert_eq!(text(&nat.stdout), "ok\n");
}
