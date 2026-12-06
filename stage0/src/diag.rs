//! panic と入口の Err の書き出しの上限 (段 1c の PL1。形は docs/decisions/README.md の 2 章の PL0)。
//! 1 回の実行で書き出す診断は 1 件・文言は逃がした後で 256 バイトまで。VM・木走査はここを通し、ネイティブは kir_rt.c の
//! `ksn_rt_diag_*` が同じ規則で書く (PL2)。`ksn test` は試験 1 本を 1 回の実行と数え、失敗の理由に `escape_cap` を掛ける。
//! DAP (`ksn debug`) は外す。
use std::sync::atomic::{AtomicBool, Ordering};

/// 文言の上限 (逃がした後のバイト数)。
pub const CAP: usize = 256;
/// 上限を超えたときに付ける印。
pub const TRUNCATED: &str = " ...[truncated]";
/// 2 件目以降の診断の固定の 1 行。
pub const SUPPRESSED: &str = "panic: (a further panic or error message was suppressed)";

static USED: AtomicBool = AtomicBool::new(false);

/// 逃がす文字か (制御文字・DEL・C1・bidi・ゼロ幅)。
fn must_escape(c: char) -> bool {
    let u = c as u32;
    u < 0x20 || u == 0x7f || (0x80..=0x9f).contains(&u) || matches!(u, 0x061c | 0x200b..=0x200f | 0x202a..=0x202e | 0x2060 | 0x2066..=0x2069 | 0xfeff)
}

/// 文言を逃がし、256 バイトで切る。逃がしは 1 バイトごとに `\xNN` (不正な UTF-8 も)。切るのは文字 (逃がしの 4 文字を含む) の境目。
pub fn escape_cap(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.utf8_chunks() {
        let mut pieces: Vec<String> = chunk.valid().chars().map(|c| if must_escape(c) { hex(c.encode_utf8(&mut [0u8; 4]).as_bytes()) } else { c.to_string() }).collect();
        pieces.extend(chunk.invalid().iter().map(|b| hex(&[*b])));
        for p in pieces {
            if out.len() + p.len() > CAP {
                out.push_str(TRUNCATED);
                return out;
            }
            out.push_str(&p);
        }
    }
    out
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("\\x{:02x}", x)).collect()
}

fn line_in(used: &AtomicBool, kind: &str, body: &[u8]) -> String {
    if used.swap(true, Ordering::SeqCst) {
        return SUPPRESSED.to_string();
    }
    format!("{}: {}", kind, escape_cap(body))
}

/// stderr へ 1 行書く: 1 回の実行の最初の診断なら `<kind>: <逃がした文言>`、2 件目以降なら固定の行。
pub fn report(kind: &str, body: &[u8]) {
    let l = line_in(&USED, kind, body);
    let _ = crate::kir_exec::write_fd(2, format!("{}\n", l).as_bytes());
}

/// `eprint` でためた panic の文面 (`panic: ...\n` の形) を 1 件として書く。頭の `panic: ` と末尾の改行は除いて数える。
pub fn report_buffered(buf: &[u8]) {
    if buf.is_empty() {
        return;
    }
    let b = buf.strip_suffix(b"\n").unwrap_or(buf);
    report("panic", b.strip_prefix(b"panic: ").unwrap_or(b));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_and_caps() {
        assert_eq!(escape_cap(b"plain ascii"), "plain ascii");
        assert_eq!(escape_cap("日本語".as_bytes()), "日本語");
        assert_eq!(escape_cap(b"a\nb\x1b[31m\x7f"), "a\\x0ab\\x1b[31m\\x7f");
        assert_eq!(escape_cap(b"\xff\xfeok"), "\\xff\\xfeok");
        assert_eq!(escape_cap("x\u{202e}y\u{200b}".as_bytes()), "x\\xe2\\x80\\xaey\\xe2\\x80\\x8b");
        assert_eq!(escape_cap("\u{85}".as_bytes()), "\\xc2\\x85");
        assert_eq!(escape_cap("a".repeat(300).as_bytes()), format!("{}{}", "a".repeat(256), TRUNCATED));
        assert_eq!(escape_cap("a".repeat(256).as_bytes()), "a".repeat(256));
        // 3 バイトの文字は割らない
        assert_eq!(escape_cap(format!("{}日", "a".repeat(255)).as_bytes()), format!("{}{}", "a".repeat(255), TRUNCATED));
        // 逃がしの 4 文字も割らない
        assert_eq!(escape_cap(format!("{}\n", "a".repeat(254)).as_bytes()), format!("{}{}", "a".repeat(254), TRUNCATED));
    }

    #[test]
    fn only_the_first_diagnostic_is_written() {
        let used = AtomicBool::new(false);
        assert_eq!(line_in(&used, "panic", b"one"), "panic: one");
        assert_eq!(line_in(&used, "Error", b"two"), SUPPRESSED);
    }
}
