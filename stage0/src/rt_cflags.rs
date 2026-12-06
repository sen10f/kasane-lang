// 実行時の C (kir_rt.c・sysrt.c・wasm の rt.c) をコンパイルするときの共通の旗 (段 1c の CF)。
// build.rs のビットコードと、実行時に clang でコンパイルする道 (cli.rs) の両方が `include!` する。
// 符号つきの溢れを折り返しにし (nsw を出さない)、null の参照を消さず、未初期化の自動変数を 0 にし、型による別名の推論を切る。
pub const RT_CFLAGS: &[&str] = &["-fwrapv", "-fno-delete-null-pointer-checks", "-ftrivial-auto-var-init=zero", "-fno-strict-aliasing", "-Wall"];
