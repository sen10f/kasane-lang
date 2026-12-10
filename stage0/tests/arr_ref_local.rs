//! `&[T; K]` (長さが定数名) のパラメータの `len()` で Rust の panic を出さず、配列を返す関数の結果の局所 `&f` を渡しても VM とネイティブが一致する。

mod common;

use common::{build_native_strict, run, text, Tmp};

#[test]
fn array_returned_local_ref_native() {
    let src = r#"const t.K: usize = 2usize

fn t.fill[const M: usize](x: u8) -> [u8; M] uses [] panics never
    [x; M]
end t.fill

fn t.sum(a: &[u8; t.K]) -> usize uses [] panics never
    a.len()
end t.sum

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    let f = t.fill::<2>(9u8)
    core.check.eq(t.sum(&f), 2usize)
    match std.io.print_line("ok") {
        Ok(_x) => Ok(())
        Err(_e) => core.panic.panic("io")
    }
end t.main
"#;
    let t = Tmp::new("arr_ref_local", src);
    let o = run(&["run"], &t.0);
    assert_eq!(o.status.code(), Some(0), "run: {}{}", text(&o.stderr), text(&o.stdout));
    assert_eq!(text(&o.stdout), "ok\n");
    for release in [false, true] {
        let (bt, exe, out) = build_native_strict(&format!("arr_ref_local_{}", release), src, release);
        let p = exe.unwrap_or_else(|| panic!("ネイティブの実行ファイルが無い (release: {}): {}", release, out));
        let o = std::process::Command::new(&p).current_dir(&bt.0).output().unwrap();
        assert_eq!(o.status.code(), Some(0), "release {}: {}{}", release, text(&o.stdout), text(&o.stderr));
        assert_eq!(text(&o.stdout), "ok\n");
    }
}
