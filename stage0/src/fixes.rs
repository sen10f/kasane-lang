//! 診断に付ける機械適用可能な修正案 (`fix`) の生成と適用 (仕様 7.1)。
//!
//! 修正は診断の位置とメッセージ、ソース行から作る。範囲は半開区間、行と列は 1 始まり、列は Unicode スカラ値単位。

use regex::Regex;

#[derive(Debug, Clone, PartialEq)]
pub struct Fix {
    pub file: String,
    pub line: usize,
    pub col: usize,
    pub end_line: usize,
    pub end_col: usize,
    pub replace: String,
}

/// 行 `text` の文字位置 (0 始まり) を、バイト位置から求める。
fn char_idx(text: &str, byte: usize) -> usize {
    text[..byte].chars().count()
}

/// 文字列として示された型の先頭の `&` の数 (参照の段数)。`&mut u8` は 1、&&`u8` は 2。
fn ref_depth(ty: &str) -> usize {
    ty.bytes().take_while(|&b| b == b'&').count()
}

/// 参照をちょうど1つ外した型 (`&mut u8` → `u8`)。一致の確認に使う。
fn strip_one_ref(ty: &str) -> &str {
    let t = ty.strip_prefix('&').unwrap_or(ty);
    t.strip_prefix("mut ").unwrap_or(t)
}

/// 診断のある行より上の、最も近い関数ヘッダ行 (`fn ... uses [...] ...`)。行番号は1始まり。
/// 診断の行を持つ関数が `core.ops.Drop` の impl のメソッド (`uses [] panics never` で固定) か。
pub fn in_drop_impl(lines: &[String], line: usize) -> bool {
    caller_header(lines, line).and_then(|h| lines.get(h - 1)).is_some_and(|t| t.contains("impls core.ops.Drop"))
}

fn caller_header(lines: &[String], line: usize) -> Option<usize> {
    let mut n = line.saturating_sub(1);
    while n > 0 {
        let t = lines.get(n - 1)?;
        if t.contains("uses [") && t.split_whitespace().any(|w| w == "fn") {
            return Some(n);
        }
        n -= 1;
    }
    None
}

/// ヘッダが `pub` ならAPIを変えるので直さない (非pubの関数だけに限る)。
fn is_pub_header(text: &str) -> bool {
    text.split_whitespace().any(|w| w == "pub")
}

/// `line` より上の `let name` (または `let mut name`) を関数境界まで遡って探し、
/// `let name` なら `let mut name` にする (`let mut name` なら何もせず、`None` なら直せない)。
fn add_mut_to_let(file: &str, line: usize, name: &str, lines: &[String]) -> Vec<Fix> {
    let mut n = line.saturating_sub(1);
    while n > 0 {
        let Some(t) = lines.get(n.wrapping_sub(1)) else { break };
        let trimmed = t.trim_start();
        if trimmed.starts_with("fn ") || trimmed.starts_with("end ") {
            break;
        }
        let Some(rest) = trimmed.strip_prefix("let ") else {
            n -= 1;
            continue;
        };
        let (rest, already_mut) = match rest.strip_prefix("mut ") {
            Some(r) => (r, true),
            None => (rest, false),
        };
        if rest.starts_with(name)
            && rest[name.len()..].chars().next().map_or(true, |c| !(c.is_alphanumeric() || c == '_'))
        {
            if already_mut {
                return vec![];
            }
            let indent = t.len() - trimmed.len();
            let b = char_idx(t, indent + 4); // `let ` の後
            return vec![span(file, n, t, b, b, "mut ".to_string())];
        }
        n -= 1;
    }
    vec![]
}

/// `inferred so far: \`T\`` の `T` が、注釈として書いても意味を変えない確かな具体型か。
/// 推論の穴 (`_`、`{integer}` など) や未解決の型変数が含まれるときは直さない。
fn is_concrete_type(ty: &str) -> bool {
    !ty.is_empty()
        && ty != "_"
        && !ty.contains('_')
        && !ty.contains('{')
        && !ty.contains('}')
        && !ty.contains('?')
        && ty
            .chars()
            .all(|c| matches!(c, 'A'..='Z' | 'a'..='z' | '0'..='9' | '_' | '.' | ':' | '<' | '>' | '[' | ']' | ',' | ' ' | '&' | '\''))
}

fn span(file: &str, line: usize, text: &str, from: usize, to: usize, replace: String) -> Fix {
    Fix {
        file: file.to_string(),
        line,
        col: char_idx(text, from) + 1,
        end_line: line,
        end_col: char_idx(text, to) + 1,
        replace,
    }
}

/// `line` より上の `let <name>: <Type> =`（または `let mut <name>: <Type> =`）を関数境界まで遡って探し、
/// `<name>` の型注釈を返す。型注釈が無い（推論任せ）ときは None。
fn as_cast_src_type(lines: &[String], line: usize, name: &str) -> Option<String> {
    let mut n = line.saturating_sub(1);
    while n > 0 {
        let t = lines.get(n.wrapping_sub(1))?;
        let trimmed = t.trim_start();
        if trimmed.starts_with("fn ") || trimmed.starts_with("end ") {
            break;
        }
        let Some(rest) = trimmed.strip_prefix("let ") else {
            n -= 1;
            continue;
        };
        let Some((name_part, ty_part)) = rest.split_once(':') else {
            n -= 1;
            continue;
        };
        let var_name = name_part.trim().strip_prefix("mut ").unwrap_or(name_part.trim());
        if var_name == name {
            let ty_end = ty_part.find('=').unwrap_or(ty_part.len());
            let ty = ty_part[..ty_end].trim();
            if !ty.is_empty() {
                return Some(ty.to_string());
            }
        }
        n -= 1;
    }
    None
}

/// 診断 (`code`, `msg`, 位置 `line`) に対する修正案。無ければ空。
/// `ksn fix --weaken` の間だけ立てる: 効果を広げる直し (E4001・E4002) を `pub` の関数にも当てる (段 2a の EF4。版 2 への
/// 移行で新しく要る性質の葉 `state`・`alloc` を公開の関数にも足す。人が打つ明示の操作だけが公開の API を広げる)。
pub static WEAKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn fixes_for(code: &str, msg: &str, file: &str, line: usize, col: usize, lines: &[String]) -> Vec<Fix> {
    fixes_w(WEAKEN.load(std::sync::atomic::Ordering::Relaxed), code, msg, file, line, col, lines)
}

/// 直しが `ksn fix --weaken` のときだけ当たるか (公開の関数の宣言を広げる E4001・E4002)。素の `ksn fix` が何も直さない
/// 診断にも、直し方 (`--weaken`) を文面で示すため (cli.rs の attach_fixes)。
pub fn only_with_weaken(code: &str, msg: &str, file: &str, line: usize, col: usize, lines: &[String]) -> bool {
    fixes_for(code, msg, file, line, col, lines).is_empty() && !fixes_w(true, code, msg, file, line, col, lines).is_empty()
}

