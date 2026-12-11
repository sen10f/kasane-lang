//! 検算器 `ksn-verify` (設計_改修計画.md の段 5・決定 39、設計_信頼の変換.md の 2.0.1・3.3)。
//! KIR の定義と文面の読み書き (`kir`)・引く表 (`effects`・`kir_axioms`・`ptrwidth`)・検算の部品 (`verify` ほか) だけからなる、依存なしの別クレート。
//! 下ろし・型推論・TAST・パーサなど ksn の内部 (lexer・parser・types・tast …) と外部のクレートに依らない。
//! 境界は `Cargo.toml` に `[dependencies]` が無いこと (下の試験と `spec/tools/check_all.py` の 7b が固定) で保証する。行数の上限は `tests/kverify_lines.py` が守る。
//! `verify` は型と SSA の検査 (`verify_module` / `verify_func`)。

pub mod arith;
pub mod borrow;
pub mod callgraph;
pub mod depth;
pub mod dom;
pub mod kir;
pub mod kir_axioms;
pub mod kir_intrinsics;
pub mod lowered;
pub mod memstats;
pub mod ptrcheck;
pub mod ptrwidth;
pub mod sha256;
pub mod term;
pub mod trust;
pub mod verify;
// 効果の葉の表。`spec/rules/effects.toml` が `stage0/src/effects.rs` を正本の場所として名指すので、ファイルは動かさずここから取り込む (動かすと規則の一覧の hash が変わり lock が作り直しになる)。
#[path = "../effects.rs"]
pub mod effects;

/// 旧 `stage0/src/kverify/` の名前空間 (`crate::kverify::verify::…`)。呼び手の書き方を変えないための別名。
pub mod kverify {
    pub use crate::{arith, borrow, callgraph, depth, dom, lowered, memstats, ptrcheck, term, trust, verify};
}

/// 閉包に外部・上位のクレートが入らないこと: `Cargo.toml` に依存が 1 本も無い (段 5。以前は `crate::` の頭の許可表で見ていた)。
#[cfg(test)]
mod tests {
    #[test]
    fn crate_has_no_dependencies() {
        let toml = include_str!("Cargo.toml");
        let deps: Vec<&str> = toml
            .lines()
            .skip_while(|l| !l.trim().starts_with("[dependencies]") && !l.trim().starts_with("[dev-dependencies]") && !l.trim().starts_with("[build-dependencies]"))
            .filter(|l| !l.trim().is_empty() && !l.trim().starts_with('#') && !l.trim().starts_with('['))
            .collect();
        assert!(deps.is_empty(), "検算器のクレートに依存がある: {deps:?}");
    }
}
