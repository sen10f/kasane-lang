//! `ksn fmt` (stage0): 機械的に直せる正規形違反を直す。Python 参照実装 ksn/fmt.py の移植。

use regex::Regex;

use crate::lexer::{self, Tok};
use crate::program::load_file;
use crate::types::ALLOC_ALIASES;
use std::collections::HashSet;

const DERIVE_ORDER: &[&str] = &["Debug", "Clone", "Copy", "TryClone", "Drop", "PartialEq", "Eq", "PartialOrd", "Ord", "Hash", "From", "Variants", "ToJson", "FromJson"];

pub fn mechanical(text: &str) -> Vec<String> {
    // 単独の CR は触らない (文字列の中の CR を改行に変えて意味を変えない。CR は check が誤りにする)。
    let t = text.replace("\r\n", "\n");
    let mut out: Vec<String> = vec![];
    for l in t.split('\n') {
        let mut l = l.trim_end_matches(|c| c == ' ' || c == '\t').to_string();
        let tabs = l.chars().take_while(|c| *c == '\t').count();
        if tabs > 0 {
            l = format!("{}{}", "    ".repeat(tabs), &l[tabs..]);
        }
        out.push(l);
    }
    while out.last().map_or(false, |l| l.is_empty()) {
        out.pop();
    }
    out
}

