//! `ksn fix` の前段: 構文として読めないファイルでも当てられる、生の文面の書き換え。
//! Rust 風の表面の形 (E0056 1 行ブロック・E0047 `enum X: A, B` /
//! `type X: f: T` と丸括弧の本体・E0062 `impl T for Y` の中の短い `fn`) を、直し方が 1 つに決まるものだけ
//! 正規形へ書き換える。決まらない形は触らない (診断が残る)。意味は変えない。

fn indent_of(l: &str) -> usize {
    l.len() - l.trim_start().len()
}

/// 文字列・文字リテラルを読み飛ばす。`i` が引用符の先頭 (`"`・`'`) のとき、閉じた次の位置を返す。
fn skip_lit(cs: &[char], i: usize) -> usize {
    if cs[i] == '"' {
        let mut j = i + 1;
        while j < cs.len() {
            if cs[j] == '\\' {
                j += 2;
            } else if cs[j] == '"' {
                return j + 1;
            } else {
                j += 1;
            }
        }
        return cs.len();
    }
    if cs[i] == '\'' {
        if i + 1 < cs.len() && cs[i + 1] == '\\' {
            let mut j = i + 2;
            while j < cs.len() && cs[j] != '\'' {
                j += 1;
            }
            return (j + 1).min(cs.len());
        }
        if i + 2 < cs.len() && cs[i + 2] == '\'' {
            return i + 3;
        }
    }
    i + 1
}

/// 最上位 (括弧の深さ 0・リテラルの外) で `sep` の位置に区切る。深さの釣り合いが取れないときは None。
fn split_top(s: &str, sep: char) -> Option<Vec<String>> {
    split_top_a(s, sep, false)
}

/// `angle` なら `<` `>` も深さに数える (`->` と `=>` の `>` は数えない)。型の欄の区切り用。
fn split_top_a(s: &str, sep: char, angle: bool) -> Option<Vec<String>> {
    let cs: Vec<char> = s.chars().collect();
    let (mut depth, mut i, mut start) = (0i32, 0usize, 0usize);
    let mut out = vec![];
    while i < cs.len() {
        match cs[i] {
            '"' | '\'' => {
                i = skip_lit(&cs, i);
                continue;
            }
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '<' if angle => depth += 1,
            '>' if angle && i > 0 && cs[i - 1] != '-' && cs[i - 1] != '=' => depth -= 1,
            c if c == sep && depth == 0 => {
                out.push(cs[start..i].iter().collect::<String>());
                start = i + 1;
            }
            _ => {}
        }
        if depth < 0 {
            return None;
        }
        i += 1;
    }
    if depth != 0 {
        return None;
    }
    out.push(cs[start..].iter().collect::<String>());
    Some(out)
}

fn balanced(s: &str) -> bool {
    split_top(s, '\u{0}').is_some()
}

