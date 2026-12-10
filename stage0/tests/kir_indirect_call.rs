//! 関数値 (`fn(A) -> R` の欄や局所) の間接呼び出し (`fnaddr` / `calli`)。
//! 木走査・VM・ネイティブ (debug / release) が同じ出力・終了コードになり、関数値を通した深い再帰は直接呼び出しと同じ深さ (上限 100000) で 102 になる。
//! ネイティブの IR は ASan 付きでも走らせる (clang があるとき)。

mod common;
use common::*;
use std::process::Command;

const LIMIT: u64 = 100_000;

const BASIC: &str = r#"type t.Op pub
    f: fn(i32) -> i32 uses [] panics never
end t.Op

fn t.add(x: i32) -> i32 uses [] panics never
    (core.num.Wrapping.new(x) + core.num.Wrapping.new(7i32)).get()
end t.add

fn t.apply(o: t.Op, x: i32) -> i32 uses [] panics never
    let f = o.f
    f(x)
end t.apply

fn t.calc() -> i32 uses [] panics never
    let a = t.Op {
        f: t.add
    }
    let b = t.Op {
        f: t.dbl
    }
    (core.num.Wrapping.new(t.apply(a, 3i32)) + core.num.Wrapping.new(t.apply(b, 10i32))).get()
end t.calc

fn t.dbl(x: i32) -> i32 uses [] panics never
    (core.num.Wrapping.new(x) * core.num.Wrapping.new(2i32)).get()
end t.dbl

fn t.main() -> Result<(), std.io.Error> uses [io.console.out, process.exit] panics never
    let r = t.calc()
    std.io.print_line("applied")?
    std.process.exit(r)
end t.main
"#;

fn deep(k: u64) -> String {
    format!(
        "type t.R pub\n    f: fn(u64) -> u64 uses [] panics never\nend t.R\n\nfn t.down(n: u64) -> u64 uses [] panics never\n    if n == 0u64 {{\n        return 0u64\n    }}\n    let r = t.R {{\n        f: t.down\n    }}\n    let g = r.f\n    let w13 = (core.num.Wrapping.new(n) - core.num.Wrapping.new(1u64)).get()\n    (core.num.Wrapping.new(g(w13)) + core.num.Wrapping.new(1u64)).get()\nend t.down\n\nfn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out, thread] panics may\n    core.mem.drop(std.io.print_line(\"start\"))\n    let r = t.down({}u64)\n    core.mem.drop(std.io.print_line(\"done\"))\n    core.mem.drop(r)\n    Ok(())\nend t.main\n",
        k
    )
}

/// 木走査・VM・ネイティブ (debug / release) で走らせ、(終了コード, 標準出力, 標準エラー) を揃えて返す。
fn run_everywhere(name: &str, src: &str) -> (Option<i32>, String, String) {
    let t = Tmp::new(name, src);
    let tree = run(&["run", "--engine=tree"], &t.0);
    let vm = run(&["run", "--engine=vm"], &t.0);
    let want = (tree.status.code(), text(&tree.stdout), text(&tree.stderr));
    assert_eq!((vm.status.code(), text(&vm.stdout), text(&vm.stderr)), want, "{}: vm", name);
    if clang_available() && !cfg!(windows) {
        for release in [false, true] {
            let mut c = Command::new(exe());
            c.args(["build", "--backend", "llvm"]).current_dir(&t.0);
            if release {
                c.arg("--release");
            }
            let o = c.output().unwrap();
            let out = text(&o.stdout) + &text(&o.stderr);
            assert!(o.status.success() && !out.contains("skipped"), "{}: 間接呼び出しはネイティブに下りるはず: {}", name, out);
            let p = t.0.join("target").join(if release { "release" } else { "debug" }).join("t");
            assert!(artifact_is_native(&p), "{}: ネイティブの実行ファイルのはず", name);
            let r = Command::new(&p).output().unwrap();
            assert_eq!((r.status.code(), text(&r.stdout), text(&r.stderr)), want, "{}: native (release={})", name, release);
        }
    }
    want
}

