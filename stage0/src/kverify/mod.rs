//! 段 3 の検算器の部品置き場 (設計_改修計画.md の段 3、設計_信頼の変換.md の G12・G13)。
//! `crate::kir` だけに依存し、下ろし・型推論・TAST を参照しない (検算器が検算の対象の実装を信じないため)。

pub mod callgraph;
pub mod depth;
pub mod dom;
pub mod lowered;
pub mod memstats;
pub mod term;