/// 前後条件の継続行 (ヘッダの直後の `  pre ..` / `  post ..`) を正規形にする (設計_証明の導入 2.5): `&&` は 1 行 1 項に割り、
/// 定数は右、原子どうしでは `>`・`>=` を `<`・`<=` に向きをそろえ、`pre` を `post` の前に並べる。読めない式は触らない (検査が誤りにする)。
fn canon_contracts(lines: &mut Vec<String>) {
    let mut i = 0;
    while i < lines.len() {
        if !lines[i].starts_with("fn ") {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        let mut pre: Vec<String> = vec![];
        let mut post: Vec<String> = vec![];
        let mut ok = true;
        while j < lines.len() {
            let Some((kw, text)) = crate::contract::split_line(&lines[j]) else { break };
            let terms = lexer::lex(&format!("{text}\n")).ok().and_then(|t| crate::parser::parse_expr_line(t).ok()).and_then(|e| crate::contract::terms_of(&e, kw == "post").ok());
            match terms {
                Some(ts) => (if kw == "pre" { &mut pre } else { &mut post }).extend(ts.iter().map(|t| format!("  {kw} {}", t.text()))),
                None => ok = false,
            }
            j += 1;
        }
        if ok && j > i + 1 {
            pre.extend(post);
            let n = pre.len();
            lines.splice(i + 1..j, pre);
            i += n;
        }
        i += 1;
    }
}

/// 行末にだけ付く印 (`;` と match の腕の末尾の `,`) を消してから整形する (`ksn fmt` の先頭。
/// 設計_書き方は1通り.md 12 章)。`check` は従来どおり E0040 / E0049 (書き方の揺れなので E0020) で拒む。
/// 見つけ方も消し方も `ksn fix` の同じコードの修正と同じ (rustisms::scan と fixes::fixes_for)。
/// `;` は文字列の中・`[x; n]` のものは行末ではない、`,` は `=>` の無い行 (呼び出しの引数・
/// 構造体リテラル・タプル・配列・複数行の引数リスト) は腕の末尾ではない (rustisms が見ない) ので触らない。
pub fn strip_line_marks(text: &str, codes: &[&str]) -> String {
    let mut lines: Vec<String> = text.split('\n').map(String::from).collect();
    for code in codes {
        let hits: Vec<_> = crate::rustisms::scan(&lines.join("\n")).into_iter().filter(|h| h.code == *code).collect();
        if hits.is_empty() {
            continue;
        }
        for h in hits {
            for f in crate::fixes::fixes_for(h.code, &h.msg, "", h.line, h.col, &lines.clone()) {
                let chars: Vec<char> = lines[f.line - 1].chars().collect();
                let (a, b) = (f.col - 1, (f.end_col - 1).min(chars.len()));
                lines[f.line - 1] = chars[..a].iter().chain(chars[b..].iter()).collect::<String>().trim_end().to_string();
            }
        }
    }
    lines.join("\n")
}

/// cli 側の簡易整形 (構文エラーのファイル用): 連続する空行も1行にまとめる。
pub fn mechanical_collapse(text: &str) -> String {
    let lines = mechanical(text);
    let mut res: Vec<String> = vec![];
    for l in lines {
        if l.is_empty() && res.last().map_or(false, |x| x.is_empty()) {
            continue;
        }
        res.push(l);
    }
    res.join("\n") + "\n"
}

/// 名前の参照形 (3.3): ヘッダでは FQN、本体では import 済みモジュールの短縮形が正規形。
#[derive(Clone, Copy, PartialEq)]
enum Ctx {
    Header,
    Body,
}

struct Imp {
    tail: String,
    full: Vec<String>,
}

#[derive(Default)]
struct Refs {
    /// 本体 (正規形では短縮形) から参照された import の末尾名。
    body: HashSet<String>,
    /// ヘッダから参照された import の末尾名 (短縮形・FQN どちらでも)。
    header: HashSet<String>,
}

/// 固定の正規表現は 1 回だけコンパイルする (行ごとに呼ばれる関数の中で毎回作らない)。
macro_rules! cached_re {
    ($p:expr) => {{
        static R: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
        R.get_or_init(|| Regex::new($p).unwrap())
    }};
}

fn name_tok(t: &Tok) -> bool {
    matches!(t.kind, "ident" | "upper" | "prim") || (t.kind == "kw" && matches!(t.text.as_str(), "self" | "Self"))
}

/// `a.b.c` の形の名前 (トークン列の区間と各成分)。直前が `.` のもの (メソッド連鎖) は含めない。
fn chains(toks: &[Tok]) -> Vec<(usize, usize, Vec<String>)> {
    let mut out = vec![];
    let mut i = 0;
    while i < toks.len() {
        if !name_tok(&toks[i]) {
            i += 1;
            continue;
        }
        let after_dot = i > 0 && toks[i - 1].kind == "op" && toks[i - 1].text == ".";
        let mut j = i;
        let mut segs = vec![toks[i].text.clone()];
        while j + 2 < toks.len()
            && toks[j + 1].kind == "op"
            && toks[j + 1].text == "."
            && toks[j + 1].col == toks[j].col + toks[j].text.chars().count()
            && name_tok(&toks[j + 2])
            && toks[j + 2].col == toks[j + 1].col + 1
        {
            segs.push(toks[j + 2].text.clone());
            j += 2;
        }
        if !after_dot {
            out.push((i, j + 1, segs));
        }
        i = j + 1;
    }
    out
}

/// `uses [..]` の角括弧の中 (効果名。モジュール名ではない) のトークン。
fn effect_tokens(toks: &[Tok]) -> HashSet<usize> {
    let mut out = HashSet::new();
    let mut i = 0;
    while i + 1 < toks.len() {
        if toks[i].kind == "kw" && toks[i].text == "uses" && toks[i + 1].text == "[" {
            let mut depth = 0;
            let mut j = i + 1;
            while j < toks.len() {
                match toks[j].text.as_str() {
                    "[" => depth += 1,
                    "]" => depth -= 1,
                    _ => {}
                }
                out.insert(j);
                if depth == 0 {
                    break;
                }
                j += 1;
            }
            i = j;
        }
        i += 1;
    }
    out
}

fn lex_line(line: &str) -> Option<Vec<Tok>> {
    if line.trim_start().starts_with("//") {
        return None;
    }
    lexer::lex(&format!("{}\n", line)).ok()
}

/// 1行の名前を正規形にする。`mode_at` はトークン位置ごとの文脈 (定数の `=` の前後で変わる)。
fn rewrite_line(line: &str, header: bool, imps: &[Imp], keep: &HashSet<String>, refs: &mut Refs) -> String {
    let Some(toks) = lex_line(line) else { return line.to_string() };
    let eff = effect_tokens(&toks);
    let eq = toks.iter().position(|t| t.kind == "op" && t.text == "=");
    let const_like = header && matches!(toks.first(), Some(t) if t.kind == "kw" && matches!(t.text.as_str(), "const" | "static"));
    // 定義名 (行頭キーワードの直後) は参照ではない。
    let skip_name = header
        && matches!(toks.first(), Some(t) if t.kind == "kw"
            && matches!(t.text.as_str(), "fn" | "type" | "enum" | "trait" | "const" | "static" | "extern" | "test"));
    let mut reps: Vec<(usize, usize, String)> = vec![];
    for (a, _, segs) in chains(&toks) {
        if eff.contains(&a) || (skip_name && a == 1) || segs.len() < 2 {
            continue;
        }
        let ctx = if const_like && eq.map_or(false, |e| a > e) {
            Ctx::Body
        } else if header {
            Ctx::Header
        } else {
            Ctx::Body
        };
        let by_tail = imps.iter().find(|m| m.tail == segs[0]);
        let col0 = toks[a].col - 1;
        let len0 = segs[0].chars().count();
        match ctx {
            Ctx::Header => {
                if let Some(m) = by_tail {
                    if !keep.contains(&segs[0]) {
                        refs.header.insert(m.tail.clone());
                        reps.push((col0, col0 + len0, m.full.join(".")));
                    }
                } else if let Some(m) = imps.iter().find(|m| segs.len() > m.full.len() && segs[..m.full.len()] == m.full[..]) {
                    refs.header.insert(m.tail.clone());
                }
            }
            Ctx::Body => {
                if let Some(m) = by_tail {
                    refs.body.insert(m.tail.clone());
                } else if let Some(m) = imps
                    .iter()
                    .filter(|m| segs.len() > m.full.len() && segs[..m.full.len()] == m.full[..])
                    .max_by_key(|m| m.full.len())
                {
                    refs.body.insert(m.tail.clone());
                    if !keep.contains(&segs[0]) {
                        let end_tok = a + 2 * (m.full.len() - 1);
                        let end = toks[end_tok].col - 1 + toks[end_tok].text.chars().count();
                        reps.push((col0, end, m.tail.clone()));
                    }
                }
            }
        }
    }
    if reps.is_empty() {
        return line.to_string();
    }
    let mut chars: Vec<char> = line.chars().collect();
    reps.sort_by(|x, y| y.0.cmp(&x.0));
    for (s, e, r) in reps {
        chars.splice(s..e, r.chars());
    }
    chars.into_iter().collect()
}

/// 本体で局所束縛と衝突しうる先頭成分 (単独で現れる識別子)。これらで始まる FQN は短縮しない。
fn isolated_idents(lines: &[String]) -> HashSet<String> {
    let mut out = HashSet::new();
    for l in lines {
        let Some(toks) = lex_line(l) else { continue };
        for (i, t) in toks.iter().enumerate() {
            if t.kind != "ident" {
                continue;
            }
            let dot_before = i > 0 && toks[i - 1].kind == "op" && toks[i - 1].text == ".";
            let dot_after = toks.get(i + 1).map_or(false, |n| n.kind == "op" && n.text == "." && n.col == t.col + t.text.chars().count());
            if !dot_before && !dot_after {
                out.insert(t.text.clone());
            }
        }
    }
    out
}

fn fix_derive(header: &str) -> String {
    let re = cached_re!(r"derive \[([^\]]*)\]");
    let Some(m) = re.captures(header) else { return header.to_string() };
    let mut names: Vec<String> = m[1].split(',').map(|x| x.trim().to_string()).collect();
    names.sort_by_key(|n| DERIVE_ORDER.iter().position(|x| x == n).unwrap_or(99));
    let whole = m.get(0).unwrap();
    format!("{}derive [{}]{}", &header[..whole.start()], names.join(", "), &header[whole.end()..])
}

/// `uses [..]`・`capture [..]`・`requires ..`・境界 `A + B` の並びを正規形にする (lint.rs の `order` と同じ規則)。
fn fix_lists(line: &str) -> String {
    if line.trim_start().starts_with("//") {
        return line.to_string();
    }
    // 文字列を含む行は、リテラルの中身を伏せた行で並べ直す (中身は書き換えない)。
    if line.contains('"') {
        return on_masked(line, fix_lists_core);
    }
    fix_lists_core(line)
}

fn fix_lists_core(line: &str) -> String {
    let mut l = line.to_string();
    // ヘッダの `stack N`・`depth M`・`heap K` は、この順 (正規形) に並べる。
    if l.trim_start().starts_with("fn ") {
        let rank = |k: &str| ["stack", "depth", "heap"].iter().position(|x| *x == k);
        let toks: Vec<&str> = l.split(' ').collect();
        if let Some(s0) = toks.iter().position(|t| rank(t).is_some()) {
            let mut e = s0;
            while e + 1 < toks.len() && rank(toks[e]).is_some() && !toks[e + 1].is_empty() && toks[e + 1].chars().all(|c| c.is_ascii_digit() || c == '_') {
                e += 2;
            }
            let mut pairs: Vec<(&str, &str)> = toks[s0..e].chunks(2).map(|c| (c[0], c[1])).collect();
            pairs.sort_by_key(|(k, _)| rank(k));
            if pairs.len() > 1 {
                let mid: Vec<String> = pairs.iter().map(|(k, n)| format!("{} {}", k, n)).collect();
                let mut out: Vec<String> = toks[..s0].iter().map(|t| t.to_string()).collect();
                out.push(mid.join(" "));
                out.extend(toks[e..].iter().map(|t| t.to_string()));
                l = out.join(" ");
            }
        }
    }
    // uses: 具体の効果 (小文字始まり) をバイト順、効果変数 (大文字始まり) は元の順で後ろ。
    let mut from = 0;
    while let Some(p) = l[from..].find("uses [") {
        let open = from + p + 5;
        let inner = crate::lint::bracket(&l, open);
        let els = crate::lint::split_top(&inner, ',');
        let mut conc: Vec<String> = els.iter().filter(|e| e.chars().next().map_or(false, |c| c.is_lowercase())).cloned().collect();
        let var: Vec<String> = els.iter().filter(|e| e.chars().next().map_or(false, |c| c.is_uppercase())).cloned().collect();
        conc.sort();
        conc.extend(var);
        if conc.len() == els.len() && conc != els {
            l = format!("{}{}{}", &l[..open + 1], conc.join(", "), &l[open + 1 + inner.len()..]);
        }
        from = open + 1;
    }
    // capture: 名前 (`&` `&mut ` `move ` を除いた) の順。
    if let Some(p) = l.find("capture [") {
        let open = p + 8;
        let inner = crate::lint::bracket(&l, open);
        let els = crate::lint::split_top(&inner, ',');
        let key = |c: &String| -> String {
            for pre in ["&mut ", "&", "move "] {
                if let Some(r) = c.strip_prefix(pre) {
                    return r.to_string();
                }
            }
            c.clone()
        };
        let mut sorted = els.clone();
        sorted.sort_by_key(|c| key(c));
        if sorted != els {
            l = format!("{}{}{}", &l[..open + 1], sorted.join(", "), &l[open + 1 + inner.len()..]);
        }
    }
    // trait の requires (行末、`pub` が付くことがある)。
    if l.starts_with("trait ") {
        if let Some(p) = l.find(" requires ") {
            let rest = &l[p + 10..];
            let (body, tail) = match rest.strip_suffix(" pub") {
                Some(b) => (b, " pub"),
                None => (rest, ""),
            };
            let rs = crate::lint::split_top(body, ',');
            let mut sorted = rs.clone();
            sorted.sort();
            if sorted != rs {
                l = format!("{} requires {}{}", &l[..p], sorted.join(", "), tail);
            }
        }
    }
    // 境界の `+` の並び (`linear` が先、通常は名前順、ライフタイムは最後)。
    let gen_open = if l.starts_with("impl[") {
        Some(4)
    } else {
        cached_re!(r"^(?:fn|type|enum|trait)\s+[A-Za-z0-9_.]+\[").find(&l).map(|m| m.end() - 1)
    };
    if let Some(open) = gen_open {
        let gen = crate::lint::bracket(&l, open);
        let ents = crate::lint::split_top(&gen, ',');
        let mut changed = false;
        let fixed: Vec<String> = ents
            .iter()
            .map(|ent| {
                let Some((name, b)) = ent.split_once(':') else { return ent.clone() };
                let bound = b.trim();
                if bound == "uses" || bound == "panics" || !crate::lint::strip_args(bound).contains('+') {
                    return ent.clone();
                }
                let parts: Vec<String> = crate::lint::split_top(bound, '+').iter().map(|p| p.trim().to_string()).collect();
                let rank = |p: &String| -> (u8, String) {
                    if p == "linear" {
                        (0, String::new())
                    } else if p.starts_with('\'') {
                        (2, p.clone())
                    } else {
                        (1, p.clone())
                    }
                };
                let mut sorted = parts.clone();
                sorted.sort_by_key(|p| rank(p));
                if sorted != parts {
                    changed = true;
                }
                format!("{}: {}", name, sorted.join(" + "))
            })
            .collect();
        if changed {
            l = format!("{}{}{}", &l[..open + 1], fixed.join(", "), &l[open + 1 + gen.len()..]);
        }
    }
    l
}

/// `import a.b` のモジュール `a.b` (または短縮形 `b`) が `import` 行以外で `a.b.X` / `b.X` として使われているか。
fn module_used(lines: &[String], full: &str) -> bool {
    let tail = full.rsplit('.').next().unwrap_or(full);
    for l in lines {
        if l.starts_with("import ") {
            continue;
        }
        let cs: Vec<char> = l.chars().collect();
        for pat in [full, tail] {
            let p: Vec<char> = pat.chars().chain(std::iter::once('.')).collect();
            let mut i = 0;
            while i + p.len() <= cs.len() {
                if cs[i..i + p.len()] == p[..] && (i == 0 || !(is_alloc_id_char(cs[i - 1]) || cs[i - 1] == '.')) {
                    return true;
                }
                i += 1;
            }
        }
    }
    false
}

/// 文字が識別子の構成文字か。
fn is_alloc_id_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `<...>` / `(...)` / `[...]` の中を、深さ 1 のカンマで分割したトップレベルの実引数を返す。
/// 閉じ括弧が見つからなければ None。文字列リテラルの中は分割しない。
fn parse_group_args(chars: &[char], start: usize) -> Option<(Vec<String>, usize)> {
    let open = chars[start];
    let close = match open { '<' => '>', '(' => ')', '[' => ']', _ => return None };
    let mut depth = 1u32;
    let mut i = start + 1;
    let mut cur: Vec<char> = vec![];
    let mut args: Vec<String> = vec![];
    let mut in_str = false;
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            cur.push(c);
            if c == '"' {
                in_str = false;
            } else if c == '\\' && i + 1 < chars.len() {
                cur.push(chars[i + 1]);
                i += 1;
            }
            i += 1;
            continue;
        }
        match c {
            '"' => {
                in_str = true;
                cur.push(c);
            }
            '<' | '[' | '(' => {
                depth += 1;
                cur.push(c);
            }
            c if c == close => {
                depth -= 1;
                if depth == 0 {
                    args.push(cur.iter().collect());
                    return Some((args.into_iter().filter(|s| !s.trim().is_empty()).collect(), i + 1));
                }
                cur.push(c);
            }
            '>' | ']' | ')' => {
                // 閉じ括弧の種類に関わらず深さを下げる（`dyn T<[], never>` のように
                // `<` の中に `[]` が入る場合に、外側の `>` で深さが 0 にならずパースが
                // 失敗するのを防ぐ）。
                depth = depth.saturating_sub(1);
                cur.push(c);
            }
            ',' if depth == 1 => {
                args.push(cur.iter().collect());
                cur.clear();
            }
            _ => cur.push(c),
        }
        i += 1;
    }
    None
}

