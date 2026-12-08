# fix-wasm-spa (CHANGELOG へ移す材料)

- stage0/tests/wasm_spa.rs の bindgen 定義 (bindgen_output_checks_formats_and_parses・bindgen_rejects_bad_definitions) が、L10 の一括置換で書式の鍵を `ksnl` のまま残していた。処理系 (bindgen.rs) の鍵は `ksn` に変わっているので「未知の鍵」で落ちていた。試験の定義を `ksn <path>` に直した。処理系・apps/todo_spa の .bindgen は正しく、変更なし。