/// E4040 の直し: `fn(..) .. {` で始まる閉包を `alloc.closure.pack(..)` で包む。関数の戻り値の位置 (行頭か `return` の次) なら
/// 戻り値の型を `Result<.., alloc.alloc.AllocError>` に包み (`pack` の結果がそのまま `Result`)、それ以外の位置は
/// 関数がすでに `Result<.., alloc.alloc.AllocError>` を返すときだけ `)?` で受ける。どちらも関数の `uses` に `alloc` を足す。
fn erase_fix(file: &str, line: usize, col: usize, lines: &[String]) -> Vec<Fix> {
    let Some(text) = lines.get(line.wrapping_sub(1)) else { return vec![] };
    let b0 = text.char_indices().nth(col.saturating_sub(1)).map_or(text.len(), |(i, _)| i);
    if !text[b0..].starts_with("fn(") || !text.trim_end().ends_with('{') {
        return vec![];
    }
    let indent = text.len() - text.trim_start().len();
    // 閉じの `}`: 同じ字下げで `}` だけの行。
    let Some(close) = (line + 1..=lines.len()).find(|&n| {
        let t = &lines[n - 1];
        t.len() - t.trim_start().len() == indent && t.trim() == "}"
    }) else {
        return vec![];
    };
    let Some(h) = caller_header(lines, line) else { return vec![] };
    let header = &lines[h - 1];
    // 戻り値の型: 引数の閉じ括弧の次の ` -> ` から、関数自身の最後の ` uses [` まで。
    let (Some(open), Some(own)) = (header.find('('), header.rfind(" uses [")) else { return vec![] };
    let mut depth = 0i32;
    let mut pclose = None;
    for (i, c) in header[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    pclose = Some(open + i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(pclose) = pclose else { return vec![] };
    if !header[pclose + 1..].starts_with(" -> ") {
        return vec![];
    }
    let ret_from = pclose + 5;
    if ret_from >= own {
        return vec![];
    }
    let ret = &header[ret_from..own];
    let before = text[..b0].trim();
    let tail = before.is_empty() || before == "return";
    let ct = &lines[close - 1];
    let e = ct.find('}').unwrap() + 1;
    let mut out = vec![span(file, line, text, b0, b0, "alloc.closure.pack(".to_string())];
    if tail {
        if !ret.starts_with("fn(") {
            return vec![];
        }
        out.push(span(file, h, header, ret_from, own, format!("Result<alloc.closure.Closure<{}>, alloc.alloc.AllocError>", ret)));
        out.push(span(file, close, ct, e, e, ")".to_string()));
    } else {
        if !(ret.starts_with("Result<") && ret.ends_with("alloc.alloc.AllocError>")) {
            return vec![];
        }
        out.push(span(file, close, ct, e, e, ")?".to_string()));
    }
    // `uses` に `alloc` を足す (すでにあれば何もしない)。
    let own_text = &header[own + 1..];
    let Some(m) = Regex::new(r"uses \[([^\]]*)\]").unwrap().find(own_text) else { return vec![] };
    let mut effs: Vec<&str> = m.as_str()[6..].trim_end_matches(']').split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if !effs.contains(&"alloc") {
        effs.push("alloc");
        effs.sort();
        out.push(span(file, h, header, own + 1 + m.start(), own + 1 + m.end(), format!("uses [{}]", effs.join(", "))));
    }
    out
}

fn fixes_w(weaken: bool, code: &str, msg: &str, file: &str, line: usize, col: usize, lines: &[String]) -> Vec<Fix> {
    let get = |n: usize| lines.get(n.wrapping_sub(1)).map(|s| s.as_str());
    match code {
        // L2: `[allow]` の性質の葉 (と子が性質の葉だけの親) は、行の配列から消す (書き方は 1 通り)。未知の葉は直さない。
        "E9047" => {
            let Some(name) = msg.split('`').nth(1).filter(|_| msg.ends_with("; remove it")) else { return vec![] };
            let Some(text) = get(line) else { return vec![] };
            let item = format!("\"{}\"", name);
            let (Some(open), Some(close)) = (text.find('['), text.rfind(']')) else { return vec![] };
            if !text[open..close].contains(&item) {
                return vec![];
            }
            let kept: Vec<&str> = text[open + 1..close].split(',').map(str::trim).filter(|x| !x.is_empty() && *x != item).collect();
            let new = format!("{}[{}]{}", &text[..open], kept.join(", "), &text[close + 1..]);
            vec![Fix { file: file.into(), line, col: 1, end_line: line, end_col: text.chars().count() + 1, replace: new }]
        }
        "E1108" => {
            // 整数の `to_<整数型>` (types.rs の int_to_hint): `r.to_u32()` を `u32.from_u8(r)` にする。
            // 受け手は直前の単純な名前だけ、呼び出しはその行に 1 回だけのときに限る。
            let conv = Regex::new(r"unknown method `(to_[a-z0-9]+)` on `[a-z0-9]+`; use `([a-z0-9]+)\.(from_[a-z0-9]+)\(x\)` \(lossless\)").unwrap();
            if let Some(c) = conv.captures(msg) {
                let Some(text) = get(line) else { return vec![] };
                let call = format!(".{}()", &c[1]);
                if text.matches(&call).count() != 1 {
                    return vec![];
                }
                let at = text.find(&call).unwrap();
                let head = &text[..at];
                let ident_len: usize = head.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').map(char::len_utf8).sum();
                if ident_len == 0 {
                    return vec![];
                }
                let start = at - ident_len;
                let recv = &head[start..];
                if recv.starts_with(|c: char| c.is_ascii_digit()) || head[..start].ends_with(|c: char| c == '.' || c.is_alphanumeric() || c == '_') {
                    return vec![];
                }
                return vec![span(file, line, text, start, at + call.len(), format!("{}.{}({})", &c[2], &c[3], recv))];
            }
            // 編集距離の「did you mean」は診断の文面に残すだけで、`fix` では当てはめない
            // (別名の対応表に載る「意味が同じと言い切れる書き換え」だけが fix の対象)。
            vec![]
        }
        // 字句の規則 (lexrules.rs): エスケープを唯一の書き方に直す (E0005)、NFC に直す (E0006)。
        "E0005" => {
            let Some(text) = get(line) else { return vec![] };
            let Some(tag) = msg.strip_prefix('[').and_then(|m| m.split(']').next()) else { return vec![] };
            let Some(lit) = crate::lexrules::Lit::of_tag(tag) else { return vec![] };
            let Some((len, rep)) = crate::lexrules::escape_fix(text, col, lit) else { return vec![] };
            let start: usize = text.char_indices().nth(col - 1).map_or(text.len(), |(b, _)| b);
            let end: usize = text.char_indices().nth(col - 1 + len).map_or(text.len(), |(b, _)| b);
            vec![span(file, line, text, start, end, rep)]
        }
        "E0006" => {
            let Some(text) = get(line) else { return vec![] };
            let Some(rep) = crate::lexrules::nfc_fix(text, col) else { return vec![] };
            let start: usize = text.char_indices().nth(col - 1).map_or(text.len(), |(b, _)| b);
            vec![span(file, line, text, start, text.len(), rep)]
        }
        // Rust 風の書き方 (rustisms.rs): フィールドの省略形を `x: x` にする (E0061)、
        // `;` を消す (E0040)、`::` を `.` にする (E0041)。
        "E0061" => {
    let Some(text) = get(line) else { return vec![] };
    let bytes: Vec<(usize, char)> = text.char_indices().collect();
    let Some(&(b0, ch0)) = bytes.get(col.wrapping_sub(1)) else { return vec![] };
    if !(ch0.is_alphabetic() || ch0 == '_') {
        return vec![];
    }
    let mut e = col - 1;
    while bytes.get(e).map_or(false, |&(_, ch)| ch.is_alphanumeric() || ch == '_') {
        e += 1;
    }
    let b1 = bytes.get(e).map_or(text.len(), |&(b, _)| b);
    if b1 <= b0 {
        return vec![];
    }
    let name = &text[b0..b1];
    // 直後が `:` ならもう略形ではない (`x: x` は書けない)。
    if text[b1..].starts_with(':') || text[..b0].trim_end().ends_with('.') {
        return vec![];
    }
    vec![span(file, line, text, b0, b1, format!("{}: {}", name, name))]
}
"E0040" | "E0041" => {
            let Some(text) = get(line) else { return vec![] };
            let (len, rep) = if code == "E0040" { (1, "") } else { (2, ".") };
            let bytes: Vec<(usize, char)> = text.char_indices().collect();
            let Some(&(b0, _)) = bytes.get(col.wrapping_sub(1)) else { return vec![] };
            let b1 = bytes.get(col - 1 + len).map_or(text.len(), |&(b, _)| b);
            vec![span(file, line, text, b0, b1, rep.to_string())]
        }
        // `alloc.x.Y.<ctor>(args)`（アロケータだけが不足）→ `std.x.Y.<ctor>(args)` に短縮する修正。
        // アロケータだけを取るコンストラクタで、`given == want - 1`（他の引数は渡されて
        // いてアロケータだけが欠けている）に限る。
        "E2001" => {
            let re = Regex::new(r"^([^ ]+) takes (\d+) argument\(s\) but (\d+) given").unwrap();
            let Some(c) = re.captures(msg) else { return vec![] };
            let want: usize = c[2].parse().unwrap_or(0);
            let given: usize = c[3].parse().unwrap_or(0);
            if want < 1 || given != want.saturating_sub(1) {
                return vec![];
            }
            let callee = &c[1];
            let Some((alloc_type, ctor)) = callee.rsplit_once('.') else { return vec![] };
            let Some(alloc) = crate::types::ALLOC_ALIASES.iter().find_map(|(_, a, _)| {
                if *a == alloc_type { Some(*a) } else { None }
            }) else {
                return vec![];
            };
            let Some(std) = crate::types::alloc_std_alias(alloc) else { return vec![] };
            if !crate::types::alloc_ctor_takes_allocator_first(alloc, ctor) {
                return vec![];
            }
            let Some(text) = get(line) else { return vec![] };
            let start = col.wrapping_sub(1);
            let Some(start_byte) = text.char_indices().nth(start).map(|(b, _)| b) else { return vec![] };
            let rest = &text[start_byte..];
            let ctor_pat = format!(".{ctor}");
            let Some(dot) = rest.find(&ctor_pat) else { return vec![] };
            let head = &rest[..dot];
            // `alloc.x.Y` の後ろに `::<型引数>` がある場合はそれを残す。
            let (path, targs) = match head.rfind("::<") {
                Some(p) => (&head[..p], &head[p..]),
                None => (head, ""),
            };
            if path != alloc {
                return vec![];
            }
            let replaced_scalars = head.chars().count();
            vec![Fix {
                file: file.to_string(),
                line,
                col,
                end_line: line,
                end_col: col + replaced_scalars,
                replace: format!("{}{}", std, targs),
            }]
        }
        "E1101" => {
            // 編集距離の「did you mean」は診断の文面に残すだけで、`fix` では当てはめない。
            vec![]
        }
        // 接尾辞のない整数リテラル (D12): 推論した型を接尾辞として足す。
        "E2028" => {
            let re = Regex::new(r"append `([a-z0-9]+)`").unwrap();
            let Some(c) = re.captures(msg) else { return vec![] };
            let Some(text) = get(line) else { return vec![] };
            let cs: Vec<(usize, char)> = text.char_indices().collect();
            let Some(&(b0, _)) = cs.get(col.wrapping_sub(1)) else { return vec![] };
            let mut b1 = b0;
            for &(b, ch) in &cs[col - 1..] {
                if ch.is_ascii_alphanumeric() || ch == '_' || (b == b0 && ch == '-') {
                    b1 = b + ch.len_utf8();
                } else {
                    break;
                }
            }
            if b1 == b0 {
                return vec![];
            }
            vec![span(file, line, text, b1, b1, c[1].to_string())]
        }
        // 構造体リテラルの欄を宣言順に並べ替える (D16)。初期化式に副作用・panic がありうる (呼び出し・添字・`?`) ときは直さない。
        "E2048" => struct_order_fix(file, msg, line, col, lines),
        // 列挙子の欄の名前付け (C4): 宣言 (E2088) と、位置の形の構築・分解 (E2089)。名前は診断の `[fields: ..]` から読む。
        "E2088" => variant_decl_fix(file, msg, line, lines),
        "E2089" => variant_use_fix(file, msg, line, col, lines),
        // 受け手のあるメソッドの経路形の呼び出し (D8): `T.m(&x, a)` を `x.m(a)` にする。
        "E2029" => method_call_fix(file, line, col, lines),
        "E0049" => {
            let Some(text) = get(line) else { return vec![] };
            let bytes: Vec<(usize, char)> = text.char_indices().collect();
            let Some(&(b0, _)) = bytes.get(col.wrapping_sub(1)) else { return vec![] };
            vec![span(file, line, text, b0, b0 + 1, String::new())]
        }
        // match の腕: 次の行が `{` だけなら、`=>` の行末から `{` の行末までを ` {` にして改行を消す。
        "E0057" => {
            let (Some(text), Some(next)) = (get(line), get(line + 1)) else { return vec![] };
            if !text.trim_end().ends_with("=>") || next.trim() != "{" {
                return vec![];
            }
            vec![Fix {
                file: file.to_string(),
                line,
                col: text.trim_end().chars().count() + 1,
                end_line: line + 1,
                end_col: next.trim_end().chars().count() + 1,
                replace: " {".to_string(),
            }]
        }
        // match の腕の本体の代入 `Some(r) => result = r` を、腕の行に `{`、次の行に代入、閉じの `}` の 3 行にする。
        "E0058" => {
            let Some(text) = get(line) else { return vec![] };
            let re = Regex::new(r"^(\s*)(.*?=>)\s*([A-Za-z_][A-Za-z0-9_.]*\s*=[^=>].*)$").unwrap();
            let Some(c) = re.captures(text) else { return vec![] };
            let (indent, head, stmt) = (&c[1], &c[2], c[3].trim_end());
            vec![span(
                file,
                line,
                text,
                0,
                text.len(),
                format!("{}{} {{\n{}    {}\n{}}}", indent, head, indent, stmt, indent),
            )]
        }
        "E0045" => {
            let Some(text) = get(line) else { return vec![] };
            let re = Regex::new(r"^(\s*)(.+?)\s*([-+*/%&|^])=\s*(.+?)\s*$").unwrap();
            let Some(c) = re.captures(text) else { return vec![] };
            let new = format!("{}{} = {} {} {}", &c[1], &c[2], &c[2], &c[3], &c[4]);
            vec![span(file, line, text, 0, text.len(), new)]
        }
        // `as` キャスト (E0042): `x as T` を `T.from_src(x)` に書き換える（`x` が整数型で、幅が広がる変換に限る）。
        // `as` は構文エラーなので検査器に届かず、元の型は直上の `let x: Type =` からしか分からない。
        // 縮小・符号変更は `try_from` が `Result` を返すため機械適用不可。float も `from_*` が無いので直さない。
        "E0042" => {
            let Some(text) = get(line) else { return vec![] };
            let cs: Vec<char> = text.chars().collect();
            let as_pos = col.wrapping_sub(1);
            if as_pos + 2 > cs.len() || &cs[as_pos..as_pos + 2] != ['a', 's'] {
                return vec![];
            }
            // `as` の前の空白を飛ばし、さらに前の識別子（ソース変数名）を取り出す（`.` の直後はフィードアクセスなので除く）。
            let mut s = as_pos;
            while s > 0 && cs[s - 1] == ' ' {
                s -= 1;
            }
            let var_end = s;
            while s > 0 && (cs[s - 1].is_alphanumeric() || cs[s - 1] == '_') {
                s -= 1;
            }
            if s == var_end || s > 0 && cs[s - 1] == '.' {
                return vec![];
            }
            let src_var: String = cs[s..var_end].iter().collect();
            // `as` の後の空白を飛ばし、識別子（目標型）を取り出す。
            let mut e = as_pos + 2;
            while e < cs.len() && cs[e] == ' ' {
                e += 1;
            }
            let ty_start = e;
            while e < cs.len() && (cs[e].is_alphanumeric() || cs[e] == '_' || cs[e] == '.') {
                e += 1;
            }
            if e == ty_start {
                return vec![];
            }
            let target: String = cs[ty_start..e].iter().collect();
            // ソース変数の型を、直上の `let <var>: <Type> =` から探す（関数境界まで）。
            let Some(src_ty) = as_cast_src_type(lines, line, &src_var) else {
                return vec![];
            };
            let int = |t: &str| crate::types::INTS.contains(&t);
            if !int(&src_ty) || !int(&target) {
                return vec![];
            }
            let shape = |t: &str| -> (bool, u32) {
                let signed = t.starts_with('i');
                let bits = match &t[1..] {
                    "size" => 64,
                    n => n.parse().unwrap_or(64),
                };
                (signed, bits)
            };
            let ((ws, wb), (gs, gb)) = (shape(&target), shape(&src_ty));
            let widening = (ws == gs && wb >= gb) || (ws && !gs && wb > gb);
            if !widening {
                return vec![];
            }
            let replace = format!("{target}.from_{src_ty}({src_var})");
            vec![span(file, line, text, s, e, replace)]
        }
        // 演算子の片側だけ参照が多い (types.rs の operator_ref_operands): 単純な名前の被演算子に `*` を足す。
        "E2024" => {
            let re = Regex::new(r"^operands of `([^`]+)` are .*\(the (left|right) operand has more references\)").unwrap_or_else(|_| unreachable!());
            let Some(c) = re.captures(msg) else { return vec![] };
            let Some(text) = get(line) else { return vec![] };
            let bytes: Vec<(usize, char)> = text.char_indices().collect();
            let Some(&(b0, _)) = bytes.get(col.wrapping_sub(1)) else { return vec![] };
            let rest = &text[b0..];
            let id = r"[A-Za-z_][A-Za-z0-9_]*";
            let op = regex::escape(&c[1]);
            let at = if &c[2] == "left" {
                // 左の被演算子が単純な名前 (`c >= ..`)。
                let pat = format!(r"^{}\s*{}\s", id, op);
                if !Regex::new(&pat).unwrap().is_match(rest) {
                    return vec![];
                }
                b0
            } else {
                // 右の被演算子が単純な名前 (`.. >= n`)。左は空白を含まない一語に限る。
                let pat = format!(r"^(\S+\s*{}\s*){}\b([^.(\w\[']|$)", op, id);
                let Some(m) = Regex::new(&pat).unwrap().captures(rest) else { return vec![] };
                b0 + m[1].len()
            };
            vec![span(file, line, text, at, at, "*".to_string())]
        }
        "E2054" => {
            // `m.get(&s)` → `m.get_str(s.as_str())`。その行に `.NAME(` が 1 回だけで、引数が `&名前の鎖` か名前の鎖 (`&String` の値) のとき。
            let re = Regex::new(r"`([a-z_]+)` on a `Hash(?:Map|Set)`").unwrap();
            let Some(c) = re.captures(msg) else { return vec![] };
            let name = &c[1];
            let Some(text) = get(line) else { return vec![] };
            let call = format!(".{}(", name);
            if text.matches(&call).count() != 1 {
                return vec![];
            }
            let at = text.find(&call).unwrap();
            let arg_at = at + call.len();
            let arg = Regex::new(r"^(&(?:mut )?)?([A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)*)\)").unwrap();
            let Some(m) = arg.captures(&text[arg_at..]) else { return vec![] };
            let whole = m.get(0).unwrap();
            vec![span(file, line, text, at + 1, arg_at + whole.end(), format!("{}_str({}.as_str())", name, &m[2]))]
        }
        "E2053" => {
            // 冗長な型の注釈 (D17): `let x: T = e` の `: T ` を外す (`let x = e`)。1 行の `let` に限る。
            let Some(text) = get(line) else { return vec![] };
            let re = Regex::new(r"^\s*let\s+(?:mut\s+)?[^:=]+(:\s*[^=]+\s)=").unwrap();
            let Some(c) = re.captures(text) else { return vec![] };
            let g = c.get(1).unwrap();
            vec![span(file, line, text, g.start(), g.end(), " ".to_string())]
        }
        "E2041" => {
            let Some(text) = get(line) else { return vec![] };
            let indent = text.len() - text.trim_start().len();
            let Some(expr) = text.trim_start().strip_prefix("let _ = ") else { return vec![] };
            if expr.ends_with(['(', ',', '{']) {
                return vec![];
            }
            vec![span(file, line, text, indent, text.len(), format!("core.mem.drop({})", expr))]
        }
        "E2093" => wrapping_fix(file, line, col, msg, lines),
        "E2055" | "E2056" | "E2057" | "E2058" | "E2059" | "E2060" | "E2061" | "E2062" | "E2063" | "E2064" | "E2065" | "E2066" | "E2067" | "E2068" | "E2069" | "E2070" | "E2071" | "E2072" | "E2073" | "E2076" | "E2078" => oneway_fix(code, msg, file, line, col, lines),
        "E2042" => {
            let Some(text) = get(line) else { return vec![] };
            let indent = text.len() - text.trim_start().len();
            let stmt = text.trim_start();
            if stmt.is_empty() || stmt.ends_with(['(', ',', '{']) || stmt.starts_with("//") {
                return vec![];
            }
            vec![span(file, line, text, indent, text.len(), format!("core.mem.drop({})", stmt))]
        }
        "E1020" => {
            let re = Regex::new(r"^unused (parameter|variable) ([a-z][a-z0-9_]*)$").unwrap();
            let Some(c) = re.captures(msg) else { return vec![] };
            let (kind, name) = (&c[1], &c[2]);
            if kind == "parameter" {
                let Some(text) = get(line) else { return vec![] };
                let re = Regex::new(&format!(r"\b{}:", regex::escape(name))).unwrap();
                let Some(m) = re.find(text) else { return vec![] };
                return vec![span(file, line, text, m.start(), m.start() + name.len(), format!("_{}", name))];
            }
            let re = Regex::new(&format!(r"\b(?:let|with) (mut )?({})\b", regex::escape(name))).unwrap();
            let mut n = line;
            while let Some(text) = get(n) {
                if n > line && text.starts_with("end ") {
                    break;
                }
                if let Some(c) = re.captures(text) {
                    let m = c.get(2).unwrap();
                    // 後ろに代入 (`name = ..`) があると `_name` への改名だけでは通らない (E1101)。直さない。
                    let asg = Regex::new(&format!(r"\b{}(\.[a-z0-9_]+)*\s*=[^=]", regex::escape(name))).unwrap();
                    let mut k = n + 1;
                    while let Some(t) = get(k) {
                        if t.starts_with("end ") {
                            break;
                        }
                        if asg.is_match(t) {
                            return vec![];
                        }
                        k += 1;
                    }
                    return vec![span(file, n, text, m.start(), m.end(), format!("_{}", name))];
                }
                n += 1;
            }
            vec![]
        }
        // 効果の完全一致 (D5・D13、tast_rules/effects_exact.rs): 宣言を、メッセージの末尾の ``write `uses [..] panics ..` `` に書き直す。
        // `impls` メソッドのヘッダから `pub` を外す (`pub` はキーワード列の最後、可視性はトレイトと型に従う)。
        "E1123" => {
            let Some(text) = get(line) else { return vec![] };
            let t = text.trim_end();
            let Some(p) = t.rfind(" pub") else { return vec![] };
            let after = &t[p + 4..];
            if !after.chars().all(char::is_whitespace) {
                return vec![];
            }
            let b0 = char_idx(text, p);
            let b1 = text.chars().count();
            if b1 <= b0 {
                return vec![];
            }
            vec![span(file, line, text, b0, b1, String::new())]
        }
        // `mut` でない変数への代入を `let mut` に直す (代入行の名前から `let` 宣言を遡る)。
        // 共有参照越しの代入 (`write through &mut`) は `mut` では直らないので直さない。
        "E3001" => {
            if !msg.contains("is not declared `mut`") {
                return vec![];
            }
            let Some(text) = get(line) else { return vec![] };
            let bytes: Vec<(usize, char)> = text.char_indices().collect();
            let Some(&(b0, _)) = bytes.get(col.wrapping_sub(1)) else { return vec![] };
            let mut e = b0;
            while bytes.get(e).map_or(false, |&(_, ch)| ch.is_alphanumeric() || ch == '_') {
                e += 1;
            }
            if e == b0 {
                return vec![];
            }
            let name = &text[b0..e];
            // 直上から同じ名前の `let <name>` / `let mut <name>` を探す (関数境界で止める)。
            let mut found: Option<(usize, bool)> = None;
            let mut n = line.wrapping_sub(1);
            while n > 0 {
                let Some(t) = get(n) else { break };
                let trimmed = t.trim_start();
                if trimmed.starts_with("fn ") || trimmed.starts_with("end ") {
                    break;
                }
                if trimmed.starts_with("let mut ") || trimmed.starts_with("let ") {
                    let after_let = &trimmed[if trimmed.starts_with("let mut ") { 8 } else { 4 }..];
                    let after_let = after_let.trim_start();
                    if after_let.starts_with(name) {
                        let next = after_let[name.len()..].chars().next();
                        if next.map_or(true, |c| !(c.is_alphanumeric() || c == '_')) {
                            found = Some((n, trimmed.starts_with("let mut ")));
                            break;
                        }
                    }
                }
                n -= 1;
            }
            let Some((decl_line, already_mut)) = found else { return vec![] };
            if already_mut {
                return vec![];
            }
            let dt = get(decl_line).unwrap();
            let indent = dt.len() - dt.trim_start().len();
            let after_indent = &dt[indent..];
            let pref = if after_indent.starts_with("let mut ") { "let mut " } else { "let " };
            let p = indent + pref.len();
            let b = char_idx(dt, p);
            vec![span(file, decl_line, dt, b, b, "mut ".to_string())]
        }
        // ヘッダから ` stack N` を外す (再帰しない `panics never` 関数には不要)。
        "E4011" => {
            let Some(text) = get(line) else { return vec![] };
            let re = Regex::new(r" stack [0-9][0-9_]*").unwrap();
            let Some(m) = re.find(text) else { return vec![] };
            let mut end_byte = m.end();
            if end_byte < text.len() && text.as_bytes()[end_byte] == b' ' {
                end_byte += 1;
            }
            let b0 = char_idx(text, m.start());
            let b1 = char_idx(text, end_byte);
            if b1 <= b0 {
                return vec![];
            }
            vec![span(file, line, text, b0, b1, String::new())]
        }
        // 構造体リテラルの丸括弧を波括弧に直す: `T(a: 1)` → `T { a: 1 }`。
        "E0048" => {
            let Some(text) = get(line) else { return vec![] };
            let bytes: Vec<(usize, char)> = text.char_indices().collect();
            let Some(&(b0, ch0)) = bytes.get(col.wrapping_sub(1)) else { return vec![] };
            if ch0 != '(' {
                return vec![];
            }
            let mut depth = 0i32;
            let mut close: Option<usize> = None;
            let mut j = b0;
            while j < text.len() {
                match text.as_bytes()[j] {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(j);
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            let Some(close) = close else { return vec![] };
            let inner = &text[b0 + 1..close];
            if inner.contains(['(', ')', '{', '}']) {
                return vec![];
            }
            let b0c = char_idx(text, b0);
            let b1c = char_idx(text, close + 1);
            vec![span(file, line, text, b0c, b1c, format!(" {{ {} }}", inner.trim()))]
        }
        // 効果の親の名前 (E4032): 関数の見出しなら E4025 の直し (本体の葉) が先に当たる (cli.rs の cmd_fix が E4032 を後回しに
        // する)。残った所 (本体の決まらない関数・型の位置) は、親の下の葉 (文面の最後の `..`) に置き換える。同じ能力を細かく
        // 書くだけなので広げではない (stage2-steps.md 0.2 の 1)。
        "E4032" | "E4033" => {
            let Some(text) = get(line) else { return vec![] };
            let re = Regex::new(r"effect `([^`]+)`").unwrap();
            let Some(name) = re.captures(msg).map(|c| c[1].to_string()) else { return vec![] };
            let want = if code == "E4032" {
                msg.rsplit_once("otherwise `").and_then(|(_, r)| r.strip_suffix('`')).map(String::from)
            } else {
                msg.split_once("did you mean `").and_then(|(_, r)| r.split_once('`')).map(|(x, _)| x.to_string())
            };
            let Some(want) = want else { return vec![] };
            let bf = text.char_indices().nth(col.saturating_sub(1)).map_or(text.len(), |x| x.0);
            let bt = bf + name.len();
            if text.get(bf..bt) != Some(name.as_str()) {
                return vec![];
            }
            vec![span(file, line, text, bf, bt, want)]
        }
        "E4025" | "E4020" => {
            let Some(text) = get(line) else { return vec![] };
            let Some(want) = msg.rsplit_once("write `").and_then(|(_, r)| r.strip_suffix('`')) else { return vec![] };
            if code == "E4025" {
                // 関数自身の欄は行の最後の `uses [..] panics ..` (前のものは引数・戻り値の関数型の欄)。
                let re = Regex::new(r"uses \[[^\]]*\] panics [A-Za-z]+").unwrap();
                let Some(m) = re.find_iter(text).last() else { return vec![] };
                return vec![span(file, line, text, m.start(), m.end(), want.to_string())];
            }
            // 省略: `stack` / `impls` / `pub` の前 (無ければ行末) に ` uses [..] panics ..` を足す。
            let t = text.trim_end();
            let mut at = t.len();
            for pat in [" stack ", " depth ", " heap ", " impls "] {
                if let Some(p) = t.find(pat) {
                    at = at.min(p);
                }
            }
            if at == t.len() && t.ends_with(" pub") {
                at = t.len() - 4;
            }
            vec![span(file, line, text, at, at, format!(" {}", want))]
        }
        // 呼び出しの引数の型が期待型と参照の段数でちょうど1つだけずれる (E2023)。
        // 暗黙の参照の付与・外しは行わない (4.2)。段数の差が1で、それ以外の型が一致するときだけ機械的に直す:
        // 期待側が1段多い → `&x`、実引数側が1段多い → `*x`。行の中の呼び出しが1つだけで、
        // その引数が単純に特定できるときに限る。
        "E2023" => {
            let re = Regex::new(r"argument (\d+) of `([^`]+)`: expected `([^`]*)`, found `([^`]*)`").unwrap();
            let Some(c) = re.captures(msg) else { return vec![] };
            let k = match c[1].parse::<usize>() { Ok(k) if k > 0 => k - 1, _ => return vec![] };
            let want = &c[3];
            let got = &c[4];
            let (dw, dg) = (ref_depth(want), ref_depth(got));
            let kind = if dw == dg + 1 && strip_one_ref(want) == got {
                b'&'
            } else if dg == dw + 1 && strip_one_ref(got) == want {
                b'*'
            } else {
                return vec![]
            };
            let Some(text) = get(line) else { return vec![] };
            let seg = c[2].rsplit('.').next().unwrap_or(&c[2]);
            let needle = format!("{}(", seg);
            let mut occ = text.match_indices(&needle);
            let (Some(first), None) = (occ.next().map(|(p, _)| p), occ.next()) else { return vec![] };
            let open = first + seg.len(); // 行の中の `(` のバイト位置
            // `(` に対応する `)` と、深さ1のカンマを同じ行の中で探す (文字列・文字リテラルの中は飛ばす)。
            let mut depth = 1i32;
            let mut close: Option<usize> = None;
            let mut commas: Vec<usize> = vec![];
            let mut j = open + 1;
            let bs = text.as_bytes();
            while j < bs.len() {
                match bs[j] {
                    b'"' => {
                        j += 1;
                        while j < bs.len() && bs[j] != b'"' {
                            if bs[j] == b'\\' { j += 1; }
                            j += 1;
                        }
                    }
                    b'\'' => {
                        if j + 1 < bs.len() && bs[j + 1] == b'\\' { j += 2; }
                        while j < bs.len() && bs[j] != b'\'' { j += 1; }
                    }
                    b'(' | b'[' | b'{' => depth += 1,
                    b')' | b']' | b'}' => {
                        depth -= 1;
                        if depth == 0 { close = Some(j); break; }
                    }
                    b',' if depth == 1 => commas.push(j),
                    _ => {}
                }
                j += 1;
            }
            let Some(close) = close else { return vec![] };
            // カンマで区切った各引数のトリム済みのバイト位置。
            let mut segs: Vec<(usize, usize)> = vec![];
            let mut from = open + 1;
            for &comma in &commas {
                segs.push((from, comma));
                from = comma + 1;
            }
            segs.push((from, close));
            let mut trim = |(a, b): (usize, usize)| -> Option<(usize, usize)> {
                let mut a = a;
                while a < b && bs[a] == b' ' { a += 1; }
                let mut b = b;
                while b > a && bs[b - 1] == b' ' { b -= 1; }
                (a < b).then_some((a, b))
            };
            let segs: Vec<(usize, usize)> = segs.into_iter().filter_map(trim).collect();
            let Some(&(a0, a1)) = segs.get(k) else { return vec![] };
            let arg = &text[a0..a1];
            vec![span(file, line, text, a0, a1, format!("{}{}", kind as char, arg))]
        }
        // 取り込みを持つ閉包を型を消した関数値にしている (E4040): `alloc.closure.pack(..)` で包む。
        "E4040" => erase_fix(file, line, col, lines),
        // 呼び出し元の `uses` に足りない効果を追加する (E4001)。APIを変えるので `pub` の関数は `--weaken` の時だけ直す。
        "E4001" => {
            let re = Regex::new(r"uses effect `([^`]+)`").unwrap();
            let Some(c) = re.captures(msg) else { return vec![] };
            let eff = &c[1];
            let Some(h) = caller_header(lines, line) else { return vec![] };
            let Some(text) = get(h) else { return vec![] };
            // `core.ops.Drop.drop` は `uses [] panics never` で固定なので、広げると直せない E4021 に替わるだけ。
            if (is_pub_header(text) && !weaken) || text.contains("impls core.ops.Drop") {
                return vec![];
            }
            // 呼び先の効果変数 (大文字の名前) は、呼び出し元が `E: uses` と宣言していなければ書くと E4033 になるだけ。
            if eff.starts_with(|c: char| c.is_ascii_uppercase())
                && !Regex::new(&format!(r"\b{}\s*:\s*uses\b", regex::escape(eff))).unwrap().is_match(text)
            {
                return vec![];
            }
            let re = Regex::new(r"uses \[([^\]]*)\]").unwrap();
            // 関数自身の欄は行の最後の `uses [..]` (前のものは引数の関数型の欄)。
            let Some(m) = re.find_iter(text).last() else { return vec![] };
            let mut effs: Vec<&str> = m.as_str()[6..].trim_end_matches(']').split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
            if effs.iter().any(|&e| e == eff) {
                return vec![];
            }
            effs.push(eff);
            effs.sort();
            // 置き換えの範囲は `uses [...]` 全体なので、`uses ` のキーワードを残す。
            let new = if effs.is_empty() { "uses []".to_string() } else { format!("uses [{}]", effs.join(", ")) };
            let b0 = char_idx(text, m.start());
            let b1 = char_idx(text, m.end());
            vec![span(file, h, text, b0, b1, new)]
        }
        // 呼び出し元の `panics never` を `panics may` にする (E4002)。APIを変えるので `pub` の関数は `--weaken` の時だけ直す。
        "E4002" => {
            let Some(h) = caller_header(lines, line) else { return vec![] };
            let Some(text) = get(h) else { return vec![] };
            // `core.ops.Drop.drop` は `uses [] panics never` で固定なので、広げると直せない E4021 に替わるだけ。
            if (is_pub_header(text) && !weaken) || text.contains("impls core.ops.Drop") {
                return vec![];
            }
            let re = Regex::new(r"\bpanics never\b").unwrap();
            let Some(m) = re.find_iter(text).last() else { return vec![] };
            let b0 = char_idx(text, m.start());
            let b1 = char_idx(text, m.end());
            vec![span(file, h, text, b0, b1, "panics may".to_string())]
        }
        // 下ろせない形 (段 1b の D3-2): d3-unsupported.md の fix の行を、同じ意味で下ろせる形に書き換える。
        "E9041" => match crate::d3_table::classify(msg).map(|r| r.row) {
            Some(row) => d3_fix(row, file, line, lines).into_iter().collect(),
            None => vec![],
        },
        // `&mut` で使う場所の束縛を `let mut` にする (E3031)。文面から変数名を得て、`let` 宣言を遡る。
        "E3031" => {
            let re = Regex::new(r"declare it with `let mut ([A-Za-z_][A-Za-z0-9_]*)`").unwrap();
            let Some(c) = re.captures(msg) else { return vec![] };
            let name = &c[1];
            add_mut_to_let(file, line, name, lines)
        }
        // 型が決まらない `let` 束縛に、推論された具体型の注釈を足す (E2044)。
        // 束縛が単純な名前で、推論型に穴がないときだけ機械的に直す。
        "E2044" => {
            let re = Regex::new(r"inferred so far: `([^`]+)`").unwrap();
            let Some(c) = re.captures(msg) else { return vec![] };
            let ty = &c[1];
            if !is_concrete_type(ty) {
                return vec![];
            }
            let Some(text) = get(line) else { return vec![] };
            let re = Regex::new(r"^\s*let (?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*=").unwrap();
            let Some(m) = re.captures(text) else { return vec![] };
            let name_end = m.get(1).unwrap().end();
            vec![span(file, line, text, name_end, name_end, format!(": {}", ty))]
        }
        _ => vec![],
    }
}

/// 同じファイルの修正を適用する。重なるものは後のものを捨てる。適用した件数を返す。
pub fn apply(text: &str, fixes: &[Fix]) -> (String, usize) {
    let lines: Vec<&str> = text.split('\n').collect();
    // 行頭からの文字位置を、テキスト全体のバイト位置へ変換する。
    let mut starts = vec![0usize];
    for l in &lines {
        starts.push(starts.last().unwrap() + l.len() + 1);
    }
    let to_byte = |line: usize, col: usize| -> Option<usize> {
        let l = lines.get(line.checked_sub(1)?)?;
        let mut idx = l.len();
        for (n, (b, _)) in l.char_indices().enumerate() {
            if n + 1 == col {
                idx = b;
                break;
            }
        }
        if col == l.chars().count() + 1 {
            idx = l.len();
        }
        Some(starts[line - 1] + idx)
    };
    let mut spans: Vec<(usize, usize, &str)> = fixes
        .iter()
        .filter_map(|f| Some((to_byte(f.line, f.col)?, to_byte(f.end_line, f.end_col)?, f.replace.as_str())))
        .collect();
    spans.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    let mut out = String::new();
    let mut pos = 0;
    let mut n = 0;
    for (s, e, r) in spans {
        if s < pos || e < s || e > text.len() {
            continue;
        }
        out.push_str(&text[pos..s]);
        out.push_str(r);
        pos = e;
        n += 1;
    }
    out.push_str(&text[pos..]);
    (out, n)
}

/// `T.m(&x, a, b)` / `m.f(x)` (位置 `line`:`col` から始まる呼び出し) を `x.m(a, b)` にする修正 (D8)。受け手は先頭の `&` `&mut ` を外す。
/// `*r` や演算子を含む受け手は括弧で包む (`(*r).m()` は `ksn fmt` が `r.m()` にする)。複数行の呼び出しも書き換える。
fn method_call_fix(file: &str, line: usize, col: usize, lines: &[String]) -> Vec<Fix> {
    let mut cs: Vec<(char, usize, usize)> = vec![];
    for (k, l) in lines.iter().enumerate().skip(line.saturating_sub(1)) {
        for (i, ch) in l.chars().enumerate() {
            if k + 1 == line && i + 1 < col {
                continue;
            }
            cs.push((ch, k + 1, i + 1));
        }
        cs.push(('\n', k + 1, l.chars().count() + 1));
        if cs.len() > 6000 {
            break;
        }
    }
    let mut i = 0;
    while i < cs.len() && (cs[i].0.is_ascii_alphanumeric() || cs[i].0 == '_' || cs[i].0 == '.') {
        i += 1;
    }
    if i == 0 || i >= cs.len() || cs[i].0 != '(' {
        return vec![];
    }
    let path: String = cs[..i].iter().map(|c| c.0).collect();
    let Some(m) = path.rsplit('.').next().filter(|m| !m.is_empty() && path.contains('.')) else { return vec![] };
    let open = i;
    // 引数の区切り (深さ 1 のカンマ) と閉じ括弧を探す。文字列・文字リテラルの中は飛ばす。
    let mut depth = 0i32;
    let mut commas: Vec<usize> = vec![];
    let mut close = None;
    let mut j = open;
    while j < cs.len() {
        let ch = cs[j].0;
        match ch {
            '"' => {
                j += 1;
                while j < cs.len() && cs[j].0 != '"' {
                    if cs[j].0 == '\\' {
                        j += 1;
                    }
                    j += 1;
                }
            }
            '\'' => {
                if cs.get(j + 1).map_or(false, |c| c.0 == '\\') {
                    j += 2;
                    while j < cs.len() && cs[j].0 != '\'' {
                        j += 1;
                    }
                } else if cs.get(j + 2).map_or(false, |c| c.0 == '\'') {
                    j += 2;
                }
            }
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(j);
                    break;
                }
            }
            ',' if depth == 1 => commas.push(j),
            _ => {}
        }
        j += 1;
    }
    let Some(close) = close else { return vec![] };
    let txt = |a: usize, b: usize| -> String { cs[a..b].iter().map(|c| c.0).collect() };
    let first_end = commas.first().copied().unwrap_or(close);
    let a0 = txt(open + 1, first_end);
    let a0 = a0.trim();
    if a0.is_empty() {
        return vec![];
    }
    let recv = a0.strip_prefix("&mut ").or_else(|| a0.strip_prefix('&')).unwrap_or(a0).trim_start().to_string();
    let needs = {
        let mut d = 0i32;
        let mut in_str = false;
        let mut flag = recv.starts_with(|c| matches!(c, '*' | '-' | '!' | '&'));
        let rc: Vec<char> = recv.chars().collect();
        let mut k = 0;
        while k < rc.len() {
            let c = rc[k];
            if in_str {
                if c == '\\' {
                    k += 1;
                } else if c == '"' {
                    in_str = false;
                }
            } else if c == '"' {
                in_str = true;
            } else if matches!(c, '(' | '[' | '{') {
                d += 1;
            } else if matches!(c, ')' | ']' | '}') {
                d -= 1;
            } else if d == 0 && (matches!(c, '+' | '*' | '/' | '%' | '|' | '^' | '<' | '>' | '=') || (c == ' ' && rc.get(k + 1) == Some(&'i') && rc.get(k + 2) == Some(&'s'))) {
                flag = true;
            } else if d == 0 && matches!(c, '-' | '&' | '!') && k > 0 {
                flag = true;
            }
            k += 1;
        }
        flag
    };
    let rest = if commas.is_empty() { String::new() } else { txt(commas[0] + 1, close).trim_start_matches(' ').to_string() };
    let rest = rest.trim_end_matches(|c: char| c == ',').to_string();
    let recv = if needs { format!("({})", recv) } else { recv };
    // 1 引数 1 行の折り返し (`T.m(` / 受け手 `,` / 残りの引数 `,` / `)`) は、行の並びのまま残す (末尾の `,` と `)` の行も)。
    // 後ろの `ksn fmt` が、残りが閉包だけなら頭を呼び出しの行に置く形にそろえる。
    let multi = !commas.is_empty() && txt(commas[0] + 1, close).starts_with('\n') && txt(open + 1, commas[0]).starts_with('\n');
    let call = if multi {
        format!("{}.{}({})", recv, m, txt(commas[0] + 1, close))
    } else {
        format!("{}.{}({})", recv, m, rest.trim_end())
    };
    let (el, ec) = (cs[close].1, cs[close].2 + 1);
    vec![Fix { file: file.to_string(), line, col, end_line: el, end_col: ec, replace: call }]
}

/// `T { b: e2, a: e1 }` を宣言順 (メッセージの `: a, b` の並び) にする修正 (D16)。リテラルは 1 行 (折り返せない)。
fn struct_order_fix(file: &str, msg: &str, line: usize, col: usize, lines: &[String]) -> Vec<Fix> {
    let Some(order) = msg.rsplit_once(": ").map(|(_, o)| o.split(", ").map(String::from).collect::<Vec<String>>()) else { return vec![] };
    let Some(text) = lines.get(line.wrapping_sub(1)) else { return vec![] };
    let cs: Vec<char> = text.chars().collect();
    let Some(open) = (col.saturating_sub(1)..cs.len()).find(|&i| cs[i] == '{') else { return vec![] };
    // 正規形 (1 行 1 欄): `{` で行が終わる。欄の行 (字下げ +4 の `名前: 値`) の塊を並べ替える。
    if cs[open + 1..].iter().all(|c| c.is_whitespace()) {
        let ind = text.chars().take_while(|c| *c == ' ').count();
        let Some(off) = lines[line..].iter().position(|l| l.chars().take_while(|c| *c == ' ').count() == ind && l.trim_start().starts_with('}')) else { return vec![] };
        let close_line = line + 1 + off;
        let mut groups: Vec<(String, Vec<String>)> = vec![];
        for l in &lines[line..close_line - 1] {
            let li = l.chars().take_while(|c| *c == ' ').count();
            let t = l.trim();
            let head = t.split_once(':').map(|(n, _)| n.trim().to_string());
            match head {
                Some(n) if li == ind + 4 && !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '_') => groups.push((n, vec![l.clone()])),
                _ => match groups.last_mut() {
                    Some(g) => g.1.push(l.clone()),
                    None => return vec![],
                },
            }
        }
        // 副作用・panic がありうる式 (呼び出し・添字・`?`・ブロック・クロージャ) があれば直さない。
        for (_, ls) in &groups {
            let init = ls.join(" ");
            let init = init.split_once(':').map_or("", |x| x.1).to_string();
            let ic: Vec<char> = init.chars().collect();
            for (k, c) in ic.iter().enumerate() {
                let prev = if k > 0 { ic[k - 1] } else { ' ' };
                if matches!(c, '(' | '[') && (prev.is_alphanumeric() || matches!(prev, '_' | ')' | ']' | '>')) || matches!(c, '?' | '{') {
                    return vec![];
                }
            }
        }
        let mut out: Vec<String> = vec![];
        for n in &order {
            let Some((_, ls)) = groups.iter().find(|(x, _)| x == n) else { return vec![] };
            out.extend(ls.iter().cloned());
        }
        if out.len() != close_line - 1 - line {
            return vec![];
        }
        let new = out.join("\n") + "\n";
        return vec![Fix { file: file.to_string(), line: line + 1, col: 1, end_line: close_line, end_col: 1, replace: new }];
    }
    // 欄 (深さ 1 のカンマ区切り) を集める。文字列・文字リテラルの中は飛ばす。
    let mut depth = 0i32;
    let mut items: Vec<(usize, usize)> = vec![];
    let mut from = open + 1;
    let mut close = None;
    let mut j = open;
    while j < cs.len() {
        match cs[j] {
            '"' => {
                j += 1;
                while j < cs.len() && cs[j] != '"' {
                    if cs[j] == '\\' {
                        j += 1;
                    }
                    j += 1;
                }
            }
            '\'' => {
                if cs.get(j + 1) == Some(&'\\') {
                    j += 2;
                    while j < cs.len() && cs[j] != '\'' {
                        j += 1;
                    }
                } else if cs.get(j + 2) == Some(&'\'') {
                    j += 2;
                }
            }
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    items.push((from, j));
                    close = Some(j);
                    break;
                }
            }
            ',' if depth == 1 => {
                items.push((from, j));
                from = j + 1;
            }
            _ => {}
        }
        j += 1;
    }
    let Some(close) = close else { return vec![] };
    let mut by_name: Vec<(String, String)> = vec![];
    for (a, b) in items {
        let seg: String = cs[a..b].iter().collect();
        let seg = seg.trim().to_string();
        if seg.is_empty() {
            continue;
        }
        let Some((n, init)) = seg.split_once(':') else { return vec![] };
        // 副作用・panic がありうる式 (呼び出し・添字・`?`・ブロック・クロージャ) があれば直さない。
        let ic: Vec<char> = init.chars().collect();
        for (k, c) in ic.iter().enumerate() {
            let prev = if k > 0 { ic[k - 1] } else { ' ' };
            if matches!(c, '(' | '[') && (prev.is_alphanumeric() || matches!(prev, '_' | ')' | ']' | '>')) || matches!(c, '?' | '{') {
                return vec![];
            }
        }
        by_name.push((n.trim().to_string(), init.trim().to_string()));
    }
    let mut out: Vec<String> = vec![];
    for n in &order {
        let Some((_, init)) = by_name.iter().find(|(x, _)| x == n) else { return vec![] };
        out.push(format!("{}: {}", n, init));
    }
    if out.len() != by_name.len() {
        return vec![];
    }
    let new = format!("{{ {} }}", out.join(", "));
    vec![Fix { file: file.to_string(), line, col: open + 1, end_line: line, end_col: close + 2, replace: new }]
}

