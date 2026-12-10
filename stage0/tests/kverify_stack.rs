//! G12 の (s) (設計_信頼の変換.md 2.12): 上界が示せた根 (再帰なし・間接呼び出しなし) について、LLVM の関数ごとの枠から出した
//! S(r) (`KSN_DEPTH_STATS` + `KSN_FRAME_SIZES_IN` が出す `STACK` の行) が、ネイティブ (Linux) で実際に使ったスタックの量以上であること。
//! 実測は、ビルドのときの `KSN_STACK_PEAK` で入口の終わりに入る `ksn_rt_stack_peak` (kir_rt.c) の `STACKPEAK <バイト>` の行
//! (入口のスタックのうち触れた一番低い所。枠の表は `KSN_FRAME_SIZES_OUT`)。

mod common;
use common::*;
use std::process::Command;

/// ネイティブを作って走らせ、(枠の表のパス, 実測のバイト数) を返す。入口が終わりまで走らない (途中の exit など) ときは `None`。
fn measure(dir: &std::path::Path, tag: &str, release: bool) -> Option<(std::path::PathBuf, u64)> {
    let tab = dir.join(format!("frames_{}.tsv", tag));
    let cache = Scratch::at(format!("ksn_cache_{}_{}", std::process::id(), tag));
    let mut c = Command::new(exe());
    c.args(["build"]).current_dir(dir).env("KSN_CACHE_DIR", &cache).env("KSN_FRAME_SIZES_OUT", &tab).env("KSN_STACK_PEAK", "1");
    if release {
        c.args(["--release", "--allow-bundle"]);
    }
    let o = c.output().unwrap();
    let out = text(&o.stdout) + &text(&o.stderr);
    let name = std::fs::read_to_string(dir.join("kasane.toml")).unwrap().lines().find_map(|l| l.strip_prefix("name = ")).unwrap().trim().trim_matches('"').to_string();
    let p = dir.join("target").join(if release { "release" } else { "debug" }).join(name);
    assert!(artifact_is_native(&p), "ネイティブにならなかった: {}", out);
    let r = Command::new(&p).current_dir(dir).stdin(std::process::Stdio::null()).output().unwrap();
    let peak = text(&r.stderr).lines().find_map(|l| l.strip_prefix("STACKPEAK ")?.parse::<i64>().ok())?;
    assert!(peak > 0, "実測できない");
    Some((tab, peak as u64))
}

/// 根の S(r)。
fn s_of(dir: &std::path::Path, tab: &std::path::Path, root: &str) -> u64 {
    let o = run_with_env(&["check"], dir, &[("KSN_DEPTH_STATS", "1"), ("KSN_CHECK_CACHE", "0"), ("KSN_FRAME_SIZES_IN", tab.to_str().unwrap())]);
    text(&o.stderr)
        .lines()
        .find_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f.len() == 5 && f[0] == "STACK" && f[2] == root).then(|| f[4].parse().unwrap())
        })
        .unwrap_or_else(|| panic!("{} の STACK の行が無い: {}", root, text(&o.stderr)))
}

const C_ALLOW: u64 = 4096;

fn check_root(name: &str, src: &str, root: &str) {
    for release in [false, true] {
        let t = Tmp::new(&format!("{}_{}", name, release), src);
        let (tab, peak) = measure(&t.0, &format!("{}{}", name, release), release).unwrap_or_else(|| panic!("{}: 入口が終わりまで走らない", name));
        let s = s_of(&t.0, &tab, root);
        eprintln!("G12S {} release={} S(r)={} 実測={}", name, release, s, peak);
        // 実測には、KIR の木の外で C の実行時・libc が使う分 (入口の signal・終わりの flush など。余白 `STACK_MARGIN` = 1 MiB が受ける) も入る。
        // それを `C_ALLOW` で見込んで、S(r) + C_ALLOW ≥ 実測を見る。枠の大きい根 (下の試験) では S(r) が C の分より十分大きいので、
        // 上界が低すぎる (枠の取りこぼし・鎖の取りこぼし) と C_ALLOW では隠れず、落ちる。
        assert!(s + C_ALLOW >= peak, "{} (release={}): S(r)={} + {} が実測 {} を下回る", name, release, s, C_ALLOW, peak);
    }
}

