//! LLVM の `memory(argmem: ..)` の約束の回帰 (Mythos 3 回目の L1)。
//! 値で受けた組 `(&u64, u8)` の中の参照を辿る読みは argmem に入らない。以前は argmem: read を付けて、
//! release のネイティブが誤った値 (0) を出した。インタプリタと release のネイティブの出力が一致することを確かめる。

mod common;

use common::*;
use std::process::Command as Cmd;

#[test]
fn tuple_with_ref_param_is_not_argmem_release_matches_interp() {
    let src = std::fs::read_to_string(root().join("stage0/tests/data/llvm_attrs/argmem_tuple_ref.ksnl")).unwrap();
    let t = Tmp::new("argmem_tuple_run", &src);
    let o = run(&["run"], &t.0);
    let interp_out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "interp: {}", text(&o.stderr));
    let (nt, native, out) = build_native_strict("argmem_tuple_native", &src, true);
    match native {
        Some(exe) => {
            let n = Cmd::new(&exe).current_dir(&nt.0).output().unwrap();
            assert_eq!(text(&n.stdout), interp_out, "release のネイティブがインタプリタと違う (argmem の約束が崩れている)");
        }
        None => assert_native_or_reasoned_skip(&out),
    }
}

/// 段 1c の A1: 属性は構成上の事実 (nounwind) だけ。検算できない noalias・readonly・nonnull・dereferenceable・memory(..) は、
/// 利用者の関数にも std の関数にも付けない (前は名前の前置き・型名・純粋域の推定から付けていた)。
#[test]
fn emitted_ir_has_no_unverified_attributes() {
    for name in ["argmem_tuple_ref", "vec_noalias"] {
        let src = std::fs::read_to_string(root().join(format!("stage0/tests/data/llvm_attrs/{}.ksnl", name))).unwrap();
        let t = Tmp::new(&format!("a1_attrs_{}", name), &src);
        let ll = t.0.join("out.ll");
        let o = run(&["build", "--release", "--emit-llvm", ll.to_str().unwrap()], &t.0);
        assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
        let ir = std::fs::read_to_string(&ll).unwrap();
        let defines: Vec<&str> = ir.lines().filter(|l| l.starts_with("define")).collect();
        assert!(defines.iter().any(|l| l.contains("k.t.")), "利用者の関数の define が無い: {:?}", defines);
        for l in &defines {
            for bad in [" noalias ", " readonly ", " nonnull ", "dereferenceable(", "memory("] {
                assert!(!l.contains(bad), "{}: {} が付いている: {}", name, bad.trim(), l);
            }
        }
    }
}

/// `&mut Vec` / `&Vec` の引数への `noalias` (ヘッダだけ。データの確保は別) が、`push` による再確保を含む更新でも release で正しい。
#[test]
fn vec_header_noalias_release_matches_interp() {
    let src = std::fs::read_to_string(root().join("stage0/tests/data/llvm_attrs/vec_noalias.ksnl")).unwrap();
    let t = Tmp::new("vec_noalias_run", &src);
    let o = run(&["run"], &t.0);
    assert_eq!(o.status.code(), Some(0), "interp: {}", text(&o.stderr));
    let interp_out = text(&o.stdout);
    let (nt, native, out) = build_native_strict("vec_noalias_native", &src, true);
    match native {
        Some(exe) => {
            let n = Cmd::new(&exe).current_dir(&nt.0).output().unwrap();
            assert_eq!(text(&n.stdout), interp_out);
        }
        None => assert_native_or_reasoned_skip(&out),
    }
}