/// 書き方は 1 通りの規則 (規則 O、`tast_rules/oneway.rs`) の直し。行の中で一意に決まる形だけ直す (それ以外は直さず診断だけ残す)。
fn oneway_fix(code: &str, msg: &str, file: &str, line: usize, col: usize, lines: &[String]) -> Vec<Fix> {
    let Some(text) = lines.get(line.wrapping_sub(1)).map(|s| s.as_str()) else { return vec![] };
    let ident_before = |at: usize| -> usize {
        let head = &text[..at];
        head.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').map(char::len_utf8).sum()
    };
    match code {
        "E2057" => {
            let word = if msg.contains("`core.panic.unreachable`") { "unreachable" } else { "todo" };
            let call = format!("core.panic.{word}()");
            if text.matches(&call).count() != 1 {
                return vec![];
            }
            let at = text.find(&call).unwrap();
            vec![span(file, line, text, at, at + call.len(), format!("core.panic.panic(\"{word}\")"))]
        }
        "E2058" => {
            let Some(old) = ["sort_unstable_by", "sort_unstable"].into_iter().find(|n| msg.contains(&format!("`{n}`"))) else { return vec![] };
            let pat = format!("{old}(");
            if text.matches(&pat).count() != 1 {
                return vec![];
            }
            let at = text.find(&pat).unwrap();
            if text[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                return vec![];
            }
            let new = old.replacen("sort_unstable", "sort", 1);
            vec![span(file, line, text, at, at + old.len(), new)]
        }
        "E2059" => {
            let call = "core.check.is_true(";
            if text.matches(call).count() != 1 {
                return vec![];
            }
            let start = text.find(call).unwrap();
            let open = start + call.len();
            let mut depth = 1usize;
            let mut close = None;
            let mut eqs = vec![];
            for (i, c) in text[open..].char_indices() {
                match c {
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(open + i);
                            break;
                        }
                    }
                    '"' => return vec![],
                    _ => {}
                }
            }
            let Some(close) = close else { return vec![] };
            // 括弧の中の `==` は深さ 1 の 1 か所だけ。
            let inner = &text[open..close];
            let mut d = 0i32;
            let b = inner.as_bytes();
            let mut i = 0;
            while i < b.len() {
                match b[i] {
                    b'(' | b'[' | b'{' => d += 1,
                    b')' | b']' | b'}' => d -= 1,
                    b'=' if d == 0 && i + 1 < b.len() && b[i + 1] == b'=' => {
                        eqs.push(i);
                        i += 1;
                    }
                    _ => {}
                }
                i += 1;
            }
            if eqs.len() != 1 {
                return vec![];
            }
            let (a, c) = (inner[..eqs[0]].trim(), inner[eqs[0] + 2..].trim());
            if a.is_empty() || c.is_empty() {
                return vec![];
            }
            vec![span(file, line, text, start, close + 1, format!("core.check.eq({a}, {c})"))]
        }
        "E2060" => {
            for pat in [".trim_start().trim_end()", ".trim_end().trim_start()"] {
                if text.matches(pat).count() == 1 {
                    let at = text.find(pat).unwrap();
                    return vec![span(file, line, text, at, at + pat.len(), ".trim()".into())];
                }
            }
            vec![]
        }
        "E2061" if msg.contains("alloc.fmt.write") => {
            let head = "alloc.fmt.write(&mut ";
            if text.matches(head).count() != 1 {
                return vec![];
            }
            let at = text.find(head).unwrap();
            let rest = &text[at + head.len()..];
            let Some(c) = rest.find(", &\"") else { return vec![] };
            let name = &rest[..c];
            let lit_from = c + 4;
            let Some(rel) = rest[lit_from..].find('"') else { return vec![] };
            let lit = &rest[lit_from..lit_from + rel];
            if name.is_empty() || name.contains(['(', ')', ',', ' ']) || lit.contains('\\') || !rest[lit_from + rel + 1..].starts_with(')') {
                return vec![];
            }
            vec![span(file, line, text, at, at + head.len() + lit_from + rel + 2, format!("{name}.push_str(\"{lit}\")"))]
        }
        "E2061" => {
            let head = ".push_display(&\"";
            if text.matches(head).count() != 1 {
                return vec![];
            }
            let at = text.find(head).unwrap();
            let lit_from = at + head.len();
            let Some(rel) = text[lit_from..].find('"') else { return vec![] };
            let lit_end = lit_from + rel; // 閉じの `"` の位置
            if !text[lit_end + 1..].starts_with(')') || text[lit_from..lit_end].contains('\\') {
                return vec![];
            }
            let body = &text[lit_from..lit_end];
            vec![span(file, line, text, at, lit_end + 2, format!(".push_str(\"{body}\")"))]
        }
        "E2065" => {
            if text.matches(".clone()").count() != 1 {
                return vec![];
            }
            let at = text.find(".clone()").unwrap();
            // 受け手は名前と `.` だけ。
            let n = text[..at].chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.').map(char::len_utf8).sum::<usize>();
            if n == 0 || text[..at - n].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == ')' || c == ']') {
                return vec![];
            }
            vec![span(file, line, text, at, at + 8, String::new())]
        }
        "E2066" => {
            let Some(c) = ["<=", ">=", "<", ">"].into_iter().find(|c| msg.contains(&format!("`!(a {c} b)`"))) else { return vec![] };
            let new = match c { "<" => ">=", "<=" => ">", ">" => "<=", _ => "<" };
            if text.matches("!(").count() != 1 {
                return vec![];
            }
            let start = text.find("!(").unwrap();
            let open = start + 2;
            let mut depth = 1i32;
            let mut close = None;
            let mut ops = vec![];
            let b = text.as_bytes();
            for i in open..b.len() {
                match b[i] {
                    b'(' | b'[' | b'{' => depth += 1,
                    b')' | b']' | b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(i);
                            break;
                        }
                    }
                    b'"' | b'\'' | b'&' | b'|' => return vec![],
                    b'<' | b'>' if depth == 1 => ops.push(i),
                    _ => {}
                }
            }
            let Some(close) = close else { return vec![] };
            let inner = &text[open..close];
            let Some(rel) = inner.find(&format!(" {c} ")) else { return vec![] };
            if inner.matches(&format!(" {c} ")).count() != 1 || ops.len() != 1 || inner.contains("=>") || inner.contains("->") || inner.contains("::<") {
                return vec![];
            }
            let (a, r) = (&inner[..rel], &inner[rel + c.len() + 2..]);
            // 周りは式の頭と終わり (`if` `&&` `||` `(` `=` `,` の後、行の終わり `{` `&&` `||` `)` `,` の前)。
            let before = text[..start].trim_end();
            let after = text[close + 1..].trim_start();
            let ok_before = before.is_empty() || ["if", "while", "(", "=", "&&", "||", ",", "return"].iter().any(|w| before.ends_with(w));
            let ok_after = after.is_empty() || after.starts_with(['{', ')', ',']) || after.starts_with("&&") || after.starts_with("||");
            if !ok_before || !ok_after || a.is_empty() || r.is_empty() {
                return vec![];
            }
            vec![span(file, line, text, start, close + 1, format!("{a} {new} {r}"))]
        }
        "E2067" => {
            // `col` は oneway 側で特定した `::<` の列 (同じ行に複数の `::<` があるときの修正対象)。
            // 列不明 (0) のときは、`::<` が 1 つだけの行だけ直す (従来どおり)。
            let at: Option<usize> = if col > 0 {
                text.char_indices()
                    .nth(col.wrapping_sub(1))
                    .and_then(|(b, _)| text[b..].starts_with("::<").then_some(b))
            } else {
                None
            };
            let at = match at {
                Some(a) => a,
                None => {
                    if text.matches("::<").count() != 1 {
                        return vec![];
                    }
                    text.find("::<").unwrap()
                }
            };
            let mut depth = 0i32;
            for (i, c) in text[at + 2..].char_indices() {
                match c {
                    '<' => depth += 1,
                    '>' => {
                        depth -= 1;
                        if depth == 0 {
                            let end = at + 2 + i + 1;
                            if !text[end..].starts_with('(') {
                                return vec![];
                            }
                            return vec![span(file, line, text, at, end, String::new())];
                        }
                    }
                    _ => {}
                }
            }
            vec![]
        }
        "E2062" if msg.starts_with('[') => identity_fix(file, line, msg, text),
        "E2072" => {
            let Some(name) = msg.strip_prefix("`let mut ").and_then(|r| r.split('`').next()) else { return vec![] };
            let pat = format!("let mut {name}");
            let Some(at) = text.find(&pat) else { return vec![] };
            if text.matches(&pat).count() != 1 || text[at + pat.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_') || !text[..at].trim().is_empty() {
                return vec![];
            }
            vec![span(file, line, text, at + 4, at + 8, String::new())]
        }
        "E2073" => closure_fix(file, line, lines),
        "E2076" => combinator_fix(file, line, msg, lines),
        "E2078" => underscore_let_fix(file, line, msg, lines),
        "E2056" => {
            // 直せると書いた診断 (入れ子・腕の `_名前`) だけ。行に単語として 1 回だけ現れる `_名前` を `_` にする。
            let Some(name) = msg.strip_prefix('`').and_then(|r| r.split('`').next()) else { return vec![] };
            if !msg.contains("write `_`") {
                return vec![];
            }
            let re = Regex::new(&format!(r"\b{}\b", regex::escape(name))).unwrap();
            let ms: Vec<_> = re.find_iter(text).collect();
            if ms.len() != 1 {
                return vec![];
            }
            vec![span(file, line, text, ms[0].start(), ms[0].end(), "_".into())]
        }
        "E2068" | "E2069" => match_fix(code, file, line, lines),
        "E2070" => while_fix(file, line, msg, lines),
        "E2071" => some_lit_fix(file, line, msg, text),
        "E2062" => {
            let Some(name) = ["wrapping_add", "wrapping_sub", "wrapping_mul"].into_iter().find(|n| msg.contains(&format!("`.{n}(..)`"))) else { return vec![] };
            let lit = if name == "wrapping_mul" { "1" } else { "0" };
            let head = format!(".{name}({lit}");
            if text.matches(&head).count() != 1 {
                return vec![];
            }
            let at = text.find(&head).unwrap();
            let rest = &text[at + head.len()..];
            let suffix_len = rest.chars().take_while(|c| c.is_alphanumeric()).map(char::len_utf8).sum::<usize>();
            let after = &rest[suffix_len..];
            if !after.starts_with(')') || rest[..suffix_len].starts_with(|c: char| c.is_ascii_digit()) {
                return vec![];
            }
            vec![span(file, line, text, at, at + head.len() + suffix_len + 1, String::new())]
        }
        "E2064" => {
            let head = ".from_str_radix(";
            if text.matches(head).count() != 1 {
                return vec![];
            }
            let at = text.find(head).unwrap();
            // `T.from_str_radix(arg, 10)` → `T.parse(arg)`。引数は 1 つめに `,` を含まない形だけ。
            let rest = &text[at + head.len()..];
            let Some(close) = rest.find(')') else { return vec![] };
            let inner = &rest[..close];
            let Some((a, r)) = inner.split_once(", ") else { return vec![] };
            let rn = r.trim_end_matches(|c: char| c.is_alphabetic() || c.is_ascii_digit() && false);
            if a.contains(['(', ')', ',']) || !(rn == "10" || r.starts_with("10") && r[2..].chars().all(|c| c.is_alphanumeric())) {
                return vec![];
            }
            vec![span(file, line, text, at, at + head.len() + close + 1, format!(".parse({a})"))]
        }
        "E2063" => {
            let head = ".then_some(";
            if text.matches(head).count() != 1 {
                return vec![];
            }
            let at = text.find(head).unwrap();
            let n = ident_before(at);
            if n == 0 || text[..at - n].ends_with(|c: char| c == '.' || c == '_' || c.is_alphanumeric()) {
                return vec![];
            }
            let start = at - n;
            let rest = &text[at + head.len()..];
            let mut depth = 1usize;
            let mut close = None;
            for (i, c) in rest.char_indices() {
                match c {
                    '"' | '\'' => return vec![],
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let Some(close) = close else { return vec![] };
            let (recv, v) = (&text[start..at], &rest[..close]);
            // 1 行ブロックは書けないので、複数行の `if` 式にする (ブロックの中身は字下げ + 4)。式の前後が `if` の式に置き換えてよい位置
            // (`(` `,` `[` `=` `return` の後、`)` `,` `]` `}` か行末の前) のときだけ。メソッド連鎖や演算子の途中は直さない。
            let ind: String = text.chars().take_while(|c| *c == ' ').collect();
            let before = text[..start].trim_end();
            let tail = &text[at + head.len() + close + 1..];
            let after = tail.trim_start();
            let ok_before = before.ends_with(['(', ',', '[', '=']) && !before.ends_with("==") || before.ends_with("return") || before.is_empty();
            let ok_after = after.is_empty() || after.starts_with([')', ',', ']', '}']);
            if !ok_before || !ok_after || text[..start].ends_with("= =") {
                return vec![];
            }
            vec![span(file, line, text, start, at + head.len() + close + 1, format!("if {recv} {{\n{ind}    Some({v})\n{ind}}} else {{\n{ind}    None\n{ind}}}"))]
        }
        "E2055" => {
            // `recv.is_some()` 等の形 (受け手は単純な名前だけ)。
            let method = [("is_some", "Some(_)"), ("is_none", "None"), ("is_ok", "Ok(_)"), ("is_err", "Err(_)")]
                .into_iter()
                .find(|(m, _)| msg.contains(&format!("`.{m}()`")));
            if let Some((m, pat)) = method {
                let call = format!(".{m}()");
                if text.matches(&call).count() != 1 {
                    return vec![];
                }
                let at = text.find(&call).unwrap();
                let n = ident_before(at);
                if n == 0 || text[..at - n].ends_with(|c: char| c == '.' || c == '_' || c.is_alphanumeric()) {
                    return vec![];
                }
                let start = at - n;
                let after = text[at + call.len()..].trim_start();
                if !(after.is_empty() || after.starts_with([')', '{', ',', ';', '&', '|'])) {
                    return vec![];
                }
                let recv = &text[start..at];
                let neg = text[..start].ends_with('!');
                let rep = if neg { format!("({recv} is {pat})") } else { format!("{recv} is {pat}") };
                return vec![span(file, line, text, start, at + call.len(), rep)];
            }
            // `x == None` / `x != None` (左の受け手は単純な名前)。
            for (op, neg) in [(" == None", false), (" != None", true)] {
                if text.matches(op).count() != 1 {
                    continue;
                }
                let at = text.find(op).unwrap();
                let n = ident_before(at);
                if n == 0 || text[..at - n].ends_with(|c: char| c == '.' || c == '_' || c.is_alphanumeric()) || text[..at - n].ends_with('!') {
                    return vec![];
                }
                let start = at - n;
                let recv = &text[start..at];
                let rep = if neg { format!("{recv} is Some(_)") } else { format!("{recv} is None") };
                return vec![span(file, line, text, start, at + op.len(), rep)];
            }
            vec![]
        }
        _ => vec![],
    }
}


