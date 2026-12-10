//! 出した LLVM IR の検査 (段 1c の IR、設計_信頼の変換.md 4.1)。`kir_llvm::emit_with_attrs` の最後の文面に毎回かける。
//! 違反は処理系の不具合なので E9042 で止める (debug でも退避しない)。規則:
//! - `c"…"` とコメントの外に、未定義の動作・poison を約束する印 (`nsw`・`nuw`・`exact`・`inbounds`・`undef`・`poison`・`nusw`・`inrange`・
//!   `nneg`・`disjoint`・`samesign`・浮動小数の旗) と、検算していない属性 (`noalias`・`readonly`・`nonnull`・`dereferenceable`・`noundef`・`memory(..)`) が無い。
//! - 飽和しない浮動小数→整数の変換の命令 (`fptosi`・`fptoui`) が無い (変換は `llvm.fpto?i.sat` の呼び出し)。
//! - 整数の除算・剰余の除数は、正の定数か、同じ関数で先に `icmp eq|ne v, 0` に掛けた値 (符号つきは `icmp eq|ne v, -1` にも。
//!   INT_MIN / -1 の溢れ) か、`select` の値。
//! - シフトの量は、幅未満の定数か、法が幅以下の定数の `urem` の値 (`zext`・`trunc`・`add x, 0` を辿る)。
//! - すべての define が `null_pointer_is_valid` を持つ。
//! - declare の名前は、固定の実行時の名前 (`ksn_`・`llvm.` で始まる名前と下の libc の一覧) か、Module の extern の表の名前。
//!   std.display の実行時 (display_rt.c の `ksn_rt_display_*`) は `ksn_` の名前で、std の extern の表にも載る。
//!
//! shortcut: 文面の行ごとの照合で、支配の木は見ない (除数の検査が先にあるかは関数の中の行の順で見る)。
//! 段 3 で KIR の検算器が下ろしの前に同じ事実を確かめるようになったら、そちらに寄せる。
use std::collections::{HashMap, HashSet};

/// 生成した IR が declare してよい libc・libpthread の名前 (kir_llvm.rs の declare から)。
const LIBC: &[&str] = &[
    "__errno_location", "__error", "_errno", "accept", "calloc", "clock_gettime", "close", "dprintf", "exit", "free", "getcontext",
    "getsockname", "makecontext", "malloc", "mmap", "mprotect", "printf", "pthread_attr_destroy", "pthread_attr_init",
    "pthread_attr_setstacksize", "pthread_cond_broadcast", "pthread_cond_init", "pthread_cond_signal", "pthread_cond_timedwait",
    "pthread_cond_wait", "pthread_create", "pthread_join", "pthread_mutex_init", "pthread_mutex_lock", "pthread_mutex_trylock",
    "pthread_mutex_unlock", "pthread_mutexattr_destroy", "pthread_mutexattr_init", "pthread_mutexattr_settype",
    "pthread_rwlock_timedrdlock", "pthread_rwlock_timedwrlock", "pthread_rwlock_tryrdlock", "pthread_rwlock_trywrlock",
    "pthread_rwlock_unlock", "pthread_self", "read", "realloc", "signal", "snprintf", "strerror", "strlen", "strtod", "strtof",
    "strtoull", "swapcontext", "write",
];

/// 未定義の動作・poison を約束する印 (LLVM 20 の整数・GEP・浮動小数の旗) と、検算していない引数・関数の属性 (A1: 属性は FnFacts の nounwind だけ。
/// strip_attrs の一覧と同じ)。
const BAD_WORDS: &[&str] = &[
    "nsw", "nuw", "exact", "inbounds", "undef", "poison", "nusw", "inrange", "nneg", "disjoint", "samesign", "nnan", "ninf", "nsz", "arcp", "contract",
    "afn", "reassoc", "fast", "noalias", "readonly", "nonnull", "dereferenceable", "noundef", "memory",
];

/// 文字列 (`c"…"`・`"…"`) の中身とコメント (`;` から行末) を除いた行。
fn code_of(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut in_str = false;
    for c in line.chars() {
        if in_str {
            if c == '"' {
                in_str = false;
                out.push('"');
            }
            continue;
        }
        match c {
            '"' => {
                in_str = true;
                out.push('"');
            }
            ';' => break,
            _ => out.push(c),
        }
    }
    out
}

