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
    let d = err("fn f(a: u32) -> u32 {\n    a << 3\n}");
    assert_eq!((d[0].code, d[0].line, d[0].col), ("E0072", 2, 5));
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
        ("struct S(u32);", "E0070"),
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