/// 位置 `end` (バイト) の直前にある、名前と `.` だけの式の長さ。
fn simple_back(text: &str, end: usize) -> usize {
    text[..end].chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.').map(char::len_utf8).sum()
}

/// E2062 の `[タグ]` ごとの書き換え。行の中で形が 1 か所に決まるときだけ直す。
fn identity_fix(file: &str, line: usize, msg: &str, text: &str) -> Vec<Fix> {
    let tag = msg[1..].split(']').next().unwrap_or("");
    let lit_ok = |s: &str| !s.is_empty() && s.chars().next().unwrap().is_ascii_digit() && s.chars().all(|c| c.is_alphanumeric() || c == '_');
    let once = |pat: &str| (text.matches(pat).count() == 1).then(|| text.find(pat).unwrap());
    match tag {
        "neg2" => {
            let pat = ".wrapping_neg().wrapping_neg()";
            once(pat).map_or(vec![], |at| vec![span(file, line, text, at, at + pat.len(), String::new())])
        }
        "addsub" => {
            for (a, b) in [(".wrapping_add(", ".wrapping_sub("), (".wrapping_sub(", ".wrapping_add(")] {
                let Some(at) = once(a) else { continue };
                let rest = &text[at + a.len()..];
                let Some(c) = rest.find(')') else { continue };
                let lit = &rest[..c];
                let tail = format!("){b}{lit})");
                if lit_ok(lit) && rest[c..].starts_with(&tail) {
                    return vec![span(file, line, text, at, at + a.len() + c + tail.len(), String::new())];
                }
            }
            vec![]
        }
        "call0" => {
            for m in [".wrapping_shl(", ".wrapping_shr(", ".shl(", ".shr("] {
                if text.matches(m).count() == 1 {
                    let at = text.find(m).unwrap();
                    let rest = &text[at + m.len()..];
                    if let Some(c) = rest.find(')') {
                        let lit = &rest[..c];
                        if lit.starts_with('0') && lit_ok(lit) && lit.trim_start_matches('0').chars().next().map_or(true, |ch| ch.is_alphabetic()) {
                            return vec![span(file, line, text, at, at + m.len() + c + 1, String::new())];
                        }
                    }
                }
            }
            vec![]
        }
        "maxmin" => {
            for m in [".max(", ".min("] {
                let Some(at) = once(m) else { continue };
                let n = simple_back(text, at);
                let rest = &text[at + m.len()..];
                let Some(c) = rest.find(')') else { continue };
                if n > 0 && rest[..c] == text[at - n..at] {
                    return vec![span(file, line, text, at, at + m.len() + c + 1, String::new())];
                }
            }
            vec![]
        }
        "bit0" | "ones" => {
            let ops: &[&str] = if tag == "ones" { &["&"] } else { &["|", "^"] };
            for op in ops {
                let pat = format!(" {op} ");
                if text.matches(&pat).count() != 1 {
                    continue;
                }
                let at = text.find(&pat).unwrap();
                let (n, rest) = (simple_back(text, at), &text[at + pat.len()..]);
                let rl = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.').map(char::len_utf8).sum::<usize>();
                let lit = &rest[..rl];
                let ok_lit = |l: &str| (lit_ok(l) || (tag == "ones" && l.starts_with("core.num.") && l.ends_with(".MAX"))) && (tag == "ones" || l.starts_with('0') && l.trim_start_matches('0').chars().next().map_or(true, |ch| ch.is_alphabetic()));
                // 右がリテラル: `x | 0u32` の ` | 0u32` を消す。左がリテラル: `0u32 | x` の `0u32 | ` を消す。
                if n > 0 && ok_lit(lit) && !text[at - n..at].chars().next().unwrap().is_ascii_digit() {
                    return vec![span(file, line, text, at, at + pat.len() + rl, String::new())];
                }
                let ll = &text[at - n..at];
                if n > 0 && ok_lit(ll) && rl > 0 && !rest.starts_with(|c: char| c.is_ascii_digit()) {
                    return vec![span(file, line, text, at - n, at + pat.len(), String::new())];
                }
            }
            vec![]
        }
        "same==" | "same!=" => {
            let op = if tag == "same==" { " == " } else { " != " };
            let Some(at) = once(op) else { return vec![] };
            let n = simple_back(text, at);
            let rest = &text[at + op.len()..];
            let rl = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.').map(char::len_utf8).sum::<usize>();
            if n > 0 && rl == n && text[at - n..at] == rest[..rl] {
                return vec![span(file, line, text, at - n, at + op.len() + rl, if tag == "same==" { "true" } else { "false" }.into())];
            }
            vec![]
        }
        t if t.starts_with("subself:") => {
            let ty = &t["subself:".len()..];
            let pat = ".wrapping_sub(";
            let Some(at) = once(pat) else { return vec![] };
            let n = simple_back(text, at);
            let rest = &text[at + pat.len()..];
            let Some(c) = rest.find(')') else { return vec![] };
            if n > 0 && rest[..c] == text[at - n..at] && matches!(ty, "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8" | "i16" | "i32" | "i64" | "i128" | "isize") {
                return vec![span(file, line, text, at - n, at + pat.len() + c + 1, format!("0{ty}"))];
            }
            vec![]
        }
        _ => vec![],
    }
}

