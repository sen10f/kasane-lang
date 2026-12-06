//! 段 2a の影の切り替え (docs/plan/実装計画.d/stage2-steps.md の 0.1)。
//! 隠しの `KSN_2A=shadow` で、新しい効果の葉の表 (版 2) の推論を走らせ、関数ごとに
//! `D2A\t<ファイル>\t<鍵>\t<版 2 の葉>\t<出るはずの符号,…>` を stderr に出す。ヘッダ・診断・受理は変えない。
//! 測る間だけの道で文書には出さず、版 2 を既定にするコミット (EF4) で消す (旧い表へ戻す道は残さない)。
//! 段 1b の `KSN_1B` (rule1b.rs) とは別の切り替えで、組み合わせてよい。

use std::sync::OnceLock;

/// `KSN_2A` の値のうち知っているもの。今は `shadow` だけ。
const VALUES: &[&str] = &["shadow"];

fn value() -> &'static str {
    static V: OnceLock<&'static str> = OnceLock::new();
    V.get_or_init(|| parse(&std::env::var("KSN_2A").unwrap_or_default()))
}

fn parse(v: &str) -> &'static str {
    let v = v.trim();
    if v.is_empty() {
        return "";
    }
    match VALUES.iter().find(|x| **x == v) {
        Some(x) => x,
        None => {
            // 打ち間違いで影の行が出ず、0 件と読み違えるのを防ぐ (合否は変えない)。
            eprintln!("KSN_2A: 知らない値 `{}` (使えるのは {})", v, VALUES.join(","));
            ""
        }
    }
}

/// 影の推論を走らせるか (`KSN_2A=shadow`)。
pub fn shadow() -> bool {
    value() == "shadow"
}

/// check のキャッシュの鍵に混ぜる値。切なら空 (鍵は今と同じ)。
pub fn cache_tag() -> &'static str {
    value()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_knows_only_shadow() {
        assert_eq!(parse(""), "");
        assert_eq!(parse(" shadow "), "shadow");
        assert_eq!(parse("on"), "");
    }
}