/// 行の最初の最上位の `{` と、それに対応する `}` の位置 (文字の添字)。
fn first_brace(cs: &[char]) -> Option<(usize, usize)> {
    let mut i = 0;
    while i < cs.len() {
        match cs[i] {
            '"' | '\'' => {
                i = skip_lit(cs, i);
                continue;
            }
            '{' => {
                let (mut d, mut j) = (0i32, i);
                while j < cs.len() {
                    match cs[j] {
                        '"' | '\'' => {
                            j = skip_lit(cs, j);
                            continue;
                        }
                        '{' => d += 1,
                        '}' => {
                            d -= 1;
                            if d == 0 {
                                return Some((i, j));
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                return None;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn last_ident(s: &str) -> &str {
    s.trim_end().rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or("")
}

/// E0056: `=> {}` は `=> ()`、`{ a; b; }` は本体を行に分ける。
fn inline_blocks(lines: Vec<String>) -> Vec<String> {
    let mut out = vec![];
    for l in lines {
        let t = l.trim_start();
        if t.starts_with("//") || t.is_empty() {
            out.push(l);
            continue;
        }
        let cs: Vec<char> = l.chars().collect();
        let Some((a, b)) = first_brace(&cs) else {
            out.push(l);
            continue;
        };
        let prefix: String = cs[..a].iter().collect();
        let body: String = cs[a + 1..b].iter().collect();
        let mut rest: String = cs[b + 1..].iter().collect();
        let ptrim = prefix.trim_end();
        // `if c { a } else { b }` / `else if c2 { .. }` の連なりを、組ごとに行へ展開する。
        let mut chain: Vec<(String, String)> = vec![];
        loop {
            let r = rest.trim_start().to_string();
            if !r.starts_with("else") {
                break;
            }
            let rc: Vec<char> = r.chars().collect();
            let Some((a2, b2)) = first_brace(&rc) else { break };
            chain.push((rc[..a2].iter().collect::<String>().trim().to_string(), rc[a2 + 1..b2].iter().collect()));
            rest = rc[b2 + 1..].iter().collect();
        }
        // 構造体リテラル・構造体パターン (直前の語が大文字始まり) と、`{ }` の後ろに続きがある形は触らない。
        if last_ident(ptrim).chars().next().map_or(false, |c| c.is_uppercase()) || !(matches!(rest.trim(), "" | ",") || (rest.trim_start().starts_with(')') && ptrim.ends_with("capture []"))) || ptrim.is_empty() {
            out.push(l);
            continue;
        }
        let kw = t.split_whitespace().next().unwrap_or("");
        if matches!(kw, "type" | "enum" | "trait" | "impl") {
            out.push(l);
            continue;
        }
        if body.trim().is_empty() {
            if ptrim.ends_with("=>") && chain.is_empty() {
                out.push(format!("{} (){}", ptrim, rest.trim_end()));
            } else {
                out.push(l);
            }
            continue;
        }
        // `match x { A => a, B => b }` (1 行の腕の列): 腕ごとに行へ分ける (腕の区切りの `,` は消す)。
        if ptrim.contains("match ") && chain.is_empty() {
            if let Some(arms) = split_top(&body, ',') {
                let arms: Vec<String> = arms.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                if arms.len() >= 2 && arms.iter().all(|a| a.contains(" => ")) {
                    let ind = " ".repeat(indent_of(&l));
                    out.push(format!("{} {{", ptrim));
                    for a in arms {
                        out.push(format!("{}    {}", ind, a));
                    }
                    out.push(format!("{}}}{}", ind, rest.trim_end()));
                    continue;
                }
            }
        }
        let Some(stmts) = split_top(&body, ';') else {
            out.push(l);
            continue;
        };
        let stmts: Vec<String> = stmts.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        if stmts.is_empty() {
            out.push(l);
            continue;
        }
        let ind = " ".repeat(indent_of(&l));
        let mut groups: Vec<(String, Vec<String>)> = vec![(format!("{} {{", prefix.trim_end()), stmts)];
        let mut ok = true;
        for (h, bd) in &chain {
            match split_top(bd, ';') {
                Some(v) => {
                    let v: Vec<String> = v.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                    if v.is_empty() {
                        ok = false;
                    }
                    groups.push((format!("{}}} {} {{", ind, h), v));
                }
                None => ok = false,
            }
        }
        if !ok {
            out.push(l);
            continue;
        }
        for (h, v) in groups {
            out.push(h);
            for s in v {
                out.push(format!("{}    {}", ind, s));
            }
        }
        out.push(format!("{}}}{}", ind, rest.trim_end()));
    }
    out
}

/// E0047: `enum N: A, B(T)` / `enum N(A, B)` / `type N: f: T, g: U` / `type N(f: T)`。
fn paren_bodies(lines: Vec<String>) -> Vec<String> {
    let mut out = vec![];
    for l in lines {
        let kw = l.split_whitespace().next().unwrap_or("");
        if indent_of(&l) != 0 || !matches!(kw, "type" | "enum") {
            out.push(l);
            continue;
        }
        let rest = l[kw.len()..].trim_start();
        let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.').collect();
        let after = rest[name.len()..].trim_start();
        let mut head = format!("{} {}", kw, name);
        let body: Option<String> = if let Some(b) = after.strip_prefix(':') {
            Some(b.to_string())
        } else if after.starts_with('(') && after.trim_end().ends_with(')') {
            Some(after.trim_end()[1..after.trim_end().len() - 1].to_string())
        } else {
            None
        };
        // `enum N: A(i32)` は `:` で始まる。`type N pub` などの後置語は決められないので触らない。
        let Some(body) = body else {
            out.push(l);
            continue;
        };
        let Some(items) = split_top_a(&body, ',', kw == "type") else {
            out.push(l);
            continue;
        };
        let items: Vec<String> = items.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        let good = !items.is_empty() && items.iter().all(|s| if kw == "type" { s.contains(':') } else { !s.contains(':') });
        if !good {
            out.push(l);
            continue;
        }
        head.push(' ');
        out.push(head.trim_end().to_string());
        for s in items {
            out.push(format!("    {}", s));
        }
    }
    out
}

/// 深さ 0 (`()` `[]` `<>` `{}` の外) の空白で区切る。
fn split_ws(s: &str) -> Option<Vec<String>> {
    let (mut d, mut cur, mut out) = (0i32, String::new(), vec![]);
    for c in s.chars() {
        match c {
            '(' | '[' | '<' | '{' => d += 1,
            ')' | ']' | '>' | '}' => d -= 1,
            _ => {}
        }
        if d < 0 {
            return None;
        }
        if c.is_whitespace() && d == 0 {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if d != 0 {
        return None;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Some(out)
}

/// 本体の文面 (`f: T g: U` / `A B(T)` / `f: T, g: U`) を 1 項目ずつに分ける。
fn body_items(kw: &str, body: &str) -> Option<Vec<String>> {
    let toks = split_ws(body)?;
    let mut items: Vec<String> = vec![];
    for t in toks {
        let t = if t.ends_with(',') { t[..t.len() - 1].to_string() } else { t };
        let new = if kw == "type" { t.contains(':') } else { true };
        if new || items.is_empty() {
            items.push(t);
        } else {
            let l = items.last_mut().unwrap();
            l.push(' ');
            l.push_str(&t);
        }
    }
    if items.is_empty() || !items.iter().all(|i| if kw == "type" { i.contains(':') && !i.ends_with(':') } else { !i.contains(':') }) {
        return None;
    }
    Some(items)
}

/// 1 行の定義 (`type N derive [..] pub f: T g: U end N`) と、本体の 1 行に複数の項目 (`a: T, b: U`)、空の `derive []`。
fn one_line_defs(lines: Vec<String>) -> Vec<String> {
    let mut out = vec![];
    let mut in_def: Option<&'static str> = None;
    for l in lines {
        let kw = l.split_whitespace().next().unwrap_or("");
        if indent_of(&l) == 0 && matches!(kw, "type" | "enum" | "trait") {
            let kw: &'static str = match kw {
                "type" => "type",
                "trait" => "trait",
                _ => "enum",
            };
            let mut line = l.replace(" derive []", "");
            if kw == "trait" {
                in_def = None;
                out.push(line.trim_end().to_string());
                continue;
            }
            // 1 行に `end N` まである形
            let rest = line[kw.len()..].trim_start().to_string();
            let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.').collect();
            if let Some(pos) = rest.rfind(&format!(" end {}", name)) {
                if rest[pos..].trim() == format!("end {}", name) && !name.is_empty() {
                    let mut mid = rest[name.len()..pos].trim().to_string();
                    let mut head = format!("{} {}", kw, name);
                    if mid.starts_with("derive") {
                        if let (Some(a), Some(b)) = (mid.find('['), mid.find(']')) {
                            let d = mid[a..=b].to_string();
                            head = format!("{} derive {}", head, d);
                            mid = mid[b + 1..].trim().to_string();
                        }
                    }
                    if let Some(m) = mid.strip_prefix(':') {
                        mid = m.trim().to_string();
                    }
                    if mid.starts_with("pub ") || mid == "pub" {
                        head.push_str(" pub");
                        mid = mid[3..].trim().to_string();
                    }
                    if let Some(items) = body_items(kw, &mid) {
                        out.push(head);
                        for i in items {
                            out.push(format!("    {}", i));
                        }
                        out.push(format!("end {}", name));
                        continue;
                    }
                }
            }
            line = line.trim_end().to_string();
            in_def = Some(kw);
            out.push(line);
            continue;
        }
        if indent_of(&l) == 0 && !l.trim().is_empty() {
            in_def = None;
        }
        if let (Some(kw), true) = (in_def, indent_of(&l) == 4) {
            let t = l.trim();
            if let Some(parts) = split_top_a(t, ',', kw == "type") {
                let parts: Vec<String> = parts.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
                if parts.len() > 1 && parts.iter().all(|p| if kw == "type" { p.contains(':') } else { !p.contains(':') }) {
                    for p in parts {
                        out.push(format!("    {}", p));
                    }
                    continue;
                }
            }
        }
        out.push(l);
    }
    out
}

/// E0062: `impl T for Y` の中の `fn name(self: &Self, ..)` を、`fn Y.name(..) .. impls T` の平らな関数にする。
fn impl_methods(lines: Vec<String>) -> Vec<String> {
    let mut out = vec![];
    let mut i = 0;
    while i < lines.len() {
        let l = &lines[i];
        let t = l.trim();
        let hdr = if indent_of(l) == 0 && t.starts_with("impl ") { t[5..].split_once(" for ") } else { None };
        let Some((tr, ty)) = hdr else {
            out.push(l.clone());
            i += 1;
            continue;
        };
        let (tr, ty) = (tr.trim().to_string(), ty.trim().to_string());
        let tr_plain = !tr.contains(' ') || tr.contains('<');
        // 型は 1 語の FQN (総称なし) のときだけ。
        if !tr_plain || ty.contains(|c: char| c == ' ' || c == '<' || c == '[') || !ty.contains('.') {
            out.push(l.clone());
            i += 1;
            continue;
        }
        // 本体は、`end <名前>` の行まで (最後の `end` が型の名前なら、それが閉じ)。
        let mut j = i + 1;
        while j < lines.len() && !(indent_of(&lines[j]) == 0 && !lines[j].trim().is_empty()) {
            j += 1;
        }
        let closed = j < lines.len() && lines[j].trim().starts_with("end ");
        let body = &lines[i + 1..j];
        let has_fn = body.iter().any(|b| indent_of(b) == 4 && b.trim_start().starts_with("fn "));
        let all_ok = body.iter().all(|b| b.trim().is_empty() || indent_of(b) >= 4);
        if !closed || !has_fn || !all_ok {
            out.push(l.clone());
            i += 1;
            continue;
        }
        out.push(l.clone());
        out.push(String::new());
        let mut cur: Option<String> = None;
        let mut buf: Vec<String> = vec![];
        let mut flush = |cur: &mut Option<String>, buf: &mut Vec<String>, out: &mut Vec<String>| {
            if let Some(n) = cur.take() {
                while buf.last().map_or(false, |b| b.trim().is_empty()) {
                    buf.pop();
                }
                out.append(buf);
                out.push(format!("end {}", n));
                out.push(String::new());
            }
            buf.clear();
        };
        for b in body {
            if indent_of(b) == 4 && b.trim_start().starts_with("fn ") {
                flush(&mut cur, &mut buf, &mut out);
                let sig = b.trim_start()[3..].trim_start();
                let name: String = sig.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.').collect();
                let rest = replace_self(&sig[name.len()..], &ty);
                let full = if name.contains('.') { name.clone() } else { format!("{}.{}", ty, name) };
                cur = Some(full.clone());
                buf.push(format!("fn {}{} impls {}", full, rest.trim_end(), tr));
            } else if cur.as_ref().map_or(false, |c| indent_of(b) == 4 && (b.trim() == format!("end {}", c) || Some(b.trim()) == c.rsplit('.').next().map(|n| format!("end {}", n)).as_deref())) {
                continue;
            } else if cur.is_some() {
                let s = if b.len() >= 4 { &b[4..] } else { "" };
                buf.push(replace_self(s, &ty));
            }
        }
        flush(&mut cur, &mut buf, &mut out);
        while out.last().map_or(false, |b| b.is_empty()) {
            out.pop();
        }
        i = j + 1;
        // 重ねて書かれた閉じ (`end Y` の後の `end impl ..` など) も取る。
        while i < lines.len() && indent_of(&lines[i]) == 0 && lines[i].trim_start().starts_with("end ") && !lines[i].trim().starts_with("end fn") {
            let nxt = i + 1 < lines.len() && lines[i].contains(" for ") || lines[i].trim_start().starts_with("end impl ");
            if !nxt {
                break;
            }
            i += 1;
        }
    }
    out
}

/// 語としての `Self` を型の名前にする (`Self::` / `Self.` も含む。リテラルの中は見ない)。
fn replace_self(s: &str, ty: &str) -> String {
    let cs: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '"' || cs[i] == '\'' {
            let j = skip_lit(&cs, i);
            out.extend(&cs[i..j]);
            i = j;
            continue;
        }
        let word_start = i == 0 || !(cs[i - 1].is_alphanumeric() || cs[i - 1] == '_');
        if word_start && cs[i..].starts_with(&['S', 'e', 'l', 'f']) && (i + 4 >= cs.len() || !(cs[i + 4].is_alphanumeric() || cs[i + 4] == '_')) {
            out.push_str(ty);
            i += 4;
            continue;
        }
        out.push(cs[i]);
        i += 1;
    }
    out
}

fn def_name(kw: &str, hdr: &str) -> String {
    let rest = hdr[kw.len()..].trim_start();
    let rest = if kw == "impl" { rest.rsplit_once(" for ").map_or(rest, |(_, y)| y.trim()) } else { rest };
    rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.').collect()
}

/// E0043: 定義の `{ ... }` (`fn f(..) -> T {` ... `}`) を、波括弧なし・`end <名前>` で閉じる形に。
/// 閉じの `}` を `end` にするのは最上位の `}` だけ。`impl` は `end <型>` (impl_methods が続けて平らにする)。
fn brace_defs(lines: Vec<String>) -> Vec<String> {
    let mut out = vec![];
    // 外側 (最上位) の定義と、`impl` / `trait` の中のメソッド (字下げ 4) の開き。
    let mut open: Option<(String, bool, bool)> = None;
    let mut inner = false;
    for l in lines {
        let t = l.trim_end();
        let kw = t.split_whitespace().next().unwrap_or("");
        if indent_of(t) == 0 && open.is_none() && matches!(kw, "fn" | "trait" | "type" | "enum" | "impl" | "test") && t.ends_with(" {") {
            let name = def_name(kw, t);
            if !name.is_empty() {
                open = Some((name, matches!(kw, "type" | "enum"), matches!(kw, "impl" | "trait")));
                out.push(t[..t.len() - 2].trim_end().to_string());
                continue;
            }
        }
        if let Some((name, fields, methods)) = &open {
            if *methods && !inner && indent_of(t) == 4 && kw == "fn" && t.ends_with(" {") {
                inner = true;
                out.push(t[..t.len() - 2].trim_end().to_string());
                continue;
            }
            if inner && t == "    }" {
                inner = false;
                continue;
            }
            if t == "}" && !inner {
                out.push(format!("end {}", name));
                open = None;
                continue;
            }
            if *fields && indent_of(t) == 4 && t.ends_with(',') {
                out.push(t[..t.len() - 1].to_string());
                continue;
            }
        }
        out.push(l);
    }
    out
}

/// 単独の `end` を、直前に開いた定義の名前つきの `end <名前>` にする。
fn bare_end(lines: Vec<String>) -> Vec<String> {
    let mut out = vec![];
    let mut open: Option<String> = None;
    let mut imp: Option<String> = None;
    for l in lines {
        let kw = l.split_whitespace().next().unwrap_or("");
        if imp.is_some() && indent_of(&l) == 4 && l.trim() == "end" {
            continue;
        }
        if indent_of(&l) == 0 && !l.trim().is_empty() {
            if kw == "impl" {
                imp = Some(def_name("impl", l.trim_end())).filter(|n| !n.is_empty());
            } else if l.trim() == "end" {
                if let Some(n) = imp.take() {
                    out.push(format!("end {}", n));
                    continue;
                }
            } else {
                imp = None;
            }
        }
        if indent_of(&l) == 0 {
            if matches!(kw, "fn" | "trait" | "type" | "enum" | "test") {
                let n = def_name(kw, l.trim_end());
                open = if n.is_empty() { None } else { Some(n) };
            } else if l.trim() == "end" {
                if let Some(n) = open.take() {
                    out.push(format!("end {}", n));
                    continue;
                }
            } else if kw == "end" {
                open = None;
            }
        }
        out.push(l);
    }
    out
}

/// `trait N[..]: fn m(..)` (見出しと最初のメソッドが同じ行) を 2 行に分ける。
fn trait_header_colon(lines: Vec<String>) -> Vec<String> {
    let mut out = vec![];
    for l in lines {
        if indent_of(&l) == 0 && l.starts_with("trait ") {
            if let Some(p) = l.find(": fn ") {
                let head = &l[..p];
                if split_top(head, '\u{0}').is_some() {
                    out.push(head.trim_end().to_string());
                    out.push(format!("    {}", l[p + 2..].trim()));
                    continue;
                }
            }
        }
        if indent_of(&l) == 4 && l.trim_start().starts_with("fn ") {
            if let Some(parts) = split_top(l.trim(), ';') {
                let parts: Vec<String> = parts.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
                if parts.len() > 1 && parts.iter().all(|p| p.starts_with("fn ")) {
                    for p in parts {
                        out.push(format!("    {}", p));
                    }
                    continue;
                }
            }
        }
        out.push(l);
    }
    out
}

/// 文の末尾の `,` (`x = expr,`): 代入の行だけ消す。
fn stmt_commas(lines: Vec<String>) -> Vec<String> {
    lines
        .into_iter()
        .map(|l| {
            let t = l.trim();
            if t.ends_with(',') && !t.starts_with("//") && balanced(t) {
                if let Some((lhs, _)) = t.split_once(" = ") {
                    if !lhs.is_empty() && lhs.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.') && !lhs.contains(char::is_whitespace) && !t.contains("=>") {
                        return l.trim_end().trim_end_matches(',').to_string();
                    }
                }
            }
            l
        })
        .collect()
}

/// `type` / `enum` / `trait` の定義が `end <名前>` で閉じていなければ、本体の終わりに足す。
fn ensure_end(lines: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut open: Option<String> = None;
    let close = |open: &mut Option<String>, out: &mut Vec<String>| {
        if let Some(n) = open.take() {
            let at = out.iter().rposition(|x| !x.trim().is_empty()).map_or(0, |k| k + 1);
            out.insert(at, format!("end {}", n));
        }
    };
    for l in lines {
        if indent_of(&l) == 0 && !l.trim().is_empty() {
            let kw = l.split_whitespace().next().unwrap_or("");
            if kw == "end" {
                open = None;
            } else {
                close(&mut open, &mut out);
                if matches!(kw, "type" | "enum" | "trait") {
                    let n = def_name(kw, l.trim_end());
                    if !n.is_empty() {
                        open = Some(n);
                    }
                }
            }
        }
        out.push(l);
    }
    close(&mut open, &mut out);
    out
}

/// 定義の見出しの末尾の `:` (`trait N[..]:` / `type N:`)、`' static` (アポストロフィの後の空白)。
fn header_colon(lines: Vec<String>) -> Vec<String> {
    lines
        .into_iter()
        .map(|l| {
            let l = if l.contains("' static") && !l.contains('"') { l.replace("' static", "'static") } else { l };
            let kw = l.split_whitespace().next().unwrap_or("").to_string();
            let kw = kw.as_str();
            if indent_of(&l) == 0 && matches!(kw, "trait" | "type" | "enum") && l.trim_end().ends_with(':') {
                return l.trim_end().trim_end_matches(':').to_string();
            }
            l
        })
        .collect()
}

/// E0061: 構造体リテラル・パターンの欄の省略形 `T { x, y }` → `T { x: x, y: y }` (同じ行に閉じる形だけ)。
fn field_shorthand(lines: Vec<String>) -> Vec<String> {
    lines
        .into_iter()
        .map(|l| {
            let t = l.trim_start();
            let first = t.split_whitespace().next().unwrap_or("");
            if t.starts_with("//") || matches!(first, "if" | "while" | "for" | "match" | "else" | "loop" | "with" | "unsafe" | "fn" | "impl" | "trait" | "type" | "enum") || t.starts_with('}') {
                return l;
            }
            let cs: Vec<char> = l.chars().collect();
            let Some((a, b)) = first_brace(&cs) else { return l };
            let before: String = cs[..a].iter().collect();
            let bt = before.trim_end();
            if !last_ident(bt).chars().next().map_or(false, |c| c.is_uppercase()) || before.contains(" if ") || before.contains(" match ") || before.contains(" while ") {
                return l;
            }
            let inner: String = cs[a + 1..b].iter().collect();
            let Some(items) = split_top(&inner, ',') else { return l };
            let items: Vec<String> = items.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            let bare = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_') && s.chars().next().map_or(false, |c| c.is_lowercase() || c == '_');
            if items.is_empty() || !items.iter().any(|s| bare(s)) || !items.iter().all(|s| bare(s) || (s.contains(':') && !s.starts_with("..") && !s.contains(" if "))) {
                return l;
            }
            let new: Vec<String> = items.iter().map(|s| if bare(s) { format!("{}: {}", s, s) } else { s.clone() }).collect();
            let rest: String = cs[b + 1..].iter().collect();
            format!("{}{{ {} }}{}", before, new.join(", "), rest)
        })
        .collect()
}

/// 空の `impl T for Y` に付いた `end T for Y` を外す。
fn empty_impl_end(lines: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for l in lines {
        if indent_of(&l) == 0 && l.starts_with("end ") && l.contains(" for ") {
            if let Some(prev) = out.iter().rev().find(|x| !x.trim().is_empty()) {
                if prev.starts_with("impl ") && prev[5..].trim() == l[4..].trim() {
                    continue;
                }
            }
        }
        out.push(l);
    }
    out
}

/// 腕の本体が代入 (`name = v` / `*name = v`) の `Pat => place = v` を、`Pat => {` ・代入 ・ `}` の 3 行にする (E0058 と同じ直し方)。
fn arm_assign(lines: Vec<String>) -> Vec<String> {
    let mut out = vec![];
    for l in lines {
        if let Some((head, rhs)) = l.trim_start().split_once(" => ") {
            let stmt = rhs.trim().trim_end_matches(',').trim_end();
            if !head.trim().is_empty() && is_place_assign(stmt) {
                let ind = " ".repeat(indent_of(&l));
                out.push(format!("{}{} => {{", ind, head));
                out.push(format!("{}    {}", ind, stmt));
                out.push(format!("{}}}", ind));
                continue;
            }
        }
        out.push(l);
    }
    out
}

/// `*`? の名前 (英数字・`_`・`.`) の後に、比較でない `=` が続く形か。
fn is_place_assign(s: &str) -> bool {
    let s = s.strip_prefix('*').unwrap_or(s);
    let name_len: usize = s.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.').map(char::len_utf8).sum();
    let first_ok = s.chars().next().map_or(false, |c| c.is_alphabetic() || c == '_');
    if name_len == 0 || !first_ok {
        return false;
    }
    let after = s[name_len..].trim_start();
    after.starts_with('=') && !after.starts_with("==") && !after.starts_with("=>")
}

/// `fn` の見出しで戻り値の型を省いたもの (`fn f(..) uses [..] ...`) に `-> ()` を足す。直し方は 1 つに決まる。
fn unit_return(lines: Vec<String>) -> Vec<String> {
    lines
        .into_iter()
        .map(|l| {
            let t = l.trim_start();
            if !t.starts_with("fn ") {
                return l;
            }
            let Some(open) = t.find('(') else { return l };
            let mut depth = 0i32;
            let mut close = None;
            for (i, b) in t.bytes().enumerate().skip(open) {
                match b {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let Some(c) = close else { return l };
            let rest = &t[c + 1..];
            let r = rest.trim_start();
            if !(r.starts_with("uses ") || r.starts_with("uses[") || r.starts_with("panics ")) {
                return l;
            }
            format!("{}{} -> (){}", &l[..indent_of(&l)], &t[..=c], rest)
        })
        .collect()
}

/// E0052: 裸の `Vec` `String` `HashMap` `BTreeMap` `VecDeque` `Box` を完全な道筋へ (直し方は 1 つ。文字列・コメント・`.` の後は触らない)。
fn bare_std_types(lines: Vec<String>) -> Vec<String> {
    lines
        .into_iter()
        .map(|l| {
            let t = l.trim_start();
            if t.starts_with("//") || t.is_empty() {
                return l;
            }
            let cs: Vec<char> = l.chars().collect();
            let mut out = String::new();
            let mut i = 0;
            while i < cs.len() {
                let c = cs[i];
                if c == '"' || c == '\'' {
                    let j = skip_lit(&cs, i);
                    out.extend(&cs[i..j]);
                    i = j;
                } else if c == '/' && i + 1 < cs.len() && cs[i + 1] == '/' {
                    out.extend(&cs[i..]);
                    break;
                } else if c.is_alphabetic() || c == '_' {
                    let mut j = i;
                    while j < cs.len() && (cs[j].is_alphanumeric() || cs[j] == '_') {
                        j += 1;
                    }
                    let w: String = cs[i..j].iter().collect();
                    let dotted = i > 0 && cs[i - 1] == '.';
                    let full = if dotted {
                        None
                    } else {
                        match w.as_str() {
                            "Vec" => Some("std.vec.Vec"),
                            "String" => Some("std.string.String"),
                            "HashMap" => Some("std.collections.HashMap"),
                            "BTreeMap" | "BtreeMap" => Some("std.collections.BtreeMap"),
                            "VecDeque" => Some("std.collections.VecDeque"),
                            "Box" => Some("std.boxed.Box"),
                            _ => None,
                        }
                    };
                    out.push_str(full.unwrap_or(&w));
                    i = j;
                } else {
                    out.push(c);
                    i += 1;
                }
            }
            out
        })
        .collect()
}

/// EF9 (A8): `fn` ヘッダの `Fn*` 境界の効果実引数の省略 (`F: core.ops.Fn<(usize,), u8>`) を、検査器の読み替え
/// (program.rs の elide_fn_effects) と同じ明示の形に書き出す: 境界に `EF, PF` を足し、型パラメータ列の末尾に
/// `EF: uses, PF: panics`、`uses` の末尾に `EF`、`panics never` を `panics PF` にする (`may` はそのまま)。名前は境界の
/// 型パラメータの名前から決める (`F` → `EF`・`PF`)。省略した境界が 2 つ以上・`panics` が変数・名前がぶつかる形は触らない
/// (検査器が E0002 で明示を求める形と、人が名前を選ぶ形)。`uses` を書いていない関数 (E4020。推論の扱いが違う) と、
/// トレイトの impl のメソッド (`impls`。トレイト側の宣言と効果変数の数を照らすので E1122 になる) も触らない。
/// `skip` は書き換えない関数の名前 (cli.rs の cmd_fix が E4010 の関数を渡す: 読み替えた `P$F` は E4010・E4011 で `never` と
/// 同じに数えるが、利用者の書いた `PF` は数えないので、書き出すと再帰の `stack` の要求が黙って消える。`stack` を持つ関数も
/// 同じ理由 (E4011 になる) で、explicit_fn_bound が触らない)。
pub fn fn_bound_effects(text: &str, skip: &dyn Fn(&str) -> bool) -> String {
    text.split('\n')
        .map(|l| {
            let name: String = l.strip_prefix("fn ").unwrap_or("").chars().take_while(|c| *c != '[' && *c != '(').collect();
            if name.is_empty() || skip(&name) {
                return l.to_string();
            }
            explicit_fn_bound(l).unwrap_or_else(|| l.to_string())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn explicit_fn_bound(l: &str) -> Option<String> {
    let rest = l.strip_prefix("fn ")?;
    let open = rest.find(['[', '('])?;
    if !rest[open..].starts_with('[') {
        return None;
    }
    let cs: Vec<char> = rest.chars().collect();
    let o = rest[..open].chars().count();
    // 型パラメータ列の閉じ `]` (`<` `>` と括弧の深さを数える)。
    let (mut depth, mut i) = (0i32, o);
    let close = loop {
        match *cs.get(i)? {
            '\'' => {
                i = skip_lit(&cs, i);
                continue;
            }
            '[' | '(' | '<' => depth += 1,
            '>' if cs[i - 1] != '-' => depth -= 1,
            ']' | ')' => {
                depth -= 1;
                if depth == 0 {
                    break i;
                }
            }
            _ => {}
        }
        i += 1;
    };
    let inner: String = cs[o + 1..close].iter().collect();
    let mut gens = split_top_a(&inner, ',', true)?;
    let names: Vec<String> = gens.iter().map(|g| g.trim().split(':').next().unwrap_or("").trim().to_string()).collect();
    let mut hit: Option<(usize, String)> = None;
    for (gi, g) in gens.iter_mut().enumerate() {
        let Some((n, b)) = g.split_once(':') else { continue };
        let mut bounds = split_top_a(b, '+', true)?;
        for bd in bounds.iter_mut() {
            let t = bd.trim();
            let Some(args) = ["core.ops.Fn<", "core.ops.FnMut<", "core.ops.FnOnce<"].iter().find_map(|k| t.strip_prefix(k)).and_then(|a| a.strip_suffix('>')) else { continue };
            if split_top_a(args, ',', true)?.len() != 2 {
                continue;
            }
            if hit.is_some() {
                return None;
            }
            let n = n.trim().to_string();
            let lead = &bd[..bd.len() - bd.trim_start().len()];
            let tail = &bd[bd.trim_end().len()..];
            *bd = format!("{}{}, E{}, P{}>{}", lead, &t[..t.len() - 1], n, n, tail);
            hit = Some((gi, n));
        }
        if hit.as_ref().is_some_and(|h| h.0 == gi) {
            *g = format!("{}:{}", n, bounds.join("+"));
        }
    }
    let (_, n) = hit?;
    let (e, p) = (format!("E{}", n), format!("P{}", n));
    if names.iter().any(|x| *x == e || *x == p) {
        return None;
    }
    let mut tail: String = cs[close + 1..].iter().collect();
    if tail.contains(" impls ") {
        return None;
    }
    // 関数自身の `uses` / `panics` は最後の ` uses [` の所 (引数や戻り値の fn ポインタ型の欄はそれより前にある)。
    let k = tail.rfind(" uses [")?;
    // 引数の列の閉じ `)` の位置 (ヘッダに文字列のリテラルは無い)。
    let pend = tail
        .char_indices()
        .scan(0i32, |d, (i, c)| {
            *d += match c {
                '(' => 1,
                ')' => -1,
                _ => 0,
            };
            Some((i, *d))
        })
        .find(|&(_, d)| d == 0)
        .map(|(i, _)| i)?;
    if k < pend {
        return None; // 引数の列の中にしか `uses` が無い (関数自身の欄が無い)
    }
    let a = k + " uses [".len();
    let b = a + tail[a..].find(']')?;
    let pk = tail[b..].find(" panics ").map(|x| b + x + " panics ".len());
    match pk.map(|x| tail[x..].split_whitespace().next().unwrap_or("").to_string()).as_deref() {
        // `stack N` を持つ再帰の関数は、読み替えた `P$F` なら `never` と同じに数えて `stack` を許すが、利用者の `PF` は
        // 数えない (E4011 になる)。書き換えると判定が変わるので触らない。
        Some("never") if tail[b..].contains(" stack ") => return None,
        Some("never") => {
            let x = pk.unwrap_or(0);
            tail.replace_range(x..x + "never".len(), &p);
        }
        Some("may") | None => {}
        Some(_) => return None,
    }
    let ins = if tail[a..b].trim().is_empty() { e.clone() } else { format!(", {}", e) };
    tail.insert_str(b, &ins);
    let head: String = cs[..o].iter().collect();
    Some(format!("fn {}[{}, {}: uses, {}: panics]{}", head, gens.join(","), e, p, tail))
}

/// EF9 (A8・決定 40): 欄に効果実引数を省いた `dyn Tr` (`Tr[E: uses, P: panics]`) を持つ型 `ty` を、効果変数で総称にする。
/// 型の見出しに `gens` (`E: uses, P: panics`)、欄と `ty` のメソッドの署名の `dyn Tr` に `<E, P>` (`traits` の対)、impl 行と
/// メソッドの署名の `ty` に `<eargs>` を足す。`ty` を引数に受けるメソッド (トレイトの impl のメソッドを除く) は、`uses` に
/// `e` (効果変数。無ければ空) を足し、`panics never` を `p` (panic 変数) にする (`may` はそのまま。`stack` を持つものは触らない)。
/// 呼び出し側の `ty` の型 (`r: &ty`) は触らない: 効果実引数は使う側が決める (`&ty<[io.console], may>`)。
pub fn dyn_field_effects(text: &str, ty: &str, traits: &[(String, String)], gens: &str, eargs: &str, e: &str, p: &str) -> String {
    let id = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
    // `dyn Tr` の後ろに `<` が無いものだけに実引数を足す。
    let add_dyn = |s: &str| {
        let mut s = s.to_string();
        for (tr, a) in traits {
            let pat = format!("dyn {}", tr);
            let mut from = 0;
            while let Some(k) = s[from..].find(&pat).map(|k| k + from) {
                let end = k + pat.len();
                if s[end..].chars().next().map_or(true, |c| !id(c) && c != '<') {
                    s.insert_str(end, &format!("<{}>", a));
                }
                from = end;
            }
        }
        s
    };
    // 語として現れる `ty` (前後が名前の文字でない。後ろに `<` があるものは書き済み) に実引数を足す。
    let add_ty = |s: &str| {
        let mut out = String::new();
        let mut rest = s;
        while let Some(k) = rest.find(ty) {
            let before = if k > 0 { rest[..k].chars().last() } else { out.chars().last() };
            let after = rest[k + ty.len()..].chars().next();
            out.push_str(&rest[..k + ty.len()]);
            if before.map_or(true, |c| !id(c)) && after.map_or(true, |c| !id(c) && c != '<') {
                out.push_str(&format!("<{}>", eargs));
            }
            rest = &rest[k + ty.len()..];
        }
        out.push_str(rest);
        out
    };
    // 名前の直後の `[..]` に足すか、`[..]` を作る。
    let add_gens = |head: &str, rest: &str| -> String {
        if let Some(r) = rest.strip_prefix('[') {
            let mut depth = 1i32;
            for (i, c) in r.char_indices() {
                match c {
                    '[' | '<' | '(' => depth += 1,
                    ']' | ')' => depth -= 1,
                    '>' if !r[..i].ends_with('-') => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    return format!("{}[{}, {}]{}", head, &r[..i], gens, &r[i + 1..]);
                }
            }
            format!("{}{}", head, rest)
        } else {
            format!("{}[{}]{}", head, gens, rest)
        }
    };
    let mut in_type = false;
    let mut out = vec![];
    for l in text.split('\n') {
        let mut l = l.to_string();
        if let Some(r) = l.strip_prefix(&format!("type {}", ty)) {
            if r.is_empty() || r.starts_with(' ') || r.starts_with('[') {
                l = add_gens(&format!("type {}", ty), r);
                in_type = true;
            }
        } else if in_type {
            if l == format!("end {}", ty) {
                in_type = false;
            } else {
                l = add_dyn(&l);
            }
        } else if l.starts_with("impl ") && l.ends_with(&format!(" for {}", ty)) {
            l = format!("impl[{}]{}<{}>", gens, &l["impl".len()..], eargs);
        } else if let Some(r) = l.strip_prefix(&format!("fn {}.", ty)) {
            let n: usize = r.chars().take_while(|c| c.is_alphanumeric() || *c == '_').map(char::len_utf8).sum();
            let head = format!("fn {}.{}", ty, &r[..n]);
            let sig = add_ty(&add_dyn(&r[n..]));
            // 引数の列 (最初の `(` から対の `)` まで) に `ty<..>` があれば、`ty` を受けるメソッド。
            let params = sig.find('(').and_then(|o| {
                let mut d = 0i32;
                sig[o..].char_indices().find_map(|(i, c)| {
                    d += match c {
                        '(' => 1,
                        ')' => -1,
                        _ => 0,
                    };
                    (d == 0).then(|| &sig[o..o + i])
                })
            });
            let takes = params.map_or(false, |ps| ps.contains(&format!("{}<{}>", ty, eargs)));
            let mut sig = add_gens(&head, &sig)[head.len()..].to_string();
            if takes && !sig.contains(" impls ") {
                if let Some(k) = sig.rfind(" uses [") {
                    let a = k + " uses [".len();
                    if let Some(b) = sig[a..].find(']').map(|x| x + a) {
                        let pk = sig[b..].find(" panics never").map(|x| x + b);
                        if let (Some(x), false) = (pk, p.is_empty() || sig[b..].contains(" stack ")) {
                            sig.replace_range(x + " panics ".len()..x + " panics never".len(), p);
                        }
                        if !e.is_empty() && !sig[a..b].split(',').any(|x| x.trim() == e) {
                            sig.insert_str(b, &if sig[a..b].trim().is_empty() { e.to_string() } else { format!(", {}", e) });
                        }
                    }
                }
            }
            l = format!("{}{}", head, sig);
        }
        out.push(l);
    }
    out.join("\n")
}

/// 生の文面にすべての表面の書き換えを、動かなくなるまで当てる。
pub fn rewrite(text: &str) -> String {
    let mut cur = text.to_string();
    for _ in 0..50 {
        let mut lines: Vec<String> = cur.split('\n').map(String::from).collect();
        lines = header_colon(lines);
        lines = empty_impl_end(lines);
        lines = field_shorthand(lines);
        lines = brace_defs(lines);
        lines = bare_end(lines);
        lines = trait_header_colon(lines);
        lines = impl_methods(lines);
        lines = stmt_commas(lines);
        lines = one_line_defs(lines);
        lines = paren_bodies(lines);
        lines = unit_return(lines);
        lines = arm_assign(lines);
        lines = inline_blocks(lines);
        lines = bare_std_types(lines);
        lines = ensure_end(lines);
        let next = lines.join("\n");
        if next == cur {
            break;
        }
        cur = next;
    }
    cur
}

#[cfg(test)]
mod tests {
    use super::explicit_fn_bound as x;

    #[test]
    fn elided_fn_bound_is_written_out() {
        assert_eq!(x("fn t.ap[F: core.ops.Fn<(usize,), u8>](f: F) -> u8 uses [] panics never").as_deref(), Some("fn t.ap[F: core.ops.Fn<(usize,), u8, EF, PF>, EF: uses, PF: panics](f: F) -> u8 uses [EF] panics PF"));
        assert_eq!(
            x("fn t.go['a, T, G: core.ops.FnMut<(&T,), bool> + core.marker.Send](v: &'a T, g: G) -> bool uses [alloc] panics may pub").as_deref(),
            Some("fn t.go['a, T, G: core.ops.FnMut<(&T,), bool, EG, PG> + core.marker.Send, EG: uses, PG: panics](v: &'a T, g: G) -> bool uses [alloc, EG] panics may pub")
        );
        // 引数と戻り値の fn ポインタ型の欄は関数自身の欄ではない。
        assert_eq!(
            x("fn t.cb[F: core.ops.Fn<(u8,), u8>](f: F, cb: fn(u8) -> u8 uses [] panics never) -> fn(u8) -> u8 uses [] panics may uses [alloc] panics never").as_deref(),
            Some("fn t.cb[F: core.ops.Fn<(u8,), u8, EF, PF>, EF: uses, PF: panics](f: F, cb: fn(u8) -> u8 uses [] panics never) -> fn(u8) -> u8 uses [] panics may uses [alloc, EF] panics PF")
        );
        // 明示の形・省略が 2 つ・panics が変数・名前のぶつかり・境界の無い関数・字下げした行は触らない。
        for l in [
            "fn t.ap[F: core.ops.Fn<(usize,), u8, E, P>, E: uses, P: panics](f: F) -> u8 uses [E] panics P",
            "fn t.two[F: core.ops.Fn<(), u8>, G: core.ops.Fn<(), u8>](f: F, g: G) -> u8 uses [] panics never",
            "fn t.pv[F: core.ops.Fn<(), u8>, Q: panics](f: F) -> u8 uses [] panics Q",
            "fn t.cl[F: core.ops.Fn<(), u8>, EF: uses](f: F) -> u8 uses [EF] panics never",
            "fn t.id[T](v: T) -> T uses [] panics never",
            "fn t.inf[F: core.ops.Fn<(), u8>](f: F) -> u8",
            "fn t.T.m[F: core.ops.Fn<(), u8>](self: &t.T, f: F) -> u8 uses [] panics never impls t.Tr",
            "fn t.rec[F: core.ops.Fn<(), u8>](f: F) -> u8 uses [] panics never stack 4096",
            "    fn t.indented[F: core.ops.Fn<(), u8>](f: F) -> u8 uses [] panics never",
        ] {
            assert_eq!(x(l), None, "{}", l);
        }
    }
}
