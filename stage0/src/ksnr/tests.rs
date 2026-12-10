use super::*;

/// 空白の違いを無視して比べる (整形は後ろの `ksn fmt` の仕事)。
fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn ok(src: &str, module: &str) -> String {
    match translate(src, module) {
        Ok(t) => norm(&t.raw),
        Err(d) => panic!("診断: {:?}", d),
    }
}

fn err(src: &str) -> Vec<Diag> {
    translate(src, "m").unwrap_err()
}

#[test]
fn fn_surface() {
    // 設計 5.1: FQN・`end`・`;` を消す。接尾辞と uses は省いたまま (後ろの段が埋める)。
    let r = ok("#[panics(never)]\n#[stack(4096)]\npub fn fib(n: u32) -> u32 { if n < 2 { return n; } fib(n.wrapping_sub(1)).wrapping_add(fib(n.wrapping_sub(2))) }", "demo");
    assert_eq!(r, norm("fn demo.fib(n: u32) -> u32 stack 4096 pub if n < 2 { return n } demo.fib(n.wrapping_sub(1)).wrapping_add(demo.fib(n.wrapping_sub(2))) end demo.fib"));
}

#[test]
fn panics_bound_goes_to_side_table() {
    let t = translate("#[panics(never)] #[uses(io::console, alloc)] fn f() {}", "m").unwrap();
    assert_eq!(t.bounds, vec![Bound { fqn: "m.f".into(), panics: Some("never".into()), uses: Some(vec!["io.console".into(), "alloc".into()]) }]);
    assert!(!t.raw.contains("never"));
}

#[test]
fn struct_enum_and_methods() {
    let r = ok("#[derive(Debug, Clone)] pub struct Counter { count: u32 } impl Counter { pub fn bump(&mut self) { self.count = self.count.wrapping_add(1); } }", "demo");
    assert_eq!(
        r,
        norm("type demo.Counter derive [Debug, Clone] pub count: u32 end demo.Counter fn demo.Counter.bump(self: &mut demo.Counter) -> () pub self.count = self.count.wrapping_add(1) end demo.Counter.bump")
    );
    let e = ok("pub enum Error { Overflow, Bad(u8) }", "calc");
    assert_eq!(e, norm("enum calc.Error pub Overflow Bad(u8) end calc.Error"));
}

#[test]
fn trait_and_impl() {
    let r = ok("pub trait Shape { fn area(&self) -> u32; } pub struct Rect { w: u32 } impl Shape for Rect { fn area(&self) -> u32 { self.w } }", "geo");
    assert!(r.contains("trait geo.Shape pub fn area(self: &Self) -> u32 uses [] panics never end geo.Shape"), "{}", r);
    assert!(r.contains("impl geo.Shape for geo.Rect fn geo.Rect.area(self: &geo.Rect) -> u32 impls geo.Shape self.w end geo.Rect.area"), "{}", r);
}

#[test]
fn paths_and_std_types() {
    let r = ok("use crate::demo::shape; pub fn f(v: Vec<u8>) -> Result<u32, Error> { shape::area(&v); Err(Error::Overflow) } pub enum Error { Overflow }", "calc");
    assert!(r.starts_with("import demo.shape"), "{}", r);
    assert!(r.contains("fn calc.f(v: std.vec.Vec<u8>) -> Result<u32, calc.Error> pub shape.area(&v) Err(calc.Error.Overflow) end calc.f"), "{}", r);
}

