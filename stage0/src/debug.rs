//! ソースレベル・デバッガの入口 (`ksn debug` / `ksn test --debug` / `ksn dap`)。実体は VM 側 (`vm/run/dbg.rs`)。
//! ここには対象の読み込み (`Target`)・式の構文の許可リスト (`check_pure`)・端末と DAP の入出力だけが残る。
//! 式の評価 (条件・`print`・DAP の `evaluate`) は `uses [] panics never` の範囲に限る (構文の検査はここ、呼び出し先の効果の判定は VM 側)。

use std::collections::HashSet;
use std::io::{BufRead, Read, Write};

use serde_json::{json, Value};

use crate::check::{children, nname};
use crate::parser::{Parser, V};

// ------------------------------------------------------------ 式

pub fn parse_expr(text: &str) -> Result<V, String> {
    let toks = crate::lexer::lex(&format!("{}\n", text.trim())).map_err(|e| format!("syntax error: {}", e))?;
    let mut p = Parser::new(toks);
    p.skip_nl();
    let e = p.expr(false).map_err(|e| format!("syntax error: {}", e))?;
    p.skip_nl();
    if !p.at_eof() {
        return Err("syntax error: trailing input after the expression".into());
    }
    Ok(e)
}

/// 構文木の許可リスト。値を読む・計算するノードだけを通す。呼び出し (`Call` / `MCall`) は構文の上では通し、
/// 実行時に呼び出し先ごとに `Interp::dbg_guard` が判定する。
pub fn check_pure(e: &V) -> Result<(), String> {
    match nname(e) {
        "Lit" | "Path" | "Field" | "Index" | "Unary" | "Bin" | "TupleE" | "ArrayE" | "ArrayRep" | "StructLit" | "If" | "Call" | "MCall" => {}
        "" => return Ok(()),
        n => return Err(format!("`{}` is not allowed in a debugger expression (only pure expressions: no assignment, blocks, loops, closures, `?`)", n)),
    }
    for c in children(e) {
        check_pure(c)?;
    }
    Ok(())
}

/// VM のデバッガの式から呼べる関数: `pure_def` か、`uses [] panics never` の自分 (`self`) を取るメソッド
/// (値渡し・`&mut self`・構造体の引数を持ってよい。デバッガは受け手・引数の写しの上で走らせるので、変数は書き換わらない)。
pub(crate) fn debug_callable_def(d: &crate::program::Def) -> bool {
    pure_def(d) || (d.uses.is_empty() && d.panics.as_deref() == Some("never") && d.params.first().is_some_and(|p| p.0 == "self"))
}

pub(crate) fn pure_def(d: &crate::program::Def) -> bool {
    d.uses.is_empty()
        && d.panics.as_deref() == Some("never")
        && d.params.iter().all(|(_, t)| {
            let dumped = t.dump();
            !(crate::check::tag(t) == "ref" && matches!(crate::check::tel(t, 1), V::B(true))) || dumped.contains("Formatter")
        })
}

// ------------------------------------------------------------ 読み込み

pub struct Target {
    pub prog: std::rc::Rc<crate::program::Program>,
    pub entry: Option<usize>,
    pub entry_name: String,
    pub tests: Vec<usize>,
    pub user_files: HashSet<String>,
    pub user: Vec<usize>,
}

impl Target {
    pub fn find_test(&self, name: &str) -> Result<usize, String> {
        let hits: Vec<usize> = self.tests.iter().copied().filter(|&i| self.prog.defs[i].name == name).collect();
        match hits.first() {
            Some(&i) => Ok(i),
            None => {
                let mut names: Vec<&str> = self.tests.iter().map(|&i| self.prog.defs[i].name.as_str()).collect();
                names.sort();
                Err(format!("no such test `{}` (tests: {})", name, names.join(", ")))
            }
        }
    }
}

/// `ksn debug` / `ksn test --debug`: VM のデバッガで走らせる。
pub fn cmd_debug(args: &[String]) -> i32 {
    let mut json_mode = false;
    let mut test: Option<String> = None;
    let mut prog_args: Vec<String> = vec![];
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_mode = true,
            "--engine=vm" => {}
            "--engine=tree" => {
                eprintln!("ksn: 木走査のデバッガは廃止した (VM のデバッガだけ)");
                return 2;
            }
            "--test" => {
                i += 1;
                test = args.get(i).cloned();
            }
            "--" => {
                prog_args = args[i + 1..].to_vec();
                break;
            }
            a => prog_args.push(a.to_string()),
        }
        i += 1;
    }
    let tgt = match crate::cli::load_for_debug() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    let target = match &test {
        Some(name) => match tgt.find_test(name) {
            Ok(ti) => crate::vm::DebugTarget::Test(ti),
            Err(e) => {
                eprintln!("ksn: {}", e);
                return 2;
            }
        },
        None => match tgt.entry {
            Some(_) => crate::vm::DebugTarget::Entry(tgt.entry_name.clone()),
            None => {
                eprintln!("ksn: E9030: this package is a library (no `entry` in kasane.toml)");
                return 1;
            }
        },
    };
    match crate::vm::debug(&tgt.prog, &tgt.user, target, &prog_args, json_mode, tgt.user_files.clone(), None) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ksn: debug on the VM is not available for this package: {}", e);
            1
        }
    }
}