#[test]
fn s_of_an_acyclic_entry_covers_the_measured_stack() {
    if !clang_available() || cfg!(not(target_os = "linux")) {
        return;
    }
    let src = "fn t.c(x: u64) -> u64 uses [] panics never\n    (core.num.Wrapping.new(x) + core.num.Wrapping.new(1u64)).get()\nend t.c\n\n\
         fn t.b(x: u64) -> u64 uses [] panics never\n    (core.num.Wrapping.new(t.c(x)) * core.num.Wrapping.new(2u64)).get()\nend t.b\n\n\
         fn t.a(x: u64) -> u64 uses [] panics never\n    (core.num.Wrapping.new(t.b(x)) + core.num.Wrapping.new(t.c(x))).get()\nend t.a\n\n\
         fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    let r = t.a(1u64)\n    core.mem.drop(r)\n    Ok(())\nend t.main\n";
    check_root("kvs_chain", src, "t.main");
}

#[test]
fn s_of_an_entry_with_big_frames_covers_the_measured_stack() {
    if !clang_available() || cfg!(not(target_os = "linux")) {
        return;
    }
    // 各関数が 4 KiB の配列を持つ鎖。配列を C の関数 (乱数の充填) に渡すので、LLVM は配列も呼び出しも消せない。
    let f = |name: &str, callee: &str| {
        format!(
            "fn t.{n}(x: usize) -> u8 uses [rand] panics may\n    let mut buf = [0u8; 4096]\n    core.mem.drop(std.rand.fill_secure(&mut buf))\n    buf[x] ^ t.{c}(x)\nend t.{n}\n\n",
            n = name,
            c = callee
        )
    };
    let leaf = "fn t.leaf(x: usize) -> u8 uses [rand] panics may\n    let mut buf = [0u8; 4096]\n    core.mem.drop(std.rand.fill_secure(&mut buf))\n    buf[x]\nend t.leaf\n\n";
    let src = format!(
        "{}{}{}fn t.main() -> Result<(), std.io.Error> uses [rand, env.args] panics may\n    core.mem.drop(t.a(std.env.arg_count()))\n    Ok(())\nend t.main\n",
        f("a", "b"),
        f("b", "leaf"),
        leaf
    );
    check_root("kvs_big", &src, "t.main");
}

/// examples の、入口に上界がある (再帰・間接呼び出し・extern が無い) パッケージ。stdin なしで走らせ、入口が最後まで走ったものだけを見る。
#[test]
fn s_of_example_entries_covers_the_measured_stack() {
    if !clang_available() || cfg!(not(target_os = "linux")) {
        return;
    }
    let ex = root().join("examples");
    let tmp = std::env::temp_dir().join(format!("ksn_g12_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let mut seen = 0;
    for d in ["features", "more_coll", "more_str", "native", "tour", "plugins", "tutorial_cross"] {
        let dir = tmp.join(d);
        assert!(Command::new("cp").arg("-r").arg(ex.join(d)).arg(&dir).status().unwrap().success());
        let _ = std::fs::remove_dir_all(dir.join("target"));
        for release in [false, true] {
            let Some((tab, peak)) = measure(&dir, &format!("{}{}", d, release), release) else {
                eprintln!("G12S {} release={} 入口が終わりまで走らない (見送り)", d, release);
                continue;
            };
            let s = s_of(&dir, &tab, &format!("{}.main", d));
            eprintln!("G12S {} release={} S(r)={} 実測={}", d, release, s, peak);
            assert!(s + C_ALLOW >= peak, "{} (release={}): S(r)={} + {} が実測 {} を下回る", d, release, s, C_ALLOW, peak);
            seen += 1;
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(seen >= 8, "測れた根が少ない: {}", seen);
}
