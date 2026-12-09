//! `ksn` コマンド (stage0)。Python 参照実装 ksn/cli.py の移植。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use sha2::{Digest, Sha256};

use crate::check::{Checker, header_is_pub, impl_target};
use crate::doclink::Known;
use crate::explain::EXPLAIN;
use crate::fmt::{format_source_prog, mechanical_collapse};
use crate::types::std_to_alloc;
use crate::grammar::{py_repr, Grammar};
use crate::interp::Interp;
use crate::lint::Lint;
use crate::natives::NATIVE_NAMES;
use crate::program::{Def, Program};
use crate::git_tags::SemVer;
use crate::project::*;
use crate::value::Ctl;

mod check_text;

pub(crate) const VERSION: &str = "0.1.0-alpha.1";

fn lint_code(c: &str) -> &'static str {
    match c {
        "fqn" => "E1001",
        "nfqn" => "E0062",
        "name" => "E0010",
        "order" | "fmtdiff" => "E0020",
        "foldskip" => "W0020",
        "attr" => "E0021",
        "blank" => "E0030",
        "indent" => "E0031",
        "pub" => "E1010",
        "unused" => "E1020",
        "impcollide" => "E1111",
        _ => "E0020",
    }
}

// ------------------------------------------------------------ 診断
#[derive(Clone)]
pub struct Item {
    pub code: String,
    pub fatal: bool,
    pub fqn: Option<String>,
    pub file: Option<String>,
    pub line: usize,
    pub col: usize,
    pub message: String,
    pub fix: Vec<crate::fixes::Fix>,
}

pub struct Report {
    json: bool,
    items: Vec<Item>,
}

fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            '\u{8}' => o.push_str("\\b"),
            '\u{c}' => o.push_str("\\f"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn fix_json(fixes: &[crate::fixes::Fix]) -> String {
    let parts: Vec<String> = fixes
        .iter()
        .map(|f| {
            format!(
                "{{\"file\": {}, \"line\": {}, \"col\": {}, \"end_line\": {}, \"end_col\": {}, \"replace\": {}}}",
                json_str(&f.file),
                f.line,
                f.col,
                f.end_line,
                f.end_col,
                json_str(&f.replace)
            )
        })
        .collect();
    format!("[{}]", parts.join(", "))
}

/// 修正案がある診断の文面の末尾に足す旨 (人の読む文面だけ)。
const FIXABLE_NOTE: &str = " (`ksn fix` で直せる)";
const DROP_NOTE: &str = " (`core.ops.Drop.drop` は `uses [] panics never` で固定で広げられない。効果を `drop` の外へ移すか、値から届くメモリに記録する: `ksn explain E4021`)";
const WEAKEN_NOTE: &str = " (`ksn fix --weaken` で宣言を広げて直せる。広げずに済むなら本体を直す)";

/// 呼び出し元の `uses` / `panics` を広げる直し (E4001・E4002)。
fn widens(code: &str) -> bool {
    matches!(code, "E4001" | "E4002")
}

/// 未解決の E4001・E4002 を本体に持つ関数を呼ぶ関数の E4025 の (ファイル, 行)。文面で見る: 誤りのある関数の名前の
/// 最後の部分を `.名前(` で呼ぶ本体を持つ関数を選ぶ (メソッドの呼び出しも拾うので、多めに止めることはある)。
fn held_e4025(items: &[Item]) -> std::collections::HashSet<(String, usize)> {
    let fn_name = |l: &str| {
        let r = l.trim_start().strip_prefix("fn ")?;
        Some(r.split(|c| c == '(' || c == '[').next()?.rsplit('.').next()?.to_string())
    };
    let read = |f: &str| fs::read_to_string(f).unwrap_or_default();
    let mut bad: std::collections::HashSet<String> = Default::default();
    for it in items.iter().filter(|i| widens(&i.code)) {
        let Some(f) = &it.file else { continue };
        let text = read(f);
        let lines: Vec<&str> = text.lines().collect();
        if let Some(n) = (0..it.line.min(lines.len())).rev().find_map(|k| fn_name(lines[k])) {
            bad.insert(n);
        }
    }
    // uses・panics をまだ書いていない関数 (`.ksnr` の写し・推論の段の入力) を呼ぶ関数の E4025 も保留する。呼び先の uses が決まる前の
    // 値から求めた E4025 は、宣言を正しく広く書いた呼び出し元を狭めるため (設計 6.2 の 3: 呼び先から先に決める不動点)。
    for f in items.iter().filter(|i| i.code == "E4025").filter_map(|i| i.file.as_ref()).collect::<std::collections::BTreeSet<_>>() {
        for l in read(f).lines() {
            if l.starts_with("fn ") && !l.contains(" uses [") {
                if let Some(n) = fn_name(l) {
                    bad.insert(n);
                }
            }
        }
    }
    if bad.is_empty() {
        return Default::default();
    }
    items
        .iter()
        .filter(|i| i.code == "E4025")
        .filter_map(|it| {
            let f = it.file.as_ref()?;
            let text = read(f);
            let lines: Vec<&str> = text.lines().collect();
            let own = fn_name(lines.get(it.line.checked_sub(1)?)?)?;
            let body: Vec<&str> = lines.get(it.line..)?.iter().take_while(|l| !l.trim_start().starts_with("end ")).copied().collect();
            let calls = |b: &String| *b != own && body.iter().any(|l| l.contains(&format!(".{}(", b)));
            bad.iter().any(calls).then(|| (f.clone(), it.line))
        })
        .collect()
}

/// 各診断に修正案を付ける (ソースは診断のファイルから読む)。
fn attach_fixes(items: &mut [Item]) {
    let mut cache: HashMap<String, Vec<String>> = HashMap::new();
    // L3 (LLM-5): 根の `[allow]` に行のあるモジュールでは、直しは上限の中の葉しか書かない。
    let manifest = find_root().ok().and_then(|r| crate::project::read_manifest(&r).ok());
    for it in items.iter_mut() {
        let Some(file) = it.file.clone() else { continue };
        let lines = cache
            .entry(file.clone())
            .or_insert_with(|| read_text(&file).unwrap_or_default().split(char::from(10u8)).map(String::from).collect());
        it.fix = crate::fixes::fixes_for(&it.code, &it.message, &file, it.line, it.col, lines);
        let bound = manifest.as_ref().and_then(|m| Some((m, m.get("package")?.get("name")?.as_str()?))).and_then(|(m, n)| crate::allow_scope::bound_for(m, n, &crate::allow_scope::module_of_rel(&file)?));
        if let Some(b) = bound {
            let over: Vec<&str> = it.fix.iter().flat_map(|f| crate::allow_scope::fix_over(&b, &f.replace)).collect();
            if !over.is_empty() {
                it.fix.clear();
                it.message.push_str(&format!(" (not fixed: the [allow] row of this module does not allow {}; a person widens the row or the function changes)", over.join(", ")));
            }
        }
        // 機械的に直せる診断は、人の読む文面の末尾にその旨を足す (code・並び順は変えない)。
        // 段 1b の C2b: 効果と panics を広げる直しは `ksn fix --weaken` だけが当てる。
        let note = if widens(&it.code) { WEAKEN_NOTE } else { FIXABLE_NOTE };
        if !it.fix.is_empty() && !it.message.ends_with(note) {
            it.message.push_str(note);
        }
        // `Drop.drop` は広げられないので、直し方を文面で示す (E4021 の explain と同じ)。
        if it.fix.is_empty() && widens(&it.code) && crate::fixes::in_drop_impl(lines, it.line) && !it.message.ends_with(DROP_NOTE) {
            it.message.push_str(DROP_NOTE);
            continue;
        }
        // 公開の関数を広げる直しは `--weaken` だけが当てる (素の `ksn fix` は当てない) ので、修正案は付けずに直し方だけ示す。
        if it.fix.is_empty() && widens(&it.code) && !it.message.ends_with(WEAKEN_NOTE) && crate::fixes::only_with_weaken(&it.code, &it.message, &file, it.line, it.col, lines) {
            it.message.push_str(WEAKEN_NOTE);
        }
    }
}

/// 定義ヘッダの行に付く診断のうち、メッセージが名前を示すもの (未知の型・トレイト、未使用の引数) は、
/// その名前が行の中で最初に現れる列 (1 始まり、Unicode スカラ値) を返す。
fn header_name_col(msg: &str, line: &str) -> Option<usize> {
    let name = ["unknown type ", "unknown trait ", "unused parameter "].iter().find_map(|p| msg.strip_prefix(p))?;
    let name = name.split_whitespace().next()?;
    let cs: Vec<char> = line.chars().collect();
    let ns: Vec<char> = name.chars().collect();
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    (0..cs.len()).find(|&i| {
        cs[i..].starts_with(&ns)
            && (i == 0 || !(ident(cs[i - 1]) || cs[i - 1] == '.'))
            && cs.get(i + ns.len()).map_or(true, |&c| !ident(c))
    })
    .map(|i| i + 1)
}

impl Report {
    fn new(json: bool) -> Report {
        Report { json, items: vec![] }
    }
    fn add(&mut self, code: &str, msg: &str, file: Option<&str>, line: usize, col: usize, fatal: bool) {
        self.items.push(Item {
            code: code.into(),
            fatal,
            fqn: None,
            file: file.map(String::from),
            line,
            col,
            message: msg.into(),
            fix: vec![],
        });
    }
    /// 列が分からない診断 (col == 0) に、その行の最初の非空白文字の列を補う (行が読めなければ 1)。
    fn fill_cols(&mut self) {
        let mut cache: HashMap<String, Vec<String>> = HashMap::new();
        for it in self.items.iter_mut().filter(|i| i.col == 0) {
            let lines = it.file.as_ref().map(|f| {
                cache
                    .entry(f.clone())
                    .or_insert_with(|| read_text(f).unwrap_or_default().split('\n').map(String::from).collect())
            });
            let text = lines.and_then(|ls| ls.get(it.line.wrapping_sub(1)));
            it.col = text.map_or(1, |l| {
                header_name_col(&it.message, l).unwrap_or_else(|| l.chars().take_while(|c| *c == ' ').count() + 1)
            });
        }
    }
    /// 列の補完と安定した並べ替え (出力はしない)。
    fn finish(&mut self) {
        self.fill_cols();
        self.items.sort_by(|a, b| {
            (a.file.clone().unwrap_or_default(), a.line, a.col, &a.code).cmp(&(b.file.clone().unwrap_or_default(), b.line, b.col, &b.code))
        });
    }
    fn flush(&mut self) {
        self.finish();
        for it in &self.items {
            if self.json {
                // `.ksnh` の診断は、`file` / `line` を `.ksn` のものにして、人用の行を `ksnh_line` に足す (U4)。
                let (file, line, extra) = match it.file.as_deref().filter(|f| f.ends_with(".ksnh")) {
                    Some(f) => {
                        let map = crate::ksnh::line_map(&read_text(f).unwrap_or_default());
                        let l = map.get(it.line.wrapping_sub(1)).copied().unwrap_or(it.line);
                        (Some(format!("{}.ksn", f.trim_end_matches(".ksnh"))), l, format!(", \"ksnh_line\": {}", it.line))
                    }
                    None => (it.file.clone(), it.line, String::new()),
                };
                // W9040 には D3 の分類と d3-unsupported.md の表の行を足す (段 1b の 1bS。表に無い理由は "unknown")。
                let extra = if it.code == "W9040" || it.code == "E9041" {
                    let (c, r) = crate::d3_table::classify(&it.message).map_or(("unknown", 0), |r| (r.class.name(), r.row));
                    format!("{}, \"d3_class\": {}, \"d3_row\": {}", extra, json_str(c), r)
                } else {
                    extra
                };
                println!(
                    "{{\"code\": {}, \"fatal\": {}, \"fqn\": {}, \"file\": {}, \"line\": {}, \"col\": {}, \"message\": {}, \"fix\": {}{}}}",
                    json_str(&it.code),
                    it.fatal,
                    it.fqn.as_ref().map_or("null".to_string(), |x| json_str(x)),
                    file.as_ref().map_or("null".to_string(), |x| json_str(x)),
                    line,
                    it.col,
                    json_str(&it.message),
                    fix_json(&it.fix),
                    extra
                );
            } else {
                let loc = match &it.file {
                    Some(f) => format!("{}:{}:{}", f, it.line, it.col),
                    None => "<project>".to_string(),
                };
                println!("{}: {}{}: {}", loc, it.code, if it.fatal { "" } else { " (non-fatal)" }, it.message);
                // 字を指す診断 (col > 0) は、該当するソース行と列位置を示す `^` を添える。止めない診断
                // (non-fatal) には添えない (`ksn run` はそれをプログラムの出力と同じ標準出力に出すため)。
                if it.col > 0 && it.fatal {
                    if let Some((line_text, caret)) = source_line_caret(it.file.as_deref(), it.line, it.col) {
                        println!("   | {}", line_text);
                        println!("   | {}", caret);
                    }
                }
            }
        }
    }
    fn fatal(&self) -> bool {
        self.items.iter().any(|i| i.fatal)
    }
}

/// 診断が指すソース行と、列（1 始まり、文字基準）を示す `^` の行を返す。
fn source_line_caret(file: Option<&str>, line: usize, col: usize) -> Option<(String, String)> {
    let file = file?;
    let text = read_text(file)?;
    let line_text = text.split('\n').nth(line.wrapping_sub(1))?;
    let len = line_text.chars().count();
    let spaces = (col - 1).min(len);
    let caret = " ".repeat(spaces) + "^";
    Some((line_text.to_string(), caret))
}

pub fn rel(path: &str) -> String {
    let cwd = norm(&std::env::current_dir().unwrap_or_default());
    let p = path.replace('\\', "/");
    match p.strip_prefix(&format!("{}/", cwd)) {
        Some(r) => r.to_string(),
        None => p,
    }
}

// ------------------------------------------------------------ 読み込み
pub struct Loaded {
    pub pkg: Package,
    pub deps: Vec<Package>,
    pub std: Vec<Source>,
}

pub(crate) fn load_all(root: &Path) -> Result<Loaded, ProjectError> {
    crate::vm::tick("pre");
    let pkg = load_package(root)?;
    crate::vm::tick("load_pkg");
    // L2b: 根の `[scope]` を下ろしの定数にする (spawn の子に env.vars の名前を渡す。R1〜R5 の照合も同じ表)。
    crate::allow_scope::set_root(&pkg.manifest);
    // `[native]` の C のライブラリを登録する (3.8)。インタプリタ (`extern` の `lib:` なしのシンボル) が
    // `dynamic` の共有ライブラリを探すのに使う。探索先はリンクと同じくパッケージのルートから (依存の分は
    // リンクせず、project.rs の native_link が依存の search から絶対パスに解いて実行時に開く)。
    let mut nat = crate::project::native_libs(&pkg.manifest);
    nat.search = nat.search.iter().map(|d| pkg.root.join(d).display().to_string()).collect();
    crate::ffi::set_native_libs(&nat);
    // R1・R2: fs と net の範囲の表 (実行の下ろしだけが読む。kir_lower の `fs_table`・`net_table`)。
    crate::allow_scope::set_scope_tables(&pkg);
    let deps = load_deps(&pkg)?;
    crate::vm::tick("load_deps");
    let std = load_stdlib();
    crate::vm::tick("load_std");
    Ok(Loaded { pkg, deps, std })
}

fn empty_program() -> Program {
    let mut p = Program::default();
    for n in NATIVE_NAMES {
        p.natives.insert(n.to_string());
    }
    p
}

/// std + 依存 + 本体の順に登録する。返す添字は本体の定義。
pub(crate) fn build_program(l: &Loaded) -> (Program, Vec<usize>) {
    let (p, u, _) = build_program_with(l, None);
    (p, u)
}

/// `build_program` の、標準ライブラリの定義を複製せず `Loaded` から移すもの (起動時間の短縮)。
/// 移したあとの `l.std[*].defs` は空になるので、あとで標準ライブラリの定義を読まない呼び出しだけが使う。
pub(crate) fn build_program_take(l: &mut Loaded) -> (Program, Vec<usize>) {
    let (p, u, _) = build_program_take3(l);
    (p, u)
}

/// `build_program_take` に、依存パッケージの定義の番号も返す (検査は根と依存の全部に掛ける)。
fn build_program_take3(l: &mut Loaded) -> (Program, Vec<usize>, Vec<usize>) {
    let mut std_defs: Vec<Vec<Def>> = l.std.iter_mut().map(|s| std::mem::take(&mut s.defs)).collect();
    build_program_with(l, Some(&mut std_defs))
}

fn build_program_with(l: &Loaded, taken: Option<&mut Vec<Vec<Def>>>) -> (Program, Vec<usize>, Vec<usize>) {
    let mut prog = empty_program();
    prog.entry = l.pkg.entry();
    match taken {
        Some(t) => {
            for ds in t.iter_mut() {
                for d in std::mem::take(ds) {
                    prog.add_def(d);
                }
            }
        }
        None => {
            for s in &l.std {
                for d in &s.defs {
                    prog.add_def(d.clone());
                }
            }
        }
    }
    let n_std = prog.defs.len();
    let mut dep_idx = vec![];
    let d0 = prog.defs.len();
    for dp in &l.deps {
        for s in &dp.sources {
            for d in &s.defs {
                dep_idx.push(prog.defs.len());
                prog.add_def(d.clone());
            }
        }
    }
    dep_idx.extend(prog.synthetic_since(d0));
    let mut user = vec![];
    let u0 = prog.defs.len();
    for s in &l.pkg.sources {
        for d in &s.defs {
            user.push(prog.defs.len());
            prog.add_def(d.clone());
        }
    }
    // 区別型の `new`・`get` (字面に無い定義) も利用者の定義に数える。
    user.extend(prog.synthetic_since(u0));
    crate::enum_named::run(&mut prog);
    crate::derive_json::expand(&mut prog, n_std, &mut user);
    crate::derive_variants::expand(&mut prog, n_std, &mut user);
    crate::infer::run(&mut prog);
    crate::infer::annotate_int_lits(&mut prog, &user);
    crate::infer::annotate_owned_drops(&mut prog, &user);
    (prog, user, dep_idx)
}

/// lint がモジュール名を求めるための、ソースルートからの相対パス風の名前。
/// `tests/` 配下は `<パッケージ>/tests/<名前>` にする (モジュール `<パッケージ>.tests.<名前>`)。
fn lint_rel(s: &Source, srcroot: &str) -> String {
    if s.is_test {
        format!("{}.ksn", s.module.replace('.', "/"))
    } else {
        s.path.strip_prefix(&format!("{}/", srcroot)).unwrap_or(&s.path).to_string()
    }
}

fn check_lock(pkg: &Package, deps: &[Package], rep: &mut Report) {
    for (code, msg) in verify_lock(pkg, deps).into_iter().filter(|(c, _)| c != "note") {
        rep.add(&code, &msg, Some("kasane.lock"), 1, 1, true);
    }
    // G4: 枠に `approvals = "root"` があるとき、門に掛かる承認は root の持ち物の承認の記録でしか効かない (approvals.rs)。
    // ここに置くのは、増分検査 (analyze_slice) が kasane.lock の前回の診断を捨てて check_lock だけを足し直すため。
    for m in crate::approvals::check(pkg, deps, &old_lock(&pkg.root)) {
        rep.add("E9064", &m, Some("kasane.lock"), 1, 1, true);
    }
    // L10: 旧拡張子 `.ksnl` が残っている (E9049。`ksn fix` が改名する)。 // ksnl-keep
    for f in crate::project::stale_ksnl(&pkg.root) { // ksnl-keep
        let rel = f.strip_prefix(&pkg.root).unwrap_or(&f).display().to_string();
        let twin = f.with_extension("ksn").exists();
        let msg = if twin { format!("{}: 同じモジュールの `.ksn` もある。どちらかを消す (`ksn fix` は改名しない)", rel) } else { format!("{}: 拡張子が旧い `.ksnl`。`ksn fix` が `.ksn` に改名する (中身は変えない)", rel) }; // ksnl-keep
        rep.add("E9049", &msg, Some(&rel), 1, 1, true);
    }
    // 依存の `.ksnl` は読まない。`.ksnl` だけの依存は空のパッケージになるので、再公開が要ることを案内する (E9049)。 // ksnl-keep
    for d in deps {
        let stale = crate::project::stale_ksnl(&d.root); // ksnl-keep
        if let Some(f) = stale.first() {
            let rel = f.strip_prefix(&pkg.root).unwrap_or(f).display().to_string();
            let msg = format!("依存 `{}` に旧拡張子 `.ksnl` のファイルがある ({} 件。例 {})。依存の `.ksnl` は読まない。依存の作者が `.ksn` に直して再公開する (ksn fix は依存を直さない)", d.name, stale.len(), rel); // ksnl-keep
            rep.add("E9049", &msg, Some(&rel), 1, 1, true);
        }
    }
    // L2: 根の `[allow]`・`[scope]` の意味 (E9047・E9046・E9012)。
    // L3: 上限を超えた依存と根のモジュール (E9045。`ksn lock --accept` では通らない)。
    for d in crate::allow_scope::check(pkg, deps).into_iter().chain(crate::allow_scope::bounds(pkg, deps, &old_lock(&pkg.root))) {
        rep.add(d.code, &d.msg, Some(&d.file), d.line, 1, true);
    }
    // `kasane.toml` / `kasane.lock` も `.ksn` と同じ字句と整形の規則に従う (設計_tomlとlockの書き方.md 7 章)。
    for (label, kind) in [("kasane.toml", crate::tomlstrict::Kind::Manifest), ("kasane.lock", crate::tomlstrict::Kind::Lock)] {
        let Some(t) = crate::project::read_text(&norm(&pkg.root.join(label))) else { continue };
        for f in crate::tomlstrict::analyze(kind, &t).findings {
            rep.add(f.code, &f.msg, Some(label), f.line, f.col, true);
        }
    }
}

/// 構文・正規形・意味の検査。構文エラーが無ければ Program を返す。
fn full_check(root: &Path, rep: &mut Report, run_mode: bool) -> Result<(Loaded, Option<Program>, Vec<usize>), ProjectError> {
    full_check_opts(root, rep, run_mode, false)
}

/// `ksn test` の検査: 本体に加えて、`src/` の `///` のコード例 (```` ```ksn ````) を `tests/` の統合テストとして読み込む (3.2)。
/// 例は `tests/doc_<番号>.ksn` の仮想ファイルになり、その中の診断は元の囲みの行 (`src/...:行`) に直して出す。
fn full_check_with_examples(root: &Path, rep: &mut Report) -> Result<(Loaded, Option<Program>, Vec<usize>), ProjectError> {
    let mut l = load_all(root)?;
    let testsdir = norm(&l.pkg.root.join("tests"));
    let pkg = l.pkg.name.clone();
    // (仮想ファイル, 元のファイル, 仮想ファイルでの本文の先頭行, 元の本文の先頭行)
    let mut origins: Vec<(String, String, usize, usize)> = vec![];
    let mut extra: Vec<Source> = vec![];
    let mut k = 0;
    for s in &l.pkg.sources {
        if s.is_test || s.error.is_some() {
            continue;
        }
        for ex in crate::doclink::examples(&s.lines) {
            k += 1;
            let vpath = format!("{}/doc_{}.ksn", testsdir, k);
            let name = format!("{}.tests.doc_{}.test_example", pkg, k);
            // 本文がモジュールの名前を使うときだけ import を付ける (使わない import は E1020)。
            let tail = s.module.rsplit('.').next().unwrap_or("").to_string();
            let uses_mod = ex.body.iter().any(|x| {
                x.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.')).any(|t| {
                    t == s.module || t == tail || t.starts_with(&format!("{}.", s.module)) || t.starts_with(&format!("{}.", tail))
                })
            });
            let mut text = String::new();
            let mut head = 1;
            if uses_mod {
                text.push_str(&format!("import {}\n\n", s.module));
                head += 2;
            }
            text.push_str(&format!("test {}\n", name));
            for line in &ex.body {
                if line.trim().is_empty() {
                    text.push('\n');
                } else {
                    text.push_str(&format!("    {}\n", line));
                }
            }
            text.push_str(&format!("end {}\n", name));
            origins.push((vpath.clone(), rel(&s.path), head + 1, ex.line + 1));
            extra.push(Source::from_text_test(&vpath, &testsdir, &pkg, text));
        }
    }
    l.pkg.sources.extend(extra);
    let (l, prog, user) = full_check_loaded(l, rep, false, false)?;
    for it in rep.items.iter_mut() {
        let Some(f) = it.file.clone() else { continue };
        if let Some((_, orig, vstart, ostart)) = origins.iter().find(|o| rel(&o.0) == f) {
            it.file = Some(orig.clone());
            if it.line >= *vstart {
                it.line = ostart + (it.line - vstart);
            } else {
                it.line = *ostart;
            }
            it.message = format!("in a doc example: {}", it.message);
        }
    }
    Ok((l, prog, user))
}

/// `take_std` のとき、返す `Loaded` の標準ライブラリの定義は空 (`Program` に移した)。
fn full_check_opts(root: &Path, rep: &mut Report, run_mode: bool, take_std: bool) -> Result<(Loaded, Option<Program>, Vec<usize>), ProjectError> {
    // 文法の構築 (正規表現のコンパイルが重い) は、定義単位の再利用が外れたときに初めてやる (grammar.rs)。
    let l = load_all(root)?;
    crate::vm::tick("load_all");
    full_check_loaded(l, rep, run_mode, take_std)
}

/// `full_check_opts` の、読み込み済みの `Loaded` から始めるもの (LSP の増分検査が、一部のソースだけの `Loaded` で呼ぶ)。
fn full_check_loaded(mut l: Loaded, rep: &mut Report, run_mode: bool, take_std: bool) -> Result<(Loaded, Option<Program>, Vec<usize>), ProjectError> {
    let grammar = Grammar::new();
    check_lock(&l.pkg, &l.deps, rep);
    // check_lock の外に置く: 増分検査 (analyze_slice) は check_lock を足し直すが kasane.toml の前回の診断も残すので、中に置くと E9024 が重なる。
    native_grants(&l.pkg, &l.deps, rep);
    // 本体の無い `fn` (ヘッダの直後に `end`): `ksn check --signatures-only` だけが本体なしの宣言として受ける。`ksn build` / `run` / `test` は E0067 で止める。
    // `ksn check` (フラグの無い) は従来どおり: 本体が空の `-> ()` の関数は正しい無動作の関数なので通す (既存の試験の入力もこれに頼る)。
    let sigs_only = SIGNATURES_ONLY.with(|c| c.get());
    let check_cmd = CHECK_CMD.with(|c| c.get());
    for s in l.pkg.sources.iter_mut().chain(l.deps.iter_mut().flat_map(|d| d.sources.iter_mut())) {
        let is_root = s.path.starts_with(&*norm(&l.pkg.root).to_string());
        for d in s.defs.iter_mut().filter(|d| d.header_only) {
            if sigs_only && is_root {
                d.body = None;
            } else if !check_cmd && !d.header.contains("-> () ") {
                // 本体が空で `-> ()` を返す関数は、正しい無動作の関数 (雛形と見分けない)。止めるのは値を返すはずの関数だけ。
                rep.add("E0067", &format!("`{}` has no body: write the body (a header-only definition is only checked by `ksn check --signatures-only`)", d.name), Some(&rel(&s.path)), d.line, 1, true);
            }
        }
    }
    // ``[`FQN`]`` のリンクは読み込んだ全定義に解決しなければならない (3.2、E1125)。
    {
        let known = crate::doclink::Known::of_loaded(&l);
        for s in &l.pkg.sources {
            let fl = rel(&s.path);
            for (ln, f) in crate::doclink::unresolved(&s.lines, &known) {
                rep.add("E1125", &format!("doc link to unknown definition `{}`", f), Some(&fl), ln, 1, true);
            }
        }
    }
    // 標準ライブラリを検査するときは `spec/stdlib` 自体がソースルート (モジュール名がファイルの位置から決まる)。
    let srcroot = if l.pkg.source == STDLIB_SOURCE { norm(&l.pkg.root) } else { norm(&l.pkg.root.join("src")) };
    crate::vm::tick("grammar_new");
    let use_cache = crate::check_cache::enabled();
    // パッケージが `len` / `is_empty` を独自に定義しているか (D11)。定義しているプログラムでは `x.len() == 0` の
    // 書き換えをしないので、その framework のファイルキーにもこの数を拾わせる (check_cache.rs::file_key)。
    let own_len_root = crate::fmt::own_len_method(&l.pkg.sources.iter().map(|s| s.text.as_str()).collect::<Vec<_>>());
    // 検査の対象は根のソースと、依存パッケージのソースの全部 (依存の本体も根と同じ検査を受ける。S1)。
    let mut all_srcs: Vec<(&Source, String, bool)> = l.pkg.sources.iter().map(|s| (s, srcroot.clone(), own_len_root)).collect();
    for dp in &l.deps {
        let dl = crate::fmt::own_len_method(&dp.sources.iter().map(|s| s.text.as_str()).collect::<Vec<_>>());
        let dr = norm(&dp.root.join("src"));
        all_srcs.extend(dp.sources.iter().map(|s| (s, dr.clone(), dl)));
    }
    // ファイルごとの文面の検査はファイルどうしで独立なので並べて回す (cli/check_text.rs)。診断は元の順に積む。
    rep.items.extend(check_text::check_all(&all_srcs, &grammar, use_cache, sigs_only, run_mode));
    // 依存の `.ksnh` は読まず、検査もしない (公開物は `.ksn` だけが正。2026-11-26 の決定で S1c を置き換えた)。
    if use_cache {
        // 置き場の上限を超えていたら古いものから消す (1 回だけ。ファイルごとに数えると件数の 2 乗になる)。
        crate::check_cache::trim();
    }
    crate::vm::tick("lint");
    if l.pkg.sources.iter().chain(l.deps.iter().flat_map(|d| d.sources.iter())).any(|s| s.error.is_some()) {
        return Ok((l, None, vec![]));
    }
    // パッケージは自分の名前の下の定義だけを置ける。`core` / `alloc` / `std` は処理系の標準ライブラリだけのもの (S2/S3)。
    if l.pkg.source != STDLIB_SOURCE {
        for p in std::iter::once(&l.pkg).chain(l.deps.iter()) {
            package_name_rule(p, rep);
        }
    }
    let (prog, user, dep_idx) = if take_std {
        build_program_take3(&mut l)
    } else {
        build_program_with(&l, None)
    };
    let checked: Vec<usize> = dep_idx.iter().chain(user.iter()).copied().collect();
    crate::vm::tick("build_prog");
    let (unsafe_pairs, unapproved, unlinked) = unsafe_grants(&l, rep);
    let (diags, call_res) = {
        let mut ck = Checker::new(&prog, checked.clone());
        ck.unsafe_modules = unsafe_pairs.clone();
        ck.unlinked = unlinked;
        ck.link_libs = link_libs(&l);
        ck.integration_files = l.pkg.sources.iter().filter(|s| s.is_test).map(|s| s.path.clone()).collect();
        ck.run();
        crate::vm::tick("checker");
        (ck.diags, ck.call_res.clone())
    };
    // 新しい検査 (TAST、tast_check.rs) の差し込み口: 検査器は 1 つ (`KSN_CHECKER=old|new|shadow` は非推奨で無視)。
    let mut diags = crate::tast_check::select(&prog, &checked, &unsafe_pairs, diags);
    // 依存が自分の `[unsafe] modules` に挙げたモジュールの E5001 は、根の承認が無いことを言う (4 か所の文面をここで分ける)。
    for d in diags.iter_mut().filter(|d| d.code == "E5001") {
        if let Some((_, _, note)) = unapproved.iter().find(|(src, own, _)| d.file.starts_with(src.as_str()) && crate::check::module_allows_unsafe(own, &crate::project::module_of(&d.file, src), &d.file)) {
            d.msg = format!("{}: {}", d.msg, note);
        }
    }
    // E4035 (効果の決まらない呼び出し。EF17) は依存として読まれるパッケージで誤り、根のパッケージでは警告 (Q20・決定 15)。
    let root_files: std::collections::HashSet<&str> = l.pkg.sources.iter().map(|s| s.path.as_str()).collect();
    // 根の警告は段 2a の EF4 で既定にした (前は影 `KSN_2A=shadow` でだけ出し、その関数の縮めた E4025 も伏せていた)。
    let mut diags = diags;
    // 他の診断が無いときだけ、`const` / `static` の初期化式を評価して、評価中の panic を E4024 にする (4.1)。
    // 初期化式が状態を持つ static に触れる形 (E4026) は評価しない (評価の値が実行時の状態と違いうる)。
    // 根の E4035 は警告 (致命でない) なので数えない (影で出していても初期化式の検査を飛ばさない)。
    let (prog, const_diags) = if diags.iter().all(|d| d.code == "E4035" && root_files.contains(d.file.as_str())) {
        let st = stateful_inits(&prog, &call_res);
        if st.is_empty() { eval_const_inits(prog, &user) } else { (prog, st) }
    } else {
        (prog, vec![])
    };
    diags.extend(const_diags);
    // 隠しの切り替え (試験用。配布の release ビルドでは効かない: debug か feature `test-hooks` のときだけ): 借用・線形の診断 (E30xx) を外して実行する。検査器の穴を実行時の検査 (解放済みの値の読み) で確かめる。
    let diags: Vec<_> = if cfg!(any(debug_assertions, feature = "test-hooks")) && std::env::var_os("KSN_SKIP_BORROW_DIAGS").is_some() {
        diags.into_iter().filter(|d| !d.code.starts_with("E30")).collect()
    } else {
        diags
    };
    // 同じ呼び出しに対する E1108 は、名前だけの検査と型に基づく検査が両方出しうる。最初の 1 件だけ残す。
    let mut seen_1108: std::collections::HashSet<(String, usize, usize)> = Default::default();
    // G7: 根 (テストを除く) の D5 の uncertain の関数の数。信頼のビルドの証明書の G7 の欄に載せる (止めない)。
    let root_srcs: std::collections::HashSet<&str> = l.pkg.sources.iter().filter(|s| !s.is_test).map(|s| s.path.as_str()).collect();
    ROOT_UNCERTAIN.store(diags.iter().filter(|d| d.code == "E4035" && root_srcs.contains(d.file.as_str())).map(|d| d.fqn.as_str()).collect::<std::collections::HashSet<_>>().len(), std::sync::atomic::Ordering::Relaxed);
    // 根の E4035 の警告は、同じ関数にほかの誤り (名前の解決の失敗など) があれば出さない (呼び先が決まらないのはその誤りのため)。
    // 効果の誤り (E40xx) は呼び先が決まった上での誤りなので、決まらない呼び出しの警告と並べて出す。
    let erring: std::collections::HashSet<String> = diags.iter().filter(|d| !d.code.starts_with("E40")).map(|d| d.fqn.clone()).collect();
    for d in diags {
        if d.code == "E1108" && !seen_1108.insert((d.file.clone(), d.line, d.col)) {
            continue;
        }
        let fatal = !(d.code == "E4035" && root_files.contains(d.file.as_str()));
        // L3: 上限の行のある根のモジュールの効果の決まらない関数は、上限を超えたものとして扱う (E9045)。
        if !fatal && crate::allow_scope::module_of_rel(&rel(&d.file)).is_some_and(|m| crate::allow_scope::bound_for(&l.pkg.manifest, &l.pkg.name, &m).is_some()) {
            rep.items.push(Item {
                code: "E9045".into(),
                fatal: true,
                fqn: if d.fqn == "-" { None } else { Some(d.fqn.clone()) },
                file: Some(rel(&d.file)),
                line: d.line,
                col: d.col,
                message: format!("{} has a call whose effects are not decided (E4035), so it counts as beyond the [allow] row of its module: give the callee a type or a full name", if d.fqn == "-" { "this function" } else { d.fqn.as_str() }),
                fix: vec![],
            });
        }
        if !fatal && erring.contains(&d.fqn) {
            continue;
        }
        // 根の E4035 は `ksn check` だけの警告 (決定 15)。run・test・build の出力には混ぜない。
        if !fatal && !ROOT_WARN.load(std::sync::atomic::Ordering::Relaxed) {
            continue;
        }
        rep.items.push(Item {
            code: d.code,
            fatal,
            fqn: if d.fqn == "-" { None } else { Some(d.fqn) },
            file: Some(rel(&d.file)),
            line: d.line,
            col: d.col,
            message: d.msg,
            fix: vec![],
        });
    }
    // L7 (G13): 依存の総称でない pub の関数の停止の印を求め、lock の記録と比べる (依存に致命の診断があれば下ろさない)。
    let terms = if l.deps.is_empty() || dep_fatal(rep) { Default::default() } else { crate::kir_term::dep_terms(&prog, &l.deps) };
    check_terms(&l, &terms, rep);
    LAST_TERMS.with(|c| *c.borrow_mut() = terms);
    Ok((l, Some(prog), user))
}

/// 根の外 (依存) のソースに致命の診断があるか (根の `src/`・`tests/` と、ソースでない所 (lock・toml・承認の門) は数えない。
/// 承認待ちの依存も、印を求めて記録とトークンの差分に入れるため)。
fn dep_fatal(rep: &Report) -> bool {
    rep.items.iter().any(|i| {
        // E5001 (依存の unsafe の承認が無い・失効した) は門の診断で、下ろすのを妨げない。
        i.fatal && i.code != "E0020" && i.code != "E5001" && matches!(i.file.as_deref(), Some(f) if f.ends_with(".ksn") && !f.starts_with("src/") && !f.starts_with("tests/"))
    })
}

/// L7: 依存の停止の印を lock の `[[package.api]] term` と比べる (total → may_diverge は E9060、逆は E9062、印の無い記録は E9048)。
fn check_terms(l: &Loaded, terms: &std::collections::HashMap<String, crate::lockapi::Terms>, rep: &mut Report) {
    if l.deps.is_empty() || crate::project::lock_upgrade_error_at(&l.pkg.root).is_some() {
        return;
    }
    let old = old_lock(&l.pkg.root);
    for dp in &l.deps {
        let Some(e) = old.get(&dp.name) else { continue };
        let Some((api, _, _)) = crate::lockapi::read_api(e) else { continue };
        let now = terms.get(&dp.name).cloned().unwrap_or_default();
        for (code, msg) in crate::lockapi::compare_terms(&dp.name, &crate::lockapi::read_terms(e), &api, &now) {
            rep.add(&code, &msg, Some("kasane.lock"), 1, 1, true);
        }
    }
}

/// L7: 読み込んだ根と依存を検査して、依存の停止の印を求める (`ksn update`・`ksn lock` が記録と比較に使う)。
/// 依存に致命の診断があって下ろせないときは空 (印を書かず、check が E9048 で `--upgrade` に回す)。
/// L5: 依存の記録 (lockapi::records_of) も作る。関数単位の全権の印は dep_fn_power と同じく KIR の呼び出し図で数える。
fn with_dep_terms(pkg: Package, deps: Vec<Package>) -> Result<(Package, Vec<Package>, std::collections::HashMap<String, crate::lockapi::Terms>, std::collections::HashMap<String, crate::lockapi::Recs>), ProjectError> {
    let mut rep = Report::new(true);
    let l = Loaded { pkg, deps, std: load_stdlib() };
    crate::leaves_v2::graph_begin();
    let (l, prog, _) = match full_check_loaded(l, &mut rep, false, false) {
        Ok(x) => x,
        Err(e) => {
            crate::leaves_v2::graph_take();
            return Err(e);
        }
    };
    let t = LAST_TERMS.with(|c| std::mem::take(&mut *c.borrow_mut()));
    let mine: std::collections::HashSet<String> = std::iter::once(&l.pkg).chain(&l.deps).flat_map(|p| p.sources.iter().flat_map(|s| s.defs.iter().map(|d| d.name.clone()))).collect();
    let lo = prog.as_ref().filter(|_| !rep.items.iter().any(|i| i.fatal && !i.code.starts_with("E90"))).map(|p| {
        let idx: Vec<usize> = (0..p.defs.len()).filter(|&i| mine.contains(&p.defs[i].name)).collect();
        crate::kir_lower::lower_user_lazy(p, &idx)
    });
    let marks = fn_power_marks(&l, lo.as_ref().map(|x| &x.module));
    let pkg_marks = crate::unsafe_report::full_power(&l.pkg, &l.deps);
    let rows = crate::allow_scope::allow_rows(&l.pkg.manifest);
    let recs = l
        .deps
        .iter()
        .map(|dp| {
            let public: std::collections::HashSet<&str> = dp.sources.iter().flat_map(|s| s.defs.iter()).filter(|d| d.header.split_whitespace().last() == Some("pub") || d.has_impls).map(|d| d.name.as_str()).collect();
            let fns: Vec<String> = marks.iter().filter(|m| m.pkg == dp.name && public.contains(m.fqn.as_str()) && (m.spawn || !m.via.is_empty())).map(|m| m.fqn.clone()).collect();
            let why: Vec<&str> = pkg_marks.iter().find(|m| m.name == dp.name).map(|m| m.why.clone()).unwrap_or_default();
            let mut r = crate::lockapi::records_of(dp, &why, &fns, rows.get(&dp.name).map(|r| r.as_slice()));
            crate::lockapi::add_stage3(&mut r, dp, lo.as_ref().map(|x| &x.module), &why);
            (dp.name.clone(), r)
        })
        .collect();
    Ok((l.pkg, l.deps, t, recs))
}

/// 依存の `[native]` は、根の `[trusted]` の `native` の hash が今の native の面の hash と一致するときだけ受ける (信頼の変換 3.1、T5)。
/// 依存自身の `[unsafe] native = true` は依存の宣言として残す (無ければ validate_manifest の E9024) が、承認には数えない。
/// 承認の無い・承認待ちの・失効した (E9063) 依存は E9024 で止める。依存の `[native] dynamic` の共有ライブラリは、依存の `search` から絶対パスに解いて (project.rs の native_link) 実行時に開くので、VM・木走査・ネイティブのどれでも使われる (リンカの `-l`・static のアーカイブに渡すのは根の manifest だけ)。
/// この照合で、承認なしに受理して実行時に開き lock に載せる形を閉じる。全体検査 (full_check_loaded) で照らし、増分検査は前回の結果を使う (unsafe_grants と同じ)。
fn native_grants(pkg: &Package, deps: &[Package], rep: &mut Report) {
    let trusted = crate::policy::trusted(pkg, deps);
    let outside = crate::policy::note(pkg, deps);
    let toml_text = crate::project::read_text(&norm(&pkg.root.join("kasane.toml"))).unwrap_or_default();
    for dp in deps.iter().filter(|dp| !crate::project::native_libs(&dp.manifest).is_empty()) {
        let cur = surface_of(dp);
        let line = trust_line(dp, &cur);
        let ctx = TrustCtx { dp, trusted: &trusted, toml_text: &toml_text, line: &line, outside: &outside };
        if let Some(note) = trust_note(&ctx, "native", cur.get("native").map_or("", |s| s.as_str()), rep) {
            rep.add("E9024", &format!("the [native] C libraries of dependency `{}` are not accepted: {}", dp.name, note), Some("kasane.toml"), 1, 1, true);
        }
    }
}

/// extern の link に書ける `[native]` の名前 (T7): 根は自分の `src/`・`tests/` に、依存は自分の `src/` に効く。
fn link_libs(l: &Loaded) -> Vec<(String, Vec<String>)> {
    let root = norm(&l.pkg.root);
    let own = crate::project::native_libs(&l.pkg.manifest).link_names();
    let mut v: Vec<(String, Vec<String>)> = ["src", "tests"].iter().map(|s| (format!("{}/{}/", root, s), own.clone())).collect();
    v.extend(l.deps.iter().map(|dp| (format!("{}/src/", norm(&dp.root)), crate::project::native_libs(&dp.manifest).link_names())));
    v
}

/// 面の項目ごとの部品 (project::surface_parts)。
type SurfaceParts = std::collections::BTreeMap<String, Vec<(String, Vec<u8>)>>;

/// 依存の面を 1 回だけ読み、今の面の hash と部品を返す (表示と hash が同じ読みから来る)。hash を取れなければ 3 つの項目とも
/// 理由の文面にする (どの承認とも一致しない)。
fn surface_read(dp: &Package) -> (std::collections::BTreeMap<String, String>, SurfaceParts) {
    match crate::project::surface_parts(dp) {
        Ok(p) => (crate::project::surface_hashes_of(&p), p),
        Err(e) => (["unsafe", "link", "native"].iter().map(|k| (k.to_string(), format!("(cannot be hashed: {}: {})", e.code, e.msg))).collect(), Default::default()),
    }
}

/// 依存の今の面の hash (project::surface_hashes)。
fn surface_of(dp: &Package) -> std::collections::BTreeMap<String, String> {
    surface_read(dp).0
}

/// 人が書く `[trusted]` の 1 行: 依存の今の面の hash を正規形 (tomlstrict) の順の link・native・unsafe に並べる。
fn trust_line(dp: &Package, cur: &std::collections::BTreeMap<String, String>) -> String {
    let items: Vec<String> = ["link", "native", "unsafe"].iter().filter_map(|k| Some(format!("{} = {{ hash = \"{}\" }}", k, cur.get(*k)?))).collect();
    format!("{} = {{ {} }}", dp.name, items.join(", "))
}

/// 依存の承認が無い unsafe のモジュール: (依存の `src/` の道, 依存自身の許可の組, E5001 に足す文面)。
type Unapproved = Vec<(String, Vec<(String, String)>, String)>;

/// `[unsafe] modules` の許可の組 (パッケージの道, モジュール) と、効かなかった依存の許可 (信頼の変換 3.1、T3・T4)。
/// 根の許可は自分の `src/`・`tests/` に効く。依存の許可は、根の `[trusted]` の `unsafe` の hash が今の面の hash
/// (project::surface_hashes) と一致するときだけ、依存の `src/` に効く (依存の tests/ は読まれない)。
/// 依存の extern は、さらに `link` の hash の一致が要る (3 つ目の戻り値の (依存の `src/` の道, E5001 の文面) に無いこと)。
/// hash が食い違えば承認の失効 (E9063)。承認待ちの `{}` と行の無いものは承認なしとして E5001 の文面で言い分ける。
fn unsafe_grants(l: &Loaded, rep: &mut Report) -> (Vec<(String, String)>, Unapproved, Vec<(String, String)>) {
    let root = norm(&l.pkg.root);
    let root = root.as_str();
    let ms = crate::project::unsafe_modules(&l.pkg.manifest);
    let mut pairs: Vec<(String, String)> = ["src", "tests"].iter().flat_map(|sub| ms.iter().map(move |m| (format!("{}/{}/", root, sub), m.clone()))).collect();
    let trusted = crate::policy::trusted(&l.pkg, &l.deps);
    let outside = crate::policy::note(&l.pkg, &l.deps);
    let toml_text = crate::project::read_text(&norm(&l.pkg.root.join("kasane.toml"))).unwrap_or_default();
    let mut unapproved: Unapproved = vec![];
    let mut unlinked = vec![];
    for dp in &l.deps {
        // extern は `[unsafe] modules` の中にしか置けない (E5001) ので、link の面も unsafe の面のある依存にだけある。
        let ms = crate::project::unsafe_modules(&dp.manifest);
        if ms.is_empty() {
            continue;
        }
        let src = format!("{}/src/", norm(&dp.root));
        let own: Vec<(String, String)> = ms.iter().map(|m| (src.clone(), m.clone())).collect();
        let mut cur = surface_of(dp);
        if crate::project::native_libs(&dp.manifest).is_empty() {
            cur.remove("native");
        }
        let line = trust_line(dp, &cur);
        let ctx = TrustCtx { dp, trusted: &trusted, toml_text: &toml_text, line: &line, outside: &outside };
        match trust_note(&ctx, "unsafe", cur.get("unsafe").map_or("", |s| s.as_str()), rep) {
            None => pairs.extend(own),
            Some(note) => unapproved.push((src.clone(), own, note)),
        }
        if let Some(h) = cur.get("link") {
            if let Some(note) = trust_note(&ctx, "link", h, rep) {
                unlinked.push((src, note));
            }
        }
    }
    (pairs, unapproved, unlinked)
}

struct TrustCtx<'a> {
    dp: &'a Package,
    trusted: &'a std::collections::BTreeMap<String, std::collections::BTreeMap<String, Option<String>>>,
    toml_text: &'a str,
    line: &'a str,
    /// 根の `[trusted]` に無い依存に添える、枠 (/etc/ksn/policy.toml) が承認しない理由 (G3。枠が無ければ空)。
    outside: &'a str,
}

/// 根の `[trusted]` の依存の項目 `item` (`unsafe`・`link`・`native`) の承認を今の面の hash `cur` と照らす。一致なら `None`、
/// そうでなければ E5001 (native は E9024) に足す文面 (失効なら E9063 も出す)。
fn trust_note(c: &TrustCtx, item: &str, cur: &str, rep: &mut Report) -> Option<String> {
    let (dn, line) = (&c.dp.name, c.line);
    let what = match item {
        "unsafe" => "its own [unsafe] modules take effect",
        "link" => "its extern declarations (the host libraries and symbols they link) take effect",
        _ => "its [native] C libraries (code that can run at startup) are accepted",
    };
    let safer = "Safer alternative: check whether a safe API of `core` / `alloc` / `std` already does the same";
    Some(match c.trusted.get(dn).map(|t| t.get(item)) {
        Some(Some(Some(h))) if h == cur => return None,
        Some(Some(Some(h))) => {
            let at = c.toml_text.lines().enumerate().skip_while(|(_, t)| *t != "[trusted]").find(|(_, t)| t.starts_with(&format!("{} = ", dn))).map_or(1, |(i, _)| i + 1);
            rep.add("E9063", &format!("the approval of dependency `{}` expired: the hash of its {} surface in the root [trusted] changed\n   {} {} -> {}{}\n   = a person reviews the surface with `ksn lock --diff` and accepts it with the token it prints (`ksn lock --accept {}@<token>`), which rewrites the hash in [trusted]: `{}` (`ksn fix` and the LSP do not write it)", dn, item, item, h, cur, surface_changed(h, c.dp, item), dn, line), Some("kasane.toml"), at, 1, true);
            format!("the {} approval of dependency `{}` in the root kasane.toml [trusted] expired (E9063)", item, dn)
        }
        Some(Some(None)) => format!("dependency `{}` is awaiting approval in the root kasane.toml [trusted] (`{} = {{}}`): a person reviews its {} surface with `ksn lock --diff` and accepts it with the token it prints (`ksn lock --accept {}@<token>` writes the hash: `{}`)", dn, item, item, dn, line),
        Some(None) => format!("the root kasane.toml [trusted] entry of dependency `{}` has no `{}` approval: {} only when a person approves the {} surface, e.g. `{}` (`ksn fix` does not write it; `ksn lock --diff` shows the whole surface to review). {}", dn, item, what, item, line, safer),
        None => format!("dependency `{}` is not in the root kasane.toml [trusted]: {} only when a person approves the {} surface in the root, e.g. `[trusted]` `{}` (`ksn fix` does not write it; `ksn lock --diff` shows the whole surface to review).{} {}", dn, what, item, line, c.outside, safer),
    })
}

/// 面の部品の、承認した中身 `prev` から今の中身 `now` への変化: (鍵, 前, 今)。変わらないものは除き、鍵の順。
fn part_changes<'a>(prev: &'a [(String, Vec<u8>)], now: &'a [(String, Vec<u8>)]) -> Vec<(&'a str, Option<&'a [u8]>, Option<&'a [u8]>)> {
    let mut keys: Vec<&str> = prev.iter().chain(now).map(|(k, _)| k.as_str()).collect();
    keys.sort();
    keys.dedup();
    let get = |v: &'a [(String, Vec<u8>)], k: &str| v.iter().find(|(n, _)| n == k).map(|(_, d)| d.as_slice());
    keys.into_iter().map(|k| (k, get(prev, k), get(now, k))).filter(|(_, a, b)| a != b).collect()
}

/// check の E9063 に添える、承認した面から変わった部品の名前。差分の本文は LSP にも出るので出さず、`ksn lock --diff` へ案内する。
fn surface_changed(old: &str, dp: &Package, item: &str) -> String {
    let Some(prev) = crate::project::stored_surface(old) else {
        return "\n   (the approved contents are not on this machine, so `ksn lock --diff` shows the whole current surface)".into();
    };
    let now = crate::project::surface_parts(dp).ok().and_then(|mut m| m.remove(item)).unwrap_or_default();
    let names: Vec<String> = part_changes(&prev, &now)
        .into_iter()
        .map(|(k, a, b)| format!("{}{}", shown(k).0, if a.is_none() { " (added)" } else if b.is_none() { " (removed)" } else { "" }))
        .collect();
    format!("\n   changed: {}; `ksn lock --diff` shows the diff", names.join(", "))
}

/// `ksn lock --diff` の面の説明の 1 行。
fn surface_about(dn: &str, item: &str) -> String {
    match item {
        "link" => format!("The link surface is the extern declarations of {}: the host libraries and C functions it calls.", dn),
        "native" => format!("The native surface is the [native] table of {} and the C sources and build scripts next to its archives; that code runs with the program's rights.", dn),
        _ => format!("The unsafe surface is the source of the [unsafe] modules of {} and their list; code there can do anything.", dn),
    }
}

/// 端末に出すと見えないか、見え方を変える文字: 制御文字 (タブ以外。ESC・CR を含む)、一般カテゴリ Cf の全部 (双方向の書き換え・
/// 幅の無い文字・tag 文字 U+E0000 台・ソフトハイフンなど)、行の区切り、異体字セレクタ、ハングルの埋め字、結合書記素結合子。
fn invisible(c: char) -> bool {
    (c.is_control() && c != '\t')
        || matches!(c as u32,
            0x00AD | 0x034F | 0x0600..=0x0605 | 0x061C | 0x06DD | 0x070F | 0x0890..=0x0891 | 0x08E2 | 0x115F..=0x1160 | 0x17B4..=0x17B5
            | 0x180B..=0x180F | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F | 0x3164 | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0
            | 0xFFF9..=0xFFFB | 0x110BD | 0x110CD | 0x13430..=0x1343F | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A | 0xE0000..=0xE0FFF)
}

/// 依存の中身の 1 行を端末に出せる形にする: invisible な文字を `\u{XXXX}` にする (Trojan Source のように、人に見える差分と
/// 実際の中身を食い違わせない)。置き換えたら `true`。
fn shown(line: &str) -> (String, bool) {
    let mut bad = false;
    let s = line
        .chars()
        .map(|c| {
            let u = c as u32;
            if invisible(c) {
                bad = true;
                format!("\\u{{{:04X}}}", u)
            } else {
                c.to_string()
            }
        })
        .collect();
    (s, bad)
}

/// `ksn lock --diff` の表示に色を付けるか: 標準出力が端末のとき (`CLICOLOR_FORCE` が 0 以外なら常に)。`NO_COLOR` が空でなければ付けない。
fn color_on() -> bool {
    use std::io::IsTerminal;
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    env("NO_COLOR").is_none() && (env("CLICOLOR_FORCE").is_some_and(|v| v != "0") || std::io::stdout().is_terminal())
}

/// SGR の色で囲む (色を付けないときはそのまま)。
fn sgr(on: bool, code: &str, s: &str) -> String {
    if on && !s.is_empty() && !code.is_empty() { format!("\x1b[{}m{}\x1b[0m", code, s) } else { s.to_string() }
}

/// `ksn lock --diff` の行の頭のコードの印 `[E9063]` など。門に掛かるコード (`E9060`・`E9063`・`E9064`・`pending`・`unapproved`) は太字の赤、他は黄。
fn code_tag(on: bool, code: &str) -> String {
    let c = if matches!(code, "E9060" | "E9071" | "E9063" | "E9064" | "pending" | "unapproved") { "1;31" } else { "33" };
    sgr(on, c, &format!("[{}]", code))
}

/// 複数行の文面の各行に `shown` を掛ける (lock の記録の署名やモジュール名など、AI も書ける文字列を端末に出す前に)。
fn shown_lines(s: &str) -> String {
    s.split('\n').map(|l| shown(l).0).collect::<Vec<_>>().join("\n")
}

/// `ksn lock --diff` に出す面の中身 (4 字下げ、末尾の改行なし)。`old` は承認した hash (G4 では root の持ち物の記録の hash)。
/// 保存庫にその中身があれば部品ごとの unified diff、無ければ (別の機械・掃除の後・偽物) と承認が無ければ (`first` を添えて)
/// 今の全文を行番号付きで出す。2 つ目は文字を置き換えた行があったか、3 つ目は行末の CR (改行の形) があったか。
/// `on` なら行の種類で色を付ける: diff の見出しは太字・`@@` は水色・`-` は赤・`+` は緑、全文の見出しは太字・行番号は薄く。
/// 種類は行を作った所で決め (中身の文字では決めない)、色は `shown` で見えない文字と ESC を置き換えた後に足すので、中身は色を偽れない。
fn surface_body(on: bool, old: Option<&str>, first: &str, now: &[(String, Vec<u8>)]) -> (String, bool, bool) {
    const PLAIN: &str = "";
    const GUTTER: &str = "gutter";
    let mut raw: Vec<(String, &str, Vec<(usize, usize)>)> = vec![];
    let note = match old.map(crate::project::stored_surface) {
        Some(Some(prev)) => {
            let ch = part_changes(&prev, now);
            if ch.is_empty() {
                raw.push(("(no change from the approved contents)".into(), PLAIN, vec![]));
            }
            for (k, a, b) in ch {
                let (x, y) = (a.unwrap_or_default(), b.unwrap_or_default());
                let (Ok(x), Ok(y)) = (std::str::from_utf8(x), std::str::from_utf8(y)) else {
                    raw.push((format!("{}: not UTF-8 text ({} -> {} bytes), so it cannot be shown", k, x.len(), y.len()), PLAIN, vec![]));
                    continue;
                };
                // 末尾の改行の無い部品 (モジュールの一覧・extern のヘッダ) に偽の `-`・`+` の行と "No newline" を出さない。
                if !x.is_empty() && !y.is_empty() && x.ends_with('\n') != y.ends_with('\n') {
                    raw.push((format!("{}: the newline at the end was {}", k, if y.ends_with('\n') { "added" } else { "removed" }), PLAIN, vec![]));
                }
                let nl = |t: &str| if t.is_empty() || t.ends_with('\n') { t.to_string() } else { format!("{}\n", t) };
                let (x, y) = (nl(x), nl(y));
                // 部品の名前 (ファイルの道) に改行があっても見出しを 2 行に保つ。
                let k = shown(k).0;
                let (ha, hb) = (a.map_or("(none)".to_string(), |_| format!("{} (approved)", k)), b.map_or("(none)".to_string(), |_| format!("{} (now)", k)));
                let d = similar::TextDiff::from_lines(&x, &y);
                let u = d.unified_diff();
                let hunks: Vec<_> = u.iter_hunks().collect();
                if !hunks.is_empty() {
                    raw.push((format!("--- {}", ha), "1", vec![]));
                    raw.push((format!("+++ {}", hb), "1", vec![]));
                }
                for h in &hunks {
                    raw.push((h.header().to_string(), "36", vec![]));
                    // 行ごとに、変わった語の範囲 (行の中のバイトの位置) を持つ。色を付けるときその語だけ反転する。
                    for op in h.ops() {
                        for ch in d.iter_inline_changes(op) {
                            let (sign, kind) = match ch.tag() {
                                similar::ChangeTag::Delete => ('-', "31"),
                                similar::ChangeTag::Insert => ('+', "32"),
                                similar::ChangeTag::Equal => (' ', PLAIN),
                            };
                            let mut l = sign.to_string();
                            let mut em = vec![];
                            for (e, s) in ch.iter_strings_lossy() {
                                let s = s.strip_suffix('\n').unwrap_or(&s);
                                if e && !s.trim().is_empty() {
                                    em.push((l.len(), l.len() + s.len()));
                                }
                                l.push_str(s);
                            }
                            // 丸ごと足した・消した行は行の色だけで足りる (行の一部が変わったときだけ語を反転する)。
                            let covered: usize = em.iter().map(|(a, z)| z - a).sum();
                            if l[1..].trim().len() <= covered {
                                em.clear();
                            }
                            raw.push((l, kind, em));
                        }
                    }
                }
            }
            None
        }
        Some(None) => Some("the approved contents are not on this machine (they are kept in the ksn cache), so the whole current surface follows"),
        None => Some(first),
    };
    if note.is_some() {
        for (k, d) in now {
            let Ok(t) = std::str::from_utf8(d) else {
                raw.push((format!("=== {}: not UTF-8 text ({} bytes), so it cannot be shown", k, d.len()), "1", vec![]));
                continue;
            };
            let ls: Vec<&str> = t.strip_suffix('\n').unwrap_or(t).split('\n').collect();
            let n = if t.is_empty() { 0 } else { ls.len() };
            raw.push((format!("=== {} ({} line{})", k, n, if n == 1 { "" } else { "s" }), "1", vec![]));
            if !t.is_empty() {
                raw.extend(ls.iter().enumerate().map(|(i, l)| (format!("{:>5} | {}", i + 1, l), GUTTER, vec![])));
            }
        }
    }
    let (mut bad, mut cr) = (false, false);
    let mut out: Vec<String> = note.map(|n| format!("  ({})", n)).into_iter().collect();
    for (l, kind, em) in raw {
        // 行末の CR は改行の形 (CRLF) なので、書き換えの警告とは別に言う。
        let (l, end) = match l.strip_suffix('\r') {
            Some(x) => (x.to_string(), "\\u{000D}"),
            None => (l, ""),
        };
        cr |= !end.is_empty();
        // 変わった語の範囲で切り、切れ目ごとに `shown` を掛けてから太字の反転で囲む (範囲は similar の語の境目)。
        let mut segs: Vec<(bool, &str)> = vec![];
        let mut at = 0;
        for &(a, z) in &em {
            let (a, z) = (a.min(l.len()), z.min(l.len()));
            if a < at || a >= z || !l.is_char_boundary(a) || !l.is_char_boundary(z) {
                continue;
            }
            segs.push((false, &l[at..a]));
            segs.push((true, &l[a..z]));
            at = z;
        }
        segs.push((false, &l[at..]));
        let mut l = String::new();
        for (e, s) in segs {
            let (s, b) = shown(s);
            bad |= b;
            l.push_str(&if on && e { format!("\x1b[1;7m{}\x1b[22;27m", s) } else { s });
        }
        let l = match kind {
            // 行番号の欄 `{:>5} |` は ksn が書いた ASCII なので、最初の ` | ` で切れる。
            GUTTER => match l.find(" | ") {
                Some(at) => format!("{}{}", sgr(on, "2", &l[..at + 2]), &l[at + 2..]),
                None => l,
            },
            c => sgr(on, c, &l),
        };
        out.push(format!("    {}{}", l, end));
    }
    (out.join("\n"), bad, cr)
}

/// 依存の面の 1 つの側 (承認した中身か今の中身) から ksn が数える、その依存にできること。
/// lock の記録 (AI も書ける) からではなく、面の中身そのもの (hash を照らした保存庫の中身と今のファイル) から作る。
#[derive(Default)]
struct Caps {
    /// extern の FQN -> 正規のヘッダ (link の面)。
    externs: std::collections::BTreeMap<String, String>,
    /// `[unsafe] modules`。
    modules: Vec<String>,
    /// `[native]` の表 (無ければ空)。
    native: String,
    /// unsafe のモジュールのソースと native の C のソース・手順 (部品の鍵 -> 中身)。
    files: std::collections::BTreeMap<String, Vec<u8>>,
}

impl Caps {
    fn of(items: &[(&str, &[(String, Vec<u8>)])]) -> Caps {
        let mut c = Caps::default();
        for (item, parts) in items {
            for (k, d) in parts.iter() {
                let text = String::from_utf8_lossy(d).to_string();
                match (*item, k.as_str()) {
                    ("link", _) => {
                        c.externs.insert(k.strip_prefix("extern:").unwrap_or(k).to_string(), text);
                    }
                    ("unsafe", "kasane.toml#unsafe.modules") => c.modules = text.lines().map(String::from).collect(),
                    ("native", "kasane.toml#native") => c.native = text,
                    _ => {
                        c.files.insert(k.clone(), d.clone());
                    }
                }
            }
        }
        c
    }

    /// Kasane のソース (`.ksn`) の `unsafe` の数と、extern (`fns` の FQN) を使う回数 (呼び出しと関数の値)。字句で数えるので、文字列や
    /// コメントの中の語は数えない。字句に分けられないファイルは 3 つ目に返す (数えられないので人が読む)。
    fn count(&self, fns: &std::collections::BTreeSet<String>) -> (usize, std::collections::BTreeMap<String, usize>, Vec<String>) {
        let (mut blocks, mut calls, mut bad) = (0, std::collections::BTreeMap::new(), vec![]);
        for (k, d) in &self.files {
            if !k.ends_with(".ksn") {
                continue;
            }
            let Some(toks) = std::str::from_utf8(d).ok().and_then(|t| crate::lexer::lex(t).ok()) else {
                bad.push(k.clone());
                continue;
            };
            let mut i = 0;
            while i < toks.len() {
                let t = &toks[i];
                if t.kind == "kw" && t.text == "unsafe" {
                    blocks += 1;
                }
                if !matches!(t.kind, "ident" | "upper" | "prim") {
                    i += 1;
                    continue;
                }
                // `a.b.c` の道を集め、extern の FQN と完全に一致すれば使用に数える (呼び出しも、関数の値としての参照も)。
                // 関数は FQN で書くので、末尾だけの一致 (`self.getpid()` のようなメソッド) は数えない。
                let mut path = t.text.clone();
                let mut j = i + 1;
                while j + 1 < toks.len() && toks[j].text == "." && matches!(toks[j + 1].kind, "ident" | "upper" | "prim") {
                    path.push('.');
                    path.push_str(&toks[j + 1].text);
                    j += 2;
                }
                // `extern 名`・`fn 名` は宣言、`x.名` はメソッドやフィールドなので数えない。
                let prev = i.checked_sub(1).map(|p| &toks[p]);
                let decl = prev.is_some_and(|p| p.kind == "kw" && matches!(p.text.as_str(), "extern" | "fn"));
                let member = prev.is_some_and(|p| p.text == ".");
                if !decl && !member && fns.contains(&path) {
                    *calls.entry(path).or_insert(0) += 1;
                }
                i = j;
            }
        }
        (blocks, calls, bad)
    }
}

/// 名前の並びを短く出す (多ければ先頭だけ)。
fn name_list(v: &[String]) -> String {
    let s: Vec<String> = v.iter().take(6).map(|x| shown(x).0).collect();
    if v.len() > 6 { format!("{}, … ({} in all)", s.join(", "), v.len()) } else { s.join(", ") }
}

/// `ksn lock --diff` の依存の見出しの下に置く、できることの変化の要約 (2 字下げの行の並び)。`prev` は承認した側
/// (`None` は承認した中身がこの機械に無く比べられない)。人はこれで「新しく増えた力」があるかを先に知り、
/// 無ければ差分の中の unsafe の本体の変更だけを読めばよい。
/// `other` は面の外の門 (E9060 の全権の印・経由、E9064) の行もあるか (あれば緑の結論を出さない)。
fn capability_summary(on: bool, prev: Option<&Caps>, now: &Caps, other: bool) -> Vec<String> {
    use std::collections::BTreeSet;
    let fns: BTreeSet<String> = now.externs.keys().chain(prev.map_or(&Default::default(), |p| &p.externs).keys()).cloned().collect();
    let (nb, nc, nbad) = now.count(&fns);
    let mut out = vec![];
    let Some(prev) = prev else {
        out.push(sgr(on, "33", "  What it can do now (the approved contents are not on this machine, so ksn cannot compare them):"));
        let fx: Vec<String> = now.externs.keys().cloned().collect();
        let calls: Vec<String> = nc.iter().map(|(f, n)| format!("{} x{}", f, n)).collect();
        out.push(format!("    C functions (extern): {}", if fx.is_empty() { "none".into() } else { name_list(&fx) }));
        out.push(format!("    uses of them (calls and references): {}; `unsafe`: {}", if calls.is_empty() { "none".into() } else { name_list(&calls) }, nb));
        out.push(format!("    unsafe modules: {}; native libraries: {}", if now.modules.is_empty() { "none".into() } else { name_list(&now.modules) }, if now.native.is_empty() { "none" } else { "yes (see below)" }));
        return out;
    };
    let (pb, pc, pbad) = prev.count(&fns);
    let mut new: Vec<String> = vec![];
    out.push("  What changed in what it can do (ksn compared the approved and the current surface itself):".into());
    // C の関数 (extern)。
    let added: Vec<String> = now.externs.keys().filter(|k| !prev.externs.contains_key(*k)).cloned().collect();
    let removed: Vec<String> = prev.externs.keys().filter(|k| !now.externs.contains_key(*k)).cloned().collect();
    let changed: Vec<String> = now.externs.iter().filter(|(k, h)| prev.externs.get(*k).is_some_and(|p| p != *h)).map(|(k, _)| k.clone()).collect();
    let mut ex = vec![];
    for k in &added {
        ex.push(format!("added `{}`", shown(&now.externs[k]).0));
        new.push(format!("C function {}", shown(k).0));
    }
    for k in &changed {
        ex.push(format!("changed `{}` -> `{}`", shown(&prev.externs[k]).0, shown(&now.externs[k]).0));
        new.push(format!("changed C function {}", shown(k).0));
    }
    if !removed.is_empty() {
        ex.push(format!("removed {}", name_list(&removed)));
    }
    let keep: Vec<String> = now.externs.keys().filter(|k| prev.externs.contains_key(*k) && !changed.contains(k)).cloned().collect();
    out.push(format!(
        "    C functions (extern): {}",
        if ex.is_empty() { format!("no change ({})", if keep.is_empty() { "none".into() } else { name_list(&keep) }) } else { ex.join("; ") }
    ));
    // extern を呼ぶ回数。
    let mut cs = vec![];
    for f in &fns {
        let (a, b) = (pc.get(f).copied().unwrap_or(0), nc.get(f).copied().unwrap_or(0));
        if a != b {
            cs.push(format!("{} {} -> {}", shown(f).0, a, b));
            if a == 0 {
                new.push(format!("first use of {}", shown(f).0));
            }
        }
    }
    let same: Vec<String> = nc.iter().filter(|(f, n)| pc.get(*f) == Some(n)).map(|(f, n)| format!("{} x{}", f, n)).collect();
    out.push(format!("    uses of C functions (calls and references): {}", if cs.is_empty() { format!("no change ({})", if same.is_empty() { "none".into() } else { name_list(&same) }) } else { cs.join(", ") }));
    // unsafe のモジュールと `unsafe` の数。
    let madd: Vec<String> = now.modules.iter().filter(|m| !prev.modules.contains(m)).cloned().collect();
    let mrem: Vec<String> = prev.modules.iter().filter(|m| !now.modules.contains(m)).cloned().collect();
    for m in &madd {
        new.push(format!("unsafe module {}", shown(m).0));
    }
    let mut ms = vec![];
    if !madd.is_empty() {
        ms.push(format!("added {}", name_list(&madd)));
    }
    if !mrem.is_empty() {
        ms.push(format!("removed {}", name_list(&mrem)));
    }
    out.push(format!(
        "    unsafe modules: {}; `unsafe` in their code: {}",
        if ms.is_empty() { format!("no change ({})", if now.modules.is_empty() { "none".into() } else { name_list(&now.modules) }) } else { ms.join("; ") },
        if pb == nb { format!("{} (no change)", nb) } else { format!("{} -> {}", pb, nb) }
    ));
    if nb > pb {
        new.push(format!("more `unsafe` ({} -> {})", pb, nb));
    }
    // native。
    let nfiles = |c: &Caps| -> Vec<String> { c.files.keys().filter(|k| !k.ends_with(".ksn")).cloned().collect() };
    let (pn, nn) = (nfiles(prev), nfiles(now));
    if prev.native != now.native || pn != nn || nn.iter().any(|k| prev.files.get(k) != now.files.get(k)) {
        let mut ns = vec![];
        if prev.native != now.native {
            ns.push("the [native] table changed".to_string());
        }
        let fadd: Vec<String> = nn.iter().filter(|k| !pn.contains(k)).cloned().collect();
        let fch: Vec<String> = nn.iter().filter(|k| pn.contains(k) && prev.files.get(*k) != now.files.get(*k)).cloned().collect();
        if !fadd.is_empty() {
            ns.push(format!("added {}", name_list(&fadd)));
        }
        if !fch.is_empty() {
            ns.push(format!("changed {}", name_list(&fch)));
        }
        let frem: Vec<String> = pn.iter().filter(|k| !nn.contains(k)).cloned().collect();
        if !frem.is_empty() {
            ns.push(format!("removed {}", name_list(&frem)));
        }
        if prev.native != now.native || !fadd.is_empty() || !fch.is_empty() {
            new.push("native code (C runs with the program's rights)".into());
        }
        out.push(format!("    native libraries and C sources: {}", ns.join("; ")));
    } else {
        out.push(format!("    native libraries and C sources: {}", if now.native.is_empty() { "none" } else { "no change" }));
    }
    // 変わった Kasane のソース (行の増減)。
    let mut fs_ = vec![];
    for (k, d) in &now.files {
        if !k.ends_with(".ksn") || prev.files.get(k) == Some(d) {
            continue;
        }
        let a = prev.files.get(k).map(|x| String::from_utf8_lossy(x).to_string()).unwrap_or_default();
        let b = String::from_utf8_lossy(d).to_string();
        let diff = similar::TextDiff::from_lines(&a, &b);
        let (mut plus, mut minus) = (0, 0);
        for ch in diff.iter_all_changes() {
            match ch.tag() {
                similar::ChangeTag::Insert => plus += 1,
                similar::ChangeTag::Delete => minus += 1,
                similar::ChangeTag::Equal => {}
            }
        }
        fs_.push(format!("{} (+{} -{}){}", shown(k).0, plus, minus, if prev.files.contains_key(k) { "" } else { " new" }));
    }
    for (k, d) in &prev.files {
        if k.ends_with(".ksn") && !now.files.contains_key(k) {
            fs_.push(format!("{} (-{}) removed", shown(k).0, String::from_utf8_lossy(d).lines().count()));
        }
    }
    if !fs_.is_empty() {
        out.push(format!("    changed unsafe code: {}", fs_.join(", ")));
    }
    let bad: Vec<String> = nbad.into_iter().chain(pbad).collect::<BTreeSet<_>>().into_iter().collect();
    if !bad.is_empty() {
        out.push(sgr(on, "33", &format!("    could not read as Kasane source, so not counted: {}", name_list(&bad))));
    }
    // 緑の「変化なし」は面がまったく同じときだけ (消しただけの変更も、残った部品の意味を変えうるので差分を読ませる)。
    let same_surface = prev.externs == now.externs && prev.modules == now.modules && prev.native == now.native && prev.files == now.files;
    out.push(if !new.is_empty() {
        sgr(on, "1;31", &format!("  => NEW: {}", new.join(", ")))
    } else if !same_surface || !bad.is_empty() {
        sgr(on, "33", "  => no new C function, library, unsafe module or `unsafe`; read the changes in the diff below")
    } else if other {
        sgr(on, "33", "  => no change in its own surface; read the [E9060] and [E9064] lines below")
    } else {
        sgr(on, "32", "  => no change in what it can do")
    });
    out
}

/// 表示の hash を短くする (先頭 12 桁。トークンと `[trusted]` は全文を使う)。
fn short_hash(h: &str) -> String {
    match h.strip_prefix("sha256:") {
        Some(x) if x.len() > 12 => format!("sha256:{}…", &x[..12]),
        _ => h.to_string(),
    }
}

/// パッケージのソースが置ける名前の規則 (S2/S3・R1): 定義の FQN もモジュールも、先頭が `core` / `alloc` / `std`
/// (処理系の標準ライブラリだけのもの) と `ksn` (処理系が生成する補助の鍵) であってはならない。違えば E1001。
/// `impl` / `import` / `test` / `link` の名前は FQN の置き場ではないので、モジュールの先頭だけを見る。
fn package_name_rule(p: &Package, rep: &mut Report) {
    for s in &p.sources {
        for d in &s.defs {
            let named = !matches!(d.kw.as_str(), "impl" | "import" | "test" | "link");
            let top = if named { d.name.split('.').next().unwrap_or("") } else { "" };
            let mtop = d.module.split('.').next().unwrap_or("");
            if matches!(top, "core" | "alloc" | "std" | "ksn") || matches!(mtop, "core" | "alloc" | "std" | "ksn") {
                rep.add(
                    "E1001",
                    &format!("`{}` (module `{}`) is under `core` / `alloc` / `std` / `ksn`, which belong to the standard library and the compiler: a package cannot define names there", d.name, d.module),
                    Some(&rel(&s.path)),
                    d.line,
                    1,
                    true,
                );
            }
        }
    }
}

/// 利用者の `const` / `static` の初期化式を評価し、評価中の panic (ゼロ除算・溢れ・範囲外・`panic` など) を
/// E4024 にする (仕様 4.1)。評価できないもの (panic 以外の中断) は黙る。
/// 評価ステップの上限 (仕様 4.1 の処理系定義の値): 1 つの初期化式あたり 1,000 万の式。超えたら E4024 (無限ループする `const fn` など)。
const CONST_STEP_LIMIT: u64 = 10_000_000;
fn eval_const_inits(prog: Program, user: &[usize]) -> (Program, Vec<crate::check::Diag>) {
    let idx: Vec<usize> = user
        .iter()
        .copied()
        .filter(|&i| matches!(prog.defs[i].kw.as_str(), "const" | "static") && prog.defs[i].init.is_some())
        .collect();
    if idx.is_empty() {
        return (prog, vec![]);
    }
    let rc = Rc::new(prog);
    let (mut out, skip) = const_init_cycles(&rc, &idx);
    // 木走査が値を出した初期化式 (段 3 の照合で kir_exec の評価と照らす。const_xcheck.rs)。
    let mut vals: Vec<(usize, crate::value::Val)> = vec![];
    {
        let mut it = crate::interp::Interp::new(rc.clone());
        it.step_limit = Some(CONST_STEP_LIMIT);
        for &i in idx.iter().filter(|i| !skip.contains(i)) {
            // 上限は初期化式ごとに数える (1 つの式が他の式の予算を使い切らないように)。
            it.steps = 0;
            match it.const_value(i) {
                Err(crate::value::Ctl::Panic(m)) => {
                    let d = &rc.defs[i];
                    let msg = if m == crate::interp::STEP_LIMIT_MSG {
                        format!("evaluating the initializer of `{}` did not finish: it exceeded {} evaluation steps, the limit of constant evaluation (4.1)", d.name, CONST_STEP_LIMIT)
                    } else if m == crate::interp::CONST_CYCLE_MSG {
                        format!("the initializer of `{}` is cyclic: it depends on itself through a function call (4.1: a `const` / `static` cannot depend on itself)", d.name)
                    } else if m == crate::interp::CONST_DEPTH_MSG {
                        format!("evaluating the initializer of `{}` nests the constants too deeply (4.1)", d.name)
                    } else {
                        format!("evaluating the initializer of `{}` panics: {} (4.1: a panic during const evaluation is a compile error)", d.name, m)
                    };
                    out.push(crate::check::Diag {
                        file: d.file.clone(),
                        code: "E4024".into(),
                        fqn: d.name.clone(),
                        line: d.line,
                        col: 0,
                        msg,
                    });
                }
                Err(crate::value::Ctl::Exit(c)) => {
                    // `stack overflow` など、評価が中断された (panic 以外の Exit)。初期化式が
                    // 正しく評価できなかったので E4024 を出し、rc=0 で通さない (P3)。
                    let d = &rc.defs[i];
                    out.push(crate::check::Diag {
                        file: d.file.clone(),
                        code: "E4024".into(),
                        fqn: d.name.clone(),
                        line: d.line,
                        col: 0,
                        msg: format!("evaluating the initializer of `{}` did not finish: the constant evaluation was interrupted (exit {}) (4.1)", d.name, c),
                    });
                }
                Err(_) => {
                    // `break` / `continue` / `return` など、初期化式の中で評価が完了しなかった中断。
                    let d = &rc.defs[i];
                    out.push(crate::check::Diag {
                        file: d.file.clone(),
                        code: "E4024".into(),
                        fqn: d.name.clone(),
                        line: d.line,
                        col: 0,
                        msg: format!("evaluating the initializer of `{}` did not finish (4.1)", d.name),
                    });
                }
                Ok(v) => vals.push((i, v)),
            }
        }
    }
    // 照合は木走査の評価がどれも panic しなかったときだけ (E4024 があれば止まるので照らす意味が無い)。
    if out.is_empty() {
        // 隠しの KSN_CONST_KIR_STEP_LIMIT は KIR 側の手数の上限だけを下げる (試験用。木走査の E4024 が先に止めない形で信頼のビルドの E9070 を確かめる)。
        let kir_limit = std::env::var("KSN_CONST_KIR_STEP_LIMIT").ok().and_then(|v| v.parse::<u64>().ok()).map_or(CONST_STEP_LIMIT, |v| v.min(CONST_STEP_LIMIT));
        out.extend(crate::const_xcheck::check(&rc, user, &vals, kir_limit));
    }
    drop(vals);
    match Rc::try_unwrap(rc) {
        Ok(p) => (p, out),
        Err(_) => unreachable!("the interpreter is dropped before the program is taken back"),
    }
}

/// 意味の基準 V5 (E4026): `const` / `static` の初期化式は、状態を持つ `static` (型が内部可変、`types::interior_mut`) を読み書きしない。
/// 初期化式から届きうる定義を保守側に辿り (評価しない枝も見る。検査時の評価は通った枝しか見ず、木走査とネイティブで値が違う式
/// (`size_of` など) で枝が分かれうるため)、どこかで状態を持つ `static` に言及していれば拒む。辺は、名前 (関数・関数値・他の
/// `const` / `static`)、メソッド呼び出し (利用者の定義は型検査が解決した先 `call_res`。解決の無い標準ライブラリの本体は同じ名前の
/// トレイトの実装、依存パッケージの本体は同じ名前のメソッドすべて)、暗の呼び出し (`for` の `next`・演算子のトレイトの実装・
/// 型を名指しで作る値の `Drop`)。依存パッケージの初期化式も見る。初期化式の値として番地を置くだけ (`&t.S` が初期化式の根から
/// 配列・タプル・構造体の構築だけを通る位置にある) は読み書きしないので触れたことにしない。同じ位置の関数値は呼ばない。
fn stateful_inits(prog: &Program, call_res: &HashMap<(usize, u32), Option<Vec<usize>>>) -> Vec<crate::check::Diag> {
    use crate::check::{children, nf, nname, st, strs};
    use crate::program::Target;
    struct Cx<'a> {
        p: &'a Program,
        call_res: &'a HashMap<(usize, u32), Option<Vec<usize>>>,
        stateful: HashMap<usize, String>,
        /// 型の FQN -> 利用者の `Drop` の実装。
        drops: HashMap<String, usize>,
    }
    impl Cx<'_> {
        /// 名前 `name` のメソッドの候補。`trait_only` ならトレイトの実装 (`impls`) だけ。
        fn by_name(&self, name: &str, trait_only: bool, calls: &mut Vec<usize>) {
            let c = self.p.method_idx.get(name).into_iter().flatten();
            calls.extend(c.filter(|&&j| !trait_only || self.p.defs[j].has_impls));
        }
        fn ty_drop(&self, ty: &str, calls: &mut Vec<usize>) {
            calls.extend(self.drops.get(ty));
        }
        /// 定義 `di` の式 `v` が直接触れる状態の static (`hits`) と、届きうる定義 (`calls`)。
        /// `ctx`: 0 = ふつう、1 = 初期化式の根から構築だけを通る値の位置、2 = その位置の `&` の直下。
        /// `kind`: 0 = 利用者 (メソッドは `call_res`)、1 = 依存、2 = 標準ライブラリ。
        fn scan(&self, di: usize, kind: u8, v: &crate::parser::V, ctx: u8, hits: &mut Vec<usize>, calls: &mut Vec<usize>) {
            let p = self.p;
            let file = &p.defs[di].file;
            match nname(v) {
                "Path" => {
                    if let Some(r) = p.resolve(&strs(&nf(v)[0]), file) {
                        match r.target {
                            Target::Const(j) if self.stateful.contains_key(&j) => {
                                if ctx != 2 {
                                    hits.push(j);
                                }
                            }
                            Target::Const(j) => calls.push(j),
                            Target::Fn(j) | Target::Sig(j) if ctx == 0 || !r.rest.is_empty() => {
                                calls.push(j);
                                // 本体の無い宣言 (トレイトのメソッド) は、同じ名前のトレイトの実装を候補にする。
                                if p.defs[j].body.is_none() {
                                    self.by_name(p.defs[j].name.rsplit('.').next().unwrap_or(""), true, calls);
                                }
                                // 関数が返す値の型の Drop (`t.mk()` が Drop の値を返す)。
                                self.ty_drop(&st(&p.defs[j].ret), calls);
                            }
                            Target::Variant(en, _) => self.ty_drop(&en, calls),
                            _ => {}
                        }
                    }
                    return;
                }
                "MCall" => {
                    let name = st(&nf(v)[1]);
                    match self.call_res.get(&(di, crate::parser::nid(v))) {
                        Some(Some(cs)) if kind == 0 && !cs.is_empty() => {
                            for &j in cs {
                                calls.push(j);
                                if p.defs[j].body.is_none() {
                                    self.by_name(&name, true, calls);
                                }
                            }
                        }
                        _ => self.by_name(&name, kind == 2, calls),
                    }
                }
                "StructLit" => self.ty_drop(&st(&nf(v)[0]), calls),
                "For" => {
                    self.by_name("next", true, calls);
                    self.by_name("into_iter", true, calls);
                }
                "Bin" | "Unary" => {
                    let names: &[&str] = match st(&nf(v)[0]).as_str() {
                        "==" | "!=" => &["eq", "ne"],
                        "<" | "<=" | ">" | ">=" => &["partial_cmp", "cmp", "lt", "le", "gt", "ge"],
                        "+" => &["add"],
                        "-" => &["sub", "neg"],
                        "*" => &["mul", "deref"],
                        "/" => &["div"],
                        "%" => &["rem"],
                        "!" => &["not"],
                        _ => &[],
                    };
                    for n in names {
                        self.by_name(n, true, calls);
                    }
                }
                "Index" => {
                    self.by_name("index", true, calls);
                    self.by_name("index_mut", true, calls);
                }
                _ => {}
            }
            let sub = match nname(v) {
                "ArrayE" | "TupleE" | "StructLit" if ctx >= 1 => 1,
                "Unary" if ctx >= 1 && st(&nf(v)[0]) == "&" => 2,
                _ => 0,
            };
            for c in children(v) {
                self.scan(di, kind, c, sub, hits, calls);
            }
        }
    }
    let top = |d: &Def| d.module.split('.').next().unwrap_or("").to_string();
    let is_std = |d: &Def| matches!(top(d).as_str(), "core" | "alloc" | "std");
    let stateful: HashMap<usize, String> = prog
        .defs
        .iter()
        .enumerate()
        .filter(|(_, d)| d.kw == "static" && !is_std(d))
        .filter_map(|(i, d)| crate::types::interior_mut(prog, &crate::types::from_v(&d.ret, &d.gnames()), &mut Vec::new()).map(|m| (i, m)))
        .collect();
    if stateful.is_empty() {
        return vec![];
    }
    let drops: HashMap<String, usize> = prog
        .defs
        .iter()
        .enumerate()
        .filter(|(_, d)| d.has_impls && d.impls_trait.ends_with("Drop") && d.name.ends_with(".drop") && !is_std(d))
        .map(|(i, d)| (d.name.trim_end_matches(".drop").to_string(), i))
        .collect();
    let cx = Cx { p: prog, call_res, stateful, drops };
    // 利用者の定義は `call_res` の鍵 (定義の添字) を持つ。依存か利用者かはモジュールの先頭 (パッケージの名前) で分ける。
    let user_top: std::collections::HashSet<String> = call_res.keys().map(|(d, _)| top(&prog.defs[*d])).collect();
    let kind = |d: &Def| if is_std(d) { 2 } else if user_top.contains(&top(d)) { 0 } else { 1 };
    // 定義ごとの辺と、状態に触れる定義 (触れる static, 次に辿る定義) を、呼ぶ側へ広げる。
    let mut callers: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut touch: HashMap<usize, (usize, Option<usize>)> = HashMap::new();
    let mut queue = vec![];
    for (i, d) in prog.defs.iter().enumerate() {
        let Some(body) = d.body.as_ref().or(d.init.as_ref()) else { continue };
        let (mut hits, mut calls) = (vec![], vec![]);
        cx.scan(i, kind(d), body, 0, &mut hits, &mut calls);
        for c in calls {
            callers.entry(c).or_default().push(i);
        }
        if let Some(&s) = hits.first() {
            touch.insert(i, (s, None));
            queue.push(i);
        }
    }
    while let Some(u) = queue.pop() {
        let s = touch[&u].0;
        for &c in callers.get(&u).into_iter().flatten() {
            if !touch.contains_key(&c) {
                touch.insert(c, (s, Some(u)));
                queue.push(c);
            }
        }
    }
    let mut out = vec![];
    for (i, d) in prog.defs.iter().enumerate().filter(|(_, d)| matches!(d.kw.as_str(), "const" | "static") && !is_std(d)) {
        let Some(init) = d.init.as_ref() else { continue };
        let (mut hits, mut calls) = (vec![], vec![]);
        cx.scan(i, kind(d), init, 1, &mut hits, &mut calls);
        let found = hits.first().map(|&s| (s, None)).or_else(|| calls.iter().find_map(|c| touch.get(c).map(|&(s, _)| (s, Some(*c)))));
        let Some((s, via)) = found else { continue };
        let sd = &prog.defs[s];
        let path = match via {
            None => String::new(),
            Some(mut c) => {
                let mut names = vec![prog.defs[c].name.clone()];
                while let Some(&(_, Some(n))) = touch.get(&c) {
                    names.push(prog.defs[n].name.clone());
                    c = n;
                }
                format!(" through `{}`", names.join("` -> `"))
            }
        };
        out.push(crate::check::Diag {
            file: d.file.clone(),
            code: "E4026".into(),
            fqn: d.name.clone(),
            line: d.line,
            col: 0,
            msg: format!(
                "the initializer of `{}` may read or write the stateful static `{}` (its type contains `{}`){}: initializers must be pure (4.1), because the value would depend on when and how often the initializer runs; compute the value without `{}`, or read it at run time in a function",
                d.name, sd.name, cx.stateful[&s], path, sd.name
            ),
        });
    }
    out
}

/// `const` / `static` の初期化式が直接参照する `const` / `static` の辺から循環を探す (4.1)。
/// 循環に入る定義ごとに E4024 を返し (`A -> B -> A` と示す)、循環に入るか循環へ届く定義の番号を返す (評価しない)。
/// 関数越しの循環は評価の入れ子の検査 (interp.rs `const_value`) が見つける。
fn const_init_cycles(prog: &Program, idx: &[usize]) -> (Vec<crate::check::Diag>, std::collections::HashSet<usize>) {
    use crate::check::{nf, nname, strs, walk};
    use crate::program::Target;
    let is_init: std::collections::HashSet<usize> = idx.iter().copied().collect();
    let mut edges: HashMap<usize, Vec<usize>> = HashMap::new();
    for &i in idx {
        let d = &prog.defs[i];
        let mut nodes = vec![];
        walk(d.init.as_ref().unwrap(), &mut nodes);
        let mut out: Vec<usize> = vec![];
        for n in nodes {
            if nname(n) != "Path" {
                continue;
            }
            let segs = strs(&nf(n)[0]);
            if let Some(r) = prog.resolve(&segs, &d.file) {
                if let Target::Const(j) = r.target {
                    if is_init.contains(&j) && !out.contains(&j) {
                        out.push(j);
                    }
                }
            }
        }
        edges.insert(i, out);
    }
    // i から i へ戻る最短の道 (i ... u の並び。u から i へ戻る辺がある)。
    let cycle_through = |i: usize| -> Option<Vec<usize>> {
        let mut parent: HashMap<usize, usize> = HashMap::new();
        let mut seen = std::collections::HashSet::from([i]);
        let mut q = std::collections::VecDeque::from([i]);
        while let Some(u) = q.pop_front() {
            for &v in &edges[&u] {
                if v == i {
                    let mut chain = vec![u];
                    let mut x = u;
                    while x != i {
                        x = parent[&x];
                        chain.push(x);
                    }
                    chain.reverse();
                    return Some(chain);
                }
                if seen.insert(v) {
                    parent.insert(v, u);
                    q.push_back(v);
                }
            }
        }
        None
    };
    let mut diags = vec![];
    let mut cyclic: std::collections::HashSet<usize> = Default::default();
    for &i in idx {
        let Some(chain) = cycle_through(i) else { continue };
        if chain.iter().any(|j| cyclic.contains(j)) {
            continue; // 同じ循環は最初の 1 件で報告する
        }
        let names: Vec<String> = chain.iter().map(|&j| prog.defs[j].name.clone()).collect();
        let d = &prog.defs[i];
        diags.push(crate::check::Diag {
            file: d.file.clone(),
            code: "E4024".into(),
            fqn: d.name.clone(),
            line: d.line,
            col: 0,
            msg: format!(
                "the initializer of `{}` is cyclic: {} -> {} (4.1: a `const` / `static` cannot depend on itself)",
                d.name,
                names.join(" -> "),
                names[0]
            ),
        });
        cyclic.extend(chain);
    }
    // 循環に入る定義と、循環へ届く定義は評価しない (評価すると循環の先で止まる)。
    let mut skip = std::collections::HashSet::new();
    for &i in idx {
        let mut seen = std::collections::HashSet::from([i]);
        let mut q = vec![i];
        while let Some(u) = q.pop() {
            if cyclic.contains(&u) {
                skip.insert(i);
                break;
            }
            for &v in &edges[&u] {
                if seen.insert(v) {
                    q.push(v);
                }
            }
        }
    }
    (diags, skip)
}

// ------------------------------------------------------------ コマンド
fn cmd_new(args: &[String]) -> i32 {
    if let Some(msg) = unknown_flag(args, &[], false) {
        eprintln!("{}", msg);
        return 2;
    }
    let Some(name) = args.first().map(|s| s.as_str()) else {
        eprintln!("usage: ksn new <name>");
        return 2;
    };
    if !is_pkg_name(name) || RESERVED_NAMES.contains(&name) {
        eprintln!("ksn: invalid package name {}", py_repr(name));
        return 1;
    }
    if Path::new(name).exists() {
        eprintln!("ksn: {} already exists", name);
        return 1;
    }
    fs::create_dir_all(Path::new(name).join("src")).unwrap();
    fs::write(
        Path::new(name).join("kasane.toml"),
        format!("[package]\nname = \"{0}\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"{0}.main\"\n\n[dependencies]\n", name),
    )
    .unwrap();
    fs::write(Path::new(name).join("kasane.lock"), format!("version = {}\n", crate::project::LOCK_VERSION)).unwrap();
    fs::write(
        Path::new(name).join("src").join(format!("{}.ksn", name)),
        format!(
            "fn {0}.main() -> Result<(), std.io.Error> uses [io.console.out] panics never\n    std.io.print_line(\"Hello, Kasane!\")\nend {0}.main\n",
            name
        ),
    )
    .unwrap();
    0
}

fn is_pkg_name(s: &str) -> bool {
    let mut cs = s.chars();
    matches!(cs.next(), Some(c) if c.is_ascii_lowercase()) && cs.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// `ksn lsp` 用の検査結果。`check --json` と同じ診断 (修正案つき・並べ替え済み)。
pub struct Analysis {
    pub items: Vec<Item>,
    /// 読み込みに成功したとき: 読み込んだパッケージ一式と、構文エラーが無ければ検査済みの Program。
    pub loaded: Option<(Loaded, Option<Program>)>,
}

/// パッケージ `root` を検査して診断を返す (出力はしない。ソースは `overlay_set` の上書きを優先して読む)。
pub fn analyze(root: &Path) -> Analysis {
    analyze_inc(root, None)
}

/// 前回の検査 (読み込んだ `Loaded` と診断) を渡すと、変わったソースとその依存元だけを検査し直す。
/// 結果は `analyze` (全体検査) と一致する。一致を保証できない形 (`plan_slice` が `None`) は全体を検査する。
pub fn analyze_inc(root: &Path, prev: Option<(&Loaded, &[Item])>) -> Analysis {
    let l = load_all(root);
    match (prev, l) {
        (Some((pl, pitems)), Ok(l)) => match plan_slice(&l, pl) {
            Some(plan) => {
                crate::vm::tick("plan");
                if std::env::var_os("KSN_TIMING").is_some() {
                    eprintln!("[timing] incremental: redo {} / keep {} / of {}", plan.redo.len(), plan.keep.len(), l.pkg.sources.len());
                }
                analyze_slice(l, plan, pitems)
            }
            None => {
                if std::env::var_os("KSN_TIMING").is_some() {
                    eprintln!("[timing] incremental: full");
                }
                analyze_loaded(root, Ok(l))
            }
        },
        (_, l) => analyze_loaded(root, l),
    }
}

fn analyze_loaded(_root: &Path, l: Result<Loaded, ProjectError>) -> Analysis {
    let mut rep = Report::new(false);
    let loaded = match l.and_then(|l| full_check_loaded(l, &mut rep, false, false)) {
        Ok((l, p, _)) => Some((l, p)),
        Err(e) => {
            rep.add(&e.code, &e.msg, None, 1, 1, true);
            None
        }
    };
    attach_fixes(&mut rep.items);
    rep.finish();
    Analysis { items: rep.items, loaded }
}

/// 増分検査の計画: 検査し直すソース (添字) と、検査に載せるソース (それらと、参照先の閉包)。
struct SlicePlan {
    redo: Vec<usize>,
    keep: Vec<usize>,
}

/// ソースが参照するモジュール (自分以外)。ドットでつないだ識別子の接頭辞が、パッケージのモジュール名に当たるもの。
/// `import` に限らず、FQN での参照 (import 無しでも検査は通る) と、コメント・文字列中の一致も含む (過大に数える側に倒す)。
fn referenced_modules(text: &str, mods: &HashMap<&str, usize>, me: usize) -> Vec<usize> {
    let mut out: Vec<usize> = vec![];
    let b = text.as_bytes();
    let is_id = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80;
    let mut i = 0;
    while i < b.len() {
        if !is_id(b[i]) || (i > 0 && (is_id(b[i - 1]) || b[i - 1] == b'.')) {
            i += 1;
            continue;
        }
        // 1 つのドット連鎖 `a.b.c` を読み、各接頭辞を引く。
        let start = i;
        let mut j = i;
        let mut best: Option<usize> = None;
        loop {
            while j < b.len() && is_id(b[j]) {
                j += 1;
            }
            // 最長一致だけ数える (`syn.m5.f0` は `syn` ではなく `syn.m5` への参照)。
            if let Some(&m) = mods.get(&text[start..j]) {
                best = Some(m);
            }
            if j + 1 < b.len() && b[j] == b'.' && is_id(b[j + 1]) {
                j += 1;
            } else {
                break;
            }
        }
        if let Some(m) = best {
            if m != me && !out.contains(&m) {
                out.push(m);
            }
        }
        i = j.max(i + 1);
    }
    out
}

fn def_names(s: &Source) -> Vec<&str> {
    let mut v: Vec<&str> = s.defs.iter().filter(|d| d.kw != "import").map(|d| d.name.as_str()).collect();
    v.sort_unstable();
    v
}

fn no(i: u32) -> Option<SlicePlan> {
    if std::env::var_os("KSN_TIMING").is_some() {
        eprintln!("[timing] plan_slice: 全体検査へ (理由 {})", i);
    }
    None
}

fn plan_slice(l: &Loaded, pl: &Loaded) -> Option<SlicePlan> {
    let (a, b) = (&l.pkg.sources, &pl.pkg.sources);
    if a.len() != b.len() || l.pkg.manifest != pl.pkg.manifest || l.deps.len() != pl.deps.len() {
        return no(1);
    }
    for (x, y) in l.deps.iter().zip(&pl.deps) {
        if x.name != y.name || x.sources.len() != y.sources.len() || x.sources.iter().zip(&y.sources).any(|(p, q)| p.path != q.path || p.text != q.text) {
            return no(2);
        }
    }
    // 構文エラーがあると Program が作れない。診断も古くなりうるので全体へ。
    if a.iter().chain(b.iter()).any(|s| s.error.is_some()) {
        return no(3);
    }
    let mut changed: Vec<usize> = vec![];
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        if x.path != y.path || x.module != y.module || x.is_test != y.is_test {
            return no(4);
        }
        if x.text != y.text {
            // 統合テスト・トレイト・impl はプロジェクト全体に効く。定義名の増減は重複 (E1103) などを変える。
            let global = |s: &Source| s.is_test || s.defs.iter().any(|d| matches!(d.kw.as_str(), "impl" | "trait"));
            if global(x) || global(y) || def_names(x) != def_names(y) {
                return no(5);
            }
            changed.push(i);
        }
    }
    let mut mods: HashMap<&str, usize> = HashMap::new();
    for (i, s) in a.iter().enumerate() {
        if mods.insert(s.module.as_str(), i).is_some() {
            return no(6);
        }
    }
    let refs: Vec<Vec<usize>> = a.iter().enumerate().map(|(i, s)| referenced_modules(&s.text, &mods, i)).collect();
    // 依存元 (参照している側) の推移閉包。
    let mut redo: Vec<bool> = vec![false; a.len()];
    for &c in &changed {
        redo[c] = true;
    }
    loop {
        let mut grew = false;
        for i in 0..a.len() {
            if !redo[i] && refs[i].iter().any(|&r| redo[r]) {
                redo[i] = true;
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    // 検査に載せるもの: 検査し直すもの、その参照先の閉包、トレイト・impl を持つモジュール (名前で参照されずに効く)。
    let mut keep: Vec<bool> = redo.clone();
    let mut stack: Vec<usize> = (0..a.len()).filter(|&i| redo[i] || a[i].defs.iter().any(|d| matches!(d.kw.as_str(), "impl" | "trait"))).collect();
    for &i in &stack {
        keep[i] = true;
    }
    while let Some(i) = stack.pop() {
        for &r in &refs[i] {
            if !keep[r] {
                keep[r] = true;
                stack.push(r);
            }
        }
    }
    if keep.iter().all(|&k| k) {
        return no(99); // 全部載せるなら全体検査と同じ
    }
    Some(SlicePlan { redo: (0..a.len()).filter(|&i| redo[i]).collect(), keep: (0..a.len()).filter(|&i| keep[i]).collect() })
}

fn analyze_slice(mut l: Loaded, plan: SlicePlan, prev_items: &[Item]) -> Analysis {
    let n = l.pkg.sources.len();
    let all_rel: Vec<String> = l.pkg.sources.iter().map(|s| rel(&s.path)).collect();
    let redo_rel: std::collections::HashSet<&str> = plan.redo.iter().map(|&i| all_rel[i].as_str()).collect();
    // 載せるソースだけを移した `Loaded` を作って検査する。終わったら元の位置へ戻す。
    let mut slots: Vec<Option<Source>> = std::mem::take(&mut l.pkg.sources).into_iter().map(Some).collect();
    let slice_sources: Vec<Source> = plan.keep.iter().map(|&i| slots[i].take().unwrap()).collect();
    let slice = Loaded {
        pkg: Package { name: l.pkg.name.clone(), root: l.pkg.root.clone(), manifest: l.pkg.manifest.clone(), sources: slice_sources, source: l.pkg.source.clone(), repository: l.pkg.repository.clone() },
        deps: std::mem::take(&mut l.deps),
        std: std::mem::take(&mut l.std),
    };
    let mut rep = Report::new(false);
    let res = full_check_loaded(slice, &mut rep, false, true);
    let back = match res {
        Ok((sl, _, _)) => Some(sl),
        Err(_) => None,
    };
    let Some(sl) = back else {
        // ここには来ないはず (読み込みは済んでいる)。来たら全体検査へ。
        return analyze_loaded(&l.pkg.root.clone(), load_all(&l.pkg.root));
    };
    let Loaded { pkg, deps, .. } = sl;
    for (src, &i) in pkg.sources.into_iter().zip(&plan.keep) {
        slots[i] = Some(src);
    }
    l.pkg.sources = slots.into_iter().map(|s| s.unwrap()).collect();
    debug_assert_eq!(l.pkg.sources.len(), n);
    l.deps = deps;
    l.std = load_stdlib();
    // 診断: 検査し直したファイルは新しい結果、ほかのソースファイルは前回のもの、ソースでないファイル (kasane.lock ほか) は前回のもの。
    let mut items: Vec<Item> = prev_items
        .iter()
        .filter(|it| match it.file.as_deref() {
            Some(f) => !redo_rel.contains(f) && !f.ends_with("kasane.lock"),
            None => true,
        })
        .cloned()
        .collect();
    let mut fresh: Vec<Item> = rep.items.into_iter().filter(|it| it.file.as_deref().map_or(false, |f| redo_rel.contains(f))).collect();
    let mut lock = Report::new(false);
    check_lock(&l.pkg, &l.deps, &mut lock);
    fresh.extend(lock.items);
    attach_fixes(&mut fresh);
    let mut rep = Report::new(false);
    rep.items = items.drain(..).chain(fresh).collect();
    rep.finish();
    Analysis { items: rep.items, loaded: Some((l, None)) }
}

/// 隠しの切り替え `KSN_BORROWCK=kir` / `ksn check --borrowck=kir`: AST の借用検査の E3010 を、KIR の上の検査の結果に置き換える
/// (設計_KIR.md 24 章)。KIR に下ろせないときは AST の結果を残し、stderr に `kir-borrowck: unknown` を出す。
///
/// `only` (`KSN_BORROWCK=kir-only`、計測用): AST の借用・線形の診断 (E3010 / E3030 / E3002 / E3003) を外し、
/// KIR の結果だけを残す。KIR に下ろせないときは何も出さない (AST に戻さない)。既定の検査は変わらない。
/// 作った下ろし (`lo`) を返す (段 1b の D3-1 の `lowering_diags` が同じ下ろしを使い、2 回下ろさないため)。
fn kir_borrowck_union(rep: &mut Report, prog: Option<&Program>, user: &[usize]) -> Option<crate::kir_lower::Lowered> {
    // 既定: AST の結果は残し、KIR の診断を足す (どちらかが拒めば拒む)。下ろせないときは AST の結果だけ。
    // すでに致命の診断があるなら足すものはない (誤りのあるプログラムは KIR に下ろす前提を満たさず、下ろす側が落ちることもある)。
    // E0020 (書き方が `ksn fmt` の出力と違う) は意味に関わらないので、これだけなら KIR の検査も省かない (E0020 の道でも検査を落とさない)。
    if rep.items.iter().any(|i| i.fatal && i.code != "E0020") {
        return None;
    }
    let p = prog?;
    crate::vm::tick("bc_pre");
    let lo = crate::kir_lower::lower_user_lazy(p, user);
    crate::vm::tick("lower_user");
    if let crate::kir_borrowck::Outcome::Checked(ds) = crate::kir_borrowck::check(p, user, &lo, false) {
        for d in &ds {
            let line = d.line.max(1);
            if rep.items.iter().any(|i| i.code == d.code && i.file.as_deref() == Some(d.file.as_str()) && i.line == line) {
                continue;
            }
            rep.add(d.code, &format!("[kir] {}", d.msg), Some(&d.file), line, 1, true);
        }
    }
    Some(lo)
}

fn kir_borrowck_hidden(rep: &mut Report, prog: Option<&Program>, user: &[usize], own: bool, only: bool) {
    // 環境変数・旗は検査を弱めない: どの切り替えでも AST の診断は捨てず、KIR の診断は足すだけ (上位集合)。
    let _ = only;
    let Some(p) = prog else {
        eprintln!("kir-borrowck: unknown (no program)");
        return;
    };
    let lo = crate::kir_lower::lower_user(p, user);
    match crate::kir_borrowck::check(p, user, &lo, own) {
        crate::kir_borrowck::Outcome::Unknown(why) => eprintln!("kir-borrowck: unknown ({})", why),
        crate::kir_borrowck::Outcome::Checked(ds) => {
            let codes: Vec<&str> = ds.iter().map(|d| d.code).collect();
            for d in &ds {
                let line = d.line.max(1);
                if rep.items.iter().any(|i| i.code == d.code && i.file.as_deref() == Some(d.file.as_str()) && i.line == line) {
                    continue;
                }
                rep.add(d.code, &format!("[kir] {}", d.msg), Some(&d.file), line, 1, true);
            }
            eprintln!("kir-borrowck: checked {}", codes.join(","));
        }
    }
}

/// 段 1b の D3-1: 既定の check で下ろせない形を出す (`--native` は同じ動きの別名)。fix・正規形の分類 (d3-unsupported.md) は
/// 致命の E9041 (書き換え先つき。`allow` (`--allow-unlowerable`) なら W9040 に下げる)、下ろしの分類と表に無い理由は W9040。
/// 下ろしは借用検査の `lo` を使い、`--borrowck` の値で借用検査が走らなかったときだけ自分で下ろす (診断が `--borrowck` で変わらない)。
/// `skip` は借用検査の前に致命の診断 (E0020 を除く) があったか。返すのは人の読む形で出す総称の関数の知らせ。
fn lowering_diags(rep: &mut Report, prog: Option<&Program>, user: &[usize], lo: Option<crate::kir_lower::Lowered>, skip: bool, allow: bool) -> Option<String> {
    if skip {
        return None;
    }
    let p = prog?;
    let lo = lo.unwrap_or_else(|| crate::kir_lower::lower_user_lazy(p, user));
    lowering_report(rep, p, user, &lo, allow)
}

/// `lo` の下ろせなかった利用者の関数 (根のパッケージの定義だけ。`user` は依存を含まない) を診断にする。
/// 理由は `lower_user` の `unsupported` をそのまま使う (別の一覧を持たない)。ほかの関数の理由を写しただけ
/// (「呼び先が未対応」) の関数は、原因の関数の所で出すので出さない。分類で E9041 と W9040 に分け、
/// インスタンスの無い総称の関数の数の知らせを返す。
fn lowering_report(rep: &mut Report, p: &Program, user: &[usize], lo: &crate::kir_lower::Lowered, allow: bool) -> Option<String> {
    let mut unchecked: Vec<&str> = vec![];
    for &i in user {
        let d = &p.defs[i];
        if crate::project::is_stdlib_file(&d.file) {
            continue;
        }
        let pre = format!("{}<", d.name);
        let file = rel(&d.file);
        let mut seen = false;
        for (k, why) in &lo.unsupported {
            if *k != d.name && !k.starts_with(&pre) {
                continue;
            }
            seen = true;
            if why.starts_with("呼び先 ") {
                continue;
            }
            // 理由が `行 N: ...` の形なら、その行を指す (無ければ関数の定義の行)。
            let (line, msg) = match why.strip_prefix("行 ").and_then(|r| r.split_once(": ")) {
                Some((n, m)) if n.parse::<usize>().is_ok() => (n.parse::<usize>().unwrap_or(1), m),
                _ => (d.line, why.as_str()),
            };
            // 前段が溢れないと示した `+` / `-` に検算器 (K12) が証拠を読めないのは、前段か下ろしの不具合 (退避せずに止める)。
            if msg.contains(crate::kverify::arith::K12_MARK) {
                let text = format!("{} (処理系の不具合: 前段が示した `+` / `-` の溢れ・契約 (`pre` / `post`) の証拠を検算器が確かめられない。報告してください)", msg);
                rep.add("E9072", &text, Some(&file), line.max(1), 1, true);
                continue;
            }
            let row = crate::d3_table::classify(msg).filter(|r| r.class != crate::d3_table::Class::Lower);
            let (code, text) = match row {
                Some(r) if !allow => ("E9041", format!("ネイティブに下ろせない ({}): {}。この形は書き換える: {}", k, msg, r.to)),
                _ => ("W9040", format!("ネイティブに下ろせない ({}): {}", k, msg)),
            };
            if rep.items.iter().any(|x| x.code == code && x.file.as_deref() == Some(file.as_str()) && x.line == line.max(1) && x.message == text) {
                continue;
            }
            rep.add(code, &text, Some(&file), line.max(1), 1, code == "E9041");
        }
        // 総称の関数は、呼び出しごとの単相インスタンス (`名前<型>`) だけが下りる。インスタンスの無いものは確かめていない。
        if !seen && d.kw == "fn" && d.body.is_some() && d.generics.iter().any(|g| g.0 != "life") && !lo.module.funcs.iter().any(|f| f.key.starts_with(&pre)) {
            unchecked.push(&d.name);
        }
    }
    if unchecked.is_empty() {
        return None;
    }
    let n = unchecked.len();
    unchecked.truncate(3);
    Some(format!("note: 総称の関数 {} 個は、このパッケージの中で使われていないので、ネイティブに下ろせるかを確かめていない (例 {})", n, unchecked.join(", ")))
}

/// EF11: 根と依存の利用者の関数の、関数単位の全権の印 (unsafe_report::fn_marks)。TAST の辺は `leaves_v2::graph_begin` の後の検査が集めたもの。
fn fn_power_marks(l: &Loaded, kir: Option<&crate::kir::Module>) -> Vec<crate::unsafe_report::FnMark> {
    let pkg_of = std::iter::once(&l.pkg).chain(&l.deps).flat_map(|p| p.sources.iter().flat_map(move |s| s.defs.iter().filter(|d| d.kw == "fn").map(move |d| (d.name.clone(), p.name.clone())))).collect();
    let full = crate::unsafe_report::full_power(&l.pkg, &l.deps).into_iter().filter(|m| !m.why.is_empty()).map(|m| m.name).collect();
    crate::unsafe_report::fn_marks(kir, &crate::leaves_v2::graph_take(), &pkg_of, &full)
}

/// EF11: `ksn lock --diff` に添える、依存 (`targets`) の公開の関数の関数単位の全権の印 (表示だけ。門とトークンには入れない。
/// 今の lock には関数単位の記録が無いので前と比べない。前の印との比べと門は lock 版 4 の L5)。検査が通らなければ KIR を使わず TAST で数える。
fn dep_fn_power(root: &Path, targets: &[String]) -> Vec<String> {
    crate::leaves_v2::graph_begin();
    let mut rep = Report::new(false);
    let Ok((l, prog, _)) = full_check(root, &mut rep, false) else {
        crate::leaves_v2::graph_take();
        return vec![];
    };
    let mine: std::collections::HashSet<String> = std::iter::once(&l.pkg).chain(&l.deps).flat_map(|p| p.sources.iter().flat_map(|s| s.defs.iter().map(|d| d.name.clone()))).collect();
    // lock の食い違い (E90xx) は下ろしの前提に関わらない。それ以外の致命の診断があれば下ろさない (下ろす側が落ちうる)。
    let lo = prog.as_ref().filter(|_| !rep.items.iter().any(|i| i.fatal && !i.code.starts_with("E90"))).map(|p| {
        let idx: Vec<usize> = (0..p.defs.len()).filter(|&i| mine.contains(&p.defs[i].name)).collect();
        crate::kir_lower::lower_user_lazy(p, &idx)
    });
    let public: std::collections::HashSet<&str> =
        l.deps.iter().filter(|d| targets.contains(&d.name)).flat_map(|d| d.sources.iter().flat_map(|s| s.defs.iter())).filter(|d| d.header.split_whitespace().last() == Some("pub") || d.has_impls).map(|d| d.name.as_str()).collect();
    let ms: Vec<_> = fn_power_marks(&l, lo.as_ref().map(|x| &x.module)).into_iter().filter(|m| public.contains(m.fqn.as_str())).collect();
    crate::unsafe_report::fn_summary(&ms, false).into_iter().map(|s| s.replacen("note: ", "note: dependency functions: ", 1)).collect()
}

/// 根のパッケージの E4035 (警告) を出すか。`ksn check` だけが立てる (段 2a の EF4。決定 15)。
static ROOT_UNCERTAIN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static ROOT_WARN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn cmd_check(json: bool) -> i32 {
    cmd_check_opts(json, false)
}

/// `ksn check [--native] [--allow-unlowerable]`: ネイティブに下ろせない形を D3 の診断 (E9041・W9040) で出す (`--native` は同じ動きの別名)。
/// `allow` (`--allow-unlowerable`) は E9041 を W9040 に下げる。
fn cmd_check_opts(json: bool, allow: bool) -> i32 {
    ROOT_WARN.store(true, std::sync::atomic::Ordering::Relaxed);
    let mut rep = Report::new(json);
    let bc_mode = std::env::var("KSN_BORROWCK").ok().or_else(|| std::env::args().find_map(|a| a.strip_prefix("--borrowck=").map(String::from))).unwrap_or_default();
    let kir_only = bc_mode == "kir-only";
    let kir_bc = bc_mode == "kir" || bc_mode == "kir,own" || kir_only;
    let kir_own = bc_mode == "kir,own" || kir_only;
    let mut marks = None;
    let mut approvals = None;
    let mut g4_off = None;
    let mut generic_note = None;
    // EF11: 関数単位の全権の印 (段 2a の EF4 で既定にした。前は影 `KSN_2A=shadow` でだけ出していた)。
    let fn_power = true;
    let mut fn_notes = vec![];
    let mut scope_notes = vec![];
    if fn_power {
        crate::leaves_v2::graph_begin();
    }
    match find_root().and_then(|r| {
        full_check(&r, &mut rep, false).map(|(l, prog, user)| {
            marks = crate::unsafe_report::summary(&crate::unsafe_report::full_power(&l.pkg, &l.deps), json);
            if !json {
                scope_notes = crate::allow_scope::notes(&l.pkg);
                scope_notes.extend(crate::project::lock_notes(&l.pkg, &l.deps));
            }
            approvals = crate::policy::approvals(&l.pkg, &l.deps, json);
            g4_off = crate::approvals::off_note(&l.pkg).filter(|_| !json);
            crate::vm::tick("full_check_end");
            crate::kir_lower::dump_hidden(prog.as_ref(), &user);
            crate::kir_term::stats_hidden(prog.as_ref(), &user);
            crate::kir_term::depth_stats_hidden(prog.as_ref(), &user, l.pkg.entry().as_deref());
            crate::kir_term::mem_stats_hidden(prog.as_ref(), &user);
            let pre_fatal = rep.items.iter().any(|i| i.fatal && i.code != "E0020");
            let mut lo = None;
            if kir_bc {
                kir_borrowck_hidden(&mut rep, prog.as_ref(), &user, kir_own, kir_only);
            } else if bc_mode != "ast" {
                lo = kir_borrowck_union(&mut rep, prog.as_ref(), &user);
            }
            if let (Some(p), Some(lo)) = (prog.as_ref(), lo.as_ref()) {
                crate::kir_lower::decl_stats_hidden(p, &lo.module);
            }
            crate::vm::tick("kir_bc");
            if fn_power {
                let all_marks = fn_power_marks(&l, lo.as_ref().map(|x| &x.module));
                // L5: 依存の公開の関数が、lock の `full_power.fns` に無いのに全権の印を持てば門 (E9060。`ksn lock --diff` のトークン)。
                let old = old_lock(&l.pkg.root);
                for dp in &l.deps {
                    let Some(fns) = old.get(&dp.name).and_then(|e| e.get("full_power")).and_then(|f| f.get("fns")).and_then(|a| a.as_array()) else { continue };
                    let public: std::collections::HashSet<&str> = dp.sources.iter().flat_map(|s| s.defs.iter()).filter(|d| d.header.split_whitespace().last() == Some("pub") || d.has_impls).map(|d| d.name.as_str()).collect();
                    let more: Vec<&str> = all_marks.iter().filter(|m| m.pkg == dp.name && public.contains(m.fqn.as_str()) && (m.spawn || !m.via.is_empty()) && !fns.iter().any(|f| f.as_str() == Some(m.fqn.as_str()))).map(|m| m.fqn.as_str()).collect();
                    if !more.is_empty() {
                        let (_, gate) = crate::lockapi::accept_hints(&dp.name);
                        rep.add("E9060", &format!("{}: public functions newly reach full power: {}{}", dp.name, more.join(", "), gate), Some("kasane.lock"), 1, 1, true);
                    }
                }
                // 段 3 (3.5): `api.kir`・`props`・`panic_points` の弱まりも門 (E9071。`ksn lock --diff` のトークン)。
                let pkg_marks = crate::unsafe_report::full_power(&l.pkg, &l.deps);
                let kir_ok = crate::lockapi::kir_comparable(old_lock_top(&l.pkg.root, "kir_hash"));
                for dp in &l.deps {
                    let Some(e) = old.get(&dp.name) else { continue };
                    let why: Vec<&str> = pkg_marks.iter().find(|m| m.name == dp.name).map(|m| m.why.clone()).unwrap_or_default();
                    let mut r = crate::lockapi::records_of(dp, &why, &[], None);
                    crate::lockapi::add_stage3(&mut r, dp, lo.as_ref().map(|x| &x.module), &why);
                    for (_, msg) in crate::lockapi::stage3_gate(&dp.name, &crate::lockapi::read_recs(e), &r, kir_ok) {
                        rep.add("E9071", &msg, Some("kasane.lock"), 1, 1, true);
                    }
                }
                let ms: Vec<_> = all_marks.into_iter().filter(|m| m.pkg == l.pkg.name).collect();
                fn_notes = crate::unsafe_report::fn_summary(&ms, json);
            }
            generic_note = lowering_diags(&mut rep, prog.as_ref(), &user, lo, pre_fatal, allow).filter(|_| !json);
        })
    }) {
        Ok(()) => {}
        Err(e) => rep.add(&e.code, &e.msg, None, 1, 1, true),
    }
    attach_fixes(&mut rep.items);
    rep.flush();
    // 全権の印 (M1) の 1 行の要約。表示だけで合否は変えない。
    if let Some(s) = marks {
        println!("{}", s);
    }
    for s in fn_notes.iter().chain(&scope_notes) {
        println!("{}", s);
    }
    // 承認が人 (`[trusted]`) か枠 (G3、と枠の hash) か。枠が承認したときだけ出す。
    if let Some(s) = approvals {
        println!("{}", s);
    }
    // G4 が無効で人の承認があるとき、その承認は AI の手で偽れることを 1 行で示す。
    if let Some(s) = g4_off {
        println!("{}", s);
    }
    if let Some(s) = generic_note {
        println!("{}", s);
    }
    if rep.fatal() { 1 } else { 0 }
}

/// `--target <三つ組>` の検査の幅 (ポインタの幅)。省略と `host` は今の機械 (64 ビット)。未知の三つ組は E9040。
fn target_bits_arg(args: &[String]) -> Result<u32, String> {
    let Some(name) = args.iter().position(|a| a == "--target").and_then(|i| args.get(i + 1)) else { return Ok(64) };
    if name == "host" {
        return Ok(64);
    }
    match crate::kir_llvm::target_of(name) {
        Some(t) => Ok(t.ptr_bits),
        None => {
            let names: Vec<&str> = crate::kir_llvm::TARGETS.iter().map(|t| t.name).collect();
            Err(format!("ksn: E9040: unsupported target `{}` (supported: {})", name, names.join(", ")))
        }
    }
}

thread_local! {
    /// L7: 最後の全体検査 (full_check_loaded) が求めた依存の停止の印 (`ksn update`・`ksn lock` が記録に使う)。
    static LAST_TERMS: std::cell::RefCell<std::collections::HashMap<String, crate::lockapi::Terms>> = std::cell::RefCell::new(Default::default());
    /// `ksn check --signatures-only` のとき。本体の無い `fn` (E0067 の対象) を本体なしの宣言として検査する。
    static SIGNATURES_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// `ksn check` から来た検査のとき。build / run / test は本体の無い `fn` を E0067 で止める。
    static CHECK_CMD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `Package::source` の印。標準ライブラリ (`spec/stdlib`) を 1 つのパッケージとして検査するときに使う。
const STDLIB_SOURCE: &str = "stdlib";

/// 標準ライブラリの本体 (`.ksn`) を、利用者のパッケージと同じ検査 (文法・lint・型・効果・借用など) にかける読み込み。
/// `.sig` は規範の宣言なので、検査の対象の外 (`std` 側) に置いて参照だけできるようにする。
fn stdlib_loaded() -> Loaded {
    let root = stdlib_dir();
    let (bodies, sigs): (Vec<Source>, Vec<Source>) = load_stdlib().into_iter().partition(|s| s.path.ends_with(".ksn") || s.path.ends_with(".ksnh"));
    let mut bodies = bodies;
    for b in bodies.iter_mut() {
        if let Some(stem) = b.path.strip_suffix(".ksnh") {
            b.ksn = read_text(&format!("{}.ksn", stem));
        }
    }
    Loaded {
        pkg: Package {
            name: "std".to_string(),
            root,
            manifest: toml::Value::Table(Default::default()),
            sources: bodies,
            source: STDLIB_SOURCE.to_string(),
            repository: None,
        },
        deps: vec![],
        std: sigs,
    }
}

/// `ksn check-stdlib [--json]` (隠し機能): 標準ライブラリの本体の診断を出す。標準ライブラリを書き換えたあとの回帰確認用。
fn cmd_check_stdlib(json: bool, fix: bool) -> i32 {
    let mut rep = Report::new(json);
    if let Err(e) = full_check_loaded(stdlib_loaded(), &mut rep, false, false) {
        rep.add(&e.code, &e.msg, None, 1, 1, true);
    }
    attach_fixes(&mut rep.items);
    // `--fix`: 診断の直しを 1 回分だけ標準ライブラリのソースに当てる (書き換えのたびに回して不動点にする。リポジトリの spec/stdlib を直すときの道具)。
    if fix {
        let mut by_file: HashMap<String, Vec<crate::fixes::Fix>> = HashMap::new();
        for it in &rep.items {
            for f in &it.fix {
                by_file.entry(f.file.clone()).or_default().push(f.clone());
            }
        }
        // 溢れないと証明できる `wrapping_*` (E4037) は、先に素の `+` / `-` にする。
        let proven = crate::arith_proof::wrap_fixes();
        if !proven.is_empty() {
            by_file.clear();
            for f in proven {
                by_file.entry(f.file.clone()).or_default().push(f);
            }
        }
        let mut applied = 0;
        for (file, fixes) in by_file {
            let text = fs::read_to_string(&file).unwrap_or_default();
            let (new, n) = crate::fixes::apply(&text, &fixes);
            if n > 0 && new != text {
                fs::write(&file, new).unwrap();
                applied += n;
            }
        }
        println!("applied {} fix(es)", applied);
        return 0;
    }
    rep.flush();
    if rep.fatal() { 1 } else { 0 }
}

/// `ksn kir <FQN> [--run|--native <引数>... | --llvm]` (隠し機能、設計_KIR.md 段階 1 と 4)。
/// 関数の KIR を出す。`--run` を付けると、出した KIR を読み直して参照実行器で走らせる (木走査の `ksn run` と結果を比べるため)。
/// `--llvm` は LLVM IR (`.ll`) を出し、`--native` は clang で実行ファイルを作って走らせる (表示と終了コードは `--run` と同じ)。
/// 隠しの `ksn s5-meter` (S5-0 / S6-0 の計器。設計_S5S6_型付きIRの一本化.md)。カレントのパッケージを下ろし、
/// 報告 (JSON 行: 箇所の回数・TAST との食い違い・下ろせなかった関数) を stdout へ出す。動作は変えない。
fn cmd_s5_meter(_rest: &[String]) -> i32 {
    crate::s5_meter::force();
    let mut rep = Report::new(false);
    let (prog, user) = match find_root().and_then(|r| full_check(&r, &mut rep, false)) {
        Ok((_, Some(prog), user)) if !rep.fatal() => (prog, user),
        Ok(_) => {
            // 診断は stdout の JSON 行を汚さないよう出さない (理由は msg に 1 件だけ)。
            let first = rep.items.first().map(|i| format!("{}: {}", i.code, i.message)).unwrap_or_default();
            println!("{}", serde_json::json!({ "kind": "error", "msg": "検査が通らない", "first": first }));
            return 1;
        }
        Err(e) => {
            println!("{}", serde_json::json!({ "kind": "error", "code": e.code, "msg": e.msg }));
            return 2;
        }
    };
    let _ = crate::kir_lower::lower_user(&prog, &user);
    print!("{}", crate::s5_meter::take_report());
    0
}

fn cmd_kir(rest: &[String]) -> i32 {
    let Some(fqn) = rest.first() else {
        eprintln!("usage: ksn kir <FQN> [--opt] [--run|--native <args>... | --llvm]");
        return 2;
    };
    // --opt は最適化パスを適用する。--run/--native/--llvm は実行モード。
    let mut opt = false;
    let mut mode: Option<&str> = None;
    let mut mode_pos: Option<usize> = None;
    for (i, s) in rest[1..].iter().enumerate() {
        match s.as_str() {
            "--opt" => opt = true,
            "--run" | "--native" | "--llvm" if mode.is_none() => {
                mode = Some(s.as_str());
                mode_pos = Some(1 + i);
            }
            _ => {}
        }
    }
    let run = mode == Some("--run");
    let native = mode == Some("--native");
    let llvm = mode == Some("--llvm");
    let arg_start = mode_pos.map(|p| p + 1).unwrap_or(rest.len());
    let mut rep = Report::new(false);
    let (root, prog, user) = match find_root().and_then(|r| full_check(&r, &mut rep, false).map(|x| (r, x))) {
        Ok((r, (_, Some(prog), user))) if !rep.fatal() => (r, prog, user),
        Ok(_) => {
            rep.flush();
            return 1;
        }
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 2;
        }
    };
    // R1: `ksn kir` の下ろしは入口なしで範囲の表を使わないので、範囲を書いたパッケージは実行させない (印字と --llvm はよい)。
    if (run || native) && crate::allow_scope::scoped_now() {
        eprintln!("error: {}", crate::allow_scope::NO_SCOPE_ENGINE);
        return 101;
    }
    let lo = crate::kir_lower::lower_user(&prog, &user);
    if lo.module.find(fqn).is_none() {
        match lo.unsupported.iter().find(|(k, _)| k == fqn) {
            Some((_, why)) => eprintln!("ksn kir: {} は未対応: {}", fqn, why),
            None => eprintln!("ksn kir: {} はユーザの関数ではない", fqn),
        }
        return 1;
    }
    let mut text = crate::kir::print_module(&lo.module.reachable(fqn));
    // 出力は必ず読み直せること (往復) と検査を通ることを確かめてから使う。
    let _back = match crate::kir::parse_module(&text) {
        Ok(m) if crate::kir::print_module(&m) == text && crate::kir::verify_module(&m).is_empty() => m,
        Ok(m) => {
            eprintln!("ksn kir: 内部エラー: KIR の往復または検査が一致しない");
            for e in crate::kir::verify_module(&m).iter().take(5) {
                eprintln!("  検査: {} {}", e.0, e.1);
            }
            if crate::kir::print_module(&m) != text {
                eprintln!("  往復: 読み直して出力した形が元と違う");
            }
            return 3;
        }
        Err(e) => {
            eprintln!("ksn kir: 内部エラー: {}", e);
            return 3;
        }
    };
    // --opt: 決定的な最適化パスを適用する (意味を変えず命令数を減らす)。
    // 実行・生成には、往復を確かめた元の (extern の link を持つ) モジュールを使う。
    let mut exe = lo.module.reachable(fqn);
    if opt {
        match crate::kir_opt::optimize(&exe) {
            Ok(m) => {
                exe = m;
                text = crate::kir::print_module(&exe);
            }
            Err(e) => {
                eprintln!("ksn kir: --opt: {}", e);
                return 3;
            }
        }
    }
    if llvm {
        return match crate::kir_llvm::emit(&exe, fqn) {
            Ok(ll) => {
                print!("{}", ll);
                0
            }
            Err(e) => {
                eprintln!("ksn kir: --llvm: {}", e);
                2
            }
        };
    }
    if !run && !native {
        print!("{}", text);
        return 0;
    }
    let mut args = vec![];
    for a in &rest[arg_start..] {
        let v = match a.as_str() {
            "true" => 1,
            "false" => 0,
            s => match s.parse::<i128>() {
                Ok(v) => v,
                Err(_) => {
                    eprintln!("ksn kir: 引数 {} は整数か bool のはず", s);
                    return 2;
                }
            },
        };
        args.push(v);
    }
    let ret = exe.find(fqn).map(|f| f.ret);
    let show = |v: i128| match ret {
        Some(t) => println!("{}", crate::kir::show_value(t, v)),
        None => println!("{}", v),
    };
    if native {
        return kir_native(&root, &exe, fqn, &args, show);
    }
    *crate::kir_exec::PANIC_BUF.lock().unwrap_or_else(|e| e.into_inner()) = Some(vec![]);
    let out = crate::kir_exec::run(&exe, fqn, &args);
    let buffered = crate::kir_exec::PANIC_BUF.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
    match out {
        Ok(crate::kir_exec::Outcome::Value(v)) => {
            show(v);
            0
        }
        Ok(crate::kir_exec::Outcome::Panic(m)) => {
            crate::diag::report("panic", m.as_bytes());
            101
        }
        Ok(crate::kir_exec::Outcome::Abort) => {
            crate::diag::report_buffered(&buffered);
            101
        }
        Ok(crate::kir_exec::Outcome::Exit(c)) => c,
        Ok(crate::kir_exec::Outcome::StackOverflow) => {
            eprintln!("stack overflow");
            102
        }
        Err(e) => {
            eprintln!("ksn kir: {}", e);
            2
        }
    }
}

/// `ksn kir <FQN> --native`: KIR から LLVM IR を作り、clang で `target/kir-native/` に実行ファイルを作って走らせる。
/// 実行ファイルは結果を 16 進の 2 語 (下位・上位) で出すので、ここで `show_value` の表示にする。
/// 同じ `.ll` (内容の FNV-1a で名前を付ける) の実行ファイルは作り直さない。
fn kir_native(root: &Path, m: &crate::kir::Module, fqn: &str, args: &[i128], show: impl Fn(i128)) -> i32 {
    let ll = match crate::kir_llvm::emit(m, fqn) {
        Ok(ll) => ll,
        Err(e) => {
            eprintln!("ksn kir: --native: {}", e);
            return 2;
        }
    };
    let dir = root.join("target").join("kir-native");
    if let Err(e) = fs::create_dir_all(&dir) {
        eprintln!("ksn kir: --native: {} を作れない: {}", dir.display(), e);
        return 2;
    }
    let mut h: u64 = 0xcbf29ce484222325;
    let extra = clang_extra_args();
    // 旗と、その下で読む外の道具の環境変数も鍵に入れる (build_key と同じ。旗ありの回の実行体を旗なしの回が使わない)。
    let mut tools = format!("|untrusted={}", crate::toolchain::untrusted());
    for n in crate::toolchain::TOOL_ENV {
        tools.push_str(&format!("|{}={}", n, crate::toolchain::tool_env(n).unwrap_or_default()));
    }
    for b in ll.bytes().chain(extra.join(" ").bytes()).chain(tools.bytes()) {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    let exe = dir.join(format!("{:016x}{}", h, if cfg!(windows) { ".exe" } else { "" }));
    if !exe.exists() {
        let src = dir.join(format!("{:016x}.ll", h));
        if let Err(e) = fs::write(&src, &ll) {
            eprintln!("ksn kir: --native: {} を書けない: {}", src.display(), e);
            return 2;
        }
        let tmp = dir.join(format!("{:016x}.{}.tmp", h, std::process::id()));
        let r = clang_ll(&ll, &tmp, "-O1", None, &[]);
        let _ = fs::remove_file(&src);
        if let Err(e) = r {
            let _ = fs::remove_file(&tmp);
            if e.starts_with("clang を起動できない") {
                eprintln!("ksn kir: --native には clang が必要です ({})", e);
                return 2;
            }
            eprintln!("ksn kir: --native: {}", e);
            return 3;
        }
        if let Err(e) = fs::rename(&tmp, &exe) {
            eprintln!("ksn kir: --native: {}", e);
            return 2;
        }
    }
    let mut cmd = std::process::Command::new(&exe);
    for a in args {
        let u = *a as u128;
        cmd.arg(format!("{:x}", u as u64)).arg(format!("{:x}", (u >> 64) as u64));
    }
    let o = match cmd.output() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("ksn kir: --native: 実行できない: {}", e);
            return 2;
        }
    };
    eprint!("{}", String::from_utf8_lossy(&o.stderr));
    match o.status.code() {
        Some(0) => {
            // 標準出力の最後の `\x01` から後ろが結果 (16 進の 2 語)。その前は、プログラム自身の出力 (`write`)。
            let raw = String::from_utf8_lossy(&o.stdout).to_string();
            let (prog_out, out) = match raw.rfind('\x01') {
                Some(i) => (&raw[..i], &raw[i + 1..]),
                None => ("", raw.as_str()),
            };
            print!("{}", prog_out);
            let mut it = out.split_whitespace().map(|w| u64::from_str_radix(w, 16));
            match (it.next(), it.next()) {
                (Some(Ok(lo)), Some(Ok(hi))) => {
                    show((((hi as u128) << 64) | lo as u128) as i128);
                    0
                }
                _ => {
                    eprintln!("ksn kir: --native: 実行ファイルの出力が読めない: {}", out.trim());
                    3
                }
            }
        }
        Some(c) => c,
        None => {
            eprintln!("ksn kir: --native: 実行ファイルが異常終了した ({:?})", o.status);
            3
        }
    }
}

/// `ksn fix`: `check` の修正案をすべて適用し、`fmt` で整える。
/// `weaken` (`--weaken`): 効果と panics を広げる直し (E4001・E4002) は、この旗があるときだけ当てる (段 1b の C2b)。
fn cmd_fix(weaken: bool) -> i32 {
    let mut total = 0usize;
    crate::fixes::WEAKEN.store(weaken, std::sync::atomic::Ordering::Relaxed);
    // 証明できる `wrapping_*` の場所は検査が数える。差分検査の再利用で検査が飛ばされないよう、この間は切る。
    std::env::set_var("KSN_CHECK_CACHE", "0");
    // L10: `.ksnl` を `.ksn` に改名する (中身は変えない。同じモジュールの `.ksn` があるものは E9049 のまま残す)。 // ksnl-keep
    if let Ok(root) = find_root() {
        for f in crate::project::stale_ksnl(Path::new(&root)) { // ksnl-keep
            let to = f.with_extension("ksn");
            if !to.exists() && fs::rename(&f, &to).is_ok() {
                total += 1;
            }
        }
    }
    // 前段: 構文として読めなくても当てられる、Rust 風の表面の形の文面の書き換え (surface_fix.rs)。
    if let (Ok(root), true) = (find_root(), std::env::var("KSN_FIX_ONLY").is_err()) {
        let mut files: Vec<PathBuf> = vec![];
        collect_fmt_files(&Path::new(&root).join("src"), &mut files);
        files.retain(|f| f.extension().map_or(false, |e| e == "ksn"));
        for f in files {
            if let Ok(text) = fs::read_to_string(&f) {
                let new = crate::surface_fix::rewrite(&text);
                if new != text {
                    fs::write(&f, new).unwrap();
                    total += 1;
                }
            }
        }
    }
    // EF9 (A8・決定 40): 欄に効果実引数を省いた `dyn Tr` を持つ型を効果変数 `E`・`P` で総称にし、型の定義・impl 行・
    // その型のメソッドの署名まで展開する (surface_fix::dyn_field_effects)。展開した署名の効果を診断の直しが広げる前に当てる。
    if let (Ok(root), true) = (find_root(), std::env::var("KSN_FIX_ONLY").map_or(true, |o| o.split(',').any(|x| x.trim() == "E4036"))) {
        let mut rep = Report::new(false);
        if let Ok((_, Some(p), user)) = full_check(&root, &mut rep, false) {
            let targets = dyn_field_targets(&p, &user);
            let mut files: Vec<PathBuf> = vec![];
            collect_fmt_files(&Path::new(&root).join("src"), &mut files);
            files.retain(|f| !targets.is_empty() && f.extension().map_or(false, |e| e == "ksn"));
            for f in files {
                let Ok(text) = fs::read_to_string(&f) else { continue };
                let mut new = text.clone();
                for (ty, traits, gens, eargs, e, pv) in &targets {
                    new = crate::surface_fix::dyn_field_effects(&new, ty, traits, gens, eargs, e, pv);
                }
                if new != text {
                    fs::write(&f, new).unwrap();
                    total += 1;
                }
            }
        }
    }
    for _ in 0..200 {
        let mut rep = Report::new(false);
        let root = match find_root() {
            Ok(r) => r,
            Err(e) => {
                eprintln!("ksn: {}: {}", e.code, e.msg);
                return 2;
            }
        };
        let (prog, user) = match full_check(&root, &mut rep, false) {
            Ok((_, prog, user)) => (prog, user),
            Err(e) => {
                eprintln!("ksn: {}: {}", e.code, e.msg);
                return 2;
            }
        };
        // 段 1b の D3-2: 致命の診断も当てる直しも無くなった回にだけ下ろして、E9041 の直しを当てる。
        if !rep.items.iter().any(|i| i.fatal) {
            let mut probe = rep.items.clone();
            attach_fixes(&mut probe);
            if probe.iter().all(|i| i.fix.is_empty()) {
                let _ = lowering_diags(&mut rep, prog.as_ref(), &user, None, false, false);
            }
        }
        attach_fixes(&mut rep.items);
        let mut by_file: HashMap<String, Vec<crate::fixes::Fix>> = HashMap::new();
        // 隠しの絞り込み (試験用): `KSN_FIX_ONLY=E4020,E4025` はそのコードの直しだけを当てる。
        let only: Option<Vec<String>> = std::env::var("KSN_FIX_ONLY").ok().map(|v| v.split(',').map(|x| x.trim().to_string()).collect());
        // 溢れないと証明できる `wrapping_add(c)` / `wrapping_sub(k)` は `+` / `-` に直す (arith_proof.rs)。診断は出ない形なので別に集める。
        let wrap_fixes = crate::arith_proof::wrap_fixes();
        // 親の名前 (E4032) の直し (親の下の葉に置き換える) は、ほかの直しが無くなった回にだけ当てる。関数の見出しでは
        // E4025 の直しが本体の葉ちょうどに書き換えるので、そちらを先にする (段 2a の EF4)。
        let mut parents: Vec<crate::fixes::Fix> = vec![];
        // 広げる直しを当てない間は、未解決の E4001・E4002 のある呼び先から決まる E4025 も当てない (足りない宣言から求めた
        // E4025 が、正しく宣言した呼び出し元を狭めるため)。試験の入力をそろえる `KSN_FIX_ONLY` は、頼まれた直しをそのまま当てる。
        let held = if !weaken && only.is_none() { held_e4025(&rep.items) } else { Default::default() };
        for it in &rep.items {
            let hold = it.code == "E4025" && it.file.as_ref().map_or(false, |f| held.contains(&(f.clone(), it.line)));
            if only.as_ref().map_or(false, |o| !o.contains(&it.code)) || (widens(&it.code) && !weaken) || hold {
                continue;
            }
            for f in &it.fix {
                if it.code == "E4032" {
                    parents.push(f.clone());
                } else {
                    by_file.entry(f.file.clone()).or_default().push(f.clone());
                }
            }
        }
        // 位置が重なる直し (リテラルの型の接尾辞など) と同じ回に当てると文面が壊れるので、ほかの直しが無い回にだけ当てる。
        // `KSN_FIX_ONLY=E4037` は、この `+` / `-` への書き換え (E4037 の直し) だけを当てる。
        // 決定 29: 素の整数の `wrapping_*` (E2090) を `Wrapping<T>` に直す前に、溢れないと証明できる所 (E4037) を素の `+` / `-` にする。
        if only.as_ref().map_or(true, |o| o.iter().any(|c| c == "E4037")) && (by_file.is_empty() || (only.is_none() && !wrap_fixes.is_empty())) {
            by_file.clear();
            for f in wrap_fixes {
                by_file.entry(f.file.clone()).or_default().push(f);
            }
        }
        let apply_all = |by_file: HashMap<String, Vec<crate::fixes::Fix>>| {
            let mut applied = 0;
            for (file, fixes) in by_file {
                let text = fs::read_to_string(&file).unwrap_or_default();
                let (new, n) = crate::fixes::apply(&text, &fixes);
                if n > 0 && new != text {
                    fs::write(&file, new).unwrap();
                    applied += n;
                }
            }
            applied
        };
        let mut applied = apply_all(by_file);
        // ほかの直しが何も変えなかった回 (直しが無い回を含む) にも、親の名前の直しを当てる。
        if applied == 0 && !parents.is_empty() {
            let mut by_file: HashMap<String, Vec<crate::fixes::Fix>> = HashMap::new();
            for f in parents {
                by_file.entry(f.file.clone()).or_default().push(f);
            }
            applied = apply_all(by_file);
        }
        if applied == 0 {
            break;
        }
        total += applied;
    }
    // EF9 (A8): `Fn*` 境界の効果実引数の省略を明示の `EF`・`PF` に書き出す (surface_fix::fn_bound_effects)。再帰の `stack` の
    // 判定は `Fn*` 境界の `PF` を読み替えた `P$F` と同じに数える (段 2a の EF4) ので、書き出しで判定は変わらない。
    if std::env::var("KSN_FIX_ONLY").map_or(true, |o| o.split(',').any(|x| x.trim() == "E4036")) {
        if let Ok(root) = find_root() {
            {
                let skip: std::collections::HashSet<String> = Default::default();
                let mut files: Vec<PathBuf> = vec![];
                collect_fmt_files(&Path::new(&root).join("src"), &mut files);
                files.retain(|f| f.extension().map_or(false, |e| e == "ksn"));
                for f in files {
                    if let Ok(text) = fs::read_to_string(&f) {
                        let new = crate::surface_fix::fn_bound_effects(&text, &|n| skip.contains(n));
                        if new != text {
                            fs::write(&f, new).unwrap();
                            total += 1;
                        }
                    }
                }
            }
        }
    }
    println!("applied {} fix(es)", total);
    let code = cmd_fmt(&[]);
    if code != 0 {
        return code;
    }
    cmd_check(false)
}

/// 欄に効果実引数を省いた `dyn Tr` (`Tr` の型パラメータがすべて効果・panic の変数) を持つ利用者の型の、
/// `dyn_field_effects` の引数 (型, [(トレイト, 実引数)], 型に足す宣言, 型の実引数, 効果変数, panic 変数)。
/// 名前は `E`・`P` に決める。型が既に `E`・`P` を持つ・同じ種類の変数を 2 つ持つトレイトは触らない。
type DynTarget = (String, Vec<(String, String)>, String, String, String, String);
fn dyn_field_targets(p: &Program, user: &[usize]) -> Vec<DynTarget> {
    use crate::check::{items, st, tag, tel};
    fn dyns(v: &crate::parser::V, out: &mut Vec<String>) {
        let crate::parser::V::L(xs) = v else { return };
        if tag(v) == "dyn" && items(tel(tel(v, 1), 1)).is_empty() {
            out.push(st(tel(tel(v, 1), 0)));
        }
        for x in xs {
            dyns(x, out);
        }
    }
    let mut res = vec![];
    for &di in user {
        let d = &p.defs[di];
        // 総称の型 (impl[..] の行と実引数の数を書き直せない) と、メソッドが既に E・P という総称を持つ型 (名前が衝突する) は展開しない。
        let pre = format!("{}.", d.name);
        let clash = p.defs.iter().any(|m| m.kw == "fn" && m.name.strip_prefix(&pre).map_or(false, |r| !r.contains('.')) && m.generics.iter().any(|g| g.1 == "E" || g.1 == "P"));
        let generic_impl = p.defs.iter().any(|x| x.kw == "impl" && !x.generics.is_empty() && matches!(&x.impl_for, crate::parser::V::L(xs) if xs.len() > 1 && st(&xs[1]) == d.name));
        if d.kw != "type" || crate::project::is_stdlib_file(&d.file) || d.generics.iter().any(|g| g.0 != "life") || clash || generic_impl {
            continue;
        }
        let mut trs = vec![];
        for (_, fv, _) in &d.fields {
            dyns(fv, &mut trs);
        }
        let mut traits: Vec<(String, String)> = vec![];
        let (mut has_e, mut has_p, mut ok) = (false, false, true);
        for tr in trs {
            let Some(td) = crate::check::resolve_trait_fqn(p, &tr).and_then(|f| p.types.get(&f)).map(|&i| &p.defs[i]) else { continue };
            let ks: Vec<&str> = td.generics.iter().filter(|g| g.0 != "life").map(|g| g.0.as_str()).collect();
            if ks.is_empty() || ks.iter().any(|k| !matches!(*k, "uses" | "panics")) {
                continue;
            }
            if ks.iter().filter(|k| **k == "uses").count() > 1 || ks.iter().filter(|k| **k == "panics").count() > 1 {
                ok = false;
            }
            has_e |= ks.contains(&"uses");
            has_p |= ks.contains(&"panics");
            let a: Vec<&str> = ks.iter().map(|k| if *k == "uses" { "E" } else { "P" }).collect();
            if !traits.iter().any(|t| t.0 == tr) {
                traits.push((tr, a.join(", ")));
            }
        }
        if !ok || traits.is_empty() {
            continue;
        }
        let mut gens = vec![];
        let mut eargs = vec![];
        if has_e {
            gens.push("E: uses");
            eargs.push("E");
        }
        if has_p {
            gens.push("P: panics");
            eargs.push("P");
        }
        res.push((d.name.clone(), traits, gens.join(", "), eargs.join(", "), if has_e { "E".into() } else { String::new() }, if has_p { "P".into() } else { String::new() }));
    }
    res
}

/// `--json`/`--watch` を取り出し、残りをプログラムへの引数とする。
/// `--` を見たときより後ろはすべてプログラムへの引数 (`--` 自体は入れない)。
/// それより前の知らない `--...` フラグは誤り (exit 2)。
fn run_args(args: &[String]) -> Result<(bool, bool, Vec<String>), String> {
    if let Some(msg) = unknown_flag(args, &["--json", "--watch"], true) {
        return Err(msg);
    }
    let mut json = false;
    let mut watch = false;
    let mut rest = vec![];
    let mut after_sep = false;
    for a in args {
        if after_sep {
            rest.push(a.clone());
            continue;
        }
        match a.as_str() {
            "--json" => json = true,
            "--watch" => watch = true,
            "--" => after_sep = true,
            _ => rest.push(a.clone()),
        }
    }
    Ok((json, watch, rest))
}

/// デバッガ用の読み込み: 検査して Program を作る。致命的な診断があれば、その本文を Err で返す。
pub(crate) fn load_for_debug(tree: bool) -> Result<crate::debug::Target, String> {
    let mut rep = Report::new(false);
    let root = find_root().map_err(|e| format!("ksn: {}: {}", e.code, e.msg))?;
    let (l, prog, user) = full_check(&root, &mut rep, true).map_err(|e| format!("ksn: {}: {}", e.code, e.msg))?;
    rep.finish();
    if rep.fatal() {
        let lines: Vec<String> = rep
            .items
            .iter()
            .filter(|it| it.fatal)
            .map(|it| match &it.file {
                Some(f) => format!("{}:{}:{}: {}: {}", f, it.line, it.col, it.code, it.message),
                None => format!("<project>: {}: {}", it.code, it.message),
            })
            .collect();
        return Err(lines.join("\n"));
    }
    let prog = Rc::new(prog.unwrap());
    if tree && has_user_drop(&l, &prog, &user) {
        return Err("ksn: `--engine=tree` のデバッガは木走査で動くため、手書きの `impl core.ops.Drop` があるパッケージはデバッグできない (Drop が黙って飛ばされる)。`--engine=tree` を外して VM のデバッガを使う".to_string());
    }
    let entry_name = l.pkg.entry().unwrap_or_default();
    let entry = prog.funcs.get(&entry_name).copied();
    let tests: Vec<usize> = user.iter().copied().filter(|&i| prog.defs[i].kw == "test").collect();
    let user_files = user.iter().map(|&i| prog.defs[i].file.clone()).collect();
    Ok(crate::debug::Target { prog, entry, entry_name, tests, user_files, user: user.clone() })
}

/// レーベンシュタイン距離。既知フラグへの "did you mean" 候補を探すのに使う。
fn edit_distance(a: &str, b: &str) -> usize {
    let m = a.len();
    let n = b.len();
    let mut dp: Vec<Vec<usize>> = vec![vec![0; n + 1]; m + 1];
    for i in 0..=m {
        dp[i][0] = i;
    }
    for j in 0..=n {
        dp[0][j] = j;
    }
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    for i in 1..=m {
        for j in 1..=n {
            let cost = if ac[i - 1] == bc[j - 1] { 0 } else { 1 };
            dp[i][j] = (dp[i - 1][j] + 1).min(dp[i][j - 1] + 1).min(dp[i - 1][j - 1] + cost);
        }
    }
    dp[m][n]
}

/// `args` の中で `known` にない `--` 始まりのフラグを最初の 1 つだけ見つけて誤りメッセージを返す。
/// `known` は `--json` の完全一致か、`--engine=` のような `=` 終わりの接頭辞。
/// 編集距離 2 以内の既知フラグがあれば `did you mean` を付ける。
/// `sep_after_ok` が真のとき、`--` 区切りより後ろはプログラムへの引数として無視する。
/// `--` 自体は無視する (呼び出し側が区切りとして扱う)。
fn unknown_flag(args: &[String], known: &[&str], sep_after_ok: bool) -> Option<String> {
    let mut after_sep = false;
    for a in args {
        if a == "--" {
            after_sep = true;
            continue;
        }
        if after_sep && sep_after_ok {
            continue;
        }
        let Some(rest) = a.strip_prefix("--") else { continue };
        if rest.is_empty() {
            continue;
        }
        let full = format!("--{}", rest);
        if known.iter().any(|k| *k == full || *k == rest) {
            continue;
        }
        if known.iter().any(|k| k.ends_with('=') && rest.starts_with(k.trim_end_matches('='))) {
            continue;
        }
        let mut msg = format!("ksn: unknown flag `{}`", a);
        let suggest = known
            .iter()
            .filter_map(|k| {
                let name = k.trim_start_matches('-').trim_end_matches('=');
                let d = edit_distance(rest, name);
                if d <= 2 {
                    Some((d, k.to_string()))
                } else {
                    None
                }
            })
            .min_by_key(|(d, _)| *d);
        if let Some(s) = suggest {
            msg.push_str(&format!(" (did you mean `{}`?)", s.1));
        }
        return Some(msg);
    }
    None
}

/// `ksn run` / `ksn test` の既定の実行系 (出荷の既定をここ 1 か所で決める)。`true` = VM (KIR → バイトコード。下ろせない入口は理由を出して木走査へ退避)、
/// `false` = 木走査。`--engine=` と `KSN_ENGINE` はこの既定より優先する。アルファから VM が既定 (`--engine=tree` / `KSN_ENGINE=tree` で戻す)。
const DEFAULT_ENGINE_VM: bool = true;

/// 既定の実行で VM が下ろせず木走査へ退避するときに stderr へ出す 1 行 (黙って実行系を替えない)。
/// 書式 `vm engine skipped: <理由>; falling back to the tree walker` は `tests/engine_compare.py`・`perf/vm_readiness.py` が読む。
fn vm_fallback_msg(why: &str) -> String {
    format!("vm engine skipped: {}; falling back to the tree walker", first_line(why))
}

/// `--engine=vm` / `KSN_ENGINE=vm` で VM が下ろせないときの文言 (退避せずに失敗する)。
fn vm_strict_msg(why: &str) -> String {
    format!("vm engine skipped: {}; not falling back because the VM engine was requested (--engine=vm / KSN_ENGINE=vm)", first_line(why))
}

/// `--engine=vm|tree|both` を取り除く。返す値は (VM を使うか, `both` か, 明示したか, 残りの引数)。
/// 既定は VM。下ろせない・VM が扱えない入口は、理由を stderr に出して木走査へ退避する。`KSN_ENGINE=tree|vm` でも選べる (引数が優先)。
/// `vm` を明示したときは退避せず、理由を出して失敗する。`both` (`ksn test` だけ) は木走査と VM の両方で走らせて結果を比べる
/// (VM が下ろせないテストは木走査だけで走らせ、`vm skipped` として数える)。
fn take_engine(args: &[String]) -> Result<(bool, bool, bool, Vec<String>), String> {
    let mut vm = DEFAULT_ENGINE_VM;
    let mut explicit = false;
    let mut cmp = false;
    match std::env::var("KSN_ENGINE").ok().as_deref() {
        None | Some("") => {}
        Some("vm") => explicit = true,
        Some("tree") => vm = false,
        Some(o) => return Err(format!("KSN_ENGINE は vm か tree (指定: {})", o)),
    }
    let mut rest = vec![];
    let mut after_sep = false;
    for a in args {
        if after_sep {
            rest.push(a.clone());
            continue;
        }
        if a == "--" {
            after_sep = true;
            rest.push(a.clone());
            continue;
        }
        match a.strip_prefix("--engine=") {
            Some("vm") => {
                vm = true;
                explicit = true;
            }
            Some("tree") => {
                vm = false;
                explicit = false;
                cmp = false;
            }
            Some("both") => {
                vm = true;
                cmp = true;
                explicit = true;
            }
            Some(o) => return Err(format!("--engine は vm か tree か both (指定: {})", o)),
            None => rest.push(a.clone()),
        }
    }
    Ok((vm, cmp, explicit, rest))
}

/// 利用者のパッケージ (依存を含む) に手書きの `impl core.ops.Drop` があるか。木走査は値の所有を追跡しないので、
/// あるときは KIR (VM) で走らせる (退避して黙って Drop を飛ばさない)。
fn has_user_drop(l: &Loaded, prog: &Program, user: &[usize]) -> bool {
    let dep_files: std::collections::HashSet<&str> = l.deps.iter().flat_map(|dp| dp.sources.iter().map(|s| s.path.as_str())).collect();
    let mine: std::collections::HashSet<usize> = user.iter().copied().collect();
    prog.defs.iter().enumerate().any(|(i, d)| d.kw == "impl" && d.impl_trait == "core.ops.Drop" && (mine.contains(&i) || dep_files.contains(d.file.as_str())))
}

fn cmd_run(args: &[String]) -> i32 {
    let (use_vm, cmp, explicit, args) = match take_engine(args) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("ksn: {}", e);
            return 2;
        }
    };
    if cmp {
        eprintln!("ksn: --engine=both は ksn test だけ (木走査と VM の結果を比べる)");
        return 2;
    }
    let args = &args[..];
    let (json, watch, rest) = match run_args(args) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("{}", e);
            return 2;
        }
    };
    let mut rep = Report::new(json);
    crate::vm::tick("start");
    let root = match find_root() {
        Ok(r) => r,
        Err(e) => {
            rep.add(&e.code, &e.msg, None, 1, 1, true);
            rep.flush();
            return 1;
        }
    };
    let (l, prog, user) = match full_check_opts(&root, &mut rep, true, !watch) {
        Ok(x) => x,
        Err(e) => {
            rep.add(&e.code, &e.msg, None, 1, 1, true);
            rep.flush();
            return 1;
        }
    };
    rep.flush();
    crate::vm::tick("full_check");
    if rep.fatal() {
        return 1;
    }
    let Some(entry) = l.pkg.entry() else {
        eprintln!("ksn: E9030: this package is a library (no `entry` in kasane.toml)");
        return 1;
    };
    let prog = prog.unwrap();
    let Some(&di) = prog.funcs.get(&entry) else {
        eprintln!("ksn: E9030: entry function {} not found", entry);
        return 1;
    };
    // ホットリロードの準備完了信号：検査が終わり実行を開始する直前に stderr へ出す。
    // テストはこの行を待ってからソースを書き換えるため、固定の壁時計待ちに依存しない。
    if watch {
        eprintln!("hot reload: watching");
    }
    let drop_forced = has_user_drop(&l, &prog, &user);
    if use_vm || drop_forced {
        let mk: Option<Box<dyn FnOnce() -> crate::vm::reload::Reload + '_>> = if watch {
            let (l, entry) = (&l, entry.clone());
            Some(Box::new(move || {
                let (tx, rx) = std::sync::mpsc::channel::<(Program, Vec<usize>)>();
                let flag: &'static std::sync::atomic::AtomicBool = Box::leak(Box::new(std::sync::atomic::AtomicBool::new(false)));
                spawn_watcher_with(l, true, move |p, u| {
                    let ok = tx.send((p, u)).is_ok();
                    flag.store(true, std::sync::atomic::Ordering::Release);
                    ok
                });
                crate::vm::reload::Reload { rx, flag, entry }
            }))
        } else {
            None
        };
        match crate::vm::run_entry(&prog, &user, &entry, &rest, mk) {
            Ok(code) => {
                // 終了時の解放 (標準ライブラリの定義表など。約 1 ms) を省く。このあとはプロセスが終わるだけ。
                std::mem::forget(prog);
                std::mem::forget(l);
                return code;
            }
            Err(why) if drop_forced => {
                eprintln!("ksn: this package has a hand-written `core.ops.Drop`, which only the KIR engine runs (the tree walker does not track ownership), but the program does not lower to KIR: {}", first_line(&why));
                return 1;
            }
            Err(why) if explicit => {
                eprintln!("{}", vm_strict_msg(&why));
                return 1;
            }
            Err(why) => eprintln!("{}", vm_fallback_msg(&why)),
        }
    }
    let prog = Rc::new(prog);
    let mut it = Interp::new(prog);
    it.args = rest;
    if watch {
        it.reload = Some(spawn_watcher(&l));
    }
    let child_code = it.run_entry(di);
    child_code
}

/// ホットリロード: 外部面が不変の関数本体の変更だけを反映する。
fn spawn_watcher(l: &Loaded) -> std::sync::mpsc::Receiver<Program> {
    let (tx, rx) = std::sync::mpsc::channel::<Program>();
    spawn_watcher_with(l, false, move |p, _| tx.send(p).is_ok());
    rx
}

/// 監視スレッドを起こす。反映できる変更があれば、再構築した `Program` と利用者の定義の添字を `send` に渡す (false が返ったら終わる)。
/// `allow_add` (VM) のときは、新しい `fn` の追加 (名前が増えるだけで、ほかの定義の集合は同じ) も即時に反映する。
fn spawn_watcher_with(l: &Loaded, allow_add: bool, send: impl Fn(Program, Vec<usize>) -> bool + Send + 'static) {
    let mut std_defs: Vec<Def> = vec![];
    for s in &l.std {
        std_defs.extend(s.defs.clone());
    }
    let mut dep_defs: Vec<Def> = vec![];
    for dp in &l.deps {
        for s in &dp.sources {
            dep_defs.extend(s.defs.clone());
        }
    }
    let srcroot = norm(&l.pkg.root.join("src"));
    struct W {
        path: String,
        lines: Vec<String>,
        defs: Vec<Def>,
        mtime: Option<std::time::SystemTime>,
    }
    let mut ws: Vec<W> = l
        .pkg
        .sources
        .iter()
        .filter(|s| !s.is_test)
        .map(|s| W {
            path: s.path.clone(),
            lines: s.lines.clone(),
            defs: s.defs.clone(),
            // 基準の時刻は持たずに始める。読み込みから監視を始めるまでの間に書き換わった変更も、
            // 最初の見回りで中身を比べて拾う (中身が同じなら何もしない)。
            mtime: None,
        })
        .collect();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(200));
        let mut changed = false;
        let mut restart = false;
        for w in ws.iter_mut() {
            let m = fs::metadata(&w.path).and_then(|m| m.modified()).ok();
            if m == w.mtime {
                continue;
            }
            w.mtime = m;
            let new = Source::load(&w.path, &srcroot);
            if new.error.is_none() && new.lines == w.lines {
                continue;
            }
            // `.ksnh` のコメントだけの編集では再読み込みしない (`.ksn` が変わらない)。
            if new.error.is_none() && w.path.ends_with(".ksnh") && crate::ksnh::strip(&new.text) == crate::ksnh::strip(&w.lines.join("\n")) {
                w.lines = new.lines.clone();
                w.defs = new.defs.clone();
                continue;
            }
            if let Some(e) = &new.error {
                eprintln!("hot reload: {}: {} (kept old code)", rel(&w.path), e.msg);
                continue;
            }
            let old: HashMap<&str, &Def> = w.defs.iter().filter(|d| d.kw != "import").map(|d| (d.name.as_str(), d)).collect();
            let cur: HashMap<&str, &Def> = new.defs.iter().filter(|d| d.kw != "import").map(|d| (d.name.as_str(), d)).collect();
            let mut same_names: Vec<&&str> = old.keys().collect();
            same_names.sort();
            let mut cur_names: Vec<&&str> = cur.keys().collect();
            cur_names.sort();
            let mut added = false;
            if same_names != cur_names {
                let only_fn_added = allow_add
                    && old.keys().all(|k| cur.contains_key(k))
                    && cur.iter().filter(|(k, _)| !old.contains_key(*k)).all(|(_, d)| d.kw == "fn" && d.generics.is_empty() && d.body.is_some());
                if !only_fn_added {
                    restart = true;
                    continue;
                }
                added = true;
            }
            let mut ok = true;
            for (n, d) in &cur {
                let Some(o) = old.get(n) else { continue };
                if d.kw == "fn" {
                    if d.header != o.header || !d.generics.is_empty() {
                        ok = false;
                    } else if d.body.is_some() {
                        changed = true;
                    }
                } else if matches!(d.kw.as_str(), "type" | "enum" | "trait" | "const" | "static" | "impl") {
                    let a = &new.lines[d.line.min(new.lines.len())..d.end_line.max(d.line).min(new.lines.len())];
                    let b = &w.lines[o.line.min(w.lines.len())..o.end_line.max(o.line).min(w.lines.len())];
                    if d.header != o.header || a != b {
                        ok = false;
                    }
                }
            }
            if !ok {
                restart = true;
                continue;
            }
            if added {
                changed = true;
            }
            w.lines = new.lines.clone();
            w.defs = new.defs.clone();
        }
        if restart {
            eprintln!("hot reload: header/type change, restart required");
        }
        if changed {
            let mut prog = empty_program();
            for d in &std_defs {
                prog.add_def(d.clone());
            }
            let n_std = prog.defs.len();
            for d in &dep_defs {
                prog.add_def(d.clone());
            }
            let mut user = vec![];
            let u0 = prog.defs.len();
            for w in &ws {
                for d in &w.defs {
                    user.push(prog.defs.len());
                    prog.add_def(d.clone());
                }
            }
            user.extend(prog.synthetic_since(u0));
            crate::enum_named::run(&mut prog);
            crate::derive_json::expand(&mut prog, n_std, &mut user);
            crate::derive_variants::expand(&mut prog, n_std, &mut user);
            crate::infer::run(&mut prog);
            crate::infer::annotate_int_lits(&mut prog, &user);
            crate::infer::annotate_owned_drops(&mut prog, &user);
            if !send(prog, user) {
                return;
            }
        }
    });
}

/// 1 テストの実行結果。`--json` 時に JSON 化して出力する。
#[derive(Clone)]
struct TestResult {
    name: String,
    ok: bool,
    failure: Option<String>,
}

fn cmd_test(args: &[String]) -> i32 {
    // `ksn test --debug [--json] <テスト名>`: そのテスト 1 つをデバッガの下で走らせる (debug.rs)
    if args.iter().any(|a| a == "--debug") {
        let name = args.iter().find(|a| !a.starts_with("--"));
        let Some(name) = name else {
            eprintln!("usage: ksn test --debug [--json] <test FQN>");
            return 2;
        };
        let mut dargs: Vec<String> = args.iter().filter(|a| *a == "--json" || *a == "--engine=tree" || *a == "--engine=vm").cloned().collect();
        dargs.extend(["--test".to_string(), name.clone()]);
        return crate::debug::cmd_debug(&dargs);
    }
    let (use_vm, cmp, explicit, args) = match take_engine(args) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("ksn: {}", e);
            return 2;
        }
    };
    if let Some(msg) = unknown_flag(&args, &["--both", "--json", "--native-required", "--doc"], false) {
        eprintln!("{}", msg);
        return 2;
    }
    let mut both = false;
    let mut doc_only = false;
    let mut native_required = false;
    let mut json = false;
    let mut prefix: Option<String> = None;
    for a in &args {
        match a.as_str() {
            "--both" => both = true,
            "--native-required" => native_required = true,
            "--doc" => doc_only = true,
            "--json" => json = true,
            _ => prefix = Some(a.clone()),
        }
    }
    let mut rep = Report::new(false);
    let root = match find_root() {
        Ok(r) => r,
        Err(e) => {
            rep.add(&e.code, &e.msg, None, 1, 1, true);
            rep.flush();
            return 1;
        }
    };
    let (l, prog, user) = match full_check_with_examples(&root, &mut rep) {
        Ok(x) => x,
        Err(e) => {
            rep.add(&e.code, &e.msg, None, 1, 1, true);
            rep.flush();
            return 1;
        }
    };
    if rep.fatal() {
        rep.flush();
        return 1;
    }
    rep.flush();
    if native_required && !both {
        eprintln!("ksn: `ksn test --native-required` needs `--both` (it checks the native build of each test)");
        return 2;
    }
    if doc_only {
        // `--doc`: `src/` の `///` のコード例 (tests/ の仮想ファイル doc_<番号>.ksn) だけを走らせる (3.2)。
        prefix = Some(format!("{}.tests.doc_", l.pkg.name));
    }
    let drop_forced = has_user_drop(&l, prog.as_ref().unwrap(), &user);
    let prog = Rc::new(prog.unwrap());
    // `--both` のネイティブ側は依存パッケージの型・関数も下ろす (`build` と同じ。`user` だけだと依存の型が
    // 「段階 1 の対象外」になってバンドルへ退避する)。
    let dep_files: std::collections::HashSet<&str> = l.deps.iter().flat_map(|dp| dp.sources.iter().map(|s| s.path.as_str())).collect();
    let mut user_nat: Vec<usize> = user.iter().copied().collect();
    user_nat.extend((0..prog.defs.len()).filter(|&i| dep_files.contains(prog.defs[i].file.as_str())));
    // `--both` の LLVM 側の実行ファイルにも `[native]` の C のライブラリをリンクする (3.8)。
    let nat_args = crate::project::native_libs(&l.pkg.manifest).link_args(&l.pkg.root);
    let mut tests: Vec<usize> = user
        .iter()
        .copied()
        .filter(|&i| prog.defs[i].kw == "test" && prefix.as_ref().map_or(true, |p| prog.defs[i].name.starts_with(p.as_str())))
        .collect();
    tests.sort_by(|&a, &b| prog.defs[a].name.cmp(&prog.defs[b].name));
    let mut failed = 0;
    let mut outcomes: Vec<TestResult> = vec![];
    let (mut n_llvm, mut n_bundle) = (0, 0);
    let (mut n_vm, mut n_vm_skipped) = (0, 0);
    // R5: 自動の範囲は下ろしの前に足す (範囲の表は下ろしの定数)。
    let mut tmp = TestTmp::new();
    if let Some(t) = &tmp {
        crate::allow_scope::add_test_scope(&t.root.display().to_string());
    }
    // R7: `ksn test` のネイティブにも G14 を掛ける。表は R5 の自動の範囲を足した後で作る。
    let test_confine = confine_target(crate::kir_llvm::host_target()).then(|| crate::confine::render(&confine_plan(&l, true)));
    let vm_lowered = if use_vm || drop_forced { Some(crate::vm::lower_tests(&prog, &user, &tests)) } else { None };
    for ti in &tests {
        if let Some(t) = &mut tmp {
            t.next();
        }
        let name = prog.defs[*ti].name.clone();
        let mut results: Vec<Option<String>> = vec![];
        let mut names: Vec<&str> = vec![];
        let mut vm_note = String::new();
        let vm_result = if use_vm || drop_forced {
            match crate::vm::run_test(&prog, vm_lowered.as_ref().unwrap(), *ti) {
                Ok(r) => Some(r),
                Err(why) if drop_forced => {
                    failed += 1;
                    let msg = format!("this package has a hand-written `core.ops.Drop`, which only the KIR engine runs, but the test does not lower to KIR: {}", first_line(&why));
                    if !json {
                        println!("test {} ... FAILED: {}", name, msg);
                    }
                    outcomes.push(TestResult { name: name.clone(), ok: false, failure: Some(msg) });
                    continue;
                }
                // `--engine=vm` (比べる `both` を除く) は退避しない: そのテストを失敗にする。
                Err(why) if explicit && !cmp => {
                    failed += 1;
                    let msg = vm_strict_msg(&why);
                    if !json {
                        println!("test {} ... FAILED: {}", name, msg);
                    }
                    outcomes.push(TestResult { name: name.clone(), ok: false, failure: Some(msg) });
                    continue;
                }
                Err(why) => {
                    eprintln!("test {}: {}", name, vm_fallback_msg(&why));
                    vm_note = format!("vm skipped: {}", first_line(&why));
                    None
                }
            }
        } else {
            None
        };
        // 木走査は、VM を使わない・VM が退避した・`--engine=both` のときに走らせる (比べるときは木走査が先)。
        if vm_result.is_none() || cmp {
            results.push(tree_test_result(&prog, *ti).map(|m| crate::diag::escape_cap(m.as_bytes())));
            names.push("tree");
        }
        if let Some(r) = vm_result {
            results.push(r.map(|m| crate::diag::escape_cap(m.as_bytes())));
            names.push("vm");
            if cmp {
                n_vm += 1;
            }
        } else if cmp {
            n_vm_skipped += 1;
        }
        // `--both` の相手は、KIR に下ろせればその LLVM の実行ファイル。下ろせない・clang が無いときは、
        // 理由を出してバンドル (インタプリタ同梱) で走らせる。
        let mut other = "";
        let mut label = String::new();
        // `--native-required`: ネイティブのビルドが飛ばされた (バンドルへ退避する) テストは、退避して走らせずに失敗にする。
        let mut strict_fail: Option<String> = None;
        if both {
            // ネイティブ側も新しい一時ディレクトリで走らせる (VM 側が残したファイルを見せない)。
            if let Some(t) = &mut tmp {
                t.next();
            }
            match build_llvm_test(&root, &prog, &user_nat, *ti, &nat_args, test_confine.as_deref()) {
                Ok(exe) => {
                    results.push(run_native_test(&root, &exe));
                    other = "llvm";
                    label = "both: llvm".into();
                }
                // 出した IR の検査の違反 (E9042) は処理系の不具合: `ksn build` と同じく、バンドルへ退避せずに失敗にする。
                Err(why_llvm) if why_llvm.starts_with("E9042") => {
                    strict_fail = Some(why_llvm.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" / "));
                }
                Err(why_llvm) if native_required => {
                    let one_line = why_llvm.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" / ");
                    strict_fail = Some(format!("native build required, but it was skipped: {}", user_reason_text(&one_line)));
                }
                Err(why_llvm) => {
                    results.push(run_in_bundle(&root, &name, &l));
                    other = "bundle";
                    label = format!("both: bundle (llvm skipped: {})", first_line(&why_llvm));
                }
            }
        }
        if let Some(msg) = strict_fail {
            if !json {
                println!("test {} ... FAILED: {}", name, msg);
            }
            failed += 1;
            outcomes.push(TestResult { name: name.clone(), ok: false, failure: Some(msg) });
            continue;
        }
        if !other.is_empty() {
            names.push(other);
        }
        if !vm_note.is_empty() && cmp {
            label = if label.is_empty() { vm_note.clone() } else { format!("{}; {}", label, vm_note) };
        }
        let suffix = if label.is_empty() { String::new() } else { format!(" ({})", label) };
        match other {
            "llvm" => n_llvm += 1,
            "bundle" => n_bundle += 1,
            _ => {}
        }
        let disagree = results.len() > 1 && results[1..].iter().any(|r| backends_disagree(&results[0], r));
        let failed_here = disagree || !results.iter().all(|r| r.is_none());
        let failure: Option<String> = if disagree {
            let who = if cmp { names.join(", ") } else { format!("interpreter and {}", other) };
            Some(format!("{} disagree: {}", who, py_opt_list(&results)))
        } else {
            results.iter().flatten().next().cloned()
        };
        if failed_here {
            failed += 1;
        }
        outcomes.push(TestResult { name: name.clone(), ok: !failed_here, failure: failure.clone() });
        if !json {
            match &failure {
                None => println!("test {} ... ok{}", name, suffix),
                Some(m) => println!("test {} ... FAILED: {}{}", name, m, suffix),
            }
        }
    }
    if json {
        let jr = serde_json::json!({
            "passed": tests.len() - failed,
            "failed": failed,
            "tests": outcomes
                .iter()
                .map(|o| serde_json::json!({ "name": o.name.clone(), "ok": o.ok, "failure": o.failure.as_deref() }))
                .collect::<Vec<_>>()
        });
        println!("{}", serde_json::to_string(&jr).unwrap());
    } else {
        println!("\n{} passed; {} failed", tests.len() - failed, failed);
        if both {
            println!("compared with: llvm {}, bundle fallback {}", n_llvm, n_bundle);
        }
        if cmp {
            println!("compared tree walker with vm: {} (vm skipped {})", n_vm, n_vm_skipped);
        }
    }
    if failed > 0 { 1 } else { 0 }
}

/// R5: `ksn test` の一時ディレクトリ (細分化 4.6)。実行ごとの根を 0700 で作り、試験ごとにその下の新しいディレクトリを
/// TMPDIR に置く (子のネイティブの試験にも渡る)。範囲に足すのは根: VM は試験をまとめて 1 回下ろし、範囲の表は下ろしの定数なので
/// 試験ごとに変えられない。前の試験のディレクトリは次の試験の前に消すので、試験から見えるのは自分のものだけになる。
struct TestTmp {
    root: PathBuf,
    cur: Option<PathBuf>,
    n: usize,
    old: Option<std::ffi::OsString>,
}

impl TestTmp {
    fn new() -> Option<TestTmp> {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        let root = std::env::temp_dir().join(format!("ksn-test-{}-{}", std::process::id(), nanos));
        let mut b = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        if let Err(e) = b.create(&root) {
            eprintln!("ksn: cannot create the temporary directory for tests ({}): {}", root.display(), e);
            return None;
        }
        let root = std::fs::canonicalize(&root).unwrap_or(root);
        Some(TestTmp { root, cur: None, n: 0, old: std::env::var_os("TMPDIR") })
    }

    fn next(&mut self) {
        if let Some(c) = self.cur.take() {
            let _ = std::fs::remove_dir_all(c);
        }
        self.n += 1;
        let d = self.root.join(self.n.to_string());
        if std::fs::create_dir(&d).is_ok() {
            std::env::set_var("TMPDIR", &d);
            self.cur = Some(d);
        }
    }
}

impl Drop for TestTmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
        match &self.old {
            Some(v) => std::env::set_var("TMPDIR", v),
            None => std::env::remove_var("TMPDIR"),
        }
    }
}

/// `?` が Err/None で本体を終えたテストの目印 (VM・ネイティブの下ろしが panic の文言に使う。表示は `tree_test_result` の文言に置き換える)。

/// 木走査でテスト `ti` を走らせた結果 (`None` = 成功)。本体の `?` が Err/None で終わったら失敗 (`returned Err(..)` / `returned None`)。
fn tree_test_result(prog: &Rc<Program>, ti: usize) -> Option<String> {
    let mut it = Interp::new(prog.clone());
    // 試験の本体も 1 回目の呼び出しと数える (VM・ネイティブと同じ深さで 102 になる)。
    it.depth = 1;
    let r = it.call_body(ti);
    use std::io::Write;
    let _ = it.out.flush();
    match r {
        Err(Ctl::Panic(m)) => Some(m),
        Err(Ctl::Exit(c)) => Some(format!("exit({})", c)),
        Ok(v) => match crate::value::dr(&v) {
            crate::value::Val::Enum(e) if e.en == "Result" && e.var == "Err" => Some(format!("returned Err({})", it.debug_str(&e.pl[0]).unwrap_or_default())),
            crate::value::Val::Enum(e) if e.en == "Option" && e.var == "None" => Some("returned None".to_string()),
            _ => None,
        },
        _ => None,
    }
}

/// 理由の最初の行 (前後の空白を除く)。
fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or("").trim()
}

/// 成否が違う、または両方失敗でも理由の分類が違えば不一致。
fn backends_disagree(a: &Option<String>, b: &Option<String>) -> bool {
    match (a, b) {
        (None, None) => false,
        (Some(a), Some(b)) => fail_class(a) != fail_class(b),
        _ => true,
    }
}

/// 失敗理由を、バックエンドの文言の違いによらない分類にする。
/// インタプリタは `attempt to add with overflow` / `assertion failed: left: .., right: ..`、機械語は
/// `arithmetic overflow` / `assertion failed` と書く。文言を揃えずに分類で比べる (組み込みの文言を各所で変えるより小さい)。
fn fail_class(msg: &str) -> String {
    let m = msg.trim().trim_start_matches("panic: ");
    if let Some(c) = m.strip_prefix("exit(").and_then(|r| r.strip_suffix(')')).or_else(|| m.strip_prefix("exit ")) {
        return format!("exit {}", c);
    }
    let kind = if m.contains("overflow") {
        "overflow"
    } else if m.contains("assertion failed") {
        "assert"
    } else if m.contains("unwrap") || m.contains("expect") {
        "unwrap"
    } else if m.contains("by zero") || m.contains("divisor of zero") {
        "divide"
    } else if m.contains("out of bounds") {
        "index"
    } else {
        "other"
    };
    kind.to_string()
}

fn py_opt_list(rs: &[Option<String>]) -> String {
    format!(
        "[{}]",
        rs.iter().map(|r| r.as_ref().map_or("None".to_string(), |s| py_repr(s))).collect::<Vec<_>>().join(", ")
    )
}

fn exe_name() -> &'static str {
    if cfg!(windows) { "ksn.exe" } else { "ksn" }
}

fn run_in_bundle(root: &Path, fqn: &str, l: &Loaded) -> Option<String> {
    let bdir = root.join("target").join("debug");
    // 既存のバンドルは、今のキー (ksn 本体・ソース) で作られたものだけ使う。
    // 存在だけで判定すると、ソースや ksn を変えても古いバンドルで走ってしまう。
    // 鍵は `cmd_build(&[])` が `BUILD_STAMP` に書くものと同じ (既定の backend は llvm)。
    let want = build_key(l, false, "host", "llvm", &trust_gate_none());
    let fresh = fs::read_to_string(bdir.join(BUILD_STAMP)).map_or(false, |s| s.trim() == want);
    if !(fresh && bdir.join(exe_name()).exists()) && cmd_build(&[], Some(l)) != 0 {
        return Some("build failed".into());
    }
    let r = std::process::Command::new(bdir.join(exe_name()))
        .args(["_exec", "--test", fqn])
        .env("KSN_STDLIB", bdir.join("stdlib"))
        .current_dir(bdir.join("pkg"))
        .output();
    match r {
        Ok(o) if o.status.success() => None,
        Ok(o) => {
            let e = String::from_utf8_lossy(&o.stderr).trim().to_string();
            Some(if e.is_empty() { format!("exit {}", o.status.code().unwrap_or(-1)) } else { e })
        }
        Err(e) => Some(e.to_string()),
    }
}

/// 機械語のテストを 1 プロセスで走らせる。インタプリタと同じ形 (成功は None、失敗は理由) で返す。
fn run_native_test(root: &Path, exe: &Path) -> Option<String> {
    match std::process::Command::new(exe).current_dir(root).output() {
        Ok(o) if o.status.success() => None,
        // 102 は stack 超過 (機械語は stderr に `stack overflow` と書く)。木走査は `Exit(102)` なので、終了の種類で比べる。
        Ok(o) if o.status.code() == Some(102) => Some("exit(102)".into()),
        Ok(o) => {
            let e = String::from_utf8_lossy(&o.stderr).trim().to_string();
            Some(if e.is_empty() { format!("exit {}", o.status.code().unwrap_or(-1)) } else { e })
        }
        Err(e) => Some(e.to_string()),
    }
}

// ------------------------------------------------------------ get / sig / refs / rename
struct Everything {
    l: Loaded,
}

impl Everything {
    fn sources(&self) -> Vec<&Source> {
        let mut out: Vec<&Source> = self.l.pkg.sources.iter().collect();
        for dp in &self.l.deps {
            out.extend(dp.sources.iter());
        }
        out.extend(self.l.std.iter());
        out
    }
}

fn load_everything() -> Result<Everything, ProjectError> {
    let root = find_root()?;
    let l = load_all(&root)?;
    Ok(Everything { l })
}

pub(crate) enum Found<'a> {
    Def(&'a Def, &'a Source),
    #[allow(dead_code)]
    Line(&'a Source, usize),
}

pub(crate) fn find_def<'a>(srcs: &[&'a Source], fqn: &str) -> Option<Found<'a>> {
    for s in srcs {
        for d in &s.defs {
            // 行 0 の定義は字面に無い (区別型の `new`・`get`)。下の分岐で型の定義に案内する。
            if d.line > 0 && d.name == fqn && matches!(d.kw.as_str(), "fn" | "type" | "enum" | "trait" | "test" | "const" | "static" | "extern") {
                return Some(Found::Def(d, s));
            }
        }
    }
    let (head, last) = fqn.rsplit_once('.')?;
    for s in srcs {
        for d in &s.defs {
            if d.name == head {
                match d.kw.as_str() {
                    "type" if d.distinct => {
                        if matches!(last, "new" | "get") {
                            return Some(Found::Def(d, s));
                        }
                    }
                    "type" => {
                        if let Some(k) = d.fields.iter().position(|f| f.0 == last) {
                            return Some(Found::Line(s, d.line + 1 + k));
                        }
                    }
                    "enum" => {
                        if let Some(k) = d.variants.iter().position(|f| f.0 == last) {
                            return Some(Found::Line(s, d.variant_line(k)));
                        }
                    }
                    "trait" => {
                        if let Some(k) = d.methods.iter().position(|m| m == last) {
                            return Some(Found::Line(s, d.line + 1 + k));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    None
}

pub(crate) fn def_start(s: &Source, d: &Def) -> usize {
    let mut i = d.line.saturating_sub(1);
    while i > 0 && s.lines[i - 1].starts_with("//") {
        i -= 1;
    }
    i
}

fn derived_impls(d: &Def) -> Option<String> {
    if !matches!(d.kw.as_str(), "type" | "enum") || d.derive.is_empty() {
        return None;
    }
    let n = &d.name;
    let mut out: Vec<String> = vec![];
    for tr in &d.derive {
        match tr.as_str() {
            "Copy" => out.push(format!("impl core.ops.Copy for {}", n)),
            "Eq" => out.push(format!("impl core.cmp.Eq for {}", n)),
            "Clone" => {
                out.push(format!(
                    "impl core.ops.Clone for {0}\nfn {0}.clone(self: &{0}) -> {0} uses [] panics never impls core.ops.Clone",
                    n
                ));
                if d.kw == "type" {
                    out.push(format!(
                        "    {} {{ {} }}",
                        n,
                        d.fields.iter().map(|f| format!("{0}: self.{0}.clone()", f.0)).collect::<Vec<_>>().join(", ")
                    ));
                } else {
                    out.push("    // clone each variant payload".into());
                }
                out.push(format!("end {}.clone", n));
            }
            "TryClone" => {
                out.push(format!(
                    "impl alloc.alloc.TryClone for {0}\nfn {0}.try_clone(self: &{0}) -> Result<{0}, alloc.alloc.AllocError> uses [alloc] panics never impls alloc.alloc.TryClone",
                    n
                ));
                if d.kw == "type" {
                    out.push(format!(
                        "    Ok({} {{ {} }})",
                        n,
                        d.fields.iter().map(|f| format!("{0}: self.{0}.try_clone()?", f.0)).collect::<Vec<_>>().join(", ")
                    ));
                } else {
                    out.push("    // try_clone each variant payload, propagating the error with `?`".into());
                }
                out.push(format!("end {}.try_clone", n));
            }
            "PartialEq" => {
                out.push(format!(
                    "impl core.cmp.PartialEq<{0}> for {0}\nfn {0}.eq(self: &{0}, other: &{0}) -> bool uses [] panics never impls core.cmp.PartialEq<{0}>",
                    n
                ));
                if d.kw == "type" {
                    out.push(format!(
                        "    {}",
                        d.fields.iter().map(|f| format!("self.{0} == other.{0}", f.0)).collect::<Vec<_>>().join(" && ")
                    ));
                } else {
                    out.push("    // equal variants with equal payloads".into());
                }
                out.push(format!("end {}.eq", n));
            }
            "From" => {
                // `?` が包むバリアントを、ペイロードの型ごとに 1 行で示す (4.1)。同じ型を持つバリアントが複数あると曖昧 (E2049)。
                out.push(format!("// derive From for {}: `e?` with `e: Result<_, E1>` wraps the error as the variant", n));
                let keyed: Vec<(String, &String)> = d
                    .variants
                    .iter()
                    .filter(|(_, pl)| pl.len() == 1)
                    .map(|(vn, pl)| (crate::types::from_v(&pl[0], &std::collections::HashSet::new()).show(), vn))
                    .collect();
                for (ty, vn) in &keyed {
                    let same: Vec<&str> = keyed.iter().filter(|(t, _)| t == ty).map(|(_, v)| v.as_str()).collect();
                    if same.len() > 1 {
                        out.push(format!("//     E1 = {}  =>  ambiguous ({}): `?` is an error, use map_err", ty, same.join(", ")));
                    } else {
                        out.push(format!("//     E1 = {}  =>  {}.{}(error)", ty, n, vn));
                    }
                }
            }
            "Drop" => {
                out.push(format!(
                    "impl core.ops.Drop for {0}\nfn {0}.drop(self: &mut {0}) -> () uses [] panics never impls core.ops.Drop",
                    n
                ));
                out.push("    // built in: an iterative drop whose depth does not depend on the shape of the value".into());
                out.push("    // (the Box<Self> children go onto a work list kept in the freed parents; no allocation, no recursion)".into());
                out.push(format!("end {}.drop", n));
            }
            "ToJson" | "FromJson" => out.push(format!("// {}: expanded to ordinary Kasane code (see below)", tr)),
            other => out.push(format!("// {}: built-in derived implementation for {}", other, n)),
        }
        out.push(String::new());
    }
    Some(out.join("\n").trim_end().to_string())
}

fn cmd_get(args: &[String]) -> i32 {
    if let Some(msg) = unknown_flag(args, &["--derived"], false) {
        eprintln!("{}", msg);
        return 2;
    }
    let derived = args.iter().any(|a| a == "--derived");
    let Some(fqn) = args.iter().find(|a| !a.starts_with("--")) else {
        eprintln!("ksn: usage: ksn get [--derived] <FQN>");
        return 2;
    };
    let ev = match load_everything() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let srcs = ev.sources();
    match find_def(&srcs, fqn) {
        None => {
            eprintln!("ksn: {} not found", fqn);
            1
        }
        Some(Found::Line(s, ln)) => {
            println!("{}", crate::lexrules::visible(&s.lines[ln - 1]));
            0
        }
        Some(Found::Def(d, s)) => {
            if derived {
                match derived_impls(d) {
                    Some(o) => {
                        println!("{}", o);
                        if d.derive.iter().any(|x| x == "ToJson" || x == "FromJson") {
                            let (prog, _) = build_program(&ev.l);
                            match crate::derive_json::text_for(&prog, d) {
                                Ok(t) => println!("\n{}", t.trim_end()),
                                Err(m) => println!("\n// cannot expand: {}", m),
                            }
                        }
                    }
                    None => {
                        eprintln!("ksn: {} has no derive", fqn);
                        return 1;
                    }
                }
                return 0;
            }
            let start = def_start(s, d);
            let end = if d.end_line > 0 { d.end_line } else { d.line };
            println!("{}", crate::lexrules::visible(&s.lines[start..end].join("\n")));
            0
        }
    }
}

/// `ksn context <FQN>`: 定義全体と、そこから参照される定義の署名 (型は全体) を出力する。
/// 小さな文脈で 1 つの定義を読み書きするための表示。
///
/// 対象はそのままの FQN のほか、`std.*` の短縮名 (`std.vec.Vec` → `alloc.vec.Vec`) と、
/// 末尾の名前が一意な短い名前 (`Vec` → `alloc.vec.Vec`) も受け付ける。
fn cmd_context(args: &[String]) -> i32 {
    if let Some(msg) = unknown_flag(args, &[], false) {
        eprintln!("{}", msg);
        return 2;
    }
    let Some(fqn) = args.first() else {
        eprintln!("ksn: usage: ksn context <FQN>");
        return 2;
    };
    let ev = match load_everything() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let srcs = ev.sources();
    let known = Known::of(&srcs);
    let resolved = context_target(&known, fqn);
    let Some(resolved) = resolved else {
        eprintln!("ksn: {} not found", fqn);
        return 1;
    };
    let Some(Found::Def(d, s)) = find_def(&srcs, &resolved) else {
        eprintln!("ksn: {} not found", fqn);
        return 1;
    };
    let start = def_start(s, d);
    let end = if d.end_line > 0 { d.end_line } else { d.line };
    let text = s.lines[start..end].join("\n");
    println!("// target: {}", d.name);
    println!("{}", crate::lexrules::visible(&text));

    // この型の `pub` メソッドの署名と、この型を対象とする `impl` の署名。
    let mut methods: Vec<String> = vec![];
    let mut impls: Vec<String> = vec![];
    let prefix = format!("{}.", resolved);
    for s2 in &srcs {
        for d2 in &s2.defs {
            if d2.kw == "fn"
                && d2.name.starts_with(&prefix)
                && header_is_pub(&d2.header)
            {
                methods.push(d2.header.clone());
            } else if d2.kw == "impl" && impl_target(&d2.impl_for) == d.name {
                impls.push(d2.header.clone());
            }
        }
    }
    methods.sort();
    methods.dedup();
    impls.sort();
    impls.dedup();
    if !methods.is_empty() {
        println!();
        println!("// methods");
        for m in methods {
            println!("{}", m);
        }
    }
    if !impls.is_empty() {
        println!();
        println!("// trait impls");
        for i in impls {
            println!("{}", i);
        }
    }
    let mut refs: Vec<(String, String)> = vec![];
    for s2 in &srcs {
        for d2 in &s2.defs {
            if d2.name == d.name || !matches!(d2.kw.as_str(), "fn" | "type" | "enum" | "trait" | "const" | "static") {
                continue;
            }
            if d2.kw == "fn" && d2.name.contains('.') && !fqn_occurs(&text, &d2.name, false) {
                continue;
            }
            if d2.kw != "fn" && !fqn_occurs(&text, &d2.name, false) {
                continue;
            }
            let shown = if d2.kw == "fn" || d2.kw == "const" || d2.kw == "static" {
                d2.header.clone()
            } else {
                let st = def_start(s2, d2);
                let en = if d2.end_line > 0 { d2.end_line } else { d2.line };
                s2.lines[st..en].join("\n")
            };
            refs.push((d2.name.clone(), shown));
        }
    }
    refs.sort();
    refs.dedup();
    if !refs.is_empty() {
        println!();
        println!("// referenced definitions (signatures)");
        for (_, shown) in refs {
            println!("{}", shown);
        }
    }
    0
}

/// `ksn context` の対象名を FQN に解決する。
/// そのままの FQN、`std.*` → `alloc.*` の短縮名、末尾の名前が一意な短い名前の順に試す。
fn context_target(known: &Known, fqn: &str) -> Option<String> {
    if known.fqns.contains(fqn) {
        return Some(fqn.to_string());
    }
    if let Some(alloc) = std_to_alloc(fqn) {
        if known.fqns.contains(alloc) {
            return Some(alloc.to_string());
        }
    }
    if !fqn.contains('.') {
        return known.short.get(fqn).cloned();
    }
    None
}

fn cmd_sig(args: &[String]) -> i32 {
    if let Some(msg) = unknown_flag(args, &[], false) {
        eprintln!("{}", msg);
        return 2;
    }
    let Some(fqn) = args.first() else {
        eprintln!("ksn: usage: ksn sig <FQN>");
        return 2;
    };
    let ev = match load_everything() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    match find_def(&ev.sources(), fqn) {
        None => {
            eprintln!("ksn: {} not found", fqn);
            1
        }
        Some(Found::Line(s, ln)) => {
            println!("{}", s.lines[ln - 1]);
            0
        }
        Some(Found::Def(d, _)) => {
            println!("{}", d.header);
            0
        }
    }
}

/// `build_program` が定義を登録した順 (標準ライブラリ → 依存 → 本体) に、文書化する定義を対応づける。
/// 戻り値は (標準ライブラリの定義, 本体の定義)。
fn doc_items<'a>(l: &'a Loaded, prog: &'a Program) -> (Vec<crate::doc::Item<'a>>, Vec<crate::doc::Item<'a>>) {
    let mut std_items = vec![];
    let mut pkg_items = vec![];
    let mut k = 0;
    // 字面に無い定義 (区別型・範囲型の `new` `get` など。行 0) は定義の間に挟まって登録されるので読み飛ばす。
    let mut next = |k: &mut usize| {
        while prog.defs.get(*k).is_some_and(|d| d.line == 0) {
            *k += 1;
        }
        let i = *k;
        *k += 1;
        i
    };
    for s in &l.std {
        for _ in &s.defs {
            std_items.push(crate::doc::Item { d: &prog.defs[next(&mut k)], lines: &s.lines });
        }
    }
    for dp in &l.deps {
        for s in &dp.sources {
            for _ in &s.defs {
                next(&mut k);
            }
        }
    }
    for s in &l.pkg.sources {
        for _ in &s.defs {
            pkg_items.push(crate::doc::Item { d: &prog.defs[next(&mut k)], lines: &s.lines });
        }
    }
    (std_items, pkg_items)
}

/// `ksn index [--std]`: LLM 向けの索引。1 定義 1 行の JSON (FQN のバイト順)。仕様 7 章。
/// `ksn unsafe [--json]`: パッケージと依存の unsafe の使用の一覧 (読み出し専用)。
fn cmd_unsafe(args: &[String]) -> i32 {
    if args.iter().any(|a| a != "--json") {
        eprintln!("ksn: usage: ksn unsafe [--json]");
        return 2;
    }
    let root = match find_root() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let l = match load_all(&root) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    crate::unsafe_report::report(&l.pkg, &l.deps, !args.is_empty())
}

fn cmd_index(args: &[String]) -> i32 {
    for a in args {
        if a != "--std" {
            eprintln!("ksn: usage: ksn index [--std]");
            return 2;
        }
    }
    let with_std = args.iter().any(|a| a == "--std");
    let root = match find_root() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let l = match load_all(&root) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let (prog, _) = build_program(&l);
    let (std_items, pkg_items) = doc_items(&l, &prog);
    let mut module_docs = std::collections::BTreeMap::new();
    let mut srcs: Vec<&crate::project::Source> = l.pkg.sources.iter().collect();
    if with_std {
        srcs.extend(l.std.iter());
    }
    for s in srcs {
        if let Some(md) = crate::doclink::module_doc(&s.lines) {
            module_docs.insert(s.module.clone(), (rel(&s.path), s.lines.len(), md));
        }
    }
    let mut items = pkg_items;
    if with_std {
        items.extend(std_items);
    }
    for line in crate::doc::index(&items, &module_docs) {
        println!("{}", line);
    }
    0
}

/// `ksn doc [--std] [--private]`: 静的 HTML の API ドキュメントを `target/doc/` に生成する (生成器は doc.rs)。
fn cmd_doc(args: &[String]) -> i32 {
    for a in args {
        if a != "--std" && a != "--private" {
            eprintln!("ksn: usage: ksn doc [--std] [--private]");
            return 2;
        }
    }
    let std_only = args.iter().any(|a| a == "--std");
    let private = args.iter().any(|a| a == "--private");
    let root = match find_root() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let l = match load_all(&root) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let (prog, _) = build_program(&l);
    let (std_items, pkg_items) = doc_items(&l, &prog);
    // ``[`FQN`]`` は読み込んだ全定義に対して解決する。解決しないものはページを書かずに失敗する (E1125、3.2)。
    let known = crate::doclink::Known::of_loaded(&l);
    let doc_sources: Vec<&crate::project::Source> = if std_only { l.std.iter().collect() } else { l.pkg.sources.iter().collect() };
    let mut bad = 0;
    for s in &doc_sources {
        for (ln, f) in crate::doclink::unresolved(&s.lines, &known) {
            eprintln!("{}:{}:1: E1125: doc link to unknown definition `{}`", rel(&s.path), ln, f);
            bad += 1;
        }
    }
    if bad > 0 {
        return 1;
    }
    let mut module_docs = std::collections::BTreeMap::new();
    for s in &doc_sources {
        if let Some(md) = crate::doclink::module_doc(&s.lines) {
            module_docs.insert(s.module.clone(), md);
        }
    }
    let out = root.join("target").join("doc");
    let std_dir = out.join("std");
    let (dir, pages) = if std_only {
        let cfg = crate::doc::Config { title: "標準ライブラリ", is_std: true, private, std_link: None, known: &known, module_docs: &module_docs };
        (std_dir, crate::doc::generate(&std_items, &cfg))
    } else {
        let name = l.pkg.name.clone();
        let link = if std_dir.join("index.html").exists() { Some(&std_items[..]) } else { None };
        let cfg = crate::doc::Config { title: &name, is_std: false, private, std_link: link, known: &known, module_docs: &module_docs };
        (out, crate::doc::generate(&pkg_items, &cfg))
    };
    if let Err(e) = fs::create_dir_all(&dir) {
        eprintln!("ksn: cannot create {}: {}", norm(&dir), e);
        return 1;
    }
    // 古いページ (消えたモジュール) を残さない。
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            if e.path().extension().map_or(false, |x| x == "html") {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    for (f, html) in &pages {
        if let Err(e) = fs::write(dir.join(f), html) {
            eprintln!("ksn: cannot write {}: {}", f, e);
            return 1;
        }
    }
    println!("{}", norm(&dir.join("index.html")));
    0
}

/// `(?<![\w.])OLD(?![\w])(?!\.[A-Za-z_])` に一致するか。
pub(crate) fn fqn_occurs(text: &str, target: &str, tail_dot_ok: bool) -> bool {
    text.match_indices(target).any(|(i, _)| fqn_boundary(text, i, target.len(), tail_dot_ok))
}
fn fqn_boundary(text: &str, i: usize, len: usize, tail_dot_ok: bool) -> bool {
    let w = |c: char| c.is_alphanumeric() || c == '_';
    let before = text[..i].chars().next_back();
    let rest = &text[i + len..];
    let after = rest.chars().next();
    let mut second = rest.chars();
    second.next();
    before.map_or(true, |c| !(w(c) || c == '.'))
        && after.map_or(true, |c| !w(c))
        && (tail_dot_ok || !(after == Some('.') && second.next().map_or(false, |c| c.is_ascii_alphabetic() || c == '_')))
}

fn cmd_refs(args: &[String]) -> i32 {
    let Some(target) = args.first() else {
        eprintln!("ksn: usage: ksn refs <FQN>");
        return 2;
    };
    let root = match find_root() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let l = match load_all(&root) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    match crate::refactor::refs(&l, target) {
        Ok(sites) => {
            for s in sites {
                println!("{}:{}:{}: {} [{}]", rel(&s.file), s.line, s.col, s.owner, s.kind);
            }
            0
        }
        Err(m) => {
            eprintln!("ksn: {}", m);
            1
        }
    }
}

/// `ksn check` と同じ検査を走らせ、致命的な診断の一覧 ("file:line: code: message") を返す。
/// 改名の検証 (改名の前後で診断が増えないこと) に使う。
pub(crate) fn check_error_lines(root: &Path) -> Vec<String> {
    let mut rep = Report::new(false);
    if let Err(e) = full_check(root, &mut rep, false) {
        return vec![format!("{}: {}", e.code, e.msg)];
    }
    rep.items
        .iter()
        .filter(|i| i.fatal)
        .map(|i| format!("{}:{}: {}: {}", i.file.clone().unwrap_or_default(), i.line, i.code, i.message))
        .collect()
}

fn cmd_rename(args: &[String]) -> i32 {
    if let Some(msg) = unknown_flag(args, &["--dry-run"], false) {
        eprintln!("{}", msg);
        return 2;
    }
    let dry = args.iter().any(|a| a == "--dry-run");
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if pos.len() < 2 {
        eprintln!("ksn: usage: ksn rename [--dry-run] <old> <new>");
        return 2;
    }
    let (old, new) = (pos[0], pos[1]);
    let root = match find_root() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let l = match load_all(&root) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let plan = match crate::refactor::plan_rename(&l, old, new) {
        Ok(p) => p,
        Err(m) => {
            eprintln!("ksn: {}", m);
            return 1;
        }
    };
    if let Err(m) = crate::refactor::verify(&root, &plan) {
        eprintln!("ksn: {}", m);
        return 1;
    }
    for c in &plan.changes {
        match &c.old_path {
            Some(o) if *o != c.new_path => println!("move {} -> {}", rel(o), rel(&c.new_path)),
            _ => println!("update {}", rel(&c.new_path)),
        }
    }
    if let Some((p, _, _)) = &plan.manifest {
        println!("update {}", rel(p));
    }
    for n in &plan.notes {
        eprintln!("ksn: note: {}", n);
    }
    if dry {
        for c in &plan.changes {
            let diff = similar::TextDiff::from_lines(c.old_text.as_str(), c.new_text.as_str());
            let oldh = c.old_path.as_deref().map(rel).unwrap_or_default();
            print!("{}", diff.unified_diff().header(&oldh, &rel(&c.new_path)));
        }
        if let Some((p, o, n)) = &plan.manifest {
            let diff = similar::TextDiff::from_lines(o.as_str(), n.as_str());
            print!("{}", diff.unified_diff().header(&rel(p), &rel(p)));
        }
        return 0;
    }
    if let Err(m) = crate::refactor::apply(&plan) {
        eprintln!("ksn: {}", m);
        return 1;
    }
    0
}

/// `ksn strip [--check]`: `.ksnh` からコメントの行を外して、横の `.ksn` を書く (`--check` は書かず食い違いだけ報告)。
fn cmd_strip(args: &[String]) -> i32 {
    eprintln!("warning: `ksn {}` is deprecated: humans now write comments in `.ksnr` (the Rust-form input); `.ksnh`, `ksn strip` and `ksn sync` will be removed one release after `.ksnr` ships (docs/design/設計_入力言語と拡張子.md 8.1)", "strip");
    if let Some(msg) = unknown_flag(args, &["--check"], false) {
        eprintln!("{}", msg);
        return 2;
    }
    let check = args.iter().any(|a| a == "--check");
    let pkg = match find_root().and_then(|r| load_package(&r)) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let mut bad = false;
    for s in pkg.sources.iter().filter(|s| s.path.ends_with(".ksnh")) {
        let want = crate::ksnh::strip(&s.text);
        let out = format!("{}.ksn", s.path.trim_end_matches(".ksnh"));
        if s.ksn.as_deref() == Some(want.as_str()) {
            if !check {
                crate::ksnh_sync::save_base(&pkg.root, &s.module, &s.text);
            }
            continue;
        }
        if check {
            bad = true;
            println!("{}: E9050: the .ksn does not match (run `ksn strip`)", rel(&s.path));
        } else {
            fs::write(&out, &want).unwrap();
            crate::ksnh_sync::save_base(&pkg.root, &s.module, &s.text);
            println!("stripped {}", rel(&out));
        }
    }
    if bad { 1 } else { 0 }
}

/// `ksn sync [モジュール] [--drop-lost | --keep-lost] [--take ksnh|ksn]`: LLM が変えた `.ksn` の上に `.ksnh` のコメントを付け直す。
fn cmd_sync(args: &[String]) -> i32 {
    eprintln!("warning: `ksn {}` is deprecated: humans now write comments in `.ksnr` (the Rust-form input); `.ksnh`, `ksn strip` and `ksn sync` will be removed one release after `.ksnr` ships (docs/design/設計_入力言語と拡張子.md 8.1)", "sync");
    let (mut drop_lost, mut keep_lost) = (false, false);
    let mut take: Option<String> = None;
    let mut module: Option<String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--drop-lost" => drop_lost = true,
            "--keep-lost" => keep_lost = true,
            "--take" => take = it.next().cloned(),
            x if !x.starts_with("--") => module = Some(x.to_string()),
            x => {
                eprintln!("ksn: sync: unknown option {}", x);
                return 2;
            }
        }
    }
    if drop_lost && keep_lost || take.as_deref().map_or(false, |t| t != "ksnh" && t != "ksn") {
        eprintln!("ksn: sync: use at most one of --drop-lost / --keep-lost, and --take ksnh|ksn");
        return 2;
    }
    let pkg = match find_root().and_then(|r| load_package(&r)) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let mut rc = 0;
    let mut found = false;
    for s in pkg.sources.iter().filter(|s| s.path.ends_with(".ksnh")) {
        if let Some(m) = &module {
            let stem = s.path.trim_end_matches(".ksnh");
            if *m != s.module && !stem.ends_with(m.trim_end_matches(".ksnh").trim_end_matches(".ksn")) {
                continue;
            }
        }
        found = true;
        let Some(cur_l) = s.ksn.as_deref() else {
            println!("{}: the .ksn is missing; run `ksn strip`", rel(&s.path));
            rc = 1;
            continue;
        };
        let base = crate::ksnh_sync::load_base(&pkg.root, &s.module, Path::new(&s.path));
        match crate::ksnh_sync::merge(&s.text, cur_l, base.as_deref(), take.as_deref(), keep_lost) {
            Ok(None) => {
                crate::ksnh_sync::save_base(&pkg.root, &s.module, &s.text);
                println!("up to date {}", rel(&s.path));
            }
            Err(crate::ksnh_sync::MergeErr::Conflict(v)) => {
                for c in v {
                    println!("{}: {}", rel(&s.path), c.trim_end());
                }
                rc = 1;
            }
            Err(crate::ksnh_sync::MergeErr::Internal(m)) => {
                eprintln!("ksn: sync: {}: {}", rel(&s.path), m);
                return 2;
            }
            Ok(Some(m)) => {
                for n in &m.notes {
                    println!("{}: {}", rel(&s.path), n);
                }
                let lp = crate::ksnh_sync::lost_path(&pkg.root, &s.module);
                if !m.lost.is_empty() {
                    let mut js = String::new();
                    for l in &m.lost {
                        println!("{}: lost comment: {} (.ksnh line {}): {} [{}]", rel(&s.path), l.fqn, l.line, l.text, l.reason);
                        js.push_str(&format!(
                            "{{\"module\": {}, \"fqn\": {}, \"line\": {}, \"text\": {}, \"reason\": {}}}\n",
                            json_str(&s.module), json_str(&l.fqn), l.line, json_str(&l.text), json_str(l.reason)
                        ));
                    }
                    if let Some(d) = lp.parent() {
                        let _ = fs::create_dir_all(d);
                    }
                    let _ = fs::write(&lp, js);
                    if !drop_lost && !keep_lost {
                        println!("{}: not written (use --drop-lost to drop them, or --keep-lost to keep them as `// LOST` comments)", rel(&s.path));
                        rc = 1;
                        continue;
                    }
                } else {
                    let _ = fs::remove_file(&lp);
                }
                let out = format!("{}.ksn", s.path.trim_end_matches(".ksnh"));
                if fs::write(&s.path, &m.ksnh).is_err() || fs::write(&out, &m.ksn).is_err() {
                    eprintln!("ksn: sync: cannot write {}", rel(&s.path));
                    return 2;
                }
                crate::ksnh_sync::save_base(&pkg.root, &s.module, &m.ksnh);
                println!("synced {}", rel(&s.path));
            }
        }
    }
    if !found {
        eprintln!("ksn: sync: no .ksnh module{}", module.map(|m| format!(" matches {}", m)).unwrap_or_default());
        return 1;
    }
    rc
}

/// `ksn fmt` が 1 ファイルについて「書くか、どこを指すか」を決めるときの診断 (G58)。
/// 候補 (整形後の文字列) と元のファイルの両方に同じものをかけ、行:列は渡した文字列の位置になる。
struct FmtDiag {
    /// 字句の規則 (lexrules.rs): 書けない文字・NFC でない文字 (fmt では直せない)。
    lex: Vec<crate::lexrules::Finding>,
    /// fmt が直せない整形の誤り (定義の順・離れたコメントなど)。
    lint: Vec<(String, usize, String)>,
    /// 文法 (正規形・事前検査。100 文字を超える行は E0055)。
    gram: crate::grammar::GramRes,
    /// 読み込み (構文) の誤り。
    err: Option<crate::project::PErr>,
    /// 定義ごとの読み込みの誤りの全部 (`err` は先頭)。
    errs: Vec<crate::project::PErr>,
    /// 構文の誤りの文件面から拾った Rust 風の書き方 (行:列つき)。
    hits: Vec<crate::rustisms::Hit>,
    /// 事前検査 (100 文字を超える行など) が通ったか。
    precheck_ok: bool,
}

impl FmtDiag {
    /// 整形では直せないものが残っているか (= 書かずに診断するか)。fmt が直せないものだけを見る:
    /// 事前検査の失敗 (100 文字を超える行・行末の空白・CR・TAB) と、読み込みの誤りのうち Rust 風の
    /// 書き方 (rustisms)・直せない整形の誤り (lint)・E0007 を伴うもの。文法への不一致だけ (コメントの
    /// 位置など、文法がまだ受け付けない形) は、従来どおり書いてから位置を報告する。
    fn unfixable(&self) -> bool {
        !self.lex.is_empty()
            || !self.lint.is_empty()
            || !self.precheck_ok
            || self.err.as_ref().map_or(false, |e| e.code == "E0007" || !self.hits.is_empty())
    }
}

fn fmt_diag(s: &crate::project::Source, text: &str, relpath: &str, grammar: &Grammar) -> FmtDiag {
    let lints: Vec<_> = Lint::new(relpath, &text.replace("\r\n", "\n")).run().into_iter().filter(|(c, _, _)| c != "unused").collect();
    let gram = grammar.check(text);
    // 元のファイルと同じ文字列なら、読み込み時の誤りをそのまま使う (読む手間を省く)。
    let all: Vec<(usize, usize, crate::project::PErr)> = if text == s.text {
        s.all_errors.clone()
    } else {
        crate::program::load_file_all(&s.path, "", text).err().map_or(vec![], |v| v.into_iter().map(|(a, b, e)| (a, b, decode_err(&e))).collect())
    };
    let err = all.first().map(|e| e.2.clone());
    let hits = if err.is_some() { crate::rustisms::scan(text).into_iter().filter(|h| !matches!(h.code, "E0055" | "E0057") || all.iter().any(|(a, b, _)| h.line >= *a && h.line <= *b)).collect() } else { vec![] };
    let errs = all.into_iter().map(|e| e.2).collect();
    FmtDiag { lex: crate::lexrules::scan(text), lint: lints, precheck_ok: grammar.precheck_ok(text), gram, err, errs, hits }
}

fn cmd_fmt(args: &[String]) -> i32 {
    if let Some(msg) = unknown_flag(args, &["--check"], false) {
        eprintln!("{}", msg);
        return 2;
    }
    let check = args.iter().any(|a| a == "--check");
    let targets: Vec<&str> = args.iter().filter(|a| a.as_str() != "--check").map(|s| s.as_str()).collect();
    if !targets.is_empty() {
        // ディレクトリ / ファイル指定モード (パッケージ外: spec/stdlib、bench/tasks、
        // stage0/tests/data など。kasane.toml は不要。lint・診断は行わず正規形に書き換えるだけ。
        return cmd_fmt_paths(targets, check);
    }
    // パッケージモード (カレントディレクトリの kasane.toml を使う)。
    let root = match find_root() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let pkg = match load_package(&root) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let srcroot = norm(&pkg.root.join("src"));
    // D11: `len` / `is_empty` の独自定義があるプログラムでは `x.len() == 0` を書き換えない (fmt.rs::own_len_method)。
    let own_len = crate::fmt::own_len_method(&pkg.sources.iter().map(|s| s.text.as_str()).collect::<Vec<_>>());
    let grammar = Grammar::new();
    let mut diff = false;
    let mut changed = false;
    for s in &pkg.sources {
        let nt = if s.error.is_none() {
            format_source_prog(&s.text, &s.path, own_len)
        } else {
            // 読めないファイルでも、行末の `;` と match の腕の末尾の `,` を消し、100 文字を超える行を `let` に括り出し
            // (fmt_hoist.rs)、読めるようになるなら、普通に整形する (並べ替えも)。縮められない長い行は残し、下で E0055 を報せる。
            let st = crate::fmt::strip_line_marks(&s.text, &["E0040", "E0049"]);
            crate::grammar::ALLOW_LONG_LINES.store(true, std::sync::atomic::Ordering::Relaxed);
            let cand = format_source_prog(&st, &s.path, own_len);
            let ok = crate::program::load_file(&s.path, "", &cand).is_ok();
            crate::grammar::ALLOW_LONG_LINES.store(false, std::sync::atomic::Ordering::Relaxed);
            if ok { cand } else { mechanical_collapse(&st) }
        };
        let relpath = lint_rel(s, &srcroot);
        // 候補 (整形後の文字列) を、何も書かないうちに診断する (G58)。fmt が直せないもの (100 文字を
        // 超える行・行末の空白・構文の誤り) が残るときは、半分だけ整形されたファイルをディスクに残さず、
        // 元のファイルの行:列で診断する。利用者は元のファイルの行を直そうとするので、整形後の行を指す
        // と外し、何度でも失敗する (vending の 4 回)。
        // 文法への一致だけの不一致は、並べ替えでコメントが動くファイル (import の前に `//` を置くなど、
        // 文法がまだ受け付けない形) でも書けるように、従来どおり書いてから候補の位置で報告する。
        let want = fmt_diag(s, &nt, &relpath, &grammar);
        // 縮められなかった長い行 (E0055) だけが残るなら、直せた所は書き、残りの行を報せる。
        let nt_hits: Vec<_> = crate::rustisms::scan(&nt).into_iter().filter(|h| h.code == "E0055").collect();
        let only_long = nt != s.text && !want.precheck_ok && want.lex.is_empty() && want.lint.is_empty() && !nt_hits.is_empty() && {
            crate::grammar::ALLOW_LONG_LINES.store(true, std::sync::atomic::Ordering::Relaxed);
            let ok = crate::program::load_file(&s.path, "", &nt).is_ok() && Grammar::new().check(&nt).ok;
            crate::grammar::ALLOW_LONG_LINES.store(false, std::sync::atomic::Ordering::Relaxed);
            ok
        };
        if only_long {
            changed = true;
            diff = true;
            println!("{} {}", if check { "would reformat" } else { "reformatted" }, rel(&s.path));
            if !check {
                fs::write(&s.path, &nt).unwrap();
            }
            for h in nt_hits.iter() {
                println!("{}:{}:{}: {}: {}", rel(&s.path), h.line, h.col, h.code, h.msg);
            }
            continue;
        }
        if !want.unfixable() {
            let mut text = s.text.clone();
            // `.ksnh` の整形のあと、横の `.ksn` を `strip` で作り直す (`--check` は食い違いも差分とする)。
            if s.path.ends_with(".ksnh") {
                let w = crate::ksnh::strip(&nt);
                if s.ksn.as_deref() != Some(w.as_str()) {
                    changed = true;
                    let out = format!("{}.ksn", s.path.trim_end_matches(".ksnh"));
                    println!("{} {}", if check { "would reformat" } else { "reformatted" }, rel(&out));
                    if !check {
                        fs::write(&out, &w).unwrap();
                    }
                }
            }
            if nt != s.text {
                changed = true;
                println!("{} {}", if check { "would reformat" } else { "reformatted" }, rel(&s.path));
                if !check {
                    fs::write(&s.path, &nt).unwrap();
                    text = nt;
                }
            }
            if s.path.ends_with(".ksnh") && !check {
                crate::ksnh_sync::save_base(&pkg.root, &s.module, &text);
            }
            // 字句の規則 (lexrules.rs): 書けない文字・NFC でない文字は fmt では直せない。
            for f in want.lex.iter() {
                diff = true;
                println!("{}:{}:{}: {}: {}", rel(&s.path), f.line, f.col, f.code, f.msg);
            }
            for (code, l, m) in want.lint.iter() {
                diff = true;
                println!("{}:{}: {}: {} (not auto-fixable)", rel(&s.path), l, lint_code(code), m);
            }
            if !want.gram.ok {
                diff = true;
                println!("{}:{}:{}: {}: {}", rel(&s.path), want.gram.line, want.gram.col, want.gram.code, want.gram.msg);
            }
            // `.ksn` にコメントは置けない (E0059)。整形でもコメントは消せないので、元のファイルの行で
            // 報告し、非ゼロで終わる (fmt が有効なファイルを作れない)。`.ksnh` は触らない。
            if s.path.ends_with(".ksn") {
                for ln in crate::ksnh::comment_lines_in_ksn(&s.text) {
                    diff = true;
                    println!("{}:{}:1: E0059: a comment cannot be placed in a .ksn; write it in a .ksnh next to it", rel(&s.path), ln);
                }
            }
            continue;
        }
        // 書かない。診断は元のファイルの行:列で出す (直せないものが元のファイルにもある)。
        // 元のファイルに無く、整形で初めて出るもの (正規形の間隔で 101 文字目に行くなど) は、候補の位置を
        // 出す (黙って終わらない)。shortcut: 候補だけの診断は書かれなかった候補の行を指す。
        diff = true;
        let orig = fmt_diag(s, &s.text, &relpath, &grammar);
        let d = if orig.unfixable() { &orig } else { &want };
        for f in d.lex.iter() {
            println!("{}:{}:{}: {}: {}", rel(&s.path), f.line, f.col, f.code, f.msg);
        }
        for h in d.hits.iter() {
            println!("{}:{}:{}: {}: {}", rel(&s.path), h.line, h.col, h.code, h.msg);
        }
        if !d.gram.ok && !d.hits.iter().any(|h| h.line == d.gram.line) {
            println!("{}:{}:{}: {}: {}", rel(&s.path), d.gram.line, d.gram.col, d.gram.code, d.gram.msg);
        }
        for e in &d.errs {
            if !(e.code == "E0002" && d.hits.iter().any(|h| h.line == e.line)) {
                println!("{}:{}:{}: {}: {}", rel(&s.path), e.line, e.col, e.code, e.msg);
            }
        }
        println!("{}: note: the file cannot be formatted to a valid file, so `ksn fmt` left it unchanged; fix the error(s) above in this file and run `ksn fmt` again", rel(&s.path));
        // `.ksn` にコメントは置けない (E0059)。整形でもコメントは消せないので、元のファイルの行で
        // 報告し、非ゼロで終わる (fmt が有効なファイルを作れない)。`.ksnh` は触らない。
        if s.path.ends_with(".ksn") {
            for ln in crate::ksnh::comment_lines_in_ksn(&s.text) {
                diff = true;
                println!("{}:{}:1: E0059: a comment cannot be placed in a .ksn; write it in a .ksnh next to it", rel(&s.path), ln);
            }
        }
    }
    // `kasane.toml` / `kasane.lock` も整える (設計_tomlとlockの書き方.md 7 章)。直せない誤り (E0004 など) は
    // `.ksn` と同じく報告だけ。
    for (label, kind) in [("kasane.toml", crate::tomlstrict::Kind::Manifest), ("kasane.lock", crate::tomlstrict::Kind::Lock)] {
        let Some(t) = crate::project::read_text(&norm(&pkg.root.join(label))) else { continue };
        let an = crate::tomlstrict::analyze(kind, &t);
        for f in an.findings.iter().filter(|f| f.code != "E0020") {
            diff = true;
            println!("{}:{}:{}: {}: {}", label, f.line, f.col, f.code, f.msg);
        }
        if let Some(c) = an.canon {
            if c != t {
                changed = true;
                println!("{} {}", if check { "would reformat" } else { "reformatted" }, label);
                if !check {
                    fs::write(pkg.root.join(label), &c).unwrap();
                }
            }
        }
    }
    if diff || (changed && check) { 1 } else { 0 }
}

/// ディレクトリまたはファイルを直接整形する (パッケージ外モード)。
/// 対象は `.ksn`・`.ksnh`。`.ksnh` を整形したあと横の `.ksn` を `strip` で作り直す。
/// lint・診断は行わず、正規形に書き換えるだけ。`--check` なら変更があるときは "would reformat" を出して 1 を返す。
fn cmd_fmt_paths(targets: Vec<&str>, check: bool) -> i32 {
    let mut files: Vec<PathBuf> = vec![];
    for t in &targets {
        let p = Path::new(t);
        if p.is_dir() {
            collect_fmt_files(p, &mut files);
        } else if p.is_file() {
            files.push(p.to_path_buf());
        } else {
            eprintln!("ksn: E0002: {}: no such file or directory", t);
            return 1;
        }
    }
    files.sort();
    files.dedup();
    let mut changed = false;
    for f in files {
        if fmt_one_file(&f, check) {
            changed = true;
        }
    }
    if check && changed { 1 } else { 0 }
}

fn collect_fmt_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_fmt_files(&p, out);
        } else if p.is_file() {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext == "ksn" || ext == "ksnh" {
                out.push(p);
            }
        }
    }
}

/// 1 ファイルを正規形に書き換える (パッケージ外モード)。変更があれば true。
fn fmt_one_file(path: &Path, check: bool) -> bool {
    let Ok(text) = fs::read_to_string(path) else { return false };
    let s = path.to_string_lossy().replace('\\', "/");
    let nt = crate::fmt::format_source(&text, &s);
    let mut changed = false;
    if path.extension().and_then(|e| e.to_str()) == Some("ksnh") {
        // `.ksnh` の整形のあと、横の `.ksn` を `strip` で作り直す (`--check` は食い違いも差分とする)。
        let w = crate::ksnh::strip(&nt);
        let out = Path::new(s.trim_end_matches(".ksnh")).with_extension("ksn");
        let existing = fs::read_to_string(&out).unwrap_or_default();
        if existing != w {
            changed = true;
            println!("{} {}", if check { "would reformat" } else { "reformatted" }, out.display());
            if !check {
                let _ = fs::write(&out, &w);
            }
        }
    }
    if nt != text {
        changed = true;
        println!("{} {}", if check { "would reformat" } else { "reformatted" }, s);
        if !check {
            let _ = fs::write(path, &nt);
        }
    }
    changed
}

fn cmd_explain(args: &[String]) -> i32 {
    if let Some(msg) = unknown_flag(args, &[], false) {
        eprintln!("{}", msg);
        return 2;
    }
    let code = args.first().map(|s| s.as_str()).unwrap_or("");
    match EXPLAIN.iter().find(|(k, _)| *k == code) {
        Some((k, v)) => {
            println!("{}: {}", k, v);
            0
        }
        None => {
            if code.is_empty() {
                eprintln!("usage: ksn explain <code>   (example: ksn explain E2020)");
            } else {
                eprintln!("ksn: unknown code {} (diagnostic codes look like E2020; see `ksn help explain`)", code);
            }
            1
        }
    }
}

fn toml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// 既存の `kasane.lock` の `[[package]]` を名前で引く。
fn old_lock(root: &Path) -> std::collections::HashMap<String, toml::Value> {
    let v: toml::Value = fs::read_to_string(root.join("kasane.lock")).unwrap_or_default().parse().unwrap_or(toml::Value::Table(Default::default()));
    v.get("package")
        .and_then(|p| p.as_array())
        .map(|a| a.iter().filter_map(|e| Some((e.get("name")?.as_str()?.to_string(), e.clone()))).collect())
        .unwrap_or_default()
}

/// `ksn update [<名前>]`: 依存を再解決して `kasane.lock` を書く。git 依存は取得元から取り直してハッシュを計算する
/// (`<名前>` を指定したときは、その依存だけを取り直し、ほかの依存は既存のロックの記録を保つ)。
fn cmd_update(args: &[String]) -> i32 {
    let only = args.first().cloned();
    let fail = |e: ProjectError| {
        eprintln!("ksn: {}: {}", e.code, e.msg);
        2
    };
    let (root, pkg) = match find_root().and_then(|r| load_package(&r).map(|p| (r, p))) {
        Ok(x) => x,
        Err(e) => return fail(e),
    };
    // L1: 版 1〜3 の記録は `ksn lock --upgrade` だけが版 4 に移す (update は黙って移さない)。
    if let Some((code, msg)) = crate::project::lock_upgrade_error_at(&root) {
        return fail(ProjectError { code, msg });
    }
    let old = old_lock(&root);
    let mode = |n: &str| match &only {
        None => GitMode::Fresh,
        Some(o) if o == n => GitMode::Fresh,
        Some(_) => GitMode::IfMissing,
    };
    let deps = match load_deps_with(&pkg, &mode) {
        Ok(d) => d,
        Err(e) => return fail(e),
    };
    if let Some(o) = &only {
        if !deps.iter().any(|d| d.name == *o) {
            return fail(ProjectError { code: "E9017".into(), msg: format!("{} is not a dependency of {}", o, pkg.name) });
        }
    }
    // L7 (Q19): 印の無い記録の hash を update が進めると、変わった後の依存の印を `--upgrade` が門なしに埋められる。
    // 印の無い記録の依存が記録の後に変わっていて、今の印があるなら止めて、トークンの門に回す。
    let unmarked: Vec<String> = deps
        .iter()
        .filter(|d| only.as_deref().is_none_or(|o| o == d.name))
        .filter(|d| {
            old.get(&d.name).is_some_and(|e| {
                crate::lockapi::read_api(e).is_some() && crate::lockapi::read_terms(e).is_empty() && e.get("hash").and_then(|h| h.as_str()) != try_package_hash(&d.root).ok().as_deref()
            })
        })
        .map(|d| d.name.clone())
        .collect();
    let (pkg, deps) = if unmarked.is_empty() {
        (pkg, deps)
    } else {
        let (pkg, deps, terms, _) = match with_dep_terms(pkg, deps) {
            Ok(x) => x,
            Err(e) => return fail(e),
        };
        if let Some(n) = unmarked.iter().find(|n| terms.get(*n).is_some_and(|t| !t.is_empty())) {
            return fail(ProjectError {
                code: "E9048".into(),
                msg: format!("{}: kasane.lock records no term (total or may_diverge, G13) and the dependency changed after it was recorded, so `ksn update` does not move its hash past the record; a person reviews `ksn lock --diff` and accepts it with the token it prints (`ksn lock --accept {}@<token>`)", n, n),
            });
        }
        (pkg, deps)
    };
    // L8 (決定 24): 初めての依存も承認の門を通す。update は記録の無い依存に記録を作らず、人が `ksn lock --diff` を見てトークンで承認する。
    // L5: update は根の `[scope]` の写しを進めない (広がりは `ksn lock --diff` のトークンの門)。
    let scope = old_lock_top(&root, "scope");
    match write_lock(&root, &deps, &old, only.as_deref(), &[], &pkg.manifest, &Default::default(), &Default::default(), scope.as_ref(), false) {
        Ok(()) => {
            for d in deps.iter().filter(|d| old.get(&d.name).and_then(crate::lockapi::read_api).is_none()) {
                println!("ksn update: {} has no record yet (first dependency): a person reviews `ksn lock --diff` and accepts it with the token it prints (`ksn lock --accept {}@<token>`)", d.name, d.name);
            }
            // 版の変化を出す (`名前 旧版 -> 新版`)。新しく入った依存は旧版を「(なし)」とする。
            for d in deps.iter().filter(|d| d.source.starts_with("git+") || d.source.starts_with("registry+")) {
                let new = d.manifest.get("package").and_then(|p| p.get("version")).and_then(|v| v.as_str()).unwrap_or("?");
                let prev = old.get(&d.name).and_then(|e| e.get("version")).and_then(|v| v.as_str()).unwrap_or("(なし)");
                println!("ksn update: {} {} -> {}", d.name, prev, new);
            }
            0
        }
        Err(e) => fail(e),
    }
}

/// `kasane.lock` を版 4 (`LOCK_VERSION`) で書く。`hash` は `fresh_hash` 以外 (`only` 指定で対象外) は既存を保つ。
/// `api`・unsafe のモジュール・`native_libs` は、既存の記録 (版 2〜4) があれば書き換えない (承認の前に黙って新しくしない)。
/// `accept` に挙げた依存は今の署名を書く。記録の無い依存は `accept` に挙がったとき (トークンの門を通った初めての記録) だけ
/// 今の署名を書き、そうでなければ記録を書かない (ほかの依存の承認や `--upgrade` のついでに承認なしに作らない。決定 7・24)。git・registry・path の 3 種とも。
/// git・registry 依存には `version` (manifest の `package.version`) を記録する (版 3 から)。
/// L7: 停止の印 (`term`) は記録と同じく保ち、今の署名を書くときは今の印 `terms` を書く。印の無い記録は、`fill`
/// (`--upgrade`) で依存が変わっていない (hash と記録が今と同じ) ときだけ今の印で埋める (Q19)。
#[allow(clippy::too_many_arguments)]
fn write_lock(
    root: &Path,
    deps: &[Package],
    old: &std::collections::HashMap<String, toml::Value>,
    only: Option<&str>,
    accept: &[String],
    manifest: &toml::Value,
    terms: &std::collections::HashMap<String, crate::lockapi::Terms>,
    recs: &std::collections::HashMap<String, crate::lockapi::Recs>,
    scope: Option<&toml::Value>,
    fill: bool,
) -> Result<(), ProjectError> {
    let mut lines = vec![format!("version = {}", crate::project::LOCK_VERSION)];
    // L5: 前提 (ksn の版・標準ライブラリの hash・葉の表の版) と根の `[scope]` の写し (tomlstrict の V4_TOP の順)。
    if !deps.is_empty() {
        for (k, v) in crate::project::lock_premises() {
            lines.push(format!("{} = {}", k, crate::tomlstrict::emit_any(&v)));
        }
    }
    if let Some(s) = scope.filter(|s| s.as_table().is_some_and(|t| !t.is_empty())) {
        lines.push(format!("scope = {}", crate::tomlstrict::emit_any(s)));
        // L9: 写した範囲の全権の印。
        let fp = crate::allow_scope::full_power_items(&crate::allow_scope::scope_of_lock(Some(s)), root);
        if !fp.is_empty() {
            lines.push(format!("full_power = {}", crate::tomlstrict::emit_any(&toml::Value::Array(fp.into_iter().map(toml::Value::String).collect()))));
        }
    }
    // 段 3: 規則の集合の識別子 (tomlstrict の V4_TOP の最後)。前提と同じく依存があるときだけ。
    if !deps.is_empty() {
        lines.push(format!("ruleset = {}", crate::tomlstrict::emit_any(&toml::Value::String(crate::cert::ruleset_id()))));
    }
    lines.push(String::new());
    let mut sorted: Vec<&Package> = deps.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    for dp in sorted {
        lines.push("[[package]]".into());
        lines.push(format!("name = {}", toml_str(&dp.name)));
        lines.push(format!("source = {}", toml_str(&dp.source)));
        let mut dn: Vec<String> =
            dp.manifest.get("dependencies").and_then(|d| d.as_table()).map(|t| t.keys().cloned().collect()).unwrap_or_default();
        dn.sort();
        // L2: hash と api の記録は git・registry・path の 3 種とも (path の依存も同じ作業ツリーにあることを信頼の理由にしない。決定 12)。
        // 版 3: `version` は `hash` の前に書く (emit_lock と同じキー順)。レジストリ依存は `source` の直後に `registry` を書く。
        // path 依存は版を記録しない (取り出す版が無い)。
        if !dp.source.starts_with("path+") {
            if dp.source.starts_with("registry+") {
                let index = dp.source.strip_prefix("registry+").and_then(|s| s.rsplit_once('#')).map(|(i, _)| i).unwrap_or("");
                lines.push(format!("registry = {}", toml_str(index)));
                if let Some(repository) = &dp.repository {
                    lines.push(format!("repository = {}", toml_str(repository)));
                }
            }
            let ver = dp.manifest.get("package").and_then(|p| p.get("version")).and_then(|v| v.as_str()).unwrap_or("");
            lines.push(format!("version = {}", toml_str(ver)));
        }
        // hash は既存を保つ (ソースの差はトークンに結ばれず、承認のついでに複製の改ざんを受け入れない。進めるのは `ksn update`)。
        // 例外は L5 前の記録で `--accept` が通る経路 (`fill`) の path 依存だけ。update も E9048 で止まって詰むので、承認した依存の hash を今のものにする。
        let advance = fill && dp.source.starts_with("path+") && accept.contains(&dp.name);
        let kept = only.filter(|o| *o != dp.name && !advance).and_then(|_| old.get(&dp.name)).and_then(|e| e.get("hash")).and_then(|h| h.as_str()).map(String::from);
        let hash = match kept {
            Some(h) => h,
            None => try_package_hash(&dp.root)?,
        };
        lines.push(format!("hash = {}", toml_str(&hash)));
        let at = lines.len();
        lines.push(format!("deps = [{}]", dn.iter().map(|x| toml_str(x)).collect::<Vec<_>>().join(", ")));
        let recorded = old.get(&dp.name).and_then(crate::lockapi::read_api);
        let now_terms = terms.get(&dp.name).cloned().unwrap_or_default();
        let now = || (crate::lockapi::api_of(dp), crate::lockapi::unsafe_of(dp), crate::lockapi::native_of(dp));
        let now_recs = recs.get(&dp.name).cloned();
        let old_recs = old.get(&dp.name).map(crate::lockapi::read_recs).unwrap_or_default();
        let mut rc = old_recs.clone();
        let (api, uns, nat, tm) = match recorded {
            Some(r) if !accept.contains(&dp.name) => {
                let mut t = old.get(&dp.name).map(crate::lockapi::read_terms).unwrap_or_default();
                let same = same_source(old, dp);
                let n = now();
                if t.is_empty() && fill && r == n && same {
                    t = now_terms.clone();
                }
                // L4: ソースが同じで、差が知らせ (性質の葉の追加・精密化) だけなら `--upgrade` が門なしに今の記録へ書き直す。
                let only_notes = |r: &(crate::lockapi::Api, Vec<String>, Vec<String>)| {
                    let v = crate::lockapi::compare(&dp.name, &r.0, &r.1, &n.0, &n.1, &r.2, &n.2, true);
                    !v.is_empty() && v.iter().all(|(c, _)| c == "note")
                };
                // L5: 記録の鍵の欠けも、依存が変わっていない (hash と記録が今と同じ) ときだけ `--upgrade` が埋める。
                if fill && same && (r == n || only_notes(&r)) {
                    if let Some(x) = &now_recs {
                        rc = crate::lockapi::upgrade_recs(&old_recs, x.clone(), crate::lockapi::kir_comparable(old_lock_top(root, "kir_hash")));
                    }
                }
                if fill && same && only_notes(&r) {
                    (n.0, n.1, n.2, if t.is_empty() { now_terms } else { t })
                } else {
                    // L4: 記録を保ったまま hash を進めたら、記録を取ったときのソースを残す (精密化と依存の変化を分ける)。
                    // 記録が今の署名と同じなら、記録は今のソースのものでもあるので残さない。
                    if let Some(src) = old.get(&dp.name).and_then(crate::lockapi::recorded_source).filter(|s| *s != hash && r != n) {
                        lines.insert(at, format!("recorded_from = {}", toml_str(src)));
                    }
                    (r.0, r.1, r.2, t)
                }
            }
            None if !accept.contains(&dp.name) => {
                lines.push(String::new());
                continue;
            }
            _ => {
                let (a, u, n) = now();
                if let Some(x) = &now_recs {
                    rc = x.clone();
                }
                (a, u, n, now_terms)
            }
        };
        crate::lockapi::keep_expand(&old_recs, &mut rc);
        // `trusted` は根の `[trusted]` の行の写し (L6。承認が書いた後の kasane.toml の値)。
        lines.extend(crate::lockapi::render_api(&api, &uns, &nat, manifest.get("trusted").and_then(|t| t.get(&dp.name)), &tm, &rc));
        lines.push(String::new());
    }
    let text = lines.join("\n").trim_end().to_string() + "\n";
    fs::write(root.join("kasane.lock"), text).map_err(|e| ProjectError { code: "E9019".into(), msg: format!("cannot write kasane.lock: {}", e) })
}

/// 今の `kasane.lock` の最上位の鍵 `k` の値 (無い・読めなければ `None`)。
fn old_lock_top(root: &Path, k: &str) -> Option<toml::Value> {
    let v: toml::Value = fs::read_to_string(root.join("kasane.lock")).ok()?.parse().ok()?;
    v.get(k).cloned()
}

/// lock の記録を取ったときのソース (`recorded_from`、無ければ `hash`) が今の依存のソースの hash と同じか (L4: 精密化と、葉の表の版上げで初めて見えた葉を分ける)。
fn same_source(old: &std::collections::HashMap<String, toml::Value>, dp: &Package) -> bool {
    old.get(&dp.name).and_then(crate::lockapi::recorded_source).is_some_and(|h| try_package_hash(&dp.root).is_ok_and(|a| a == h))
}

/// `ksn lock --accept <依存>[@<トークン>]... | --all | --diff | --upgrade`: 公開の署名と効果の記録 (版 4) を扱う。
/// `--accept` は今の公開のヘッダを記録し直す (差分を出す)。`--diff` は書かずに差分と依存ごとのトークン `依存@<8桁>` を出す。
/// `--upgrade` は版 1〜3 のロックを版 4 に書き直す (既存の記録は保って形だけを移す。記録の無い依存には記録を作らず、
/// check が「記録なし」で止めて `--diff` と `--accept` の門に回す。決定 7)。版 1〜3 のロックのまま `--accept` は書かない (E9048)。
/// G1 (改修計画 A6): 門に掛かる依存 (E9060 の広がり・E9063 の `[trusted]` の面の hash の変化・全権の印や経由の増加) は、
/// 今の差分のトークンを添えた `--accept 依存@<トークン>` でしか承認できない (名前だけと `--all` は拒み、何も書かない)。
/// E9061・E9062 だけの依存は名前だけで通る。
fn cmd_lock(args: &[String]) -> i32 {
    cmd_lock_as(args, false)
}

/// `by_root`: `sudo ksn approve` からの呼び出し (G4。門に掛かる承認を通す)。
fn cmd_lock_as(args: &[String], by_root: bool) -> i32 {
    let fail = |e: ProjectError| {
        eprintln!("ksn: {}: {}", e.code, e.msg);
        2
    };
    let usage = "ksn: usage: ksn lock --accept <依存>[@<token>]... | --accept --all | --diff | --upgrade";
    let (mut all, mut diff, mut upgrade) = (false, false, false);
    let mut names: Vec<String> = vec![];
    let mut given: std::collections::BTreeMap<String, String> = Default::default();
    let mut accept_flag = false;
    for a in args {
        match a.as_str() {
            "--accept" => accept_flag = true,
            "--all" => all = true,
            "--diff" => diff = true,
            "--upgrade" => upgrade = true,
            s if !s.starts_with("--") => {
                let (n, t) = s.split_once('@').unwrap_or((s, ""));
                if !t.is_empty() {
                    given.insert(n.to_string(), t.to_string());
                }
                names.push(n.to_string());
            }
            _ => {
                eprintln!("{}", usage);
                return 2;
            }
        }
    }
    if !((accept_flag && (all || !names.is_empty())) || diff || upgrade) {
        eprintln!("{}", usage);
        return 2;
    }
    let (root, pkg) = match find_root().and_then(|r| load_package(&r).map(|p| (r, p))) {
        Ok(x) => x,
        Err(e) => return fail(e),
    };
    let deps = match load_deps(&pkg) {
        Ok(d) => d,
        Err(e) => return fail(e),
    };
    // L7: 停止の印を求めるため、根と依存を検査して下ろす (印の差分も門に掛ける)。
    let (pkg, deps, terms, recs) = match with_dep_terms(pkg, deps) {
        Ok(x) => x,
        Err(e) => return fail(e),
    };
    // L1: 版 1〜3 のロックは `--upgrade` だけが書く (`--diff` は読むだけなので通す)。
    // 版 4 の前提・記録の鍵の欠け (L5) は、依存が変わっていれば --upgrade が書けず、--upgrade を求めて詰むので、--accept も通す
    // (トークンの門はそのまま。名指しでない依存は --upgrade と同じく、変わっていないものだけ記録を埋める)。
    let stale_v4 = old_lock_top(&root, "version").and_then(|v| v.as_integer()) == Some(crate::project::LOCK_VERSION);
    let mut fill = upgrade;
    if !upgrade && accept_flag {
        if let Some((code, msg)) = crate::project::lock_upgrade_error_at(&root) {
            if !stale_v4 {
                return fail(ProjectError { code, msg });
            }
            fill = true;
        }
    }
    let old = old_lock(&root);
    for n in &names {
        match deps.iter().find(|d| d.name == *n) {
            // L5: 根の名前は根の `[scope]` の写しの承認 (広がりの門)。
            None if *n == pkg.name => {}
            None => return fail(ProjectError { code: "E9017".into(), msg: format!("{} is not a dependency of {}", n, pkg.name) }),
            _ => {}
        }
    }
    let root_target = all || (diff && names.is_empty()) || names.contains(&pkg.name);
    let targets: Vec<String> = if all || (diff && names.is_empty()) { deps.iter().map(|d| d.name.clone()).collect() } else { names };
    let trusted = crate::project::trusted_of(&pkg.manifest);
    let was = crate::lockapi::lock_marks(&old);
    let now_marks = crate::unsafe_report::full_power(&pkg, &deps);
    // G4: 記録の承認済みの状態から今の lock と `[trusted]` への門に掛かる差も、トークンの差分に入れる (記録の無い依存で枠が承認するものは除く)。
    let g4 = crate::approvals::enabled();
    let rec = if g4 { crate::approvals::read(&root) } else { None };
    let free = if g4 { crate::approvals::by_policy(&pkg, &deps) } else { Default::default() };
    // 枠の承認も含めた承認 (承認の無い面だけ全文を出す。枠が承認する面は、門に掛からない変化のたびに全文を出さない)。
    let approved = crate::policy::trusted(&pkg, &deps);
    let mut changed = false;
    let mut refused: Vec<String> = vec![];
    let mut writes: Vec<TrustedWrite> = vec![];
    let on = color_on();
    // L5: `--diff` の先頭に前提 (ksn の版・標準ライブラリの hash・葉の表の版) の差分を 1 行ずつ出す。
    if diff && !deps.is_empty() {
        for (k, now) in crate::project::lock_premises().into_iter().chain(std::iter::once(("ruleset", toml::Value::String(crate::cert::ruleset_id())))) {
            let was = old_lock_top(&root, k);
            if was.as_ref() != Some(&now) {
                println!("premise {}: {} -> {}", k, was.map_or("(none)".to_string(), |x| x.to_string()), now);
            }
        }
    }
    // L5: 根の `[scope]` の写し。広がり (根の追加・前置きの短縮・ポートの範囲の拡大) は根の名前のトークンの門、狭まりは知らせて門なしに書く。
    let old_scope_v = old_lock_top(&root, "scope");
    let now_scope = crate::allow_scope::scope_of(&pkg.manifest);
    let now_scope_v = crate::allow_scope::scope_value(&now_scope);
    let (wider, narrower) = crate::allow_scope::scope_diff(&crate::allow_scope::scope_of_lock(old_scope_v.as_ref()), &now_scope);
    let mut scope_write = if wider.is_empty() { Some(now_scope_v.clone()) } else { old_scope_v.clone() };
    if root_target && (!wider.is_empty() || !narrower.is_empty()) {
        println!("{}", sgr(on, "1", &format!("{} ([scope] of the root kasane.toml)", pkg.name)));
        for n in &narrower {
            println!("  {} narrowed: {} (not gated)", code_tag(on, "note"), n);
        }
        if !wider.is_empty() {
            changed = true;
            let fp = crate::allow_scope::full_power_items(&now_scope, &root);
            let fp = if fp.is_empty() { String::new() } else { format!(" (full power through {}: writing /proc, /sys or /dev can do anything)", fp.join(", ")) };
            let msg = format!("{}: the root [scope] widened: {}{}", pkg.name, wider.join("; "), fp);
            println!("  {} {}", code_tag(on, "E9060"), shown_lines(&msg));
            let mut h = Sha256::new();
            h.update(format!("E9060: {}\n{}", msg, crate::tomlstrict::emit_any(&now_scope_v)).as_bytes());
            let token: String = h.finalize().iter().take(4).map(|b| format!("{:02x}", b)).collect();
            if diff && !accept_flag {
                let how = if g4 { "sudo ksn approve" } else { "ksn lock --accept" };
                println!("{}@{}: to accept (a person reviews the diff above; this token is required): `{}`", pkg.name, token, sgr(on, "1;32", &format!("{} {}@{}", how, pkg.name, token)));
            }
            match given.get(&pkg.name) {
                Some(t) if *t != token => refused.push(format!("{}: the token {} does not match the current diff of the root [scope] (it changed or the token is wrong)", pkg.name, t)),
                Some(_) if accept_flag && g4 && !by_root => refused.push(format!("{}: G4 is on (/etc/ksn/policy.toml has approvals = \"root\"), so the root [scope] widening counts only when a person approves it as root: `sudo ksn approve {}@{}`", pkg.name, pkg.name, token)),
                Some(_) if accept_flag => scope_write = Some(now_scope_v.clone()),
                None if accept_flag => refused.push(format!("{}: the root [scope] widened, so it needs the token of its current diff", pkg.name)),
                _ => {}
            }
        }
        println!();
    }
    for dp in deps.iter().filter(|d| targets.contains(&d.name)) {
        let now = (crate::lockapi::api_of(dp), crate::lockapi::unsafe_of(dp), crate::lockapi::native_of(dp));
        // 行は (コード, トークンに入れる文面, 人に見せる文面)。見せる文面は依存の見出しの下に置くので `依存: ` を落とし、
        // compare の承認の案内も落とす (案内は依存ごとの最後のトークンの行だけにし、行ごとに食い違わせない)。
        let (hint, gate) = crate::lockapi::accept_hints(&dp.name);
        let plain = |(c, m): (String, String)| {
            // 見せる文面は lock の記録 (AI も書ける) の署名・モジュール名を含むので、見えない文字と ESC を `\u{XXXX}` にする。
            let s = shown_lines(&m.strip_prefix(&format!("{}: ", dp.name)).unwrap_or(&m).replace(&gate, "").replace(&hint, ""));
            (c, m, s)
        };
        let mut lines: Vec<(String, String, String)> = match old.get(&dp.name).and_then(crate::lockapi::read_api) {
            // 中身の空の記録 (`trusted = {}` だけの手書きでも作れる) は、今の公開の定義があれば初めての記録と同じ門に掛ける。
            Some((o, ou, on)) if !(o.is_empty() && ou.is_empty() && on.is_empty() && !now.0.is_empty()) => {
                let mut v = crate::lockapi::compare(&dp.name, &o, &ou, &now.0, &now.1, &on, &now.2, same_source(&old, dp));
                let old_terms = old.get(&dp.name).map(crate::lockapi::read_terms).unwrap_or_default();
                v.extend(crate::lockapi::compare_terms(&dp.name, &old_terms, &o, &terms.get(&dp.name).cloned().unwrap_or_default()));
                v
            }
            // L8 (決定 24): 初めての記録も門に掛ける (トークンが要る。名前だけと `--all` は拒む)。
            _ => vec![("first".into(), format!("{}: first dependency with no recorded api; a person reviews its {} public definitions and accepts it with the token", dp.name, now.0.len()))],
        }
        .into_iter()
        .map(plain)
        .collect();
        // 全権の印と経由の増加 (前は lock の記録から求める)。
        let (old_why, old_via) = was.get(&dp.name).cloned().unwrap_or_default();
        let mut power: Vec<(String, String)> = vec![];
        if let Some(m) = now_marks.iter().find(|m| m.name == dp.name) {
            let more: Vec<&str> = m.why.iter().copied().filter(|w| !old_why.contains(w)).collect();
            if !more.is_empty() {
                power.push(("E9060".into(), format!("{}: newly full power ({}): it can do anything and its effects are declared, not verified", dp.name, more.join(", "))));
            }
            let more: Vec<&str> = m.via.iter().filter(|v| !old_via.contains(v)).map(String::as_str).collect();
            if !more.is_empty() {
                power.push(("E9060".into(), format!("{}: newly depends on full-power packages: {}", dp.name, more.join(", "))));
            }
        }
        // L5: 関数単位の全権の印の増加 (前の lock の `full_power` の `fns` と比べる。記録の無い前の lock は下の E9048)。
        let old_recs = old.get(&dp.name).map(crate::lockapi::read_recs).unwrap_or_default();
        if let Some(nr) = recs.get(&dp.name).filter(|_| old_recs.contains_key("full_power")) {
            let more = crate::lockapi::new_full_power_fns(&old_recs, nr);
            if !more.is_empty() {
                power.push(("E9060".into(), format!("{}: public functions newly reach full power: {}", dp.name, more.join(", "))));
            }
        }
        // 段 3 (3.5): `api.kir`・`props`・`panic_points` の弱まり (E9071)。
        if let Some(nr) = recs.get(&dp.name) {
            power.extend(crate::lockapi::stage3_gate(&dp.name, &old_recs, nr, crate::lockapi::kir_comparable(old_lock_top(&root, "kir_hash"))));
        }
        if let Some(e) = old.get(&dp.name).filter(|e| !crate::lockapi::recs_missing(e).is_empty()) {
            power.push(("E9048".into(), format!("{}: kasane.lock has no {} record for it (a lock from before L5)", dp.name, crate::lockapi::recs_missing(e).join(", "))));
        }
        let fresh = power.iter().any(|(_, m)| m.contains("newly full power"));
        // 根の `[trusted]` の承認と今の面の hash の食い違い (E9063。承認した中身との差を出す) と承認待ちの `{}` (S5)。
        // どちらもトークンでの承認が `[trusted]` に今の hash を書く (G2)。トークンは面の hash と差分の基準を含むので、見せた中身に結び付く。
        // 差分の基準は根の `[trusted]` の hash だが、G4 では root の持ち物の記録の hash にする (`[trusted]` は AI も書けるので、
        // AI が保存庫に入れた中身を基準に選んで差分を小さく見せられる)。承認の無い面と新しく全権になる依存の面は全文を添える。
        // 表示と hash は面の 1 回の読みから作る (2 回読むと、その間の差し替えで見せた中身と承認する hash が食い違う)。
        let (cur, parts) = surface_read(dp);
        let rec_t = if g4 { Some(rec.and_then(|r| r.deps.get(&dp.name)).map(|e| &e.trusted)) } else { None };
        let from = if g4 { "the root-owned approval record" } else { "the root [trusted]" };
        let first = if g4 { "it is not in the root-owned approval record, so the whole current surface follows" } else { "this is its first approval, so the whole current surface follows" };
        let (mut extra, mut bases, mut unapproved) = (vec![], vec![], vec![]);
        // 差分の本文を出した項目と、その本文の基準 (要約も同じ基準で比べる)。
        let mut body_base: Vec<(&str, Option<String>)> = vec![];
        let (mut bad, mut cr) = (false, false);
        for item in ["link", "native", "unsafe"] {
            let Some(c) = cur.get(item) else { continue };
            let now = parts.get(item).map_or(&[][..], |v| v.as_slice());
            let t = trusted.get(&dp.name).and_then(|t| t.get(item));
            let base: Option<String> = match rec_t {
                Some(r) => r.and_then(|t| t.get(item)).cloned(),
                None => t.cloned().flatten(),
            };
            bases.push((item, base.clone()));
            match t {
                Some(Some(h)) if h != c => {
                    body_base.push((item, base.clone()));
                    let (body, b, r) = surface_body(on, base.as_deref(), first, now);
                    (bad, cr) = (bad | b, cr | r);
                    let what = match &base {
                        Some(b) => format!("changed after {} approved it ({} -> {})", from, short_hash(b), short_hash(c)),
                        None => format!("changed (now {}) and {} has no approval of it", short_hash(c), from),
                    };
                    let odd = if base.as_ref().is_some_and(|b| b != h) { format!(" The root [trusted] names {}, which is not in the root-owned approval record; the diff is from the recorded approval.", short_hash(h)) } else { String::new() };
                    let s = format!("The {} surface {}.{}\n  {}\n{}", item, what, odd, surface_about(&dp.name, item), body);
                    lines.push(("E9063".into(), format!("{}: the {} surface changed since the root [trusted] approved it: {} -> {}", dp.name, item, h, c), s));
                }
                Some(None) => {
                    body_base.push((item, base.clone()));
                    let (body, b, r) = surface_body(on, base.as_deref(), first, now);
                    (bad, cr) = (bad | b, cr | r);
                    let s = format!("The {} surface awaits approval in the root [trusted] (`{} = {{}}`; now {}).\n  {}\n{}", item, item, short_hash(c), surface_about(&dp.name, item), body);
                    lines.push(("pending".into(), format!("{}: the {} surface awaits approval in the root [trusted] (`{} = {{}}`): {}", dp.name, item, item, c), s));
                }
                // G4: `[trusted]` が今の hash でも (E9063 は出ない)、記録の承認から変わっていれば記録からの差を出す。
                _ if rec_t.is_some() && base.is_some() && base.as_ref() != Some(c) => extra.push((item, base)),
                _ if !c.starts_with("sha256:") => {}
                _ if fresh => extra.push((item, None)),
                _ if approved.get(&dp.name).and_then(|t| t.get(item)).is_some_and(|h| h.as_ref() == Some(c)) => {}
                Some(Some(_)) => {}
                _ => {
                    unapproved.push(item);
                    extra.push((item, None));
                }
            }
        }
        lines.extend(power.into_iter().map(plain));
        if g4 && (rec.is_some_and(|r| r.deps.contains_key(&dp.name)) || !free.contains(&dp.name)) {
            lines.extend(crate::approvals::gate(rec, &dp.name, &old, &trusted).into_iter().map(|m| plain(("E9064".to_string(), m))));
        }
        if lines.is_empty() && extra.is_empty() {
            if let Some(t) = given.get(&dp.name) {
                refused.push(format!("{}: the token {} does not match the current diff (there is no diff to accept)", dp.name, t));
            }
            continue;
        }
        // 依存ごとの見出しの下に、起きたこと・面の説明・差分を置く (端末では色を付ける。トークンは色の無い文面から作る)。
        // 見出しの source は kasane.toml (AI も書ける) の文字列なので、見えない文字を `\u{XXXX}` にする。
        println!("{}", sgr(on, "1", &format!("{} ({})", dp.name, shown(&dp.source).0)));
        // L5 (細分化 6.6): 効果の変化をまず親の単位で見せる。
        for s in crate::lockapi::parent_summary(&old_recs, &recs.get(&dp.name).cloned().unwrap_or_default()) {
            println!("  {}", s);
        }
        // 面を見せるときは、先にできることの変化の要約を出す。承認した側は、本文を出した項目はその本文と同じ基準の hash の
        // 中身 (今と同じ hash なら今の中身、基準が無い初めての承認と全権になった面は空)、本文を出さない項目は今の中身。
        // 保存庫に無ければ比べられないので、今の力だけを出す。
        if !body_base.is_empty() || !extra.is_empty() {
            let mut known = true;
            let mut prev_parts: Vec<(&str, Vec<(String, Vec<u8>)>)> = vec![];
            for (item, _) in &bases {
                let shown_base = body_base.iter().chain(extra.iter()).find(|(i, _)| i == item).map(|(_, b)| b.clone());
                let p = match shown_base.as_ref().map(|b| b.as_ref()) {
                    None => parts.get(*item).cloned().unwrap_or_default(),
                    Some(Some(b)) if cur.get(*item) == Some(b) => parts.get(*item).cloned().unwrap_or_default(),
                    Some(Some(b)) => crate::project::stored_surface(b).unwrap_or_else(|| {
                        known = false;
                        vec![]
                    }),
                    Some(None) => vec![],
                };
                prev_parts.push((*item, p));
            }
            let now_items: Vec<(&str, &[(String, Vec<u8>)])> = parts.iter().map(|(k, v)| (k.as_str(), v.as_slice())).collect();
            let prev_items: Vec<(&str, &[(String, Vec<u8>)])> = prev_parts.iter().map(|(k, v)| (*k, v.as_slice())).collect();
            let prev_caps = Caps::of(&prev_items);
            let other = lines.iter().any(|(c, _, _)| c == "E9060" || c == "E9071" || c == "E9064");
            for l in capability_summary(on, known.then_some(&prev_caps), &Caps::of(&now_items), other) {
                println!("{}", l);
            }
        }
        for (code, _, s) in &lines {
            println!("  {} {}", code_tag(on, code), s);
        }
        if !unapproved.is_empty() {
            let pend: Vec<String> = unapproved.iter().map(|i| format!("{} = {{}}", i)).collect();
            println!(
                "  {} Neither the root [trusted] nor the policy approves the {} surface of {}. To approve it, a person reviews the whole surface below, writes `{} = {{ {} }}` under [trusted] in the root kasane.toml, and accepts it with the token `ksn lock --diff` then prints.",
                code_tag(on, "unapproved"),
                unapproved.join(" and "),
                dp.name,
                dp.name,
                pend.join(", ")
            );
        }
        for (item, base) in &extra {
            let (body, b, r) = surface_body(on, base.as_deref(), first, parts.get(*item).map_or(&[][..], |v| v.as_slice()));
            (bad, cr) = (bad | b, cr | r);
            let what = if base.is_some() { format!("  The {} surface changed after {} approved it.\n", item, from) } else { String::new() };
            println!("{}  {}\n{}", what, surface_about(&dp.name, item), body);
        }
        if bad {
            println!("{}", sgr(on, "33", &format!("  warning: some lines of {} contain control, bidirectional or invisible characters, shown above as \\u{{XXXX}}; an editor may show those lines differently", dp.name)));
        }
        if cr {
            println!("  note: some lines of {} end with CR (Windows line endings), shown above as \\u{{000D}}", dp.name);
        }
        if lines.is_empty() {
            // 承認の無い面の全文だけ (差分もトークンも無い。人が承認待ちの `{}` を書くとトークンが出る)。
            println!();
            if let Some(t) = given.get(&dp.name) {
                refused.push(format!("{}: the token {} does not match the current diff (there is no diff to accept)", dp.name, t));
            }
            continue;
        }
        changed = true;
        // トークンは差分の文面と今の記録 (署名・unsafe・native・面の hash) の hash (今の差分と一致したときだけ通す)。
        // 面の中身はその hash で決まる (表示はこの機械の保存庫の有無で変わるので、表示の本文そのものは入れない)。
        let mut h = Sha256::new();
        for (code, msg, _) in &lines {
            h.update(format!("{}: {}\n", code, msg).as_bytes());
        }
        h.update(crate::lockapi::render_api(&now.0, &now.1, &now.2, None, &terms.get(&dp.name).cloned().unwrap_or_default(), &recs.get(&dp.name).cloned().unwrap_or_default()).join("\n").as_bytes());
        h.update(format!("{:?}{:?}", cur, bases).as_bytes());
        let token: String = h.finalize().iter().take(4).map(|b| format!("{:02x}", b)).collect();
        // E9048 (停止の印の無い記録) も門: 印は依存が変わっていないときだけ `--upgrade` が埋め、それ以外は人が今の印を見て承認する (Q19)。
        let gated = lines.iter().any(|(c, _, _)| c == "E9060" || c == "E9071" || c == "E9063" || c == "E9064" || c == "pending" || c == "first" || c == "E9048");
        if diff && !accept_flag {
            let why = if gated { "a person reviews the diff above; this token is required" } else { "or by name" };
            let how = if g4 && gated { "sudo ksn approve" } else { "ksn lock --accept" };
            println!("{}@{}: to accept ({}): `{}`", dp.name, token, why, sgr(on, "1;32", &format!("{} {}@{}", how, dp.name, token)));
        }
        println!();
        match given.get(&dp.name) {
            Some(t) if *t != token => refused.push(format!("{}: the token {} does not match the current diff (it changed or the token is wrong)", dp.name, t)),
            None if gated && accept_flag => refused.push(format!("{}: it is a first dependency, widened, its record has no term, its [trusted] surface changed or awaits approval, or it became full power, so it needs the token of its current diff (`--all` and the bare name are refused)", dp.name)),
            Some(_) if accept_flag && gated && g4 && !by_root => refused.push(format!("{}: G4 is on (/etc/ksn/policy.toml has approvals = \"root\"), so a gated change counts only when a person approves it as root: `sudo ksn approve {}@{}`", dp.name, dp.name, token)),
            // G2: トークンでの承認は、人が書いた `[trusted]` の項目 (失効・承認待ち) に今の面の hash を書く。名前と項目は足さない。
            Some(_) if accept_flag => {
                for (item, h) in &cur {
                    let at = format!("{}: the {} surface", dp.name, item);
                    if h.starts_with("sha256:") && lines.iter().any(|(c, m, _)| (c == "E9063" || c == "pending") && m.starts_with(&at)) {
                        // L6: 差分を見せた失効 (E9063) の承認だけ、その差分の元の面の hash を `reviewed_from` に書く (初めての承認では書かない)。
                        let from = lines
                            .iter()
                            .any(|(c, m, _)| c == "E9063" && m.starts_with(&at))
                            .then(|| bases.iter().find(|(i, _)| *i == item.as_str()).and_then(|(_, b)| b.clone()))
                            .flatten();
                        writes.push((dp.name.clone(), item.clone(), h.clone(), from));
                    }
                }
            }
            _ => {}
        }
    }
    if !refused.is_empty() && accept_flag {
        for r in &refused {
            eprintln!("ksn: lock: {}", r);
        }
        let how = if g4 { "sudo ksn approve" } else { "ksn lock --accept" };
        eprintln!("ksn: lock: nothing was written; a person reviews `ksn lock --diff` and accepts each dependency with the token it prints, e.g. `{} <dep>@<token>`", how);
        return 2;
    }
    if diff && !accept_flag && !upgrade {
        for s in dep_fn_power(&root, &targets) {
            println!("{}", s);
        }
        if let Some(s) = crate::policy::approvals(&pkg, &deps, false) {
            println!("{}", s);
        }
        return if changed { 1 } else { 0 };
    }
    let accept: Vec<String> = if upgrade && !accept_flag { vec![] } else { targets };
    // `hash` は既存の記録を保つ (署名の承認で、複製の改ざんを黙って受け入れない)。
    // `[trusted]` の書き換えを先に値で作り、lock の `trusted` の写しに同じ値を使う (L6)。ファイルは lock、kasane.toml の順に書く。
    let res = trusted_written(&root, &writes).and_then(|m| {
        write_lock(&root, &deps, &old, Some("\u{0}"), &accept, m.as_ref().map_or(&pkg.manifest, |(v, _)| v), &terms, &recs, scope_write.as_ref(), fill)?;
        match m {
            Some((v, raw)) => write_trusted_manifest(&root, &v, &raw),
            None => Ok(()),
        }
    });
    match res {
        Ok(()) => 0,
        Err(e) => fail(e),
    }
}

/// 承認が根の `[trusted]` に書く 1 件: (依存, 項目, 今の面の hash, 差分の元の面の hash)。
type TrustedWrite = (String, String, String, Option<String>);

/// G2: 根の kasane.toml の `[trusted]` の項目に、承認した面の hash を書いた値 (書くものが無ければ `None`)。
/// L6: 差分を見た承認 (失効の E9063) は `reviewed_from` に差分の元の面の hash を書き、初めての承認 (承認待ちの `{}`) では書かない。
/// 書くのは `ksn lock --accept 依存@<トークン>` だけ (`ksn fix` と LSP は書かない)。
fn trusted_written(root: &Path, writes: &[TrustedWrite]) -> Result<Option<(toml::Value, String)>, ProjectError> {
    if writes.is_empty() {
        return Ok(None);
    }
    let bad = |m: String| ProjectError { code: "E9019".into(), msg: m };
    let path = root.join("kasane.toml");
    let raw = fs::read_to_string(&path).map_err(|e| bad(format!("cannot read kasane.toml: {}", e)))?;
    let mut v: toml::Value = raw.parse().map_err(|e| bad(format!("cannot parse kasane.toml: {}", e)))?;
    for (dn, item, h, from) in writes {
        if let Some(t) = v.get_mut("trusted").and_then(|t| t.get_mut(dn)).and_then(|t| t.get_mut(item)).and_then(|t| t.as_table_mut()) {
            t.insert("hash".into(), toml::Value::String(h.clone()));
            match from {
                Some(f) if f != h => {
                    t.insert("reviewed_from".into(), toml::Value::String(f.clone()));
                }
                _ => {
                    t.remove("reviewed_from");
                }
            }
        }
    }
    Ok(Some((v, raw)))
}

/// 書き換えた kasane.toml を tomlstrict の正規形で、コメントを保ち、一時ファイルからの rename で原子的に書く。
fn write_trusted_manifest(root: &Path, v: &toml::Value, raw: &str) -> Result<(), ProjectError> {
    let bad = |m: String| ProjectError { code: "E9019".into(), msg: m };
    let path = root.join("kasane.toml");
    let tmp = root.join(format!("kasane.toml.tmp{}", std::process::id()));
    fs::write(&tmp, crate::tomlstrict::emit_manifest_from(v, raw)).and_then(|_| fs::rename(&tmp, &path)).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        bad(format!("cannot write kasane.toml: {}", e))
    })
}

/// `sudo ksn approve <依存>@<トークン>... | --baseline` (G4): 実効 uid が root でなければ終了コード 2 で拒む。トークンの門は
/// `ksn lock --accept` と同じ判定で、通れば lock と `[trusted]` を書いたうえで、承認した依存の今の状態を root の持ち物の
/// 承認の記録 (approvals.rs) に書く。`--baseline` は lock と `[trusted]` の今の状態を全部記録し直す (人が今の状態を見たうえで打つ)。
fn cmd_approve(args: &[String]) -> i32 {
    let baseline = args.len() == 1 && args[0] == "--baseline";
    if args.is_empty() || (!baseline && args.iter().any(|a| a.starts_with("--") || !a.contains('@'))) {
        eprintln!("ksn: usage: sudo ksn approve <dep>@<token>... | sudo ksn approve --baseline");
        return 2;
    }
    if let Err(e) = crate::approvals::may_approve_now() {
        eprintln!("ksn: approve: {}", e);
        return 2;
    }
    let root = match find_root() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 2;
        }
    };
    if !baseline {
        let mut a = vec!["--accept".to_string()];
        a.extend(args.iter().cloned());
        let rc = cmd_lock_as(&a, true);
        crate::approvals::give_back(&root);
        if rc != 0 {
            return rc;
        }
    }
    // lock と `[trusted]` は書いた後のものを読み直す。
    let pkg = match load_package(&root) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 2;
        }
    };
    let lock = old_lock(&root);
    let trusted = crate::project::trusted_of(&pkg.manifest);
    let mut names: Vec<String> = if baseline { lock.keys().chain(trusted.keys()).cloned().collect() } else { args.iter().map(|a| a.split('@').next().unwrap_or("").to_string()).collect() };
    names.sort();
    names.dedup();
    let scope = crate::allow_scope::scope_value(&crate::allow_scope::scope_of(&pkg.manifest));
    match crate::approvals::record(&root, &trusted, &lock, &names, baseline, &pkg.name, scope) {
        Ok(path) => {
            // 承認した面の中身を記録の隣に置く (root も利用者も、キャッシュに無くても次の差分をこの中身から出せる)。
            let mut items = vec![];
            for dp in load_deps(&pkg).unwrap_or_default().iter().filter(|d| names.contains(&d.name)) {
                for (item, parts) in crate::project::surface_parts(dp).unwrap_or_default() {
                    let (s, h) = crate::project::surface_stream(&parts);
                    if trusted.get(&dp.name).and_then(|t| t.get(&item)).is_some_and(|a| a.as_deref() == Some(h.as_str())) {
                        items.push((h, s));
                    }
                }
            }
            crate::approvals::store_surfaces(&items);
            println!("approved{}: {}\nwrote the approval record {}", if baseline { " (baseline)" } else { "" }, names.join(", "), path.display());
            0
        }
        Err(e) => {
            eprintln!("ksn: approve: {}", e);
            2
        }
    }
}

/// `ksn vendor`: git 依存 (推移的なものを含む) を取得元から取り直し、`vendor/<名前>/` に複製する。
/// `kasane.lock` に記録があれば、取得した内容がそのハッシュと一致することを確かめてから複製する。
fn cmd_vendor() -> i32 {
    let fail = |e: ProjectError| {
        eprintln!("ksn: {}: {}", e.code, e.msg);
        2
    };
    let (root, pkg) = match find_root().and_then(|r| load_package(&r).map(|p| (r, p))) {
        Ok(x) => x,
        Err(e) => return fail(e),
    };
    // ロックに記録したコミットを取り直す (版の依存も範囲から選び直さない)。
    let deps = match load_deps_with(&pkg, &|_| GitMode::Pinned) {
        Ok(d) => d,
        Err(e) => return fail(e),
    };
    let old = old_lock(&root);
    for dp in deps.iter().filter(|d| d.source.starts_with("git+")) {
        let actual = match try_package_hash(&dp.root) {
            Ok(h) => h,
            Err(e) => return fail(e),
        };
        if let Some(h) = old.get(&dp.name).and_then(|e| e.get("hash")).and_then(|h| h.as_str()) {
            if h != actual {
                return fail(ProjectError {
                    code: "E9022".into(),
                    msg: format!("hash mismatch for {}: kasane.lock says {} but the fetched source has {}; not vendored", dp.name, h, actual),
                });
            }
        }
        let dest = root.join("vendor").join(&dp.name);
        let _ = fs::remove_dir_all(&dest);
        copy_distributed(&dp.root, &dest);
        let _ = fs::write(dest.join(".ksn-source"), format!("{}\n", dp.source));
    }
    // vendor は lock を書かない (L1: 版 1 からの初めての記録は `ksn lock --upgrade` と `--accept` の門を通す。決定 7)。
    0
}

/// `ksn registry index <registry> <name> [--offline]`: 索引の版を `版 コミット 取得元 yanked` の形で版順に出す (R3a)。
/// yanked は除外する (解決の候補と同じ規則)。build には接続しない。
fn cmd_registry(rest: &[String]) -> i32 {
    match rest.first().map(String::as_str) {
        Some("index") => {
            let offline = rest.iter().any(|a| a == "--offline");
            let args: Vec<&String> = rest[1..].iter().filter(|a| a.as_str() != "--offline").collect();
            if args.len() != 2 {
                eprintln!("usage: ksn registry index <registry> <name> [--offline]");
                return 2;
            }
            match crate::registry::index_versions(args[0], args[1], offline, None) {
                Ok(list) => {
                    for e in &list {
                        println!("{} {} {}", e.version, e.commit, e.repository);
                    }
                    0
                }
                Err(e) => {
                    eprintln!("ksn registry index: {} {}", e.code, e.msg);
                    1
                }
            }
        }
        _ => {
            eprintln!("usage: ksn registry index <registry> <name> [--offline]");
            2
        }
    }
}

/// `ksn publish --registry <url-or-path>`: パッケージを最小レジストリに出版する (R3b)。
/// `ksn check` / `ksn fmt --check` / 試験、version の新規・昇順、git の clean かつ `v<version>` タグ、
/// 分配ハッシュを確かめ、索引に 1 版を追加して 1 コミットする。
/// URL レジストリでは push しない（shortcut：push すべきコミットを出力して止める）。
fn cmd_publish(rest: &[String]) -> i32 {
    let mut registry = None;
    let mut i = 0;
    while i < rest.len() {
        if rest[i] == "--registry" {
            registry = rest.get(i + 1).cloned();
            i += 2;
        } else {
            i += 1;
        }
    }
    let registry = match registry {
        Some(r) => r,
        None => {
            eprintln!("usage: ksn publish --registry <url-or-path>");
            return 2;
        }
    };
    if cmd_check(false) != 0 {
        return 1;
    }
    if cmd_fmt(&["--check".to_string()]) != 0 {
        return 1;
    }
    if cmd_test(&[]) != 0 {
        return 1;
    }
    let root = match find_root() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let root_s = root.to_string_lossy().to_string();
    let m = match read_manifest(&root) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let pkg = m.get("package");
    let name = pkg.and_then(|p| p.get("name")).and_then(|n| n.as_str()).unwrap_or("");
    let version = pkg.and_then(|p| p.get("version")).and_then(|v| v.as_str()).unwrap_or("");
    if name.is_empty() || version.is_empty() {
        eprintln!("ksn: E9005: package.name and package.version are required");
        return 1;
    }
    // 8.1: 出版したパッケージは取ってきた依存先になるので、手元を指す依存があれば利用者の側で必ず E9013 になる。
    if let Some(deps) = m.get("dependencies").and_then(|d| d.as_table()) {
        for (dn, dv) in deps {
            if let Some(what) = crate::project::local_dep(dv) {
                eprintln!("ksn: E9013: cannot publish {name}: its dependency {dn} has {what}; a published package may only have registry dependencies and git dependencies on https:// or ssh:// URLs");
                return 1;
            }
        }
    }
    // git working tree が clean であること
    match git_run(&["-C", &root_s, "status", "--porcelain"]) {
        Ok(s) if s.is_empty() => {}
        Ok(_) => {
            eprintln!("ksn: git working tree is not clean; commit or discard changes before publishing");
            return 1;
        }
        Err(e) => {
            eprintln!("ksn: cannot run git: {e}");
            return 1;
        }
    }
    // HEAD が v<version> タグを指し、そのコミットが HEAD と一致すること
    let head = match git_run(&["-C", &root_s, "rev-parse", "HEAD"]) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("ksn: cannot read HEAD: {e}");
            return 1;
        }
    };
    let tag = format!("v{version}");
    let tag_commit = match git_run(&["-C", &root_s, "rev-list", "-n1", &tag]) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("ksn: tag {tag} is not on HEAD ({e})");
            return 1;
        }
    };
    if tag_commit != head {
        eprintln!("ksn: tag {tag} does not point to HEAD");
        return 1;
    }
    // version は新規かつ既存より大きいこと（yanked 版も既存として扱う）
    let existing = match crate::registry::index_all_entries(&registry, name) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("ksn: registry index: {} {}", e.code, e.msg);
            return 1;
        }
    };
    let new_ver = match SemVer::parse(version) {
        Some(v) => v,
        None => {
            eprintln!("ksn: E9005: package.version is not MAJOR.MINOR.PATCH");
            return 1;
        }
    };
    for e in &existing {
        if let Some(ev) = SemVer::parse(&e.version) {
            if new_ver <= ev {
                eprintln!("ksn: version {version} is not greater than existing {}; refusing", e.version);
                return 1;
            }
        }
    }
    let hash = match crate::project::try_package_hash(&root) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let repository = match git_run(&["-C", &root_s, "remote", "get-url", "origin"]) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ksn: no `origin` remote (a source repository is required): {e}");
            return 1;
        }
    };
    let owner = repository.clone();
    let entry = crate::registry::IndexEntry {
        version: version.to_string(),
        tag,
        repository,
        commit: head,
        hash,
        owner,
        yanked: false,
    };
    match crate::registry::publish_entry(&registry, name, &entry) {
        Ok(commit) => {
            if registry.starts_with("https://") || registry.starts_with("ssh://") {
                println!("push this commit to the registry: {commit}");
                println!("then push the source tag: git push origin v{version}");
            } else {
                println!("published {name} {version} (index commit {commit})");
            }
            0
        }
        Err(e) => {
            eprintln!("ksn: registry index: {} {}", e.code, e.msg);
            1
        }
    }
}

/// `ksn yank [--undo] --registry <url-or-path> <name> <version>`: 版の yanked フラグを切り替える (R3b)。
fn cmd_yank(rest: &[String]) -> i32 {
    let mut undo = false;
    let mut registry = None;
    let mut positional: Vec<&str> = vec![];
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--undo" => {
                undo = true;
                i += 1;
            }
            "--registry" => {
                registry = rest.get(i + 1).cloned();
                i += 2;
            }
            a => {
                positional.push(a);
                i += 1;
            }
        }
    }
    let registry = match registry {
        Some(r) => r,
        None => {
            eprintln!("usage: ksn yank [--undo] --registry <url-or-path> <name> <version>");
            return 2;
        }
    };
    if positional.len() != 2 {
        eprintln!("usage: ksn yank [--undo] --registry <url-or-path> <name> <version>");
        return 2;
    }
    let name = positional[0];
    let version = positional[1];
    let yanked = !undo;
    match crate::registry::yank_entry(&registry, name, version, yanked) {
        Ok(commit) => {
            if registry.starts_with("https://") || registry.starts_with("ssh://") {
                println!("push this commit to the registry: {commit}");
            } else {
                println!(
                    "{} {name} {version} (index commit {commit})",
                    if yanked { "yanked" } else { "unyanked" }
                );
            }
            0
        }
        Err(e) => {
            eprintln!("ksn: registry index: {} {}", e.code, e.msg);
            1
        }
    }
}

/// `ksn git tags <url>`: `git ls-remote --tags <url>` から `vMAJOR.MINOR.PATCH` タグだけを列挙し、
/// `版 コミット` の形で版順に出力する (R1b。解決・lock への接続はまだ行わない)。
fn cmd_git(rest: &[String]) -> i32 {
    match rest.first() {
        Some(t) if t == "tags" => match rest.get(1) {
            Some(url) => match crate::git_tags::list_git_tags(url) {
                Ok(tags) => {
                    for (version, commit) in &tags {
                        println!("{} {}", version, commit);
                    }
                    0
                }
                Err(e) => {
                    eprintln!("ksn git tags: {}", e.msg);
                    1
                }
            },
            None => {
                eprintln!("usage: ksn git tags <url>");
                2
            }
        },
        _ => {
            eprintln!("usage: ksn git tags <url>");
            2
        }
    }
}

// ------------------------------------------------------------ build
/// リンク数 (`ksn-<識別子>` の実体を繋いでいるエントリの数 + 1)。非 unix では保守的に 2 とする (消さない)。
#[cfg(unix)]
fn link_count(m: &fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    m.nlink()
}
#[cfg(not(unix))]
fn link_count(_m: &fs::Metadata) -> u64 {
    2
}

/// キャッシュのエントリの自前の使用量。ハードリンクで共有する実体 (リンク数 2 以上。同梱の `ksn` など) は数えない
/// (共有の `ksn-<識別子>` の側で 1 度だけ数える)。生成物ディレクトリを除いた分は `.size` に書いて使い回す
/// (作りかけかもしれない若いエントリでは書かない)。生成物ディレクトリは後から足されるので毎回数える。
fn entry_size(p: &Path, young: bool) -> u64 {
    fn walk(p: &Path) -> u64 {
        let Ok(m) = fs::symlink_metadata(p) else { return 0 };
        if m.is_dir() {
            let Ok(rd) = fs::read_dir(p) else { return 0 };
            return rd.flatten().map(|e| walk(&e.path())).sum();
        }
        if link_count(&m) > 1 {
            0
        } else {
            m.len()
        }
    }
    let art = walk(&p.join(ARTIFACT_DIR));
    let f = p.join(".size");
    if let Some(n) = fs::read_to_string(&f).ok().and_then(|s| s.trim().parse::<u64>().ok()) {
        return n + art;
    }
    let Ok(rd) = fs::read_dir(p) else { return art };
    let base: u64 = rd
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n != ".used" && n != ".size" && n != ARTIFACT_DIR
        })
        .map(|e| walk(&e.path()))
        .sum();
    if !young {
        let _ = fs::write(&f, base.to_string());
    }
    base + art
}

/// 配る単位 (`kasane.toml` と `src/**/*.ksn`。`hash` の対象と同じ) だけを複製する。`.ksnh` は複製しない。
fn copy_distributed(src: &Path, dst: &Path) {
    fn go(s: &Path, d: &Path) {
        let Ok(rd) = fs::read_dir(s) else { return };
        for e in rd.flatten() {
            let (p, name) = (e.path(), e.file_name());
            if p.is_dir() {
                go(&p, &d.join(&name));
            } else if p.extension().map_or(false, |x| x == "ksn") {
                let _ = fs::create_dir_all(d);
                let _ = fs::copy(&p, d.join(&name));
            }
        }
    }
    let _ = fs::create_dir_all(dst);
    let _ = fs::copy(src.join("kasane.toml"), dst.join("kasane.toml"));
    go(&src.join("src"), &dst.join("src"));
    // `[native] static` のアーカイブも配る単位 (`package_hash` の対象)。パッケージの外を指すものは複製しない。
    if let Ok(m) = crate::project::read_manifest(src) {
        for a in crate::project::native_libs(&m).archives {
            let rel = a.replace('\\', "/");
            let rel = rel.trim_start_matches("./");
            if rel.starts_with('/') || rel.split('/').any(|c| c == ".." || c.is_empty()) || rel.contains(':') {
                continue;
            }
            let to = dst.join(rel);
            if let Some(par) = to.parent() {
                let _ = fs::create_dir_all(par);
            }
            let _ = fs::copy(src.join(rel), to);
        }
    }
}

pub(crate) fn copy_tree(src: &Path, dst: &Path, skip: &[&str]) {
    let _ = fs::create_dir_all(dst);
    if let Ok(rd) = fs::read_dir(src) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if skip.contains(&name.as_str()) {
                continue;
            }
            let s = e.path();
            // キャッシュディレクトリや `.git` などの隠しディレクトリはバンドルに含めない。
            // 入れ子膨張 (`pkg/.cache/.../pkg/.cache/…`) の元になる。
            if s.is_dir() && name.starts_with('.') {
                continue;
            }
            let d = dst.join(&name);
            if s.is_dir() {
                copy_tree(&s, &d, skip);
            } else {
                let _ = fs::copy(&s, &d);
            }
        }
    }
}

/// キャッシュ entry (ksn・stdlib・pkg) を `target/<kind>` へ複製する。
/// 直下の `.used` と生成物ディレクトリは除く (`copy_tree` の skip は再帰するので使わない)。
fn copy_entry(src: &Path, dst: &Path) {
    let _ = fs::create_dir_all(dst);
    let Ok(rd) = fs::read_dir(src) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name == ".used" || name == ".size" || name == ARTIFACT_DIR {
            continue;
        }
        let (s, d) = (e.path(), dst.join(&name));
        if s.is_dir() {
            copy_tree(&s, &d, &[]);
        } else {
            link_or_copy(&s, &d);
        }
    }
}

/// ハードリンクで済ませ (同じファイルシステムなら)、できなければ複製する。バンドルの `ksn` (LLVM を埋め込んで 100 MB を超える) を、
/// ビルドのたびに複製しないため。キャッシュのファイルは作った後に書き換えない (置き換えるときは新しい inode) ので共有しても安全。
fn link_or_copy(src: &Path, dst: &Path) {
    let _ = fs::remove_file(dst);
    if fs::hard_link(src, dst).is_err() {
        let _ = fs::copy(src, dst);
    }
}

fn sha_file(p: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = fs::File::open(p).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize().iter().map(|b| format!("{:02x}", b)).collect())
}

/// 大きい実行体のハッシュを、ファイルの同一性 (dev・inode・サイズ・mtime) が同じ間だけ使い回す。
/// ctime は鍵に入れない: ハードリンクを張るたびに変わってしまうため。書き換えは mtime とサイズが
/// 変わるので外れて数え直しになり、置き換えは inode が変わる。mtime を戻せるのはファイルの持ち主
/// だけで、それは 0700 のキャッシュ置き場も書ける人と同じなので、これで検査は弱まらない。
/// 置き場は 0700 のキャッシュ直下の `hashes/<dev>-<inode>` (ハードリンクは inode が同じなので 1 度で足りる)。unix 以外は毎回数える。
fn sha_file_memo(p: &Path) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt};
        let m = fs::metadata(p).ok()?;
        let id = format!("{} {} {} {} {}", m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec());
        let dir = cache_dir().join("hashes");
        let f = dir.join(format!("{}-{}", m.dev(), m.ino()));
        if let Ok(t) = fs::read_to_string(&f) {
            if let Some((a, h)) = t.trim_end().rsplit_once(' ') {
                if a == id && h.len() == 64 {
                    return Some(h.to_string());
                }
            }
        }
        let h = sha_file(p)?;
        // 数えている間に書き換わったら、記録しない。
        let m2 = fs::metadata(p).ok()?;
        if (m2.ino(), m2.len(), m2.mtime(), m2.mtime_nsec()) == (m.ino(), m.len(), m.mtime(), m.mtime_nsec()) {
            let _ = fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir);
            let t = dir.join(format!("{}-{}.{}.tmp", m.dev(), m.ino(), std::process::id()));
            if fs::write(&t, format!("{} {}\n", id, h)).is_ok() && fs::rename(&t, &f).is_err() {
                let _ = fs::remove_file(&t);
            }
        }
        Some(h)
    }
    #[cfg(not(unix))]
    {
        sha_file(p)
    }
}

/// 走っている ksn 自身のハッシュ (プロセスごとに 1 度だけ)。
fn self_hash() -> Option<&'static str> {
    static H: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    H.get_or_init(|| std::env::current_exe().ok().and_then(|e| sha_file_memo(&e))).as_deref()
}

/// 走っている ksn 自身の同一性 (dev・inode・サイズ・mtime)。プロセスごとに 1 度だけ記録する。
/// ctime は記録しない (ハードリンクを張るたびに変わるため)。書き換えは mtime が変わるので、
/// これと一致する間は同じファイルとみなせる。
#[cfg(unix)]
fn self_id() -> Option<(u64, u64, u64, i64, i64)> {
    use std::os::unix::fs::MetadataExt;
    static S: std::sync::OnceLock<Option<(u64, u64, u64, i64, i64)>> = std::sync::OnceLock::new();
    *S.get_or_init(|| {
        let e = std::env::current_exe().ok()?;
        let m = fs::metadata(&e).ok()?;
        Some((m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec()))
    })
}

/// 共有の `ksn-<識別子>` などが、走っている ksn と同じ中身か。
fn is_self(p: &Path) -> bool {
    // 同じ inode なら同じファイルなので、記録済みのメタデータ (サイズ・mtime) が一致するだけでハッシュを省く。
    // 置き換えは新しい inode になるので必ずハッシュ比較に落ち、改竄はそちらで検出される。
    #[cfg(unix)]
    if let Some(id) = self_id() {
        use std::os::unix::fs::MetadataExt;
        if let Ok(m) = fs::metadata(p) {
            if (m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec()) == id {
                return true;
            }
        }
    }
    match (self_hash(), sha_file_memo(p)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// `dir` の下のファイル (`skip` の名前を除く) の相対パスと SHA-256 を、並びを固定して 1 行ずつ書いた文字列にする。
fn manifest_text(dir: &Path, skip: &[&str]) -> String {
    fn go(base: &Path, d: &Path, skip: &[&str], out: &mut Vec<String>) {
        let Ok(rd) = fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let p = e.path();
            let rel = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            if skip.contains(&rel.as_str()) {
                continue;
            }
            let Ok(m) = fs::symlink_metadata(&p) else { continue };
            if m.is_dir() {
                go(base, &p, skip, out);
            } else if !name.ends_with(".tmp") {
                out.push(format!("{}  {}", sha_file(&p).unwrap_or_default(), rel));
            }
        }
    }
    let mut v = Vec::new();
    go(dir, dir, skip, &mut v);
    v.sort();
    v.join("\n")
}

const MANIFEST: &str = ".manifest";
fn bundle_skip() -> Vec<&'static str> {
    vec![".used", ".size", MANIFEST, ARTIFACT_DIR, if cfg!(windows) { "ksn.exe" } else { "ksn" }]
}

fn write_manifest(dir: &Path, skip: &[&str]) {
    let _ = fs::write(dir.join(MANIFEST), manifest_text(dir, skip));
}

/// エントリのバンドルの中身がマニフェストと一致し、同梱の `ksn` が走っている ksn と同じか。
fn entry_intact(cached: &Path, check_ksn: bool) -> bool {
    let Ok(m) = fs::read_to_string(cached.join(MANIFEST)) else { return false };
    if m != manifest_text(cached, &bundle_skip()) {
        return false;
    }
    let k = cached.join(exe_name());
    !check_ksn || !k.exists() || is_self(&k)
}

/// 生成物がマニフェストと一致するか。
fn artifact_intact(stored: &Path, file: &Path) -> bool {
    let (Some(dir), Some(name)) = (stored.parent(), stored.file_name()) else { return false };
    let Ok(m) = fs::read_to_string(dir.join(MANIFEST)) else { return false };
    let Some(h) = sha_file(file) else { return false };
    let want = format!("{}  {}", h, name.to_string_lossy());
    let ok = m.lines().any(|l| l == want);
    if !ok && stored.exists() {
        eprintln!("ksn: cached artifact {} failed its integrity check; rebuilding", stored.display());
        let _ = fs::remove_file(stored);
        let _ = fs::remove_file(file);
    }
    ok
}

/// キャッシュのルートを使ってよいか確かめて返す。自分のもので他人が書けない (0700) ものだけ使う。
/// 使えなければ 1 行出して、プロセスごとの私的な一時キャッシュに切り替える (終わると消す)。
fn safe_cache_dir() -> (PathBuf, Option<NoCache>) {
    let c = cache_dir();
    #[cfg(unix)]
    {
        use std::os::unix::ffi::{OsStrExt as _, OsStringExt};
        use std::os::unix::fs::{DirBuilderExt, MetadataExt};
        let _ = fs::DirBuilder::new().recursive(true).mode(0o700).create(&c);
        let uid = unsafe { libc::geteuid() };
        let bad = match fs::metadata(&c) {
            Ok(m) => m.uid() != uid || m.mode() & 0o022 != 0,
            Err(_) => true,
        };
        if bad {
            eprintln!("ksn: cache dir {} is not owned by you or is group/world-writable; the build cache is disabled", c.display());
            // mkdtemp: 乱数の名前を排他的に 0700 で作る。作れない・所有者かモードが違うなら使わない。
            let mut tpl = std::env::temp_dir().join(format!("ksn-nocache-{}-XXXXXX", uid)).into_os_string().into_vec();
            tpl.push(0);
            let made = unsafe { libc::mkdtemp(tpl.as_mut_ptr() as *mut libc::c_char) };
            if made.is_null() {
                eprintln!("ksn: cannot create a private temporary cache dir; refusing to build");
                std::process::exit(2);
            }
            tpl.pop();
            let t = PathBuf::from(std::ffi::OsString::from_vec(tpl));
            match fs::symlink_metadata(&t) {
                Ok(m) if m.is_dir() && m.uid() == uid && m.mode() & 0o077 == 0 => {}
                _ => {
                    eprintln!("ksn: private cache dir {} has the wrong owner or mode; refusing to build", t.display());
                    std::process::exit(2);
                }
            }
            std::env::set_var("KSN_CACHE_DIR", &t);
            return (t.clone(), Some(NoCache(t)));
        }
        // 共有の実体は他人に書かれていないものだけ。
        if let Ok(rd) = fs::read_dir(&c) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if !n.contains(".tmp") {
                    if let Ok(m) = fs::symlink_metadata(e.path()) {
                        if m.uid() != uid || (m.mode() & 0o002 != 0 && !m.file_type().is_symlink()) {
                            let _ = fs::remove_dir_all(e.path()).or_else(|_| fs::remove_file(e.path()));
                        }
                    }
                }
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = fs::create_dir_all(&c);
    }
    (c, None)
}

struct NoCache(PathBuf);
impl Drop for NoCache {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// 生成したネイティブ実行ファイルをキャッシュ entry に保存する。
/// entry が消えた後に半端なディレクトリを作らないよう `create_dir` (非再帰) を使う。
fn store_artifact(cdir: &Path, key: &str, exe: &Path, cert: Option<&str>) {
    let cached = cdir.join(key);
    let Some(fname) = exe.file_name() else { return };
    let adir = cached.join(ARTIFACT_DIR);
    if fs::create_dir(&adir).is_err() && !adir.is_dir() {
        return;
    }
    let tmp = adir.join(format!("{}.tmp", fname.to_string_lossy()));
    if fs::copy(exe, &tmp).is_ok() {
        let _ = fs::rename(&tmp, adir.join(fname));
        if let Some(c) = cert {
            let _ = fs::write(adir.join(fname).with_extension("cert"), c);
        }
        write_manifest(&adir, &[MANIFEST]);
    }
    evict(cdir, key);
}

fn evict(cdir: &Path, keep: &str) {
    let limit: u64 = std::env::var("KSN_CACHE_MAX").ok().and_then(|v| v.parse().ok()).unwrap_or(2 * 1024 * 1024 * 1024);
    let Ok(rd) = fs::read_dir(cdir) else { return };
    let mut ents: Vec<(std::time::SystemTime, PathBuf)> = rd
        .flatten()
        .filter(|e| e.file_name().to_string_lossy() != keep && e.file_name().to_string_lossy() != "git" && e.file_name().to_string_lossy() != "check" && e.file_name().to_string_lossy() != "hashes" && !e.file_name().to_string_lossy().starts_with("ksn-") && !e.file_name().to_string_lossy().starts_with("stdlib-"))
        .map(|e| {
            let used = e.path().join(".used");
            let t = fs::metadata(&used).or_else(|_| e.metadata()).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            (t, e.path())
        })
        .collect();
    ents.sort();
    // 作ったばかり・使ったばかりのエントリ (別のプロセスがバンドルを複製中かもしれない) は消さない。猶予は KSN_CACHE_GRACE 秒 (既定 60)。
    let grace = std::time::Duration::from_secs(std::env::var("KSN_CACHE_GRACE").ok().and_then(|v| v.parse().ok()).unwrap_or(60));
    let now = std::time::SystemTime::now();
    let young = |t: &std::time::SystemTime| now.duration_since(*t).map_or(true, |d| d < grace);
    // 使用量 = 各エントリの自前の分 (ハードリンクで共有する実体は数えない) + 共有の `ksn-<識別子>` を 1 度ずつ。
    // エントリの自前の分は `.size` に書いておき、次からはファイルを辿らない (以前はビルドのたびにキャッシュ全体を
    // 辿り、消すたびに数え直していたので、エントリが数千になると 1 回のビルドが数分かかった)。
    let mut sizes: Vec<u64> = ents.iter().map(|(t, p)| entry_size(p, young(t))).collect();
    let mut total: u64 = sizes.iter().sum();
    if let Ok(rd) = fs::read_dir(cdir) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with("ksn-") {
                total += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    while !ents.is_empty() && total > limit {
        if young(&ents[0].0) {
            break;
        }
        let (_, p) = ents.remove(0);
        total = total.saturating_sub(sizes.remove(0));
        let _ = fs::remove_dir_all(&p);
    }
    prune_shared(cdir, env!("KSN_BUILD_ID"));
    prune_hashes(cdir, grace);
}

/// `hashes/<dev>-<inode>` のうち、走っている ksn・共有の `ksn-*`・エントリの `ksn` のどれの inode でもないものを消す
/// (猶予より若いものは残す)。
fn prune_hashes(cdir: &Path, grace: std::time::Duration) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Ok(hd) = fs::read_dir(cdir.join("hashes")) else { return };
        let mut live: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut add = |p: &Path| {
            if let Ok(m) = fs::metadata(p) {
                live.insert(format!("{}-{}", m.dev(), m.ino()));
            }
        };
        if let Ok(e) = std::env::current_exe() {
            add(&e);
        }
        for e in fs::read_dir(cdir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with("ksn-") {
                add(&e.path());
            } else if e.path().is_dir() {
                add(&e.path().join(exe_name()));
            }
        }
        let now = std::time::SystemTime::now();
        for e in hd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            let young = e.metadata().and_then(|m| m.modified()).map_or(true, |t| now.duration_since(t).map_or(true, |d| d < grace));
            if !young && !n.contains(".tmp") && !live.contains(&n) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (cdir, grace);
}

/// 今の識別子以外の `ksn-<識別子>` (同梱の `ksn` の共有実体) の掃除。
/// どのエントリも繋いでいない (リンク数 1) ものと、新しい順に数えて `KEEP_SHARED_OTHER` 本を超えるものを消す。
/// エントリのハードリンクは中身を保つので、消しても既存のバンドルは壊れない。今の識別子のものは残す。
const KEEP_SHARED_OTHER: usize = 3;
fn prune_shared(cdir: &Path, cur: &str) {
    let Ok(rd) = fs::read_dir(cdir) else { return };
    let cur_name = format!("ksn-{}", cur);
    let mut others: Vec<(std::time::SystemTime, PathBuf, u64)> = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("ksn-") || name == cur_name || name.ends_with(".tmp") || name.ends_with(".used") {
            continue;
        }
        let Ok(m) = e.metadata() else { continue };
        if !m.is_file() {
            continue;
        }
        // 最後に使った時刻は実体の mtime ではなく `ksn-<識別子>.used` に書く (実体は触らない)。
        let used = cdir.join(format!("{}.used", name));
        let t = fs::metadata(&used).and_then(|m| m.modified()).or_else(|_| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
        others.push((t, e.path(), link_count(&m)));
    }
    others.sort_by(|a, b| b.0.cmp(&a.0));
    for (i, (_, p, links)) in others.into_iter().enumerate() {
        if links <= 1 || i >= KEEP_SHARED_OTHER {
            let _ = fs::remove_file(&p);
        }
    }
}

/// キャッシュ entry 内で生成物 (ネイティブ実行ファイル) を置く子ディレクトリ名。
const ARTIFACT_DIR: &str = "artifact";
/// バンドルの起動スクリプト (`<名前>`)。ネイティブが作れたときはこの名前が実行ファイルになる。
const LAUNCHER_SH: &str = r#"#!/bin/sh
case "$0" in
  */*) p="$0" ;;
  *) p="$(command -v "$0")" ;;
esac
# $0 がシンボリックリンクなら実体を辿ってから場所を特定する。
# `readlink -f` は macOS などに無いので、`ls -l` のリンク先を辿るループで POSIX 的に解決する。
while [ -L "$p" ]; do
  target="$(ls -l "$p")"
  target="${target#* -> }"
  case "$target" in
    /*) p="$target" ;;
    *) p="$(dirname "$p")/$target" ;;
  esac
done
d="$(cd "$(dirname "$p")" && pwd)"
KSN_STDLIB="$d/stdlib"
export KSN_STDLIB
cd "$d/pkg" && exec "$d/ksn" _exec "$@"
"#;
/// `target/<kind>/.ksn-artifact`: 中身は `native` か `bundle`。`<名前>` が実行ファイルか起動スクリプトかを示す。
const ARTIFACT_MARK: &str = ".ksn-artifact";

/// `target/<kind>/.ksn-trust` (段 1c の T1): 成果物を信頼のビルドとして扱えるか。`trusted = true` は、リリースの
/// ネイティブを組み込みの道具だけで作り (旗 `--untrusted-toolchain` なし)、wasm でないときだけ。
/// それ以外は `trusted = false` と理由 (`bundle`・`allow-bundle`・`wasm`・`untrusted-toolchain`・`debug`) を書く。
/// 旗なしのリリースは外の clang へ退避しない (toolchain::set_strict) ので、外の道具の理由はリリースでは生じない。
/// 中身は入力 (旗・release・対象・下ろせたか) だけで決まるので、キャッシュを再利用した回も同じ値になる。
const TRUST_MARK: &str = ".ksn-trust";

fn untrusted_reason(native_ok: bool, release: bool, allow_bundle: bool, tgt: Option<crate::kir_llvm::Target>) -> Option<&'static str> {
    if !native_ok {
        Some(if release && allow_bundle { "allow-bundle" } else { "bundle" })
    } else if crate::kir_llvm::is_wasm(tgt) {
        Some("wasm")
    } else if crate::toolchain::untrusted() {
        Some("untrusted-toolchain")
    } else if !release {
        Some("debug")
    } else {
        None
    }
}

/// Linux のネイティブか (G14 の強制を掛ける対象。他は強制しない)。
/// sanitizer のビルド (`KSN_CLANG_ARGS` の `-fsanitize*`) も外す: LeakSanitizer が /proc/<pid>/task と ptrace を要り
/// 強制の下では必ず落ちる。`KSN_CLANG_ARGS` は `--untrusted-toolchain` が要り成果物は信頼しない印が付くので保証は弱まらない。
fn confine_target(tgt: Option<crate::kir_llvm::Target>) -> bool {
    let sanitized = crate::toolchain::tool_env("KSN_CLANG_ARGS").is_some_and(|a| a.split_whitespace().any(|x| x.starts_with("-fsanitize")));
    tgt.map_or(cfg!(target_os = "linux"), |t| t.triple.contains("linux")) && !crate::kir_llvm::is_wasm(tgt) && !sanitized
}

/// R6・R7: G14 の表。`with_tests` は `ksn test` のネイティブ (試験の uses も含める)。
fn confine_plan(l: &Loaded, with_tests: bool) -> crate::confine::Plan {
    let eff = crate::confine::effect_sum(std::iter::once(&l.pkg).chain(&l.deps), with_tests);
    let mut p = crate::confine::plan(&eff, &l.pkg.manifest, &crate::allow_scope::fs_table_now(), &crate::allow_scope::spawn_table_now());
    let nat = crate::project::native_libs(&l.pkg.manifest);
    if !nat.dynamic.is_empty() {
        let dirs: Vec<String> = nat.search.iter().map(|d| l.pkg.root.join(d).display().to_string()).collect();
        crate::confine::add_native_dirs(&mut p, &dirs);
    }
    // `ksn test` は試験が自分で listen した口へ接続する (R5)。口は動的で表に書けないので、網の照合は実行時の範囲 (R2) に任せる。
    if with_tests {
        for n in [&mut p.connect, &mut p.listen] {
            if matches!(n, crate::confine::Net::Ports(v) if !v.is_empty()) {
                *n = crate::confine::Net::Any;
            }
        }
    }
    p
}

/// R6: G14 の表の版と hash (`confine`・`confine_abi`)。段 3 で証明書へ移す。
fn confine_lines(l: &Loaded, native_ok: bool, tgt: Option<crate::kir_llvm::Target>) -> String {
    if !native_ok || !confine_target(tgt) {
        return String::new();
    }
    crate::confine::trust_lines(&confine_plan(l, false))
}

/// 信頼のビルドの証明書 (`kasane.cert`、段 3)。`out` は下ろしの途中 (llvm_exe) で検算器が作った文面。
struct CertJob {
    ctx: crate::cert::Ctx,
    out: Option<String>,
}

/// 信頼のビルドの受理の条件 (設計 3.2 の fail-closed のうち cli が見る分) と、証明書の G7・G9 の欄の入力。
/// 止める理由 `stop` が 1 つでもあれば証明書は出ず下ろさない (E9070)。`uncertain` は止めず数だけ載せる。
struct Gate {
    stop: Vec<String>,
    uncertain: usize,
    root_sources: usize,
    dep_sources: (usize, usize),
    const_unchecked: usize,
    lock: String,
}

/// リリースでない呼び出し (キーに入れない) 用の空の値。
fn trust_gate_none() -> Gate {
    Gate { stop: vec![], uncertain: 0, root_sources: 0, dep_sources: (0, 0), const_unchecked: 0, lock: String::new() }
}

fn trust_gate(l: &Loaded) -> Gate {
    let mut g = Gate { stop: vec![], uncertain: ROOT_UNCERTAIN.load(std::sync::atomic::Ordering::Relaxed), root_sources: 0, dep_sources: (0, 0), const_unchecked: 0, lock: String::new() };
    fn texts(p: &Package) -> Vec<&str> {
        p.sources.iter().filter(|s| !s.is_test).map(|s| s.text.as_str()).collect()
    }
    // 根: fmt(s) == s (fmt が畳めずに残した形は fmt の不動点なのでここに当たらない)。
    let own_len = crate::fmt::own_len_method(&texts(&l.pkg));
    for s in l.pkg.sources.iter().filter(|s| !s.is_test) {
        g.root_sources += 1;
        if s.error.is_none() && crate::fmt::format_source_prog(&s.text, &s.path, own_len) != s.text {
            g.stop.push(format!("{} is not in canonical form (fmt(s) != s); run `ksn fmt`", rel(&s.path)));
        }
    }
    // 依存: 利用者の規則で写し直した像が不動点であること。写し直しで文面が変わる数は証明書に載せる。
    for dp in &l.deps {
        let own_len = crate::fmt::own_len_method(&texts(dp));
        for s in dp.sources.iter().filter(|s| !s.is_test && !s.path.ends_with(".ksnh")) {
            g.dep_sources.0 += 1;
            let once = crate::fmt::format_source_prog(&s.text, &s.path, own_len);
            if once != s.text {
                g.dep_sources.1 += 1;
            }
            if s.error.is_some() || crate::fmt::format_source_prog(&once, &s.path, own_len) != once {
                g.stop.push(format!("dependency {}: {} cannot be rewritten into canonical form by this ksn (its image is not a fixed point of fmt)", dp.name, rel(&s.path)));
            }
        }
    }
    // const の初期化式の評価: 木走査の打ち切りは E4024 で検査が先に止める。KIR の参照実行だけが手数の上限に達したものはここで止める。
    g.const_unchecked = crate::const_xcheck::LAST_UNCHECKED.load(std::sync::atomic::Ordering::Relaxed);
    let cut = crate::const_xcheck::LAST_LIMIT.load(std::sync::atomic::Ordering::Relaxed);
    if cut > 0 {
        g.stop.push(format!("the evaluation of {} const / static initializer(s) was cut off by the step limit in the KIR reference executor", cut));
    }
    // G9: lock の照合は検査 (check_lock) が通っている。ruleset の記録の有無も書く。
    let v = old_lock_top(&l.pkg.root, "version").and_then(|v| v.as_integer());
    g.lock = match (l.deps.is_empty(), v) {
        (true, _) => "依存 0 本 (照合する [[package]] なし)".to_string(),
        (false, v) => format!(
            "kasane.lock (版 {}) と照合済み: 依存 {} 本の hash・署名・効果の記録が今のソースと一致 (食い違えば E90xx で止まる)。lock の ruleset: {}",
            v.map_or("?".into(), |v| v.to_string()),
            l.deps.len(),
            match old_lock_top(&l.pkg.root, "ruleset").and_then(|r| r.as_str().map(String::from)) {
                Some(r) if r == crate::cert::ruleset_id() => "この ksn と一致",
                Some(_) => "この ksn と不一致",
                None => "記録なし (`ksn lock --upgrade` で書く)",
            }
        ),
    };
    g
}

fn cert_ctx(l: &Loaded, target: &str, entry: &str, confine: Option<String>, g: &Gate) -> crate::cert::Ctx {
    let ver = |p: &Package| p.manifest.get("package").and_then(|x| x.get("version")).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let mut deps: Vec<&Package> = l.deps.iter().collect();
    deps.sort_by(|a, b| a.name.cmp(&b.name));
    let pkgs: Vec<&Package> = std::iter::once(&l.pkg).chain(deps).collect();
    let mut trusted = vec![];
    for (d, items) in crate::policy::trusted(&l.pkg, &l.deps) {
        trusted.extend(items.into_iter().map(|(i, from)| (d.clone(), i, from)));
    }
    crate::cert::Ctx {
        entry: entry.to_string(),
        target: target.to_string(),
        packages: pkgs.iter().map(|p| (p.name.clone(), ver(p), package_hash(&p.root))).collect(),
        unsafe_modules: pkgs.iter().flat_map(|p| crate::project::unsafe_modules(&p.manifest).into_iter().map(|m| (p.name.clone(), m))).collect(),
        trusted,
        native_libs: pkgs.iter().flat_map(|p| { let n = crate::project::native_libs(&p.manifest); n.archives.into_iter().chain(n.dynamic) }).collect(),
        confine,
        stdlib: crate::project::stdlib_hash(),
        sysroot: String::new(),
        uncertain: g.uncertain,
        root_sources: g.root_sources,
        dep_sources: g.dep_sources,
        const_unchecked: g.const_unchecked,
        lock: g.lock.clone(),
    }
}

/// 信頼のビルドなら `kasane.cert` を根に置く。そうでなければ (debug・bundle・wasm・untrusted-toolchain) 作らず、前のビルドの
/// 生成物が残っていれば消す (古い証明書が今の成果物のものに見えないように。手書きは印で見分けて消さない)。
fn finish_cert(root: &Path, reason: Option<&str>, job: &Option<CertJob>, exe: &Path) {
    let path = root.join(crate::cert::FILE);
    let att = crate::provenance::attestation_path(exe);
    match (reason, job.as_ref().and_then(|j| j.out.as_deref())) {
        (None, Some(t)) if fs::write(&path, t).is_ok() => {
            println!("certificate: {}", crate::cert::FILE);
            // 出どころの記録はバイナリができた後 (バイナリの SHA-256 を持つ)。書けなければ古いものを残さない。
            let file = exe.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
            match fs::read(exe).map(|b| crate::provenance::attestation(t, &b, &file)) {
                Ok(a) if fs::write(&att, &a).is_ok() => println!("attestation: {}", rel(&norm(&att))),
                _ => {
                    let _ = fs::remove_file(&att);
                }
            }
        }
        _ => {
            let _ = fs::remove_file(&att);
            if fs::read_to_string(&path).is_ok_and(|t| crate::cert::is_generated(&t)) {
                let _ = fs::remove_file(&path);
            }
        }
    }
}

fn write_trust(out: &Path, reason: Option<&str>, confine: &str) {
    let body = match reason {
        None => "trusted = true\n".to_string(),
        Some(r) => {
            println!("untrusted output: {}", r);
            format!("trusted = false\nreason = \"{}\"\n", r)
        }
    };
    // R3 (Q21): process.spawn の範囲の名前をビルドの時の PATH で解決した絶対パス (成果物が照合に使う表と同じもの)。
    let spawn = crate::allow_scope::spawn_table_now();
    let body = if spawn.is_empty() {
        body
    } else {
        let paths: Vec<String> = spawn.lines().skip(1).map(|l| format!("{:?}", l)).collect();
        format!("{}spawn = [{}]\n", body, paths.join(", "))
    };
    let _ = fs::write(out.join(TRUST_MARK), format!("{}{}", body, confine));
}
/// `target/<kind>` に置く、そのビルドのキー。バンドルが今の ksn・ソースに対応するかの判定に使う。
const BUILD_STAMP: &str = ".build-key";

/// ビルドキーの内訳: 生成条件 (ksn 本体・edition・debug/release・ターゲット・バックエンド・clang とそのバージョン・clang の追加引数)、
/// パッケージと依存のソース、stdlib、ksn 本体のバイト列。
/// バックエンドは出力が違うので (llvm と c) キーに入れる。clang を差し替えたり引数を変えたりしても前の成果物が `cache hit` で出ないように、
/// clang 自体もキーに含める。
fn build_key(l: &Loaded, release: bool, target: &str, backend: &str, gate: &Gate) -> String {
    let mut h = Sha256::new();
    let edition = l.pkg.manifest["package"].get("edition").map(|e| e.to_string()).unwrap_or_default();
    let clang = crate::toolchain::tool_env("KSN_CLANG").unwrap_or_else(|| "clang".to_string());
    let clang_args = clang_extra_args().join(" ");
    h.update(format!("{}|{}|{}|{}|{}|{}|{}|{}", VERSION, edition, if release { "release" } else { "debug" }, target, backend, clang, clang_version_line(&clang), clang_args).as_bytes());
    // `--untrusted-toolchain` の有無と、その下で読む外の道具の環境変数 (段 1c の U1)。
    h.update(format!("|untrusted={}", crate::toolchain::untrusted()).as_bytes());
    // R3: process.spawn の範囲はビルドの時の PATH で絶対パスになって成果物に焼き込まれるので、解決した表をキーに入れる。
    h.update(format!("|spawn={}", crate::allow_scope::spawn_table_now()).as_bytes());
    // G10: 証明書・埋め込みに載る sysroot の識別子 (リンクが読む crt・libgcc・libc の hash)。変われば作り直す (古い識別子の成果物を再利用しない)。
    h.update(format!("|sysroot={}", crate::lld::sysroot_id(if target == "host" { None } else { crate::kir_llvm::target_of(target) })).as_bytes());
    // R7: 強制の表も成果物に焼き込まれる。
    h.update(format!("|confine={}", crate::confine::hash(&confine_plan(l, false))).as_bytes());
    for n in crate::toolchain::TOOL_ENV {
        h.update(format!("|{}={}", n, crate::toolchain::tool_env(n).unwrap_or_default()).as_bytes());
    }
    // 証明書の G7・G9・const の欄は検査の結果と kasane.lock の照合で決まるので、リリースではキーに入れる (キャッシュした証明書が古くならない)。
    if release {
        h.update(format!("|gate={}|{}|{:?}|{}|{}", gate.uncertain, gate.root_sources, gate.dep_sources, gate.const_unchecked, gate.lock).as_bytes());
    }
    h.update(package_hash(&l.pkg.root).as_bytes());
    // 同じ内容でもルートが違えば実行時に焼き込む絶対パス (`Def.link` からの dlopen パスなど) が違う。
    // ルートをキーに入れないと、content-only のハッシュで異なる場所のパッケージがキャッシュを共有し、
    // 古い絶対パスを焼き付けたバイナリを再利用して ENOENT になる (B10)。
    h.update(l.pkg.root.to_string_lossy().as_bytes());
    // `[native]` の静的アーカイブは `kasane.toml` の字面だけでは足りない (アーカイブを組み直したら作り直す)。
    for f in crate::project::native_libs(&l.pkg.manifest).archives {
        h.update(f.as_bytes());
        let m = fs::metadata(l.pkg.root.join(&f));
        h.update(m.as_ref().map(|m| m.len()).unwrap_or_default().to_le_bytes());
        let mt = m.as_ref().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or_default();
        h.update(mt.to_le_bytes());
    }
    for dp in &l.deps {
        h.update(package_hash(&dp.root).as_bytes());
    }
    // デバッグビルドの同梱物には `tests/` (統合テスト、3.2) が入る。リリースには入れない。
    if !release {
        for s in l.pkg.sources.iter().filter(|s| s.is_test) {
            h.update(s.path.as_bytes());
            h.update(s.text.as_bytes());
        }
    }
    for s in &l.std {
        h.update(s.text.as_bytes());
    }
    // 走っている ksn 自体のハッシュ (メモ付き)。136 MB を呼び出しのたびに読んで数えるのは数秒かかる。
    if let Some(sh) = self_hash() {
        h.update(sh.as_bytes());
    } else if let Ok(exe) = std::env::current_exe() {
        h.update(fs::read(exe).unwrap_or_default());
    }
    h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

/// `clang --version` の 1 行目 (clang が起動できなければ空)。キャッシュキーに clang の世代を入れるために使う。
fn clang_version_line(clang: &str) -> String {
    match std::process::Command::new(clang).arg("--version").output() {
        Ok(o) => String::from_utf8_lossy(&o.stdout)
            .lines()
            .next()
            .unwrap_or_default()
            .to_string(),
        Err(_) => String::new(),
    }
}

/// 実行権限を付ける (Unix のみ。Windows は拡張子 .exe / .cmd で起動されるので不要)。
#[cfg(unix)]
fn set_exec(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o755));
}

#[cfg(not(unix))]
fn set_exec(_p: &Path) {}

fn cmd_build(args: &[String], preloaded: Option<&Loaded>) -> i32 {
    if let Some(msg) = unknown_flag(
        &args,
        &["--release", "--allow-bundle", "--backend", "--target", "--emit-llvm", "--emit"],
        false,
    ) {
        eprintln!("{}", msg);
        return 2;
    }
    let release = args.iter().any(|a| a == "--release");
    // リリースは旗なしなら組み込みの道具だけを使う (外の clang へ退避しない。段 1c の U1)。
    crate::toolchain::set_strict(release && !crate::toolchain::untrusted());
    // 3-2:リリースのネイティブ生成が失敗したとき、インタプリタ同梱のバンドルへ退避するのを明示的に許す。
    // デバッグ (`--release` なし) は常に退避する (理由を出す) ので、このフラグは効かない。
    let allow_bundle = args.iter().any(|a| a == "--allow-bundle");
    let backend = args.iter().position(|a| a == "--backend").and_then(|i| args.get(i + 1)).cloned().unwrap_or_else(|| "llvm".into());
    let target_arg = args.iter().position(|a| a == "--target").and_then(|i| args.get(i + 1)).cloned();
    // `--emit-llvm <ファイル>`: ネイティブを作らず、clang に渡す前の LLVM IR (`.ll`) を書き出す。
    let emit_llvm = match args.iter().position(|a| a == "--emit-llvm") {
        Some(i) => match args.get(i + 1) {
            Some(v) => Some(PathBuf::from(v)),
            None => {
                eprintln!("ksn: E9040: `--emit-llvm <ファイル>`: 出力ファイルを指定してください");
                return 1;
            }
        },
        None => None,
    };
    // `--emit obj <ファイル>`: ネイティブを作らず、リンクせずに目的ファイル (`.o`) だけを書き出す。
    // macOS 向けは Mach-O (`cf fa ed fe`)、Linux 向けは ELF。
    let emit_obj = match args.iter().position(|a| a == "--emit") {
        Some(i) => match args.get(i + 1) {
            Some(v) if v == "obj" => match args.get(i + 2) {
                Some(f) => Some(PathBuf::from(f)),
                None => {
                    eprintln!("ksn: E9040: `--emit obj <ファイル>`: 出力ファイルを指定してください");
                    return 1;
                }
            },
            _ => None,
        },
        None => None,
    };
    if backend == "clif" {
        eprintln!("ksn: E9040: `--backend clif` was removed: the Cranelift backend is gone and native generation goes through LLVM (KIR). Use `--backend llvm` (the default)");
        return 1;
    }
    if backend == "c" {
        eprintln!("ksn: E9040: `--backend c` was removed: the C backend is gone and native generation goes through LLVM (KIR). Use `--backend llvm` (the default)");
        return 1;
    }
    if backend != "llvm" {
        eprintln!("ksn: E9040: unknown backend `{}` (expected llvm)", backend);
        return 1;
    }
    // `--target` (省略か `host` は今の機械)。対応は x86_64-linux-gnu と aarch64-linux-gnu (`kir_llvm::TARGETS`)。
    let explicit = target_arg.as_deref().is_some_and(|t| t != "host");
    let target = target_arg.clone().unwrap_or_else(|| "host".into());
    let tgt = if explicit {
        match crate::kir_llvm::target_of(&target) {
            Some(t) => Some(t),
            None => {
                let names: Vec<&str> = crate::kir_llvm::TARGETS.iter().map(|t| t.name).collect();
                eprintln!("ksn: E9040: unsupported target `{}` (supported: {})", target, names.join(", "));
                return 1;
            }
        }
    } else {
        crate::kir_llvm::host_target()
    };
    // `usize` / `isize` / ポインタの幅を対象から決める (検査のリテラル範囲と KIR の大きさの両方が読む)。
    let _width = crate::ptrwidth::Guard::set(tgt.map_or(64, |t| t.ptr_bits));
    // 対象が今の機械なら、インタプリタ同梱のバンドル (ホストの ksn のコピー) もそのまま動く。違えば作らない。
    let runs_here = !explicit || tgt == crate::kir_llvm::host_target();
    let mut rep = Report::new(false);
    let root = match find_root() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 1;
        }
    };
    let (l, prog, user) = match full_check(&root, &mut rep, false) {
        Ok(x) => x,
        Err(e) => {
            rep.add(&e.code, &e.msg, None, 1, 1, true);
            rep.flush();
            return 1;
        }
    };
    let _ = preloaded;
    rep.flush();
    if rep.fatal() {
        return 1;
    }
    // `--emit-llvm <ファイル>`: ネイティブを作らず、clang に渡す前の LLVM IR (`.ll`) を書き出して終了する。
    // キャッシュ・バンドル・インタプリタ退避は行わない。
    if let Some(emit_path) = &emit_llvm {
        let entry = match l.pkg.entry() {
            Some(e) => e,
            None => {
                eprintln!("ksn: E9040: `--emit-llvm` needs an entry point (`entry` in kasane.toml)");
                return 1;
            }
        };
        let p = prog.as_ref().expect("entry is set");
        let test_files: std::collections::HashSet<&str> =
            l.pkg.sources.iter().filter(|s| s.is_test).map(|s| s.path.as_str()).collect();
        let mut user_ll: Vec<usize> = user.iter().copied().filter(|&i| !test_files.contains(p.defs[i].file.as_str())).collect();
        let dep_files: std::collections::HashSet<&str> =
            l.deps.iter().flat_map(|dp| dp.sources.iter().map(|s| s.path.as_str())).collect();
        user_ll.extend((0..p.defs.len()).filter(|&i| dep_files.contains(p.defs[i].file.as_str())));
        let lo = crate::kir_lower::lower_program(p, &user_ll, Some(&entry));
        if lo.module.find(&entry).is_none() {
            eprintln!("ksn: E9040: `--emit-llvm`: entry `{}` cannot be lowered to LLVM IR", entry);
            return 1;
        }
        let roots: Vec<&str> = vec![&entry, crate::kir_lower::debug::ENTRY_DEBUG];
        let m = lo.module.reachable_from(&roots);
        let ll = match crate::kir_llvm::emit_program(&m, &entry, tgt, untrusted_reason(true, release, false, tgt).is_none()) {
            Ok(ll) => ll,
            Err(e) => {
                eprintln!("ksn: E9040: `--emit-llvm`: {}", e);
                return 1;
            }
        };
        if let Err(e) = fs::write(emit_path, &ll) {
            eprintln!("ksn: {} を書けない: {}", emit_path.display(), e);
            return 1;
        }
        println!("wrote {}", emit_path.display());
        return 0;
    }
    // `--emit obj <ファイル>`: リンクせずに目的ファイル (`.o`) だけを書き出して終了する。
    if let Some(emit_path) = &emit_obj {
        let entry = match l.pkg.entry() {
            Some(e) => e,
            None => {
                eprintln!("ksn: E9040: `--emit obj` needs an entry point (`entry` in kasane.toml)");
                return 1;
            }
        };
        let p = prog.as_ref().expect("entry is set");
        let test_files: std::collections::HashSet<&str> =
            l.pkg.sources.iter().filter(|s| s.is_test).map(|s| s.path.as_str()).collect();
        let mut user_ll: Vec<usize> = user.iter().copied().filter(|&i| !test_files.contains(p.defs[i].file.as_str())).collect();
        let dep_files: std::collections::HashSet<&str> =
            l.deps.iter().flat_map(|dp| dp.sources.iter().map(|s| s.path.as_str())).collect();
        user_ll.extend((0..p.defs.len()).filter(|&i| dep_files.contains(p.defs[i].file.as_str())));
        let lo = crate::kir_lower::lower_program(p, &user_ll, Some(&entry));
        if lo.module.find(&entry).is_none() {
            eprintln!("ksn: E9040: `--emit obj`: entry `{}` cannot be lowered to LLVM IR", entry);
            return 1;
        }
        let roots: Vec<&str> = vec![&entry, crate::kir_lower::debug::ENTRY_DEBUG];
        let m = lo.module.reachable_from(&roots);
        let ll = match crate::kir_llvm::emit_program(&m, &entry, tgt, untrusted_reason(true, release, false, tgt).is_none()) {
            Ok(ll) => ll,
            Err(e) => {
                eprintln!("ksn: E9040: `--emit obj`: {}", e);
                return 1;
            }
        };
        let opt = if release { "-O3" } else { "-O1" };
        let triple = ll.lines().find_map(|l| l.strip_prefix("target triple = \"")).and_then(|r| r.split('"').next()).unwrap_or("");
        #[cfg(feature = "embedded-llvm")]
        let res = if crate::lld::enabled() {
            crate::embed_llvm::ir_to_object(&ll, opt, &triple, emit_path)
        } else {
            Err("組み込みの LLVM が無い (`embedded-llvm` feature が必要)".into())
        };
        #[cfg(not(feature = "embedded-llvm"))]
        let res: Result<(), String> = {
            let _ = (opt, &triple);
            Err("組み込みの LLVM が無い (`embedded-llvm` feature が必要)".into())
        };
        match res {
            Ok(()) => {
                println!("wrote {}", emit_path.display());
                return 0;
            }
            Err(e) => {
                eprintln!("ksn: E9040: `--emit obj`: {}", e);
                return 1;
            }
        }
    }
    let kind = if release { "release" } else { "debug" };
    // 信頼のビルドの受理の条件 (証明書の fail-closed、設計 3.2)。満たさなければ証明書も下ろしも出さない。
    let gate = if release { trust_gate(&l) } else { trust_gate_none() };
    if release && l.pkg.entry().is_some() && untrusted_reason(true, release, allow_bundle, tgt).is_none() && !gate.stop.is_empty() {
        for w in &gate.stop {
            eprintln!("ksn: E9070: {}", w);
        }
        eprintln!("ksn: E9070: the trusted build (`ksn build --release`) is not issued; fix the above, or build without a certificate (`--untrusted-toolchain` or a debug build)");
        // 前のビルドの証明書が今の入力のものに見えないように、生成した印のあるものは消す (手書きは消さない)。
        let cp = l.pkg.root.join(crate::cert::FILE);
        if fs::read_to_string(&cp).is_ok_and(|t| crate::cert::is_generated(&t)) {
            let _ = fs::remove_file(&cp);
        }
        return 1;
    }
    let key = build_key(&l, release, &target, &backend, &gate);
    let (cdir, _nocache_guard) = safe_cache_dir();
    // 起動のたびに、古い識別子の `ksn` の共有実体を掃除する (ksn を作り直すたびに 1 本ずつ増えないように)。
    prune_shared(&cdir, env!("KSN_BUILD_ID"));
    let cached = cdir.join(&key);
    if cached.is_dir() && !entry_intact(&cached, !(release && !allow_bundle && l.pkg.entry().is_some())) {
        eprintln!("ksn: cache entry {} failed its integrity check; rebuilding", cached.display());
        let _ = fs::remove_dir_all(&cached);
    }
    if cached.is_dir() {
        let _ = fs::write(cached.join(".used"), "");
        println!("cache hit");
    } else {
        // 一時ディレクトリはプロセスごと (同じキーの並行ビルドが互いの作業中のものを消さない)。
        let tmp = cdir.join(format!("{}.tmp{}", key, std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        if let Ok(exe) = std::env::current_exe() {
            // `ksn` は 1 つの識別子につき 1 本だけキャッシュの直下 (`ksn-<識別子>`) に置き、各エントリはそのハードリンクにする。
            let shared = cdir.join(format!("ksn-{}", env!("KSN_BUILD_ID")));
            if shared.exists() && !is_self(&shared) {
                eprintln!("ksn: shared {} does not match the running ksn; replacing it", shared.display());
                let _ = fs::remove_file(&shared);
            }
            if !shared.exists() {
                let t = cdir.join(format!("ksn-{}.{}.tmp", env!("KSN_BUILD_ID"), std::process::id()));
                link_or_copy(&exe, &t);
                if fs::rename(&t, &shared).is_err() {
                    let _ = fs::remove_file(&t);
                }
            }
            // 使った印は `ksn-<識別子>.used` に書く (古い識別子の掃除で最近使ったものを残すため)。
            // 共有実体の mtime は触らない: ハードリンクの ksn は走っている ksn と同じ inode なので、
            // 触ると実行体のメタデータが変わり、ハッシュのメモが毎回外れて 136 MB を数え直していた。
            let _ = fs::write(cdir.join(format!("ksn-{}.used", env!("KSN_BUILD_ID"))), "");
            link_or_copy(if shared.exists() { &shared } else { &exe }, &tmp.join(exe_name()));
        }
        copy_tree(&stdlib_dir(), &tmp.join("stdlib"), &[]);
        let pk = tmp.join("pkg");
        let mut skip: Vec<&str> = vec!["target", "__pycache__", ".git"];
        // KSN_CACHE_DIR がパッケージの中を指すと、バンドル時にパッケージと一緒にコピーされて
        // `pkg/<キャッシュ>/…/pkg/…` と入れ子に膨らむ。最上位の名前を除く。
        let cdir = cache_dir();
        if let Ok(rel) = cdir.strip_prefix(&l.pkg.root) {
            if let Some(top) = rel.iter().next().and_then(|n| n.to_str()) {
                if !top.starts_with('.') && !skip.contains(&top) {
                    skip.push(top);
                }
            }
        }
        copy_tree(&l.pkg.root, &pk, &skip);
        if release {
            // 3.2: テストはリリースビルドから除外する (統合テストのファイルも同梱しない)。
            let _ = fs::remove_dir_all(pk.join("tests"));
        }
        for dp in &l.deps {
            copy_tree(&dp.root, &pk.join("vendor").join(&dp.name), &["target", "__pycache__", ".git"]);
        }
        let _ = fs::write(tmp.join(".used"), "");
        write_manifest(&tmp, &bundle_skip());
        if let Err(e) = fs::rename(&tmp, &cached) {
            // 同じキーを並行にビルドした別のプロセスが先に置いた。中身は同じなので、それを使う。
            let _ = fs::remove_dir_all(&tmp);
            if !cached.is_dir() {
                eprintln!("ksn: cannot store the build in the cache {}: {}", cached.display(), e);
                return 1;
            }
        }
        evict(&cdir, &key);
    }
    // 既定 (`--target` なし) は従来どおり `target/<kind>`。`--target` を付けたときは `target/<三つ組>/<kind>`。
    let out = if explicit { l.pkg.root.join("target").join(&target).join(kind) } else { l.pkg.root.join("target").join(kind) };
    let _ = fs::remove_dir_all(&out);
    let name = l.pkg.name.clone();
    // リリースで実行ファイルを作るときは、インタプリタ同梱のバンドル (ksn の写しを含む) を `target` に書かない (失敗したら退避せず止まる)。
    let skip_bundle = release && !allow_bundle && l.pkg.entry().is_some();
    if runs_here && skip_bundle {
        let _ = fs::create_dir_all(&out);
        let _ = fs::write(out.join(BUILD_STAMP), &key);
    } else if runs_here {
        copy_entry(&cached, &out);
        let _ = fs::write(out.join(BUILD_STAMP), &key);
        // %~dp0 は常に絶対パス。sh 版は $0 (相対パス・PATH 経由の名前) を絶対パスに直してから
        // pkg へ cd する (cd 後に相対パスの $d/ksn を exec すると失敗するため)。
        let _ = fs::write(out.join(format!("{}.cmd", name)), "@echo off\r\nset KSN_STDLIB=%~dp0stdlib\r\ncd /d \"%~dp0pkg\"\r\n\"%~dp0ksn.exe\" _exec %*\r\n");
        let launcher = out.join(&name);
        let _ = fs::write(&launcher, LAUNCHER_SH);
        set_exec(&launcher);
    } else {
        let _ = fs::create_dir_all(&out);
    }
    let prog = prog.unwrap();
    // `[native]` の C のライブラリ (3.8)。実行ファイルのリンクにだけ効く (wasm32 は C のライブラリを持てない)。
    let nat = crate::project::native_libs(&l.pkg.manifest);
    let nat_args = nat.link_args(&l.pkg.root);
    if !nat.is_empty() && crate::kir_llvm::is_wasm(tgt) {
        eprintln!("ksn: E9040: `[native]` libraries cannot be linked into a wasm32 target (remove `[native]` from kasane.toml or build for a native target)");
        return 1;
    }
    let entry = l.pkg.entry();
    // 出力の拡張子は「今 ksn が動いている機械」(cfg!(windows)) ではなく「ビルド対象の三つ組」で決める。
    // Windows 用の ksn.exe を wine などで別プラットフォーム上で動かすと cfg!(windows) は true のままになり、
    // wasm 対象でも `.exe` がつく。`is_windows(tgt)` は `None` を安全に扱う（false を返す）。
    let exe = out.join(if crate::kir_llvm::is_windows(tgt) {
        format!("{}.exe", name)
    } else if crate::kir_llvm::is_wasm(tgt) {
        format!("{}.wasm", name)
    } else {
        // Linux などでは拡張子なし。バンドルの起動スクリプトも同じ名前なので、ネイティブができれば置き換わる。
        name.to_string()
    });
    // 旧名 (`<名前>.native`) が前のビルドから残っていたら消す (古い実行ファイルを走らせない)。
    let _ = fs::remove_file(out.join(format!("{}.native", name)));
    let _ = fs::remove_file(&exe);
    // キャッシュに同じキーの生成物があれば複製し、コンパイルとリンクを省く。
    let stored = cached.join(ARTIFACT_DIR).join(exe.file_name().expect("exe has a file name"));
    // 信頼のビルドの証明書は成果物の隣 (`<名前>.cert`) に保存してあり、無ければキャッシュを使わず作り直す。
    let mut cert_job = (entry.is_some() && untrusted_reason(true, release, allow_bundle, tgt).is_none())
        .then(|| CertJob { ctx: cert_ctx(&l, &target, entry.as_deref().unwrap_or(""), confine_target(tgt).then(|| crate::confine::hash(&confine_plan(&l, false))), &gate), out: None });
    let reused = entry.is_some() && artifact_intact(&stored, &stored) && (cert_job.is_none() || stored.with_extension("cert").is_file()) && fs::copy(&stored, &exe).is_ok() && artifact_intact(&stored, &exe);
    let native: Result<(), String> = match &entry {
        _ if reused => {
            if let Some(j) = cert_job.as_mut() {
                j.out = fs::read_to_string(stored.with_extension("cert")).ok();
            }
            Ok(())
        }
        None => Err("library package".into()),
        Some(e) => {
            let test_files: std::collections::HashSet<&str> =
                l.pkg.sources.iter().filter(|s| s.is_test).map(|s| s.path.as_str()).collect();
            let mut user: Vec<usize> = user.iter().copied().filter(|&i| !test_files.contains(prog.defs[i].file.as_str())).collect();
            // 依存パッケージの関数・型も機械語にする (到達できるものだけが出力される)。
            let dep_files: std::collections::HashSet<&str> =
                l.deps.iter().flat_map(|dp| dp.sources.iter().map(|s| s.path.as_str())).collect();
            user.extend((0..prog.defs.len()).filter(|&i| dep_files.contains(prog.defs[i].file.as_str())));
            // 下ろせない・clang が無いなどなら、理由を出してインタプリタ同梱のバンドルだけにする。
            let t_cc = std::time::Instant::now();
            let confine = confine_target(tgt).then(|| crate::confine::render(&confine_plan(&l, false)));
            let r = build_llvm(&prog, &user, e, &exe, release, Tgt { ir: tgt, clang: if explicit { tgt } else { None } }, &nat_args, confine.as_deref(), cert_job.as_mut());
            if std::env::var_os("KSN_TIME").is_some() {
                eprintln!("KSN_TIME compile_llvm_total={:.2} [ms]", t_cc.elapsed().as_secs_f64() * 1e3);
            }
            r
        }
    };
    if native.is_ok() && !reused {
        store_artifact(&cdir, &key, &exe, cert_job.as_ref().and_then(|j| j.out.as_deref()));
    }
    // 出した IR の検査の違反 (E9042) は処理系の不具合: debug でもバンドルへ退避せずに止める (段 1c の IR)。
    if let Err(why) = &native {
        if why.starts_with("E9042") || why.starts_with("E9067") {
            let _ = fs::remove_dir_all(&out);
            eprintln!("ksn: {}", why);
            return 1;
        }
    }
    if !runs_here {
        // 対象が今の機械でないときは、バンドル (ホストの ksn) で退避できない。作れなければ理由を出して失敗する。
        return match native {
            Ok(()) => {
                println!("native executable: {}", rel(&norm(&exe)));
                write_trust(&out, untrusted_reason(true, release, allow_bundle, tgt), &confine_lines(&l, true, tgt));
                finish_cert(&l.pkg.root, untrusted_reason(true, release, allow_bundle, tgt), &cert_job, &exe);
                println!("built {} ({}, target {}; cross-compiled, not run here)", rel(&norm(&out)), kind, target);
                0
            }
            Err(why) => {
                let _ = fs::remove_dir_all(&out);
                eprintln!("ksn: E9040: cannot make a native executable for target {}: {}", target, why);
                1
            }
        };
    }
    if let Err(why) = &native {
        // ライブラリ (entry なし) は実行ファイルを作らないものなので、退避の対象ではなく従来どおり扱う。
        // 手書きの `Drop` があるパッケージは、バンドル (木走査) が `Drop` を呼ばないので、debug でも退避しない。
        if entry.is_some() && (has_user_drop(&l, &prog, &user) || (release && !allow_bundle)) {
            // 3-2: リリースは退避しない。作りかけの target/release を残さず、理由と逃げ道を出して失敗する。
            let _ = fs::remove_dir_all(&out);
            eprintln!(
                "ksn: E9040: `ksn build --release` cannot make a native executable: {}. Release builds (and packages with a hand-written `core.ops.Drop`, which the interpreter bundle does not run) do not fall back to the interpreter bundle. Fix the cause, or (without a hand-written Drop) build without `--release` or pass `--allow-bundle` to accept the bundle",
                why
            );
            return 1;
        }
    }
    let native_ok = native.is_ok();
    let unix_bundle = runs_here && !skip_bundle && !crate::kir_llvm::is_windows(tgt) && !crate::kir_llvm::is_wasm(tgt);
    if !native_ok && unix_bundle {
        // 失敗した作りかけの `<名前>` を、バンドルの起動スクリプトに戻す。
        let launcher = out.join(&name);
        let _ = fs::write(&launcher, LAUNCHER_SH);
        set_exec(&launcher);
    }
    let _ = fs::write(out.join(ARTIFACT_MARK), if native_ok { "native\n" } else { "bundle\n" });
    match native {
        Ok(()) => println!("native executable: {}", rel(&norm(&exe))),
        Err(e) => println!("native backend skipped: {}; the interpreter bundle is used", e),
    }
    write_trust(&out, untrusted_reason(native_ok, release, allow_bundle, tgt), &confine_lines(&l, native_ok, tgt));
    finish_cert(&l.pkg.root, untrusted_reason(native_ok, release, allow_bundle, tgt), &cert_job, &exe);
    if native_ok && skip_bundle {
        println!("built {} ({}, target {}; native executable only, no interpreter bundle)", rel(&norm(&out)), kind, target);
    } else if native_ok {
        println!("built {} ({}, target {}; native executable + portable interpreter bundle)", rel(&norm(&out)), kind, target);
    } else {
        println!("built {} ({}, target {}; portable interpreter bundle)", rel(&norm(&out)), kind, target);
    }
    if native_ok {
        println!("built: {} (native)", rel(&norm(&exe)));
    } else {
        println!("built: {} (interpreter bundle: native build was skipped)", rel(&norm(&out)));
    }
    0
}

/// `ksn build --backend llvm`: 入口の関数から届く関数すべてを KIR に下ろし、LLVM IR を作って clang で実行ファイルにする (設計_KIR.md 12.3)。
/// 下ろせない関数が 1 つでもあれば、理由を `Err` で返す (呼び出し側が既定の経路へ退避する)。
fn build_llvm(prog: &Program, user: &[usize], entry: &str, exe: &Path, release: bool, tg: Tgt, nat: &[String], confine: Option<&str>, cert: Option<&mut CertJob>) -> Result<(), String> {
    let lo = crate::kir_lower::lower_program(prog, user, Some(entry));
    match llvm_exe(lo, entry, exe, release, tg, nat, confine, cert) {
        Ok(()) => Ok(()),
        Err(BuildFail::Unsupported(unsupported)) => Err(format_reasons(prog, &unsupported, entry, if release { Some(20) } else { None })),
        Err(BuildFail::Tool(s)) => Err(s),
    }
}

/// LLVM IR の対象 (`ir`: triple と datalayout を書く) と、clang に渡す対象 (`clang`: `--target` を付けるのは明示された対象だけ)。
#[derive(Clone, Copy)]
struct Tgt {
    ir: Option<crate::kir_llvm::Target>,
    clang: Option<crate::kir_llvm::Target>,
}


/// `ksn test --both` の LLVM 側: テスト `ti` を入口にして KIR → LLVM → clang の実行ファイルを作る (`target/test-llvm/`)。
/// 下ろせない・clang が無いなどで作れなければ理由を返す (呼び出し側がバンドルへ退避する)。
fn build_llvm_test(root: &Path, prog: &Program, user: &[usize], ti: usize, nat: &[String], confine: Option<&str>) -> Result<PathBuf, String> {
    let d = &prog.defs[ti];
    let lo = crate::kir_lower::lower_test(prog, user, ti);
    let dir = root.join("target").join("test-llvm");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let exe = dir.join(format!("{}_{}{}", ti, test_stem(&d.name), if cfg!(windows) { ".exe" } else { "" }));
    let _ = fs::remove_file(&exe);
    match llvm_exe(lo, &d.name, &exe, false, Tgt { ir: crate::kir_llvm::host_target(), clang: None }, nat, confine, None) {
        Ok(()) => Ok(exe),
        Err(BuildFail::Unsupported(unsupported)) => Err(format_reasons(prog, &unsupported, &d.name, None)),
        Err(BuildFail::Tool(s)) => Err(s),
    }
}

/// テストの FQN を、実行ファイル名に使える形にする。
fn test_stem(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '.' { c } else { '_' }).collect()
}

/// 下ろしの失敗原因。`Unsupported` は下ろせない関数の一覧（呼び出し側でファイル・行を付けて出力する）、
/// `Tool` は clang / IR 出力などツール側の生のエラー文字列。
enum BuildFail {
    Unsupported(Vec<(String, String)>),
    Tool(String),
}

/// 下ろし済みの `lo` から、入口 `entry` の実行ファイル `exe` を作る。入口が下ろせれば `Ok(())` を返す。
/// 入口が下ろせなければ、`lo.unsupported` にある下ろせない関数の理由を全件 `Err` で返す
/// (呼び出し側でファイル・行を付けて出力する)。
fn llvm_exe(lo: crate::kir_lower::Lowered, entry: &str, exe: &Path, release: bool, tg: Tgt, nat: &[String], confine: Option<&str>, cert: Option<&mut CertJob>) -> Result<(), BuildFail> {
    if lo.module.find(entry).is_none() {
        return Err(BuildFail::Unsupported(lo.unsupported.clone()));
    }
    if std::env::var_os("KSN_DUMP_KIR").is_some() {
        for (f, why) in &lo.unsupported {
            eprintln!("kir: 未対応 {}: {}", f, why);
        }
    }
    // wasm32 は `ksn_` の関数 (JS から呼ぶ export、WASM ABI) も根にする。ほかの三つ組は出力を変えない。
    let mut roots: Vec<String> = vec![entry.to_string(), crate::kir_lower::debug::ENTRY_DEBUG.to_string()];
    if crate::kir_llvm::is_wasm(tg.ir) {
        roots.extend(lo.module.funcs.iter().filter(|f| crate::kir_llvm::wasm_export_name(&f.key).is_some()).map(|f| f.key.clone()));
        // JS の完了を待つ入口 (`await_js`): `ksn_resume` が使う関数 (結果の置き場・再開・待ちの有無) を根にする。
        if crate::kir_llvm::await_mode(&lo.module) {
            roots.extend(["ksn.js.put".to_string(), format!("{}.resume", entry), format!("{}.pending", entry)]);
        }
    }
    let refs: Vec<&str> = roots.iter().map(|s| s.as_str()).collect();
    let m = lo.module.reachable_from(&refs);
    // 信頼のビルド: KIR の文面を印字して読み戻し、検算器が確かめた文面と kir_llvm が翻訳するものを同じにする (SOUND-9)。
    // 検算器が拒む形は証明書も下ろしも出さず止める (fail-closed、E9067)。
    let mut embed = None;
    let m = match cert {
        Some(j) => {
            j.ctx.sysroot = crate::lld::sysroot_id(tg.ir);
            let text = crate::kir::print_module(&m);
            let m2 = crate::kir::parse_module(&text).map_err(|e| BuildFail::Tool(format!("E9067: the KIR text does not read back (compiler bug, please report): {}", e)))?;
            let c = crate::cert::make(&m2, &text, &j.ctx).map_err(|w| BuildFail::Tool(format!("E9067: the verifier rejected the final KIR, so no certificate is issued (compiler bug, please report): {}", w.join("; "))))?;
            embed = Some(crate::provenance::embed_ir(&c, crate::kir_llvm::is_windows(tg.ir), crate::kir_llvm::is_macos(tg.ir)));
            j.out = Some(c);
            m2
        }
        None => m,
    };
    // 信頼のビルドは深さの検査の省略を使わない (段 3・SOUND-9)。
    let mut ll = crate::kir_llvm::emit_program(&m, entry, tg.ir, untrusted_reason(true, release, false, tg.ir).is_none()).map_err(|e| BuildFail::Tool(e))?;
    // G10: 証明書の hash・ksn・sysroot の識別子をバイナリに埋める (証明書の本文は埋めない)。
    if let Some(e) = embed {
        ll.push_str(&e);
    }
    // R7: G14 の表を定数として埋め込む (`.preinit_array` の `ksn_rt_confine` が読む。実行時に外す口は無い)。
    if let Some(t) = confine {
        crate::kir_llvm::embed_confine(&mut ll, t);
    }
    clang_ll(&ll, exe, if release { "-O3" } else { "-O1" }, tg.clang, nat).map_err(|e| BuildFail::Tool(e))
}

/// `lo.unsupported` の `(関数FQN, 理由)` を、プログラムの定義からファイル・行を付けて
/// 「関数ごとに 1 行」のメッセージにする。`entry` が指定されるとその理由を先頭に出す
/// (ユーザが下ろそうとした入口が最も目立つように)。`max` が `Some(n)` のときは先頭 `n` 件だけ出し、
/// 超えた分は「... 他 N 件」と件数を出す。
/// 下ろしの理由 (内部の文言) を利用者向けの文に直す。構文の名前と「行 N」はそのまま残し、
/// 直し方が決まっている形には回避策を添える (E9040 の本文・`--native-required` の失敗)。
fn user_reason_text(why: &str) -> String {
    let mut s = why
        .replace(" は段階 1 の対象外", " is not supported by native code yet")
        .replace(" は未対応", " is not supported by native code yet")
        .replace(" が未対応", " is not supported by native code yet")
        .replace("は段階 1 の対象外", " is not supported by native code yet")
        .replace("は未対応", " is not supported by native code yet")
        .replace("が未対応", " is not supported by native code yet")
        .replace("段階 1 の対象外", "is not supported by native code yet")
        .replace("段階 1 の対象", "is only supported by native code for")
        .replace("段階 1 にない", "is not supported by native code yet")
        .replace("この型は KIR の型表に入らない", "native code cannot lay out this type")
        .replace("が型表に戻せない", " cannot be laid out for native code")
        .replace("型表に戻せない", "cannot be laid out for native code");
    if s.contains("hint:") {
        return s;
    }
    if why.contains("&mut の受け手") || why.contains("受け手や引数") {
        s.push_str(" — hint: the receiver is a reference: bind `let v = *x` first, then call the method on `v`");
    } else if why.contains("メソッド flush") {
        s.push_str(" — hint: chained `stdout().flush()` is not supported: bind the stdout handle first (`let out = std.io.stdout()`), then `out.flush()`");
    }
    s
}

fn format_reasons(prog: &Program, unsupported: &[(String, String)], entry: &str, max: Option<usize>) -> String {
    let limit = max.unwrap_or(usize::MAX);
    // 入口の理由を先頭に、それ以外を元の順序でその後ろに。
    let entry_pos = unsupported.iter().position(|(fq, _)| fq == entry);
    let mut ordered: Vec<&(String, String)> = Vec::new();
    if let Some(pos) = entry_pos {
        ordered.push(&unsupported[pos]);
    }
    for (i, item) in unsupported.iter().enumerate() {
        if entry_pos.map_or(false, |p| i == p) { continue; }
        ordered.push(item);
    }
    let mut lines: Vec<String> = Vec::new();
    for (fq, why) in ordered.iter().take(limit) {
        let loc = prog
            .defs
            .iter()
            .find(|d| d.name == **fq)
            .map(|d| format!("{}:{}", d.file, d.line))
            .unwrap_or_else(|| fq.clone());
        lines.push(format!("{} を KIR に下ろせない ({}): {}", fq, loc, user_reason_text(why)));
    }
    if let Some(max) = max {
        if unsupported.len() > max {
            lines.push(format!("... 他 {} 件が下ろせない", unsupported.len() - max));
        }
    }
    lines.join("\n")
}

/// クロスコンパイルの clang の引数 (対象を明示したときだけ)。`--target` と、ターゲットの C の開発ファイル・libc の探索先。
/// sysroot は使わない: aarch64 の `libc.so` / `libm.so` はリンカスクリプトで絶対パスを書いており、`--sysroot` を付けると
/// GNU ld / lld がそれに sysroot を二重に前置して見つからなくなる。代わりに `-isystem` と `-L` で同じ場所を探させる。
/// 探索先は `KSN_SYSROOT` で上書きできる (空なら対象の既定)。
fn clang_target_args(t: Option<crate::kir_llvm::Target>) -> Vec<String> {
    let Some(t) = t else { return vec![] };
    let mut a = vec![format!("--target={}", t.name)];
    let root = crate::toolchain::tool_env("KSN_SYSROOT").filter(|s| !s.is_empty()).or_else(|| (!t.sysroot.is_empty()).then(|| t.sysroot.to_string()));
    if let Some(r) = root {
        a.push("-isystem".into());
        a.push(format!("{}/include", r));
        a.push(format!("-L{}/lib", r));
        // crt とコンパイラの実行時 (libgcc) は、GCC の構成の下にある。Debian の `gcc-<arch>` の場所を使う。
        if let Some(g) = gcc_install_dir(t.name) {
            a.push(format!("--gcc-install-dir={}", g));
        }
    }
    a
}

/// `/usr/lib/gcc-cross/<三つ組>/<版>` のうち版が最も新しいもの (クロス GCC の構成の場所)。無ければ `None`。
fn gcc_install_dir(triple: &str) -> Option<String> {
    let base = Path::new("/usr/lib/gcc-cross").join(triple);
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    for e in fs::read_dir(&base).ok()?.flatten() {
        let p = e.path();
        let ver: Option<Vec<u32>> = e.file_name().to_string_lossy().split('.').map(|x| x.parse().ok()).collect();
        if let Some(v) = ver.filter(|_| p.is_dir()) {
            if best.as_ref().is_none_or(|(b, _)| v > *b) {
                best = Some((v, p));
            }
        }
    }
    best.map(|(_, p)| p.display().to_string())
}

/// 環境変数 `KSN_CLANG_ARGS` (空白区切り) の clang への追加の引数。試験が `-fsanitize=address -g` などを渡すための隠し機能。
/// 未設定なら空 (既定の挙動は変わらない)。
/// IR が C の実行時補助 (`kir_rt.c`) や OS ランタイム (`sysrt.c`) を要するなら、
/// それらを `src` の隣に書いて、clang に足す引数 (`-x c <path>` の繰り返し) を返す。
fn runtime_c_args(ll: &str, src: &Path) -> Vec<String> {
    let mut args = Vec::new();
    let c = src.with_extension("rt.c");
    if crate::kir_llvm::needs_runtime(ll) && fs::write(&c, crate::kir_llvm::RUNTIME_C).is_ok() {
        args.push("-x".into());
        args.push("c".into());
        args.push(c.display().to_string());
    }
    if ll.contains("@ksn_rt_sys_") {
        let c = src.with_extension("sys.c");
        if fs::write(&c, include_str!("sysrt.c")).is_ok() {
            args.push("-x".into());
            args.push("c".into());
            args.push(c.display().to_string());
        }
    }
    // std.display の実行時 (段 2a の EF16)。io.display を使うプログラムだけに入れる。
    if ll.contains("@ksn_rt_display_") {
        let c = src.with_extension("display.c");
        if fs::write(&c, include_str!("display_rt.c")).is_ok() {
            args.push("-x".into());
            args.push("c".into());
            args.push(c.display().to_string());
        }
    }
    args
}

/// wasm32-unknown-unknown の実行時 (C) と、libc の見出しの最小 (`src/wasm/`)。`wasm_link` が一時の場所へ書く。
const WASM_RT: &str = include_str!("wasm/rt.c");
const WASM_KIR_RT: &str = include_str!("kir_rt.c");
/// wasm32-wasi だけ: WASI の入口 (`_start`)、`ksn_write` / `ksn_exit` / `getenv`、`ksn_rt_sys_*` (std.fs・時刻・乱数・環境)。
const WASM_WASI_RT: &str = include_str!("wasm/wasi.c");
const WASM_HEADERS: [(&str, &str); 4] = [
    ("stdio.h", include_str!("wasm/include/stdio.h")),
    ("stdlib.h", include_str!("wasm/include/stdlib.h")),
    ("string.h", include_str!("wasm/include/string.h")),
    ("math.h", include_str!("wasm/include/math.h")),
];

/// LLVM IR を `wasm32-unknown-unknown` の素の `.wasm` にする (修正プラン 5-3)。`wasm32-wasi` なら WASI preview 1 の `.wasm` にする。
/// clang で IR と実行時 (`rt.c`、`kir_rt.c`、WASI なら `wasi.c`) をそれぞれ wasm32 の目的ファイルにし、`wasm-ld` でつなぐ。
/// 未定義の記号は `ksn_write` と `ksn_exit` (素の wasm) と、IR が `wasm-import-name` で宣言した JS の import (`link "env:名前"`) だけ import として許す (それ以外は、リンクが失敗して理由が出る)。
/// WASI の import (`wasi_snapshot_preview1`) は `wasi.c` が import 属性つきで宣言するので、許可の一覧には要らない。
/// 道具は `KSN_CLANG` / `KSN_WASM_LD` で上書きできる (既定は `clang` と `wasm-ld-20`、無ければ `wasm-ld`)。
fn wasm_link(ll: &str, exe: &Path, opt: &str, target: Option<crate::kir_llvm::Target>) -> Result<(), String> {
    let wasi = crate::kir_llvm::is_wasi(target);
    let clang = crate::toolchain::tool_env("KSN_CLANG").unwrap_or_else(|| "clang".to_string());
    let ld = crate::toolchain::tool_env("KSN_WASM_LD").filter(|s| !s.is_empty()).unwrap_or_else(|| "wasm-ld-20".to_string());
    let dir = exe.with_extension("wasm.d");
    let _ = fs::remove_dir_all(&dir);
    let inc = dir.join("include");
    fs::create_dir_all(&inc).map_err(|e| format!("{} を作れない: {}", inc.display(), e))?;
    let put = |p: PathBuf, s: &str| fs::write(&p, s).map_err(|e| format!("{} を書けない: {}", p.display(), e));
    for (name, text) in WASM_HEADERS {
        put(inc.join(name), text)?;
    }
    let (ir, rt, krt, allow) = (dir.join("ir.ll"), dir.join("rt.c"), dir.join("kir_rt.c"), dir.join("allow.txt"));
    put(ir.clone(), ll)?;
    put(rt.clone(), WASM_RT)?;
    put(krt.clone(), WASM_KIR_RT)?;
    let wasi_c = dir.join("wasi.c");
    if wasi {
        put(wasi_c.clone(), WASM_WASI_RT)?;
    }
    // 未定義の記号として許すのは、`ksn_write` `ksn_exit` と、IR が `wasm-import-name` で宣言した JS の import (`link "env:名前"`) だけ。
    let mut names: Vec<&str> = vec!["ksn_write", "ksn_exit"];
    names.extend(ll.split("\"wasm-import-name\"=\"").skip(1).filter_map(|p| p.split('"').next()));
    put(allow.clone(), &(names.join("\n") + "\n"))?;
    let (oir, ort, okrt, owasi) = (dir.join("ir.o"), dir.join("rt.o"), dir.join("kir_rt.o"), dir.join("wasi.o"));
    // 三つ組の綴り (素の wasm は `wasm32-unknown-unknown`、WASI は `wasm32-unknown-wasi`)。
    let triple = format!("--target={}", target.map_or("wasm32-unknown-unknown", |t| t.triple));
    // WASI のときは `KSN_WASI` を立てる (rt.c は `write` / `exit` / `getenv` を wasi.c に任せ、kir_rt.c は乱数の stub を外す)。
    let defs: Vec<String> = if wasi { vec!["-DKSN_WASI=1".to_string()] } else { vec![] };
    let inc_arg = format!("-isystem{}", inc.display());
    let run = |cmd: &str, args: Vec<String>, what: &str| -> Result<(), String> {
        let o = std::process::Command::new(cmd).args(&args).output().map_err(|e| format!("{} を起動できない ({}: {})", what, cmd, e))?;
        if o.status.success() {
            Ok(())
        } else {
            Err(format!("{} が失敗した: {}", what, String::from_utf8_lossy(&o.stderr).trim()))
        }
    };
    let s = |x: &str| x.to_string();
    let p = |x: &Path| x.display().to_string();
    let c_args = |src: &Path, obj: &Path| -> Vec<String> {
        let common = crate::kir_llvm::RT_CFLAGS.iter().map(|x| s(x)).collect::<Vec<_>>();
        [vec![s("-O1"), triple.clone(), s("-ffreestanding"), s("-fno-builtin")], common, defs.clone(), vec![s(&inc_arg), s("-c"), s("-x"), s("c"), p(src), s("-o"), p(obj)]].concat()
    };
    let t = target.or_else(crate::kir_llvm::host_target);
    // ユーザ IR に実行時の C (rt.c / kir_rt.c、WASI なら wasi.c) のビットコードをリンクしてから最適化・目的ファイル化 (L2)。
    // ビットコードは最適化なし (-O0) で埋め込まれており、ここでユーザと同じパイプラインを走らせ、クロスモジュールインライン展開を効かせる。
    let mut rt_bcs: Vec<(&str, &[u8])> = vec![];
    if let Some(tt) = t.as_ref() {
        if let Some(bc) = crate::assets::rt_bc(tt.name, "rt") {
            rt_bcs.push(("rt", bc));
        }
        if let Some(bc) = crate::assets::rt_bc(tt.name, "kir_rt") {
            rt_bcs.push(("kir_rt", bc));
        }
        if wasi {
            if let Some(bc) = crate::assets::rt_bc(tt.name, "wasi") {
                rt_bcs.push(("wasi", bc));
            }
        }
    }
    let want = 2 + if wasi { 1 } else { 0 };
    let linked = rt_bcs.len() == want;
    let with_rt = if linked { embedded_obj_with_rt(ll, &rt_bcs, opt, &t.as_ref().unwrap().triple, &oir) } else { None };
    let linked = with_rt.is_some();
    let r1: Result<(), String> = if let Some(r) = with_rt {
        r
    } else {
        match embedded_obj(ll, opt, &oir) {
            Some(r) => r,
            None => run(&clang, [vec![s(opt), s("-Wno-override-module"), triple.clone(), s("-c"), s("-x"), s("ir"), p(&ir), s("-o"), p(&oir)]].concat(), "clang (IR → wasm32)"),
        }
    };
    let piece = |name: &str, src: &Path, obj: &Path, what: &str| -> Result<(), String> {
        match target.and_then(|t| rt_object(t, name, "-O1", obj)) {
            Some(r) => r,
            None => run(&clang, c_args(src, obj), what),
        }
    };
    let r2 = r1.and_then(|_| {
        if linked {
            Ok(())
        } else {
            piece("rt", &rt, &ort, "clang (rt.c)")
        }
    });
    let r3 = r2.and_then(|_| {
        if linked {
            Ok(())
        } else {
            piece("kir_rt", &krt, &okrt, "clang (kir_rt.c)")
        }
    });
    let r3 = r3.and_then(|_| {
        if linked || !wasi {
            Ok(())
        } else {
            piece("wasi", &wasi_c, &owasi, "clang (wasi.c)")
        }
    });
    let r4 = r3.and_then(|_| {
        let mut args = vec![p(&oir)];
        // linked なら実行時の C は oir にリンク済みなので oir のみ
        if !linked {
            args.push(p(&ort));
            args.push(p(&okrt));
            if wasi {
                args.push(p(&owasi));
            }
        }
        // 影のスタック (線形メモリ上のスタック) も呼び出し深さの上限まで足りる大きさに (既定は 64 KiB)。
        args.extend([s("--no-entry"), s("--export=ksn_main"), s("-z"), s("stack-size=268435456")]);
        if wasi {
            args.push(s("--export=_start"));
        }
        args.extend([s("--gc-sections"), format!("--allow-undefined-file={}", p(&allow)), s("-o"), p(exe)]);
        if crate::lld::enabled() {
            crate::lld::lld_link(crate::lld::Flavor::Wasm, &args)
        } else {
            run(&ld, args, "wasm-ld")
        }
    });
    let _ = fs::remove_dir_all(&dir);
    if r4.is_err() {
        let _ = fs::remove_file(exe);
    }
    r4
}

/// プロセス内の LLVM (`embedded-llvm`) で IR を目的ファイル `obj` にする。使えない (feature なし・`KSN_CODEGEN=clang`・
/// `KSN_CLANG_ARGS` あり (sanitizer などは clang 側が要る)) ときは `None` で、呼び出し側が `clang -x ir` を使う。
/// 実行時の C のビットコードを利用者の IR につないでから目的ファイルにする (組み込みの LLVM のときだけ)。
/// 組み込みの LLVM を外したビルド (`--no-default-features`) では `None` を返し、呼び出し側は従来の経路を使う。
fn embedded_obj_with_rt(ll: &str, rt_bcs: &[(&str, &[u8])], opt: &str, triple: &str, obj: &Path) -> Option<Result<(), String>> {
    #[cfg(feature = "embedded-llvm")]
    {
        if crate::toolchain::tool_env("KSN_CODEGEN").map_or(false, |v| v == "clang") || !clang_extra_args().is_empty() {
            return None;
        }
        return Some(crate::embed_llvm::ir_to_object_with_rt(ll, rt_bcs, opt, triple, obj));
    }
    #[allow(unreachable_code)]
    {
        let _ = (ll, rt_bcs, opt, triple, obj);
        None
    }
}

fn embedded_obj(ll: &str, opt: &str, obj: &Path) -> Option<Result<(), String>> {
    #[cfg(feature = "embedded-llvm")]
    {
        if crate::toolchain::tool_env("KSN_CODEGEN").map_or(false, |v| v == "clang") || !clang_extra_args().is_empty() {
            return None;
        }
        let triple = ll.lines().find_map(|l| l.strip_prefix("target triple = \"")).and_then(|r| r.split('"').next()).unwrap_or("");
        return Some(crate::embed_llvm::ir_to_object(ll, opt, triple, obj));
    }
    #[allow(unreachable_code)]
    {
        let _ = (ll, opt, obj);
        None
    }
}

/// 実行時の C の部品 (`kir_rt` / `sysrt` / wasm の `rt` `wasi`) を、埋め込みのビットコードから目的ファイル `obj` にする (L2、clang 不要)。
/// 使えない (feature なし・`KSN_CODEGEN=clang`・`KSN_CLANG_ARGS` あり・その対象の分が埋め込まれていない) ときは `None` で、呼び出し側が clang で C をコンパイルする。
fn rt_object(target: crate::kir_llvm::Target, piece: &str, opt: &str, obj: &Path) -> Option<Result<(), String>> {
    #[cfg(feature = "embedded-llvm")]
    {
        if crate::toolchain::tool_env("KSN_CODEGEN").map_or(false, |v| v == "clang") || !clang_extra_args().is_empty() {
            return None;
        }
        let bc = crate::assets::rt_bc(target.name, piece)?;
        return Some(crate::embed_llvm::bc_to_object(bc, opt, target.triple, obj));
    }
    #[allow(unreachable_code)]
    {
        let _ = (target, piece, opt, obj);
        None
    }
}

fn clang_extra_args() -> Vec<String> {
    crate::toolchain::tool_env("KSN_CLANG_ARGS").map(|s| s.split_whitespace().map(|x| x.to_string()).collect()).unwrap_or_default()
}

/// LLVM IR (`.ll` のテキスト) を clang で実行ファイル `exe` にする。`nat` は `[native]` の追加のリンクの引数 (3.8)。
fn clang_ll(ll: &str, exe: &Path, opt: &str, target: Option<crate::kir_llvm::Target>, nat: &[String]) -> Result<(), String> {
    if crate::kir_llvm::is_wasm(target) {
        // wasm32 には C のライブラリをつなげない (リンクは wasm-ld で import の許される集合だけ)。
        if !nat.is_empty() {
            return Err("[native] libraries cannot be linked into a wasm32 target (remove `[native]` from kasane.toml or build for a native target)".into());
        }
        return wasm_link(ll, exe, opt, target);
    }
    let clang = crate::toolchain::tool_env("KSN_CLANG").unwrap_or_else(|| "clang".to_string());
    let src = exe.with_extension("ll.tmp");
    // 組み込みの lld: clang は目的ファイルまで (`-c`)、つなぐのは lld。`KSN_CLANG_ARGS` (sanitizer など) があるときは従来の経路。
    if crate::lld::enabled() && clang_extra_args().is_empty() {
        return clang_ll_embedded(&clang, ll, &src, exe, opt, target, nat);
    }
    crate::toolchain::external_allowed("linking")?;
    fs::write(&src, ll).map_err(|e| format!("{} を書けない: {}", src.display(), e))?;
    let rt = runtime_c_args(ll, &src);
    let elf = !crate::kir_llvm::is_windows(target) && !crate::kir_llvm::is_macos(target) && !cfg!(target_os = "macos");
    let obj = exe.with_extension("ir.o.tmp");
    let emb = embedded_obj(ll, opt, &obj);
    if let Some(Err(e)) = emb {
        let _ = fs::remove_file(&src);
        let _ = fs::remove_file(&obj);
        return Err(e);
    }
    let o = std::process::Command::new(&clang)
        .args([opt, "-Wno-override-module"])
        .args(clang_target_args(target))
        // `-L` は前に、アーカイブと `-l` は目的ファイルの後ろに (`ld` はアーカイブを参照する側より後ろでしか見ない)。
        .args(nat.iter().filter(|a| a.starts_with("-L")))
        .args(clang_extra_args())
        .args(if rt.is_empty() { &[][..] } else { crate::kir_llvm::RT_CFLAGS })
        .args(if emb.is_some() { vec!["-x", "none"] } else { vec!["-x", "ir"] })
        .arg(if emb.is_some() { &obj } else { &src })
        .args(&rt)
        // `[native] dynamic` のうち実行時に引くだけのものは DT_NEEDED に載せない (T7。lld.rs の elf_args と同じ)。
        .args(if elf { vec!["-Wl,--as-needed"] } else { vec![] })
        .args(nat.iter().filter(|a| !a.starts_with("-L")))
        .args(if elf { vec!["-Wl,--no-as-needed"] } else { vec![] })
        .arg("-o")
        .arg(exe)
        .arg("-lm")
        .arg("-pthread")
        .output();
    let _ = fs::remove_file(&src);
    let _ = fs::remove_file(&obj);
    // 一時的な C ファイルを削除する (引数は "-x c <path>" の繰り返し)。
    for i in (2..rt.len()).step_by(3) {
        let _ = fs::remove_file(&rt[i]);
    }
    match o {
        Err(e) => Err(format!("clang を起動できない ({}: {})", clang, e)),
        Ok(o) if !o.status.success() => Err(format!("clang が失敗した: {}", String::from_utf8_lossy(&o.stderr).trim())),
        Ok(_) => Ok(()),
    }
}

/// `clang_ll` の組み込みの lld 版。IR と実行時の C をそれぞれ `clang -c` で目的ファイルにし、lld でつなぐ。
fn clang_ll_embedded(clang: &str, ll: &str, src: &Path, exe: &Path, opt: &str, target: Option<crate::kir_llvm::Target>, nat: &[String]) -> Result<(), String> {
    fs::write(src, ll).map_err(|e| format!("{} を書けない: {}", src.display(), e))?;
    let mut cleanup: Vec<PathBuf> = vec![src.to_path_buf()];
    let mut objs: Vec<PathBuf> = vec![];
    let compile = |args: Vec<String>, what: &str| -> Result<(), String> {
        let o = std::process::Command::new(clang).args(&args).output().map_err(|e| format!("clang を起動できない ({}: {})", clang, e))?;
        if o.status.success() {
            Ok(())
        } else {
            Err(format!("clang ({}) が失敗した: {}", what, String::from_utf8_lossy(&o.stderr).trim()))
        }
    };
    let res = (|| -> Result<(), String> {
        let o = src.with_extension("ll.o");
        cleanup.push(o.clone());
        let tg = target.or_else(crate::kir_llvm::host_target);
        // macOS 向けのリンクは macOS SDK (KSN_SYSROOT) が要る。無ければ早々に失敗する。
        if let Some(t) = tg {
            if crate::kir_llvm::is_macos(Some(t)) && crate::toolchain::tool_env("KSN_SYSROOT").filter(|s| !s.is_empty()).is_none() {
                return Err(format!(
                    "{} 向けのリンクには macOS SDK が要る: `--untrusted-toolchain` を付けて KSN_SYSROOT に SDK のパスを設定する (例: export KSN_SYSROOT=/path/to/Xcode.app/Contents/Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk)",
                    t.name
                ));
            }
        }
        let need_kir_rt = crate::kir_llvm::needs_runtime(ll);
        let need_sysrt = ll.contains("@ksn_rt_sys_");
        let need_display = ll.contains("@ksn_rt_display_");
        // ユーザ IR に実行時の C のビットコードをリンクしてから最適化・目的ファイル化 (L2)。
        // ビットコードは最適化なし (-O0) で埋め込まれており、ここでユーザと同じパイプライン
        // (default<O1> デバッグ / リリースレベル) を走らせ、ランタイム関数をユーザ関数へ
        // クロスモジュールインライン展開する。ビットコードが無いときは従来の分離オブジェクト経路に戻す。
        let mut linked = false;
        if (need_kir_rt || need_sysrt || need_display) && tg.is_some() {
            let t = tg.as_ref().unwrap();
            let mut rt_bcs: Vec<(&str, &[u8])> = vec![];
            let mut ok = true;
            if need_kir_rt {
                if let Some(bc) = crate::assets::rt_bc(t.name, "kir_rt") {
                    rt_bcs.push(("kir_rt", bc));
                } else {
                    ok = false;
                }
            }
            if ok && need_sysrt {
                if let Some(bc) = crate::assets::rt_bc(t.name, "sysrt") {
                    rt_bcs.push(("sysrt", bc));
                } else {
                    ok = false;
                }
            }
            if ok && need_display {
                if let Some(bc) = crate::assets::rt_bc(t.name, "display") {
                    rt_bcs.push(("display", bc));
                } else {
                    ok = false;
                }
            }
            if ok {
                if let Some(r) = embedded_obj_with_rt(ll, &rt_bcs, opt, &t.triple, &o) {
                    r?;
                    linked = true;
                }
            }
        }
        if !linked {
            // 従来: ユーザ IR と実行時の C を別々の目的ファイルにして lld でつなぐ。
            match embedded_obj(ll, opt, &o) {
                Some(r) => r?,
                None => {
                    crate::toolchain::external_allowed("compiling the IR")?;
                    let mut a: Vec<String> = vec![opt.into(), "-Wno-override-module".into()];
                    a.extend(clang_target_args(target));
                    a.extend(["-pthread", "-c", "-x", "ir"].map(String::from));
                    a.push(src.display().to_string());
                    a.extend(["-o".to_string(), o.display().to_string()]);
                    compile(a, "IR")?;
                }
            }
            objs.push(o);
            let rt = runtime_c_args(ll, src);
            for i in (0..rt.len()).step_by(3) {
                let c = PathBuf::from(&rt[i + 2]);
                cleanup.push(c.clone());
                let o = c.with_extension("o");
                cleanup.push(o.clone());
                let name = c.to_string_lossy();
                let piece = if name.ends_with(".sys.c") {
                    "sysrt"
                } else if name.ends_with(".display.c") {
                    "display"
                } else {
                    "kir_rt"
                };
                if let Some(r) = tg.and_then(|t| rt_object(t, piece, opt, &o)) {
                    r?;
                    objs.push(o);
                    continue;
                }
                crate::toolchain::external_allowed("compiling the runtime C")?;
                let mut a: Vec<String> = vec![opt.into()];
                a.extend(clang_target_args(target));
                a.extend(crate::kir_llvm::RT_CFLAGS.iter().map(|x| x.to_string()));
                a.extend(["-pthread", "-c", "-x", "c"].map(String::from));
                a.push(c.display().to_string());
                a.extend(["-o".to_string(), o.display().to_string()]);
                compile(a, "実行時の C")?;
                objs.push(o);
            }
        } else {
            objs.push(o);
        }
        let t = target.or_else(crate::kir_llvm::host_target).ok_or("このホストでは組み込みの lld を使えない (KSN_LINKER=external)")?;
        let root = crate::toolchain::tool_env("KSN_SYSROOT").filter(|s| !s.is_empty()).or_else(|| (!t.sysroot.is_empty()).then(|| t.sysroot.to_string()));
        if crate::kir_llvm::is_windows(Some(t)) {
            let args = crate::lld::mingw_args(root.as_deref(), &objs, exe, nat)?;
            return crate::lld::lld_link(crate::lld::Flavor::MinGw, &args);
        }
        if crate::kir_llvm::is_macos(Some(t)) {
            // macOS は macOS SDK (KSN_SYSROOT) が要る。無ければ KSN_SYSROOT を名指しして失敗する。
            let Some(r) = root.as_deref() else {
                return Err(format!(
                    "{} 向けのリンクには macOS SDK が要る: `--untrusted-toolchain` を付けて KSN_SYSROOT に SDK のパスを設定する (例: export KSN_SYSROOT=/path/to/Xcode.app/Contents/Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk)",
                    t.name
                ));
            };
            let args = crate::lld::darwin_args(t.name, Some(r), &objs, exe, nat)?;
            return crate::lld::lld_link(crate::lld::Flavor::MachO, &args);
        }
        let args = crate::lld::elf_args(t.name, if target.is_some() { root.as_deref() } else { None }, &objs, exe, nat)?;
        crate::lld::lld_link(crate::lld::Flavor::Elf, &args)
    })();
    for f in cleanup {
        let _ = fs::remove_file(f);
    }
    if res.is_err() {
        let _ = fs::remove_file(exe);
    }
    res
}

/// ビルド成果物の実行入口 (内部コマンド)。
fn cmd_exec(args: &[String]) -> i32 {
    let root = std::env::current_dir().unwrap_or_default();
    let l = match load_all(&root) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("ksn: {}: {}", e.code, e.msg);
            return 2;
        }
    };
    let (prog, user) = build_program(&l);
    let prog = Rc::new(prog);
    if args.first().map(|s| s.as_str()) == Some("--test") {
        let name = args.get(1).cloned().unwrap_or_default();
        let Some(&ti) = user.iter().find(|&&i| prog.defs[i].kw == "test" && prog.defs[i].name == name) else {
            eprintln!("ksn: no such test {}", name);
            return 2;
        };
        return match tree_test_result(&prog, ti) {
            None => 0,
            Some(m) if m.starts_with("returned ") => {
                eprintln!("{}", m);
                101
            }
            Some(m) if m.starts_with("exit(") => {
                eprintln!("{}", m);
                m[5..m.len() - 1].parse().unwrap_or(1)
            }
            Some(m) => {
                crate::diag::report("panic", m.as_bytes());
                101
            }
        };
    }
    let Some(entry) = l.pkg.entry() else { return 2 };
    let Some(&di) = prog.funcs.get(&entry) else { return 2 };
    let mut it = Interp::new(prog);
    it.args = args.to_vec();
    it.run_entry(di)
}

// ------------------------------------------------------------ エントリ
pub fn main_cli(args: Vec<String>) -> i32 {
    // E2044 (型が決まらない) は常に有効。移行用の逃げ道 (`--no-strict-types` / `KSN_STRICT_TYPES=0`) は廃止した。
    // 黙って無視すると設定を頼っていた人が気づけないので、使われたら誤りで止める。
    // `--strict-types` / `KSN_STRICT_TYPES=1` は、あと 1 リリースだけ受け付けて何も変えない。
    let mut rest: Vec<String> = args[1..].to_vec();
    // `--` より後ろはプログラムへの引数なので触らない。
    let cut = rest.iter().position(|a| a == "--").unwrap_or(rest.len());
    if rest[..cut].iter().any(|a| a == "--no-strict-types") || std::env::var("KSN_STRICT_TYPES").is_ok_and(|v| v == "0") {
        eprintln!(
            "error: `--no-strict-types` と `KSN_STRICT_TYPES=0` は廃止された (E2044 は常に有効)。\n\
             決まらない型は型注釈を書いて直す (例: `let n: Option<u32> = None`)。詳しくは `ksn explain E2044`。"
        );
        return 2;
    }
    let tail = rest.split_off(cut);
    rest.retain(|a| a != "--strict-types");
    // `--untrusted-toolchain` (段 1c の U1): ネイティブ生成の道具を差し替える環境変数を読むのは、この旗のあるときだけ。
    if matches!(args[0].as_str(), "build" | "test" | "kir") {
        let flagged = rest.iter().any(|a| a == crate::toolchain::FLAG);
        rest.retain(|a| a != crate::toolchain::FLAG);
        crate::toolchain::set_untrusted(flagged);
        let native = match args[0].as_str() {
            "test" => rest.iter().any(|a| a == "--both"),
            "kir" => rest.iter().any(|a| a == "--native" || a == "--llvm"),
            _ => true,
        };
        if native {
            if let Some(e) = crate::toolchain::unflagged_env_error() {
                eprintln!("{}", e);
                return 1;
            }
        }
    }
    rest.extend(tail);
    if args[0] == "help" {
        return match rest.first() {
            None => {
                println!("{}", crate::cli_help::overview());
                0
            }
            Some(c) => match crate::cli_help::text(c) {
                Some(t) => {
                    println!("{}", t);
                    0
                }
                None => {
                    eprintln!("ksn: unknown command {}\n{}", c, crate::cli_help::overview());
                    2
                }
            },
        };
    }
    if rest[..rest.iter().position(|a| a == "--").unwrap_or(rest.len())].iter().any(|a| a == "--help" || a == "-h") {
        if let Some(t) = crate::cli_help::text(&args[0]) {
            println!("{}", t);
            return 0;
        }
    }
    if args[0] == "--help" || args[0] == "-h" {
        println!("{}", crate::cli_help::overview());
        return 0;
    }
    if args[0] == "check" {
        CHECK_CMD.with(|c| c.set(true));
    }
    match args[0].as_str() {
        "new" => cmd_new(&rest),
        "check" => match target_bits_arg(&rest) {
            _ if rest.iter().any(|a| a == "--signatures-only") => {
                SIGNATURES_ONLY.with(|c| c.set(true));
                let _width = crate::ptrwidth::Guard::set(target_bits_arg(&rest).unwrap_or(64));
                cmd_check(rest.iter().any(|a| a == "--json"))
            }
            // `--target wasm32-unknown-unknown` は `usize` / `isize` の幅を 32 ビットにして検査する (リテラルの範囲、修正プラン 4-2)。
            Ok(bits) => {
                let _width = crate::ptrwidth::Guard::set(bits);
                cmd_check_opts(rest.iter().any(|a| a == "--json"), rest.iter().any(|a| a == "--allow-unlowerable"))
            }
            Err(why) => {
                eprintln!("{}", why);
                1
            }
        },
        "check-stdlib" => cmd_check_stdlib(rest.iter().any(|a| a == "--json"), rest.iter().any(|a| a == "--fix")),
        "run" => cmd_run(&rest),
        "test" => cmd_test(&rest),
        "get" => cmd_get(&rest),
        "sig" => cmd_sig(&rest),
        "doc" => cmd_doc(&rest),
        "index" => cmd_index(&rest),
        "unsafe" => cmd_unsafe(&rest),
        "refs" => cmd_refs(&rest),
        "rename" => cmd_rename(&rest),
        "fmt" => cmd_fmt(&rest),
        "strip" => cmd_strip(&rest),
        "sync" => cmd_sync(&rest),
        "fix" => cmd_fix(rest.iter().any(|a| a == "--weaken")),
        "context" => cmd_context(&rest),
        "explain" => cmd_explain(&rest),
        "ksnr-translate" => crate::ksnr::cmd(&rest),
        "ksnr-reverse" => crate::ksnr_rev::cmd(&rest),
        "verify-bin" => crate::provenance::cmd(&rest),
        "bindgen" => {
            if rest.iter().any(|a| a == "--c") {
                crate::bindgen_c::cmd_bindgen_c(&rest)
            } else if rest.iter().any(|a| a == "--debug-kinds") {
                crate::bindgen_c::cmd_bindgen_c_debug_kinds(&rest)
            } else {
                crate::bindgen::cmd_bindgen(&rest)
            }
        }
        "lsp" => crate::lsp::run(),
        "debug" => crate::debug::cmd_debug(&rest),
        "dap" => crate::debug::cmd_dap(rest.iter().any(|a| a == "--engine=tree")),
        "kir" => cmd_kir(&rest),
        "s5-meter" => cmd_s5_meter(&rest),
        "build" => cmd_build(&rest, None),
        "update" => cmd_update(&rest),
        "lock" => cmd_lock(&rest),
        "approve" => cmd_approve(&rest),
        "vendor" => cmd_vendor(),
        "git" => cmd_git(&rest),
        "registry" => cmd_registry(&rest),
        "publish" => cmd_publish(&rest),
        "yank" => cmd_yank(&rest),
        "_exec" => cmd_exec(&rest),
        "--version" | "-V" => {
            println!("ksn {}", VERSION);
            0
        }
        _ => {
            eprintln!("ksn: unknown command {}\n{}", args[0], crate::cli_help::overview());
            2
        }
    }
}

/// 試験用: パッケージ `root` を検査し、(プログラム, ユーザの定義の添字) を返す。検査が失敗すれば `None`。
#[cfg(test)]
pub(crate) fn checked_program_for_test(root: &Path) -> Option<(Program, Vec<usize>)> {
    let mut rep = Report::new(false);
    match full_check(root, &mut rep, false) {
        Ok((_, Some(prog), user)) if !rep.fatal() => Some((prog, user)),
        _ => None,
    }
}

#[cfg(test)]
mod both_tests {
    use super::*;
    fn s(x: &str) -> Option<String> {
        Some(x.to_string())
    }
    #[test]
    fn both_failing_with_different_classes_disagree() {
        // 文言が違っても分類が同じなら一致。
        assert!(!backends_disagree(&s("attempt to add with overflow"), &s("panic: arithmetic overflow")));
        assert!(!backends_disagree(&s("assertion failed: left: 1, right: 2"), &s("panic: assertion failed")));
        assert!(!backends_disagree(&s("called `Option::unwrap()` on a `None` value"), &s("panic: called unwrap on a None or Err value")));
        assert!(!backends_disagree(&s("attempt to divide by zero"), &s("panic: division by zero")));
        // 両方失敗でも、分類が違えば不一致。
        assert!(backends_disagree(&s("attempt to add with overflow"), &s("panic: assertion failed")));
        assert!(backends_disagree(&s("assertion failed: left: 1, right: 2"), &s("panic: arithmetic overflow")));
        assert!(backends_disagree(&s("called `Option::unwrap()` on a `None` value"), &s("panic: index out of bounds")));
        assert!(backends_disagree(&s("exit(3)"), &s("exit 4")));
        assert!(!backends_disagree(&s("exit(3)"), &s("exit 3")));
        // 片方だけ失敗。
        assert!(backends_disagree(&None, &s("panic: assertion failed")));
        assert!(!backends_disagree(&None, &None));
    }

    #[test]
    fn llvm_panic_texts_classify_like_the_tree_walker() {
        // KIR の LLVM 出力 (`ksn.panic.*` と `eprint` の文言) と、木走査の文言が同じ分類になること。
        // `kir_llvm::PANICS` と `interp.rs` の文言を並べる (片方を変えたらここが落ちる)。
        let pairs = [
            ("panic: attempt to add with overflow", "attempt to add with overflow", "overflow"),
            ("panic: attempt to subtract with overflow", "attempt to subtract with overflow", "overflow"),
            ("panic: attempt to multiply with overflow", "attempt to multiply with overflow", "overflow"),
            ("panic: attempt to divide with overflow", "attempt to divide with overflow", "overflow"),
            ("panic: attempt to calculate the remainder with overflow", "attempt to calculate the remainder with overflow", "overflow"),
            ("panic: attempt to negate with overflow", "attempt to negate with overflow", "overflow"),
            ("panic: attempt to divide by zero", "attempt to divide by zero", "divide"),
            (
                "panic: attempt to calculate the remainder with a divisor of zero",
                "attempt to calculate the remainder with a divisor of zero",
                "divide",
            ),
            (
                "panic: index out of bounds: the len is 3 but the index is 5",
                "index out of bounds: the len is 3 but the index is 5",
                "index",
            ),
            (
                "panic: called `Option::unwrap()` on a `None` value",
                "called `Option::unwrap()` on a `None` value",
                "unwrap",
            ),
            (
                "panic: called `Result::unwrap()` on an `Err` value: 5",
                "called `Result::unwrap()` on an `Err` value: 5",
                "unwrap",
            ),
            ("panic: assertion failed: left: 1, right: 2", "assertion failed: left: 1, right: 2", "assert"),
            ("panic: assertion failed: condition is false", "assertion failed: condition is false", "assert"),
        ];
        for (llvm, tree, class) in pairs {
            assert_eq!(fail_class(llvm), class, "{}", llvm);
            assert_eq!(fail_class(tree), class, "{}", tree);
            assert!(!backends_disagree(&s(llvm), &s(tree)), "{} / {}", llvm, tree);
        }
        // 終了の種類 (`exit(102)` は stack 超過、木走査の `Exit(102)` と同じ)。
        assert_eq!(fail_class("exit(102)"), "exit 102");
        assert!(!backends_disagree(&s("exit(102)"), &s("exit(102)")));
        assert!(backends_disagree(&s("exit(102)"), &s("panic: attempt to add with overflow")));
    }
}
