//! `std.env` (引数・環境変数) の KIR への下ろし。
//!
//! - `std.env.arg_count()`: 引数の個数。結果は `usize`。
//! - `std.env.arg(i)`: 第 `i` 個目の引数。結果は `Option<&'static str>` (`Option<fat>`)。
//! - `std.env.var(name)` / `std.env.os_var(name)`: 環境変数の値。結果は `Option<&'static str>` (`Option<fat>`)。
//!   範囲 (`[scope]` の env.vars) があれば `std.env.var` は Kasane の本体 (env.ksn) で照合してから `os_var` を呼ぶ。

use crate::kir::{Op, Pay, Ty, VId};
use crate::parser::V;

use super::{Lw, LR};

/// `std.env.arg_count` / `std.env.arg` / `std.env.var` (フリー関数)。
pub(super) fn env_call(lw: &mut Lw, _e: &V, name: &str, args: &[V], line: usize) -> LR<Option<VId>> {
    // `std.time.system_nanos` (時刻の唯一の組み込み。`TimeNowNs`) は `env` と違って引数を取らず、`i64` を返す。
    if name == "std.time.system_nanos" {
        if !args.is_empty() {
            return lw.err(line, "std.time.system_nanos の引数は 0 個のはず");
        }
        return Ok(Some(lw.emit(Ty::I64, Op::TimeNowNs { mono: false })));
    }
    // `std.io.write_stderr(buf)`: 記述子 2 への `FsWrite` (LLVM は `write(2, ..)`)。結果は `Result<usize, std.io.Error>`。
    if name == "std.io.write_stderr" {
        if args.len() != 1 {
            return lw.err(line, "std.io.write_stderr の引数は 1 個のはず");
        }
        let Some(buf) = lw.expr(&args[0])? else { return Ok(None) };
        let (ptr, len) = super::fs_lower::fs_buf_ptr_len(lw, buf, line)?;
        let fd = lw.emit(Ty::I32, Op::Const(2));
        let res = super::fs_lower::fs_err_ty(lw, Ty::Usize);
        return Ok(Some(lw.emit(res, Op::FsWrite { fd, buf: ptr, len })));
    }
    // `std.rand.fill_secure(buf)`: OS の乱数で `buf` を埋める (`RandFill`)。結果は `Result<(), std.io.Error>`。
    if name == "std.rand.fill_secure" {
        if args.len() != 1 {
            return lw.err(line, "std.rand.fill_secure の引数は 1 個のはず");
        }
        let Some(buf) = lw.expr(&args[0])? else { return Ok(None) };
        let (ptr, len) = super::fs_lower::fs_buf_ptr_len(lw, buf, line)?;
        let res = super::fs_lower::fs_err_ty(lw, Ty::Unit);
        return Ok(Some(lw.emit(res, Op::RandFill { buf: ptr, len, fatal: false })));
    }
    // R4: 範囲の表 (下ろしの定数。kir_lower の `env_table`)。
    if name == "std.env.scope_table_raw" {
        let bytes = super::env_table().into_bytes();
        let data = lw.emit(Ty::Ptr(0), Op::StaticBytes(bytes.clone()));
        let n = lw.emit(Ty::Usize, Op::Const(bytes.len() as i128));
        let fat = lw.fat_ty();
        return Ok(Some(lw.emit(fat, Op::Make { variant: None, fields: vec![data, n] })));
    }
    // R4: 範囲の表が空なら、公開の std.env.var (範囲の照合の Kasane の本体) を通らず OS の取得へ直に下ろす
    // (範囲を書かないプログラムの KIR を変えない)。`std.env.os_var` はいつも OS の取得。
    let name = match name {
        "std.env.os_var" => "std.env.var",
        "std.env.var" if !super::env_table().is_empty() => return Ok(None),
        n => n,
    };
    let fat = lw.fat_ty();
    let opt_fat = Ty::Opt(Pay::Agg(match fat {
        Ty::Agg(a) => a,
        _ => return lw.err(line, "fat 型が見つからない"),
    }));
    let op = match name {
        "std.env.arg_count" => {
            if !args.is_empty() {
                return lw.err(line, "std.env.arg_count の引数は 0 個のはず");
            }
            Op::EnvArgCount
        }
        "std.env.arg" => {
            if args.len() != 1 {
                return lw.err(line, "std.env.arg の引数は 1 個のはず");
            }
            let Some(index) = lw.expr(&args[0])? else { return Ok(None) };
            if lw.vty(index) != Ty::Usize {
                return lw.err(line, "std.env.arg の引数は usize ではない");
            }
            Op::EnvArg { index }
        }
        "std.env.var" => {
            if args.len() != 1 {
                return lw.err(line, "std.env.var の引数は 1 個のはず");
            }
            let Some(name_v) = lw.expr(&args[0])? else { return Ok(None) };
            if lw.vty(name_v) != fat {
                return lw.err(line, "std.env.var の引数は &str ではない");
            }
            Op::EnvVar { name: name_v }
        }
        _ => return Ok(None),
    };
    let res_ty = match name {
        "std.env.arg_count" => Ty::Usize,
        "std.env.arg" | "std.env.var" => opt_fat,
        _ => return Ok(None),
    };
    Ok(Some(lw.emit(res_ty, op)))
}