#[test]
fn a_fn_pointer_field_is_called_on_every_engine() {
    let (code, out, _) = run_everywhere("icall_basic", BASIC);
    assert_eq!(code, Some(30));
    assert_eq!(out, "applied\n");
}

#[test]
fn the_kir_has_fnaddr_and_calli() {
    let t = Tmp::new("icall_kir", BASIC);
    let o = run(&["kir", "t.apply", "--opt"], &t.0);
    let s = text(&o.stdout);
    assert!(s.contains("calli %"), "{}", s);
    let o = run(&["kir", "t.main"], &t.0);
    assert!(text(&o.stdout).contains("= fnaddr t.add"), "{}", text(&o.stdout));
}

/// 段 2a の EF8: 関数値の型は効果つきの署名 (`fn#`) を持ち、`calli` は注釈ではなく値の型の署名で照らす。宣言の狭い関数を広い
/// 関数値の型の欄に入れる所は署名を広げる `bitcast` になる。
#[test]
fn fn_values_carry_their_signature_in_the_kir() {
    let src = BASIC.replace("    f: fn(i32) -> i32 uses [] panics never\n", "    f: fn(i32) -> i32 uses [] panics may\n").replace("fn t.apply(o: t.Op, x: i32) -> i32 uses [] panics never", "fn t.apply(o: t.Op, x: i32) -> i32 uses [] panics may").replace("fn t.calc() -> i32 uses [] panics never", "fn t.calc() -> i32 uses [] panics may").replace("uses [io.console.out, process.exit] panics never", "uses [io.console.out, process.exit] panics may");
    let t = Tmp::new_strict("icall_sig", &src);
    let o = run(&["kir", "t.calc"], &t.0);
    let s = text(&o.stdout);
    assert!(s.contains(" uses[] never\n") && s.contains(" uses[] may\n"), "{}{}", s, text(&o.stderr));
    assert!(s.contains("= fnaddr t.add") && s.contains("= bitcast.fn#"), "{}", s);
    let o = run(&["kir", "t.apply"], &t.0);
    assert!(text(&o.stdout).contains("= calli %") && !text(&o.stdout).contains(") uses["), "{}", text(&o.stdout));
    let (code, out, _) = run_everywhere("icall_sig_run", &src);
    assert_eq!((code, out.as_str()), (Some(30), "applied\n"));
}

#[test]
fn deep_recursion_through_a_fn_pointer_just_below_the_limit_runs() {
    let (code, out, err) = run_everywhere("icall_deep_ok", &deep(LIMIT - 2));
    assert_eq!(code, Some(0), "{}", err);
    assert_eq!(out, "start\ndone\n");
}

#[test]
fn deep_recursion_through_a_fn_pointer_stops_with_102_at_the_same_depth() {
    let (code, out, err) = run_everywhere("icall_deep_over", &deep(LIMIT - 1));
    assert_eq!(code, Some(102));
    assert_eq!(err, "stack overflow\n");
    assert_eq!(out, "start\n");
}

