//! `fmt` / `fix` のテスト。

#![allow(dead_code, unused_imports)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use common::*;

#[test]
fn fmt_check_fails_on_noncanonical_source() {
    let src = "fn t.main() -> Result<(), std.io.Error> uses [] panics never   \n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("fmtbad", src);
    assert_eq!(run(&["fmt", "--check"], &t.0).status.code(), Some(1));
    // 整形すると冪等に通る。
    assert_eq!(run(&["fmt"], &t.0).status.code(), Some(0));
    assert_eq!(run(&["fmt", "--check"], &t.0).status.code(), Some(0));
}

#[test]
fn ksn_fix_also_formats() {
    let src = "fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    Ok(())\nend t.main\n\n\
               fn t.a() -> u8 uses [] panics never pub\n    1u8\nend t.a\n";
    let t = Tmp::new_raw("fix_fmt", src);
    assert_eq!(run(&["fix"], &t.0).status.code(), Some(0));
    assert_eq!(run(&["fmt", "--check"], &t.0).status.code(), Some(0));
}

#[test]
fn inferred_functions_pass_fmt_check() {
    let src = "fn t.helper() -> u8 uses [] panics never
    1u8
end t.helper

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    core.mem.drop(t.helper())
    Ok(())
end t.main
";
    let t = Tmp::new("infer_fmt", src);
    let o = run(&["fmt", "--check"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
}

#[test]
fn ksn_fix_removes_semicolons_and_rewrites_paths_and_compound_assignment() {
    let src = "fn t.a() -> u8 uses [] panics may\n    let mut x = 1u8;\n    x += 2u8;\n    t::b(x)\nend t.a\n\n\
               fn t.b(v: u8) -> u8 uses [] panics never\n    v\nend t.b\n\n\
               fn t.main() -> Result<(), std.io.Error> uses [] panics may\n    core.mem.drop(t.a())\n    Ok(())\nend t.main\n";
    let t = Tmp::new("rustisms_fix", src);
    let o = run(&["fix"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains("let mut x = 1u8\n"), "{}", fixed);
    assert!(fixed.contains("x = x + 2u8"), "{}", fixed);
    assert!(fixed.contains("t.b(x)"), "{}", fixed);
}

#[test]
fn ksn_fix_adds_deref_to_a_reference_operand_of_an_operator() {
    let src = "fn t.a(c: &u8, n: u8) -> bool uses [] panics never\n    c >= b'0' && n == c && c < 58u8\nend t.a\n\n\
               fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.a(&1u8, 2u8))\n    Ok(())\nend t.main\n";
    let t = Tmp::new("op_ref_fix", src);
    let o = run(&["fix"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains("*c >= b'0' && n == *c && *c < 58u8"), "{}", fixed);
}

/// `impls` メソッドの `pub` を外す (E1123)。可視性はトレイトと型に従うので `pub` は不要。
#[test]
fn ksn_fix_removes_pub_from_impls_method() {
    let src = "trait t.Shape pub\n    fn area(self: &Self) -> i64 uses [] panics never\nend t.Shape\n\n\
               type t.Sq pub\n    side: i64\nend t.Sq\n\n\
               impl t.Shape for t.Sq\nfn t.Sq.area(self: &t.Sq) -> i64 uses [] panics never impls t.Shape pub\n    self.side\nend t.Sq.area\n\n\
               fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never\n    std.io.print_line(\"x\")\nend t.main\n";
    let t = Tmp::new_raw("fix_e1123", src);
    let c = run(&["check", "--json"], &t.0);
    let cout = text(&c.stdout);
    assert!(codes(&cout).iter().any(|c| c == "E1123"), "{}", cout);
    assert_eq!(run(&["fix"], &t.0).status.code(), Some(0));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(!fixed.contains("impls t.Shape pub"), "{}", fixed);
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
    // 冪等: 2 回目は何も直さない。
    let again = run(&["fix"], &t.0);
    assert!(!text(&again.stdout).contains("applied 1 fix(es)"), "{}", text(&again.stdout));
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
}

/// `mut` でない変数への代入を `let mut` に直す (E3001)。
#[test]
fn ksn_fix_adds_mut_to_assigned_variable() {
    let src = "fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    let x = 1u8\n    x = 2u8\n    core.mem.drop(x)\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("fix_e3001", src);
    let c = run(&["check", "--json"], &t.0);
    let cout = text(&c.stdout);
    assert!(codes(&cout).iter().any(|c| c == "E3001"), "{}", cout);
    assert_eq!(run(&["fix"], &t.0).status.code(), Some(0));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains("    let mut x = 1u8\n"), "{}", fixed);
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
    let again = run(&["fix"], &t.0);
    assert!(!text(&again.stdout).contains("applied 1 fix(es)"), "{}", text(&again.stdout));
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
}

/// 再帰しない `panics never` 関数から `stack N` を外す (E4011)。
#[test]
fn ksn_fix_removes_stack_from_non_recursive_function() {
    let src = "fn t.f(n: u8) -> u8 uses [] panics never stack 64\n    n\nend t.f\n\n\
               fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.f(1u8))\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("fix_e4011", src);
    let c = run(&["check", "--json"], &t.0);
    let cout = text(&c.stdout);
    assert!(codes(&cout).iter().any(|c| c == "E4011"), "{}", cout);
    assert_eq!(run(&["fix"], &t.0).status.code(), Some(0));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(!fixed.contains("stack 64"), "{}", fixed);
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
    let again = run(&["fix"], &t.0);
    assert!(!text(&again.stdout).contains("applied 1 fix(es)"), "{}", text(&again.stdout));
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
}

/// 桁区切り `_` つきの `stack N` でも、数のトークン全体を外す (T1。`stack 600_000` が `never_000` に化けた)。
/// 数の別の位置 (リテラル) に `_` があっても直しの後に読める。
#[test]
fn ksn_fix_removes_stack_with_digit_separators() {
    let src = "fn t.f(n: u32) -> u32 uses [] panics never stack 600_000\n    (core.num.Wrapping.new(n) + core.num.Wrapping.new(1000u32)).get()\nend t.f\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.f(10u32))\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("fix_e4011_sep", src);
    assert_eq!(run(&["fix"], &t.0).status.code(), Some(0));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(!fixed.contains("stack") && !fixed.contains("never_"), "{}", fixed);
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0), "{}", fixed);
}

/// 構造体リテラルの丸括弧を波括弧に直す (E0048): `T(a: 1)` → `T { a: 1 }`。
#[test]
fn ksn_fix_converts_paren_struct_literal_to_braces() {
    let src = "type t.P\n    x: u32\nend t.P\n\n\
               fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    let p = t.P(x: 1u32)\n    core.mem.drop(p)\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("fix_e0048", src);
    let c = run(&["check", "--json"], &t.0);
    let cout = text(&c.stdout);
    assert!(codes(&cout).iter().any(|c| c == "E0048"), "{}", cout);
    assert_eq!(run(&["fix"], &t.0).status.code(), Some(0));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains("t.P {\n        x: 1u32\n    }"), "{}", fixed);
    assert!(!fixed.contains("t.P(x: 1u32)"), "{}", fixed);
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
    let again = run(&["fix"], &t.0);
    assert!(!text(&again.stdout).contains("applied 1 fix(es)"), "{}", text(&again.stdout));
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
}

/// Formatter の境界: i64.MIN / u64.MAX / 0 / マルチバイトの char / バッファがちょうど・不足 / debug の char。
#[test]
fn formatter_edge_cases_run_natively() {
    let test = r#"test t.main.test_fmt_edges
    let mn = core.num.i64.MIN
    let mx = core.num.u64.MAX
    let m5 = -5i8
    let mut f1 = core.fmt.Formatter.new(32usize)
    core.mem.drop(mn.display_fmt(&mut f1))
    core.check.eq(core.str.from_utf8(f1.written()), Ok("-9223372036854775808"))
    let mut f2 = core.fmt.Formatter.new(32usize)
    core.mem.drop(mx.display_fmt(&mut f2))
    core.check.eq(core.str.from_utf8(f2.written()), Ok("18446744073709551615"))
    let z = 0u8
    let mut f3 = core.fmt.Formatter.new(4usize)
    core.mem.drop(z.display_fmt(&mut f3))
    core.check.eq(core.str.from_utf8(f3.written()), Ok("0"))
    let ce = 'é'
    let ca = 'あ'
    let mut f4 = core.fmt.Formatter.new(5usize)
    core.mem.drop(ce.display_fmt(&mut f4))
    core.mem.drop(ca.display_fmt(&mut f4))
    core.check.eq(core.str.from_utf8(f4.written()), Ok("éあ"))
    let mut f5 = core.fmt.Formatter.new(8usize)
    core.check.is_true(f5.written().len() == 0usize)
    core.check.is_true(core.fmt.Formatter.write_str(&mut f5, "12345678").is_ok())
    core.check.is_true(core.fmt.Formatter.write_str(&mut f5, "9").is_err())
    core.check.eq(core.str.from_utf8(f5.written()), Ok("12345678"))
    let big = 12345i32
    let mut f6 = core.fmt.Formatter.new(3usize)
    core.check.is_true(big.display_fmt(&mut f6).is_err())
    core.check.eq(core.str.from_utf8(f6.written()), Ok(""))
    let cx = 'x'
    let cn = '\n'
    let cq = '\''
    let ca2 = 'あ'
    let tt = true
    let mut f7 = core.fmt.Formatter.new(32usize)
    core.mem.drop(cx.debug_fmt(&mut f7))
    core.mem.drop(cn.debug_fmt(&mut f7))
    core.mem.drop(cq.debug_fmt(&mut f7))
    core.mem.drop(ca2.debug_fmt(&mut f7))
    core.mem.drop(tt.debug_fmt(&mut f7))
    core.mem.drop(m5.debug_fmt(&mut f7))
    core.check.eq(core.str.from_utf8(f7.written()), Ok("'x''\\n''\\'''あ'true-5"))
end t.main.test_fmt_edges
"#;
    let src = format!("{}\n{}", main_wrap("", ""), test);
    let t = Tmp::new("fmt_edges_both", &src);
    let o = run(&["test", "--both"], &t.0);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{}{}", out, text(&o.stderr));
    assert!(out.contains("test t.main.test_fmt_edges ... ok (both: bundle (llvm skipped: "), "{}", out);
}


/// 整形 API (`alloc.fmt`): `Spec` による幅・0 埋め・16 進、整数・文字列・`derive [Debug]` の型の追記、
/// `String` の `==` と `Debug` / `Display`。`run` と `build` (LLVM) の出力が一致する。
#[test]
fn fmt_builder_runs_in_both() {
    let prefix = r#"type t.P derive [Debug] pub
    x: i32
    y: i32
end t.P

fn t.fill(b: &mut alloc.string.String<std.alloc.System>) -> Result<(), alloc.alloc.AllocError> uses [alloc] panics never
    let hex = alloc.fmt.Spec.new().with_radix(16u32).with_upper().with_width(6usize).with_fill('0')
    let dec = alloc.fmt.Spec.new().with_width(5usize)
    let lft = alloc.fmt.Spec.new().with_width(4usize).with_left().with_fill('.')
    let p = t.P { x: 1i32, y: -2i32 }
    alloc.fmt.write_u64(b, 48879u64, &hex)?
    alloc.fmt.write_str(b, "|", &dec)?
    alloc.fmt.write_i64(b, -42i64, &dec)?
    alloc.fmt.write_i64(b, -42i64, &hex)?
    alloc.fmt.write_str(b, "ab", &lft)?
    alloc.fmt.debug(b, &p)?
    alloc.fmt.write(b, &9i32)?
    alloc.fmt.write(b, &true)?
    Ok(())
end t.fill

"#;
    let body = "    let mut b = alloc.string.String.new(std.alloc.SYSTEM)\n    let mut c = alloc.string.String.new(std.alloc.SYSTEM)\n    match t.fill(&mut b) {\n        Ok(_u) => ()\n        Err(_e) => ()\n    }\n    std.io.print_line(b.as_str())?\n    match c.push_display(&b) {\n        Ok(_u) => ()\n        Err(_e) => ()\n    }\n    if b == c {\n        std.io.print_line(\"same\")?\n    }\n    match c.push_debug(&b) {\n        Ok(_u) => ()\n        Err(_e) => ()\n    }\n    std.io.print_line(c.as_str())?\n";
    let full = format!("{}fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may\n{}    Ok(())\nend t.main\n", prefix, body);
    let t = Tmp::new("fmt_builder_both", &full);
    let o = run(&["run"], &t.0);
    let ran = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{}{}", ran, text(&o.stderr));
    let expect = "00BEEF    |  -42-0002Aab..P { x: 1, y: -2 }9true\nsame\n00BEEF    |  -42-0002Aab..P { x: 1, y: -2 }9true\"00BEEF    |  -42-0002Aab..P { x: 1, y: -2 }9true\"\n";
    assert_eq!(ran, expect);
    let o = run(&["build"], &t.0);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{}{}", out, text(&o.stderr));
    assert!(out.contains("native executable:"), "{}", out);
    let bin = t.0.join("target/debug/t");
    let n = Command::new(&bin).output().expect("spawn native");
    assert_eq!(text(&n.stdout), expect);
}

const MAIN2: &str = "fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    Ok(())\nend t.main\n";
const FN_A: &str = "fn t.a() -> u8 uses [] panics never pub\n    1u8\nend t.a\n";

/// コメントのある `.ksnh` だけを置いた一時パッケージ (`.ksn` は `ksn fmt` が作る)。
fn ksnh_only(name: &str, src: &str) -> Tmp {
    let t = Tmp::new_raw(name, "");
    fs::remove_file(t.0.join("src").join("t.ksn")).unwrap();
    fs::write(t.0.join("src").join("t.ksnh"), src).unwrap();
    t
}

fn fmt_ok(name: &str, src: &str) -> String {
    let t = ksnh_only(name, src);
    assert_eq!(run(&["fmt"], &t.0).status.code(), Some(0), "{name}");
    let out = fs::read_to_string(t.0.join("src").join("t.ksnh")).unwrap();
    // `.ksn` は整形した `.ksnh` の `strip`。
    assert_eq!(fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap(), strip_ksnh(&out), "{name}");
    // 冪等で、整形後も check が通る。
    assert_eq!(run(&["fmt", "--check"], &t.0).status.code(), Some(0), "{name}: {out}");
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0), "{name}: {out}");
    out
}

#[test]
fn fmt_keeps_header_comment() {
    let out = fmt_ok("cm_head", &format!("// header comment: keep me\n\n{MAIN2}"));
    assert_eq!(out, format!("// header comment: keep me\n{MAIN2}"));
}

#[test]
fn fmt_keeps_detached_comment_with_next_def_when_sorting() {
    // main, a の順を a, main に並べ替えても、離れたコメントは次の定義 (a) と動く。
    let out = fmt_ok("cm_mid", &format!("{MAIN2}\n// about a\n\n{FN_A}"));
    assert_eq!(out, format!("// about a\n{FN_A}\n{MAIN2}"));
}

#[test]
fn fmt_keeps_trailing_comment_and_reports_it() {
    let t = ksnh_only("cm_tail", &format!("{MAIN2}\n// trailing comment after last def\n"));
    assert_eq!(run(&["fmt"], &t.0).status.code(), Some(1));
    let out = fs::read_to_string(t.0.join("src").join("t.ksnh")).unwrap();
    assert!(out.contains("// trailing comment after last def"), "{out}");
}

#[test]
fn fmt_keeps_comments_on_imports_when_sorting() {
    let src = format!("// about io\nimport std.io\n// about fs\nimport std.fs\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    io.print(\"x\")\n    core.mem.drop(fs.exists(\"x\"))\n    Ok(())\nend t.main\n");
    let t = ksnh_only("cm_import", &src);
    run(&["fmt"], &t.0);
    let out = fs::read_to_string(t.0.join("src").join("t.ksnh")).unwrap();
    assert!(out.starts_with("// about fs\nimport std.fs\n// about io\nimport std.io\n"), "{out}");
    run(&["fmt"], &t.0);
    assert_eq!(fs::read_to_string(t.0.join("src").join("t.ksnh")).unwrap(), out);
}

// ---- 書き方は 1 通り (段 2、設計_書き方は1通り.md の D1・D4・D14・S7・S16): `ksn fmt` の出力と違えば check の誤り (E0020) ----

fn fmt_roundtrip(name: &str, src: &str, want: &str) {
    let t = Tmp::new_raw(name, src);
    let c = run(&["check", "--json"], &t.0);
    let out = text(&c.stdout);
    assert_eq!(c.status.code(), Some(1), "{}: check must fail: {}", name, out);
    assert!(codes(&out).iter().any(|c| c == "E0020"), "{}: {}", name, out);
    assert_eq!(run(&["fmt"], &t.0).status.code(), Some(0), "{}", name);
    let got = text(&fs::read(t.0.join("src/t.ksn")).unwrap());
    assert_eq!(got, want, "{}: fmt result", name);
    // 冪等 (2 回かけても同じ) で、直した結果は check を通る。
    let again = run(&["fmt"], &t.0);
    assert!(!text(&again.stdout).contains("reformatted"), "{}: {}", name, text(&again.stdout));
    assert_eq!(text(&fs::read(t.0.join("src/t.ksn")).unwrap()), want, "{}: idempotent", name);
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0), "{}: {}", name, text(&run(&["check"], &t.0).stdout));
    assert_eq!(run(&["fmt", "--check"], &t.0).status.code(), Some(0), "{}", name);
}