// ------------------------------------------------------------ DAP

static SEQ: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(1);

fn dap_write(mut v: Value) {
    v["seq"] = json!(SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst));
    let body = v.to_string();
    let out = std::io::stdout();
    let mut o = out.lock();
    let _ = write!(o, "Content-Length: {}\r\n\r\n{}", body.len(), body);
    let _ = o.flush();
}

fn dap_event(name: &str, body: Value) {
    dap_write(json!({"type": "event", "event": name, "body": body}));
}

fn dap_read() -> Option<Value> {
    let stdin = std::io::stdin();
    let mut lock = stdin.lock();
    let mut len: Option<usize> = None;
    loop {
        let mut line = String::new();
        if lock.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let l = line.trim_end();
        if l.is_empty() {
            if len.is_some() {
                break;
            }
            continue;
        }
        if let Some((k, v)) = l.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().ok();
            }
        }
    }
    let mut buf = vec![0u8; len?];
    lock.read_exact(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}


struct Dap {
    lines1: bool,
    cols1: bool,
}

impl Dap {
    fn respond(req: &Value, ok: bool, body: Value, message: Option<&str>) {
        let mut r = json!({"type": "response", "request_seq": req["seq"], "success": ok, "command": req["command"], "body": body});
        if let Some(m) = message {
            r["message"] = json!(m);
        }
        dap_write(r);
    }
}

/// `ksn dap`: stdin/stdout で Debug Adapter Protocol を話す (VM のデバッガ)。
pub fn cmd_dap() -> i32 {
    let mut dap = Dap { lines1: true, cols1: true };
    loop {
        let Some(req) = dap_read() else { return 0 };
        let a = &req["arguments"];
        match req["command"].as_str().unwrap_or("") {
            "initialize" => {
                dap.lines1 = a["linesStartAt1"].as_bool().unwrap_or(true);
                dap.cols1 = a["columnsStartAt1"].as_bool().unwrap_or(true);
                Dap::respond(
                    &req,
                    true,
                    json!({
                        "supportsConfigurationDoneRequest": true,
                        "supportsFunctionBreakpoints": true,
                        "supportsConditionalBreakpoints": true,
                        "supportsEvaluateForHovers": true,
                        "supportsTerminateRequest": true,
                        "exceptionBreakpointFilters": [{"filter": "panic", "label": "Panics", "default": true}],
                    }),
                    None,
                );
            }
            "launch" => {
                if let Some(cwd) = a["cwd"].as_str() {
                    let _ = std::env::set_current_dir(cwd);
                }
                let tgt = match crate::cli::load_for_debug() {
                    Err(e) => {
                        Dap::respond(&req, false, json!({}), Some(&e));
                        dap_event("terminated", json!({}));
                        continue;
                    }
                    Ok(tgt) => tgt,
                };
                let target = match a["test"].as_str() {
                    Some(name) => tgt.find_test(name).map(crate::vm::DebugTarget::Test),
                    None if tgt.entry.is_some() => Ok(crate::vm::DebugTarget::Entry(tgt.entry_name.clone())),
                    None => Err("this package is a library (no `entry` in kasane.toml)".to_string()),
                };
                let target = match target {
                    Ok(t) => t,
                    Err(e) => {
                        Dap::respond(&req, false, json!({}), Some(&e));
                        continue;
                    }
                };
                let args: Vec<String> = a["args"].as_array().map(|x| x.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default();
                Dap::respond(&req, true, json!({}), None);
                dap_event("initialized", json!({}));
                let st = crate::vm::run_dap_state(dap.lines1, dap.cols1, a["stopOnEntry"].as_bool().unwrap_or(false));
                return match crate::vm::debug(&tgt.prog, &tgt.user, target, &args, false, tgt.user_files.clone(), Some(st)) {
                    Ok(c) => c,
                    Err(e) => {
                        dap_event("output", json!({"category": "stderr", "output": format!("ksn: debug on the VM is not available for this package: {}\n", e)}));
                        dap_event("terminated", json!({}));
                        1
                    }
                };
            }
            "disconnect" | "terminate" => {
                Dap::respond(&req, true, json!({}), None);
                return 0;
            }
            _ => Dap::respond(&req, false, json!({}), Some("send `launch` first")),
        }
    }
}