/// `alloc.x.Y<実引数>` がデフォルト確保器 (`std.alloc.System`) を短縮して書ける形なら、
/// `std.x.Y<非アロケータ実引数>` を返す。アロケータ引数が省略済みか、明示的に `System` なら短縮する。
fn short_type_args(std: &str, total: usize, args: &[String]) -> Option<String> {
    let last_is_system = args.last().map_or(false, |a| a.trim() == "std.alloc.System");
    // デフォルト確保器 (`std.alloc.System`) を明示した長い形式のみを短縮する。
    // アロケータを省略した `alloc.x.Y<T>` は型引数の数が足りず検査エラーになるため、
    // そのままにしておき、検査器がエラーを報告できるようにする（無効なプログラムを有効にしない）。
    if !(args.len() == total && last_is_system) {
        return None;
    }
    let non_sys: Vec<String> = args.iter().take(total.saturating_sub(1)).map(|a| a.trim().to_string()).collect();
    if non_sys.is_empty() {
        Some(std.to_string())
    } else {
        Some(format!("{}<{}>", std, non_sys.join(", ")))
    }
}

/// デフォルト確保器 (`std.alloc.System`) を短い型名に書き換える。
/// `alloc.vec.Vec<u8, std.alloc.System>` → `std.vec.Vec<u8>`、
/// `alloc.vec.Vec.new(std.alloc.SYSTEM)` → `std.vec.Vec.new()`、
/// アロケータが非 System (`alloc.vec.Vec<T, A>` など) や、コンストラクタ以外の
/// アロケータ取る関数 (`from_str` など)はそのままにする。文字列リテラルの中は触らない。
/// `alloc.vec.Vec.new()`（アロケータなし）は短縮せず、検査器が E2001 を報告できるようにする。
/// 入れ子のジェネリクスに対しては、書き換えた後でもう一度走査する。
fn rewrite_alloc(line: &str) -> String {
    // 別名はすべて ASCII の `alloc.` で始まるので、それが無い行は書き換わらない (整形の時間の大半がここだった)。
    debug_assert!(ALLOC_ALIASES.iter().all(|(_, a, _)| a.starts_with("alloc.") && a.is_ascii()));
    if !line.contains("alloc.") {
        return line.to_string();
    }
    let chars: Vec<char> = line.chars().collect();
    let n = chars.len();
    let mut out: Vec<char> = vec![];
    let mut i = 0;
    while i < n {
        if chars[i] == '"' {
            out.push('"');
            i += 1;
            while i < n && chars[i] != '"' {
                if chars[i] == '\\' && i + 1 < n {
                    out.push('\\');
                    out.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
                out.push(chars[i]);
                i += 1;
            }
            if i < n {
                out.push('"');
                i += 1;
            }
            continue;
        }
        let cand = ALLOC_ALIASES.iter().find(|(_, alloc, _)| {
            let al = alloc.len(); // ASCII なのでバイト数 = 文字数
            i + al <= n
                && chars[i..i + al].iter().copied().eq(alloc.chars())
                && (i == 0 || !is_alloc_id_char(chars[i - 1]))
                && (i + al == n || !is_alloc_id_char(chars[i + al]))
        });
        let Some((std, alloc, total)) = cand else {
            out.push(chars[i]);
            i += 1;
            continue;
        };
        let alloc_len = alloc.chars().count();
        let after = i + alloc_len;
        let mut replaced = false;
        // 型実引数 `alloc.x.Y<...>`
        if after < n && chars[after] == '<' {
            if let Some((args, end)) = parse_group_args(&chars, after) {
                if let Some(short) = short_type_args(std, *total, &args) {
                    out.extend(short.chars());
                    i = end;
                    replaced = true;
                }
            }
        }
        // コンストラクタ呼び出し `alloc.x.Y.<ctor>(std.alloc.SYSTEM, ..)` または裸の `alloc.x.Y.<ctor>`
        // (`<ctor>` は `alloc_ctor_takes_allocator_first` でアロケータを第1パラメータに取るもの。
        // `alloc.x.Y.<ctor>()`（アロケータなし）や `alloc.x.Y.<ctor>(A)`（非 System）はそのままにして、
        // 検査器が E2001 を報告できるようにする（無効なプログラムを有効にしない）)。
        if !replaced && after + 1 <= n && chars[after] == '.' {
            let mut q = after + 1;
            let ctor_start = q;
            while q < n && is_alloc_id_char(chars[q]) {
                q += 1;
            }
            let ctor: String = chars[ctor_start..q].iter().collect();
            if crate::types::alloc_ctor_takes_allocator_first(alloc, &ctor) {
                let mut p = q;
                let mut targs: Vec<String> = vec![];
                if p < n && chars[p] == '<' {
                    if let Some((ts, end)) = parse_group_args(&chars, p) {
                        targs = ts;
                        p = end;
                    }
                }
                if p < n && chars[p] == '(' {
                    if let Some((rargs, end)) = parse_group_args(&chars, p) {
                        let is_system = !rargs.is_empty() && rargs[0].trim() == "std.alloc.SYSTEM";
                        if is_system {
                            let t = if targs.is_empty() {
                                String::new()
                            } else {
                                format!("<{}>", targs.iter().map(|a| a.trim()).collect::<Vec<_>>().join(", "))
                            };
                            let aargs = rargs[1..].iter().map(|a| a.trim()).collect::<Vec<_>>().join(", ");
                            out.extend(format!("{}.{}{}({})", std, ctor, t, aargs).chars());
                            i = end;
                            replaced = true;
                        }
                    }
                } else if p == n || chars[p] == ' ' || chars[p] == '\t' || chars[p] == ',' || chars[p] == ';' || chars[p] == ')' || chars[p] == '>' {
                    // 裸の `alloc.x.Y.<ctor>` 参照。ただし `end <修飾名>.<ctor>` は定義の終端で、ヘッダと揃える必要があるため
                    // 短縮しない。
                    let is_end_def = i >= 4 && chars[i - 4..i].iter().copied().eq("end ".chars()); // i は文字の位置 (バイトではない)
                    if !is_end_def {
                        let t = if targs.is_empty() { String::new() } else { format!("<{}>", targs.iter().map(|a| a.trim()).collect::<Vec<_>>().join(", ")) };
                        out.extend(format!("{}.{}{}", std, ctor, t).chars());
                        i = p;
                        replaced = true;
                    }
                }
            }
        }
        // 裸の型参照 `alloc.x.Y`（型実引数なし、メソッド呼び出しなし）→ `std.x.Y`。
        // アロケータをすべて省略しても有効な型（`total == 1`、現在は `std.string.String` のみ）だけを短縮する。
        if !replaced {
            let is_bare_type = after == n || matches!(chars[after], ' ' | '\t' | ',' | '>' | ';' | ')');
            if is_bare_type && *total == 1 {
                out.extend(std.chars());
                i = after;
                replaced = true;
            }
        }
        if !replaced {
            out.extend(alloc.chars());
            i = after;
        }
    }
    let res: String = out.into_iter().collect();
    // 入れ子のジェネリクス (`alloc.vec.Vec<alloc.string.String<std.alloc.System>>` など) に対しては、
    // 一回の走査では内側まで届かないので、変化がなくなるまで繰り返す。
    if res != line {
        rewrite_alloc(&res)
    } else {
        res
    }
}

/// 1 行の中のトークンの間隔 (spacing.rs の表) に加えて、デフォルト確保器の短縮名書き換えを行う。
fn canon_line_with_alloc(line: &str) -> String {
    rewrite_alloc(&fix_lists(&crate::spacing::canon_line(&crate::canon::numbers_line(line))))
}
/// `(行, 列, 値あり)` を集める。値なしの `return` は `()` に、値ありは `return ` を外す。
fn tail_returns(v: &crate::parser::V, unit: bool, out: &mut Vec<(usize, usize, bool)>) {
    use crate::parser::V;
    let V::Node(kind, ch, pos, _) = v else { return };
    match *kind {
        "Block" => {
            if let Some(V::L(stmts)) = ch.first() {
                if let Some(V::Node("ExprStmt", e, _, _)) = stmts.last() {
                    if let Some(x) = e.first() {
                        tail_returns(x, unit, out);
                    }
                }
            }
        }
        "Return" => {
            let (l, c) = crate::parser::unpack_pos(*pos);
            let has = !matches!(ch.first(), Some(V::Nil) | None);
            // 値のない `return` は、戻り値が `()` の関数だけ `()` に直す (そうでないものは元から誤りで、意味を変えない)。
            if has || unit {
                out.push((l, c, has));
            }
        }
        "If" => {
            if ch.len() == 3 && !matches!(ch[2], V::Nil) {
                tail_returns(&ch[1], unit, out);
                tail_returns(&ch[2], unit, out);
            }
        }
        "Match" => {
            if let Some(V::L(arms)) = ch.get(1) {
                for a in arms {
                    if let V::L(pb) = a {
                        if let Some(b) = pb.get(1) {
                            tail_returns(b, unit, out);
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

fn is_unit(t: &crate::parser::V) -> bool {
    use crate::parser::V;
    matches!(t, V::L(xs) if xs.len() == 2 && matches!(&xs[0], V::S(k) if k == "tuple") && matches!(&xs[1], V::L(i) if i.is_empty()))
}

/// 本体の全ノードを歩き、関数本体 (`root`) とクロージャの本体から末尾の `return` を集める。
fn collect_tail_returns(v: &crate::parser::V, root: Option<bool>, out: &mut Vec<(usize, usize, bool)>) {
    use crate::parser::V;
    match v {
        V::Node(kind, ch, _, _) => {
            if let Some(unit) = root {
                tail_returns(v, unit, out);
            }
            if *kind == "Closure" {
                if let Some(b) = ch.get(3) {
                    tail_returns(b, ch.get(1).map_or(false, is_unit), out);
                }
            }
            for c in ch {
                collect_tail_returns(c, None, out);
            }
        }
        V::L(xs) => {
            for c in xs {
                collect_tail_returns(c, None, out);
            }
        }
        _ => {}
    }
}

/// S7 (末尾の `return`) と S16 (`while true`) を直す。行数は変えない。
fn fix_tails(defs: &[crate::program::Def], lines: &mut [String]) {
    let mut edits: Vec<(usize, usize, bool)> = vec![];
    for d in defs {
        if matches!(d.kw.as_str(), "fn" | "test") {
            if let Some(b) = &d.body {
                collect_tail_returns(b, Some(is_unit(&d.ret)), &mut edits);
            }
        }
    }
    edits.sort();
    edits.dedup();
    for (l, c, has) in edits.into_iter().rev() {
        let Some(line) = lines.get_mut(l - 1) else { continue };
        let mut ch: Vec<char> = line.chars().collect();
        let at = c.saturating_sub(1);
        let word: Vec<char> = "return".chars().collect();
        if ch.get(at..at + 6) != Some(&word[..]) {
            continue;
        }
        if has && ch.get(at + 6) == Some(&' ') {
            ch.splice(at..at + 7, std::iter::empty());
        } else if !has {
            ch.splice(at..at + 6, "()".chars());
        } else {
            continue;
        }
        *line = ch.into_iter().collect();
    }
    for l in lines.iter_mut() {
        if l.trim_start() == "while true {" {
            *l = l.replacen("while true", "loop", 1);
        }
    }
}

/// 100 文字に収まる文の折り返し (引数・要素を 1 行 1 要素にした形、チェーンの `.` 行) を 1 行にする (D15 の S20)。
/// ブロックを含む文 (行末が `{`、行頭が `}`) とコメント行を含む文は、そのまま。
fn unwrap_short(lines: &mut Vec<String>) -> bool {
    let cont_end = |l: &str| {
        let t = l.trim_end();
        !t.trim_start().starts_with("//") && (t.ends_with('(') || t.ends_with('[') || t.ends_with(','))
    };
    let mut out: Vec<String> = vec![];
    let mut changed = false;
    let mut i = 0;
    while i < lines.len() {
        let l = &lines[i];
        let indent = l.chars().take_while(|c| *c == ' ').count();
        let next_dot = |k: usize| lines.get(k).map_or(false, |n| n.trim_start().starts_with('.') && !n.trim_start().starts_with(".."));
        let starts_group = indent > 0 && !l.trim_start().starts_with("//") && (cont_end(l) || next_dot(i + 1));
        if !starts_group {
            out.push(l.clone());
            i += 1;
            continue;
        }
        // 継続している行を集める。
        let mut j = i;
        while j + 1 < lines.len() && (cont_end(&lines[j]) || next_dot(j + 1)) {
            j += 1;
        }
        let group = &lines[i..=j];
        let blocky = group.iter().any(|g| {
            let t = g.trim();
            t.ends_with('{') || t.starts_with('}') || t.starts_with("//") || t.is_empty()
        });
        let mut joined = group[0].trim_end().to_string();
        if !blocky {
            for g in &group[1..] {
                let n = g.trim();
                let closing = n.starts_with(')') || n.starts_with(']');
                if closing && joined.ends_with(',') {
                    joined.pop();
                }
                let tight = joined.ends_with('(') || joined.ends_with('[') || n.starts_with('.') || closing;
                if !tight {
                    joined.push(' ');
                }
                joined.push_str(n);
            }
        }
        if !blocky && joined.chars().count() <= 100 && group.len() > 1 {
            out.push(joined);
            changed = true;
        } else {
            out.extend(group.iter().cloned());
        }
        i = j + 1;
    }
    *lines = out;
    changed
}

/// 構文の揺れ (D8・D10・D11・D15) を直す。パーサが書き換えの候補 (`parser::rewrites`) を返すので、重ならないものを適用し、
/// 候補が尽きるまで (新しい形が別の書き換えを生むので) 繰り返す。関数・テストの本体の中だけ。
fn fix_syntax(path: &str, own_len: bool, lines: &mut Vec<String>) {
    use crate::parser::{Part, Rw};
    for _ in 0..40 {
        let mut progress = false;
        {
            let mut cand = lines.clone();
            if unwrap_short(&mut cand) && load_file(path, "", &(cand.join("\n") + "\n")).is_ok() {
                *lines = cand;
                progress = true;
            }
        }
        let joined = lines.join("\n") + "\n";
        let Ok(defs) = load_file(path, "", &joined) else { return };
        let Ok(all) = lexer::lex(&joined) else { return };
        let chars: Vec<char> = joined.chars().collect();
        let mut starts: Vec<usize> = vec![0];
        for (i, c) in chars.iter().enumerate() {
            if *c == '\n' {
                starts.push(i + 1);
            }
        }
        let mut edits: Vec<(usize, usize, String)> = vec![];
        for d in &defs {
            if !matches!(d.kw.as_str(), "fn" | "test") || d.body.is_none() || d.end_line <= d.line + 1 {
                continue;
            }
            let toks: Vec<Tok> = all.iter().filter(|t| t.line > d.line && t.line < d.end_line && t.kind != "eof").cloned().collect();
            let (t, rws) = crate::parser::rewrites(toks, &d.name, own_len);
            let off = |k: usize| starts[t[k].line - 1] + t[k].col - 1;
            let end = |k: usize| off(k) + t[k].text.chars().count();
            let span = |a: usize, b: usize| -> String {
                if a >= b {
                    String::new()
                } else {
                    chars[off(a)..end(b - 1)].iter().collect()
                }
            };
            for rw in rws {
                let Rw { a, b, parts, del_line, inside } = rw;
                let (s0, e0) = (off(a), end(b - 1));
                let ln = t[a].line;
                if del_line {
                    let nxt = starts.get(ln).copied().unwrap_or(chars.len());
                    edits.push((starts[ln - 1], nxt, String::new()));
                    continue;
                }
                let mut text = String::new();
                for p in &parts {
                    match p {
                        Part::Lit(x) => text.push_str(x),
                        Part::Span(x, y) => text.push_str(&span(*x, *y)),
                        Part::Dedent(x, y) => text.push_str(&span(*x, *y).replace("\n    ", "\n")),
                    }
                }
                // 書き換える範囲の中のコメント行 (`.ksnh`) は、その文の行の直前に移す (`strip` が正規形を作れるように)。
                let region: String = chars[s0..e0].iter().collect();
                let mut moved: Vec<String> = vec![];
                if region.contains('\n') {
                    moved = region.lines().filter(|l| l.trim_start().starts_with("//")).map(|l| l.trim_start().to_string()).collect();
                    text = text.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
                }
                let mut ls = starts[ln - 1];
                if !inside && !moved.is_empty() {
                    // `match` の腕の間にコメントは置けないので、腕を含む文の行 (`=>` で終わる行・`}` で始まる行でない、字下げの浅い行) の直前へ。
                    let line_of = |k: usize| -> (usize, String) {
                        let b = starts[k];
                        let e = starts.get(k + 1).map_or(chars.len(), |x| x - 1);
                        let l: String = chars[b..e].iter().collect();
                        (l.chars().take_while(|c| *c == ' ').count(), l)
                    };
                    let mut k = ln - 1;
                    let mut ind = line_of(k).0;
                    while k > 0 {
                        k -= 1;
                        let (i2, l) = line_of(k);
                        if l.trim().is_empty() || i2 >= ind {
                            continue;
                        }
                        ind = i2;
                        let tr = l.trim_start();
                        if l.contains("=>") || tr.starts_with('}') {
                            continue;
                        }
                        ls = starts[k];
                        break;
                    }
                }
                let indent: String = chars[ls..].iter().take_while(|c| **c == ' ').collect();
                let prefix: String = chars[ls..s0].iter().collect();
                let mut full = String::new();
                if inside {
                    let (first, rest) = text.split_once('\n').unwrap_or((text.as_str(), ""));
                    full.push_str(&prefix);
                    full.push_str(first);
                    for c in &moved {
                        full.push_str(&format!("\n{}    {}", indent, c));
                    }
                    if !rest.is_empty() {
                        full.push('\n');
                        full.push_str(rest);
                    }
                } else {
                    for c in &moved {
                        full.push_str(&format!("{}{}\n", indent, c));
                    }
                    full.push_str(&prefix);
                    full.push_str(&text);
                }
                // 行が 100 文字を超えるなら、括り出しで縮められるときだけ書き換える。引用符のある行は対象外 (文法の例外)。
                let tail: String = chars[e0..].iter().take_while(|c| **c != '\n').collect();
                let too_long = |l: &str| l.chars().count() > 100 && !l.contains('"');
                let res = format!("{}{}", full, tail);
                if res.lines().any(|l| too_long(l)) && !chars[ls..e0].iter().collect::<String>().lines().any(|l| too_long(l)) {
                    // 長い行をどれも括り出しで縮められるなら書き換えを採り、後の hoist_long_lines に畳ませる。
                    // 縮められないときだけ見送り、W0020 のために記録する (段 1b の B2-2)。
                    if res.lines().filter(|l| too_long(l)).all(crate::fmt_hoist::can_shrink) {
                        if moved.is_empty() {
                            edits.push((s0, e0, text));
                        } else {
                            edits.push((ls, e0, full));
                        }
                        continue;
                    }
                    // 1 文だけのブロックを外す書き換え (`P => {` + 1 文 + `}` → `P => 文`) は、結果が 100 文字を超えて縮められないなら
                    // 元のブロックの形が正規形 (見送りではなく規則。設計_書き方は1通り.md 12 章の 2026-12-08 の項)。
                    if matches!(parts.as_slice(), [Part::Dedent(..)]) {
                        continue;
                    }
                    let first = chars[ls..e0].iter().collect::<String>().lines().next().unwrap_or("").trim().to_string();
                    fold_skip(ln, FOLD_SYNTAX, first);
                    continue;
                }
                if moved.is_empty() {
                    edits.push((s0, e0, text));
                } else {
                    edits.push((ls, e0, full));
                }
            }
        }
        if edits.is_empty() {
            if progress {
                continue;
            }
            return;
        }
        edits.sort_by(|x, y| x.0.cmp(&y.0).then(y.1.cmp(&x.1)));
        let mut chosen: Vec<(usize, usize, String)> = vec![];
        let mut last = 0usize;
        for e in edits {
            if chosen.is_empty() || e.0 >= last {
                last = e.1;
                chosen.push(e);
            }
        }
        let mut out = chars.clone();
        for (s0, e0, text) in chosen.into_iter().rev() {
            out.splice(s0..e0, text.chars());
        }
        let new: String = out.into_iter().collect();
        if new == joined {
            return;
        }
        let canon_new: Vec<String> = new.trim_end_matches('\n').split('\n').map(|l| crate::spacing::canon_line(l)).collect();
        // 書き換えた結果が解析できないなら、書き換えない (括弧の片方だけが外れるなどの取りこぼしを残さない)。
        if load_file(path, "", &(canon_new.join("\n") + "\n")).is_err() {
            return;
        }
        *lines = canon_new;
    }
}

fn group(kw: &str) -> usize {
    match kw {
        "import" => 0,
        "const" | "static" => 1,
        "type" | "enum" | "trait" => 2,
        "extern" => 3,
        "impl" => 4,
        "fn" => 5,
        _ => 6,
    }
}

struct It {
    kw: String,
    name: String,
    lines: Vec<String>,
    impl_idx: Option<usize>,
    has_impls: bool,
}

pub fn format_source(text: &str, path: &str) -> String {
    format_source_with(text, path, true, false)
}

/// プログラム (パッケージの全ソース) が `len` / `is_empty` を std でない独自のメソッドとして定義しているか。
/// 定義しているときは、D11 の `x.len() == 0` → `x.is_empty()` の書き換えをしない (利用者の `len` と `is_empty` が
/// 別の意味かもしれず、受け手の型は字詞の段階では分からないため)。std の FQN (`core.` / `alloc.` / `std.`) は除く。
pub fn own_len_method(srcs: &[&str]) -> bool {
    srcs.iter().any(|t| t.lines().any(|l| is_own_len_def(l.trim_start())))
}

/// 行が `fn <FQN>.len(` / `fn <FQN>.is_empty(` の定義ヘッダで、FQN が std のものではないか。
/// 文字列・コメントが行をまたぐことはないので、行頭が `fn ` なら定義ヘッダ (字句の解析は要らない)。
fn is_own_len_def(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("fn ") else { return false };
    let name = rest.split('(').next().unwrap_or("").trim_end();
    // 名前の最後の成分 (`t.Item.len` の `len`)。`.` が無いフリーの `fn len(` も独自定義と数える (抑制側に倒す)。
    let Some(last) = name.rsplit('.').next() else { return false };
    if !matches!(last, "len" | "is_empty") {
        return false;
    }
    !matches!(name.split('.').next().unwrap_or(""), "core" | "alloc" | "std")
}

/// プログラムの `len` / `is_empty` の独自定義 (`own_len_method`) を知って整形する (`ksn fmt` / `ksn check`・LSP 用)。
/// 畳めずに書き換えを見送った所は `take_fold_skips` で読める。
pub fn format_source_prog(text: &str, path: &str, own_len: bool) -> String {
    FOLD_SKIPS.with(|f| f.borrow_mut().clear());
    format_source_with(text, path, true, own_len)
}

/// 見送りの理由 (fold_floor.json の鍵。見送りの分岐 (コードの場所) ごとに 1 つ)。
/// fix_syntax の書き換え (`let` の括り出し・`?` など) の結果が 100 文字を超え、括り出しでも縮められない。
pub const FOLD_SYNTAX: &str = "syntax-rewrite-too-long";

thread_local! {
    /// fmt が畳めずに書き換えを見送った所 `(行, 理由, 元の行)`。check が W0020 にする。
    static FOLD_SKIPS: std::cell::RefCell<Vec<(usize, &'static str, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn fold_skip(line: usize, why: &'static str, text: String) {
    FOLD_SKIPS.with(|f| {
        let mut f = f.borrow_mut();
        // 括り出しの後の整形のやり直しで同じ見送りがもう一度来るので、元の行で 1 つにする。
        if !f.iter().any(|(_, w, t)| *w == why && *t == text) {
            f.push((line, why, text));
        }
    });
}

/// 直前の `format_source_prog` で見送った所。
pub fn take_fold_skips() -> Vec<(usize, &'static str, String)> {
    FOLD_SKIPS.with(|f| std::mem::take(&mut *f.borrow_mut()))
}

/// `canon` が偽なら、名前の参照形 (3.3) は書き換えず、定義の並びと空行だけを整える (`ksn rename` 用)。
pub fn format_source_with(text: &str, path: &str, canon: bool, own_len: bool) -> String {
    let stripped;
    let text = if canon && !path.ends_with(".sig") {
        stripped = strip_line_marks(text, &["E0040", "E0049"]);
        stripped.as_str()
    } else {
        text
    };
    let mut lines = mechanical(text);
    if canon {
        canon_contracts(&mut lines);
        crate::fmt_struct::canon(&mut lines);
        fix_forms(&mut lines);
        // 1 行の中のトークンの間隔 (spacing.rs の表) と、デフォルト確保器の短縮名書き換え。
        let before = lines.clone();
        for l in lines.iter_mut() {
            *l = canon_line_with_alloc(l);
        }
        // 短縮名への書き換えで使われなくなった import (`import alloc.vec` など) だけを落とす。
        // 書き換える前から未使用だった import は、そのまま E1020 の誤りにする。
        let mut drop_imp: Vec<usize> = vec![];
        for (k, l) in lines.iter().enumerate() {
            if let Some(m) = l.strip_prefix("import ") {
                let m = m.trim();
                if m.chars().all(|c| is_alloc_id_char(c) || c == '.') && module_used(&before, m) && !module_used(&lines, m) {
                    drop_imp.push(k);
                }
            }
        }
        for k in drop_imp.into_iter().rev() {
            lines.remove(k);
        }
    }
    if canon {
        fix_syntax(path, own_len, &mut lines);
        // 閉包が最後の引数の呼び出しの折り返し (書き換えの後。D8 の `T.m(x, ..)` → `x.m(..)` などが引数の並びを組み直すので、その後に整える)。
        call_closures(&mut lines);
        // 括り出した行は、もう一度整形して正規形にそろえる (不動点)。
        if crate::fmt_hoist::hoist_long_lines(&mut lines) {
            let again = lines.join("\n") + "\n";
            return format_source_with(&again, path, canon, own_len);
        }
    }
    let joined = lines.join("\n") + "\n";
    let defs = match load_file(path, "", &joined) {
        Ok(d) => d,
        Err(_) => return joined,
    };
    if canon {
        fix_tails(&defs, &mut lines);
    }
    // 3.3: 名前の参照形を正規形にする (ヘッダは FQN、本体は import 済みモジュールの短縮形)。
    let mut lines = lines;
    let imps: Vec<Imp> = defs
        .iter()
        .filter(|d| d.kw == "import")
        .map(|d| Imp { tail: d.name.rsplit('.').next().unwrap().to_string(), full: d.name.split('.').map(String::from).collect() })
        .collect();
    let mut dropped: HashSet<usize> = HashSet::new();
    if canon && !imps.is_empty() {
        let mut refs = Refs::default();
        for d in &defs {
            if matches!(d.kw.as_str(), "import" | "end") || d.line == 0 {
                continue;
            }
            let hkeep = d.gnames();
            let end = if d.end_line > 0 { d.end_line - 1 } else { d.line };
            let body_mode = matches!(d.kw.as_str(), "fn" | "test");
            let span: Vec<String> = lines[d.line - 1..end].to_vec();
            let iso = isolated_idents(&span);
            for k in d.line - 1..end {
                let header = k == d.line - 1 || !body_mode;
                let keep: HashSet<String> = if !header {
                    iso.clone()
                } else if matches!(d.kw.as_str(), "const" | "static") {
                    hkeep.union(&iso).cloned().collect()
                } else {
                    hkeep.clone()
                };
                lines[k] = rewrite_line(&lines[k], header, &imps, &keep, &mut refs);
            }
        }
        for d in &defs {
            if d.kw == "import" {
                let tail = d.name.rsplit('.').next().unwrap();
                if refs.header.contains(tail) && !refs.body.contains(tail) {
                    dropped.insert(d.line);
                }
            }
        }
    }
    let mut items: Vec<It> = vec![];
    // 離れたコメント (空行を挟んで定義の前に置いたもの。3.2 の先頭の説明を除く) は、空行を詰めて次の定義の
    // 直前に付ける (定義と一緒に動く)。最後の定義より後のコメントは、直せないのでファイルの末尾に残す。
    let md0 = crate::doclink::module_doc_len(&lines);
    let last_end = defs.iter().map(|d| d.end_line.max(d.line)).max().unwrap_or(0);
    let tail: Vec<String> = lines.iter().skip(last_end).filter(|l| !l.trim().is_empty()).cloned().collect();
    for d in &defs {
        if d.line == 0 {
            continue;
        }
        let mut s = d.line - 1;
        while s > 0 && lines[s - 1].starts_with("//") {
            s -= 1;
        }
        let mut s0 = s;
        while s0 > md0 && (lines[s0 - 1].starts_with("//") || lines[s0 - 1].trim().is_empty()) {
            s0 -= 1;
        }
        if dropped.contains(&d.line) {
            continue;
        }
        let e = if d.end_line > 0 { d.end_line } else { d.line };
        let mut body: Vec<String> = lines[s0..s].iter().filter(|l| !l.trim().is_empty()).cloned().collect();
        let off = body.len();
        // 空行は定義の間だけ 1 行 (本体の中は 0。設計_書き方は1通り.md 12 章)。
        body.extend(lines[s..e].iter().filter(|l| !l.trim().is_empty()).cloned());
        for (i, l) in body.iter_mut().enumerate() {
            if (l.starts_with("type ") || l.starts_with("enum ")) && (d.kw == "type" || d.kw == "enum") && i == off + d.line - 1 - s {
                *l = fix_derive(l);
            }
        }
        items.push(It { kw: d.kw.clone(), name: d.name.clone(), lines: body, impl_idx: None, has_impls: d.has_impls });
    }
    // impl 行と直後の fn(impls) を結びつける
    let mut pending: Option<usize> = None;
    let mut children: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    for i in 0..items.len() {
        if items[i].kw == "impl" {
            pending = Some(i);
            children.insert(i, vec![]);
        } else if items[i].kw == "fn" && items[i].has_impls && pending.is_some() {
            let p = pending.unwrap();
            children.get_mut(&p).unwrap().push(i);
            items[i].impl_idx = Some(p);
        } else {
            pending = None;
        }
    }
    let mut groups: Vec<Vec<usize>> = vec![vec![]; 7];
    for i in 0..items.len() {
        let kw = items[i].kw.as_str();
        if kw == "impl" {
            if children[&i].is_empty() {
                groups[4].push(i);
            }
        } else {
            groups[group(kw)].push(i);
        }
    }
    for g in groups.iter_mut() {
        g.sort_by(|a, b| items[*a].name.as_bytes().cmp(items[*b].name.as_bytes()));
    }
    let mut out: Vec<Vec<String>> = vec![];
    // import は 1 つの塊に並べる。直前のコメント (`//` `///`) は import の行と一緒に動く (失わない)。
    let imp: Vec<String> = groups[0].iter().flat_map(|&i| items[i].lines.clone()).collect();
    if !imp.is_empty() {
        out.push(imp);
    }
    for g in [1, 2, 3, 4] {
        for &i in &groups[g] {
            out.push(items[i].lines.clone());
        }
    }
    let mut emitted: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for &i in &groups[5] {
        let mut chunk: Vec<String> = vec![];
        if let Some(p) = items[i].impl_idx {
            if !emitted.contains(&p) {
                let first = *children[&p].iter().min_by(|a, b| items[**a].name.as_bytes().cmp(items[**b].name.as_bytes())).unwrap();
                if first == i {
                    chunk.extend(items[p].lines.clone());
                    emitted.insert(p);
                }
            }
        }
        chunk.extend(items[i].lines.clone());
        out.push(chunk);
    }
    for &i in &groups[6] {
        out.push(items[i].lines.clone());
    }
    let mut res: Vec<String> = vec![];
    // ファイル先頭のモジュールの説明 (3.2) は、先頭に空行 1 つを挟んでそのまま残す。
    let md = crate::doclink::module_doc_len(&lines);
    if md > 0 {
        res.extend(lines[..md].iter().cloned());
        res.push(String::new());
    }
    for (k, chunk) in out.into_iter().enumerate() {
        if k > 0 {
            res.push(String::new());
        }
        res.extend(chunk);
    }
    if !tail.is_empty() {
        if !res.is_empty() {
            res.push(String::new());
        }
        res.extend(tail);
    }
    if res.is_empty() { String::new() } else { res.join("\n") + "\n" }
}

/// 閉包が最後の引数で本体が複数行の呼び出しの正規形 (2026-12-08 の決定)。閉包が唯一の引数なら閉包の頭を呼び出しの行に置く
/// (`f(fn(x) -> T capture [] {` … `})`)。他の引数もあるなら 1 行に 1 引数で、末尾に `,` (`f(` / 引数 `,` / `fn .. {` … `},` / `)`)。
/// 旧い形 (唯一の引数を 1 つずつ改行・他の引数と頭を同じ行に置く) をこの形に寄せる。
fn call_closures(lines: &mut Vec<String>) {
    let mut i = 0;
    while i < lines.len() {
        if !closure_hug(lines, i) {
            closure_split(lines, i);
        }
        i += 1;
    }
}

/// 100 文字を超える閉包の頭の行 (`.. f(a, fn(..) -> T capture [..] {`) を、`call_closures` が 100 文字以内に折れるか (fix_syntax の見送りの判定)。
pub(crate) fn closure_head_folds(line: &str) -> bool {
    let n = ind(line);
    let mut v = vec![line.to_string(), format!("{}    x", pad(n)), format!("{}}})", pad(n))];
    closure_split(&mut v, 0) && v.iter().all(|l| l.chars().count() <= 100)
}

fn closure_head_line(t: &str) -> bool {
    t.starts_with("fn(") && t.ends_with('{') && t.contains(" capture [")
}

/// 唯一の引数の閉包を 1 つずつ改行した形を、頭を呼び出しの行に置く形にする。頭が 100 文字を超えるなら、そのまま。
fn closure_hug(lines: &mut Vec<String>, i: usize) -> bool {
    let head = lines[i].trim_end();
    let Some(next) = lines.get(i + 1) else { return false };
    if head.trim_start().starts_with("//") || !head.ends_with('(') || !closure_head_line(next.trim()) {
        return false;
    }
    let (n, m) = (ind(&lines[i]), ind(next));
    let hugged = format!("{}{}", head, next.trim());
    if m != n + 4 || hugged.chars().count() > 100 {
        return false;
    }
    let Some(j) = (i + 2..lines.len()).find(|&k| !lines[k].trim().is_empty() && ind(&lines[k]) <= m) else { return false };
    let Some(after) = lines.get(j + 1) else { return false };
    if lines[j].trim() != "}," || ind(&lines[j]) != m || ind(after) != n || !after.trim_start().starts_with(')') {
        return false;
    }
    let close = format!("{}}}{}", pad(n), after.trim());
    for k in i + 2..j {
        if !lines[k].trim().is_empty() {
            lines[k] = lines[k][4..].to_string();
        }
    }
    lines[j + 1] = close;
    lines.remove(j);
    lines[i] = hugged;
    lines.remove(i + 1);
    true
}

/// 他の引数もある呼び出しの最後の閉包の頭が呼び出しの行にあれば、引数を 1 行に 1 つずつ改行する。
fn closure_split(lines: &mut Vec<String>, i: usize) -> bool {
    let line = lines[i].clone();
    let t = line.trim_end();
    if t.trim_start().starts_with(['/', '}']) || !t.ends_with('{') || !t.contains(" capture [") {
        return false;
    }
    let Some(toks) = lex_line(t) else { return false };
    let toks: Vec<Tok> = toks.into_iter().filter(|k| k.kind != "nl" && k.kind != "eof").collect();
    let chars: Vec<char> = t.chars().collect();
    let end = |k: &Tok| k.col - 1 + k.text.chars().count();
    let depth_of = |k: &Tok| match k.text.as_str() {
        "(" | "[" | "{" if k.kind == "op" => 1i32,
        ")" | "]" | "}" if k.kind == "op" => -1,
        _ => 0,
    };
    // 閉包の頭: `,` の直後の `fn` で、あとに `capture` が来るもの。唯一の引数 (`(` の直後) は、行が 100 文字を超えるときだけ
    // (書き換えで頭が長くなった行を 1 つずつ改行の形に戻す)。
    let long = t.chars().count() > 100;
    let Some(f) = (1..toks.len()).find(|&f| {
        let before = toks[f - 1].kind == "op" && (toks[f - 1].text == "," || long && toks[f - 1].text == "(");
        toks[f].kind == "kw" && toks[f].text == "fn" && before && toks[f..].iter().any(|k| k.text == "capture")
    }) else {
        return false;
    };
    let mut stack: Vec<usize> = vec![];
    for (k, tk) in toks[..f].iter().enumerate() {
        match depth_of(tk) {
            1 => stack.push(k),
            -1 => {
                stack.pop();
            }
            _ => {}
        }
    }
    // 外側の `(` がちょうど 1 つ (呼び出しの括弧) で、頭の中の括弧は閉じている。
    let [p] = stack[..] else { return false };
    if toks[p].text != "(" || toks[f..toks.len() - 1].iter().map(depth_of).sum::<i32>() != 0 {
        return false;
    }
    let n = ind(&line);
    let Some(j) = (i + 1..lines.len()).find(|&k| !lines[k].trim().is_empty() && ind(&lines[k]) <= n) else { return false };
    let Some(rest) = lines[j].trim_start().strip_prefix('}').and_then(|r| r.strip_prefix(')')) else { return false };
    if ind(&lines[j]) != n {
        return false;
    }
    let rest = rest.to_string();
    // 閉包より前の引数を深さ 0 の `,` で分ける。
    let (mut args, mut start, mut depth) = (vec![], p + 1, 0i32);
    for k in p + 1..f {
        let d = depth_of(&toks[k]);
        depth += d;
        if depth == 0 && d == 0 && toks[k].kind == "op" && toks[k].text == "," {
            if start < k {
                args.push((start, k));
            }
            start = k + 1;
        }
    }
    if start < f - 1 {
        args.push((start, f - 1));
    }
    if args.is_empty() && toks[f - 1].text == "," {
        return false;
    }
    let mut out: Vec<String> = vec![chars[..end(&toks[p])].iter().collect::<String>().trim_end().to_string()];
    for (a, b) in args {
        let text: String = chars[toks[a].col - 1..end(&toks[b - 1])].iter().collect();
        out.push(format!("{}    {},", pad(n), text.trim()));
    }
    out.push(format!("{}    {}", pad(n), chars[toks[f].col - 1..].iter().collect::<String>().trim()));
    for k in i + 1..j {
        out.push(if lines[k].trim().is_empty() { lines[k].clone() } else { format!("    {}", lines[k]) });
    }
    out.push(format!("{}    }},", pad(n)));
    out.push(format!("{}){}", pad(n), rest));
    lines.splice(i..=j, out);
    true
}

fn ind(l: &str) -> usize {
    l.len() - l.trim_start().len()
}

fn pad(n: usize) -> String {
    " ".repeat(n)
}

/// 条件 `c` の否定。空白を含む式は括る (`!(a == b)`)。
fn neg(c: &str) -> String {
    if c.contains(' ') { format!("!({})", c) } else { format!("!{}", c) }
}

/// 1 行の形: `if C { true } else { false }` → `C` (値の位置・文の位置とも、行の終わりまでの式)、
/// `if C { false } else { true }` → `!C`。`C` は波括弧を含まないものだけ。
fn bool_if_line(l: &str) -> Option<String> {
    let re = cached_re!(r"^(.*?)if ([^{}]+?) \{ (true|false) \} else \{ (true|false) \}$");
    let c = re.captures(l)?;
    let pre = c.get(1)?.as_str();
    // 前は行頭の字下げか、`let 名前 = ` / `return ` だけ (二項演算の中の `if` は書き換えない)。
    let ok_pre = pre.trim().is_empty() || pre.ends_with("= ") || pre.ends_with("return ");
    // 比較の右辺 (`x == if a || b {..}`) を外すと `(x == a) || b` と読まれて意味が変わるので見送る。
    let cmp = ["== ", "!= ", "<= ", ">= "].iter().any(|op| pre.ends_with(op));
    if !ok_pre || cmp {
        return None;
    }
    let cond = c.get(2)?.as_str();
    let rewritten = match (c.get(3)?.as_str(), c.get(4)?.as_str()) {
        ("true", "false") => cond.to_string(),
        ("false", "true") => neg(cond),
        _ => return None,
    };
    Some(format!("{}{}", pre, rewritten))
}

/// no-op の参照と間接参照の対 (`*&*r` → `*r`、`*&x` → `x`、`&*&x` → `&x`)。
/// 値の意味は同じだが、`*&` は可変性を変える (`&mut *&x`・`*&x = ..` は拒まれる形なのに `&mut x` へ直すと通ってしまう)。
/// そこで `*&` は `let 名前 = <全体>` の右辺だけ (値として読む)、`&*&` は `&mut` にならない形 (共有から共有) だけ直す。
fn noop_refs(l: &str) -> String {
    let t = l.trim_start();
    let lead = &l[..l.len() - t.len()];
    if t.starts_with("let ") {
        if let Some((head, rhs)) = t.split_once(" = ") {
            let rhs = rhs.trim_end();
            let body = if let Some(r) = rhs.strip_prefix("*&*") {
                if r.chars().all(|c| c.is_alphanumeric() || c == '_') && !r.is_empty() && r != "mut" { Some(format!("*{}", r)) } else { None }
            } else if let Some(r) = rhs.strip_prefix("*&") {
                if r.chars().all(|c| c.is_alphanumeric() || c == '_') && !r.is_empty() && r != "mut" && !r.starts_with(|c: char| c.is_ascii_digit()) { Some(r.to_string()) } else { None }
            } else {
                None
            };
            if let Some(b) = body {
                return format!("{}{} = {}", lead, head, b);
            }
        }
    }
    // `&*&x` → `&x` (共有から共有へ。`&mut` の形は変えない)。
    let b = cached_re!(r"(^|[\s(,=\[{!:])&\*&([A-Za-z_]\w*)");
    b.replace_all(l, |caps: &regex::Captures| {
        if &caps[2] == "mut" {
            caps[0].to_string()
        } else {
            format!("{}&{}", &caps[1], &caps[2])
        }
    })
    .into_owned()
}

/// 複数行の形 (字下げ `I` の `if` 行 `i` から):
/// - `if C {` / `true` / `} else {` / `false` / `}` → `C` (偽と真の逆も `!C`)。
/// - then の末尾が `return` で else があるなら、else の本体を `if` の後ろへ出す (`else` を消す)。
///   else に `let` の文があるときは、名前の見え方が変わるので触らない。
/// 変えたら true。
fn block_forms(lines: &mut Vec<String>, i: usize) -> bool {
    let t = lines[i].trim_end().to_string();
    let ts = t.trim_start();
    // 行頭の `if`、または `let 名前 = if` / `return if` の値の `if` (真偽の形だけ)。
    let (pre, body) = match ts.find("if ") {
        Some(0) => (String::new(), ts),
        Some(p) if ts[..p].ends_with("= ") || ts[..p].ends_with("return ") => (ts[..p].to_string(), &ts[p..]),
        _ => return false,
    };
    if !(body.starts_with("if ") && body.ends_with(" {")) {
        return false;
    }
    let ii = ind(&lines[i]);
    let cond = body[3..body.len() - 2].trim().to_string();
    // (2) 複数行の真偽の形
    if lines.len() > i + 4 && !cond.is_empty() && !cond.contains('{') {
        let (a, b) = (lines[i + 1].trim(), lines[i + 3].trim());
        let closing = lines[i + 2] == format!("{}}} else {{", pad(ii)) && lines[i + 4] == format!("{}}}", pad(ii));
        let inner = ind(&lines[i + 1]) == ii + 4 && ind(&lines[i + 3]) == ii + 4;
        let pair = (a, b) == ("true", "false") || (a, b) == ("false", "true");
        if closing && inner && pair {
            let c = if a == "true" { cond.clone() } else { neg(&cond) };
            lines[i] = format!("{}{}{}", pad(ii), pre, c);
            lines.drain(i + 1..i + 5);
            return true;
        }
    }
    if !pre.is_empty() {
        return false;
    }
    // (8) return で終わる then と else
    let mut k = i + 1;
    while k < lines.len() && !(ind(&lines[k]) == ii && lines[k].trim_start().starts_with('}')) {
        k += 1;
    }
    if k >= lines.len() || lines[k].trim() != "} else {" || k == i + 1 {
        return false;
    }
    let mut p = k;
    while p > i + 1 && lines[p - 1].trim().is_empty() {
        p -= 1;
    }
    if p == i + 1 || ind(&lines[p - 1]) != ii + 4 || !(lines[p - 1].trim_start() == "return" || lines[p - 1].trim_start().starts_with("return ")) {
        return false;
    }
    let mut m = k + 1;
    while m < lines.len() && !(ind(&lines[m]) == ii && lines[m].trim() == "}") {
        if ind(&lines[m]) == ii && !lines[m].trim().is_empty() {
            return false;
        }
        m += 1;
    }
    if m >= lines.len() || m == k + 1 {
        return false;
    }
    let else_body = &lines[k + 1..m];
    if else_body.iter().any(|l| !l.trim().is_empty() && ind(l) < ii + 4) || else_body.iter().any(|l| l.trim_start().starts_with("let ") && ind(l) == ii + 4) {
        return false;
    }
    let moved: Vec<String> = else_body.iter().map(|l| if l.trim().is_empty() { String::new() } else { l[4..].to_string() }).collect();
    let mut out: Vec<String> = lines[..k].to_vec();
    out.push(format!("{}}}", pad(ii)));
    out.extend(moved);
    out.extend(lines[m + 1..].iter().cloned());
    *lines = out;
    true
}

/// 整形の形の規則 (設計_書き方は1通り.md 12 章。意味を変えないと機械で言い切れるものだけ)。
fn fix_forms(lines: &mut Vec<String>) {
    for l in lines.iter_mut() {
        *l = static_str_let(l);
        if l.trim_start().starts_with("//") {
            continue;
        }
        if l.contains('"') || l.contains('\'') {
            // 文字列・文字・寿命のある行は、リテラルの中身を伏せた行で照らす (寿命の `'a` は残す)。
            *l = on_masked(l, |m| if m.contains("//") { m.to_string() } else { line_forms(m) });
            continue;
        }
        *l = line_forms(l);
    }
    let mut i = 0;
    while i < lines.len() {
        if !block_forms(lines, i) {
            if !let_tail(lines, i) {
                empty_else(lines, i);
            }
        }
        i += 1;
    }
}

/// 1 行の形の規則 (bool_if・no-op の参照・使わない腕の束縛)。
fn line_forms(l: &str) -> String {
    let mut l = bool_if_line(l).unwrap_or_else(|| l.to_string());
    l = noop_refs(&l);
    unused_arm_binding(&l)
}

/// 字句の上で、文字列と文字のリテラルの中身を埋め字にした行と、元のリテラル (出てきた順) を返す。寿命の `'a` は残す。
/// 埋め字の文字列は中身の文字数を保つ (100 文字の判定を変えない)。文字のリテラルは `'x'` にする。字句にならない行は None。
fn mask_lits(line: &str) -> Option<(String, Vec<String>)> {
    let toks = lex_line(line)?;
    let mut chars: Vec<char> = line.chars().collect();
    let mut lits = vec![];
    for t in toks.iter().rev().filter(|t| matches!(t.kind, "str" | "bstr" | "char" | "byte")) {
        let s = t.col - 1;
        let n = t.text.chars().count();
        if chars.get(s..s + n).map(|c| c.iter().collect::<String>()) != Some(t.text.clone()) {
            return None;
        }
        chars.splice(s..s + n, masked(t).chars());
        lits.push(t.text.clone());
    }
    lits.reverse();
    Some((chars.into_iter().collect(), lits))
}

fn masked(t: &Tok) -> String {
    let b = if t.kind.starts_with('b') { "b" } else { "" };
    match t.kind {
        "str" | "bstr" => format!("{}\"{}\"", b, "x".repeat(t.text.chars().count() - b.len() - 2)),
        _ => format!("{}'x'", b),
    }
}

/// `f` を中身を伏せた行に当て、結果のリテラルを元に戻す。リテラルの数や形が合わない書き換えは捨てる (元の行のまま)。
fn on_masked(line: &str, f: impl Fn(&str) -> String) -> String {
    let Some((m, lits)) = mask_lits(line) else { return line.to_string() };
    let r = f(&m);
    if r == m {
        return line.to_string();
    }
    let Some(toks) = lex_line(&r) else { return line.to_string() };
    let got: Vec<&Tok> = toks.iter().filter(|t| matches!(t.kind, "str" | "bstr" | "char" | "byte")).collect();
    let want: Option<Vec<String>> = lits.iter().map(|o| lex_line(o).and_then(|ts| ts.first().map(masked))).collect();
    if want.as_ref().map_or(true, |w| got.len() != w.len() || got.iter().zip(w).any(|(g, w)| &g.text != w)) {
        return line.to_string();
    }
    let mut chars: Vec<char> = r.chars().collect();
    for (t, o) in got.iter().zip(&lits).rev() {
        let s = t.col - 1;
        chars.splice(s..s + t.text.chars().count(), o.chars());
    }
    chars.into_iter().collect()
}

/// `} else {` の直後が同じ字下げの `}` (空の else) なら、else を消す。
fn empty_else(lines: &mut Vec<String>, i: usize) -> bool {
    if i + 1 < lines.len() && lines[i].trim() == "} else {" && lines[i + 1].trim() == "}" && ind(&lines[i]) == ind(&lines[i + 1]) {
        lines[i] = format!("{}}}", pad(ind(&lines[i])));
        lines.remove(i + 1);
        return true;
    }
    false
}

/// `let x = e` の次の行が同じ字下げの `x` で、その次がブロックの終わり (字下げの浅い行) なら、`e` に直す。
/// 注釈・`mut`・複数行の `e` は触らない (x の型を変えない・式の途中で切らない)。
fn let_tail(lines: &mut Vec<String>, i: usize) -> bool {
    if i + 2 >= lines.len() {
        return false;
    }
    let l = lines[i].clone();
    let ii = ind(&l);
    let t = l.trim_start();
    let Some(rest) = t.strip_prefix("let ") else { return false };
    let Some((name, expr)) = rest.split_once(" = ") else { return false };
    if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') || name.starts_with(|c: char| c.is_ascii_digit()) {
        return false;
    }
    if expr.trim_end().ends_with('{') || expr.trim().is_empty() {
        return false;
    }
    if expr.contains('"') || expr.contains('\'') {
        // 文字列・文字・寿命のある右辺は、中身を伏せて `{` で終わる・注釈の行でないかを照らす。
        let masked_ok = mask_lits(expr).map_or(false, |(m, _)| !m.trim_end().ends_with('{') && !m.contains("//"));
        if !masked_ok {
            return false;
        }
    }
    if lines[i + 1].trim_end() != format!("{}{}", pad(ii), name) || lines[i + 1].trim() != name {
        return false;
    }
    if !(ind(&lines[i + 2]) < ii && !lines[i + 2].trim().is_empty()) {
        return false;
    }
    lines[i] = format!("{}{}", pad(ii), expr);
    lines.remove(i + 1);
    true
}

/// 1 行の `_名前 => e` の腕で、パターンの `_名前` が本体にも無い (使わない) ものを `_` にする。`_` だけの名前は変えない。
/// 文字列のある行はリテラルを伏せた行に当てる。ガード (`パターン if 条件 => e`) のある腕は、条件でも本体でも
/// 使わない `_名前` だけを `_` にする (条件だけで使う名前は残す)。
fn unused_arm_binding(l: &str) -> String {
    let Some((pat, body)) = l.split_once(" => ") else { return l.to_string() };
    let bt = body.trim_end();
    if bt.is_empty() || bt.ends_with(|c: char| "{([,".contains(c)) {
        return l.to_string();
    }
    let (p, guard) = match pat.split_once(" if ") {
        Some((p, g)) => (p, Some(g)),
        None => (pat, None),
    };
    let re = cached_re!(r"\b_[A-Za-z0-9_]+\b");
    let mut out = p.to_string();
    let names: Vec<String> = re.find_iter(p).map(|m| m.as_str().to_string()).collect();
    for n in names {
        let w = Regex::new(&format!(r"\b{}\b", regex::escape(&n))).unwrap();
        if !w.is_match(body) && !guard.map_or(false, |g| w.is_match(g)) {
            out = w.replace_all(&out, "_").into_owned();
        }
    }
    match guard {
        Some(g) => format!("{} if {} => {}", out, g, body),
        None => format!("{} => {}", out, body),
    }
}

/// `let 名前: &'static str = "文字列"` の `'static` は、文字列の値の型から同じ意味になる (`&str`)。
fn static_str_let(l: &str) -> String {
    let re = cached_re!(r#"^(\s*let \w+: )&'static str = ("[^"\\]*")$"#);
    match re.captures(l) {
        Some(c) => format!("{}&str = {}", &c[1], &c[2]),
        None => l.to_string(),
    }
}

#[cfg(test)]
mod rewrite_alloc_tests {
    // 前は `end ` の判定がバイトの位置で行を切り、ASCII でない文字の後ろの `alloc.` で panic していた。
    #[test]
    fn non_ascii_before_a_bare_alloc_ctor_does_not_panic() {
        let out = super::rewrite_alloc("let a = \"ああ\" + g(alloc.vec.Vec.new)");
        assert!(out.contains("\"ああ\""), "{}", out);
        assert_eq!(super::rewrite_alloc("end alloc.vec.Vec.new"), "end alloc.vec.Vec.new");
        assert_eq!(super::rewrite_alloc("// ああ end alloc.vec.Vec.new"), "// ああ end alloc.vec.Vec.new");
    }
}