fn wrap_body(body: &str) -> String {
    format!(
        "fn t.main() -> Result<(), std.io.Error> uses [] panics may\n{}    Ok(())\nend t.main\n",
        body
    )
}

#[test]
fn token_spacing_is_one_way_extra_and_missing_spaces_are_errors() {
    let want = wrap_body("    let v = core.num.u32.from_u8(1u8)\n    core.check.eq(v, 1u32)\n");
    // 二重の空白・呼び出しの括弧の前の空白・`,` の後ろの詰め・括弧の内側の空白。
    let a = wrap_body("    let v = core.num.u32.from_u8 (  1u8)\n    core.check.eq(v, 1u32)\n");
    fmt_roundtrip("sp_call", &a, &want);
    let b = wrap_body("    let v = core . num . u32 . from_u8( 1u8 )\n    core.check.eq(v ,1u32 )\n");
    fmt_roundtrip("sp_dots", &b, &want);
    let c = wrap_body("    let v=core.num.u32.from_u8(1u8)\n    core.check.eq(v,1u32)\n");
    fmt_roundtrip("sp_eq", &c, &want);
}

#[test]
fn token_spacing_binary_prefix_generic_and_arrow() {
    let want = "fn t.f(x: &mut Vec<u32, std.alloc.System>, n: u32) -> Option<&u32> uses [] panics never\n    let k = !(n < 3u32)\n    let m = -1i32\n    let r = &*x\n    r.get(0usize)\nend t.f\n";
    let _ = want;
    // `-` と数字の間の空白 (仕様 3.7)、二項演算子の詰め、`->` と型引数の周りの空白、`&` と `mut` の間。
    let src = wrap_body("    let a = - 1i32\n    let b = a+1i32\n    let c = a  -  b\n    let d: Option < i32 > = None\n    core.mem.drop(c)\n    core.mem.drop(d)\n");
    let want = wrap_body("    let a = -1i32\n    let b = a + 1i32\n    let c = a - b\n    let d: Option<i32> = None\n    core.mem.drop(c)\n    core.mem.drop(d)\n");
    fmt_roundtrip("sp_ops", &src, &want);
    let hdr = "fn t.f(x: &mut u32)->() uses [] panics never\n    *x = 1u32\nend t.f\n\nfn t.main() -> () uses [] panics never\n    let mut v = 0u32\n    t.f(& mut v)\nend t.main\n";
    let hwant = "fn t.f(x: &mut u32) -> () uses [] panics never\n    *x = 1u32\nend t.f\n\nfn t.main() -> () uses [] panics never\n    let mut v = 0u32\n    t.f(&mut v)\nend t.main\n";
    fmt_roundtrip("sp_hdr", hdr, hwant);
}

#[test]
fn list_order_in_headers_is_fixed_by_fmt_and_is_an_error_in_check() {
    // uses・capture の並び (D14): fmt が並べ替え、check は E0020。
    let body = "    std.io.print_line(\"x\")?\n    core.mem.drop(std.fs.exists(\"x.txt\"))\n    Ok(())\nend t.main\n";
    let src = format!("fn t.main() -> Result<(), std.io.Error> uses [io.fs.read, io.console.out] panics never\n{}", body);
    let want = format!("fn t.main() -> Result<(), std.io.Error> uses [io.console.out, io.fs.read] panics never\n{}", body);
    fmt_roundtrip("order_uses", &src, &want);
    let src = wrap_body("    let a = 1u32\n    let b = 2u32\n    let f = fn() -> u32 capture [&b, &a] {\n        *a + *b\n    }\n    core.check.eq(f(), 3u32)\n");
    let want = wrap_body("    let a = 1u32\n    let b = 2u32\n    let f = fn() -> u32 capture [&a, &b] {\n        *a + *b\n    }\n    core.check.eq(f(), 3u32)\n");
    fmt_roundtrip("order_capture", &src, &want);
}

#[test]
fn a_tail_return_is_fixed_by_fmt_and_is_an_error_in_check() {
    // S7: 関数本体の末尾の `return x` は式 `x` に、`if` / `else` の枝と `match` の腕も同じ。値のない `return` は `()`。
    let src = "fn t.main() -> () uses [] panics never\n    core.mem.drop(t.pick(1u32))\n    t.nop(Ok(1u32))\n    ()\nend t.main\n\nfn t.nop(o: Result<u32, u32>) -> () uses [] panics never\n    match o {\n        Ok(_) => ()\n        Err(_) => ()\n    }\nend t.nop\n\nfn t.pick(n: u32) -> u32 uses [] panics never\n    if n < 2u32 {\n        return n\n    }\n    (core.num.Wrapping.new(n) + core.num.Wrapping.new(1u32)).get()\nend t.pick\n";
    let want = "fn t.main() -> () uses [] panics never\n    core.mem.drop(t.pick(1u32))\n    t.nop(Ok(1u32))\n    ()\nend t.main\n\nfn t.nop(o: Result<u32, u32>) -> () uses [] panics never\n    match o {\n        Ok(_) => ()\n        Err(_) => ()\n    }\nend t.nop\n\nfn t.pick(n: u32) -> u32 uses [] panics never\n    if n < 2u32 {\n        return n\n    }\n    (core.num.Wrapping.new(n) + core.num.Wrapping.new(1u32)).get()\nend t.pick\n";
    fmt_roundtrip("tail_return", src, want);
    // 途中の `return` (末尾でない) と、`else` の無い `if` の中の `return` は残る。
    let keep = "fn t.main() -> () uses [] panics never\n    core.mem.drop(t.pick(1u32))\nend t.main\n\nfn t.pick(n: u32) -> u32 uses [] panics never\n    if n < 2u32 {\n        return n\n    }\n    (core.num.Wrapping.new(n) + core.num.Wrapping.new(1u32)).get()\nend t.pick\n";
    let t = Tmp::new_raw("tail_return_keep", keep);
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0), "{}", text(&run(&["check"], &t.0).stdout));
    assert_eq!(run(&["fmt", "--check"], &t.0).status.code(), Some(0));
}

#[test]
fn while_true_is_fixed_to_loop_by_fmt_and_is_an_error_in_check() {
    // S16
    let src = wrap_body("    let mut i = 0u32\n    while true {\n        i = (core.num.Wrapping.new(i) + core.num.Wrapping.new(1u32)).get()\n        if i == 3u32 {\n            break\n        }\n    }\n").replace("panics may", "panics never");
    let want = wrap_body("    let mut i = 0u32\n    loop {\n        i = (core.num.Wrapping.new(i) + core.num.Wrapping.new(1u32)).get()\n        if i == 3u32 {\n            break\n        }\n    }\n").replace("panics may", "panics never");
    fmt_roundtrip("while_true", &src, &want);
}

#[test]
fn fmt_is_idempotent_on_the_example_packages() {
    // 正しいコード (examples) は 1 バイトも変わらず、2 回かけても同じ。
    for name in ["demo", "features", "tour", "json"] {
        let d = root().join("examples").join(name);
        let o = run(&["fmt", "--check"], &d);
        assert_eq!(o.status.code(), Some(0), "{}: {}", name, text(&o.stdout));
        assert_eq!(run(&["check"], &d).status.code(), Some(0), "{}", name);
    }
}

#[test]
fn fmt_twice_equals_fmt_once_on_messy_sources() {
    let messy = wrap_body("    let   a=1u32\n    core . check . eq (a ,1u32)\n");
    let t = Tmp::new_raw("messy_twice", &messy);
    run(&["fmt"], &t.0);
    let once = text(&fs::read(t.0.join("src/t.ksn")).unwrap());
    run(&["fmt"], &t.0);
    let twice = text(&fs::read(t.0.join("src/t.ksn")).unwrap());
    assert_eq!(once, twice);
}

/// 構文の誤り (行末の `;`) と定義の順の乱れが重なるとき、`ksn fmt` は `;` を消し、定義も並べ替え、
/// `ksn check` は 0 件になる。2 回目は何も変えない (G53)。
#[test]
fn fmt_removes_semicolon_and_sorts_definitions() {
    let src = "fn t.b() -> u8 uses [] panics never\n    let x: u8 = 1u8;\n    x\nend t.b\n\n\
               fn t.a() -> u8 uses [] panics never\n    2u8\nend t.a\n";
    let t = Tmp::new_raw("fmt_semi_sort", src);
    assert_eq!(run(&["check"], &t.0).status.code(), Some(1), "check still rejects `;` before fmt");
    let o = run(&["fmt"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stdout));
    let after = fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap();
    assert!(!after.contains(';'), "{after}");
    assert!(after.find("fn t.a").unwrap() < after.find("fn t.b").unwrap(), "{after}");
    let o = run(&["check"], &t.0);
    assert!(!String::from_utf8_lossy(&o.stdout).contains("E00"), "{}", String::from_utf8_lossy(&o.stdout));
    assert_eq!(run(&["fmt"], &t.0).status.code(), Some(0));
    assert_eq!(fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap(), after);
}

/// `;` を消しても読めないファイルは、本当の原因を行:列つきで出し、「直せない」とは言わない。
#[test]
fn fmt_reports_syntax_error_first_not_unfixable_order() {
    let src = "fn t.b() -> u8 uses [] panics never\n    let x: u8 = 1u8::foo\n    x\nend t.b\n\n\
               fn t.a() -> u8 uses [] panics never\n    2u8\nend t.a\n";
    let t = Tmp::new_raw("fmt_syntax_first", src);
    let o = run(&["fmt"], &t.0);
    assert_eq!(o.status.code(), Some(1));
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(out.contains("src/t.ksn:2:") && out.contains("E004"), "{out}");
    assert!(!out.contains("not auto-fixable") && !out.contains("canonical grammar"), "{out}");
}

/// 文法に合わないときの E0002 は、先頭 (1 行目) ではなく本当の行を指す。
#[test]
fn grammar_mismatch_points_at_real_line() {
    let src = "fn t.main() -> u8 uses [] panics never\n    1u8\nend t.main\n\nfn t.f() -> u8 uses [] panics never\n    let = 3\nend t.f\n";
    let t = Tmp::new_raw("gram_line", src);
    let o = run(&["fmt"], &t.0);
    let out = String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr);
    assert!(out.contains("src/t.ksn:6") || out.contains("src/t.ksn:5"), "{out}");
}

/// `.ksn` にトップレベルコメントがあると `ksn fmt` は E0059 を行:列つきで出し、ゼロで終わらない
/// (コメントは整形でも消せない)。`.ksnh` は触らない。
#[test]
fn fmt_reports_e0059_for_comment_in_ksn() {
    let src = "// top-level comment\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("fmt_e0059_comment", src);
    let o = run(&["fmt"], &t.0);
    assert_eq!(o.status.code(), Some(1));
    let out = text(&o.stdout);
    assert!(out.contains("src/t.ksn:1:1: E0059: a comment cannot be placed in a .ksn; write it in a .ksnh next to it"), "{out}");
    // fmt はコメントを消さず (ファイルは依然無効)、非ゼロで終わる。
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains("// top-level comment"), "{fixed}");
}

/// コメントと構文エラーの両方がある `.ksn` は、E0059 と構文エラーを一緒に出す。
#[test]
fn fmt_reports_e0059_together_with_syntax_error() {
    let src = "// comment\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    let = 3\nend t.main\n";
    let t = Tmp::new_raw("fmt_e0059_syntax", src);
    let o = run(&["fmt"], &t.0);
    assert_eq!(o.status.code(), Some(1));
    let out = text(&o.stdout);
    assert!(out.contains("src/t.ksn:1:1: E0059"), "{out}");
    // 構文エラーも一緒に出る (どのコードかは文法側に任せる)。
    assert!(out.contains("E0002") || out.contains("E0003"), "{out}");
}

// ---- 100 文字を超える行 (E0055) と、fmt が直せないときの位置 (G58) ----

/// 105 文字の構造体リテラルの行 (8 行目)。E0055 が行:列つきで、構造体リテラルの直し方を添えて出る。
const LONG_STRUCT: &str = "type t.Point derive [Clone, Copy] pub\n    aaaaaaaaaaaaaaaaaaaa: u32\n    bbbbbbbbbbbbbbbbbbbb: u32\n    cccccccccccccccccccc: u32\nend t.Point\n\n\
                           fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    let p = t.Point { aaaaaaaaaaaaaaaaaaaa: 1u32, bbbbbbbbbbbbbbbbbbbb: 2u32, cccccccccccccccccccc: 3u32 }\n    core.mem.drop(p)\n    Ok(())\nend t.main\n";

/// 長い構造体リテラルの行は、E0055 ではなく `ksn fmt` が 1 行 1 欄に直す (2026-11-23。欄ごとに行が短くなる)。
#[test]
fn long_struct_literal_line_is_rewritten_one_field_per_line_by_fmt() {
    let t = Tmp::new_raw("long_struct", LONG_STRUCT);
    let o = run(&["fmt"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stdout));
    let out = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(out.contains("    let p = t.Point {\n        aaaaaaaaaaaaaaaaaaaa: 1u32\n        bbbbbbbbbbbbbbbbbbbb: 2u32\n        cccccccccccccccccccc: 3u32\n    }\n"), "{out}");
    let c = run(&["check", "--json"], &t.0);
    let cout = text(&c.stdout);
    assert_eq!(c.status.code(), Some(0), "{cout}");
    assert!(!codes(&cout).iter().any(|c| c == "E0055" || c == "E0053"), "{cout}");
}

/// fmt が直せないもの (100 文字を超える行) が残っても、直せる所 (並べ替えなど) は書き、残った長い行を
/// 書いた後のファイルの行:列で報せる (2026-11-23)。
#[test]
fn fmt_does_not_rewrite_and_points_at_the_original_line_when_a_long_line_remains() {
    let src = "fn t.zz() -> u32 uses [] panics never\n    let r = (aaaaaaaaaaaaaaaaaaaaaaaa + bbbbbbbbbbbbbbbbbbbbbbbb * 7777777u32 + cccccccccccccccccccccccc * 88888888u32 + dddddddddddddddd) * 3u32\nend t.zz\n\n\
               fn t.aa() -> u8 uses [] panics never\n    1u8\nend t.aa\n";
    let t = Tmp::new_raw("long_reorder", src);
    let o = run(&["fmt"], &t.0);
    assert_eq!(o.status.code(), Some(1));
    let out = text(&o.stdout);
    let written = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    let ln = written.lines().position(|l| l.contains("let r = (aaaaaaaaaaaaaaaaaaaaaaaa")).unwrap() + 1;
    assert!(out.contains("reformatted"), "{out}");
    assert!(out.contains(&format!("src/t.ksn:{}:101: E0055", ln)), "{out}");
    assert!(written.find("fn t.aa()").unwrap() < written.find("fn t.zz()").unwrap(), "{written}");
}

/// 同じ定義に別の構文の誤り (`+=`) があっても、文字列を含む長い行には E0055 を出さない (explain のとおり)。
/// 直す前は rustisms が文字列を伏せた行で引用符を探していたので、`+=` を直すと消える E0055 が出ていた。
#[test]
fn long_line_with_a_string_gets_no_e0055_even_beside_a_syntax_error() {
    let long = format!("    std.io.print_line(\"{}\")?\n", "a".repeat(90));
    let src = format!("fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never\n    let mut n = 0u32\n    n += 1u32\n    core.mem.drop(n)\n{long}    Ok(())\nend t.main\n");
    let t = Tmp::new_raw("long_string_e0045", &src);
    let out = text(&run(&["check"], &t.0).stdout);
    assert!(out.contains("E0045") && !out.contains("E0055"), "{out}");
}

