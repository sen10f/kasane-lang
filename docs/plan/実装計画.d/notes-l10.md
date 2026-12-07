# L10 (.ksnl → .ksn の改名) と L11 の記録 (CHANGELOG へ移す材料)

## CHANGELOG の本文案

段 2b L10: 正規形の拡張子を `.ksnl` から `.ksn` に改めた。パッケージの探索・パッケージ hash・標準ライブラリの hash・`.ksnh` との組・bindgen の書式の鍵・LSP の languageId・stdcache・editors/vscode・各種スクリプトの glob を `.ksn` に直し、リポジトリの 2381 本の `.ksnl` を `git mv` した。`src/`・`tests/` に `.ksnl` が残ると E9049 で止め、`ksn fix` が `.ksn` に改名する (中身は変えない。同じモジュールの `.ksn` があるときは改名せず E9049 のまま)。依存の `.ksnl` は読まない。参照の書き換えと改名は `scripts/rename_ksnl_to_ksn.py` (`tools` 段・`all` 段) で再実行できる (`ksnl-keep` の印のある行は書き換えない)。
拡張子はパッケージ hash と標準ライブラリ hash のパスに入るので、版 4 の lock の `stdlib` を `ksn lock --upgrade` で、依存の `hash` を `ksn update` で記録し直した (差分は `stdlib =` 17 行と `hash =` 40 行だけ。依存の中身は変わらずパスだけが変わる)。
L11: B4 で廃止と決めた API は無く、何もしなかった。

## 試験 (Tier 0。dev-fast)
通った: allow_scope・bindgen_c・deps_registry・deps_resolve・deps_vendor・doc・fmt_fix・ksnh_sync・lock_v2〜v4・lsp・packages・refactor・sec_deps・sig_impl_parity・syntax_all・toml_strict・tooling。tests/doc_examples.py は 0 失敗。
落ちた (改名と無関係。改名前の処理系でも同じ診断):
- check_diag の `stdlib_bodies_have_no_diagnostics` (`spec/stdlib/std/env.ksn:22` と `net.ksn:136` の E0020、`net.ksn:461` の E0055)。spec/tools/check_all.py の parse も同じ net.ksn:461。
- check_diag の `bare_names_in_fn_bound_effect_arguments_are_rejected` (改名前との比較は未確認)。

## 要る承認 (当てていない。auto モードの分類器が `ksn lock --accept` を拒否したため)
- selfhost/{borrow,driver (ksnc),effects,lower,types}: `ksn lock --diff` は E9060 の `[scope] io.fs.read /` だけ (承認済みの範囲)。
- examples/ui_demo: E9048 (ui の full_power・effects・externs・unsafe_blocks の記録) と E9060 (`[scope]` の io.fs.read /usr/share/fonts・io.fs.write /tmp/opencode)。ui の記録は承認済みの範囲。`[scope]` の行は承認済みの一覧に無いので、人の確認が要る。
- bench/tasks/ffi_tags/fixture/bench: cmix の E9063 (unsafe 面の hash が変わった理由は `src/cmix.ksnl` が `src/cmix.ksn` になったことだけ。承認済みの範囲)。
