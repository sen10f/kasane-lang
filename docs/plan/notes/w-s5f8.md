写し済み (w/docs6)

# w/s5f8: F8 の残り (sysroot の固定・verify-bin --rebuild・再現の道具)

起点 dev 006174be。実装だけ。試験は書いたが回していない。cargo check (dev-fast・--no-default-features --bins) は通した。

## 何をなぜ

1. sysroot の識別子を中身の hash にした (`stage0/src/native/lld.rs` の `sysroot_id`)。以前は証明書の `ident.sysroot` が固定の「未記録」で、「同じ sysroot のときに限り再現」と言えなかった。ELF は Scrt1.o・crti.o・crtn.o・crtbeginS.o・crtendS.o・libgcc.a・libgcc_s・libc.so(.6)・libc_nonshared.a・libm.so(.6)・libpthread.a の中身の SHA-256 を順に畳み、MinGW は crt2.o・libmingw32/mingwex/msvcrt/winpthread・crtbegin/crtend・libgcc の分を畳む。絶対パスは入れない (置き場が違っても同じ中身なら同じ値)。無い任意の部品は `-` を入れる。wasm・macOS (SDK が要り信頼のビルドの対象外)・crt が見つからない場合は `unpinned:<理由>` で、`--rebuild` は拒む。リンク引数の組みは `elf_params`・`elf_files` に切り出しただけで同じ (elf_args の出力は不変)。MinGW の gcc 置き場の探しも `mingw_gcc_dir` に切り出し。
   - 証明書 (`cert::Ctx.sysroot`) に載せ、既存の仕組みでバイナリの埋め込み (`sysroot=`) と出どころの記録 (`internalParameters.sysroot`) にも同じ値が載る。cli.rs の下ろしの直前 (`cert::make` の前) で `j.ctx.sysroot = lld::sysroot_id(tg.ir)` を 1 行入れた。
2. `ksn verify-bin --rebuild` (`provenance.rs` の `rebuild_check`)。設計 2.9 の (3) に作り直しの手段の指定は無いので最小の形を決めた: 通常の照合 (埋め込み・記録) が通った後、(a) 証明書の ksn・build_id が今の ksn と同じ、(b) 証明書の sysroot が今の機械の `sysroot_id` と同じ (かつ `unpinned` でない)、でなければ「一致を主張せず」止まる (E9069)。両方満たせば、証明書のあるパッケージ (`copy_tree`、target と隠しディレクトリを除く) を一時ディレクトリに写し、`KSN_CACHE_DIR` を別にして `current_exe build --release [--target T]` を走らせ、バイナリ・kasane.cert・出どころの記録 (作り直したバイナリから `attestation` で作り直して照合) がバイト一致するかを見る。別のパスで作るので、パスが成果物に混じる退行も拾う。外の道具の環境変数は外して走らせる。cli.rs は `copy_tree` を `pub(crate)` にしただけ。
3. 再現の確かめの道具 `tests/repro_check.py`。`pkg <パッケージ>`: 2 つの別のパスに写し、別キャッシュで `ksn build --release` して バイナリ・cert・記録の SHA-256 を比べる。`ksn`: ksn 自身 (信頼の変換 4.4 の 1)。同じリビジョンを 2 つの git worktree で出し、`cargo build --release --locked` (別の CARGO_TARGET_DIR、`--remap-path-prefix`) して実行体を比べる。
4. cert の `[not_verified]` の 1 行と E9069 の説明文を、--rebuild と sysroot の hash が入った現状に直した。

## 決めたこと (違えば直す)

- 作り直しの手段: 同じ ksn で `build --release` を別の場所で再実行 (外部の ksn を探しに行かない)。別の ksn で作ったバイナリは「その ksn が要る」で止める。
- sysroot の hash は libc.so.6 など「実行時の glibc」も含める (リンクが読むシンボルの元)。ディストリの更新で値が変わる = 再現の主張を切る、という意味。musl の静的リンクは入れていない (別の大きな変更)。
- (追加コミットで解決) ビルドのキャッシュ鍵 (`cli.rs` の `build_key`) に `lld::sysroot_id` を入れた。sysroot が変われば cache miss で作り直す。試験は足していない: 信頼のビルド (証明書つき) では KSN_SYSROOT が使えず (E9044)、cache miss を起こす sysroot の差し替え口が試験から無い。実機では libc の更新後に同じパッケージを `ksn build --release` して cert の sysroot が変わるのを見る。以下は入れる前の記述:
  ビルドのキャッシュ鍵に sysroot の hash は入れていない。システムの libc を更新した後に、キャッシュに残る古い成果物が再利用されると、古い sysroot の識別子のままになる (`--rebuild` は今の sysroot と違うので「止まる」側に倒れ、偽の一致にはならない)。入れるなら cli.rs のキャッシュ鍵の組みに 1 項目。決めてほしい。
