//! 段 3 の検算器の部品置き場 (設計_改修計画.md の段 3、設計_信頼の変換.md の G12・G13)。
//! `crate::kir` と表 (`effects`・`kir_axioms`) だけに依存し、下ろし・型推論・TAST を参照しない (検算器が検算の対象の実装を信じないため)。
//! `verify` は型と SSA の検査 (`verify_module` / `verify_func`) で、もと `kir.rs` にあったもの。

pub mod arith;
pub mod callgraph;
pub mod depth;
pub mod dom;
pub mod lowered;
pub mod memstats;
pub mod term;
pub mod trust;
pub mod verify;

/// 検算器の閉包 (kverify の各ファイルと、そこから引く kir・effects・kir_axioms・ptrwidth) の `crate::` の参照が、
/// 下ろし (`kir_lower*`)・型推論 (`infer`・`types`・`tast`) などに出ないことを文面で固定する (段 3、設計_信頼の変換.md 3.3)。
/// 試験用の部分 (`#[cfg(test)]` 以降) は見ない。
#[cfg(test)]
mod tests {
    #[test]
    fn verifier_closure_depends_only_on_kir_tables() {
        const ALLOWED: &[&str] = &["kir", "kverify", "effects", "kir_axioms", "ptrwidth"];
        let files: &[(&str, &str)] = &[
            ("kverify/arith.rs", include_str!("arith.rs")),
            ("kverify/callgraph.rs", include_str!("callgraph.rs")),
            ("kverify/depth.rs", include_str!("depth.rs")),
            ("kverify/dom.rs", include_str!("dom.rs")),
            ("kverify/lowered.rs", include_str!("lowered.rs")),
            ("kverify/memstats.rs", include_str!("memstats.rs")),
            ("kverify/term.rs", include_str!("term.rs")),
            ("kverify/trust.rs", include_str!("trust.rs")),
            ("kverify/verify.rs", include_str!("verify.rs")),
            ("kir.rs", include_str!("../kir.rs")),
            ("effects.rs", include_str!("../effects.rs")),
            ("kir_axioms.rs", include_str!("../kir_axioms.rs")),
            ("ptrwidth.rs", include_str!("../ptrwidth.rs")),
        ];
        let mut bad = vec![];
        for (name, src) in files {
            let code = src.split("#[cfg(test)]").next().unwrap();
            for line in code.lines().filter(|l| !l.trim_start().starts_with("//")) {
                let line = line.split("//").next().unwrap();
                let mut rest = line;
                while let Some(p) = rest.find("crate::") {
                    rest = &rest[p + 7..];
                    let heads: Vec<&str> = if let Some(b) = rest.strip_prefix('{') {
                        b.split('}').next().unwrap().split(',').map(|s| s.trim().split("::").next().unwrap()).collect()
                    } else {
                        vec![rest.split(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap()]
                    };
                    bad.extend(heads.into_iter().filter(|h| !h.is_empty() && !ALLOWED.contains(h)).map(|h| format!("{name}: crate::{h}")));
                }
                if line.contains("super::super") {
                    bad.push(format!("{name}: super::super"));
                }
            }
        }
        assert!(bad.is_empty(), "検算器の閉包が許可外の層を参照している: {bad:?}");
    }
}
