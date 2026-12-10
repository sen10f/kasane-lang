//! 検算器のクレート (`ksn-verify`) が依存なしに自前で持つ書き手・読み手が、もとの依存 (sha2・serde_json) と同じ結果を返すことの照合 (段 5)。

use ksn_verify::kir::{parse_module, print_module, Module};
use sha2::{Digest, Sha256};

#[test]
fn sha256_matches_sha2_crate() {
    let mut data = vec![];
    for n in 0..300usize {
        data.push((n * 7 + 3) as u8);
        let want: String = Sha256::digest(&data).iter().map(|b| format!("{:02x}", b)).collect();
        assert_eq!(ksn_verify::sha256::hex(&data), want, "長さ {}", data.len());
    }
}

const ITEMS: &[&str] = &["", "HOME", "=MY APP_", "a\"b\\c/d", "tab\there\nnl\rcr\u{8}\u{c}", "\u{1}\u{1f}\u{7f}", "日本語 \u{1F600}"];

#[test]
fn scope_line_matches_serde_json() {
    for n in 0..=ITEMS.len() {
        let items: Vec<String> = ITEMS[..n].iter().map(|s| s.to_string()).collect();
        let m = Module { scope: vec![("env.vars".to_string(), items.clone())], ..Default::default() };
        let text = print_module(&m);
        let want = format!("scope env.vars {}\n", serde_json::to_string(&items).unwrap());
        assert!(text.contains(&want), "{text}");
        assert_eq!(parse_module(&text).unwrap().scope, m.scope);
    }
}

#[test]
fn scope_reader_accepts_what_serde_json_accepts() {
    let body = |j: &str| format!("kir 2\n\nscope leaf {j}\n");
    for j in [r#" [ "a" , "b" ] "#, r#"["é😀\/"]"#, "[]", "[ ]"] {
        let want: Vec<String> = serde_json::from_str(j.trim()).unwrap();
        assert_eq!(parse_module(&body(j)).unwrap().scope, vec![("leaf".to_string(), want)], "{j}");
    }
    for j in [r#"["a",]"#, r#"[1]"#, r#"["\ud83d"]"#, "[\"a\nb\"]", r#"["a"] x"#, r#"{"a":1}"#, r#"["\x"]"#] {
        assert!(serde_json::from_str::<Vec<String>>(j).is_err(), "{j}");
        assert!(parse_module(&body(j)).is_err(), "{j}");
    }
}
