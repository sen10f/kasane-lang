//! ネイティブ (KIR) に下ろせない形の警告 (`ksn check` の W9040) と、`ksn build --release` の E9040 の一覧の中身。

#![allow(dead_code, unused_imports)]

#[path = "common/first.rs"]
mod first;
mod common;

use common::{run, run_with_env, text, Tmp};

/// `ksn fmt` の出力と同じ形の入力 (E0020 にならないように、そのまま書く)。連鎖した `std.io.stdout().flush()` は、
/// 今の下ろしが段階 1 の対象外として拒む (メソッドの連鎖の受け手)。`std.thread.sleep` は下ろせるようになったので使わない。
const SLEEP: &str = "fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never
    t.nap()?
    Ok(())
end t.main

fn t.nap() -> Result<(), std.io.Error> uses [io.console.out] panics never
    std.io.stdout().flush()?
    Ok(())
end t.nap
";

/// 下ろせる形だけの入力 (整数の演算と戻り値)。警告は出ない。
const LOWERABLE: &str = "fn t.add(a: i32, b: i32) -> i32 uses [] panics never
    a.wrapping_add(b)
end t.add

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    let _x = t.add(1i32, 2i32)
    Ok(())
end t.main
";

#[test]
fn unlowerable_use_is_warned_in_check_as_non_fatal() {
    let t = Tmp::new_raw("native_warn_check", SLEEP);
    let o = run(&["check", "--json", "--native"], &t.0);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "警告は致命でない: {}", out);
    assert!(out.contains("\"code\": \"W9040\"") && out.contains("\"fatal\": false"), "{}", out);
    assert!(out.contains("flush") && out.contains("t.nap"), "理由と関数が出る: {}", out);
    // 使う所 (`flush` の行 = 7 行目) を指す。
    assert!(out.contains("\"line\": 7"), "{}", out);
}

#[test]
fn warning_is_printed_in_human_format_with_non_fatal_marker() {
    let t = Tmp::new_raw("native_warn_human", SLEEP);
    let o = run(&["check", "--native"], &t.0);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{}", out);
    assert!(out.contains("W9040 (non-fatal):"), "{}", out);
}

#[test]
fn lowerable_program_gets_no_warning() {
    let t = Tmp::new_raw("native_warn_ok", LOWERABLE);
    let o = run(&["check", "--json", "--native"], &t.0);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{}", out);
    assert!(!out.contains("W9040"), "下ろせる形に警告が出た: {}", out);
}

#[test]
fn plain_check_gives_no_w9040() {
    // 通常の `ksn check` は W9040 を出さない (`--native` のときだけ)。下ろせない形でも、出力は変わらない。
    for (name, src) in [("native_warn_plain_sleep", SLEEP), ("native_warn_plain_ok", LOWERABLE)] {
        let t = Tmp::new_raw(name, src);
        let o = run(&["check", "--json"], &t.0);
        let out = text(&o.stdout);
        assert_eq!(o.status.code(), Some(0), "{}", out);
        assert!(!out.contains("W9040"), "通常の check に W9040 が出た: {}", out);
    }
}

#[test]
fn release_build_list_has_no_rt_panic_noise() {
    let t = Tmp::new_raw("native_warn_release", SLEEP);
    let cache = std::env::temp_dir().join(format!("w1c_native_warn_cache_{}", std::process::id()));
    let o = run_with_env(&["build", "--release"], &t.0, &[("KSN_CACHE_DIR", cache.to_str().unwrap())]);
    let err = text(&o.stderr) + &text(&o.stdout);
    let _ = std::fs::remove_dir_all(&cache);
    assert_ne!(o.status.code(), Some(0), "{}", err);
    assert!(err.contains("E9040") && err.contains("flush"), "{}", err);
    assert!(!err.contains("rt_panic"), "E9040 の一覧に無関係な rt_panic が出た: {}", err);
}

#[test]
fn json_w9040_carries_d3_class_and_table_row() {
    // 段 1b の 1bS: `--json` の W9040 に D3 の 3 分け (d3-unsupported.md) の分類と表の行が載る。人の読む形は変えない。
    let t = Tmp::new_raw("native_warn_d3", SLEEP);
    let o = run(&["check", "--json", "--native"], &t.0);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{}", out);
    let w = out.lines().find(|l| l.contains("\"code\": \"W9040\"")).expect("W9040 が出る");
    assert!(w.contains("\"d3_class\": \"lower\""), "メソッドの連鎖の受け手は「下ろし」: {}", w);
    assert!(!w.contains("\"d3_row\": 0"), "表の行が引ける: {}", w);
    let o = run(&["check", "--native"], &t.0);
    assert!(!text(&o.stdout).contains("d3_"), "人の読む形には出さない");
}