/// `x == Some(リテラル)` → `x is Some(リテラル)`、`!=` → `!(x is Some(リテラル))`。
fn some_lit_fix(file: &str, line: usize, msg: &str, text: &str) -> Vec<Fix> {
    let (op, neg) = if msg.contains("`x == Some") { (" == Some(", false) } else { (" != Some(", true) };
    if text.matches(op).count() != 1 {
        return vec![];
    }
    let at = text.find(op).unwrap();
    let n = simple_back(text, at);
    let rest = &text[at + op.len()..];
    let Some(c) = rest.find(')') else { return vec![] };
    let lit = &rest[..c];
    let end = at + op.len() + c + 1;
    let after = text[end..].trim_start();
    if n == 0 || !lit.chars().all(|ch| ch.is_alphanumeric() || ch == '_') || !(after.is_empty() || after.starts_with([')', '{', ',', '&', '|'])) {
        return vec![];
    }
    let before = text[..at - n].trim_end();
    if neg && !(before.is_empty() || before.ends_with(['(', ',', '=', '&', '|', '!']) || before.ends_with("if") || before.ends_with("return")) {
        return vec![];
    }
    let recv = &text[at - n..at];
    let rep = if neg { format!("!({recv} is Some({lit}))") } else { format!("{recv} is Some({lit})") };
    vec![span(file, line, text, at - n, end, rep)]
}

struct MatchText {
    indent: String,
    prefix: String,
    scrut: String,
    arms: Vec<(String, Vec<String>)>,
    end_line: usize,
}

