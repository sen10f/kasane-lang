//! `full_check` の、ファイルごとの文面の検査 (改行・文法・正規形・lint・字句の規則)。
//! ファイルどうしは独立なので、ファイルの数が多いときはスレッドに分けて並べる。診断は元のファイルの順に戻す。

use super::*;

/// スレッドを立てるのはファイルがこの数以上のとき (小さいパッケージでは立てる手間のほうが大きい)。
const PAR_MIN_FILES: usize = 3;
/// 働き手のスタック。文法の検査と整形は再帰するので、既定の 2 MiB より大きく取る (仮想メモリの予約だけ)。
const WORKER_STACK: usize = 256 << 20;

/// 全ファイルを検査して、診断を `srcs` の順に並べて返す。結果は逐次に 1 本ずつ処理したときと同じ。
pub(super) fn check_all(srcs: &[(&Source, String, bool)], grammar: &Grammar, use_cache: bool, sigs_only: bool, run_mode: bool) -> Vec<Item> {
    let one = |i: usize| {
        let (s, root, own_len) = &srcs[i];
        check_file(s, root, *own_len, grammar, use_cache, sigs_only, run_mode).items
    };
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(srcs.len());
    if srcs.len() < PAR_MIN_FILES || n <= 1 {
        return (0..srcs.len()).flat_map(one).collect();
    }
    // 大きいファイルから取る (最後に大きいものが残って 1 本だけ走る時間を減らす)。
    let mut order: Vec<usize> = (0..srcs.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(srcs[i].0.text.len()));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let slots: Vec<std::sync::Mutex<Vec<Item>>> = srcs.iter().map(|_| Default::default()).collect();
    std::thread::scope(|sc| {
        let work = || loop {
            let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if k >= order.len() {
                break;
            }
            let i = order[k];
            *slots[i].lock().unwrap() = one(i);
        };
        // スレッドが立たなかった分は、残りの働き手 (呼び出したスレッド自身も働く) が拾う。
        let hs: Vec<_> = (1..n).filter_map(|_| std::thread::Builder::new().stack_size(WORKER_STACK).spawn_scoped(sc, work).ok()).collect();
        work();
        for h in hs {
            if let Err(p) = h.join() {
                std::panic::resume_unwind(p);
            }
        }
    });
    slots.into_iter().flat_map(|m| m.into_inner().unwrap()).collect()
}