#[test]
fn control_flow_forms() {
    let r = ok("fn f(o: Option<u32>, y0: u32) -> bool { let mut y = y0; y += 2; matches!(o, Some(_)) && o.is_none() }", "m");
    assert!(r.contains("let mut y = y0 y = y + 2"), "{}", r);
    assert!(r.contains("o is Some(_) && o is None"), "{}", r);
    let r = ok("fn f(o: Option<u32>) -> u32 { match o { Some(1) | None => 0, Some(n) => n } }", "m");
    assert!(r.contains("Some(1) => 0 None => 0 Some(n) => n"), "{}", r);
    let r = ok("fn f(v: Vec<u32>) { for e in &v { } for i in 0..3 { } }", "m");
    assert!(r.contains("for e in v.iter() {") && r.contains("for i in core.iter.range(0, 3) {"), "{}", r);
    let r = ok("fn f(o: Option<u32>) { while let Some(x) = o { } }", "m");
    assert!(r.contains("loop { match o { Some(x) => { } _ => break } }"), "{}", r);
    let r = ok("struct P { a: u32, b: u32 } fn f(a: u32, b: u32) -> P { P { a, b: b } }", "m");
    assert!(r.contains("m.P { a: a b: b }"), "{}", r);
}

#[test]
fn macros() {
    let r = ok("fn f(a: u32) { assert_eq!(a, 1); assert!(a > 0); panic!(\"boom\"); }", "m");
    assert!(r.contains("core.check.eq(a, 1) core.check.is_true(a > 0) core.panic.panic(\"boom\")"), "{}", r);
}

#[test]
fn casts_are_typed_by_text_only() {
    let r = ok("fn f(x: u32) -> u64 { x as u64 }", "m");
    assert!(r.contains("u64.from_u32(x)"), "{}", r);
    let d = err("fn f(x: i64) -> i32 { x as i32 }");
    assert_eq!((d[0].code, d[0].fix.as_deref()), ("E0072", Some("i32.try_from_i64(x)?")));
    assert_eq!(d[0].line, 1);
    let d = err("fn f(x: u32) -> u64 { g(x) as u64 }");
    assert_eq!(d[0].code, "E0073");
}

#[test]
fn semantic_choices_are_stopped_with_position() {
    let d = err("fn f(a: u32) -> u32 {\n    let mut b = a;\n    b <<= 3;\n    b\n}");
    assert_eq!((d[0].code, d[0].line, d[0].col), ("E0072", 3, 5));
    let d = err("fn f() { println!(\"x\"); }");
    assert_eq!(d[0].code, "E0072");
    assert_eq!(d[0].fix.as_deref(), Some("std::io::print_line(..)?"));
    let d = err("fn f(mut v: Vec<u32>) { v[g()] += 1; }");
    assert!(d.iter().any(|x| x.code == "E0072"), "{:?}", d);
}

#[test]
fn param_mut_is_deferred_to_inference() {
    assert_eq!(err("fn f(mut x: u32) {}")[0].code, "E0073");
}

#[test]
fn outside_the_subset_is_rejected_not_ignored() {
    for (src, code) in [
        ("struct S(f64);", "E0070"),
        ("struct S;", "E0070"),
        ("#[inline_never] fn f() {}", "E0070"),
        ("#[panic(never)] fn f() {}", "E0070"),
        ("#[panics(nevr)] fn f() {}", "E0070"),
        ("#[repr(packed)] struct S { a: u32 }", "E0070"),
        ("type X = u32;", "E0070"),
        ("fn f(o: Option<u32>) -> u32 { match o { Some(n) if n > 1 => n, _ => 0 } }", "E0070"),
        ("fn f() { let a = 1; let a = 2; }", "E0070"),
        ("fn f(p: (u32, u32)) -> u32 { p.0 }", "E0065"),
        ("macro_rules! m { () => {} }", "E0070"),
        ("fn f() { unsafe { } }", "E0070"),
        ("async fn f() {}", "E0070"),
        ("struct S<'a> { s: &'a str }", "E3060"),
        ("fn f() -> impl Copy { 1 }", "E0070"),
    ] {
        let d = translate(src, "m").unwrap_err();
        assert!(d.iter().any(|x| x.code == code), "{} -> {:?}", src, d);
    }
}