/// declare の行の関数の名前 (`@name(` か `@"name"(`)。
fn declared_name(line: &str) -> Option<&str> {
    let at = line.find('@')?;
    let rest = &line[at + 1..];
    if let Some(r) = rest.strip_prefix('"') {
        return r.split('"').next();
    }
    rest.split('(').next()
}

/// 値の写し (`zext`・`sext`・`trunc`・`add x, 0`・`bitcast`) を辿った定義の命令。
fn origin(defs: &HashMap<String, (String, Vec<String>)>, v: &str) -> Option<String> {
    let mut v = v.to_string();
    for _ in 0..8 {
        let (op, args) = defs.get(&v)?;
        let copy = matches!(op.as_str(), "zext" | "sext" | "trunc" | "bitcast") || (op == "add" && args.get(1).map(String::as_str) == Some("0"));
        if !copy {
            return Some(op.clone());
        }
        v = args.first()?.clone();
    }
    None
}

/// 命令の行 `%d = op ty a, b` を (結果, 命令, 被演算子) に分ける。型の語は除く。
fn parse_inst(code: &str) -> Option<(String, String, Vec<String>)> {
    let t = code.trim();
    let (dst, rest) = t.split_once(" = ")?;
    if !dst.starts_with('%') {
        return None;
    }
    let mut words = rest.split_whitespace();
    let op = words.next()?.to_string();
    let rest: String = words.collect::<Vec<_>>().join(" ");
    // 先頭の型 (`i64` など) を落とし、`to` 以降 (変換の行き先の型) を落とす。
    let rest = rest.split(" to ").next().unwrap_or("");
    let ops: Vec<String> = rest
        .split(',')
        .map(|s| {
            let s = s.trim();
            match s.split_once(' ') {
                Some((ty, v)) if ty.starts_with('i') && ty[1..].chars().all(|c| c.is_ascii_digit()) => v.trim().to_string(),
                _ => s.to_string(),
            }
        })
        .collect();
    Some((dst.to_string(), op, ops))
}

/// `ir` を検査する。`externs` は Module の extern の表から作った名前。違反があれば E9042 の文面 (最初の数件)。
pub fn check(ir: &str, externs: &HashSet<String>) -> Result<(), String> {
    let mut errs: Vec<String> = vec![];
    let mut defs: HashMap<String, (String, Vec<String>)> = HashMap::new();
    let mut tested: HashSet<String> = HashSet::new();
    let mut func = String::new();
    for (n, line) in ir.lines().enumerate() {
        if line.starts_with("define ") {
            defs.clear();
            tested.clear();
            func = declared_name(line).unwrap_or("").to_string();
        }
        let mut bad = |what: String| {
            if errs.len() < 8 {
                errs.push(format!("line {} ({}): {}: {}", n + 1, if func.is_empty() { "-" } else { func.as_str() }, what, line.trim()));
            }
        };
        if line.starts_with("define ") && !line.contains("null_pointer_is_valid") {
            bad("define without null_pointer_is_valid".into());
        }
        if line.starts_with("declare ") {
            let name = declared_name(line).unwrap_or("");
            if !(name.starts_with("ksn_") || name.starts_with("llvm.") || LIBC.contains(&name) || externs.contains(name)) {
                bad(format!("declare of an unknown name `{}`", name));
            }
            continue;
        }
        let code = code_of(line);
        for w in code.split(|c: char| c.is_whitespace() || ",()[]{}<>".contains(c)) {
            if BAD_WORDS.contains(&w) {
                bad(format!("`{}`", w));
            }
        }
        let Some((dst, op, args)) = parse_inst(&code) else { continue };
        match op.as_str() {
            "fptosi" | "fptoui" => bad(format!("`{}` (use llvm.{}.sat)", op, op)),
            "icmp" => {
                // 数えるのは `icmp eq|ne <ty> %v, 0` (0 の検査) と `icmp eq|ne <ty> %v, -1` (INT_MIN / -1 の検査) だけ。
                let first: Vec<&str> = args.first().map(|a| a.split_whitespace().collect()).unwrap_or_default();
                if let ([pred, .., v], Some(k)) = (first.as_slice(), args.get(1)) {
                    if matches!(*pred, "eq" | "ne") && v.starts_with('%') && (k == "0" || k == "-1") {
                        tested.insert(format!("{}={}", v, k));
                    }
                }
            }
            "sdiv" | "udiv" | "srem" | "urem" => {
                let d = args.get(1).map(String::as_str).unwrap_or("");
                // 符号つきは 0 に加えて -1 (INT_MIN / -1 の溢れ) も確かめた値に限る。
                let signed = op.starts_with('s');
                let tested_ok = tested.contains(&format!("{}=0", d)) && (!signed || tested.contains(&format!("{}=-1", d)));
                let ok = d.parse::<i128>().is_ok_and(|v| v > 0) || (d.starts_with('%') && (tested_ok || origin(&defs, d).as_deref() == Some("select")));
                if !ok {
                    bad(format!("divisor `{}` is neither a positive constant, a value tested against 0 (and -1 when signed), nor a select", d));
                }
            }
            "shl" | "lshr" | "ashr" => {
                let width: u32 = code.split_whitespace().find_map(|w| w.strip_prefix('i').and_then(|b| b.parse().ok())).unwrap_or(0);
                let a = args.get(1).map(String::as_str).unwrap_or("");
                // urem の法は幅以下の正の定数 (量は法未満になる)。
                let urem_ok = || {
                    let mut v = a.to_string();
                    for _ in 0..8 {
                        let (o, xs) = defs.get(&v)?;
                        if o == "urem" {
                            return Some(xs.get(1)?.parse::<u32>().is_ok_and(|m| m > 0 && m <= width));
                        }
                        v = xs.first()?.clone();
                    }
                    None
                };
                let ok = a.parse::<u32>().is_ok_and(|v| v < width)
                    || (a.starts_with('%') && origin(&defs, a).as_deref() == Some("urem") && urem_ok() == Some(true));
                if !ok {
                    bad(format!("shift amount `{}` is neither a constant below {} nor a urem by at most {}", a, width, width));
                }
            }
            _ => {}
        }
        defs.insert(dst, (op, args));
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(format!("E9042: the emitted LLVM IR breaks the IR rules (a bug in ksn; please report it):\n  {}", errs.join("\n  ")))
    }
}