// ---- 段 1b の D3-1 (`KSN_1B=d3`): 既定の check で下ろせない形を出す。fix・正規形の分類は E9041、下ろしの分類は W9040。

/// 行 147 (fix): 所有物を持つ Option の unwrap_or。
const D3_UNWRAP_OR: &str = r#"fn t.f(o: Option<std.string.String>) -> usize uses [alloc] panics never
    let d = match std.string.String.from_str("x") {
        Ok(v) => v
        Err(_) => return 0usize
    }
    let s = o.unwrap_or(d)
    s.len()
end t.f

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics never
    let s = match std.string.String.from_str("abc") {
        Ok(v) => v
        Err(_) => return Ok(())
    }
    if t.f(Some(s)) == 3usize {
        std.io.print_line("some 3")?
    }
    if t.f(None) == 1usize {
        std.io.print_line("none 1")?
    }
    Ok(())
end t.main
"#;

/// 行 149 (fix): 所有物を持つ Option の map。
const D3_MAP: &str = r#"fn t.f(o: Option<std.string.String>) -> Option<usize> uses [] panics never
    o.map(fn(s: std.string.String) -> usize capture [] {
        s.len()
    })
end t.f

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics never
    let s = match std.string.String.from_str("abc") {
        Ok(v) => v
        Err(_) => return Ok(())
    }
    let n = match t.f(Some(s)) {
        Some(k) => k
        None => 0usize
    }
    if n == 3usize {
        std.io.print_line("some 3")?
    }
    if t.f(None) is None {
        std.io.print_line("none")?
    }
    Ok(())
end t.main
"#;

/// 行 52 (正規形): 一時の値のフィールドからの所有物の移動。
const D3_TEMP_FIELD: &str = r#"type t.S
    name: Option<std.string.String>
    n: u32
end t.S

fn t.f() -> usize uses [] panics never
    match t.mk().name {
        Some(v) => v.len()
        None => 0usize
    }
end t.f

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    let _n = t.f()
    Ok(())
end t.main

fn t.mk() -> t.S uses [] panics never
    t.S {
        name: None
        n: 1u32
    }
end t.mk
"#;

/// 行 147 を書き換え先のとおりに直した形 (`Some` の腕で既定値を捨てる)。
const D3_UNWRAP_OR_FIXED: &str = r#"fn t.f(o: Option<std.string.String>) -> usize uses [alloc] panics never
    let d = match std.string.String.from_str("x") {
        Ok(v) => v
        Err(_) => return 0usize
    }
    let s = match o {
        Some(x) => {
            core.mem.drop(d)
            x
        }
        None => d
    }
    s.len()
end t.f

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics never
    let n = t.f(None)
    if n == 1usize {
        std.io.print_line("one")?
    }
    Ok(())
end t.main
"#;

/// 行 149 を書き換え先のとおりに直した形。
const D3_MAP_FIXED: &str = r#"fn t.f(o: Option<std.string.String>) -> Option<usize> uses [] panics never
    match o {
        Some(s) => Some(s.len())
        None => None
    }
end t.f

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never
    if t.f(None) is None {
        std.io.print_line("none")?
    }
    Ok(())
end t.main
"#;

/// 試験の本体の中の行 147。
const D3_IN_TEST: &str = r#"fn t.main() -> Result<(), std.io.Error> uses [] panics never
    Ok(())
end t.main

test t.main.test_uw
    let o: Option<std.string.String> = None
    let d = std.string.String.new()
    core.check.eq(o.unwrap_or(d).len(), 0usize)
end t.main.test_uw
"#;

/// `KSN_1B=d3` (と追加の環境変数) でキャッシュなしに `ksn <args>` を走らせ、(終了コード, 標準出力)。
fn d3_run(args: &[&str], t: &Tmp, env: &[(&str, &str)]) -> (Option<i32>, String) {
    let mut e = vec![("KSN_1B", "d3"), ("KSN_CHECK_CACHE", "0")];
    e.extend_from_slice(env);
    let o = run_with_env(args, &t.0, &e);
    (o.status.code(), text(&o.stdout) + &text(&o.stderr))
}