#[test]
fn generics_and_where() {
    let r = ok("fn f<'a, T: Ord + Clone, const N: usize>(a: &'a [T; N]) -> usize where T: Eq { N }", "m");
    assert!(r.contains("fn m.f['a, T: core.cmp.Ord + core.ops.Clone + core.cmp.Eq, const N: usize](a: &'a [T; N]) -> usize"), "{}", r);
}

#[test]
fn syntax_error_has_position() {
    let d = err("fn f( {");
    assert_eq!(d[0].code, "E0070");
    assert_eq!(d[0].line, 1);
}

#[test]
fn std_use_maps_to_fqn_and_others_are_rejected() {
    let r = ok("use std::collections::HashMap; pub fn f(m: &HashMap<u32, u32>) -> u32 { 1 }", "t");
    assert!(r.contains("m: &std.collections.HashMap<u32, u32>"), "{}", r);
    assert!(!r.contains("import"), "{}", r);
    let r = ok("use self::other::Foo; pub fn f(x: Foo) -> u32 { 1 }", "t");
    assert!(r.starts_with("import t.other.Foo"), "{}", r);
    assert!(err("use serde::Serialize; fn f() {}").iter().any(|d| d.code == "E0070"));
    assert!(err("use std::fmt::Formatter; fn f() {}").iter().any(|d| d.code == "E0070"));
}

#[test]
fn impl_generics_move_to_fn_and_not_into_fqn() {
    let r = ok("pub struct Stack<T> { items: Vec<T> } impl<T: Clone> Stack<T> { pub fn len(&self) -> u32 { 0 } }", "t");
    assert!(r.contains("fn t.Stack.len[T: core.ops.Clone](self: &t.Stack<T>) -> u32 pub 0 end t.Stack.len"), "{}", r);
}

#[test]
fn locals_shadow_fn_names() {
    let r = ok("pub fn max(a: u32, b: u32) -> u32 { a } pub fn g(max: u32) -> u32 { let m = max; m }", "t");
    assert!(r.contains("let m = max m end t.g"), "{}", r);
    let r = ok("pub fn area(s: u32) -> u32 { s } pub fn g(s: u32) -> u32 { let a = area(s); a }", "t");
    assert!(r.contains("let a = t.area(s)"), "{}", r);
}

#[test]
fn is_forms_are_parenthesized_in_operand_positions() {
    let r = ok("fn f(x: Option<u32>, y: bool) -> bool { !x.is_some() && y }", "t");
    assert!(r.contains("!(x is Some(_)) && y"), "{}", r);
    let r = ok("fn f(x: Option<u32>, b: bool) -> bool { b == x.is_some() }", "t");
    assert!(r.contains("b == (x is Some(_))"), "{}", r);
    let r = ok("fn f(x: u32, b: bool) -> bool { matches!(x == 1, true) && b }", "t");
    assert!(r.contains("(x == 1) is true && b"), "{}", r);
}

#[test]
fn cfg_and_test_attrs_are_not_silently_dropped() {
    assert!(err("#[cfg(windows)] pub fn w() -> u32 { 1 }").iter().any(|d| d.code == "E0070"));
    assert!(err("#[cfg(windows)] mod tests { }").iter().any(|d| d.code == "E0070"));
    assert!(err("#[cfg(test)] mod tests { #[test] #[should_panic] fn t1() {} }").iter().any(|d| d.code == "E0070"));
    let r = ok("#[cfg(test)] mod tests { use super::*; fn helper() -> u32 { 1 } #[test] fn t1() { assert_eq!(helper(), 1u32); } }", "t");
    assert!(r.contains("fn t.helper() -> u32 1 end t.helper"), "{}", r);
    assert!(r.contains("core.check.eq(t.helper(), 1u32)"), "{}", r);
}

