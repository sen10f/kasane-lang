//! バンドル (インタプリタ同梱の実行体) を廃止した後の `ksn build` の成果物の確かめ。
//! `target/<kind>` にはネイティブの実行ファイルだけが置かれ (`pkg/`・`stdlib/`・`ksn` の写しは作らない)、
//! `KSN_CACHE_DIR` がパッケージの中を指していても、ビルドを重ねて入れ子に膨らまず、実行ファイルが動くこと。

mod common;
use common::*;

use std::fs;
use std::process::Command;

const PROG: &str = "fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never
    core.mem.drop(std.io.print_line(\"native ok\"))
    Ok(())
end t.main
";

fn check(name: &str, cache_name: &str) {
    let t = Tmp::new(name, PROG);
    let cache = t.0.join(cache_name);
    fs::create_dir_all(&cache).unwrap();
    // キャッシュの置き場は自分だけが書ける (0700) ことが求められる。
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&cache, fs::Permissions::from_mode(0o700)).unwrap();
    }
    fs::write(cache.join("dummy"), "cached bytes").unwrap();
    // ビルドの残骸が `target/` にあっても作り直しで消える。
    fs::create_dir_all(t.0.join("target").join("debug")).unwrap();
    fs::write(t.0.join("target").join("debug").join("stale.bin"), "stale").unwrap();
    for _ in 0..2usize {
        let o = run_with_env(&["build"], &t.0, &[("KSN_CACHE_DIR", cache.to_str().unwrap())]);
        let out = text(&o.stdout) + &text(&o.stderr);
        assert_eq!(o.status.code(), Some(0), "build must succeed: {out}");
        assert!(!out.contains("interpreter bundle"), "{out}");
    }
    let d = t.0.join("target").join("debug");
    for n in ["pkg", "stdlib", "ksn", "t.cmd", "stale.bin", ".ksn-artifact"] {
        assert!(!d.join(n).exists(), "バンドルの残りがある: {n}");
    }
    let exe = d.join(if cfg!(windows) { "t.exe" } else { "t" });
    let o = Command::new(&exe).output().expect("run native");
    assert_eq!(o.status.code(), Some(0), "native must run: {}", text(&o.stderr));
    assert_eq!(text(&o.stdout).trim(), "native ok");
}

#[test]
fn build_writes_only_the_native_executable_with_a_dot_cache_dir() {
    check("bundle_copy", ".cache");
}

#[test]
fn build_writes_only_the_native_executable_with_a_nondot_cache_dir() {
    check("bundle_copy_nondot", "cache");
}