/// clang と ASan のランタイムが使えるか (無ければ飛ばす。あるのにビルドが落ちたら失敗)。
fn asan_available() -> bool {
    if !clang_available() || cfg!(windows) {
        return false;
    }
    let d = std::env::temp_dir().join(format!("icall_asan_probe_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("a.c"), "int main(void){return 0;}\n").unwrap();
    let ok = Command::new("clang").args(["-fsanitize=address", "a.c", "-o", "a"]).current_dir(&d).output().is_ok_and(|o| o.status.success());
    let _ = std::fs::remove_dir_all(&d);
    ok
}

#[test]
fn the_native_build_runs_clean_under_asan() {
    if !asan_available() {
        eprintln!("asan skipped: clang or the ASan runtime is absent");
        return;
    }
    let t = Tmp::new("icall_asan", BASIC);
    let o = run_with_env(&["build", "--release", "--backend", "llvm", "--untrusted-toolchain"], &t.0, &[("KSN_CLANG_ARGS", "-fsanitize=address")]);
    let out = text(&o.stdout) + &text(&o.stderr);
    assert!(o.status.success() && !out.contains("skipped"), "{}", out);
    let r = Command::new(t.0.join("target/release/t")).env("ASAN_OPTIONS", "detect_leaks=0").output().unwrap();
    assert_eq!(r.status.code(), Some(30), "{}", text(&r.stderr));
    assert_eq!(text(&r.stdout), "applied\n");
    assert!(!text(&r.stderr).contains("AddressSanitizer"), "{}", text(&r.stderr));
}

/// 関数値が総称の型引数・戻り値・閉包の引数と戻り値・代入できる局所に出る形 (以前は VM が木走査へ退避した)。
#[test]
fn fn_values_in_generics_returns_closures_and_assigned_locals_run_on_every_engine() {
    for n in ["call_fn_value_declared_effect_ok", "call_fn_value_pure_ok", "closure_ret_fn_effect_ok", "fn_eff_values_ok", "sec6_fnvalue_ret_ok"] {
        let src = std::fs::read_to_string(format!("{}/tests/data/check_ok/{}.ksn", env!("CARGO_MANIFEST_DIR"), n)).unwrap();
        let (code, _, err) = run_everywhere(&format!("fnv_{}", n), &src);
        assert_eq!(code, Some(0), "{}: {}", n, err);
        assert!(!err.contains("skipped"), "{}: {}", n, err);
    }
}

/// `b.into_dyn()` (メソッドの形) も `Box.into_dyn(b)` と同じに下りる (以前は VM が木走査へ退避した)。
#[test]
fn box_into_dyn_in_method_form_runs_on_every_engine() {
    for p in ["check_ok/bounds_ok", "check_ok/dyn_box_supertrait_effect_args"] {
        let src = std::fs::read_to_string(format!("{}/tests/data/{}.ksn", env!("CARGO_MANIFEST_DIR"), p)).unwrap();
        let (code, _, err) = run_everywhere(&format!("dyn_{}", p.replace('/', "_")), &src);
        assert!(!err.contains("skipped"), "{}: {}", p, err);
        let _ = code;
    }
}

const FN_IN_AGGREGATES: &str = r#"enum t.Op
    Fun(fn(i32) -> i32 uses [] panics never)
    Nop
end t.Op

fn t.add(x: i32) -> i32 uses [] panics never
    (core.num.Wrapping.new(x) + core.num.Wrapping.new(7i32)).get()
end t.add

fn t.main() -> () uses [] panics may
    let o = t.Op.Fun(t.add)
    let mut r = core.num.Wrapping.new(0i32)
    match o {
        t.Op.Fun(f) => {
            r = core.num.Wrapping.new(f(1i32))
        }
        t.Op.Nop => {
            r = core.num.Wrapping.new(0i32)
        }
    }
    if let Some(g) = t.pick() {
        r = r + core.num.Wrapping.new(g(2i32))
    }
    let (h, n) = t.pair()
    r = r + core.num.Wrapping.new(h(n))
    core.check.eq(r.get(), 29i32)
end t.main

fn t.pair() -> (fn(i32) -> i32 uses [] panics never, i32) uses [] panics never
    (t.add, 5i32)
end t.pair

fn t.pick() -> Option<fn(i32) -> i32 uses [] panics never> uses [] panics never
    Some(t.add)
end t.pick
"#;

/// 列挙子のペイロード・Option の戻り値・タプルに入れた関数値 (以前は VM が木走査へ退避した)。
#[test]
fn fn_values_inside_enums_options_and_tuples_run_on_every_engine() {
    let (code, _, err) = run_everywhere("icall_aggs", FN_IN_AGGREGATES);
    assert_eq!(code, Some(0), "{}", err);
    assert!(!err.contains("skipped"), "{}", err);
}

/// 宣言の署名が狭い関数の項目を、広い関数値の型の位置に置く形 (EF8 で関数値の型が署名ごとの `fn#n` になってから、
/// 下ろしの型の照合が署名の違いで落ちないこと)。注釈つきの `let mut` への付け替え・`Vec` の要素・列挙子の引数・`Some`。
const WIDEN_PRELUDE: &str = r#"fn t.add(x: i64) -> i64 uses [] panics never
    (core.num.Wrapping.new(x) + core.num.Wrapping.new(7i64)).get()
end t.add

fn t.dbl(x: i64) -> i64 uses [] panics never
    (core.num.Wrapping.new(x) * core.num.Wrapping.new(2i64)).get()
end t.dbl

fn t.loud() -> u64 uses [io.console.out] panics may
    std.io.print_line("loud").unwrap()
    2u64
end t.loud

fn t.quiet() -> u64 uses [] panics never
    1u64
end t.quiet

fn t.show(n: i64) -> () uses [alloc, io.console.out] panics may
    let mut s = std.string.String.new()
    s.push_i64(n).unwrap()
    std.io.print_line(s.as_str()).unwrap()
end t.show
"#;

const WIDEN_CASES: [(&str, &str, &str); 4] = [
    (
        "letmut",
        r#"fn t.main() -> () uses [alloc, io.console.out] panics may
    let mut q: fn() -> u64 uses [io.console.out] panics may = t.quiet
    let a = q()
    q = t.loud
    let b = q()
    let mut s = std.string.String.new()
    s.push_u64(a + b).unwrap()
    std.io.print_line(s.as_str()).unwrap()
end t.main
"#,
        "loud\n3\n",
    ),
    (
        "vec",
        r#"fn t.main() -> () uses [alloc, io.console.out] panics may
    let mut v: std.vec.Vec<fn(i64) -> i64 uses [] panics never> = std.vec.Vec.new()
    v.push(t.add).unwrap()
    v.push(t.dbl).unwrap()
    t.show(v[0usize](1i64))
end t.main
"#,
        "8\n",
    ),
    (
        "variant",
        r#"enum t.Op
    Fun(fn(i64) -> i64 uses [] panics may)
    Nop
end t.Op

fn t.run_op(o: t.Op, x: i64) -> i64 uses [] panics may
    match o {
        t.Op.Fun(f) => f(x)
        t.Op.Nop => t.at(x, 0usize)
    }
end t.run_op

fn t.at(x: i64, i: usize) -> i64 uses [] panics may
    let a = [x, x]
    a[i]
end t.at

fn t.main() -> () uses [alloc, io.console.out] panics may
    t.show(t.run_op(t.Op.Fun(t.add), 1i64))
end t.main
"#,
        "8\n",
    ),
    (
        "some",
        r#"fn t.opt() -> Option<fn(i64) -> i64 uses [] panics may> uses [] panics never
    Some(t.add)
end t.opt

fn t.main() -> () uses [alloc, io.console.out] panics may
    let f = match t.opt() {
        Some(g) => g(2i64)
        None => 0i64
    }
    t.show(f)
end t.main
"#,
        "9\n",
    ),
];

/// 組の中の関数値 (入れ子の組を返す位置・構造体の欄に置いた組) と、await をまたいで持つ署名の違う 2 つの
/// `Result<関数値, E>` (中断の枠の補助関数 `ksn.res.put/get` が署名ごとに要る)。
const WIDEN_CASES2: [(&str, &str, &str); 3] = [
    (
        "nested",
        r#"fn t.pp() -> ((fn(i64) -> i64 uses [] panics may, i64), i64) uses [] panics never
    ((t.add, 5i64), 1i64)
end t.pp

fn t.main() -> () uses [alloc, io.console.out] panics may
    let (q, m) = t.pp()
    let (_f, n) = q
    t.show(n + m)
end t.main
"#,
        "6\n",
    ),
    (
        "tuplefield",
        r#"type t.S
    p: (fn(i64) -> i64 uses [] panics may, i64)
end t.S

fn t.main() -> () uses [alloc, io.console.out] panics may
    let s = t.S {
        p: (t.add, 5i64)
    }
    let (_f, n) = s.p
    t.show(n)
end t.main
"#,
        "5\n",
    ),
    (
        "suspend",
        r#"fn t.r1() -> Result<fn() -> u64 uses [] panics never, u64> uses [suspend] panics never
    let r: Result<fn() -> u64 uses [] panics never, u64> = Ok(t.quiet)
    std.task.yield_now()
    r
end t.r1

fn t.r2() -> Result<fn() -> u64 uses [io.console.out] panics may, u64> uses [suspend] panics never
    let r: Result<fn() -> u64 uses [io.console.out] panics may, u64> = Ok(t.loud)
    std.task.yield_now()
    r
end t.r2

fn t.go() -> () uses [alloc, io.console.out, suspend] panics may
    let a = match t.r1() {
        Ok(f) => f()
        Err(e) => e
    }
    let b = match t.r2() {
        Ok(f) => f()
        Err(e) => e
    }
    let mut s = std.string.String.new()
    s.push_u64(a + b).unwrap()
    std.io.print_line(s.as_str()).unwrap()
end t.go

fn t.main() -> () uses [alloc, io.console.out, suspend] panics may
    std.task.block_on(fn() -> () capture [] {
        t.go()
    })
end t.main
"#,
        "loud\n3\n",
    ),
];

#[test]
fn fn_values_in_nested_tuples_struct_fields_and_suspended_results_run_on_every_engine() {
    for (name, main, want) in WIDEN_CASES2 {
        let src = format!("{}{}", main, WIDEN_PRELUDE);
        let (code, out, err) = run_everywhere(&format!("icall_widen2_{}", name), &src);
        assert_eq!((code, out.as_str()), (Some(0), want), "{}: {}", name, err);
        assert!(!err.contains("skipped"), "{}: {}", name, err);
    }
}

#[test]
fn narrow_fn_items_in_wide_fn_value_positions_run_on_every_engine() {
    for (name, main, want) in WIDEN_CASES {
        let src = format!("{}{}", main, WIDEN_PRELUDE);
        let (code, out, err) = run_everywhere(&format!("icall_widen_{}", name), &src);
        assert_eq!((code, out.as_str()), (Some(0), want), "{}: {}", name, err);
        assert!(!err.contains("skipped"), "{}: {}", name, err);
    }
}

/// 注釈つきの `let` は注釈の署名に広げた値で枠を持ち、組を返す位置は欄ごとに広げて戻り値の組に組み直す。
#[test]
fn annotated_lets_and_returned_tuples_widen_fn_values_in_the_kir() {
    let pair = "\nfn t.pair() -> (fn(i64) -> i64 uses [] panics may, i64) uses [] panics never\n    (t.add, 5i64)\nend t.pair\n";
    let src = format!("{}{}{}", WIDEN_CASES[0].1, pair, WIDEN_PRELUDE);
    let t = Tmp::new("icall_widen_kir", &src);
    let o = run(&["kir", "t.main"], &t.0);
    assert!(o.status.success() && text(&o.stdout).contains("= bitcast.fn#"), "{}{}", text(&o.stdout), text(&o.stderr));
    let o = run(&["kir", "t.pair"], &t.0);
    let s = text(&o.stdout);
    // 依存の関数 (Wrapping.new など) の `make` は数えない: `t.pair` 自身の本体だけ見る
    let body = s.split("fn t.pair ").nth(1).and_then(|r| r.split("end t.pair").next()).unwrap_or("");
    assert!(o.status.success() && body.contains("= bitcast.fn#") && body.matches("= make(").count() == 2, "{}{}", s, text(&o.stderr));
}
