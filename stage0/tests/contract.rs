//! 関数の前後条件 `pre` / `post` (設計_証明の導入 2.4・2.5、改修計画 C5・段 6) の試験。
//! 字面 (継続行・正規形・書けない形)、実行時の確かめ (panics may の入口と出口、panics never の呼び先の pre。VM とネイティブで同じ)、
//! 示せない義務の拒否 (E4043〜E4045)。lock の向きは `lock_v2.rs`・`lockapi.rs` の単体試験。

#![allow(dead_code, unused_imports)]

mod common;

use common::*;

const OK: &str = "\
fn t.at(x: u32, n: u32) -> u32 uses [] panics never pub
  pre x < n
    x
end t.at

fn t.step(x: u32, n: u32, v: &[u8]) -> u32 uses [] panics may pub
  pre x < n - 1
  pre v.len() >= 1
  post x < result
    if x == 7 {
        return x + 1u32
    }
    x + 1u32
end t.step

fn t.first(x: u32, n: u32) -> u32 uses [] panics may pub
    t.at(x, n)
end t.first

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    Ok(())
end t.main

test t.step.test_ok
    core.check.eq(t.step(1u32, 5u32, &[1u8, 2u8]), 2u32)
    core.check.eq(t.first(1u32, 5u32), 1u32)
end t.step.test_ok
";