/// 括弧 (`()[]{}<>`) の外のコンマで分ける。
fn split_top(s: &str) -> Vec<String> {
    let (mut out, mut depth, mut cur) = (vec![], 0i32, String::new());
    for c in s.chars() {
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// `@name(...)` の (名前, `@` の前の文面, 引数の型の並び)。引数は最後の語 (値・仮引数の名前) を落とした型。
fn sig_of(code: &str) -> Option<(String, String, Vec<String>)> {
    let at = code.find('@')?;
    let rest = &code[at + 1..];
    let (name, after) = if let Some(r) = rest.strip_prefix('"') {
        let e = r.find('"')?;
        (r[..e].to_string(), &r[e + 1..])
    } else {
        let e = rest.find('(')?;
        (rest[..e].to_string(), &rest[e..])
    };
    let inner = after.strip_prefix('(')?;
    let (mut depth, mut end) = (1i32, None);
    for (i, c) in inner.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let params = split_top(&inner[..end?])
        .iter()
        .map(|a| {
            let w: Vec<&str> = a.split_whitespace().collect();
            w[..w.len().saturating_sub(1)].join(" ")
        })
        .collect();
    Some((name, code[..at].to_string(), params))
}

/// 関数ごとの照合 (段 5 の F7、信頼の変換 5.2 を未定義動作に関わる命令に絞った形)。
/// (1) 呼び出しの規約: 同じモジュールの `define` を直接呼ぶ `call` は、引数の個数と型・戻り値の型がその `define` と同じ
///     (ABI の取り違えは未定義動作になる)。可変長 `...` と間接呼び出しは見ない。
/// (2) `budget` (define の名前 → 対応する KIR の関数が持つ整数の除算・剰余の命令の数) にある define は、`sdiv`・`udiv`・`srem`・`urem` の数が
///     それを超えない (KIR に無い除算を出していない)。
pub fn per_function(ir: &str, budget: &HashMap<String, usize>) -> Result<(), String> {
    const CC: &[&str] = &["internal", "private", "dso_local", "hidden", "alwaysinline", "tail", "notail", "musttail", "define", "call"];
    let words = |h: &str| h.split_whitespace().filter(|w| !CC.contains(w)).collect::<Vec<_>>().join(" ");
    let mut sigs: HashMap<String, (String, Vec<String>)> = HashMap::new();
    for l in ir.lines().filter(|l| l.starts_with("define ")) {
        // 名前は `@"k.a.b"` と引用されるので、文字列の中身を落とす code_of でなく元の行から取る。
        if let Some((n, head, ps)) = sig_of(l) {
            sigs.insert(n, (words(&head), ps));
        }
    }
    let (mut errs, mut func, mut divs) = (vec![], String::new(), 0usize);
    let flush = |func: &str, divs: usize, errs: &mut Vec<String>| {
        if let Some(&b) = budget.get(func) {
            if divs > b && errs.len() < 8 {
                errs.push(format!("{}: {} integer div/rem instructions, but the KIR function has {}", func, divs, b));
            }
        }
    };
    for l in ir.lines() {
        if l.starts_with("define ") {
            flush(&func, divs, &mut errs);
            func = declared_name(l).unwrap_or("").to_string();
            divs = 0;
            continue;
        }
        let code = code_of(l);
        if let Some((_, op, _)) = parse_inst(&code) {
            if matches!(op.as_str(), "sdiv" | "udiv" | "srem" | "urem") {
                divs += 1;
            }
        }
        let (Some(_), Some(ci)) = (code.find(" call "), l.find(" call ")) else { continue };
        let Some((name, head, args)) = sig_of(&l[ci + 1..]) else { continue };
        let Some((ret, ps)) = sigs.get(&name) else { continue };
        if code.contains("...") {
            continue;
        }
        // `%r = call i64 @f(..)` の戻り値の型は `call` と `@` の間。
        let r = words(&head);
        if (args != *ps || r != *ret) && errs.len() < 8 {
            errs.push(format!("{}: call of @{} does not match its define (args {:?} vs {:?}, ret `{}` vs `{}`)", func, name, args, ps, r, ret));
        }
    }
    flush(&func, divs, &mut errs);
    if errs.is_empty() {
        Ok(())
    } else {
        Err(format!("E9042: the emitted LLVM IR does not match the KIR function by function (a bug in ksn; please report it):\n  {}", errs.join("\n  ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(body: &str) -> Result<(), String> {
        check(&format!("define internal i64 @f(i64 %a, i64 %b) nounwind null_pointer_is_valid {{\nentry:\n{}}}\n", body), &HashSet::new())
    }

    #[test]
    fn each_rule_has_a_passing_and_a_failing_form() {
        // 印
        assert!(ok("  %x = add i64 %a, %b\n  ret i64 %x\n").is_ok());
        assert!(ok("  %x = add nsw i64 %a, %b\n  ret i64 %x\n").is_err());
        assert!(ok("  %x = getelementptr inbounds i8, ptr null, i64 1\n").is_err());
        assert!(ok("  ret i64 undef\n").is_err());
        // 文字列とコメントの中は見ない
        assert!(check("@s = private constant [4 x i8] c\"nsw\\00\" ; poison\n", &HashSet::new()).is_ok());
        // fptosi
        assert!(ok("  %x = fptosi double 1.0 to i64\n").is_err());
        assert!(ok("  %x = call i64 @llvm.fptosi.sat.i64.f64(double 1.0)\n").is_ok());
        // 除数
        assert!(ok("  %x = sdiv i64 %a, 7\n").is_ok());
        assert!(ok("  %x = sdiv i64 %a, 0\n").is_err());
        assert!(ok("  %x = sdiv i64 %a, %b\n").is_err());
        assert!(ok("  %z = icmp eq i64 %b, 0\n  br i1 %z, label %t, label %c\nc:\n  %x = udiv i64 %a, %b\n").is_ok());
        assert!(ok("  %s = select i1 true, i64 1, i64 %b\n  %x = urem i64 %a, %s\n").is_ok());
        // シフト
        assert!(ok("  %x = shl i64 %a, 3\n").is_ok());
        assert!(ok("  %x = shl i64 %a, 64\n").is_err());
        assert!(ok("  %x = lshr i64 %a, %b\n").is_err());
        assert!(ok("  %r = urem i32 7, 32\n  %c = zext i32 %r to i64\n  %x = ashr i64 %a, %c\n").is_ok());
        assert!(ok("  %r = urem i32 7, 32\n  %c = add i32 %r, 0\n  %x = shl i32 1, %c\n").is_ok());
        // define の null_pointer_is_valid
        assert!(check("define internal void @g() nounwind {\nentry:\n  ret void\n}\n", &HashSet::new()).is_err());
        // declare の名前
        assert!(check("declare ptr @malloc(i64)\ndeclare i64 @ksn_rt_sys_write(i32)\ndeclare i32 @llvm.ctpop.i32(i32)\n", &HashSet::new()).is_ok());
        assert!(check("declare ptr @ksn_rt_display_gpu_create(i32, i32)\n", &HashSet::new()).is_ok());
        assert!(check("declare double @cbrt(double)\n", &HashSet::new()).is_err());
        assert!(check("declare double @cbrt(double)\n", &HashSet::from(["cbrt".to_string()])).is_ok());
        // 違反の文面は E9042
        assert!(ok("  %x = add nuw i64 %a, %b\n").unwrap_err().starts_with("E9042"));
    }

    #[test]
    fn per_function_checks_call_conventions_and_division_budget() {
        let d = "define internal i64 @f(i64 %a, ptr %p) null_pointer_is_valid {\nentry:\n  ret i64 %a\n}\n";
        let call = |c: &str| format!("{}define internal void @g() null_pointer_is_valid {{\nentry:\n  {}\n  ret void\n}}\n", d, c);
        let none = HashMap::new();
        assert!(per_function(&call("%r = call i64 @f(i64 1, ptr null)"), &none).is_ok());
        assert!(per_function(&call("%r = call i64 @f(i64 1)"), &none).is_err());
        // 引用された名前どうしを取り違えない (code_of は文字列の中身を落とす)。
        let q = "define internal i8 @\"k.a\"(ptr %arg0) null_pointer_is_valid {\nentry:\n  ret i8 0\n}\ndefine internal i1 @\"k.b\"(i64 %a, i64 %b) null_pointer_is_valid {\nentry:\n  %r = call i8 @\"k.a\"(ptr null)\n  ret i1 0\n}\n";
        assert!(per_function(q, &none).is_ok());
        assert!(per_function(&q.replace("call i8 @\"k.a\"(ptr null)", "call i8 @\"k.a\"(i64 1)"), &none).is_err());
        assert!(per_function(&call("%r = call i32 @f(i64 1, ptr null)"), &none).is_err());
        assert!(per_function(&call("%r = call i64 @f(i32 1, ptr null)"), &none).is_err());
        let dv = "define internal i64 @h(i64 %a) null_pointer_is_valid {\nentry:\n  %x = udiv i64 %a, 7\n  ret i64 %x\n}\n";
        assert!(per_function(dv, &HashMap::from([("h".to_string(), 1)])).is_ok());
        assert!(per_function(dv, &HashMap::from([("h".to_string(), 0)])).is_err());
    }

    #[test]
    fn rules_are_not_satisfied_by_unrelated_tests_and_cover_llvm20_flags() {
        // 0 の検査でない icmp は除数の検査に数えない
        assert!(ok("  %c = icmp slt i64 %b, 10\n  %x = udiv i64 %a, %b\n").is_err());
        // 符号つきは -1 の検査 (INT_MIN / -1) も要る
        assert!(ok("  %z = icmp eq i64 %b, 0\n  %x = sdiv i64 %a, %b\n").is_err());
        assert!(ok("  %z = icmp eq i64 %b, 0\n  %n = icmp eq i64 %b, -1\n  %x = srem i64 %a, %b\n").is_ok());
        // urem の法は幅以下
        assert!(ok("  %r = urem i64 %b, 100\n  %x = shl i64 %a, %r\n").is_err());
        assert!(ok("  %r = urem i64 %b, 64\n  %x = shl i64 %a, %r\n").is_ok());
        // LLVM 20 の poison の印と、検算していない属性
        for l in [
            "  %x = zext nneg i32 %a to i64\n",
            "  %x = or disjoint i64 %a, %b\n",
            "  %x = icmp samesign ult i64 %a, %b\n",
            "  %x = getelementptr nusw i8, ptr null, i64 1\n",
            "  %x = fadd fast double 1.0, 2.0\n",
            "  %x = fmul nnan double 1.0, 2.0\n",
            "  %x = call i64 @g(ptr noalias %p)\n",
            "  %x = call i64 @g(ptr nonnull dereferenceable(8) %p)\n",
        ] {
            assert!(ok(l).is_err(), "{}", l);
        }
        assert!(check("define internal i64 @f(ptr noundef %p) nounwind null_pointer_is_valid {\nentry:\n  ret i64 0\n}\n", &HashSet::new()).is_err());
        assert!(check("define internal i64 @f(ptr %p) nounwind memory(read) null_pointer_is_valid {\nentry:\n  ret i64 0\n}\n", &HashSet::new()).is_err());
    }
}
