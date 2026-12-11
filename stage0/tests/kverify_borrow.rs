//! 検算器の借用の検算 (所有の注記・`kverify::borrow`) の結合試験。
//! 署名の注記が KIR の文面に出ること、正しいコード (`linear_ok/`) を検算器が 1 件も誤りにしないこと (E9072 を出さない)、
//! `unsound/` の借用の誤りのうち検算器が自力で止める件数の下限 (前段の借用検査・`kir_borrowck` と独立に数える。設計_所有の注記.md 5 章)。
//! 数えは隠しの計測 `KSN_VERIFY_BORROW_PROBE=1` (借用・線形の診断だけが致命のプログラムも下ろし、stderr に `borrow-verify: rejected=..` を出す)。

#![allow(dead_code, unused_imports)]

mod common;

#[path = "common/scratch.rs"]
mod scratch;

use common::*;
use std::fs;
use std::path::{Path, PathBuf};

fn sorted_ksn(sub: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(sub)).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "ksn")).collect();
    v.sort();
    v
}

/// (rejected, checked, no_note, arity_mismatch, ret_lost) と、診断の JSON に E9072 があったか。下ろせなければ None。
fn probe(dir: &Path) -> Option<([usize; 5], bool)> {
    let cache = scratch::Scratch::at(format!("ksn_kvb_cache_{}", std::process::id()));
    let o = run_with_env(&["check", "--json"], dir, &[("KSN_VERIFY_BORROW_PROBE", "1"), ("KSN_CACHE_DIR", cache.to_str().unwrap())]);
    let err = text(&o.stderr);
    let l = err.lines().find_map(|l| l.strip_prefix("borrow-verify: "))?;
    let n: Vec<usize> = l.split_whitespace().filter_map(|w| w.split_once('=')).filter_map(|(_, v)| v.parse().ok()).collect();
    (n.len() >= 5).then(|| ([n[0], n[1], n[2], n[3], n[4]], text(&o.stdout).contains("E9072")))
}

#[test]
fn signature_notes_appear_in_the_kir_text() {
    let src = "fn t.first['a, 'b](a: &'a u32, b: &'b u32) -> &'a u32 uses [] panics never\n    if *a > *b {\n        a\n    } else {\n        a\n    }\nend t.first\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    let x = 1u32\n    let y = 2u32\n    core.mem.drop(t.first(&x, &y))\n    Ok(())\nend t.main\n";
    let t = Tmp::new("kvb_notes", src);
    let o = run_with_env(&["check"], &t.0, &[("KSN_DUMP_KIR", "1")]);
    let err = text(&o.stderr);
    for want in ["own t.first ret 11000 n:a\n", "own t.first p0 10111 n:a - - a - - a:%20&'a%20u32\n", "own t.first p1 00111 n:b - - b - - b:%20&'b%20u32\n", "own t.main ret 00000 -\n"] {
        assert!(err.contains(want), "注記の行が無い: {want:?}\n{}", err.lines().filter(|l| l.starts_with("own t.")).collect::<Vec<_>>().join("\n"));
    }
    let (n, e9072) = probe(&t.0).expect("下ろせる");
    assert_eq!((n[0], e9072), (0, false), "正しい形を検算器が拒んだ");
    assert!(n[1] >= 2, "検算できた関数が少ない: {n:?}");
}

#[test]
fn verifier_never_refuses_correct_code() {
    let files = sorted_ksn("linear_ok");
    let res = par_map(&files, |p| {
        let t = Tmp::new(&format!("kvb_ok_{}", p.file_stem().unwrap().to_string_lossy()), &fs::read_to_string(p).unwrap());
        (p.file_stem().unwrap().to_string_lossy().to_string(), probe(&t.0))
    });
    let (mut checked, mut lowered) = (0, 0);
    let mut bad = vec![];
    for (name, r) in res {
        let Some((n, e)) = r else { continue };
        lowered += 1;
        checked += n[1];
        if n[0] > 0 || e {
            bad.push(name);
        }
    }
    eprintln!("verifier borrow (linear_ok): lowered {lowered}, functions checked {checked}");
    assert!(bad.is_empty(), "検算器が正しいコードを拒んだ (E9072): {bad:?}");
    assert!(lowered >= 160 && checked >= 500, "検算できた数が減った: lowered {lowered} checked {checked}");
}

/// `unsound/` の E3010 / E3030 を期待する借用の誤りのうち、検算器が自力で (前段の診断とは別に) 止める件数の下限。
/// 段ごと (署名の照合 + frozen / 無効化 / 排他) の内訳は `docs/plan/notes/w-own.md` に記録した。
#[test]
fn verifier_stops_borrow_errors_on_its_own_floor() {
    let files: Vec<PathBuf> = sorted_ksn("unsound").into_iter().filter(|p| expect_entries(p).iter().any(|(k, v)| k == "expect" && (v.contains("E3010") || v.contains("E3030")))).collect();
    let expected = files.len();
    let stopped = par_map(&files, |p| {
        let t = Tmp::new(&format!("kvb_uns_{}", p.file_stem().unwrap().to_string_lossy()), &fs::read_to_string(p).unwrap());
        probe(&t.0).is_some_and(|(n, _)| n[0] > 0)
    })
    .into_iter()
    .filter(|b| *b)
    .count();
    eprintln!("verifier borrow (unsound): expected {expected}, stopped on its own {stopped}");
    assert!(expected >= 300, "unsound/ の借用の誤りが {expected} 件に減った");
    assert!(stopped >= 80, "検算器が自力で止める件数が {stopped} 件に減った (下限 80。今 85)");
}

/// 代表: 検算器が止める誤りの形 (別名の可変・戻り値の領域・借用中の move)。
#[test]
fn verifier_stops_representative_errors() {
    let names = ["alias_mut_call_args", "borrow_as_str_then_consume", "boundary_second_arg_lifetime"];
    for n in names {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/unsound").join(format!("{n}.ksn"));
        let t = Tmp::new(&format!("kvb_rep_{n}"), &fs::read_to_string(&p).unwrap());
        let (c, _) = probe(&t.0).unwrap_or_else(|| panic!("{n} が下ろせない"));
        assert!(c[0] > 0, "{n}: 検算器が止めない");
    }
}