/// match の腕の末尾の `,` は `ksn fmt` が消す (G53 の `;` と同じ)。腕の本体の中の呼び出し・
/// 構造体リテラル・配列・タプルの `,` は消さない。チェックは 0 件になり、もう 1 回かけても変わらない。
#[test]
fn fmt_removes_only_the_trailing_commas_of_match_arms() {
    let src = "type t.Point derive [Clone, Copy] pub\n    x: u32\n    y: u32\nend t.Point\n\ntype t.S\n    items: std.vec.Vec<u32>\nend t.S\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    let mut a = 1u32\n    let mut b = 2u32\n    let s = t.S {\n        items: std.vec.Vec.new()\n    }\n    let r: Result<(), std.io.Error> = match 1u32 {\n        1u32 => {\n            let v: std.vec.Vec<u32> = std.vec.Vec.new()\n            let p = t.Point {\n                x: 1u32\n                y: 2u32\n            }\n            let l = [1u32, 2u32]\n            let n = (core.num.Wrapping.new(1u32) + core.num.Wrapping.new(2u32)).get()\n            core.mem.swap(&mut a, &mut b)\n            core.mem.drop(p)\n            core.mem.drop(l)\n            core.mem.drop(v)\n            core.mem.drop(n)\n            Ok(())\n        }\n        _ => Ok(())\n    }\n    core.mem.drop(r)\n    core.mem.drop(s)\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("arm_comma", src);
    // まだ整形できていないファイルは check が拒む (書き方の揺れ)。
    let c = run(&["check"], &t.0);
    assert_eq!(c.status.code(), Some(1));
    let cout = text(&c.stdout);
    assert!(cout.contains("E0049") || cout.contains("E0002"), "{cout}");
    let o = run(&["fmt"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stdout));
    let after = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(!after.contains("},"), "{after}");
    assert!(!after.contains("Ok(()),"), "{after}");
    assert_eq!(after.matches(',').count(), src.matches(',').count() - 3, "{after}");
    // 残った `,` は腕の本体の中のものだけ。
    for keep in ["let p = t.Point {\n                x: 1u32\n                y: 2u32\n            }\n", "[1u32, 2u32]", "core.mem.swap(&mut a, &mut b)", "derive [Clone, Copy] pub"] {
        assert!(after.contains(keep), "{after}: {keep}");
    }
    // 直した結果は check を通り、もう 1 回かけても変わらない。
    let c = run(&["check"], &t.0);
    assert_eq!(c.status.code(), Some(0), "{}", text(&c.stdout));
    let again = run(&["fmt"], &t.0);
    assert!(!text(&again.stdout).contains("reformatted"), "{}", text(&again.stdout));
    assert_eq!(fs::read_to_string(t.0.join("src/t.ksn")).unwrap(), after);
}

/// 引数の型が期待型と参照の段数でちょうど1つずれる (E2023): `t.a(v)` (v: u8, a(x: &u8))
/// を `t.a(&v)` にする。段数の差が1でそれ以外の型が一致するときだけ機械的に直す。
#[test]
fn ksn_fix_e2023_adds_missing_reference_to_argument() {
    let src = "fn t.a(x: &u8) -> u8 uses [] panics never\n    *x\nend t.a\n\n\
               fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    let v = 1u8\n    core.mem.drop(t.a(v))\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("fix_e2023", src);
    let c = run(&["check", "--json"], &t.0);
    let cout = text(&c.stdout);
    assert!(codes(&cout).iter().any(|c| c == "E2023"), "{}", cout);
    assert_eq!(run(&["fix"], &t.0).status.code(), Some(0));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains("t.a(&v)"), "{}", fixed);
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
    let again = run(&["fix"], &t.0);
    assert!(!text(&again.stdout).contains("applied 1 fix(es)"), "{}", text(&again.stdout));
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
}

/// 呼び出し元の `uses` に足りない効果を追加する (E4001。広げる直しなので `ksn fix --weaken` のときだけ)。`pub` の関数はAPIを変えるので直さない。
#[test]
fn ksn_fix_e4001_adds_missing_effect_to_uses() {
    let src = "fn t.callee() -> u8 uses [io.console.out] panics never\n    core.mem.drop(std.io.print_line(\"x\"))\n    1u8\nend t.callee\n\n\
               fn t.caller() -> u8 uses [] panics never\n    core.mem.drop(t.callee())\n    1u8\nend t.caller\n\n\
               fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.caller())\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("fix_e4001", src);
    let c = run(&["check", "--json"], &t.0);
    let cout = text(&c.stdout);
    assert!(codes(&cout).iter().any(|c| c == "E4001"), "{}", cout);
    assert_eq!(run(&["fix", "--weaken"], &t.0).status.code(), Some(0));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains("fn t.caller() -> u8 uses [io.console.out] panics never"), "{}", fixed);
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
    let again = run(&["fix"], &t.0);
    assert!(!text(&again.stdout).contains("applied 1 fix(es)"), "{}", text(&again.stdout));
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
}

/// 呼び先の効果変数 `E` が呼び出し元に漏れる E4001 は、呼び出し元が `E: uses` を宣言していないので
/// `uses [E]` を書かない (書くと E4033 になるだけ)。
#[test]
fn ksn_fix_e4001_skips_undeclared_effect_variable() {
    let src = "fn t.main() -> () uses [] panics never\n    let v = t.run::<u32>(1u32)\n    core.mem.drop(v)\nend t.main\n\n\
               fn t.run[T, E: uses](x: T) -> T uses [E] panics never\n    x\nend t.run\n";
    let t = Tmp::new_raw("fix_e4001_effvar", src);
    let cout = text(&run(&["check", "--json"], &t.0).stdout);
    assert!(codes(&cout).iter().any(|c| c == "E4001"), "{}", cout);
    run(&["fix", "--weaken"], &t.0);
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains("fn t.main() -> () uses [] panics never"), "{}", fixed);
    let after = text(&run(&["check", "--json"], &t.0).stdout);
    assert!(!codes(&after).iter().any(|c| c == "E4033"), "{}", after);
}

/// `panics never` の関数から `panics may` を呼ぶ呼び出し元の `panics never` を `panics may` にする (E4002。`ksn fix --weaken` のときだけ)。
/// `pub` の関数はAPIを変えるので直さない。
#[test]
fn ksn_fix_e4002_changes_panics_never_to_may() {
    // t.callee は `core.panic.panic` を呼ぶので本体が本当に `panics may` (E4025 で `never` に縮められない)。
    // 呼び出し元 t.caller の `panics never` は `panics may` に広げられ、元に戻されない。
    let src = "fn t.callee() -> u8 uses [] panics may\n    core.panic.panic(\"x\")\nend t.callee\n\n\
               fn t.caller() -> u8 uses [] panics never\n    core.mem.drop(t.callee())\n    1u8\nend t.caller\n\n\
               fn t.main() -> Result<(), std.io.Error> uses [] panics may\n    core.mem.drop(t.caller())\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("fix_e4002", src);
    let c = run(&["check", "--json"], &t.0);
    let cout = text(&c.stdout);
    assert!(codes(&cout).iter().any(|c| c == "E4002"), "{}", cout);
    assert_eq!(run(&["fix", "--weaken"], &t.0).status.code(), Some(0));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains("fn t.caller() -> u8 uses [] panics may"), "{}", fixed);
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
    let again = run(&["fix"], &t.0);
    assert!(!text(&again.stdout).contains("applied 1 fix(es)"), "{}", text(&again.stdout));
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
}

/// `&mut` を必要とする呼び出しのため、束縛を `let mut` にする (E3031)。文面から変数名を得て `let` を遡る。
#[test]
fn ksn_fix_e3031_adds_mut_to_borrowed_variable() {
    let src = "fn t.bump(r: &mut u8) -> u8 uses [] panics never\n    *r\nend t.bump\n\n\
               fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    let n = 1u8\n    core.mem.drop(t.bump(&mut n))\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("fix_e3031", src);
    let c = run(&["check", "--json"], &t.0);
    let cout = text(&c.stdout);
    assert!(codes(&cout).iter().any(|c| c == "E3031"), "{}", cout);
    assert_eq!(run(&["fix"], &t.0).status.code(), Some(0));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains("    let mut n = 1u8\n"), "{}", fixed);
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
    let again = run(&["fix"], &t.0);
    assert!(!text(&again.stdout).contains("applied 1 fix(es)"), "{}", text(&again.stdout));
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
}

/// 型が決まらない `let` 束縛に推論型の注釈を足す (E2044)。推論型に `_` の穴がある (`Option<_>` など) ときは
/// 注釈として書いても意味を変えないので、`ksn fix` は何も直さない。
#[test]
fn ksn_fix_e2044_skips_non_concrete_inferred_type() {
    let src = "fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    let n = None\n    core.mem.drop(n)\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("fix_e2044_skip", src);
    let c = run(&["check", "--json"], &t.0);
    let cout = text(&c.stdout);
    assert!(codes(&cout).iter().any(|c| c == "E2044"), "{}", cout);
    assert!(cout.contains("inferred so far: `Option<_>`"), "{}", cout);
    // 推論型に `_` が含まれるので `ksn fix` は注釈を足さず、適用件数は 0。
    let fixed = run(&["fix"], &t.0);
    assert!(!text(&fixed.stdout).contains("applied 1 fix(es)"), "{}", text(&fixed.stdout));
    // 注釈を足さないので E2044 は残る。
    let c = run(&["check", "--json"], &t.0);
    assert!(codes(&text(&c.stdout)).iter().any(|c| c == "E2044"), "{}", text(&c.stdout));
}

// 整形の形の規則 (設計_書き方は1通り.md 12 章): 悪い形は `ksn check` が E0020 で拒み、`ksn fmt` で正規形になり、
// その結果が検査を通り、もう一度 `ksn fmt` しても変わらない (冪等)。

fn canon_main(call: &str) -> String {
    format!("\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop({})\n    Ok(())\nend t.main\n", call)
}

/// `bad` (悪い形) を整形すると `must` を含み `must_not` を含まず、検査が通り、冪等になることを確かめる。
fn canon_round(name: &str, bad: &str, must: &[&str], must_not: &[&str]) {
    let t = Tmp::new_raw(name, bad);
    let c = run(&["check"], &t.0);
    let out = format!("{}{}", text(&c.stdout), text(&c.stderr));
    assert!(out.contains("E0020"), "悪い形が E0020 で拒まれない:\n{}", out);
    assert_eq!(run(&["fmt"], &t.0).status.code(), Some(0));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    for m in must {
        assert!(fixed.contains(m), "整形後に {:?} が無い:\n{}", m, fixed);
    }
    for m in must_not {
        assert!(!fixed.contains(m), "整形後に {:?} が残る:\n{}", m, fixed);
    }
    let c = run(&["check"], &t.0);
    assert_eq!(c.status.code(), Some(0), "整形後も検査が通らない:\n{}{}", text(&c.stdout), text(&c.stderr));
    assert_eq!(run(&["fmt", "--check"], &t.0).status.code(), Some(0));
    let again = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert_eq!(fixed, again, "fmt が冪等でない");
}

#[test]
fn canon_bool_if_becomes_condition() {
    let src = format!(
        "fn t.f(c: bool) -> bool uses [] panics never\n    let a = if c {{ true }} else {{ false }}\n    let b = if c {{\n        false\n    }} else {{\n        true\n    }}\n    a && b\nend t.f\n{}",
        canon_main("t.f(true)")
    );
    canon_round("canon_bool_if", &src, &["let a = c\n", "let b = !c\n"], &["{ true }", "else"]);
}

#[test]
fn canon_no_op_ref_deref_pairs_are_removed() {
    let src = format!(
        "fn t.f(c: bool) -> u32 uses [] panics never\n    let x = &7u32\n    let p = *&*x\n    let q = &*&p\n    if c {{\n        (core.num.Wrapping.new(p) + core.num.Wrapping.new(*q)).get()\n    }} else {{\n        p\n    }}\nend t.f\n{}",
        canon_main("t.f(true)")
    );
    canon_round("canon_refs", &src, &["let p = *x\n", "let q = &p\n"], &["*&*", "&*&"]);
}

#[test]
fn canon_integer_literals_are_decimal() {
    let src = format!(
        "fn t.f() -> u32 uses [] panics never\n    let v = 0x10u32\n    let w = 0b1111_0000u32\n    let big = 0xFFFF_FFFF_FFFF_FFFF_FFFFu128\n    core.mem.drop(big)\n    (core.num.Wrapping.new(v) + core.num.Wrapping.new(w)).get()\nend t.f\n{}",
        canon_main("t.f()")
    );
    canon_round("canon_radix", &src, &["let v = 16u32\n", "let w = 240u32\n", "1_208_925_819_614_629_174_706_175u128"], &["0x", "0b"]);
}

#[test]
fn canon_blank_lines_inside_bodies_are_removed() {
    let src = format!(
        "fn t.f(c: bool) -> u32 uses [] panics never\n    let a = 1u32\n\n    let b = 2u32\n\n    if c {{\n        a\n    }} else {{\n        b\n    }}\nend t.f\n{}",
        canon_main("t.f(true)")
    );
    let t = Tmp::new_raw("canon_blank", &src);
    assert_eq!(run(&["fmt"], &t.0).status.code(), Some(0));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    let f = fixed.split("end t.f").next().unwrap();
    assert!(!f.contains("\n\n"), "本体の中に空行が残る:\n{}", fixed);
    assert!(fixed.contains("end t.f\n\nfn t.main"), "定義の間は空行 1 つ:\n{}", fixed);
}

#[test]
fn canon_return_then_else_moves_else_after_if() {
    let src = format!(
        "fn t.f(c: bool) -> u32 uses [] panics never\n    if c {{\n        return 1u32\n    }} else {{\n        2u32\n    }}\nend t.f\n{}",
        canon_main("t.f(true)")
    );
    canon_round("canon_ret_else", &src, &["        return 1u32\n    }\n    2u32\nend t.f"], &["} else {"]);
}

#[test]
fn canon_return_else_with_let_is_left_alone() {
    // else の `let` を後ろへ出すと、後の `let y` と同じ名前になる (E1021) ので、`else` は残す。
    let src = format!(
        "fn t.f(c: bool) -> u32 uses [] panics never\n    if c {{\n        return 1u32\n    }} else {{\n        let y = 2u32\n        core.mem.drop(y)\n    }}\n    let y = 3u32\n    y\nend t.f\n{}",
        canon_main("t.f(true)")
    );
    let t = Tmp::new_raw("canon_let_else", &src);
    assert_eq!(run(&["fmt"], &t.0).status.code(), Some(0));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains("} else {"), "{}", fixed);
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
}

#[test]
fn canon_let_then_tail_use_becomes_the_expression() {
    let src = format!(
        "fn t.f(x: u32) -> u32 uses [] panics never\n    let y = (core.num.Wrapping.new(x) + core.num.Wrapping.new(1u32)).get()\n    y\nend t.f\n{}",
        canon_main("t.f(1u32)")
    );
    canon_round("canon_let_tail", &src, &["    (core.num.Wrapping.new(x) + core.num.Wrapping.new(1u32)).get()\nend t.f"], &["let y"]);
}

#[test]
fn canon_empty_else_is_dropped() {
    let src = format!(
        "fn t.f(c: bool) -> u32 uses [] panics never\n    if c {{\n        core.mem.drop(1u32)\n    }} else {{\n    }}\n    2u32\nend t.f\n{}",
        canon_main("t.f(true)")
    );
    canon_round("canon_empty_else", &src, &["    }\n    2u32"], &["else"]);
}

#[test]
fn canon_unused_match_binding_is_underscore() {
    let src = format!(
        "fn t.f(p: (u32, u32)) -> u32 uses [] panics never\n    match p {{\n        (a, _b) => a\n    }}\nend t.f\n{}",
        canon_main("t.f((1u32, 2u32))")
    );
    canon_round("canon_arm_binding", &src, &["        (a, _) => a"], &["_b"]);
}

#[test]
fn canon_static_str_let_is_str() {
    let src = format!(
        "fn t.f() -> u32 uses [] panics never\n    let s: &'static str = \"hi\"\n    core.mem.drop(s)\n    1u32\nend t.f\n{}",
        canon_main("t.f()")
    );
    canon_round("canon_static_str", &src, &["let s: &str = \"hi\""], &["'static"]);
}

#[test]
fn canon_star_amp_of_a_place_is_the_place() {
    let src = format!(
        "fn t.f(c: bool) -> u32 uses [] panics never\n    let p = *&c\n    core.mem.drop(p)\n    1u32\nend t.f\n{}",
        canon_main("t.f(true)")
    );
    canon_round("canon_star_amp", &src, &["    let p = c\n"], &["*&"]);
}

#[test]
fn canon_mut_through_shared_ref_is_left_alone() {
    // `*&x` は可変性を変えるので、`&mut *&x` は書き換えない (書き換えると `&mut x` になり、拒まれる形が通ってしまう)。
    let src = "fn t.bad() -> u32 uses [] panics never\n    let mut x = 1u32\n    let r2 = &mut *&x\n    *r2 = 2u32\n    x\nend t.bad\n\n\
               fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.bad())\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("canon_mut_shared", src);
    assert_eq!(run(&["fmt"], &t.0).status.code(), Some(0));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains("let r2 = &mut *&x\n"), "{}", fixed);
    assert_eq!(run(&["check"], &t.0).status.code(), Some(1), "通ってはいけない");
}


/// 規則 O (書き方は 1 通り、2026-11-21): 診断 → `ksn fix` → `check` が通る → 2 回目の `fix` は何も変えない。
fn oneway_round_trip(name: &str, src: &str, code: &str, want: &str) {
    let t = Tmp::new_raw(name, src);
    // 別の試験が `KSN_ALLOW_B4=1` を立てても (同じ実行の環境変数) この規則は出す。
    let off = [("KSN_ALLOW_B4", "0")];
    let before = run_with_env(&["check", "--json"], &t.0, &off);
    assert_eq!(before.status.code(), Some(1), "{}", text(&before.stdout));
    assert!(codes(&text(&before.stdout)).iter().any(|c| c == code), "{}", text(&before.stdout));
    assert_eq!(run_with_env(&["fix"], &t.0, &off).status.code(), Some(0));
    let fixed = fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap();
    assert!(fixed.contains(want), "{fixed}");
    let c = run_with_env(&["check", "--json"], &t.0, &off);
    assert_eq!(c.status.code(), Some(0), "{}", text(&c.stdout));
    run_with_env(&["fix"], &t.0, &off);
    assert_eq!(fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap(), fixed);
}

