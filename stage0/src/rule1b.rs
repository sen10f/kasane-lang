//! 段 1b の受理を減らす規則の切り替え (docs/plan/実装計画.d/stage1bc-steps.md の 0.1)。
//! 隠しの `KSN_1B=<規則,…>` で入にする。測る間だけの道で文書には出さず、既定にしたコミットでその規則を `RULES` から消す
//! (既定にした後に旧い挙動へ戻す道は残さない)。全部が切のときは、check の診断・fmt の出力・explain の答えは段 1a と 1 バイトも違わない。
//! 例外は 1 つで、`ksn check --native --json` の W9040 に足す欄 `d3_class`・`d3_row` (1bS。tests/d3_tally.py が切のまま数えるため。
//! 人の読む形と診断の符号・件数は変えない)。

use std::sync::OnceLock;

/// 段 1b の規則の名前。どれも既定は切。d3 は試験の本体を下ろしの根に足すことだけ (D3 のほかは既定。Q10 の判断待ち)。
pub const RULES: &[&str] = &["d3", "c2diag", "noweaken", "divlit", "rn", "constsize"];

/// `KSN_1B` の値を並べ直したもの (知っている名前だけ、重複なし、`RULES` の順)。
fn on() -> &'static [&'static str] {
    static ON: OnceLock<Vec<&'static str>> = OnceLock::new();
    ON.get_or_init(|| parse(&std::env::var("KSN_1B").unwrap_or_default()))
}

fn parse(v: &str) -> Vec<&'static str> {
    let want: Vec<&str> = v.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    for w in &want {
        if !RULES.contains(w) {
            // 打ち間違いで切と入が同じ測定になるのを防ぐ (合否は変えない)。
            eprintln!("KSN_1B: 知らない規則 `{}` (使えるのは {})", w, RULES.join(","));
        }
    }
    RULES.iter().copied().filter(|r| want.contains(r)).collect()
}

/// 規則 `name` が入か。`name` は `RULES` のどれか。
pub fn rule_on(name: &str) -> bool {
    debug_assert!(RULES.contains(&name), "rule1b: 知らない規則 {}", name);
    on().contains(&name)
}

/// check のキャッシュの鍵に混ぜる値 (E0020 と lint の結果が切と入で混ざらないように)。全部が切なら空。
pub fn cache_tag() -> String {
    on().join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_keeps_known_names_in_table_order() {
        assert_eq!(parse(""), Vec::<&str>::new());
        assert_eq!(parse(" rn , rn,divlit,"), vec!["divlit", "rn"]);
        assert_eq!(parse("nope,rn"), vec!["rn"]);
    }
}
