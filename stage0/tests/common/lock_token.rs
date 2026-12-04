//! G1: `ksn lock --diff` が依存ごとに出す承認のトークン `依存@<8 桁の 16 進>` を取り出す (試験の補助)。

/// `--diff` の出力の `ksn lock --accept <dep>@<8 桁>` のトークンを、出た順に返す (`<token>` の案内の文面は除く)。
#[allow(dead_code)]
pub fn tokens(out: &str) -> Vec<String> {
    // 外の環境の `CLICOLOR_FORCE` で色が付いても取り出せるよう、SGR の色の符号 (`ESC [ … m`) を除く。
    let mut plain = String::new();
    let mut it = out.split('\u{1b}');
    plain.push_str(it.next().unwrap_or(""));
    for p in it {
        plain.push_str(p.strip_prefix('[').and_then(|q| q.find('m').map(|m| &q[m + 1..])).unwrap_or(p));
    }
    plain
        .lines().filter_map(|l| l.split("ksn lock --accept ").nth(1)).filter_map(|t| t.split_whitespace().next()).map(|t| t.trim_end_matches(['`', '.', ',', ')']).to_string()).filter(|t| t.split_once('@').is_some_and(|(_, h)| h.len() == 8 && h.bytes().all(|b| b.is_ascii_hexdigit()))).collect()
}

/// 依存 `dep` のトークン。
#[allow(dead_code)]
pub fn token(out: &str, dep: &str) -> Option<String> {
    tokens(out).into_iter().find(|t| t.split('@').next() == Some(dep))
}