#[test]
fn contracts_check_and_pass_on_vm_and_native() {
    let t = Tmp::new_strict("contract_ok", OK);
    let c = run(&["check", "--json"], &t.0);
    assert_eq!(c.status.code(), Some(0), "{}{}", text(&c.stdout), text(&c.stderr));
    let o = run(&["test", "--both"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(0), "{}", all);
    assert!(all.contains("1 passed") && all.contains("bundle fallback 0") && !all.contains("falling back"), "{}", all);
}

/// 違反は決まった形の panic (終了コード 101)。VM とネイティブ (debug・release) で同じ。
fn violation(name: &str, call: &str, want: &str) {
    let src = format!(
        "{}\nfn t.main() -> Result<(), std.io.Error> uses [] panics may\n    core.check.eq({}, 0u32)\n    Ok(())\nend t.main\n",
        OK.replace("fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    Ok(())\nend t.main\n\n", "").replace("test t.step.test_ok", "test t.step.test_ok_unused").replace("end t.step.test_ok", "end t.step.test_ok_unused"),
        call
    );
    let t = Tmp::new_strict(name, &src);
    let o = run(&["run"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(101), "{}: {}", name, all);
    assert!(all.contains(want), "{}: {}", name, all);
    for flags in [&["build"][..], &["build", "--release"][..]] {
        let b = run(flags, &t.0);
        assert_eq!(b.status.code(), Some(0), "{}", text(&b.stderr));
        let dir = t.0.join("target").join(if flags.len() > 1 { "release" } else { "debug" });
        let exe = dir.join("t");
        let n = std::process::Command::new(&exe).output().unwrap();
        let nall = format!("{}{}", text(&n.stdout), text(&n.stderr));
        assert_eq!(n.status.code(), Some(101), "{} {:?}: {}", name, flags, nall);
        assert!(nall.contains(want), "{} {:?}: {}", name, flags, nall);
    }
}

#[test]
fn violations_panic_in_the_same_form_on_vm_and_native() {
    // panics never の呼び先の pre は panics may の呼ぶ側が呼ぶ直前に確かめる。
    violation("contract_pre_never", "t.first(9u32, 5u32)", "pre violated in t.at: x < n");
    // panics may の呼び先の pre は入口で確かめる。
    violation("contract_pre_may", "t.step(4u32, 5u32, &[1u8])", "pre violated in t.step: x < n - 1 && v.len() >= 1");
    violation("contract_pre_len", "t.step(1u32, 5u32, &[0u8; 0])", "pre violated in t.step: x < n - 1 && v.len() >= 1");
}

#[test]
fn post_is_checked_at_every_return_of_a_may_function() {
    let src = "\
fn t.bad(x: u32) -> u32 uses [] panics may pub
  post result < x
    if x > 5 {
        return x
    }
    x - 1u32
end t.bad

fn t.main() -> Result<(), std.io.Error> uses [] panics may
    core.check.eq(t.bad(1u32), 0u32)
    core.check.eq(t.bad(9u32), 9u32)
    Ok(())
end t.main
";
    let t = Tmp::new_strict("contract_post", src);
    let o = run(&["run"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(101), "{}", all);
    assert!(all.contains("post violated in t.bad: result < x"), "{}", all);
}

fn diag(name: &str, src: &str) -> String {
    let t = Tmp::new_raw(name, src);
    let c = run(&["check", "--json"], &t.0);
    format!("{}{}", text(&c.stdout), text(&c.stderr))
}

const MAIN: &str = "fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    Ok(())\nend t.main\n";

#[test]
fn unwritable_forms_and_places_are_rejected() {
    let mk = |head: &str, lines: &str| format!("fn t.f({head}) -> u32 uses [] panics may pub\n{lines}    x\nend t.f\n\n{MAIN}");
    let cases = [
        // 書けない形 (E0074)
        ("call", mk("x: u32", "  pre t.g(x) < 3\n"), "E0074"),
        ("product", mk("x: u32, n: u32", "  pre x * 2 < n\n"), "E0074"),
        ("or", mk("x: u32, n: u32", "  pre x < n || x != 0\n"), "E0074"),
        ("suffix", mk("x: u32, n: u32", "  pre x < n - 1u32\n"), "E0074"),
        ("pre_result", mk("x: u32, n: u32", "  pre result < n\n"), "E0074"),
        ("unknown_arg", mk("x: u32", "  pre y != 0\n"), "E0074"),
        ("wide", mk("x: u128, n: u128", "  pre x < n\n"), "E0074"),
        ("len_owned", mk("x: u32, v: std.vec.Vec<u8>", "  pre v.len() > x\n"), "E0074"),
        // 1 つの値の定数の範囲は範囲型 (E0076)
        ("const_range", mk("x: u32", "  pre x < 100\n"), "E0076"),
        // 置き場 (E0075)
        ("order", mk("x: u32, n: u32", "  post x < result\n  pre x < n\n"), "E0075"),
        ("private", format!("fn t.f(x: u32, n: u32) -> u32 uses [] panics may\n  pre x < n\n    x\nend t.f\n\n{MAIN}"), "E0075"),
    ];
    for (name, src, code) in cases {
        let out = diag(&format!("contract_{name}"), &src);
        assert!(out.contains(code), "{name}: {out}");
    }
    // 範囲型を案内する。
    let out = diag("contract_range_hint", &mk("x: u32", "  pre x < 100\n"));
    assert!(out.contains("range type"), "{out}");
}

#[test]
fn obligations_that_cannot_be_proven_are_rejected() {
    // panics never の呼ぶ側 (と効果を省いた関数) は pre を静的に示す義務。示せる証明が無いので拒む。
    let never_caller = "\
fn t.at(x: u32, n: u32) -> u32 uses [] panics never pub
  pre x < n
    x
end t.at

fn t.bad(x: u32, n: u32) -> u32 uses [] panics never pub
    if x < n {
        return t.at(x, n)
    }
    0u32
end t.bad
";
    let out = diag("contract_e4040", &format!("{never_caller}\n{MAIN}"));
    assert!(out.contains("E4043"), "{out}");
    // panics never の関数の post も同じ (偽の post を持つ本体も通さない)。
    let out = diag("contract_e4041", &format!("fn t.f(x: u32) -> u32 uses [] panics never pub\n  post result < x\n    x\nend t.f\n\n{MAIN}"));
    assert!(out.contains("E4044"), "{out}");
    // pre を持つ panics never の関数は関数値にできない。
    let out = diag("contract_e4042", &format!("fn t.at(x: u32, n: u32) -> u32 uses [] panics never pub\n  pre x < n\n    x\nend t.at\n\nfn t.g() -> fn(u32, u32) -> u32 uses [] panics never\n    t.at\nend t.g\n\n{MAIN}"));
    assert!(out.contains("E4045"), "{out}");
}

#[test]
fn fmt_writes_the_canonical_form() {
    let src = "\
fn t.f(x: u32, n: u32, v: &[u8]) -> u32 uses [] panics may pub
  post result > x
  pre n > x + 1 && v.len() >= 1
    x
end t.f

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    Ok(())
end t.main
";
    let t = Tmp::new_raw("contract_fmt", src);
    assert_eq!(run(&["fmt"], &t.0).status.code(), Some(0));
    let got = std::fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    // `>` は `<` に向きをそろえ、`&&` は 1 行 1 項、pre が先。
    assert!(got.contains("  pre x < n - 1\n  pre v.len() >= 1\n  post x < result\n"), "{got}");
}

#[test]
fn contracts_are_checked_across_modules() {
    // 別のモジュールの関数の契約も、呼ぶ側の下ろしと呼ばれた側の入口で同じに確かめる。
    let u = "fn t.u.at(x: u32, n: u32) -> u32 uses [] panics never pub\n  pre x < n\n    x\nend t.u.at\n\nfn t.u.step(x: u32, n: u32) -> u32 uses [] panics may pub\n  pre x < n\n  post x < result\n    x + 1u32\nend t.u.step\n";
    let main = "fn t.main() -> Result<(), std.io.Error> uses [] panics may\n    core.check.eq(t.u.at(1u32, 5u32), 1u32)\n    core.check.eq(t.u.step(1u32, 5u32), 2u32)\n    core.check.eq(t.u.step(7u32, 5u32), 8u32)\n    Ok(())\nend t.main\n";
    let t = tmp_files("contract_mod", &[("t.ksn", main), ("t/u.ksn", u)]);
    let o = run(&["run"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(101), "{}", all);
    assert!(all.contains("pre violated in t.u.step: x < n"), "{}", all);
}

#[test]
fn method_calls_are_checked_too() {
    // メソッド呼び出しの形 (`b.get(..)`) でも `panics never` の呼び先の `pre` を呼ぶ直前に確かめる。
    let src = "\
type t.Box pub
    v: u32 pub
end t.Box

fn t.Box.get(self: &t.Box, i: u32, n: u32) -> u32 uses [] panics never pub
  pre i < n
    self.v
end t.Box.get

fn t.Box.put(self: &t.Box, i: u32, n: u32) -> u32 uses [] panics may pub
  pre i < n
    self.v
end t.Box.put

fn t.main() -> Result<(), std.io.Error> uses [] panics may
    let b = t.Box {
        v: 3u32
    }
    core.check.eq(b.get(1u32, 5u32), 3u32)
    core.check.eq(b.put(1u32, 5u32), 3u32)
    core.check.eq(b.put(9u32, 5u32), 3u32)
    Ok(())
end t.main
";
    let t = Tmp::new_strict("contract_method", src);
    let o = run(&["run"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(101), "{}", all);
    assert!(all.contains("pre violated in t.Box.put: i < n"), "{}", all);
    let src2 = src.replace("b.put(9u32, 5u32)", "b.get(9u32, 5u32)");
    let t = Tmp::new_strict("contract_method2", &src2);
    let o = run(&["run"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(101), "{}", all);
    assert!(all.contains("pre violated in t.Box.get: i < n"), "{}", all);
}