/// 1 ファイルの検査。診断は返す `Report` に、元の逐次の処理と同じ順で積む。
fn check_file(s: &Source, srcroot: &str, own_len: bool, grammar: &Grammar, use_cache: bool, sigs_only: bool, run_mode: bool) -> Report {
    let mut rep = Report { json: false, items: vec![] };
    let fl = rel(&s.path);
    let relpath = lint_rel(s, srcroot);
    let mut memo = if use_cache && s.error.is_none() { crate::check_cache::load(&s.path, &relpath) } else { Default::default() };
    if s.path.ends_with(".ksnh") {
        // `.ksnh` が正。`strip(.ksnh)` が横の `.ksnl` とバイト一致しなければ E9050。
        match &s.ksnl {
            None => rep.add("E9050", "the .ksnl next to this .ksnh is missing; run `ksn strip` (or `ksn sync` if the LLM changed the .ksnl)", Some(&fl), 1, 1, true),
            Some(k) => {
                // `strip` の出力は、`.ksnh` が正規形なら必ず `ksn fmt` の正規形になる (設計_ksnhとロック.md 1.2)。破れていれば E0020。
                let stripped = crate::ksnh::strip(&s.text);
                let kp = format!("{}.ksnl", s.path.trim_end_matches(".ksnh"));
                // 整形 2 回分の結果は、文面が前回と同じなら再利用する (整形は 1 ファイルで数百 ms かかる)。
                let kk = if use_cache { Some(crate::check_cache::file_key(&relpath, &s.text, own_len)) } else { None };
                let bad = match (&kk, &memo.ksnh_old) {
                    (Some(k), Some((ok, v))) if k == ok => *v,
                    _ => {
                        crate::fmt::format_source_prog(&s.text, &s.path, own_len) == s.text
                            && crate::fmt::format_source_prog(&stripped, &kp, own_len) != stripped
                    }
                };
                if let Some(k) = kk {
                    memo.ksnh_new = Some((k, bad));
                }
                if bad {
                    rep.add("E0020", "the .ksnl made by stripping this .ksnh differs from its `ksn fmt` output; the comments are placed where stripping leaves a non-canonical file", Some(&fl), 1, 1, true);
                }
                if let Some(ln) = crate::ksnh::first_mismatch(&s.text, k) {
                    rep.add("E9050", "the .ksnl does not match this .ksnh with its comments removed; run `ksn strip` (or `ksn fmt`); if the LLM changed the .ksnl, run `ksn sync` to re-attach the comments", Some(&fl), ln, 1, true);
                }
            }
        }
    } else if s.path.ends_with(".ksnl") && s.error.as_ref().map_or(true, |e| e.code != "E0007") {
        for ln in crate::ksnh::comment_lines_in_ksnl(&s.text) {
            rep.add("E0059", "a comment cannot be placed in a .ksnl; write it in a .ksnh next to it", Some(&fl), ln, 1, true);
        }
    }
    // 文面だけで決まる検査 (文法・正規形・lint) は、キャッシュが有効ならファイル単位で再利用する
    // (check_cache.rs、設計_増分検査.md)。無効のときは従来どおり毎回計算する。
    let gram = if s.error.is_none() {
        Some(if use_cache { grammar.check_memo(&s.text, &mut memo.gram) } else { grammar.check(&s.text) })
    } else {
        None
    };
    // 構文エラーのとき、Rust 風の書き方をまとめて直し方つきで報告する。
    // 案内付きの行の一般的な E0002 (`expected ...`) は、同じ原因を別の言い方で重ねるだけなので出さない。
    let mut guided: Vec<usize> = vec![];
    if s.error.is_some() || !gram.as_ref().map_or(false, |g| g.ok) {
        for h in crate::rustisms::scan(&s.text) {
            // E0062 (`fn` の名前がモジュールを含まない) は、構文エラーの無いファイルでは lint の E0062 が
            // 実モジュール名つきで出すので、rustisms の側は構文エラーのファイルだけに限る (同じ行を二重に報じない)。
            if h.code == "E0062" && s.error.is_none() {
                continue;
            }
            // 誤りのある定義の外の行は、先の誤りの巻き添えか別の定義の話なので出さない (正しい定義には診断を付けない)。
            if matches!(h.code, "E0055" | "E0057") && !s.all_errors.is_empty() && !s.all_errors.iter().any(|(a, b, _)| h.line >= *a && h.line <= *b) {
                continue;
            }
            guided.push(h.line);
            rep.add(h.code, &h.msg, Some(&fl), h.line, h.col, true);
        }
    }
    if s.text.contains('\r') {
        rep.add("E0001", "CR (CRLF) is not allowed; use LF", Some(&fl), 1, 1, true);
    }
    // 字句の規則 (lexrules.rs): 書けない文字 (E0004)・NFC でない文字列とコメント (E0006)。
    let lexf = crate::lexrules::scan(&s.text);
    for f in &lexf {
        rep.add(f.code, &f.msg, Some(&fl), f.line, f.col, true);
    }
    if let Some(e) = &s.error {
        // 書けない文字が原因の字句エラー (同じ行の E0001 / E0003 など) は重ねて出さない。
        let dup = matches!(e.code.as_str(), "E0001" | "E0003") && lexf.iter().any(|f| f.code == "E0004" && f.line == e.line);
        if dup {
            return rep;
        }
        for (_, _, e) in &s.all_errors {
            if !(matches!(e.code.as_str(), "E0002" | "E0003") && guided.contains(&e.line)) {
                rep.add(&e.code, &e.msg, Some(&fl), e.line, e.col, true);
            }
        }
        return rep;
    }
    let gram = gram.unwrap();
    for (i, line) in s.lines.iter().enumerate() {
        if line.contains('\t') {
            rep.add("E0001", "tab is not allowed", Some(&fl), i + 1, line.chars().position(|c| c == '\t').map_or(1, |p| p + 1), true);
        }
        if line != line.trim_end_matches(' ') && !line.ends_with('\r') {
            rep.add("E0001", "trailing whitespace", Some(&fl), i + 1, line.trim_end_matches(' ').chars().count() + 1, true);
        }
    }
    if !s.text.ends_with('\n') || s.text.ends_with("\n\n") {
        rep.add("E0001", "file must end with exactly one LF", Some(&fl), s.lines.len(), 1, true);
    }
    let lt = s.text.replace("\r\n", "\n");
    // ファイル全体の結果は、文面と相対パスが前回と同じなら再利用する (check_cache::FileMemo::file_old)。
    let fkey = if use_cache { Some(crate::check_cache::file_key(&relpath, &s.text, own_len)) } else { None };
    let reused = match (&fkey, &memo.file_old) {
        (Some(k), Some((ok, fc))) if k == ok => Some(fc.clone()),
        _ => None,
    };
    let fc = match reused {
        Some(fc) => {
            // 定義単位の結果は前回のものをそのまま持ち越す (スロットを書き換えない)。
            memo.lint.new = memo.lint.old.clone();
            memo.gram.new.extend(memo.gram.old.iter().cloned());
            fc
        }
        None => {
            // 正規形でなくても、`ksn fmt` で正規形になり、その結果が検査を通るなら、個々の診断の代わりに
            // 「`ksn fmt` の出力と違う」(E0020) を 1 件出す。意味に関する誤りは従来どおり報告する。
            // 整形は安いので毎回やる。lint と文法は定義ごとの結果を再利用する (check_cache.rs)。
            let run_lint = |text: &str, memo: &mut crate::check_cache::FileMemo| {
                if use_cache {
                    Lint::new(&relpath, text).run_memo(&mut memo.lint)
                } else {
                    Lint::new(&relpath, text).run()
                }
            };
            let formatted = crate::fmt::format_source_prog(&s.text, &s.path, own_len);
            let fold_skips = crate::fmt::take_fold_skips();
            // `///` の行を落とす整形 (付く定義のない説明など) は、正規形とみなさない (E0002 のまま)。
            let docs = |t: &str| t.lines().filter(|l| l.starts_with("///")).count();
            let skip = formatted != s.text
                && docs(&formatted) == docs(&s.text)
                && !s.text.contains('\t')
                && run_lint(&formatted, &mut memo).is_empty()
                && (if use_cache { grammar.check_memo(&formatted, &mut memo.gram) } else { grammar.check(&formatted) }).ok;
            let mut lint = if skip { vec![] } else { run_lint(&lt, &mut memo) };
            // 書き方は 1 通り (設計_書き方は1通り.md の D1): `ksn fmt` の出力と違うファイルは誤り (E0020、致命)。
            // `ksn fmt` が直せる揺れ (間隔・並び・空行・名前の参照形・末尾の `return` など) をこの 1 つの規則で拾う。
            if formatted != s.text && docs(&formatted) == docs(&s.text) && !s.text.contains('\t') {
                let (a, b): (Vec<&str>, Vec<&str>) = (s.text.lines().collect(), formatted.lines().collect());
                let n = (0..a.len().max(b.len())).filter(|&i| a.get(i) != b.get(i)).count();
                let first = (0..a.len().max(b.len())).find(|&i| a.get(i) != b.get(i)).unwrap_or(0);
                let msg = format!("the file differs from the `ksn fmt` output ({} line(s) differ, first at line {}): run `ksn fmt`", n, first + 1);
                lint.push(("fmtdiff".to_string(), first + 1, msg));
            }
            // b2: fmt が畳めずに書き換えを見送った所 (非致命の W0020。lint と一緒にキャッシュに載るので、再利用した回にも出る)。
            for (ln, why, _) in fold_skips {
                let msg = format!("`ksn fmt` could not fold this line under 100 columns, so it left the rewrite undone ({}): split the expression into `let` bindings", why);
                lint.push(("foldskip".to_string(), ln, msg));
            }
            crate::check_cache::FileCheck { skip, lint }
        }
    };
    if let Some(k) = fkey {
        memo.file_new = Some((k, fc.clone()));
    }
    if use_cache {
        crate::check_cache::store(&s.path, &relpath, &memo);
    }
    // 本体の無い定義 (`--signatures-only`) の未使用の引数は本体が無いので数えない (E1020 を出さない)。
    let headless: Vec<usize> = if sigs_only { s.defs.iter().filter(|d| d.header_only).map(|d| d.line).collect() } else { vec![] };
    for (code, ln, msg) in fc.lint.into_iter().filter(|(c, ln, _)| !(c == "unused" && headless.contains(ln))) {
        // `order` (E0020) も致命 (書き方は 1 通り。`ksn fmt` が直せるものは skip の分岐で 1 件にまとめる)。
        let fatal = !(run_mode && code == "unused") && code != "foldskip";
        rep.add(lint_code(&code), &msg, Some(&fl), ln, 0, fatal);
    }
    if fc.skip {
        return rep;
    }
    let g = gram;
    if !g.ok && !guided.contains(&g.line) {
        rep.add(g.code, &g.msg, Some(&fl), g.line, g.col, true);
    }
    rep
}