#[test]
fn oneway_option_is_some_becomes_is_pattern() {
    let src = "fn t.a(o: Option<u32>, q: Option<u32>) -> bool uses [] panics never\n    let b = q\n    !o.is_none() && b.is_some()\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_is_some", src, "E2055", "!(o is None) && b is Some(_)");
}

#[test]
fn oneway_result_is_err_becomes_is_pattern() {
    let src = "fn t.a(r: Result<u32, u32>) -> bool uses [] panics never\n    r.is_err()\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_is_err", src, "E2055", "r is Err(_)");
}

#[test]
fn oneway_todo_becomes_panic_with_message() {
    let src = "fn t.a() -> () uses [] panics may\n    core.panic.todo()\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_todo", src, "E2057", "core.panic.panic(\"todo\")");
}

#[test]
fn oneway_unreachable_becomes_panic_with_message() {
    // 意味の基準 P5: `unreachable()` も `todo()` と同じく廃止し、`ksn fix` が `panic("unreachable")` に直す。
    let src = "fn t.a() -> () uses [] panics may\n    core.panic.unreachable()\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_unreachable", src, "E2057", "core.panic.panic(\"unreachable\")");
}

#[test]
fn oneway_unreachable_as_a_value_is_rejected() {
    // 呼ばずに値として使う形も E2057 (以前はすり抜けて木走査だけで動いた)。
    let src = "fn t.main() -> () uses [] panics may\n    let f = core.panic.unreachable\n    f()\nend t.main\n";
    let t = Tmp::new_raw("oneway_unreachable_value", src);
    let o = run(&["check"], &t.0);
    assert!(text(&o.stdout).contains("E2057") || text(&o.stderr).contains("E2057"), "{}{}", text(&o.stdout), text(&o.stderr));
}

#[test]
fn oneway_sort_unstable_becomes_sort() {
    let src = "fn t.a(v: &mut [u32]) -> () uses [] panics never\n    v.sort_unstable()\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_sort", src, "E2058", "v.sort()");
}

#[test]
fn oneway_is_true_eq_becomes_check_eq() {
    let src = "fn t.a(v: u32) -> () uses [] panics may\n    core.check.is_true(v == 1u32)\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_is_true", src, "E2059", "core.check.eq(v, 1u32)");
}

#[test]
fn oneway_trim_pair_becomes_trim() {
    let src = "fn t.a(s: &str) -> &str uses [] panics never\n    s.trim_start().trim_end()\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_trim", src, "E2060", "s.trim()");
}

#[test]
fn oneway_push_display_literal_becomes_push_str() {
    let src = "fn t.a() -> Result<(), alloc.alloc.AllocError> uses [alloc] panics never\n    let mut s = alloc.string.String.from_str(std.alloc.SYSTEM, \"a\")?\n    s.push_display(&\"lit\")?\n    core.mem.drop(s)\n    Ok(())\nend t.a\n\nfn t.main() -> Result<(), alloc.alloc.AllocError> uses [alloc] panics never\n    t.a()?\n    Ok(())\nend t.main\n";
    oneway_round_trip("oneway_push_display", src, "E2061", "s.push_str(\"lit\")?");
}

#[test]
fn oneway_noop_wrapping_add_zero_is_removed() {
    let src = "fn t.a(x: u32) -> u32 uses [] panics never\n    (core.num.Wrapping.new(x) + core.num.Wrapping.new(0u32)).get()\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_noop_add", src, "E2062", "    x\nend t.a");
}

#[test]
fn oneway_then_some_becomes_if() {
    let src = "fn t.a(c: bool) -> Option<u32> uses [] panics never\n    c.then_some(1u32)\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_then_some", src, "E2063", "if c");
}

#[test]
fn oneway_unwrap_or_becomes_match() {
    let src = "fn t.a(o: Option<u32>, r: Result<u32, u8>, xs: &[u32]) -> u32 uses [] panics never\n    let a = o.unwrap_or(1u32)\n    let b = r.unwrap_or(2u32)\n    let c = *xs.get(0usize).unwrap_or(&3u32)\n    (core.num.Wrapping.new(a) + core.num.Wrapping.new(b) + core.num.Wrapping.new(c)).get()\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_unwrap_or", src, "E2076", "Err(_) => 2u32");
    let t = Tmp::new_raw("oneway_unwrap_or_deref", src);
    run_with_env(&["fix"], &t.0, &[("KSN_ALLOW_B4", "0")]);
    let fixed = fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap();
    assert!(fixed.contains("Some(v) => *v") && fixed.contains("None => 3u32"), "{fixed}");
}

#[test]
fn oneway_ok_or_and_map_err_with_question_become_return_err() {
    let src = "fn t.a(o: Option<u32>, r: Result<u32, u8>) -> Result<u32, u16> uses [] panics never\n    let a = o.ok_or(7u16)?\n    let b = r.map_err(t.conv)?\n    Ok((core.num.Wrapping.new(a) + core.num.Wrapping.new(b)).get())\nend t.a\n\nfn t.conv(e: u8) -> u16 uses [] panics never\n    u16.from_u8(e)\nend t.conv\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_ok_or_map_err", src, "E2076", "None => return Err(7u16)");
    let t = Tmp::new_raw("oneway_ok_or_map_err_b", src);
    run_with_env(&["fix"], &t.0, &[("KSN_ALLOW_B4", "0")]);
    let fixed = fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap();
    assert!(fixed.contains("return Err(t.conv("), "{fixed}");
}

#[test]
fn oneway_option_map_of_a_function_name_becomes_match() {
    let src = "fn t.a(o: Option<u32>) -> Option<u32> uses [] panics never\n    o.map(t.inc)\nend t.a\n\nfn t.inc(x: u32) -> u32 uses [] panics never\n    x\nend t.inc\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_option_map", src, "E2076", "Some(v) => Some(t.inc(v))");
}

#[test]
fn oneway_unwrap_or_with_observable_drop_default_is_not_fixed() {
    // 既定値の破棄が目に見える (Drop を手書きした型) ときは評価する時が変わるので、診断だけで直さない。
    let src = "type t.D\n    id: u32\nend t.D\n\nimpl core.ops.Drop for t.D\nfn t.D.drop(self: &mut t.D) -> () uses [] panics never impls core.ops.Drop\n    ()\nend t.D.drop\n\nfn t.a(o: Option<t.D>) -> t.D uses [] panics never\n    o.unwrap_or(t.D {\n        id: 1u32\n    })\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    let t = Tmp::new_raw("oneway_unwrap_or_drop", src);
    let out = text(&run_with_env(&["check", "--json"], &t.0, &[("KSN_ALLOW_B4", "0")]).stdout);
    assert!(out.contains("E2076") && out.contains("(manual"), "{out}");
    assert!(out.contains("\"fix\": []"), "{out}");
}

#[test]
fn oneway_let_underscore_name_becomes_let_underscore() {
    let src = "fn t.a(v: &mut std.vec.Vec<u32>) -> () uses [] panics never\n    let _old = v.pop()\n    let mut _m = v.pop()\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_let_underscore", src, "E2078", "let _ = v.pop()");
}

#[test]
fn oneway_from_str_radix_ten_becomes_parse() {
    let src = "fn t.a(s: &str) -> Result<u32, core.num.ParseIntError> uses [] panics never\n    u32.from_str_radix(s, 10u32)\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_radix", src, "E2064", "u32.parse(s)");
}

#[test]
fn oneway_clone_on_copy_becomes_the_value() {
    let src = "fn t.a(x: u32) -> u32 uses [] panics never\n    let y = x.clone()\n    core.mem.drop(0u8)\n    y\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_clone", src, "E2065", "let y = x\n");
}

#[test]
fn oneway_negated_integer_comparison_is_flipped() {
    let src = "fn t.a(x: u32, y: u32) -> bool uses [] panics never\n    let a = !(x < y)\n    a && !(y >= 3u32)\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_neg_cmp", src, "E2066", "let a = x >= y\n    a && y < 3u32");
}

#[test]
fn oneway_negated_float_comparison_is_kept() {
    let src = "fn t.a(x: f64, y: f64) -> bool uses [] panics never\n    !(x < y)\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    let t = Tmp::new_raw("oneway_neg_float", src);
    let c = run(&["check", "--json"], &t.0);
    assert_eq!(c.status.code(), Some(0), "{}", text(&c.stdout));
}

#[test]
fn oneway_turbofish_decided_by_arguments_is_removed() {
    let src = "fn t.id[T](x: T) -> T uses [] panics never\n    x\nend t.id\n\nfn t.a(n: u32) -> u32 uses [] panics never\n    t.id::<u32>(n)\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_turbofish", src, "E2067", "t.id(n)");
}

#[test]
fn oneway_turbofish_nested_on_one_line_is_removed() {
    // 同一行にネストした 2 つの `::<` がある。内側のみ引数で型が決まり、
    // 外側は受け手の型から決まるので対象外。列指定で内側の `::<` だけを外す。
    // 列不明のフォールバックは `::<` が複数ある行を直さない。
    let src = "fn t.id[T](x: T) -> T uses [] panics never\n    x\nend t.id\n\nfn t.main() -> () uses [] panics never\n    let x = t.id::<u32>(t.id::<u32>(1u32))\n    core.mem.drop(x)\n    ()\nend t.main\n";
    oneway_round_trip("oneway_turbofish_nested", src, "E2067", "t.id::<u32>(t.id(1u32))");
}

#[test]
fn oneway_is_none_on_linear_payload_becomes_is() {
    let src = "type t.Res linear\n    id: u32\nend t.Res\n\nfn t.close(r: t.Res) -> u32 uses [] panics never\n    let t.Res { id: id } = r\n    id\nend t.close\n\nfn t.main() -> () uses [] panics never\n    let o = Some(t.Res { id: 1u32 })\n    core.mem.drop(o.is_none())\n    match o {\n        Some(r) => core.mem.drop(t.close(r))\n        None => core.mem.drop(0u32)\n    }\nend t.main\n";
    oneway_round_trip("oneway_is_linear", src, "E2055", "o is None");
}

#[test]
fn oneway_none_comparison_fmt_gives_is_directly() {
    let src = "fn t.a(o: Option<u32>) -> bool uses [] panics never\n    o != None\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    let t = Tmp::new_raw("oneway_none_cmp", src);
    assert_eq!(run(&["fmt"], &t.0).status.code(), Some(0));
    let f = fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap();
    assert!(f.contains("o is Some(_)"), "{f}");
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
}

#[test]
fn oneway_then_some_inside_a_larger_expression_becomes_if_expression() {
    let src = "fn t.a(c: bool) -> () uses [] panics never\n    core.mem.drop(c.then_some(1u32))\n    let o = Some(c.then_some(2u32))\n    core.mem.drop(o)\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_then_some_arg", src, "E2063", "core.mem.drop(if c {");
}

#[test]
fn oneway_bool_match_becomes_if() {
    let src = "fn t.a(c: bool, o: Option<u32>, x: u32, y: u32) -> u32 uses [] panics never\n    match c {\n        true => core.mem.drop(1u32)\n        false => core.mem.drop(2u32)\n    }\n    x\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_bool_match_becomes_if", src, "E2068", "if c {\n        core.mem.drop(1u32)\n    } else {\n        core.mem.drop(2u32)\n    }");
}

#[test]
fn oneway_bool_match_blocks_become_if() {
    let src = "fn t.a(c: bool, o: Option<u32>, x: u32, y: u32) -> u32 uses [] panics never\n    let r = match c {\n        false => {\n            let z = 1u32\n            core.mem.drop(0u8)\n            z\n        }\n        true => x\n    }\n    core.mem.drop(0u8)\n    r\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_bool_match_blocks_become_if", src, "E2068", "let r = if c {\n        x\n    } else {\n        let z = 1u32\n        core.mem.drop(0u8)\n        z\n    }");
}

#[test]
fn oneway_option_match_none_unit_becomes_if_let() {
    let src = "fn t.a(c: bool, o: Option<u32>, x: u32, y: u32) -> u32 uses [] panics never\n    match o {\n        Some(v) => core.mem.drop(v)\n        None => ()\n    }\n    x\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_option_match_none_unit_becomes_if_let", src, "E2069", "if let Some(v) = o {\n        core.mem.drop(v)\n    }");
}

/// 線形な値を値で持つ Option の `None => ()` は E2069 にしない (if let にすると暗黙の `_` が値を捨てて E3003 になる)。
#[test]
fn oneway_linear_option_match_keeps_none_arm() {
    let src = "type t.H linear pub\n    v: u32\nend t.H\n\nfn t.close(h: t.H) -> () uses [] panics never\n    let t.H {\n        v: v\n    } = h\n    core.mem.drop(v)\nend t.close\n\nfn t.a(o: Option<t.H>) -> () uses [] panics never\n    match o {\n        Some(h) => t.close(h)\n        None => ()\n    }\nend t.a\n\nfn t.main() -> () uses [] panics never\n    t.a(None)\nend t.main\n";
    let t = Tmp::new("oneway_linear_option", src);
    let c = run(&["check", "--json"], &t.0);
    let cout = text(&c.stdout);
    assert!(codes(&cout).is_empty(), "{}", cout);
    // `T: linear` の型パラメータも線形とみなす (moves.rs の E3003 と同じ判定)。
    let generic = "fn t.a[T: linear](o: Option<T>, f: fn(T) -> () uses [] panics never) -> () uses [] panics never\n    match o {\n        Some(h) => f(h)\n        None => ()\n    }\nend t.a\n\nfn t.main() -> () uses [] panics never\n    core.mem.drop(1u8)\nend t.main\n";
    let g = Tmp::new("oneway_linear_option_generic", generic);
    let gout = text(&run(&["check", "--json"], &g.0).stdout);
    assert!(codes(&gout).is_empty(), "{}", gout);
    // 参照越しの照合は値を捨てないので、今までどおり E2069 (if let に直す)。
    let by_ref = "type t.H linear pub\n    v: u32\nend t.H\n\nfn t.a(o: &Option<t.H>) -> () uses [] panics never\n    match o {\n        Some(h) => core.mem.drop(h.v)\n        None => ()\n    }\nend t.a\n\nfn t.main() -> () uses [] panics never\n    core.mem.drop(1u8)\nend t.main\n";
    let r = Tmp::new_raw("oneway_linear_option_ref", by_ref);
    let _ = run(&["fmt"], &r.0);
    let rout = text(&run(&["check", "--json"], &r.0).stdout);
    assert!(codes(&rout).iter().any(|c| c == "E2069"), "{}", rout);
}

#[test]
fn oneway_some_literal_comparison_becomes_is() {
    let src = "fn t.a(c: bool, o: Option<u32>, x: u32, y: u32) -> u32 uses [] panics never\n    core.mem.drop(o == Some(3u32))\n    core.mem.drop(o != Some(4u32))\n    x\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_some_literal_comparison_becomes_is", src, "E2071", "core.mem.drop(o is Some(3u32))");
}

#[test]
fn oneway_counting_while_becomes_for() {
    let src = "fn t.a(c: bool, o: Option<u32>, x: u32, y: u32) -> u32 uses [] panics never\n    let mut i = core.num.Wrapping.new(0u32)\n    let mut acc = core.num.Wrapping.new(0u32)\n    while i.get() < y {\n        acc = acc + i\n        i = i + core.num.Wrapping.new(1u32)\n    }\n    acc.get()\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_counting_while_becomes_for", src, "E2070", "for i in core.iter.range(0u32, y) {");
}

#[test]
fn oneway_identity_bit_and_neg_forms_are_removed() {
    let src = "fn t.a(c: bool, o: Option<u32>, x: u32, y: u32) -> u32 uses [] panics never\n    let a = (--core.num.Wrapping.new(x)).get()\n    let b = a | 0u32\n    let v4 = core.num.Wrapping.new(b)\n    let c2 = (v4 + core.num.Wrapping.new(3u32) - core.num.Wrapping.new(3u32)).get()\n    core.mem.drop(0u8)\n    c2.max(c2)\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_identity_bit_and_neg_forms_are_removed", src, "E2062", "let b = a\n");
}

#[test]
fn oneway_identity_self_comparison_and_sub_are_constants() {
    let src = "fn t.a(c: bool, o: Option<u32>, x: u32, y: u32) -> u32 uses [] panics never\n    core.mem.drop(x == x)\n    core.mem.drop((core.num.Wrapping.new(x) - core.num.Wrapping.new(x)).get())\n    x\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_identity_self_comparison_and_sub_are_constants", src, "E2062", "core.mem.drop(true)");
}

#[test]
fn oneway_counting_while_that_uses_the_counter_afterwards_is_kept() {
    let src = "fn t.a(y: u32) -> u32 uses [] panics never\n    let mut i = 0u32\n    while i < y {\n        core.mem.drop(i)\n        i = i + 1u32\n    }\n    i\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    let t = Tmp::new_raw("oneway_while_keep", src);
    assert_eq!(run(&["check", "--json"], &t.0).status.code(), Some(0));
}