#[test]
fn d3_fix_and_canon_rows_are_e9041_with_the_rewrite() {
    for (name, src, class, to) in [
        ("d3_uwor", D3_UNWRAP_OR, "fix", "core.mem.drop(d)"),
        ("d3_map", D3_MAP, "fix", "Some(<閉包の本体>)"),
        ("d3_tmpf", D3_TEMP_FIELD, "canon", "let u = make_user()"),
    ] {
        let t = Tmp::new_raw(name, src);
        // 切 (既定): 今と同じで、W9040 も出ない。
        let o = run_with_env(&["check", "--json"], &t.0, &[("KSN_CHECK_CACHE", "0")]);
        let out = text(&o.stdout);
        assert_eq!(o.status.code(), Some(0), "{}: {}", name, out);
        assert!(!out.contains("E9041") && !out.contains("W9040"), "{}: {}", name, out);
        // 入: 致命の E9041 で、書き換え先と分類が載る。`--native` は同じ動きの別名。
        for native in [false, true] {
            let args: &[&str] = if native { &["check", "--json", "--native"] } else { &["check", "--json"] };
            let (rc, out) = d3_run(args, &t, &[]);
            assert_eq!(rc, Some(1), "{}: {}", name, out);
            let e = out.lines().find(|l| l.contains("\"code\": \"E9041\"")).unwrap_or_else(|| panic!("{}: E9041 が出ない: {}", name, out));
            assert!(e.contains("\"fatal\": true") && e.contains(to) && e.contains(&format!("\"d3_class\": \"{}\"", class)), "{}: {}", name, e);
            assert!(e.contains("\"file\": \"src/t.ksnl\""), "{}: {}", name, e);
        }
        // `--borrowck` の値で出たり消えたりしない。
        for bc in ["ast", "kir"] {
            let (rc, out) = d3_run(&["check", "--json"], &t, &[("KSN_BORROWCK", bc)]);
            assert!(rc == Some(1) && out.contains("\"code\": \"E9041\""), "{} {}: {}", name, bc, out);
        }
        // `--allow-unlowerable` は W9040 に下げる。
        let (rc, out) = d3_run(&["check", "--json", "--allow-unlowerable"], &t, &[]);
        assert_eq!(rc, Some(0), "{}: {}", name, out);
        assert!(out.contains("\"code\": \"W9040\"") && !out.contains("E9041"), "{}: {}", name, out);
    }
}

#[test]
fn d3_lowering_class_stays_a_non_fatal_warning() {
    let t = Tmp::new_raw("d3_lower", SLEEP);
    let (rc, out) = d3_run(&["check", "--json"], &t, &[]);
    assert_eq!(rc, Some(0), "{}", out);
    assert!(out.contains("\"code\": \"W9040\"") && out.contains("\"d3_class\": \"lower\"") && !out.contains("E9041"), "{}", out);
}

#[test]
fn d3_rewritten_forms_check_clean_and_build_natively() {
    for (name, src, want) in [("d3_uwor_fixed", D3_UNWRAP_OR_FIXED, "one\n"), ("d3_map_fixed", D3_MAP_FIXED, "none\n")] {
        let t = Tmp::new_raw(name, src);
        let (rc, out) = d3_run(&["check", "--json"], &t, &[]);
        assert_eq!(rc, Some(0), "{}: {}", name, out);
        assert!(!out.contains("E9041") && !out.contains("W9040"), "{}: {}", name, out);
        let (bt, p, out) = common::build_native_strict(name, src, true);
        let p = p.unwrap_or_else(|| panic!("{}: ネイティブに下ろせない: {}", name, out));
        let o = std::process::Command::new(&p).current_dir(&bt.0).output().unwrap();
        assert_eq!((o.status.code(), text(&o.stdout)), (Some(0), want.to_string()), "{}", name);
        let vm = run(&["run"], &t.0);
        assert_eq!(text(&vm.stdout), want, "{}: VM", name);
    }
}

#[test]
fn d3_test_bodies_are_roots() {
    let t = Tmp::new_raw("d3_test_root", D3_IN_TEST);
    let o = run_with_env(&["check", "--json"], &t.0, &[("KSN_CHECK_CACHE", "0")]);
    assert_eq!(o.status.code(), Some(0), "切では試験の本体を下ろさない: {}", text(&o.stdout));
    let (rc, out) = d3_run(&["check", "--json"], &t, &[]);
    assert_eq!(rc, Some(1), "{}", out);
    assert!(out.contains("\"code\": \"E9041\"") && out.contains("t.main.test_uw"), "{}", out);
}