#[test]
fn source_map_points_at_ksnr_lines() {
    // 行 1 空・2 fn・3 let・4 if・5 本体・6 閉じ・7 戻り・10 impl・11 メソッド・12 メソッド。
    let src = "\npub fn f(n: u32) -> u32 {\n    let mut a = 0;\n    if n < 2 {\n        a += 1;\n    }\n    a\n}\n\nimpl Tr for T {\n    fn m(&self) -> u32 { 1 }\n    fn k(&self) -> u32 { 2 }\n}\n";
    let t = translate(src, "m").unwrap();
    let find = |needle: &str| t.raw.lines().position(|l| l.contains(needle)).unwrap() + 1;
    assert_eq!(t.map.len(), t.raw.lines().count());
    assert_eq!(t.ksnr_pos(find("fn m.f")), Some((2, 1)));
    assert_eq!(t.ksnr_pos(find("let mut a")).map(|p| p.0), Some(3));
    assert_eq!(t.ksnr_pos(find("if n < 2")).map(|p| p.0), Some(4));
    assert_eq!(t.ksnr_pos(find("a = a + 1")).map(|p| p.0), Some(5));
    assert_eq!(t.ksnr_pos(find("fn T.k")).map(|p| p.0), Some(12));
    // 印は出力に残らない。
    assert!(!t.raw.contains('\u{1}') && !t.raw.contains('\u{2}'));
}

#[test]
fn multi_method_trait_impl_has_one_impl_line() {
    let r = ok("impl Tr for T { fn a(&self) -> u32 { 1 } fn b(&self) -> u32 { 2 } }", "m");
    assert_eq!(r.matches("impl Tr for T").count(), 1, "{}", r);
    assert_eq!(r.matches("impls Tr").count(), 2, "{}", r);
}

fn has(src: &str, code: &str) {
    let d = err(src);
    assert!(d.iter().any(|x| x.code == code), "{:?}", d);
}

#[test]
fn rejects_static_mut() {
    has("static mut Z: u32 = 0;", "E0070");
}

#[test]
fn rejects_restricted_pub() {
    has("pub(crate) fn f() {}", "E0070");
    has("pub(super) fn f() {}", "E0070");
    has("pub(in crate::a) fn f() {}", "E0070");
    has("pub(crate) struct S { x: u32 }", "E0070");
}

#[test]
fn rejects_reserved_raw_and_non_ascii_names() {
    has("fn f() { let end = 1; }", "E0070");
    has("fn f(end: u32) {}", "E0070");
    has("fn end() {}", "E0070");
    has("struct end { x: u32 }", "E0070");
    has("fn f() { let r#struct = 1; }", "E0070");
    has("fn f() { let \u{430} = 1; }", "E0070");
}

#[test]
fn rejects_ksn_form() {
    has("fn m.f() -> u32 uses [] panics never\n    1\nend m.f\n", "E0071");
    has("import std.io\n", "E0071");
    let d = err("fn f() {");
    assert_eq!(d[0].code, "E0070");
}

// ---- 手順 3: 種類 3 の診断・名前の対応表・設計の表に行の無かった形 ----

#[test]
fn const_fn_maps_to_const_marker() {
    // `const fn` は `-> T const` に写す (どちらも定数の評価に使える関数)。以前は黙って落ちていた。
    let r = ok("pub const fn f() -> u32 { 1 }", "m");
    assert!(r.contains("fn m.f() -> u32 const pub"), "{}", r);
}