#[test]
fn oneway_unmutated_let_mut_becomes_let() {
    let src = "fn t.a(x: u32) -> u32 uses [] panics never\n    let mut z = x\n    let mut w = core.num.Wrapping.new(x)\n    w = w + core.num.Wrapping.new(1u32)\n    (core.num.Wrapping.new(z) + core.num.Wrapping.new(w.get())).get()\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_let_mut", src, "E2072", "let z = x\n    let mut w = x");
}

#[test]
fn oneway_zero_arg_closure_becomes_the_function_value() {
    let src = "fn t.one() -> u32 uses [] panics never\n    1u32\nend t.one\n\nfn t.a() -> u32 uses [] panics never\n    let f = fn() -> u32 capture [] {\n        t.one()\n    }\n    f()\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_closure0", src, "E2073", "let f = t.one\n");
}

#[test]
fn oneway_closure_over_generic_fn_becomes_the_function_value() {
    let src = "fn t.a(x: u32) -> u32 uses [] panics never\n    let f = fn(p: u32) -> u32 capture [] {\n        t.id(p)\n    }\n    f(x)\nend t.a\n\nfn t.id[T](x: T) -> T uses [] panics never\n    x\nend t.id\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_closure_gen", src, "E2073", "let f = t.id\n");
}

#[test]
fn oneway_trivial_closure_becomes_the_function_value() {
    let src = "fn t.a(x: u32) -> u32 uses [] panics never\n    let f = fn(p: u32, q: u32) -> u32 capture [] {\n        t.add(p, q)\n    }\n    f(x, x)\nend t.a\n\nfn t.add(a: u32, b: u32) -> u32 uses [] panics never\n    (core.num.Wrapping.new(a) + core.num.Wrapping.new(b)).get()\nend t.add\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_closure", src, "E2073", "let f = t.add\n");
}

#[test]
fn oneway_fmt_write_literal_becomes_push_str() {
    let src = "fn t.a() -> Result<(), alloc.alloc.AllocError> uses [alloc] panics never\n    let mut s = alloc.string.String.from_str(std.alloc.SYSTEM, \"a\")?\n    alloc.fmt.write(&mut s, &\"lit\")?\n    core.mem.drop(s)\n    Ok(())\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_fmt_write", src, "E2061", "s.push_str(\"lit\")?");
}

#[test]
fn oneway_and_with_max_constant_is_removed() {
    let src = "fn t.a(x: u32) -> u32 uses [] panics never\n    let y = x & core.num.u32.MAX\n    core.mem.drop(0u8)\n    y\nend t.a\n\nfn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    oneway_round_trip("oneway_max", src, "E2062", "let y = x\n");
}


#[test]
fn fmt_drops_import_made_unused_by_short_names_only() {
    // 短縮名への書き換えで使われなくなった `import alloc.vec` は fmt が落とす。
    let src = "import alloc.vec\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    let v: alloc.vec.Vec<i32, std.alloc.System> = alloc.vec.Vec.new(std.alloc.SYSTEM)\n    let _ = v\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("fmtdropimp", src);
    assert_eq!(run(&["fmt"], &t.0).status.code(), Some(0));
    let out = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(!out.contains("import alloc.vec"), "{out}");
    assert!(out.contains("std.vec.Vec<i32>"), "{out}");
    // 元から未使用の import は落とさない (E1020 のまま)。
    let src2 = "import alloc.vec\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    Ok(())\nend t.main\n";
    let t2 = Tmp::new_raw("fmtkeepimp", src2);
    run(&["fmt"], &t2.0);
    let out2 = fs::read_to_string(t2.0.join("src/t.ksn")).unwrap();
    assert!(out2.contains("import alloc.vec"), "{out2}");
}

// ---- Rust 風の表面の形を、構文として読めないファイルでも `ksn fix` が正規形に直す (surface_fix.rs) ----

fn surface_round(name: &str, src: &str, gone: &str, want: &str) {
    let t = Tmp::new_raw(name, src);
    run(&["fix"], &t.0);
    let f = t.0.join("src").join("t.ksn");
    let once = fs::read_to_string(&f).unwrap();
    assert!(once.contains(want), "{}: want {:?} in\n{}", name, want, once);
    let o = run(&["check", "--json"], &t.0);
    let got = text(&o.stdout);
    assert!(!got.contains(gone), "{}: {} remains\n{}", name, gone, got);
    run(&["fix"], &t.0);
    assert_eq!(fs::read_to_string(&f).unwrap(), once, "{}: second fix changed the file", name);
}

#[test]
fn fix_surface_enum_header_body() {
    surface_round("sf_enum", "enum t.E: A(u8), B, C\nend t.E\n\nfn t.main() -> u8 uses [] panics never\n    1u8\nend t.main\n", "E0047", "    A(u8)\n    B\n    C\n");
}

#[test]
fn fix_surface_empty_arm_and_inline_block() {
    let src = "fn t.main() -> u8 uses [] panics never\n    let mut x = 1u8\n    match Some(2u8) {\n        Some(_) => { x = 3u8; x = 4u8; }\n        None => {}\n    }\n    x\nend t.main\n";
    surface_round("sf_block", src, "E0056", "x = 3u8\n        x = 4u8\n");
}

#[test]
fn fix_surface_impl_methods() {
    let src = "trait t.Tr[E: uses, P: panics] pub\n    fn get(self: &Self) -> u8 uses [E] panics P\nend t.Tr\n\ntype t.S\n    v: u8\nend t.S\n\nimpl t.Tr<[], never> for t.S\n    fn get(self: &Self) -> u8 uses [] panics never\n        self.v\nend t.S\n\nfn t.main() -> u8 uses [] panics never\n    1u8\nend t.main\n";
    surface_round("sf_impl", src, "E0062", "fn t.S.get(self: &t.S) -> u8 uses [] panics never impls t.Tr<[], never>");
}

#[test]
fn fix_surface_one_line_definitions_and_empty_derive() {
    let src = "type t.Item derive [Debug, Clone] pub a: u32 b: u32 end t.Item\n\nenum t.E derive [Debug] pub X(u8) Y end t.E\n\ntype t.C derive [] pub\n    p: u32, q: u32\nend t.C\n\nfn t.main() -> u8 uses [] panics never\n    1u8\nend t.main\n";
    surface_round("sf_oneline", src, "E0002", "type t.Item derive [Debug, Clone] pub\n    a: u32\n    b: u32\nend t.Item");
}

#[test]
fn fix_surface_brace_definitions() {
    let src = "type t.S {\n    a: u8,\n    b: u8,\n}\n\nfn t.main() -> u8 uses [] panics never {\n    1u8\n}\n";
    surface_round("sf_brace", src, "E0043", "type t.S\n    a: u8\n    b: u8\nend t.S");
}

#[test]
fn fix_surface_colon_definitions_without_end_and_bare_end() {
    let src = "type t.S: a: u8, b: std.vec.Vec<u8, std.alloc.System>\nenum t.E: X, Y(u8)\n\nfn t.main() -> u8 uses [] panics never\n    1u8\nend\n";
    surface_round("sf_colon", src, "E0002", "type t.S\n    a: u8\n    b: std.vec.Vec<u8, std.alloc.System>\nend t.S");
}

#[test]
fn fix_surface_trait_colon_header_and_semicolon_methods() {
    let src = "trait t.Tr[E: uses, P: panics]: fn a(self: &Self) -> u8 uses [E] panics P; fn b(self: &Self) -> u8 uses [E] panics P\n\nfn t.main() -> u8 uses [] panics never\n    1u8\nend t.main\n";
    surface_round("sf_trait", src, "E0002", "trait t.Tr[E: uses, P: panics]\n    fn a(");
}

#[test]
fn fix_surface_one_line_if_else_chain() {
    let src = "fn t.main() -> u8 uses [] panics never\n    let c = true\n    let v = if c { 1u8 } else { 2u8 }\n    v\nend t.main\n";
    surface_round("sf_ifelse", src, "E0056", "if c {\n        1u8\n    } else {\n        2u8\n    }");
}

#[test]
fn fix_surface_impl_with_fqn_methods_and_indented_end() {
    let src = "trait t.Tr[E: uses, P: panics] pub\n    fn get(self: &Self) -> u8 uses [E] panics P\nend t.Tr\n\ntype t.S\n    v: u8\nend t.S\n\nimpl t.Tr<[], never> for t.S\n    fn t.S.get(self: &Self) -> u8 uses [] panics never\n        self.v\n    end t.S.get\nend t.S\n\nfn t.main() -> u8 uses [] panics never\n    1u8\nend t.main\n";
    surface_round("sf_impl_fqn", src, "E0062", "fn t.S.get(self: &t.S) -> u8 uses [] panics never impls t.Tr<[], never>");
}

#[test]
fn fix_surface_trailing_colon_header_and_spaced_static() {
    let src = "type t.S: a: std.boxed.Box<dyn t.Tr + ' static> end t.S\n\ntrait t.Tr[E: uses, P: panics]:\n    fn a(self: &Self) -> u8 uses [E] panics P\nend t.Tr\n\nfn t.main() -> u8 uses [] panics never\n    1u8\nend t.main\n";
    surface_round("sf_static", src, "E0002", "trait t.Tr[E: uses, P: panics]\n    fn a(");
}

#[test]
fn fix_surface_field_shorthand_and_empty_impl_end() {
    let src = "type t.P\n    a: u8\n    b: u8\nend t.P\n\ntrait t.Tr[E: uses, P: panics] pub\n    fn g(self: &Self) -> u8 uses [E] panics P\nend t.Tr\n\nimpl core.cmp.Eq for t.P\nend core.cmp.Eq for t.P\n\nfn t.main() -> t.P uses [] panics never\n    let a = 1u8\n    let b = 2u8\n    t.P { a, b }\nend t.main\n";
    surface_round("sf_short", src, "E0061", "t.P {\n        a: a\n        b: b\n    }");
}

// ---- `as` キャスト (E0042) の `ksn fix` ----

/// 幅が広がる `as` キャストは `T.from_src(x)` に直り、`ksn check` が通り、2 回目は無変化。
#[test]
fn fix_as_cast_widening() {
    surface_round(
        "as_widen",
        "fn t.main() -> u64 uses [] panics never\n    let x: u8 = 5u8\n    let y: u64 = x as u64\n    y\nend t.main\n",
        "E0042",
        "u64.from_u8(x)",
    );
}

/// 縮小・符号変更の `as` キャストは `try_from` が `Result` を返すため機械適用不可。
/// `ksn fix` は何も変えず、E0042 はそのまま残り、`ksn explain E0042` で直し方が示される。
#[test]
fn fix_as_cast_narrowing_left_unfixed() {
    let src = "fn t.main() -> u8 uses [] panics never\n    let x: u64 = 500u64\n    let y: u8 = x as u8\n    y\nend t.main\n";
    let t = Tmp::new_raw("as_narrow", src);
    // 修正前には E0042 が出る。
    let before = run(&["check", "--json"], &t.0);
    assert!(codes(&text(&before.stdout)).iter().any(|c| c == "E0042"), "{}", text(&before.stdout));
    // `fix` は何も変えない（check は E0042 でまだ失敗する）。
    assert_eq!(run(&["fix"], &t.0).status.code(), Some(1));
    let fixed = fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap();
    assert_eq!(fixed, src, "narrowing as cast must not be rewritten");
    // E0042 はそのまま。
    let after = run(&["check", "--json"], &t.0);
    assert!(codes(&text(&after.stdout)).iter().any(|c| c == "E0042"), "{}", text(&after.stdout));
}

/// 編集距離の「did you mean」案内は診断の文面に残るが、`ksn fix` は何も当てはめない
/// (B3: 編集距離の当て推量を黙って適用して意味を変えるのをやめる。診断から
/// 「(`ksn fix` で直せる)」は外れる)。
#[test]
fn fix_does_not_apply_did_you_mean_method_guess() {
    let src = "fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.trailing(1u64))\n    Ok(())\nend t.main\n\n\
               fn t.trailing(a: u64) -> u32 uses [] panics never\n    a.trailing_ones()\nend t.trailing\n";
    let t = Tmp::new_raw("fix_didyoumean_trailing", src);
    let before = run(&["check", "--json"], &t.0);
    let bout = text(&before.stdout);
    assert!(codes(&bout).iter().any(|c| c == "E1108"), "{}", bout);
    assert!(bout.contains("did you mean `trailing_zeros`"), "{}", bout);
    // `fix` は何も当てはめず、終了コードは 1（エラーが残る）。
    assert_eq!(run(&["fix"], &t.0).status.code(), Some(1));
    let fixed = fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap();
    assert_eq!(fixed, src, "did-you-mean guess must not be applied: {fixed}");
    // チェックはまだ失敗し、案内は文面に残る。
    let after = run(&["check", "--json"], &t.0);
    let aout = text(&after.stdout);
    assert!(codes(&aout).iter().any(|c| c == "E1108"), "{}", aout);
    assert!(aout.contains("did you mean `trailing_zeros`"), "{}", aout);
}

/// `4u8.success()` は存在しない (`successor` はある)。`ksn fix` は `successor` に
/// 書き換えず、ファイルは不変、`ksn check` はまだ E1108 を出す。
#[test]
fn fix_does_not_apply_did_you_mean_successor() {
    let src = "fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(4u8.success())\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("fix_didyoumean_success", src);
    let before = run(&["check", "--json"], &t.0);
    let bout = text(&before.stdout);
    assert!(codes(&bout).iter().any(|c| c == "E1108"), "{}", bout);
    assert!(bout.contains("did you mean `successor`"), "{}", bout);
    assert_eq!(run(&["fix"], &t.0).status.code(), Some(1));
    let fixed = fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap();
    assert_eq!(fixed, src, "did-you-mean guess must not be applied: {fixed}");
    let after = run(&["check", "--json"], &t.0);
    let aout = text(&after.stdout);
    assert!(codes(&aout).iter().any(|c| c == "E1108"), "{}", aout);
    assert!(aout.contains("did you mean `successor`"), "{}", aout);
}

/// `core.cmp.max` は未解決 (`core.cmp.Eq` は別のもの)。`ksn fix` は `Eq` に
/// 書き換えず、ファイルは不変、`ksn check` はまだ E1101 を出す。
#[test]
fn fix_does_not_apply_did_you_mean_core_cmp_max() {
    let src = "fn t.m(a: u64, b: u64) -> u64 uses [] panics never\n    core.cmp.max(a, b)\nend t.m\n\n\
               fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.m(1u64, 2u64))\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("fix_didyoumean_cmp_max", src);
    let before = run(&["check", "--json"], &t.0);
    let bout = text(&before.stdout);
    assert!(codes(&bout).iter().any(|c| c == "E1101"), "{}", bout);
    assert!(bout.contains("did you mean"), "{}", bout);
    assert_eq!(run(&["fix"], &t.0).status.code(), Some(1));
    let fixed = fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap();
    assert_eq!(fixed, src, "did-you-mean guess must not be applied: {fixed}");
    let after = run(&["check", "--json"], &t.0);
    let aout = text(&after.stdout);
    assert!(codes(&aout).iter().any(|c| c == "E1101"), "{}", aout);
    assert!(aout.contains("did you mean"), "{}", aout);
}


/// 100 文字を超える行の `let` への括り出し (fmt_hoist.rs)。`ksn fmt` が縮め、`check` が通り、`run` の出力が同じ。
fn hoist_case(name: &str, body: &str) -> (String, String) {
    let src = format!("fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never\n{}\n    Ok(())\nend t.main\n", body);
    let t = Tmp::new_raw(name, &src);
    let o = run(&["fmt"], &t.0);
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert_eq!(run(&["fmt", "--check"], &t.0).status.code(), Some(0), "not a fixpoint: {}\n{}", fixed, text(&o.stdout));
    let c = run(&["check"], &t.0);
    let out = run(&["run"], &t.0);
    (fixed, format!("{}{}|{}", text(&c.stdout), text(&c.stderr), text(&out.stdout)))
}

#[test]
fn fmt_hoists_leading_call_arguments_into_lets() {
    let body = "    let b = 1000000000000u64\n    let w5 = (core.num.Wrapping.new(b) + core.num.Wrapping.new(2000000000000u64)).get()\n    let w6 = (core.num.Wrapping.new(b) * core.num.Wrapping.new(3u64)).get()\n    let w6 = core.num.Wrapping.new(b) + core.num.Wrapping.new(w5) + core.num.Wrapping.new(w6)\n    let w7 = (w6 + core.num.Wrapping.new(b)).get()\n    let w14 = w7\n    let t = w14\n    core.mem.drop(std.io.print_line(std.string.String.new().as_str()))\n    let w8 = (core.num.Wrapping.new(b) * core.num.Wrapping.new(2u64)).get()\n    let w9 = (core.num.Wrapping.new(b) - core.num.Wrapping.new(1u64)).get()\n    let w7 = core.num.Wrapping.new(b) + core.num.Wrapping.new(w8)\n    let w10 = (w7 + core.num.Wrapping.new(w9)).get()\n    let w11 = (core.num.Wrapping.new(b) * core.num.Wrapping.new(8u64)).get()\n    let w8 = core.num.Wrapping.new(t.min(w10)) + core.num.Wrapping.new(w11)\n    let w12 = (w8 + core.num.Wrapping.new(t)).get()\n    let w15 = w12\n    let q = w15\n    core.mem.drop(q)";
    let (fixed, outcome) = hoist_case("hoist_chain", body);
    assert!(fixed.lines().all(|l| l.chars().count() <= 100), "{}", fixed);
    assert!(fixed.contains("let q_a = "), "{}", fixed);
    assert!(!outcome.contains("E0055") && !outcome.contains("error"), "{}\n{}", fixed, outcome);
}