#[test]
fn d3_forms_in_a_dependency_are_not_errors() {
    let t = Tmp::new_raw("d3_dep", "");
    let root = t.0.clone();
    std::fs::create_dir_all(root.join("dep/src")).unwrap();
    std::fs::create_dir_all(root.join("app/src")).unwrap();
    std::fs::write(root.join("dep/kasane.toml"), "[package]\nname = \"d3dep\"\nversion = \"0.1.0\"\nedition = 1\n\n[dependencies]\n").unwrap();
    std::fs::write(root.join("dep/kasane.lock"), "version = 1\n").unwrap();
    let dep = D3_UNWRAP_OR.split("fn t.main").next().unwrap().replace("t.f", "d3dep.f").replace("panics never\n", "panics never pub\n");
    std::fs::write(root.join("dep/src/d3dep.ksnl"), dep.trim_end().to_string() + "\n").unwrap();
    std::fs::write(root.join("app/kasane.toml"), "[package]\nname = \"d3app\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"t.main\"\n\n[dependencies]\nd3dep = { path = \"../dep\" }\n").unwrap();
    std::fs::write(root.join("app/src/t.ksnl"), "fn t.main() -> Result<(), std.io.Error> uses [alloc] panics never\n    let _n = d3dep.f(None)\n    Ok(())\nend t.main\n").unwrap();
    let app = Tmp(root.join("app"));
    let _ = run(&["fmt"], &app.0);
    let _ = first::update(&|a: &[&str]| run(a, &app.0));
    let (rc, out) = d3_run(&["check", "--json"], &app, &[]);
    std::mem::forget(app);
    assert_eq!(rc, Some(0), "{}", out);
    assert!(!out.contains("E9041"), "依存の中の形は誤りにしない: {}", out);
    // 依存そのものを根にすれば誤りになる (入力が D3 に当たる形であることの確かめ)。
    let (rc, out) = d3_run(&["check", "--json"], &Tmp(root.join("dep")), &[]);
    assert!(rc == Some(1) && out.contains("E9041"), "{}", out);
}

#[test]
fn d3_generic_only_library_is_noted_in_human_output_only() {
    let t = Tmp::new_raw("d3_generic", "fn t.id[T](x: T) -> T uses [] panics never pub\n    x\nend t.id\n");
    std::fs::write(t.0.join("kasane.toml"), "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\n\n[dependencies]\n").unwrap();
    let (rc, out) = d3_run(&["check"], &t, &[]);
    assert_eq!(rc, Some(0), "{}", out);
    assert!(out.contains("総称の関数 1 個") && out.contains("t.id"), "{}", out);
    let (_, out) = d3_run(&["check", "--json"], &t, &[]);
    assert!(!out.contains("総称の関数"), "json には出さない: {}", out);
}

#[test]
fn d3_fix_rewrites_fix_rows_so_they_lower_natively() {
    // 段 1b の D3-2: `KSN_1B=d3` の `ksn fix` は E9041 の fix の行を書き換える。前後で VM の結果が同じで、後は check が通り
    // release のネイティブに下りる。正規形の行 (52) は直さない (書き換え先を人が当てる)。切の `ksn fix` は何もしない。
    // 前後の出力は Some と None の両方の結果を含む (空どうしの比較では書き換えの取り違えが見えない)。
    let outs = [("d3fx_uwor", "some 3\nnone 1\n"), ("d3fx_map", "some 3\nnone\n"), ("d3fx_tmpf", "")];
    for (name, src, fixed) in [("d3fx_uwor", D3_UNWRAP_OR, true), ("d3fx_map", D3_MAP, true), ("d3fx_tmpf", D3_TEMP_FIELD, false)] {
        let t = Tmp::new_raw(name, src);
        let before = run(&["run"], &t.0);
        let want = outs.iter().find(|o| o.0 == name).unwrap().1;
        assert_eq!((before.status.code(), text(&before.stdout).as_str()), (Some(0), want), "{}: {}", name, text(&before.stderr));
        let o = run_with_env(&["fix"], &t.0, &[("KSN_CHECK_CACHE", "0")]);
        assert_eq!(std::fs::read_to_string(t.0.join("src/t.ksnl")).unwrap(), src, "{}: 切の fix が書き換えた: {}", name, text(&o.stdout));
        let (_, out) = d3_run(&["fix"], &t, &[]);
        let now = std::fs::read_to_string(t.0.join("src/t.ksnl")).unwrap();
        assert_eq!(now != src, fixed, "{}: {}\n{}", name, out, now);
        let (rc, out) = d3_run(&["check", "--json"], &t, &[]);
        if !fixed {
            assert!(rc == Some(1) && out.contains("E9041"), "{}: {}", name, out);
            continue;
        }
        assert_eq!(rc, Some(0), "{}: {}\n{}", name, out, now);
        let after = run(&["run"], &t.0);
        assert_eq!((after.status.code(), text(&after.stdout)), (before.status.code(), text(&before.stdout)), "{}", name);
        assert!(!text(&after.stderr).contains("skipped"), "{}: {}", name, text(&after.stderr));
        let (_bt, p, out) = common::build_native_strict(&format!("{}_rel", name), &now, true);
        assert!(p.is_some(), "{}: ネイティブに下ろせない: {}", name, out);
    }
}