#[test]
fn rust_2024_reserved_gen_is_rejected_but_contextual_words_are_names() {
    // `gen` は Rust 2024 の予約語 (設計 2.3 の末尾): 局所名・関数名・欄名のどこでも拒む。
    has("fn f() { let gen = 1; }", "E0070");
    has("fn gen() {}", "E0070");
    // 生識別子 `r#gen` は Kasane の名前 `gen` に写す (設計 2.3)。他の `r#` は拒むまま。
    let r = ok("fn r#gen(x: u32) -> u32 { x }\nfn g(x: u32) -> u32 { r#gen(x) }", "m");
    assert!(r.contains("fn m.gen(") && r.contains("m.gen(x)"), "{}", r);
    // 項目名の文脈キーワード (derive・linear・layout・capture) は予約名の表に当たらず、そのまま名前になる。
    let r = ok("fn derive() -> u32 { 1 }\nfn capture() -> u32 { derive() }", "m");
    assert!(r.contains("fn m.derive(") && r.contains("fn m.capture("), "{}", r);
    // 文脈キーワード (is・depth・close) は写した `.ksn` の字句で名前のまま読める (ksn check で確認した)。拒む位置は無い。
    let r = ok("fn f(is: Option<u32>, close: u32, depth: u32) -> bool { let stack = close; is.is_some() && stack == depth }", "m");
    assert!(r.contains("is is Some(_) && stack == depth"), "{}", r);
}

#[test]
fn e0071_main_fix_is_the_rewritten_rust_form() {
    let d = err("fn m.f(n: u32) -> u32 uses [] panics never pub\n    n.wrapping_add(1u32)\nend m.f\n");
    assert_eq!(d[0].code, "E0071");
    let fix = d[0].fix.clone().unwrap();
    assert!(fix.contains("pub fn f(n: u32) -> u32 {") && fix.contains("n.wrapping_add(1u32)"), "{}", fix);
    // 写し直した形は、そのまま `.ksnr` として通る。
    let body: String = fix.lines().skip(1).collect::<Vec<_>>().join("\n");
    assert!(translate(&body, "m").is_ok(), "{}", body);
}

#[test]
fn semantic_choice_rows_of_4_2() {
    // unwrap・expect・添字は、明示の `#[panics(never)]` の中でだけ止める (外では推論が `panics may` を書く)。
    has("#[panics(never)] fn f(o: Option<u32>) -> u32 { o.unwrap() }", "E0072");
    has("#[panics(never)] fn f(v: &[u32]) -> u32 { v[0] }", "E0072");
    ok("fn f(o: Option<u32>) -> u32 { o.unwrap() }", "m");
    // Result を捨てる `v.push(x);` は `?` か drop を書かせる。
    let d = err("fn f(v: &mut Vec<u32>) { v.push(1); }");
    assert_eq!((d[0].code, d[0].fix.as_deref()), ("E0072", Some("v.push(1)?")));
    ok("fn f(v: &mut Vec<u32>) -> Result<(), E> { v.push(1)?; Ok(()) }", "m");
    // String::from・to_string は確保の失敗が Result になる。
    let d = err("fn f(s: &str) { let a = String::from(s); }");
    assert_eq!((d[0].code, d[0].fix.as_deref()), ("E0072", Some("std::string::String::from_str(s)?")));
    has("fn f(s: &str) { let a = s.to_string(); }", "E0072");
    // `let _ = place` は動かさない (Kasane の drop は動かす)。
    has("fn f(x: u32) { let _ = x; }", "E0072");
    ok("fn f(x: u32) { let _ = g(x); }", "m");
}

#[test]
fn test_attr_names_the_target() {
    let r = ok("pub fn fib(n: u32) -> u32 { n } #[test(fib)] fn ten() { assert_eq!(fib(1), 1); } #[test(fib)] fn test_two() { assert_eq!(fib(2), 2); }", "demo");
    assert!(r.contains("test demo.fib.test_ten") && r.contains("test demo.fib.test_two"), "{}", r);
    let r = ok("struct S { a: u32 } impl S { fn add(&self) -> u32 { 1 } } #[test(S::add)] fn t1() { }", "m");
    assert!(r.contains("test m.S.add.test_t1"), "{}", r);
    let r = ok("#[test] fn plain() { }", "m");
    assert!(r.contains("test m.plain"), "{}", r);
}