#[test]
fn fmt_hoists_the_left_part_of_a_condition_chain() {
    let body = "    let c = 7u32\n    let ok = c < 1u32 || c > 2048u32 || c == 5u32 || c == 6u32 || c == 9u32 || c == 10u32 || c == 11u32 || c == 12u32\n    if ok {\n        core.mem.drop(std.io.print_line(\"big\"))\n    }";
    let (fixed, outcome) = hoist_case("hoist_cond", body);
    assert!(fixed.contains("let ok_a = c < 1u32 || "), "{}", fixed);
    assert!(fixed.contains("let ok = ok_a || "), "{}", fixed);
    assert!(!outcome.contains("E0055") && !outcome.contains("error"), "{}\n{}", fixed, outcome);
}

#[test]
fn fmt_keeps_e0055_when_hoisting_would_change_meaning() {
    // `&&` 混じり・`if` の枝・閉包は括り出さない (借用・一時値の引数は、`let` にせず引数 1 つ 1 行に畳む: 次の試験)。
    let long = "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx";
    for (k, line) in [
        format!("    let r = if c > 1u32 {{ u32.from_usize({}.len()) }} else {{ 0u32 }}", long),
        format!("    while c < 1u32 || c > 2u32 || c < 3u32 || c > 4u32 || c < 5u32 || c < 6u32 || c > 7u32 || c == 800000000u32 {{"),
        format!("    let r = t.f(|v| (core.num.Wrapping.new(v) + core.num.Wrapping.new({}u32)).get(), c, c)", "1000000000000000000000000000000000000000000000000000000000000000000000"),
    ]
    .into_iter()
    .enumerate()
    {
        let src = format!("fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    let c = 1u32\n{}\n    Ok(())\nend t.main\n", line);
        let t = Tmp::new_raw(&format!("hoist_refuse{}", k), &src);
        let before = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
        run(&["fmt"], &t.0);
        let after = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
        // 括り出されない (数の桁区切りなどの整形は入ってよい)。
        assert_eq!(before.matches("let ").count(), after.matches("let ").count(), "case {} must not gain a let:\n{}", k, after);
        assert!(text(&run(&["check"], &t.0).stdout).contains("E0055"), "case {} keeps E0055", k);
    }
}

#[test]
fn fmt_folds_a_long_call_one_argument_per_line_when_it_cannot_hoist() {
    // 借用 (`&`)・一時値を借りるメソッドの引数は `let` にできない: 呼び出しを引数 1 つ 1 行に畳む (意味は同じ)。
    let long1 = "let w3 = core.num.Wrapping.new(c) * core.num.Wrapping.new(7777777u32)\nlet w2 = w3 + core.num.Wrapping.new(88888888u32)\nlet w1 = (w2 + core.num.Wrapping.new(99999999u32)).get()\nw1";
    let long2 = "let w6 = core.num.Wrapping.new(c) + core.num.Wrapping.new(1000000000u32)\nlet w5 = w6 + core.num.Wrapping.new(1000000000u32)\nlet w4 = (w5 + core.num.Wrapping.new(7u32)).get()\nw4";
    for (k, line) in [
        format!("    let r = t.f(&{}, c)", long1),
        format!("    let r = t.f(make().as_str().len(), {}, c)", long2),
        format!("    if t.f(make().as_str().len(), {}, c).is_err() {{", long2),
        format!("    match t.f(make().as_str().len(), {}, c) {{", long2),
    ]
    .into_iter()
    .enumerate()
    {
        let tail = if k >= 2 { "\n        core.mem.drop(c)\n    }" } else { "" };
        let tail = if k == 3 { "\n        _ => core.mem.drop(c)\n    }" } else { tail };
        let src = format!("fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    let c = 1u32\n{}{}\n    Ok(())\nend t.main\n", line, tail);
        let t = Tmp::new_raw(&format!("fold_call{}", k), &src);
        run(&["fmt"], &t.0);
        let after = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
        assert!(after.lines().all(|l| l.chars().count() <= 100), "case {}:\n{}", k, after);
        assert!(after.contains("t.f(\n"), "case {} folds the call:\n{}", k, after);
        assert_eq!(run(&["fmt", "--check"], &t.0).status.code(), Some(0), "case {} not a fixpoint:\n{}", k, after);
        assert!(!text(&run(&["check"], &t.0).stdout).contains("E0055"), "case {}:\n{}", k, after);
    }
}

#[test]
fn fmt_folds_a_long_match_arm_header() {
    let src = "fn t.w(a: &mut u32, b: &[u8], c: &[u8]) -> Result<(), ()> uses [] panics never\n    Ok(())\nend t.w\n\n\
               fn t.main() -> Result<(), std.io.Error> uses [alloc] panics never\n    let mut open = 1u32\n    let r: Result<std.vec.Vec<u8>, ()> = Ok(std.vec.Vec.new())\n    loop {\n        match r {\n            Ok(bytes) => if t.w(&mut open, bytes.as_slice(), bytes.as_slice()).is_err() && open > 100000000u32 {\n                break\n            }\n            Err(e) => break\n        }\n    }\n    Ok(())\nend t.main\n";
    let src = src.replace(" && open > 100000000u32", "");
    let src = src.replace("t.w(&mut open, bytes.as_slice(), bytes.as_slice())", "t.w(&mut open, bytes.as_slice().get_something_long_here(1usize), bytes.as_slice().other_long_thing(2usize))");
    let t = Tmp::new_raw("fold_arm", &src);
    run(&["fmt"], &t.0);
    let after = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(after.lines().all(|l| l.chars().count() <= 100), "{}", after);
    assert!(after.contains("Ok(bytes) => if t.w(\n"), "{}", after);
    assert_eq!(run(&["fmt", "--check"], &t.0).status.code(), Some(0), "{}", after);
}

#[test]
fn fmt_hoists_leading_call_arguments_in_order() {
    let src = "fn t.add4(a: u64, b: u64, c: u64, d: u64) -> u64 uses [] panics never\n    let v2 = core.num.Wrapping.new(a)\n    (v2 + core.num.Wrapping.new(b) + core.num.Wrapping.new(c) + core.num.Wrapping.new(d)).get()\nend t.add4\n\nfn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics never\n    let base = 1_000_000_000_000u64\n    let v7 = core.num.Wrapping.new(base)\n    let w7 = (v7 + core.num.Wrapping.new(2_000_000_000_000u64)).get()\n    let v10 = core.num.Wrapping.new(base)\n    let w10 = (v10 * core.num.Wrapping.new(3u64)).get()\n    let v12 = core.num.Wrapping.new(base)\n    let w12 = (v12 - core.num.Wrapping.new(4_000_000_000_000u64)).get()\n    let total = t.add4(w7, w10, w12, 4u64)\n    let mut line = std.string.String.new()\n    core.mem.drop(line.push_u64(total))\n    std.io.print_line(line.as_str())\nend t.main\n";
    let t = Tmp::new_raw("hoist_call", src);
    run(&["fmt"], &t.0);
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    let (a, b, c) = (fixed.find("let base_wrapping_add = ").unwrap(), fixed.find("let base_wrapping_mul = ").unwrap(), fixed.find("let base_wrapping_sub = ").unwrap());
    assert!(a < b && b < c && fixed.contains("t.add4(base_wrapping_add, base_wrapping_mul, base_wrapping_sub, 4u64)"), "{}", fixed);
    assert_eq!(run(&["fmt", "--check"], &t.0).status.code(), Some(0));
    let o = run(&["run"], &t.0);
    assert_eq!(text(&o.stdout).trim(), "3000000000004", "{}{}", text(&o.stdout), text(&o.stderr));
}

#[test]
fn fmt_hoists_struct_fields_array_elements_and_match_scrutinee() {
    let src = "type t.P\n    first: u64\n    second: u64\n    third: u64\nend t.P\n\nfn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never\n    let big = 1_000_000_000_000u64\n    let p = t.P {\n        first: (core.num.Wrapping.new(big) + core.num.Wrapping.new(2_000_000_000_000u64)).get()\n        second: (core.num.Wrapping.new(big) * core.num.Wrapping.new(3_000_000_007u64)).get()\n        third: (core.num.Wrapping.new(big) - core.num.Wrapping.new(1u64)).get()\n    }\n    let v14 = core.num.Wrapping.new(big)\n    let w14 = (v14 + core.num.Wrapping.new(2_000_000_000_000u64)).get()\n    let v16 = core.num.Wrapping.new(big)\n    let w16 = (v16 * core.num.Wrapping.new(3_000_000_007u64)).get()\n    let v18 = core.num.Wrapping.new(big)\n    let w18 = (v18 - core.num.Wrapping.new(1u64)).get()\n    let arr = [w14, w16, w18, (core.num.Wrapping.new(big) - core.num.Wrapping.new(9u64)).get()]\n    let v15 = core.num.Wrapping.new(big)\n    let v15a = v15 + core.num.Wrapping.new(p.first)\n    let v15b = v15a + core.num.Wrapping.new(p.second)\n    let w15 = (v15b + core.num.Wrapping.new(p.third)).get()\n    let got_value_of_the_match = match t.mk(w15) {\n        Some(v) => v\n        None => 0u64\n    }\n    core.mem.drop(got_value_of_the_match)\n    core.mem.drop(arr)\n    Ok(())\nend t.main\n\nfn t.mk(a: u64) -> Option<u64> uses [] panics never\n    Some(a)\nend t.mk\n";
    let t = Tmp::new_raw("hoist_shapes", src);
    let o = run(&["fmt"], &t.0);
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.lines().all(|l| l.chars().count() <= 100), "{}\n{}", fixed, text(&o.stdout));
    assert!(fixed.contains("let p = t.P {\n        first: ") && fixed.contains("let t_mk = ") && fixed.contains("match t_mk {"), "{}", fixed);
    assert_eq!(run(&["fmt", "--check"], &t.0).status.code(), Some(0), "{}", fixed);
}

#[test]
fn fmt_fixes_what_it_can_and_keeps_e0055_for_the_rest() {
    let src = "fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never\n    let c = 7u32\n    let ok = c < 1u32 || c > 2048u32 || c == 5u32 || c == 6u32 || c == 9u32 || c == 10u32 || c == 11u32 || c == 12u32\n    let r = (c + c * 7777777u32 + c * 88888888u32 + c) * 3u32 + 100000000000u32 + 100000000000u32 + 100000000000u32 + 100000000000u32\n    core.mem.drop(ok)\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("hoist_partial", src);
    let o = run(&["fmt"], &t.0);
    let out = text(&o.stdout);
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains("let ok_a = "), "the fixable line is fixed:\n{}", fixed);
    assert!(out.contains("E0055") && out.contains("bind `"), "{}", out);
    assert_eq!(o.status.code(), Some(1));
}

#[test]
fn fix_surface_one_line_match_arms_each_on_own_line() {
    let src = "fn t.pick(x: Option<i32>) -> i32 uses [] panics never\n    let v = match x { Some(v) => v, None => 0i32 }\n    v\nend t.pick\n";
    surface_round("sf_match1", src, "E0002", "        Some(v) => v\n        None => 0i32\n");
}

#[test]
fn fix_surface_fn_without_return_type_gets_unit() {
    let src = "fn t.a(x: u8) uses [] panics never\n    1u8\nend t.a\n";
    surface_round("sf_unit", src, "E0002", "-> () uses [] panics never");
}

#[test]
fn fix_surface_arm_deref_assignment_opens_a_block() {
    let src = "fn t.set(flag: &mut bool) -> () uses [] panics never\n    match Some(flag) {\n        Some(f) => *f = true\n        None => {}\n    }\nend t.set\n";
    surface_round("sf_deref_arm", src, "E0002", "*f = true\n");
}

#[test]
fn ksn_fix_unused_let_mut_with_later_assignment_is_left_alone() {
    let src = "fn t.main() -> () uses [] panics never\n    let mut o = Some(1u64)\n    o = None\n    o = Some(2u64)\nend t.main\n";
    let t = Tmp::new("fix_unused_assigned", src);
    let _ = run(&["fix"], &t.0);
    let o = run(&["check"], &t.0);
    assert!(!text(&o.stderr).contains("panicked"), "{}", text(&o.stderr));
    assert!(!text(&o.stdout).contains("E1101") && !text(&o.stderr).contains("E1101"), "{}{}", text(&o.stdout), text(&o.stderr));
}