/// `match X {` から閉じの `}` までの腕を行で読む (腕の本体は字下げを 4 減らした行にする)。
fn parse_match(line: usize, lines: &[String]) -> Option<MatchText> {
    let first = lines.get(line.checked_sub(1)?)?;
    let indent: String = first.chars().take_while(|c| *c == ' ').collect();
    let body = &first[indent.len()..];
    let at = body.find("match ")?;
    let prefix = &body[..at];
    if !(prefix.is_empty() || prefix.starts_with("let ") && prefix.ends_with(" = ") || prefix.ends_with(" => ") && !prefix.contains("match") || prefix == "return ") {
        return None;
    }
    let scrut = body[at + 6..].strip_suffix(" {")?.to_string();
    let arm_ind = format!("{indent}    ");
    let mut arms: Vec<(String, Vec<String>, bool)> = vec![];
    let mut i = line; // `lines[i]` は次の行
    loop {
        let l = lines.get(i)?;
        i += 1;
        if *l == format!("{indent}}}") {
            break;
        }
        let is_arm_start = l.starts_with(&arm_ind) && !l[arm_ind.len()..].starts_with(' ') && !l[arm_ind.len()..].starts_with('}') && l.contains(" => ");
        if is_arm_start {
            let t = &l[arm_ind.len()..];
            let (head, rest) = t.split_once(" => ")?;
            if rest == "{" {
                arms.push((head.to_string(), vec![], true));
            } else {
                arms.push((head.to_string(), vec![format!("{arm_ind}{rest}")], false));
            }
        } else {
            let a = arms.last_mut()?;
            // 1 行の腕の続きの行は、書き出し (字下げ + 4) と同じ基準なので動かさない。ブロックの腕の中身は 4 減らす。
            if a.2 {
                a.1.push(l.strip_prefix("    ")?.to_string());
            } else {
                a.1.push(l.clone());
            }
        }
    }
    let arms: Vec<(String, Vec<String>)> = arms
        .into_iter()
        .map(|(h, mut b, block)| {
            if block {
                // 最後の行は腕を閉じる `}` (字下げは腕と同じ → 4 減らして `indent}`)。
                if b.last().map(|x| x.as_str()) == Some(&format!("{indent}}}")) {
                    b.pop();
                    Some((h, b))
                } else {
                    None
                }
            } else {
                Some((h, b))
            }
        })
        .collect::<Option<Vec<_>>>()?;
    Some(MatchText { indent, prefix: prefix.to_string(), scrut, arms, end_line: i })
}

fn match_fix(code: &str, file: &str, line: usize, lines: &[String]) -> Vec<Fix> {
    let Some(m) = parse_match(line, lines) else { return vec![] };
    if m.arms.len() != 2 {
        return vec![];
    }
    let ind = &m.indent;
    let join = |b: &Vec<String>| b.iter().map(|x| format!("{x}\n")).collect::<String>();
    let rep = if code == "E2068" {
        let (t, f) = match (m.arms[0].0.as_str(), m.arms[1].0.as_str()) {
            ("true", "false") => (&m.arms[0].1, &m.arms[1].1),
            ("false", "true") => (&m.arms[1].1, &m.arms[0].1),
            _ => return vec![],
        };
        match (t.is_empty(), f.is_empty()) {
            (true, true) => return vec![],
            // 空の腕は `else` を書かない (空の `else` は書き方が 1 通りでない)。値を返す `match` (前置きがある) では空の腕はない。
            (false, true) if m.prefix.is_empty() => format!("{ind}if {} {{\n{}{ind}}}", m.scrut, join(t)),
            (true, false) if m.prefix.is_empty() => {
                let c = if m.scrut.contains([' ', '&', '|', '<', '>', '=']) { format!("!({})", m.scrut) } else { format!("!{}", m.scrut) };
                format!("{ind}if {c} {{\n{}{ind}}}", join(f))
            }
            (false, false) => format!("{ind}{}if {} {{\n{}{ind}}} else {{\n{}{ind}}}", m.prefix, m.scrut, join(t), join(f)),
            _ => return vec![],
        }
    } else {
        if !(m.prefix.is_empty() || m.prefix.ends_with(" => ")) {
            return vec![];
        }
        let (some, none) = match (&m.arms[0], &m.arms[1]) {
            (a, b) if a.0.starts_with("Some(") && b.0 == "None" => (a, b),
            (a, b) if b.0.starts_with("Some(") && a.0 == "None" => (b, a),
            _ => return vec![],
        };
        let unit = none.1.is_empty() || none.1.iter().all(|x| x.trim() == "()");
        if !unit || some.1.is_empty() {
            return vec![];
        }
        format!("{ind}{}if let {} = {} {{\n{}{ind}}}", m.prefix, some.0, m.scrut, join(&some.1))
    };
    let last = &lines[m.end_line - 1];
    vec![Fix { file: file.to_string(), line, col: 1, end_line: m.end_line, end_col: last.chars().count() + 1, replace: rep }]
}

/// 数え上げの `while` → `for`。`let mut i = A` の行は、直前ならまとめて、離れていれば (初期値がリテラル) 消す。
fn while_fix(file: &str, line: usize, msg: &str, lines: &[String]) -> Vec<Fix> {
    let Some(let_line) = msg.rsplit("at line ").next().and_then(|r| r.trim_end_matches(')').parse::<usize>().ok()) else { return vec![] };
    let (Some(wl), Some(ll)) = (lines.get(line.wrapping_sub(1)), lines.get(let_line.wrapping_sub(1))) else { return vec![] };
    let indent: String = wl.chars().take_while(|c| *c == ' ').collect();
    let Some(wt) = wl.strip_prefix(&format!("{indent}while ")).and_then(|r| r.strip_suffix(" {")) else { return vec![] };
    let Some((i, b)) = wt.split_once(" < ") else { return vec![] };
    let Some(a) = ll.strip_prefix(&format!("{indent}let mut {i} = ")) else { return vec![] };
    // 本体: 次の `indent}` まで。最後の文は増分。
    let mut end = line;
    let mut body = vec![];
    loop {
        let Some(l) = lines.get(end) else { return vec![] };
        end += 1;
        if *l == format!("{indent}}}") {
            break;
        }
        body.push(l.clone());
    }
    let step_pre = format!("{indent}    {i} = {i}.wrapping_add(1");
    let Some(last) = body.pop() else { return vec![] };
    if !last.starts_with(&step_pre) || !last.ends_with(')') || last[step_pre.len()..last.len() - 1].chars().any(|c| !c.is_alphanumeric()) || body.is_empty() {
        return vec![];
    }
    // 本体が `i` を使わないなら `_` (未使用の変数は E1020)。
    let uses_i = body.iter().any(|l| l.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == i));
    let var = if uses_i { i } else { "_" };
    let rep = format!("{indent}for {var} in core.iter.range({a}, {b}) {{\n{}{indent}}}", body.iter().map(|x| format!("{x}\n")).collect::<String>());
    let endl = &lines[end - 1];
    if let_line + 1 == line {
        return vec![Fix { file: file.to_string(), line: let_line, col: 1, end_line: end, end_col: endl.chars().count() + 1, replace: rep }];
    }
    vec![
        Fix { file: file.to_string(), line: let_line, col: 1, end_line: let_line + 1, end_col: 1, replace: String::new() },
        Fix { file: file.to_string(), line, col: 1, end_line: end, end_col: endl.chars().count() + 1, replace: rep },
    ]
}


/// 引数を同じ順で関数に渡すだけの閉包 (`fn(a: T) -> R capture [] {` + 本体 1 行 + `}`) を、その関数の名前にする。
fn closure_fix(file: &str, line: usize, lines: &[String]) -> Vec<Fix> {
    let Some(first) = lines.get(line.wrapping_sub(1)) else { return vec![] };
    if first.matches("fn(").count() != 1 || !first.ends_with(" {") || !first.contains(" capture [] {") {
        return vec![];
    }
    let indent: String = first.chars().take_while(|c| *c == ' ').collect();
    let (Some(body), Some(close)) = (lines.get(line), lines.get(line + 1)) else { return vec![] };
    let b = body.trim();
    if *body != format!("{indent}    {b}") || !close.starts_with(&format!("{indent}}}")) {
        return vec![];
    }
    let Some(open) = b.find('(') else { return vec![] };
    let Some(args) = b[open + 1..].strip_suffix(')') else { return vec![] };
    let callee = &b[..open];
    // 引数は名前だけ (入れ子の呼びを含まない)。閉包の引数の名前と同じ順であることは型の側で確かめてある。
    if callee.is_empty() || args.contains(['(', ')']) || callee.contains(' ') {
        return vec![];
    }
    let at = first.find("fn(").unwrap();
    vec![Fix { file: file.to_string(), line, col: char_idx(first, at) + 1, end_line: line + 2, end_col: indent.chars().count() + 2, replace: callee.to_string() }]
}

/// 行 `line` を含む関数 (または試験) の範囲 (1 始まり、ヘッダの行と `end` の行)。
fn fn_range(lines: &[String], line: usize) -> Option<(usize, usize)> {
    let head = (1..=line).rev().find(|&n| lines.get(n - 1).is_some_and(|t| t.starts_with("fn ") || t.starts_with("test ")))?;
    let end = (line..=lines.len()).find(|&n| lines[n - 1].starts_with("end "))?;
    Some((head, end))
}

/// 括弧が閉じているか (文字列の中は見ない。`(` と `)` の数が途中で負にならず、最後に 0)。
fn balanced(s: &str) -> bool {
    let mut d = 0i32;
    for c in s.chars() {
        match c {
            '(' => d += 1,
            ')' => d -= 1,
            _ => {}
        }
        if d < 0 {
            return false;
        }
    }
    d == 0
}

/// 名前で始まり、括弧の外に空白の無い式 (名前・`.`・呼び出しの後置の連なり)。正規形は二項演算子の両側に空白を置くので、
/// `s == m.get(k)` や `a || m.get(k)`・前置の `!`・`*` の式はここで外れる。
fn postfix_chain(s: &str) -> bool {
    let mut d = 0i32;
    s.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && s.chars().all(|c| {
            match c {
                '(' | '[' => d += 1,
                ')' | ']' => d -= 1,
                _ => {}
            }
            c != ' ' || d > 0
        })
}

/// 段 1b の D3-2: E9041 のうち fix の行 (d3-unsupported.md の 83・84・124・198。147・149 は B4 でコンビネータを禁止したので無い) の書き換え。形がその行に 1 つだけで、
/// 書き換えた後の意味が同じと文面から確かめられるときだけ直す (それ以外は診断の書き換え先を人が当てる)。新しい名前は
/// ファイルのどの名前とも重ならないように作る (fmt_hoist の `unique`)。
fn d3_fix(row: u32, file: &str, line: usize, lines: &[String]) -> Option<Fix> {
    let text = lines.get(line.checked_sub(1)?)?.as_str();
    let ind: String = text.chars().take_while(|c| *c == ' ').collect();
    // 使われている名前 (`.` の後のフィールド・メソッドの名前は束縛と重ならないので除く)。
    let all = lines.join("\n");
    let used: std::collections::HashSet<String> = Regex::new(r"[A-Za-z_][A-Za-z0-9_]*")
        .unwrap()
        .find_iter(&all)
        .filter(|m| !all[..m.start()].ends_with('.'))
        .map(|m| m.as_str().to_string())
        .collect();
    let fresh = |base: &str| crate::fmt_hoist::unique(base, &used);
    let whole = |end_line: usize, replace: String| {
        let end_text = &lines[end_line - 1];
        Fix { file: file.to_string(), line, col: 1, end_line, end_col: end_text.chars().count() + 1, replace }
    };
    let path = r"([a-z_][a-z0-9_]*(?:\.[a-z_][a-z0-9_]*)+)";
    match row {
        // `match a.f {` → `let f = a.f` と `match f {` (部分的な移動を局所への移動にする)。
        83 | 84 => {
            let c = Regex::new(&format!(r"^ *match {} \{{$", path)).unwrap().captures(text)?;
            let n = fresh(c[1].rsplit('.').next()?);
            Some(whole(line, format!("{ind}let {n} = {p}\n{ind}match {n} {{", p = &c[1])))
        }
        // `for x in a.f {` → `let f = a.f` と `for x in f {`。
        124 => {
            let c = Regex::new(&format!(r"^ *for ([a-z_][a-z0-9_]*) in {} \{{$", path)).unwrap().captures(text)?;
            let n = fresh(c[2].rsplit('.').next()?);
            Some(whole(line, format!("{ind}let {n} = {p}\n{ind}for {x} in {n} {{", p = &c[2], x = &c[1])))
        }
        // `let v = m.get(k).unwrap()` → unwrap と同じ panic の文言の match (借用として取り出す)。
        198 => {
            if text.matches(".unwrap()").count() != 1 {
                return None;
            }
            let c = Regex::new(r"^ *let (mut )?([a-z_][a-z0-9_]*)(: [^=]+)? = (.+)\.unwrap\(\)$").unwrap().captures(text)?;
            if !balanced(&c[4]) || !postfix_chain(&c[4]) {
                return None;
            }
            let xn = fresh(&format!("{}_value", &c[2]));
            let head_let = format!("let {}{}{}", c.get(1).map_or("", |m| m.as_str()), &c[2], c.get(3).map_or("", |m| m.as_str()));
            Some(whole(
                line,
                format!(
                    "{ind}{head_let} = match {r} {{\n{ind}    Some({xn}) => {xn}\n{ind}    None => core.panic.panic(\"called `Option::unwrap()` on a `None` value\")\n{ind}}}",
                    r = &c[4]
                ),
            ))
        }
        _ => None,
    }
}

/// 診断の文面の `[fields: a, b]` を読む。
fn variant_fields_of(msg: &str) -> Option<Vec<String>> {
    let rest = msg.split("[fields: ").nth(1)?;
    let list = rest.split(']').next()?;
    let names: Vec<String> = list.split(", ").map(|x| x.trim().to_string()).collect();
    (!names.is_empty() && names.iter().all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))).then_some(names)
}