#[test]
fn closures_without_captures_are_written_with_types() {
    let r = ok("fn f() -> u32 { let g = |a: u32, b: u32| -> u32 { a }; g(1, 2) }", "m");
    assert!(r.contains("fn(a: u32, b: u32) -> u32 capture [] {"), "{}", r);
    // 外の束縛を使う閉包は capture を組み立てる (設計 6.2 の 3): 借りて取り込み、値の位置の使用に `*` を足す。
    let r = ok("fn f(k: u32) -> u32 { let g = |a: u32| -> u32 { a.wrapping_add(k) }; g(1) }", "m");
    assert!(r.contains("capture [&k]") && r.contains("a.wrapping_add(*k)"), "{}", r);
    // 本体で変更する名前は `&mut`。メソッドの受け手・欄の土台には `*` を足さない。
    let r = ok("fn f(k: u32) -> u32 { let mut total = 0u32; let mut g = |n: u32| -> u32 { total = total.wrapping_add(n); k }; g(1) }", "m");
    assert!(r.contains("capture [&k, &mut total]") && r.contains("*total = total.wrapping_add(n)"), "{}", r);
    // `move` は全部 `move x` で、`*` は足さない。
    let r = ok("fn f(s: u32) -> u32 { let g = move |a: u32| -> u32 { a.wrapping_add(s) }; g(1) }", "m");
    assert!(r.contains("capture [move s]") && r.contains("a.wrapping_add(s)"), "{}", r);
    // 型注釈の無い閉包は推論の段 (E0073)。
    has("fn f() -> u32 { let g = |a| a; 1 }", "E0073");
}

#[test]
fn effect_set_and_fn_pointer_type_macros() {
    let r = ok("fn f<H: Handler<uses![io::console], never>>(h: H) {}", "m");
    assert!(r.contains("H: Handler<[io.console], never>"), "{}", r);
    let r = ok("fn f(g: fn_t!(fn(u32) -> u32, uses![], never)) {}", "m");
    assert!(r.contains("g: fn(u32) -> u32 uses [] panics never"), "{}", r);
    has("fn f(g: fn(u32) -> u32) {}", "E0073");
}

#[test]
fn unsafe_block_takes_its_reason_from_safety_macro() {
    let r = ok("fn f(p: *const u32) -> u32 { unsafe { safety!(\"ptr\", \"p is valid\"); core::ptr::read(p) } }", "m");
    assert!(r.contains("unsafe \"ptr\" \"p is valid\" {"), "{}", r);
    has("fn f(p: *const u32) -> u32 { unsafe { core::ptr::read(p) } }", "E0070");
    has("fn f(p: *const u32) -> u32 { unsafe { safety!(\"a\"); core::ptr::read(p) } }", "E0070");
}

#[test]
fn with_attr_wraps_the_rest_of_the_block() {
    let r = ok("fn f(path: &str) -> u32 { { #[with(close = core::mem::drop(file))] let mut file = open(path); read(&mut file) } }", "m");
    assert!(r.contains("with mut file = open(path) close core.mem.drop(file) {"), "{}", r);
    assert!(!r.contains("{ with"), "{}", r);
}

#[test]
fn std_module_use_becomes_import() {
    let r = ok("use std::fs; pub fn f() -> u32 { fs::size() }", "m");
    assert!(r.starts_with("import std.fs") && r.contains("fs.size()"), "{}", r);
}

#[test]
fn extern_block_becomes_extern_lines() {
    let r = ok("extern \"C\" { #[uses(io::display)] #[panics(never)] #[link_name = \"lib:sym\"] fn get(win: *mut u8, n: u64) -> u64; fn bare(x: i32) -> i32; }", "m");
    assert_eq!(r, norm("extern m.get(win: *mut u8, n: u64) -> u64 uses [io.display] panics never link \"lib:sym\" extern m.bare(x: i32) -> i32"));
    has("unsafe extern \"C\" { fn f(); }", "E0070");
}

#[test]
fn one_tuple_pattern_keeps_its_comma() {
    let r = ok("fn f(p: (u32,)) -> u32 { let (a,) = p; a }", "m");
    assert!(r.contains("let (a,) = p"), "{}", r);
}