- `--rebuild` は kasane.toml の path 依存がパッケージの外にあると写せず作り直しが失敗する (失敗として報告)。

## 各文書に書く文面

- 信頼の変換 2.9 (日): 「(b) sysroot の識別子は、リンクが読む crt・libgcc・libc の中身の hash (`lld::sysroot_id`)。musl の静的リンクは未で、同じ sysroot の hash のときに限り再現する。`ksn verify-bin --rebuild` は、証明書の ksn の識別子と sysroot の hash が今の ksn・機械と同じときに、パッケージを別の場所に写して `build --release` をやり直し、バイナリ・証明書・出どころの記録のバイト一致を見る。違えば一致を主張せず止まる。」(英: same meaning; "the sysroot identifier is a hash of the contents of the crt, libgcc and libc files the link reads; `verify-bin --rebuild` rebuilds a copy of the package elsewhere and requires byte-identical binary, certificate and attestation, and refuses to claim anything when the ksn or the sysroot hash differs.")
- CHANGELOG (F8 の残り): 上の 1〜4 を 1 段落。
- guarantees.toml G10 の reason: 「未: sysroot の固定…今の sysroot の識別子は「未記録」」「verify-bin --rebuild」の 2 つを消し、「sysroot の識別子は中身の hash、verify-bin --rebuild で同じ ksn・同じ sysroot の hash のときにバイト一致を確かめる。未: musl の静的リンク、再現の CI (run_tests への接続)、記録の署名」に。強さは「前段」のまま (同じ sysroot のときに限る)。
- 設計_改修計画.md の F8 の行: sysroot の固定と hash の記録・`--rebuild` を済に。`--verify-reproducible`・`ksn audit`・ksn 自身の再現の CI は残り。
- ALPHA / known-limitations: 変更なし (E9069 の説明だけ explain.rs で直した)。

## 検証してほしい試験

- `cd stage0 && cargo test --release --test verify_bin` (新規: `sysroot_id_is_a_content_hash`・`rebuild_matches_byte_for_byte`・`rebuild_refuses_a_different_sysroot`。`embedded_note_and_attestation_verify` から「--rebuild は未実装」の assert を除いた)。
- `cert` の出力文面を比べている試験 (cert 系・kverify 系・`explain` の文面) があれば、`sysroot = "未記録"` と not_verified の 1 行の変更で落ちうる。
- 手で: `python3 tests/repro_check.py pkg examples/demo` (2 つの別パスで一致)。ネイティブを作れる環境で。`repro_check.py ksn` は重い (cargo build 2 回、約 7 GB) ので段 5 の仕上げに 1 回。
- MinGW の `sysroot_id` (x86_64-windows-gnu) は実機で未確認。

## run_tests.py へのつなぎ方 (触っていない)

`# 10d2` の oneway_ledger の次に同じ形で 1 ブロック足す。
`r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'repro_check.py'), 'pkg', os.path.join(ROOT, 'examples', 'demo'), '--ksn', KSN], capture_output=True, text=True, encoding='utf-8', errors='replace')` → `step('tests/repro_check.py (2 つの作業ツリーで同じ成果物)', r.returncode == 0, r.stdout[-1500:] + r.stderr[-500:])`。KSN は run_tests.py が使う release の ksn のパスの変数に合わせる。ネイティブを作れない環境では returncode 2 を skip にする。`ksn` モードは入れない (手動・段 5 の仕上げ)。

## 残り

- `ksn build --verify-reproducible` (2 回ビルドして比べる旗) は未。`repro_check.py pkg` と `--rebuild` が同じ役を外から果たすので、旗は薄い包みで足りる (cli.rs のホットファイルなので取り込み側で)。
- `ksn audit` は実体が無い (cli.rs に振り分けも無い)。設計の範囲は証明書の読みやすい出力 (3.2 の順) と信頼の表の突き合わせで、証明書の文面が固まってから別の枝で。段 5 の必須ではない扱いにした。
- ksn 自身の再現: 道具 (`repro_check.py ksn`) だけ。rustc の版の固定 (rust-toolchain.toml)・Cargo.lock の `--locked`・build.rs が埋める stdlib.bin・ビットコードの決定性を実測して直す作業と、台帳の「再現と署名の範囲で信頼する。DDC はしていない」の 1 行、ksn の出どころの記録 (in-toto) の配布は未。
- 記録の署名・musl の静的リンクは範囲外。