/// 最上位 (括弧・引用符の外) の `,` で区切る。`angle` なら `<` `>` も深さに数える (型の並び用。`->` の `>` は数えない)。
fn split_commas(s: &str, angle: bool) -> Option<Vec<String>> {
    let cs: Vec<char> = s.chars().collect();
    let (mut depth, mut i, mut start) = (0i32, 0usize, 0usize);
    let mut out = vec![];
    while i < cs.len() {
        match cs[i] {
            '"' => {
                i += 1;
                while i < cs.len() && cs[i] != '"' {
                    i += if cs[i] == '\\' { 2 } else { 1 };
                }
            }
            '\'' if i + 2 < cs.len() && (cs[i + 2] == '\'' || cs[i + 1] == '\\') => {
                i += 2;
                while i < cs.len() && cs[i] != '\'' {
                    i += 1;
                }
            }
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '<' if angle => depth += 1,
            '>' if angle && i > 0 && cs[i - 1] != '-' && cs[i - 1] != '=' => depth -= 1,
            ',' if depth == 0 => {
                out.push(cs[start..i].iter().collect::<String>().trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if depth != 0 {
        return None;
    }
    let last: String = cs[start.min(cs.len())..].iter().collect::<String>().trim().to_string();
    if !last.is_empty() {
        out.push(last);
    }
    Some(out)
}

/// E2088 の直し: `Name(T1, T2)` の 1 行を、欄の名前を付けた `Name {` ... `}` の 1 行 1 欄の形にする。
fn variant_decl_fix(file: &str, msg: &str, line: usize, lines: &[String]) -> Vec<Fix> {
    let (Some(vn), Some(names)) = (msg.split('`').nth(1), variant_fields_of(msg)) else { return vec![] };
    let mut i = line;
    while let Some(l) = lines.get(i) {
        let t = l.trim();
        if t.starts_with("end ") {
            break;
        }
        if let Some(rest) = t.strip_prefix(vn).and_then(|r| r.strip_prefix('(')).and_then(|r| r.strip_suffix(')')) {
            let Some(tys) = split_commas(rest, true) else { return vec![] };
            if tys.len() != names.len() {
                return vec![];
            }
            let ind = " ".repeat(l.len() - l.trim_start().len());
            let mut out = format!("{}{} {{\n", ind, vn);
            for (n, t) in names.iter().zip(&tys) {
                out.push_str(&format!("{}    {}: {}\n", ind, n, t));
            }
            out.push_str(&format!("{}}}", ind));
            return vec![Fix { file: file.into(), line: i + 1, col: 1, end_line: i + 1, end_col: l.chars().count() + 1, replace: out }];
        }
        i += 1;
    }
    vec![]
}

/// E2089 の直し: 1 行に収まる `Path(a, b)` (構築) / `Path(p, q)` (パターン) を `Path { 名前: a, 名前: b }` にする (整形は `ksn fmt` が 1 行 1 欄にする)。
fn variant_use_fix(file: &str, msg: &str, line: usize, col: usize, lines: &[String]) -> Vec<Fix> {
    let Some(names) = variant_fields_of(msg) else { return vec![] };
    let Some(text) = lines.get(line.wrapping_sub(1)) else { return vec![] };
    let cs: Vec<char> = text.chars().collect();
    let start = col.saturating_sub(1);
    let mut i = start;
    while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '_' || cs[i] == '.') {
        i += 1;
    }
    if i == start || cs.get(i) != Some(&'(') {
        return vec![];
    }
    let (mut depth, mut j) = (0i32, i);
    let mut close = None;
    while j < cs.len() {
        match cs[j] {
            '"' => {
                j += 1;
                while j < cs.len() && cs[j] != '"' {
                    j += if cs[j] == '\\' { 2 } else { 1 };
                }
            }
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(j);
                    break;
                }
            }
            _ => {}
        }
        j += 1;
    }
    let Some(close) = close else { return vec![] };
    let inner: String = cs[i + 1..close].iter().collect();
    let Some(args) = split_commas(&inner, false) else { return vec![] };
    if args.len() != names.len() {
        return vec![];
    }
    let path: String = cs[start..i].iter().collect();
    let fields: Vec<String> = names.iter().zip(&args).map(|(n, a)| format!("{}: {}", n, a)).collect();
    let b0 = cs[..start].iter().collect::<String>().len();
    let b1 = cs[..=close].iter().collect::<String>().len();
    vec![span(file, line, text, b0, b1, format!("{} {{ {} }}", path, fields.join(", ")))]
}

#[cfg(test)]
mod d3_fix_tests {
    use super::*;

    fn fix(row: u32, src: &str, line: usize) -> Option<String> {
        let lines: Vec<String> = src.split('\n').map(String::from).collect();
        d3_fix(row, "t.ksn", line, &lines).map(|f| apply(src, &[f]).0)
    }

    #[test]
    fn field_match_and_for_are_hoisted_into_a_local() {
        let src = "fn t.f(s: t.S) -> usize uses [] panics never\n    match s.name {\n        Some(v) => v.len()\n        None => 0usize\n    }\nend t.f\n";
        assert_eq!(fix(83, src, 2).unwrap(), src.replace("    match s.name {", "    let name = s.name\n    match name {"));
        let src = "fn t.f(s: t.S) -> usize uses [] panics never\n    let mut k = 0usize\n    for x in s.items {\n        k = k + x.len()\n    }\n    k\nend t.f\n";
        assert_eq!(fix(124, src, 3).unwrap(), src.replace("    for x in s.items {", "    let items = s.items\n    for x in items {"));
        // 名前が既にあれば別の名前にする。
        let src = "fn t.f(s: t.S, items: u32) -> usize uses [] panics never\n    for x in s.items {\n        k = k + x.len()\n    }\nend t.f\n";
        assert!(fix(124, src, 2).unwrap().contains("let items_b = s.items\n    for x in items_b {"));
    }

    #[test]
    fn borrowed_unwrap_becomes_a_match_with_the_same_panic_message() {
        let src = "fn t.f(m: &t.M) -> usize uses [] panics may\n    let v = m.get(&1u32).unwrap()\n    v.len()\nend t.f\n";
        let want = "    let v = match m.get(&1u32) {\n        Some(v_value) => v_value\n        None => core.panic.panic(\"called `Option::unwrap()` on a `None` value\")\n    }";
        assert_eq!(fix(198, src, 2).unwrap(), src.replace("    let v = m.get(&1u32).unwrap()", want));
        assert_eq!(fix(198, &src.replace("unwrap()\n", "unwrap().len() + w.unwrap()\n"), 2), None);
        // 二項演算・前置の演算の中の unwrap は、式全体の match に括り出さない。
        for pre in ["s == ", "a || ", "!", "*", "x + "] {
            assert_eq!(fix(198, &src.replace("= m.get(", &format!("= {}m.get(", pre)), 2), None, "{}", pre);
        }
        assert!(fix(198, &src.replace("m.get(&1u32)", "m.f(a + 1u32).get(&1u32)"), 2).is_some());
    }
}

// ---- 段 3 B4: E2076 (Option / Result のコンビネータ) と E2078 (`let _名前`) の直し ----

/// `text[..end]` を後ろから読み、式の末尾 `end` で終わる後置式 (名前・`.` の鎖・呼び出し・添字・`?`) の先頭の位置を返す。
/// 文字列の中の括弧は数えない。受け手が無ければ None。
fn postfix_start(text: &str, end: usize) -> Option<usize> {
    let b = text.as_bytes();
    let mut i = end;
    let is_id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    while i > 0 {
        let c = b[i - 1];
        if c == b')' || c == b']' {
            let mut depth = 0usize;
            let mut j = i;
            loop {
                if j == 0 {
                    return None;
                }
                j -= 1;
                match b[j] {
                    b')' | b']' => depth += 1,
                    b'(' | b'[' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    b'"' => loop {
                        // 後ろ向きに文字列の開きの `"` を探す (直前が `\` のものは飛ばす)。
                        if j == 0 {
                            return None;
                        }
                        j -= 1;
                        if b[j] == b'"' && (j == 0 || b[j - 1] != b'\\') {
                            break;
                        }
                    },
                    _ => {}
                }
            }
            i = j;
        } else if is_id(c) {
            while i > 0 && is_id(b[i - 1]) {
                i -= 1;
            }
        } else if c == b'.' && i >= 2 && (is_id(b[i - 2]) || matches!(b[i - 2], b')' | b']' | b'?')) || c == b'?' && i >= 2 && (is_id(b[i - 2]) || matches!(b[i - 2], b')' | b']')) {
            i -= 1;
        } else {
            break;
        }
    }
    (i < end).then_some(i)
}

/// `text[open]` が `(` のとき、対応する `)` の位置。文字列・文字リテラルは飛ばす。1 行に収まらなければ None。
fn matching_close(text: &str, open: usize) -> Option<usize> {
    let b = text.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return (b[i] == b')').then_some(i);
                }
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'\'' => {
                // 文字リテラル `'x'` `'\n'` (ライフタイムは式に出ない)。
                let k = if b.get(i + 1) == Some(&b'\\') { i + 3 } else { i + 2 };
                if b.get(k) == Some(&b'\'') {
                    i = k;
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// ファイル全体で識別子として現れない名前を候補から選ぶ (束縛の名前が既存の名前を隠す誤りを避ける)。
fn fresh_name(lines: &[String], cands: &[&str]) -> String {
    for c in cands {
        let re = Regex::new(&format!(r"\b{c}\b")).unwrap();
        if !lines.iter().any(|l| re.is_match(l)) {
            return c.to_string();
        }
    }
    let n = cands.len() + 1;
    let mut k = n;
    loop {
        let name = format!("{}{k}", cands[0]);
        let re = Regex::new(&format!(r"\b{name}\b")).unwrap();
        if !lines.iter().any(|l| re.is_match(l)) {
            return name;
        }
        k += 1;
    }
}

/// E2076: `recv.unwrap_or(d)` / `recv.ok_or(e)` / `recv.map_err(f)` (`?` つきも) と、引数が関数の名前の `recv.map(f)` / `recv.and_then(f)` を、
/// 1 行の `match` に書き換える (複数行の腕に広げるのは `ksn fmt`)。受け手・引数が 1 行に収まり、式の前後が `match` に置き換えてよい位置
/// (`=` `(` `,` `[` `=>` `return` の後か行頭、`)` `,` `]` `}` `?` か行末の前) のときだけ。閉包の引数・演算子や `.` の鎖の途中は直さない。
fn combinator_fix(file: &str, line: usize, msg: &str, lines: &[String]) -> Vec<Fix> {
    let Some(text) = lines.get(line.wrapping_sub(1)).map(|s| s.as_str()) else { return vec![] };
    if msg.contains("(manual") {
        return vec![];
    }
    let Some(c) = Regex::new(r"`\.(\w+)\(\.\.\)` on `(Option|Result)`").unwrap().captures(msg) else { return vec![] };
    let (m, opt) = (&c[1], &c[2] == "Option");
    let head = format!(".{m}(");
    let Some(at) = text.find(&head) else { return vec![] };
    let Some(mut start) = postfix_start(text, at) else { return vec![] };
    let open = at + head.len() - 1;
    let Some(close) = matching_close(text, open) else { return vec![] };
    let mut arg = text[open + 1..close].trim().to_string();
    if arg.is_empty() {
        return vec![];
    }
    let mut end = close + 1;
    let question = text[end..].starts_with('?');
    if question {
        end += 1;
    }
    let after = text[end..].trim_start();
    if !(after.is_empty() || after.starts_with([')', ',', ']', '}', '?']) || after.starts_with("//")) {
        return vec![];
    }
    let mut before = text[..start].trim_end();
    // 受け手の前の `*`: `*x.get(i).unwrap_or(&d)` は `Some(v) => *v` / `None => d` に直す。
    let deref = before.ends_with('*') && !before[..before.len() - 1].trim_end().ends_with(|ch: char| ch.is_alphanumeric() || matches!(ch, ')' | ']' | '_'));
    if deref {
        if m != "unwrap_or" || question || !arg.starts_with('&') || arg.starts_with("&mut") {
            return vec![];
        }
        start = before.len() - 1;
        before = text[..start].trim_end();
    }
    let ok_before = before.is_empty()
        || before.ends_with(['(', ',', '['])
        || before.ends_with('=') && !["==", "<=", ">=", "!="].iter().any(|op| before.ends_with(op))
        || before.ends_with("=>")
        || before.ends_with("return");
    if !ok_before {
        return vec![];
    }
    let recv = text[if deref { start + 1 } else { start }..at].trim().to_string();
    let v = fresh_name(lines, &["v", "w", "val", "found"]);
    let e = fresh_name(lines, &["e", "err", "fault"]);
    let ind: String = text.chars().take_while(|ch| *ch == ' ').collect();
    let named = Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*(\.[A-Za-z_][A-Za-z0-9_]*)*$").unwrap().is_match(&arg);
    let arms: [String; 2] = match (m, opt, question) {
        ("unwrap_or", true, false) if deref => {
            arg = arg[1..].trim_start().to_string();
            [format!("Some({v}) => *{v}"), format!("None => {arg}")]
        }
        ("unwrap_or", false, false) if deref => {
            arg = arg[1..].trim_start().to_string();
            [format!("Ok({v}) => *{v}"), format!("Err(_) => {arg}")]
        }
        ("unwrap_or", true, false) => [format!("Some({v}) => {v}"), format!("None => {arg}")],
        ("unwrap_or", false, false) => [format!("Ok({v}) => {v}"), format!("Err(_) => {arg}")],
        ("ok_or", true, false) => [format!("Some({v}) => Ok({v})"), format!("None => Err({arg})")],
        ("ok_or", true, true) => [format!("Some({v}) => {v}"), format!("None => return Err({arg})")],
        ("map_err", false, false) if named => [format!("Ok({v}) => Ok({v})"), format!("Err({e}) => Err({arg}({e}))")],
        ("map_err", false, true) if named => [format!("Ok({v}) => {v}"), format!("Err({e}) => return Err({arg}({e}))")],
        ("map", true, false) if named => [format!("Some({v}) => Some({arg}({v}))"), "None => None".into()],
        ("and_then", true, false) if named => [format!("Some({v}) => {arg}({v})"), "None => None".into()],
        ("map", false, false) if named => [format!("Ok({v}) => Ok({arg}({v}))"), format!("Err({e}) => Err({e})")],
        ("and_then", false, false) if named => [format!("Ok({v}) => {arg}({v})"), format!("Err({e}) => Err({e})")],
        _ => return vec![],
    };
    let new = format!("match {recv} {{\n{ind}    {}\n{ind}    {}\n{ind}}}", arms[0], arms[1]);
    vec![span(file, line, text, start, end, new)]
}

/// `text[at..]` が `.wrapping_*(..)` (kind が `Saturating` なら `.saturating_*(..)`) の連なりで始まるとき、その連なりを
/// 演算子の式にした文字列 (`acc`) と、連なりの終わりの位置 (`end`) を返す。`acc` の先頭は受け手 `recv0` (すでに `Wrapping<T>` の
/// 値なら `recv0` をそのまま、そうでなければ `core.num.Wrapping.new(recv0)`)。優先順位は 1 = シフト、2 = 加減、3 = 乗算、4 = 単項・原子。
/// 連なりが 1 つも無いとき、`Wrapping` で扱えない形 (`Saturating` の `neg`・シフト) のときは None。
fn wrapping_chain(text: &str, at: usize, recv0: &str, recv_is_wrapped: bool, kind: &str, local: Option<&str>) -> Option<(String, usize)> {
    let (steps, end) = chain_steps(text, at, kind, local)?;
    let recv = if recv_is_wrapped { recv0.to_string() } else { format!("core.num.{kind}.new({})", unparen(recv0)) };
    Some((render_steps(&recv, &steps), end))
}

/// 全体が 1 組の括弧で包まれた式から、その括弧を外す (`ksn fmt` が余分な括弧を許さないため)。
fn unparen(x: &str) -> &str {
    if x.starts_with('(') && matching_close(x, 0) == Some(x.len() - 1) { &x[1..x.len() - 1] } else { x }
}

/// `Wrapping<T>` の演算の 1 段: (演算子 (`neg` は `"-"` の前置)、優先順位、右辺 (`neg` は空))。
type Step = (&'static str, u8, String);

/// `text[at..]` から始まる `.wrapping_*(..)` (または `.saturating_*(..)`) の連なりを段のならびにする。`end` は連なりの終わり。
fn chain_steps(text: &str, at: usize, kind: &str, local: Option<&str>) -> Option<(Vec<Step>, usize)> {
    let wrap = |x: &str| format!("core.num.{kind}.new({})", unparen(x));
    let mut steps: Vec<Step> = vec![];
    let mut pos = at;
    let re = Regex::new(&format!(r"^\.({}_(?:add|sub|mul|neg|shl|shr))\(", kind.to_lowercase())).unwrap();
    while let Some(m) = re.captures(&text[pos..]).map(|c| c[1].to_string()) {
        let open = pos + 1 + m.len();
        let close = matching_close(text, open)?;
        let raw = text[open + 1..close].trim();
        // 変数ごと `Wrapping<T>` にするときは、引数の中の同じ変数の読み出しも直す。
        let arg_s = match local {
            Some(v) => rewrite_reads(raw, v, kind)?,
            None => raw.to_string(),
        };
        let arg = arg_s.as_str();
        let op = m.split_once('_').map_or("", |x| x.1);
        let (sym, p): (&'static str, u8) = match op {
            "add" => ("+", 2),
            "sub" => ("-", 2),
            "mul" => ("*", 3),
            "shl" => ("<<", 1),
            "shr" => (">>", 1),
            _ => ("neg", 4),
        };
        if op == "neg" {
            if !arg.is_empty() || kind != "Wrapping" {
                return None;
            }
            steps.push((sym, p, String::new()));
        } else {
            if arg.is_empty() || (matches!(op, "shl" | "shr") && kind != "Wrapping") {
                return None;
            }
            // 変数ごと `Wrapping<T>` にした引数が `(..).get()` / `v.get()` なら、包み直さずそのまま使う (`new(x.get())` は `x`)。
            let unget = || {
                let base = arg.strip_suffix(".get()")?;
                if base.starts_with('(') && matching_close(base, 0) == Some(base.len() - 1) {
                    Some(base.to_string())
                } else if base.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    Some(base.to_string())
                } else {
                    None
                }
            };
            let rhs = if matches!(op, "shl" | "shr") {
                arg.to_string()
            } else if let Some(b) = local.and(unget()) {
                b
            } else {
                wrap(arg)
            };
            steps.push((sym, p, rhs));
        }
        pos = close + 1;
    }
    (!steps.is_empty()).then_some((steps, pos))
}

/// 受け手 (`Wrapping<T>` の式) `recv` に段 `steps` を順に当てた式 (優先順位に合わせて括弧を付ける)。
fn render_steps(recv: &str, steps: &[Step]) -> String {
    let mut acc = recv.to_string();
    let mut prec = 4u8;
    for (sym, p, rhs) in steps {
        if *sym == "neg" {
            acc = if prec < 4 { format!("-({acc})") } else { format!("-{acc}") };
        } else {
            let lhs = if prec < *p { format!("({acc})") } else { acc };
            acc = format!("{lhs} {sym} {rhs}");
        }
        prec = *p;
    }
    acc
}

/// 式 `body` の中の変数 `v` (`Wrapping<T>` にする) の読み出しを `v.get()` にする。`v.wrapping_*(..)` の連なりは `(v + ..).get()` の形。
/// 直せない形は None。
fn rewrite_reads(body: &str, v: &str, kind: &str) -> Option<String> {
    let mut out = String::new();
    let mut pos = 0;
    for r in name_refs(body, v) {
        if r < pos {
            continue;
        }
        out.push_str(&body[pos..r]);
        let after = r + v.len();
        if let Some((acc, end)) = wrapping_chain(body, after, v, true, kind, Some(v)) {
            out.push_str(&format!("({acc}).get()"));
            pos = end;
        } else {
            out.push_str(&format!("{v}.get()"));
            pos = after;
        }
    }
    out.push_str(&body[pos..]);
    Some(out)
}

/// 行 `text` のコメントと文字列の外にある、名前 `name` の出現 (単語の境界。直前が `.` のもの・構造体の欄の初期化 `name:` は除く) の位置。
fn name_refs(text: &str, name: &str) -> Vec<usize> {
    let b = text.as_bytes();
    let code_end = {
        let mut in_str = false;
        let mut i = 0;
        let mut end = text.len();
        while i < b.len() {
            match b[i] {
                b'\\' if in_str => i += 1,
                b'"' => in_str = !in_str,
                b'/' if !in_str && b.get(i + 1) == Some(&b'/') => {
                    end = i;
                    break;
                }
                _ => {}
            }
            i += 1;
        }
        end
    };
    let is_id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut out = vec![];
    let mut in_str = false;
    let mut i = 0;
    while i < code_end {
        let c = b[i];
        if c == b'\\' && in_str {
            i += 2;
            continue;
        }
        if c == b'"' {
            in_str = !in_str;
        } else if !in_str && is_id(c) && (i == 0 || !is_id(b[i - 1])) {
            let mut j = i;
            while j < code_end && is_id(b[j]) {
                j += 1;
            }
            let before = text[..i].trim_end();
            let after = text[j..].trim_start();
            let field_init = after.starts_with(':') && !after.starts_with("::") && before.ends_with(['{', ',']);
            if &text[i..j] == name && !text[..i].ends_with('.') && !field_init {
                out.push(i);
            }
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

/// 局所変数 `v` のすべての使い方が `v = v.wrapping_*(..)` 型の更新と少数の読み出しなら、`v` 自身を `Wrapping<T>` にして演算子に直す (決定 29)。
/// 宣言 `let mut v = e` は `core.num.Wrapping.new(e)` で包み、更新は演算子の式にし、読み出しは `v.get()` にする。関数 (`fn` から `end`) の行を丸ごと
/// 書き換える。引数・`&v`・`v.メソッド()`・複合代入・同じ名前の別の束縛・読み出しが 3 つを超える (カウンタなど) ものは直さない (None)。
fn local_wrapping_fix(file: &str, line: usize, v: &str, kind: &str, lines: &[String]) -> Option<Vec<Fix>> {
    // 関数の範囲 (1 始まりの行番号、両端を含む)。
    let mut lo = line;
    while lo > 1 && !lines[lo - 1].starts_with("fn ") && !lines[lo - 1].starts_with("pub fn ") {
        lo -= 1;
    }
    let mut hi = line;
    while hi < lines.len() && !lines[hi - 1].starts_with("end ") {
        hi += 1;
    }
    if !lines[lo - 1].starts_with("fn ") && !lines[lo - 1].starts_with("pub fn ") {
        return None;
    }
    let decl_re = Regex::new(&format!(r"^(\s*let mut {v})(?:: ([iu](?:8|16|32|64|128|size)))? = (.*)$", v = regex::escape(v))).unwrap();
    let any_let = Regex::new(&format!(r"\blet\b[^=]*\b{v}\b|\|[^|]*\b{v}\b[^|]*\||\bfor [^{{]*\b{v}\b|\b{v}: ", v = regex::escape(v))).unwrap();
    // 仮引数に同じ名前がある関数は直さない。
    if name_refs(&lines[lo - 1], v).len() > 0 {
        return None;
    }
    let mut decl: Option<usize> = None;
    let mut self_n = 0;
    let mut reads = 0;
    let mut plans: Vec<(usize, String)> = vec![];
    let self_re = Regex::new(&format!(r"^(\s*){v} = ({v})(\.(?:wrapping|saturating)_.*)$", v = regex::escape(v))).unwrap();
    for n in lo + 1..hi {
        let text = lines[n - 1].as_str();
        let refs = name_refs(text, v);
        if refs.is_empty() {
            continue;
        }
        if any_let.is_match(text) && !decl_re.is_match(text) {
            return None;
        }
        // `=>` の左の束縛 (腕のパターン) に同じ名前がある形は直さない。
        if text.find("=>").is_some_and(|a| refs.iter().any(|&r| r < a)) {
            return None;
        }
        if text.trim_start().starts_with("//") {
            continue;
        }
        // 取り込み・借用・メソッド・添字・複合代入・欄は直さない (`v.wrapping_*` の連なりだけ許す)。
        for &r in &refs {
            let before = text[..r].trim_end();
            let after = &text[r + v.len()..];
            if before.ends_with('&') || before.ends_with("&mut") || after.starts_with('[') || after.starts_with('(') {
                return None;
            }
            if after.starts_with('.') && !after.starts_with(&format!(".{}_", kind.to_lowercase())) {
                return None;
            }
            let a2 = after.trim_start();
            if a2.len() > 1 && a2.as_bytes()[1] == b'=' && a2.starts_with(['+', '-', '*', '/', '%', '^', '&', '|']) {
                return None;
            }
        }
        if let Some(c) = decl_re.captures(text) {
            if decl.is_some() {
                return None;
            }
            decl = Some(n);
            let pre = c.get(1).unwrap().as_str();
            let ann = c.get(2).map(|m| format!(": core.num.{kind}<{}>", m.as_str())).unwrap_or_default();
            let init = c.get(3).unwrap().as_str();
            if !name_refs(init, v).is_empty() {
                return None;
            }
            plans.push((n, format!("{pre}{ann} = core.num.{kind}.new({init})")));
            continue;
        }
        if let Some(c) = self_re.captures(text) {
            let ind = c.get(1).unwrap().as_str();
            let chain = c.get(3).unwrap().as_str();
            if let Some((acc, end)) = wrapping_chain(chain, 0, v, true, kind, Some(v)) {
                if end == chain.len() {
                    self_n += 1;
                    plans.push((n, format!("{ind}{v} = {acc}")));
                    continue;
                }
            }
        }
        // それ以外の行: 読み出しを `v.get()` に、`v = e` の右辺は包む。
        let asg = Regex::new(&format!(r"^(\s*){v} = (.*)$", v = regex::escape(v))).unwrap();
        let (head, body) = match asg.captures(text) {
            Some(c) => (c.get(1).unwrap().as_str().to_string(), c.get(2).unwrap().as_str().to_string()),
            None => (String::new(), text.to_string()),
        };
        let is_asg = !head.is_empty() || asg.is_match(text);
        reads += name_refs(&body, v).len();
        let out = rewrite_reads(&body, v, kind)?;
        if is_asg {
            // `v = e` の左辺 (`v` そのもの) は読み出しではない。
            plans.push((n, format!("{head}{v} = core.num.{kind}.new({out})")));
        } else {
            plans.push((n, out));
        }
    }
    let decl = decl?;
    // 宣言の行が `plans` の最初でなければ並べ替えて整合を見る。
    if self_n == 0 || reads > 3 {
        return None;
    }
    let _ = decl;
    // 書き換えた行が 100 字を超えるなら、変数ごとの書き換えはやめる (1 つの式ごとの直しに任せる)。
    if plans.iter().any(|(_, new)| new.chars().count() > 100) {
        return None;
    }
    Some(plans.into_iter().map(|(n, new)| span(file, n, &lines[n - 1], 0, lines[n - 1].len(), new)).collect())
}

/// E2093: 素の整数の `recv.wrapping_add(b)` などを `Wrapping<T>` の演算子に書き換える (決定 29)。
/// - 受け手が局所変数で、使い方が更新ばかりなら変数ごと `Wrapping<T>` にする (`local_wrapping_fix`)。
/// - そうでなければ、同じ種類 (`wrapping_` か `saturating_`) のメソッドの連なり `a.wrapping_mul(b).wrapping_add(c)` を 1 つの式
///   `(core.num.Wrapping.new(a) * core.num.Wrapping.new(b) + core.num.Wrapping.new(c)).get()` にまとめる (優先順位に合わせて括弧を付ける)。
///   新しい行が 100 字を超え、連なりが文の右辺全体 (`x = ..` / `let x = ..`) なら、`let 新しい名前 = <演算子の式>` の行を前に足す。
/// 受け手・引数が 1 行に収まるものだけ。
fn wrapping_fix(file: &str, line: usize, col: usize, msg: &str, lines: &[String]) -> Vec<Fix> {
    let Some(text) = lines.get(line.wrapping_sub(1)).map(|s| s.as_str()) else { return vec![] };
    let Some(c) = Regex::new(r"integers have no `(\w+)`").unwrap().captures(msg) else { return vec![] };
    let name = c[1].to_string();
    let head = format!(".{name}(");
    // 診断の位置 (式の先頭) から始まる呼び出しを選ぶ。
    let col_byte = text.char_indices().nth(col.saturating_sub(1)).map_or(text.len(), |(b, _)| b);
    let mut cand = None;
    let mut from = 0;
    while let Some(i) = text[from..].find(&head) {
        let at = from + i;
        if postfix_start(text, at).is_some_and(|s| s <= col_byte) {
            cand = Some(at);
            if postfix_start(text, at) == Some(col_byte) {
                break;
            }
        }
        from = at + 1;
    }
    let Some(at) = cand else { return vec![] };
    let Some(start) = postfix_start(text, at) else { return vec![] };
    let kind = if name.starts_with("wrapping_") { "Wrapping" } else { "Saturating" };
    let recv = text[start..at].trim();
    let deref = msg.contains("[the receiver is a reference");
    if !deref && Regex::new(r"^[a-z_][a-z0-9_]*$").unwrap().is_match(recv) {
        if let Some(fx) = local_wrapping_fix(file, line, recv, kind, lines) {
            return fx;
        }
    }
    let recv_s = if deref { format!("*{recv}") } else { recv.to_string() };
    let Some((acc, end)) = wrapping_chain(text, at, &recv_s, false, kind, None) else { return vec![] };
    let new = format!("({acc}).get()");
    let before = &text[..start];
    let after = &text[end..];
    let width = before.chars().count() + new.chars().count() + after.chars().count();
    if width > 100 {
        // 文の右辺 (`x = ..`・`let x = ..`・`return ..`・`Ok(..)`・`Some(..)`・文の値そのもの) なら、途中の値を `let` に取って 100 字に収める。
        let lhs_ok = Regex::new(r"^\s*(let (mut )?[a-z_][a-z0-9_]*(: [\w<>.,]+)? = |[a-z_][a-z0-9_.]* = |return |Ok\(|Some\(|)$").unwrap().is_match(before);
        let rest_ok = after.chars().all(|c| matches!(c, ')' | '?'));
        let Some((steps, _)) = chain_steps(text, at, kind, None) else { return vec![] };
        let ind: String = text.chars().take_while(|ch| *ch == ' ').collect();
        // 文の頭 (`let`・`return`・`if`・`for`・`match`・代入・呼び出し) の式なら、連なり全体を直前の `let` に出して名前で置き換える。
        // (`while` の条件は毎回評価し直し、match の腕・構造体の欄・引数の折り返しは文の外なので除く。)
        let hoistable = Regex::new(r"^\s*(let |return |if |for |match |[a-z_][\w.]* = |[a-z_][\w.]*\()").unwrap().is_match(text)
            && !text.contains("=>")
            && !text.trim_end().ends_with(',');
        let hoist = hoistable && !(lhs_ok && rest_ok);
        if !hoist && !(lhs_ok && rest_ok) {
            return vec![];
        }
        // 引き上げるときは、`let 名前 = (連なり).get()` を作って元の行の連なりを名前に置き換える。
        let hname = fresh_name(lines, &[&format!("w{line}")]);
        let (before, after, tail) = if hoist {
            (format!("{ind}let {hname} = "), String::new(), Some(format!("{}{hname}{}", &text[..start], &text[end..])))
        } else {
            (before.to_string(), after.to_string(), None)
        };
        let (before, after) = (before.as_str(), after.as_str());
        if let Some(t) = &tail {
            if t.chars().count() > 100 {
                return vec![];
            }
        }
        let fits = |ls: &[String]| ls.iter().all(|l| l.chars().count() <= 100);
        let base = fresh_name(lines, &[&format!("v{line}")]);
        let tmp = |k: usize| if k == 0 { base.clone() } else { format!("{base}{}", (b'a' + (k - 1) as u8 % 26) as char) };
        let rw = format!("core.num.{kind}.new({})", unparen(&recv_s));
        // 段階 1: 受け手の包みだけを `let` に取る。段階 2: 演算の 1 段ごとに `let` を取る。
        let mut tries: Vec<Vec<String>> = vec![];
        tries.push(vec![format!("{ind}let {} = {rw}", tmp(0)), format!("{before}({}).get(){after}", render_steps(&tmp(0), &steps))]);
        let mut ls = vec![format!("{ind}let {} = {rw}", tmp(0))];
        for (k, st) in steps.iter().enumerate().take(steps.len() - 1) {
            ls.push(format!("{ind}let {} = {}", tmp(k + 1), render_steps(&tmp(k), std::slice::from_ref(st))));
        }
        let last = steps.len() - 1;
        ls.push(format!("{before}({}).get(){after}", render_steps(&tmp(last), &steps[last..])));
        tries.push(ls);
        // 受け手が名前だけなら、包みは 1 つ目の演算の中に置いてよい (`let` を 1 つ減らす)。
        for mut ls in tries {
            if let Some(t) = &tail {
                ls.push(t.clone());
            }
            if fits(&ls) {
                return vec![span(file, line, text, 0, text.len(), ls.join("\n"))];
            }
        }
        return vec![];
    }
    vec![span(file, line, text, start, end, new)]
}

/// E2078: `let _名前 = e` の `_名前` (と `mut`) を `_` にする。
fn underscore_let_fix(file: &str, line: usize, msg: &str, lines: &[String]) -> Vec<Fix> {
    let Some(text) = lines.get(line.wrapping_sub(1)).map(|s| s.as_str()) else { return vec![] };
    let Some(name) = msg.strip_prefix("`let ").and_then(|r| r.split(' ').next()) else { return vec![] };
    let re = Regex::new(&format!(r"^(\s*let\s+)(mut\s+)?{}\b", regex::escape(name))).unwrap();
    let Some(c) = re.captures(text) else { return vec![] };
    vec![span(file, line, text, c[1].len(), c.get(0).unwrap().end(), "_".into())]
}