#[test]
fn struct_pattern_is_one_line() {
    let r = ok("struct P { a: u32, b: u32 } fn f(p: P) -> u32 { let P { a: a, b: b } = p; a + b }", "m");
    assert!(r.contains("let m.P { a: a, b: b } = p"), "{}", r);
}

#[test]
fn with_as_let_initializer() {
    let r = ok("fn f(p: u32) -> u32 { let h = { #[with(close = core::mem::drop(x))] let x = open(p); use_it(&x) }; h }", "m");
    assert!(r.contains("let h = with x = open(p) close core.mem.drop(x) {"), "{}", r);
}

#[test]
fn with_bounds_writes_declared_effects_into_the_header() {
    // 横の表の効果 (効果変数) は見出しに書く。表の無い関数は推論 (`ksn fix`) に任せて省いたまま。
    let t = translate("#[uses(E)] #[panics(P)] pub fn ap<E: uses, P: panics>(n: u32) -> u32 { n } fn plain(n: u32) -> u32 { n }", "m").unwrap();
    let w = t.with_bounds();
    assert!(w.contains("fn m.ap[E: uses, P: panics](n: u32) -> u32 uses [E] panics P pub"), "{}", w);
    assert!(w.contains("fn m.plain(n: u32) -> u32\n"), "{}", w);
}

#[test]
fn borrowed_capture_star_rules() {
    // 閉包の末尾の式と呼び出しの関数の位置は `*` を足さない。型が分からない名前の引数も足さない (`&&T` → `&T` の強制)。
    let r = ok("fn f(s: String, x: u32, c: fn_t!(fn() -> u32, uses![], never)) -> u32 { let g = |a: u32| -> u32 { h(&s); c(); x }; g(1) }", "m");
    assert!(r.contains("capture [&c, &s, &x]") && r.contains("c()") && !r.contains("*c()") && r.contains("c() x }"), "{}", r);
    // 代入・複合代入の左辺は型に関わらず `*` を足す。
    let r = ok("fn f() -> u32 { let mut n = 0; let mut g = |a: u32| -> u32 { n += 1; n = n + a; a }; g(1) }", "m");
    assert!(r.contains("*n = *n + 1") && r.contains("*n = *n + a"), "{}", r);
}

#[test]
fn multiline_array_keeps_one_element_per_line() {
    // `.ksnr` で複数行に書いた配列は要素 1 つ 1 行に写し、1 行の配列は 1 行のまま (どちらも正規形の不動点)。
    let r = ok("fn f() { let xs = [\n(\"a\", 1),\n(\"b\", 2),\n]; core::mem::drop(xs) }", "m");
    assert!(r.contains("let xs = [ (\"a\", 1), (\"b\", 2), ] core"), "{}", r);
    let r = ok("fn f() { let xs = [(\"a\", 1), (\"b\", 2)]; core::mem::drop(xs) }", "m");
    assert!(r.contains("let xs = [(\"a\", 1), (\"b\", 2)]"), "{}", r);
}

#[test]
fn primitive_impl_and_fqn_attribute_name_the_function() {
    // 基本型の impl は今のモジュールの下に置く名前になり、`#[fqn("..")]` はその名前をそのまま使う (標準ライブラリの impl)。
    let r = ok("impl f32 { pub fn total_cmp(&self, other: &f32) -> i32 { 0 } }", "core.num");
    assert!(r.contains("fn core.num.f32.total_cmp(self: &f32, other: &f32) -> i32"), "{}", r);
    let r = ok("impl crate::T for bool { #[fqn(\"m.T.bool.f\")] fn f(&self) -> i32 { 0 } }", "m");
    assert!(r.contains("fn m.T.bool.f(self: &bool) -> i32") && r.contains("end m.T.bool.f"), "{}", r);
}