#[test]
fn ksn_fix_writes_bare_std_type_names_with_full_paths() {
    let src = "fn t.main() -> () uses [alloc] panics never\n    let mut v: Vec<u32> = Vec.new()\n    let s = String.new()\n    core.mem.drop(v.len() + s.len())\nend t.main\n";
    let t = Tmp::new("fix_bare_std", src);
    let o = run(&["fix"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains("std.vec.Vec<u32>") && fixed.contains("std.string.String.new()"), "{}", fixed);
    let c = run(&["check"], &t.0);
    assert!(!text(&c.stdout).contains("E0052") && !text(&c.stderr).contains("E0052"), "{}{}", text(&c.stdout), text(&c.stderr));
}

#[test]
fn ksn_fix_splits_a_one_line_closure_body() {
    let src = "fn t.main() -> () uses [alloc] panics never\n    let mut v = std.vec.Vec.new()\n    v.push(1u32)\n    v.sort_by(fn(a: &u32, b: &u32) -> core.cmp.Ordering capture [] { b.cmp(a) })\nend t.main\n";
    let t = Tmp::new("fix_closure_inline", src);
    let o = run(&["fix"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let c = run(&["check"], &t.0);
    let all = format!("{}{}", text(&c.stdout), text(&c.stderr));
    assert!(!all.contains("E0056") && !all.contains("E0052"), "{}", all);
}

/// D6 / E2056 の型の部分: 手書きの `Drop` を持つ型。
const D6_TYPES: &str = "type t.D pub\n    n: u32\nend t.D\n\nimpl core.ops.Drop for t.D\nfn t.D.drop(self: &mut t.D) -> () uses [] panics never impls core.ops.Drop\n    ()\nend t.D.drop\n\n";

/// D6 (E2056): `if let` の腕の `Some(_d)` (破棄の見える所有物) は `ksn fix` が `Some(_)` (束縛せず動かさない) に直す。
#[test]
fn oneway_underscore_name_of_drop_value_in_if_let_becomes_wildcard() {
    let src = format!("{D6_TYPES}fn t.main() -> () uses [] panics never\n    let o = Some(t.D {{\n        n: 1u32\n    }})\n    if let Some(_d) = o {{\n        ()\n    }}\nend t.main\n");
    oneway_round_trip("oneway_underscore_drop_if_let", &src, "E2056", "if let Some(_) = o {");
}

/// D6 (E2056): `let`・関数と閉包の引数・ロックのガードの `_名前` は、直すと破棄の時が変わるので直さず誤りにする。
/// 基本型・参照越しの束縛の `_名前` は対象外。使う名前にして `core.mem.drop` で落とせば通る。
#[test]
fn underscore_name_of_drop_value_or_guard_is_rejected_and_named_form_passes() {
    let bad = format!(
        "static t.M: std.sync.Mutex<u32> = std.sync.Mutex.new(0u32)\n\n{D6_TYPES}\
fn t.take(_d: t.D) -> () uses [] panics never\n    ()\nend t.take\n\n\
fn t.main() -> () uses [state] panics never\n    let _g = t.M.lock()\n    let _z = t.D {{\n        n: 3u32\n    }}\n    let f = fn(_c: t.D) -> () capture [] {{\n        ()\n    }}\n    f(t.D {{\n        n: 7u32\n    }})\n    t.take(t.D {{\n        n: 4u32\n    }})\n    let n = Some(5u32)\n    if let Some(_k) = n {{\n        ()\n    }}\nend t.main\n"
    );
    let t = Tmp::new_raw("underscore_drop_bad", &bad);
    let o = run(&["check", "--json"], &t.0);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{out}");
    let mut names: Vec<&str> = out.lines().filter(|l| l.contains("\"E2056\"")).filter_map(|l| l.split("binds and moves").next()?.rsplit('`').nth(1)).collect();
    names.sort();
    assert_eq!(names, ["_c", "_d", "_g", "_z"], "{out}");
    // 直さない形は `ksn fix` が触らない。
    run(&["fix"], &t.0);
    assert!(fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap().contains("let _g = t.M.lock()"));
    let good = format!(
        "static t.M: std.sync.Mutex<u32> = std.sync.Mutex.new(0u32)\n\n{D6_TYPES}\
fn t.take(d: t.D) -> () uses [] panics never\n    core.mem.drop(d)\nend t.take\n\n\
fn t.main() -> () uses [state] panics never\n    let g = t.M.lock()\n    t.take(t.D {{\n        n: 4u32\n    }})\n    core.mem.drop(g)\nend t.main\n"
    );
    let t = Tmp::new_raw("underscore_drop_good", &good);
    run(&["fmt"], &t.0);
    let o = run(&["check", "--json"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stdout));
}

/// D6 (E2056) の対象の広さ: 総称の関数の腕の `Some(_d)` (T は単相化で Drop を持ちうる) と、標準の入れ物 (`HashMap`) に
/// Drop の値を持つ型の腕は拒む。総称の引数 `_f: F` (腕ではない) と、型引数に u32 を入れた利用者の総称型 (`t.G<u32>`) は拒まない。
/// let の入れ子 (`let (_a, b) = ..`) は `ksn fix` が直さない (直すと値が元の持ち主に残り、破棄の時が変わる)。
#[test]
fn underscore_name_reaches_generic_arms_and_std_containers_but_not_generic_params() {
    let bad = format!(
        "{D6_TYPES}\
fn t.gi[T](o: Option<T>) -> () uses [] panics never\n    if let Some(_d) = o {{\n        ()\n    }}\nend t.gi\n\n\
fn t.hm(o: Option<std.collections.HashMap<u32, t.D>>) -> () uses [] panics never\n    if let Some(_m) = o {{\n        ()\n    }}\nend t.hm\n\n\
fn t.main() -> () uses [] panics never\n    let (_a, b) = (t.D {{\n        n: 1u32\n    }}, 2u32)\n    core.mem.drop(b)\nend t.main\n"
    );
    let t = Tmp::new_raw("underscore_drop_wide", &bad);
    let o = run(&["check", "--json"], &t.0);
    let out = text(&o.stdout);
    let mut names: Vec<&str> = out.lines().filter(|l| l.contains("\"E2056\"")).filter_map(|l| l.split("binds and moves").next()?.rsplit('`').nth(1)).collect();
    names.sort();
    assert_eq!(names, ["_a", "_d", "_m"], "{out}");
    run(&["fix"], &t.0);
    assert!(fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap().contains("let (_a, b) = "));
    let good = "type t.G[T] pub\n    v: T\nend t.G\n\n\
fn t.take[F](_f: F) -> () uses [] panics never\n    ()\nend t.take\n\n\
fn t.main() -> () uses [] panics never\n    let o = Some(t.G {\n        v: 5u32\n    })\n    if let Some(_g) = o {\n        ()\n    }\n    t.take(3u32)\nend t.main\n";
    let t = Tmp::new_raw("underscore_drop_wide_good", good);
    run(&["fmt"], &t.0);
    let o = run(&["check", "--json"], &t.0);
    assert!(!text(&o.stdout).contains("E2056"), "{}", text(&o.stdout));
}

// ---- 段 1b の B2-1: 文字列・文字・寿命のある行も、リテラルの中身を伏せて字句の規則を当てる。

const B2_ON: [(&str, &str); 1] = [("KSN_CHECK_CACHE", "0")];

/// fmt が書き換えて `want` を含み、2 回目の fmt は何も変えない。`program` なら check も見る: fmt の前は E0020、後は通る。
fn b2_case(name: &str, src: &str, want: &str, program: bool) {
    let t = Tmp::new_raw(name, src);
    let f = t.0.join("src/t.ksn");
    if program {
        let o = run_with_env(&["check", "--json"], &t.0, &B2_ON);
        assert!(text(&o.stdout).contains("\"code\": \"E0020\""), "b2 の check は E0020: {}", text(&o.stdout));
    }
    let o = run_with_env(&["fmt"], &t.0, &B2_ON);
    let got = fs::read_to_string(&f).unwrap();
    assert_eq!(o.status.code(), Some(0), "{}{}{}", got, text(&o.stdout), text(&o.stderr));
    assert!(got.contains(want), "{}", got);
    let again = run_with_env(&["fmt", "--check"], &t.0, &B2_ON);
    assert_eq!(again.status.code(), Some(0), "2 回目は変わらない: {}{}", got, text(&again.stdout));
    if program {
        let o = run_with_env(&["check", "--json"], &t.0, &B2_ON);
        assert_eq!(o.status.code(), Some(0), "fmt の後の b2 の check: {}", text(&o.stdout));
    }
}

/// fmt はファイルを変えない。
fn b2_keeps(name: &str, src: &str) {
    let t = Tmp::new_raw(name, src);
    run_with_env(&["fmt"], &t.0, &B2_ON);
    assert_eq!(fs::read_to_string(t.0.join("src/t.ksn")).unwrap(), src);
}

#[test]
fn b2_bool_if_with_a_string() {
    b2_case(
        "b2_bool_if_str",
        "fn t.is_admin(name: &str) -> bool uses [] panics never\n    if name == \"admin\" { true } else { false }\nend t.is_admin\n\n\
         fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.is_admin(\"bob\"))\n    Ok(())\nend t.main\n",
        "\n    name == \"admin\"\n",
        true,
    );
}

/// 比較の右辺の `if C { true } else { false }` は外さない (`done == a || x` は `(done == a) || x` と読まれ、意味が変わる)。
#[test]
fn b2_bool_if_on_the_right_of_a_comparison_is_kept() {
    b2_keeps(
        "b2_bool_if_cmp",
        "fn t.f(done: bool, a: bool, name: &str) -> bool uses [] panics never\n    done == if a || name == \"k\" { true } else { false }\nend t.f\n",
    );
}

#[test]
fn b2_unused_arm_binding_with_a_string() {
    b2_case(
        "b2_arm_str",
        "fn t.get(x: u32) -> Result<u32, u32> uses [] panics never\n    if x > 1u32 {\n        Err(x)\n    } else {\n        Ok(x)\n    }\nend t.get\n\n\
         fn t.main() -> Result<(), std.io.Error> uses [] panics may\n    let v = match t.get(1u32) {\n        Ok(v) => v\n        Err(_e) => core.panic.panic(\"x\")\n    }\n    core.mem.drop(v)\n    Ok(())\nend t.main\n",
        "        Err(_) => core.panic.panic(\"x\")\n",
        true,
    );
}

#[test]
fn b2_let_tail_with_a_string() {
    b2_case(
        "b2_let_tail_str",
        "fn t.greet() -> &'static str uses [] panics never\n    let g = \"hi\"\n    g\nend t.greet\n\n\
         fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.greet())\n    Ok(())\nend t.main\n",
        "panics never\n    \"hi\"\nend t.greet\n",
        true,
    );
}

#[test]
fn b2_bool_if_with_a_char() {
    // 文字のリテラル (`'`) のある行も見送らない。寿命の `'a` は伏せずに残すが、本体の行に寿命を書く形は
    // 検査が E3021 (省略できる寿命) で拒むことが多いので、ここでは文字のリテラルで確かめる。
    b2_case(
        "b2_bool_if_char",
        "fn t.is_a(c: char) -> bool uses [] panics never\n    if c == 'a' { true } else { false }\nend t.is_a\n\n\
         fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.is_a('b'))\n    Ok(())\nend t.main\n",
        "\n    c == 'a'\n",
        true,
    );
}

#[test]
fn b2_sorts_uses_on_an_extern_with_link() {
    b2_case(
        "b2_extern_uses",
        "extern t.each(f: fn(i32) -> () uses [io.fs, io.console.out] panics may) -> () uses [] panics never link \"c:each\"\n",
        "uses [io.console.out, io.fs]",
        false,
    );
}

#[test]
fn b2_does_not_rewrite_inside_literals_or_names_used_in_a_guard() {
    b2_keeps(
        "b2_keep_lits",
        "fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may\n    std.io.print_line(\"if c { true } else { false } *&x\")?\n    Ok(())\nend t.main\n",
    );
    b2_keeps(
        "b2_keep_guard",
        "fn t.big(n: u32) -> bool uses [] panics never\n    n > 3u32\nend t.big\n\n\
         fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may\n    let r = match core.option.Option.Some(5u32) {\n        Some(_n) if t.big(_n) => \"big\"\n        _ => \"small\"\n    }\n    std.io.print_line(r)?\n    Ok(())\nend t.main\n",
    );
}

// ---- 段 1b の B2-2: 書き換えると 100 文字を超える行は、縮められるなら書き換えて畳み、縮められないときだけ見送って W0020。

/// 腕の 1 文のブロックを 1 行の腕にすると 104 文字になるが、引数 1 つ 1 行に畳める。
const B2_FOLDABLE: &str = r#"fn t.add(a: u64, b: u64) -> u64 uses [] panics never
    (core.num.Wrapping.new(a) + core.num.Wrapping.new(b)).get()
end t.add

fn t.add4(a: u64, b: u64, c: u64, d: u64, e: u64) -> u64 uses [] panics never
    t.add(t.add(t.add(a, b), t.add(c, d)), e)
end t.add4

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    let aaaa = 1u64
    let total = match aaaa {
        0u64 => t.add4(
            t.add(aaaa, aaaa),
            t.add(aaaa, aaaa),
            t.add(aaaa, aaaa),
            t.add(aaaa, 1u64),
            2u64,
        )
        _ => 0u64
    }
    core.mem.drop(total)
    Ok(())
end t.main
"#;

/// 腕の 1 文のブロックを 1 行の腕にすると、閉包の頭 (`{` で終わる) の行が 101 文字になる。閉包が最後の引数の呼び出しは
/// 引数を 1 行に 1 つずつ改行する形 (規則 C9) に折れるので、畳める。
const B2_CLOSURE_HEAD: &str = r#"
fn t.apply(x: u64, f: fn(u64) -> u64 uses [] panics never) -> u64 uses [] panics never
    f(x)
end t.apply

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    let value_with_a_rather_long_name_for_the_test_xy = 1u64
    let total = match value_with_a_rather_long_name_for_the_test_xy {
        0u64 => {
            t.apply(value_with_a_rather_long_name_for_the_test_xy, fn(x: u64) -> u64 capture [] {
                x
            })
        }
        _ => 0u64
    }
    core.mem.drop(total)
    Ok(())
end t.main
"#;

#[test]
fn b2_rewrite_over_100_columns_is_folded() {
    let src = B2_FOLDABLE.trim_start();
    let t = Tmp::new_raw("b2_fold_ok", src);
    let o = run_with_env(&["check", "--json"], &t.0, &B2_ON);
    assert!(text(&o.stdout).contains("\"code\": \"E0020\""), "{}", text(&o.stdout));
    assert_eq!(run_with_env(&["fmt"], &t.0, &B2_ON).status.code(), Some(0));
    let got = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(got.lines().all(|l| l.chars().count() <= 100), "{}", got);
    assert!(got.contains("        0u64 => t.add4(\n"), "{}", got);
    let o = run_with_env(&["check", "--json"], &t.0, &B2_ON);
    assert_eq!(o.status.code(), Some(0), "{}{}", got, text(&o.stdout));
    assert!(!text(&o.stdout).contains("W0020"), "{}", text(&o.stdout));
}

#[test]
fn b2_closure_head_over_100_columns_is_folded() {
    let src = B2_CLOSURE_HEAD.trim_start();
    let t = Tmp::new_raw("b2_fold_closure", src);
    assert_eq!(run_with_env(&["fmt"], &t.0, &B2_ON).status.code(), Some(0));
    let got = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(got.lines().all(|l| l.chars().count() <= 100), "{}", got);
    assert!(got.contains("        0u64 => t.apply(\n            value_with_a_rather_long_name_for_the_test_xy,\n            fn(x: u64) -> u64 capture [] {\n"), "{}", got);
    let o = run_with_env(&["check", "--json"], &t.0, &B2_ON);
    assert!(!text(&o.stdout).contains("W0020") && !text(&o.stdout).contains("E0020"), "{}", text(&o.stdout));
    // 2 回目の fmt は何も変えない。
    run_with_env(&["fmt"], &t.0, &B2_ON);
    assert_eq!(fs::read_to_string(t.0.join("src/t.ksn")).unwrap(), got);
}

/// 唯一の引数の閉包を 1 つずつ改行した形を頭を呼び出しの行に置く形にし、他の引数もある呼び出しは 1 行に 1 引数にする (規則 C9)。
#[test]
fn closure_last_argument_has_one_canonical_form() {
    let src = r#"
fn t.apply(x: u64, f: fn(u64) -> u64 uses [] panics never) -> u64 uses [] panics never
    f(x)
end t.apply

fn t.run(f: fn(u64) -> u64 uses [] panics never) -> u64 uses [] panics never
    f(1u64)
end t.run

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    let a = t.run(
        fn(x: u64) -> u64 capture [] {
            x
        },
    )
    let b = t.apply(2u64, fn(x: u64) -> u64 capture [] {
        x
    })
    core.mem.drop(a)
    core.mem.drop(b)
    Ok(())
end t.main
"#
    .trim_start();
    let want = "    let a = t.run(fn(x: u64) -> u64 capture [] {\n        x\n    })\n    let b = t.apply(\n        2u64,\n        fn(x: u64) -> u64 capture [] {\n            x\n        },\n    )\n";
    let t = Tmp::new_raw("closure_canon", src);
    let o = run_with_env(&["check", "--json"], &t.0, &B2_ON);
    assert!(text(&o.stdout).contains("E0020"), "{}", text(&o.stdout));
    assert_eq!(run_with_env(&["fmt"], &t.0, &B2_ON).status.code(), Some(0));
    let got = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(got.contains(want), "{}", got);
    let o = run_with_env(&["check", "--json"], &t.0, &B2_ON);
    assert!(!text(&o.stdout).contains("E0020"), "{}", text(&o.stdout));
    run_with_env(&["fmt"], &t.0, &B2_ON);
    assert_eq!(fs::read_to_string(t.0.join("src/t.ksn")).unwrap(), got);
}

/// 腕の 1 文のブロックを 1 行の腕にすると 100 文字を超え、縮められない (`+` の連なり) ときは、元のブロックの形が正規形
/// (書き換えの見送りではなく規則。W0020 も E0020 も出さない)。
#[test]
fn b2_one_statement_arm_block_stays_when_the_one_line_form_is_too_long() {
    let src = r#"
fn t.main() -> Result<(), std.io.Error> uses [] panics never
    let aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa = 1u64
    let total = match aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa {
        0u64 => {
            aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa + aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa + 1u64 + 1u64 + 1u64
        }
        _ => 0u64
    }
    core.mem.drop(total)
    Ok(())
end t.main
"#
    .trim_start();
    let t = Tmp::new_raw("b2_arm_block_stays", src);
    let o = run_with_env(&["check", "--json"], &t.0, &B2_ON);
    let out = text(&o.stdout);
    assert!(!out.contains("W0020") && !out.contains("E0020"), "{}", out);
    run_with_env(&["fmt"], &t.0, &B2_ON);
    assert_eq!(fs::read_to_string(t.0.join("src/t.ksn")).unwrap(), src, "ブロックの形のまま");
}

/// 1 文のブロックの腕を畳んだ形 (`Some(b) => f(` の後の行で `b` を使う) を、check の未使用の束縛の判定 (lint) が
/// 腕の本体として読む。前は `{` で終わる腕しか後の行を見ず、fmt の出力が E1020 になっていた (apps/wiki の router)。
#[cfg(feature = "test-hooks")]
#[test]
fn b2_folded_arm_body_counts_as_a_use_of_the_binding() {
    std::env::set_var("KSN_ALLOW_B4", "1"); // 標準ライブラリに残したコンビネータ・アダプタの試験 (利用者のコードでは E2076・E2077)
    let src = "fn t.f(bytes: &[u8]) -> Result<std.string.String, alloc.alloc.AllocError> uses [alloc] panics never\n    let mut rest_with_a_long_long_name = std.string.String.new()\n    let mut i = core.num.Saturating.new(0usize)\n    while i.get() < bytes.len() {\n        match bytes.get(i.get()) {\n            Some(b) => core.mem.drop(\n                rest_with_a_long_long_name.push(char.try_from_u32(u32.from_u8(*b)).unwrap_or('?'))?,\n            )\n            None => core.mem.drop(0u8)\n        }\n        i = i + core.num.Saturating.new(1usize)\n    }\n    Ok(rest_with_a_long_long_name)\nend t.f\n\nfn t.main() -> Result<(), std.io.Error> uses [alloc] panics never\n    core.mem.drop(t.f(\"ab\".as_bytes()))\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("b2_fold_arm_use", src);
    assert_eq!(run_with_env(&["fmt"], &t.0, &B2_ON).status.code(), Some(0));
    let got = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(got.contains("            Some(b) => core.mem.drop(\n"), "{}", got);
    let o = run_with_env(&["check", "--json"], &t.0, &B2_ON);
    assert_eq!(o.status.code(), Some(0), "{}{}", got, text(&o.stdout));
}

/// 段 1b の C2b: `ksn fix` は E4001・E4002 の直し (効果と panics を広げる) を当てず、ヘッダを変えない。
/// 広げるのは明示の `ksn fix --weaken` だけ。診断の案内も `--weaken` を示す。
#[test]
fn noweaken_fix_does_not_widen_effects_without_the_weaken_flag() {
    let e4001 = "fn t.callee() -> u8 uses [io.console.out] panics never\n    core.mem.drop(std.io.print_line(\"x\"))\n    1u8\nend t.callee\n\n\
                 fn t.caller() -> u8 uses [] panics never\n    core.mem.drop(t.callee())\n    1u8\nend t.caller\n\n\
                 fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never\n    core.mem.drop(t.caller())\n    Ok(())\nend t.main\n";
    let e4002 = "fn t.callee() -> u8 uses [] panics may\n    core.panic.panic(\"x\")\nend t.callee\n\n\
                 fn t.caller() -> u8 uses [] panics never\n    core.mem.drop(t.callee())\n    1u8\nend t.caller\n\n\
                 fn t.main() -> Result<(), std.io.Error> uses [] panics may\n    core.mem.drop(t.caller())\n    Ok(())\nend t.main\n";
    let env = [("KSN_CHECK_CACHE", "0")];
    for (name, src, code, want, main) in [
        ("noweaken_e4001", e4001, "E4001", "fn t.caller() -> u8 uses [io.console.out] panics never", "uses [io.console.out] panics never"),
        ("noweaken_e4002", e4002, "E4002", "fn t.caller() -> u8 uses [] panics may", "uses [] panics may"),
    ] {
        let t = Tmp::new_raw(name, src);
        let o = run_with_env(&["fix"], &t.0, &env);
        // 呼び出し元のヘッダは広げない。足りない宣言から求めた E4025 で、正しく宣言した main を狭めもしない
        // (広げる直しが残る間は E4025 を当てない。直す前は main を `uses []`・`panics never` に書き換えていた)。
        let now = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
        assert!(now.contains("fn t.caller() -> u8 uses [] panics never") && !now.contains(want), "{}: ヘッダを広げた: {}\n{}", name, text(&o.stdout), now);
        let main_head = format!("fn t.main() -> Result<(), std.io.Error> {}", main);
        assert!(now.contains(&main_head), "{}: main を狭めた: {}", name, now);
        let c = text(&run_with_env(&["check", "--json"], &t.0, &env).stdout);
        let line = c.lines().find(|l| l.contains(&format!("\"code\": \"{}\"", code))).unwrap_or_else(|| panic!("{}: {} が残らない: {}", name, code, c));
        assert!(line.contains("ksn fix --weaken"), "{}: {}", name, line);
        assert_eq!(run_with_env(&["fix", "--weaken"], &t.0, &env).status.code(), Some(0));
        let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
        assert!(fixed.contains(want) && fixed.contains(&main_head), "{}: {}", name, fixed);
        assert_eq!(run_with_env(&["check"], &t.0, &env).status.code(), Some(0), "{}", name);
    }
}

/// EF9 (A8): `Fn*` 境界の効果実引数の省略を、`ksn fix` が明示の `EF`・`PF` に書き出す。段 2a の EF4 で省略形は既定で E4036 に
/// なった (前は受け付けて影の D2A の行で数えるだけ)。書き出した形は check を通り、KIR は手で明示の形に書いたものと同じ。
/// 再帰の `stack` の判定 (E4010・E4011) は `Fn*` 境界の `PF` を読み替えた `P$F` と同じに `never` と数えるので、再帰する省略形も
/// 書き出し、E4010 は書き出した後も残る (前は判定が変わるので書き出さなかった)。
#[test]
fn ksn_fix_writes_out_elided_fn_bound_effects_and_keeps_the_kir() {
    let body = "    f(x)\nend t.ap\n\nfn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never\n    let k = t.ap(\n        fn(n: u32) -> u32 capture [] {\n            core.mem.drop(std.io.print_line(\"x\"))\n            (core.num.Wrapping.new(n) + core.num.Wrapping.new(1u32)).get()\n        },\n        2u32,\n    )\n    core.mem.drop(k)\n    Ok(())\nend t.main\n";
    let explicit = "fn t.ap[F: core.ops.Fn<(u32,), u32, EF, PF>, EF: uses, PF: panics](f: F, x: u32) -> u32 uses [EF] panics PF\n";
    let src = format!("fn t.ap[F: core.ops.Fn<(u32,), u32>](f: F, x: u32) -> u32 uses [] panics never\n{}", body);
    let t = Tmp::new_raw("ef9_elided", &src);
    let env = [("KSN_CHECK_CACHE", "0")];
    assert_eq!(run_with_env(&["fmt"], &t.0, &env).status.code(), Some(0));
    let kir = |t: &Tmp| {
        let o = run_with_env(&["check"], &t.0, &[("KSN_CHECK_CACHE", "0"), ("KSN_DUMP_KIR", "1")]);
        assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
        text(&o.stderr)
    };
    let o = run_with_env(&["check"], &t.0, &env);
    assert!(o.status.code() != Some(0) && text(&o.stdout).contains("E4036"), "{}", text(&o.stdout));
    assert_eq!(run_with_env(&["fix"], &t.0, &env).status.code(), Some(0));
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains(explicit), "{}", fixed);
    let hand = Tmp::new_raw("ef9_explicit", &format!("{}{}", explicit, body));
    assert_eq!(run_with_env(&["fmt"], &hand.0, &env).status.code(), Some(0));
    assert_eq!(kir(&t), kir(&hand), "fix の後の KIR は手で書いた明示の形と同じ");
    let rec = "fn t.apply_r[F: core.ops.Fn<(u64,), u64>](f: F, x: u64, n: u32) -> u64 uses [] panics never\n    if n == 0u32 {\n        return x\n    }\n    let y = f(x)\n    t.apply_r(f, y, (core.num.Wrapping.new(n) - core.num.Wrapping.new(1u32)).get())\nend t.apply_r\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics may\n    let inc = fn(v: u64) -> u64 capture [] {\n        (core.num.Wrapping.new(v) + core.num.Wrapping.new(1u64)).get()\n    }\n    core.check.eq(t.apply_r(inc, 2u64, 3u32), 5u64)\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("ef9_elided_rec", rec);
    run_with_env(&["fix"], &t.0, &env);
    let now = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(now.contains("fn t.apply_r[F: core.ops.Fn<(u64,), u64, EF, PF>, EF: uses, PF: panics](f: F, x: u64, n: u32) -> u64 uses [EF] panics PF\n"), "{}", now);
    let c = text(&run_with_env(&["check"], &t.0, &env).stdout);
    assert!(c.contains("E4010") && !c.contains("E4036"), "{}", c);
}

/// EF9 (A8・決定 40) と EF9b: 欄に効果実引数を省いた `dyn` を持つ型 (改修計画 A8 の `app.Router` の形) を、`ksn fix` が効果変数
/// `E`・`P` で総称にし、型の定義・impl 行・その型のメソッドの署名まで展開して check を通す。使う側は型に効果実引数を書き
/// (`&t.Router<[io.console.out], may>`)、検査器は受け手の型の効果実引数からメソッドの `E`・`P` を当てはめる。
#[test]
fn ksn_fix_expands_dyn_fields_into_effect_generic_types() {
    let src = "trait t.Handler[E: uses, P: panics]\n    fn handle(self: &Self, x: u32) -> u32 uses [E] panics P\nend t.Handler\n\n\
               type t.Router\n    handlers: std.vec.Vec<std.boxed.Box<dyn t.Handler + 'static>>\nend t.Router\n\n\
               trait t.Named\n    fn id(self: &Self) -> u32 uses [] panics never\nend t.Named\n\n\
               impl t.Named for t.Router\nfn t.Router.id(self: &t.Router) -> u32 uses [] panics never impls t.Named\n    7u32\nend t.Router.id\n\n\
               fn t.Router.new() -> t.Router uses [] panics never\n    t.Router {\n        handlers: std.vec.Vec.new()\n    }\nend t.Router.new\n\n\
               fn t.Router.add(self: &mut t.Router, h: std.boxed.Box<dyn t.Handler + 'static>) -> () uses [alloc] panics never\n    core.mem.drop(self.handlers.push(h))\nend t.Router.add\n\n\
               fn t.Router.run(self: &t.Router, x: u32) -> u32 uses [] panics never\n    let mut s = 0u32\n    for h in self.handlers.iter() {\n        s = h.handle(x)\n    }\n    s\nend t.Router.run\n\n\
               fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    Ok(())\nend t.main\n";
    let t = Tmp::new_raw("ef9_dyn_field", src);
    let env = [("KSN_CHECK_CACHE", "0")];
    assert_eq!(run_with_env(&["fmt"], &t.0, &env).status.code(), Some(0));
    // 展開の前は欄の dyn の `E` が呼び出しで宣言されていない (E4001)。
    assert!(text(&run_with_env(&["check"], &t.0, &env).stdout).contains("E4001"));
    let o = run_with_env(&["fix"], &t.0, &env);
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert_eq!(o.status.code(), Some(0), "{}{}\n{}", text(&o.stdout), text(&o.stderr), fixed);
    for want in [
        "type t.Router[E: uses, P: panics]\n    handlers: std.vec.Vec<std.boxed.Box<dyn t.Handler<E, P> + 'static>>\n",
        "impl[E: uses, P: panics] t.Named for t.Router<E, P>\nfn t.Router.id[E: uses, P: panics](self: &t.Router<E, P>) -> u32 uses [] panics never impls t.Named\n",
        "fn t.Router.new[E: uses, P: panics]() -> t.Router<E, P> uses [] panics never\n",
        "fn t.Router.add[E: uses, P: panics](self: &mut t.Router<E, P>, h: std.boxed.Box<dyn t.Handler<E, P> + 'static>) -> () uses [alloc, E] panics P\n",
        "fn t.Router.run[E: uses, P: panics](self: &t.Router<E, P>, x: u32) -> u32 uses [E] panics P\n",
    ] {
        assert!(fixed.contains(want), "{}\n---\n{}", want, fixed);
    }
    // 使う側: 受け手の型の効果実引数で `run` の `E`・`P` が決まる (`P` を宣言しない呼び出し元でも E4002 にならない)。
    let user = "\nfn t.go(r: &t.Router<[io.console.out], may>) -> u32 uses [io.console.out] panics may\n    r.run(1u32)\nend t.go\n";
    fs::write(t.0.join("src/t.ksn"), format!("{}{}", fixed, user)).unwrap();
    assert_eq!(run_with_env(&["fmt"], &t.0, &env).status.code(), Some(0));
    let o = run_with_env(&["check"], &t.0, &env);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stdout));
    // 宣言が狭い呼び出し元は、当てはめた効果で E4001 / E4002 になる。
    let narrow = fs::read_to_string(t.0.join("src/t.ksn")).unwrap().replace("-> u32 uses [io.console.out] panics may\n    r.run", "-> u32 uses [] panics never\n    r.run");
    fs::write(t.0.join("src/t.ksn"), narrow).unwrap();
    let c = text(&run_with_env(&["check"], &t.0, &env).stdout);
    assert!(c.contains("E4001") && c.contains("io.console"), "{}", c);
    // 総称の型 (`impl[T]` と実引数の数を書き直せない) と、メソッドが既に `E` という総称を持つ型 (名前が衝突する) は展開しない。
    for (name, extra) in [
        ("ef9_dyn_field_generic", src.replace("type t.Router\n", "type t.Router[T]\n").replace("impl t.Named for t.Router\nfn t.Router.id(self: &t.Router)", "impl[T] t.Named for t.Router<T>\nfn t.Router.id[T](self: &t.Router<T>)")),
        ("ef9_dyn_field_clash", src.replace("fn t.Router.new() -> t.Router uses", "fn t.Router.new[E]() -> t.Router uses")),
    ] {
        let t = Tmp::new_raw(name, &extra);
        let _ = run_with_env(&["fmt"], &t.0, &env);
        let before = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
        let _ = run_with_env(&["fix"], &t.0, &env);
        let after = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
        assert!(!after.contains("t.Router<E, P>") && before.lines().filter(|l| l.starts_with("type ")).eq(after.lines().filter(|l| l.starts_with("type "))), "{}\n---\n{}", name, after);
    }
}

