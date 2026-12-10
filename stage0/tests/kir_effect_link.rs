//! 段 2a の EF12 (ヘッダと KIR の効果の結び付け。信頼の変換 2.2 の 7)。総称の pub の関数の宣言は KIR の文面に `decl` の行で写り、
//! インスタンスごとの効果の実引数が `inst` の行に載る。インスタンスの無い宣言は隠しの `KSN_DECL_STATS` で数える。
//! pub の関数のヘッダと KIR の効果が食い違うと E9065 (処理系の不具合) で止まる。食い違いを作る隠しの `KSN_TEST_WIDEN_USES` は
//! feature `test-hooks` のビルドだけが認める: `cargo test --release --features test-hooks --test kir_effect_link` で回す。

mod common;
use common::*;

const SRC: &str = "type t.A pub\n    n: usize\nend t.A\n\nimpl std.io.Read<[io.console.out]> for t.A\nfn t.A.read(self: &mut t.A, buffer: &mut [u8]) -> Result<usize, std.io.Error> uses [io.console.out] panics never impls std.io.Read<[io.console.out]>\n    core.mem.drop(std.io.print_line(\"got\"))\n    core.mem.drop(buffer)\n    Ok(self.n)\nend t.A.read\n\nfn t.helper(k: usize) -> usize uses [] panics never pub\n    (core.num.Wrapping.new(k) + core.num.Wrapping.new(1usize)).get()\nend t.helper\n\nfn t.main() -> () uses [io.console.out] panics never\n    let mut a = t.A {\n        n: 7usize\n    }\n    let k = t.use_it(&mut a)\n    core.mem.drop(t.helper(k))\nend t.main\n\nfn t.unused[T](x: T) -> T uses [] panics never pub\n    x\nend t.unused\n\nfn t.use_it[R: linear + std.io.Read<[E]>, E: uses](r: &mut R) -> usize uses [E] panics never pub\n    let mut b = [0u8; 4]\n    match r.read(&mut b) {\n        Ok(n) => n\n        Err(_) => 0usize\n    }\nend t.use_it\n";

/// 総称の pub の関数の宣言とインスタンスの実引数が KIR の文面にあり、インスタンスの無い宣言は隠しの行で 0 と数えられる。
#[test]
fn generic_pub_decls_are_in_kir_and_instance_less_ones_are_counted() {
    let t = Tmp::new_strict("effect_link_decl", SRC);
    let k = text(&run(&["kir", "t.main"], &t.0).stdout);
    assert!(k.lines().any(|l| l == "decl t.use_it [type R,uses E] uses[E] panics never"), "{}", k);
    assert!(k.lines().any(|l| l == "inst t.use_it<t.A> E=[io.console.out]"), "{}", k);
    // 部分モジュール (`ksn kir`) にはインスタンスの無い宣言を出さない。
    assert!(!k.contains("decl t.unused"), "{}", k);
    let c = run_with_env(&["check"], &t.0, &[("KSN_CHECK_CACHE", "0"), ("KSN_DECL_STATS", "1")]);
    let err = text(&c.stderr);
    assert_eq!(c.status.code(), Some(0), "{}{}", text(&c.stdout), err);
    assert!(err.lines().any(|l| l.starts_with("DECL\t") && l.ends_with("\tt.unused\t0")), "{}", err);
    assert!(err.lines().any(|l| l.starts_with("DECL\t") && l.ends_with("\tt.use_it\t1")), "{}", err);
    let o = run(&["run", "--engine=vm"], &t.0);
    assert_eq!((o.status.code(), text(&o.stdout)), (Some(0), "got\n".to_string()), "{}", text(&o.stderr));
}

/// 引数のある pub で `panics never` の入口は、下ろしが本体を「引数の個数が違う」panic (panics may) に置き換えるので
/// ヘッダとの照合の外にする (前は E9065 で処理系ごと落ちた)。EF12 の前と同じく run は 101 の panic、build は実行体を作る。
#[test]
fn an_entry_with_parameters_is_replaced_and_not_e9065() {
    let t = Tmp::new_strict("effect_link_entry_args", "fn t.main(n: i64) -> () uses [] panics never pub\n    core.mem.drop(n)\nend t.main\n");
    let o = run(&["run"], &t.0);
    let err = text(&o.stderr);
    assert_eq!(o.status.code(), Some(101), "{}", err);
    assert!(err.contains("arity mismatch calling t.main") && !err.contains("E9065"), "{}", err);
    let o = run(&["build"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    assert!(text(&o.stdout).contains("(native)"), "{}", text(&o.stdout));
}

/// KIR の uses を 1 つ広げて下ろすと、pub の関数 (総称でないもの・総称のインスタンス) のヘッダとの食い違いで E9065 になり、
/// 退避せずに止まる。広げなければ同じ入力は通る。
#[cfg(feature = "test-hooks")]
#[test]
fn widening_kir_uses_of_a_pub_function_is_e9065() {
    let t = Tmp::new_strict("effect_link_widen", SRC);
    for (f, want) in [("t.helper", "t.helper: ヘッダは uses [] panics never、KIR は uses [rand] panics never"), ("t.use_it", "uses の rand が宣言 t.use_it")] {
        for args in [&["run"][..], &["check"][..]] {
            let o = run_with_env(args, &t.0, &[("KSN_TEST_WIDEN_USES", f), ("KSN_CHECK_CACHE", "0")]);
            let err = text(&o.stderr);
            assert_ne!(o.status.code(), Some(0), "{:?} {}: {}{}", args, f, text(&o.stdout), err);
            assert!(err.contains("E9065") && err.contains(want), "{:?} {}: {}", args, f, err);
        }
    }
    let o = run(&["run"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
}