#[test]
fn fix_widened_may_over_panic_var_is_not_narrowed_back() {
    // 本体が自分の panic 変数 `P` を流す関数を fix が `panics may` に広げた後、E4025 が `never` へ戻す案を出すと
    // (E4002 は `may` が `P` を覆うとして通す)、fix が may と never の間で往復し、check に E4025 が残っていた。
    // 本体と同じ宣言は `panics P` で、`panics may` は広すぎ (E4025 の案は `P`)。fix はそこで止まる。
    let src = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/unsound/field_recv_effects_f1.ksn")).unwrap();
    let t = Tmp::new_raw("fix_pvar_may", &src);
    let o = run(&["fix", "--weaken"], &t.0); // 広げる直し (E4002) を当てるので --weaken (段 1b の C2b)
    let out = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(out.contains("applied 4 fix(es)"), "{}", out);
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains("uses [E] panics P\n    h.f.call(())"), "{}", fixed);
    let c = run(&["check"], &t.0);
    assert_eq!(c.status.code(), Some(0), "{}", String::from_utf8_lossy(&c.stderr));
    // 手で `panics may` と書いた形は E4025 で、案は `never` でなく `panics P`。
    let wide = fixed.replace("uses [E] panics P\n    h.f.call(())", "uses [E] panics may\n    h.f.call(())");
    let t = Tmp::new_raw("fix_pvar_may_wide", &wide);
    let c = run(&["check"], &t.0);
    let err = format!("{}{}", String::from_utf8_lossy(&c.stdout), String::from_utf8_lossy(&c.stderr));
    assert!(err.contains("E4025") && err.contains("write `uses [E] panics P`"), "{}", err);
}

/// 3f7b1ca0 の直しの回帰: 決まらない呼び出し (E4035) を除いた残りが panic しない `panics may` の関数に、E4025 が `never` へ
/// 縮める案を出すと、E4002 が除いた呼び出しを panic しうると数えて may に戻し、`ksn fix` が往復して止まらなかった。
/// 決まらない呼び出しがあれば `may` は広すぎとしない。
#[cfg(feature = "test-hooks")]
#[test]
fn fix_does_not_narrow_may_over_an_undetermined_call() {
    std::env::set_var("KSN_ALLOW_B4", "1"); // 標準ライブラリに残したコンビネータ・アダプタの試験 (利用者のコードでは E2076・E2077)
    let src = "fn t.main() -> Result<(), std.io.Error> uses [] panics may\n    core.mem.drop(t.sum())\n    Ok(())\nend t.main\n\nfn t.sum() -> u32 uses [] panics may\n    let mut s = core.num.Wrapping.new(0u32)\n    for x in core.iter.map(\n        core.iter.range(0u32, 2u32),\n        fn(i: u32) -> u32 capture [] {\n            i\n        },\n    ) {\n        s = s + core.num.Wrapping.new(x)\n    }\n    s.get()\nend t.sum\n";
    let t = Tmp::new_raw("fix_may_undetermined", src);
    run(&["fmt"], &t.0);
    let c = run(&["check", "--json"], &t.0);
    let out = String::from_utf8_lossy(&c.stdout).to_string();
    assert!(out.contains("\"E4035\"") && !out.lines().any(|l| l.contains("\"E4025\"") && l.contains("t.sum")), "{}", out);
    let o = run(&["fix"], &t.0);
    let fixed = fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    assert!(fixed.contains("fn t.sum() -> u32 uses [] panics may"), "{}{}", String::from_utf8_lossy(&o.stdout), fixed);
    let c = run(&["check"], &t.0);
    assert_eq!(c.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&c.stdout), String::from_utf8_lossy(&c.stderr));
}

/// 正規形の表 (spec/rules/canon.toml) の符号のうち、他の試験が名指ししていなかったものが、実際に出ること (check_all.py の 11 番が各符号の試験の有無を見る)。
#[test]
fn canon_codes_without_a_round_trip_are_reported() {
    let main = "fn t.main() -> () uses [] panics never\n    ()\nend t.main\n";
    let cases: [(&str, String); 6] = [
        ("E0046", "fn t.main() -> () uses [] panics never\n    if true\n        ()\n    end\nend t.main\n".into()),
        ("E0051", "fn t.main() -> () uses [alloc] panics never\n    let v = std.vec.Vec<u8>.new()\n    ()\nend t.main\n".into()),
        ("E0063", format!("type t.X = f64\n\n{main}")),
        ("E0064", "fn t.main() -> () uses [] panics never\n    ()\nend fn t.main\n".into()),
        ("E0065", "fn t.main() -> u8 uses [] panics never\n    let p = (1u8, 2u8)\n    p.0\nend t.main\n".into()),
        ("E0066", "fn t.end() -> () uses [] panics never\n    ()\nend t.end\n".into()),
    ];
    for (code, src) in cases {
        let t = Tmp::new_raw(&format!("canon_{code}"), &src);
        let o = text(&run(&["check", "--json"], &t.0).stdout);
        assert!(codes(&o).iter().any(|c| c == code), "{code} not reported:\n{o}");
    }
}
