日本語 | [English](ALPHA.en.md)

# ALPHA.md — Kasane (ksn) 公開アルファ版 0.1.0-alpha.1 向け案内

> これはアルファ版です。言語の仕様・標準ライブラリ・道具は、アルファの間に互換性の無い形で変わることがあります（版が `0.x` の間の決まり、仕様 10 章の互換性の行）。Edition 1 の凍結（5.4.1「Edition 1 の範囲」）は、アルファで寄せられた声を受けてから行います。

## 1. Kasane とは

Kasane は「LLM が書き、機械が検証する、契約重視のシステム言語」です（実装計画 1.1）。人間が読むのは、関数のヘッダ（`uses` / `panics` の契約）、`test` 定義、公開 API の 3 つだけで、本体は検査器が型・借用・効果を保証します。処理系は Rust 製の単一バイナリ `ksn` で、Linux x86_64 ホスト上で動作します。ソース拡張子は `.ksn`（コメント無しの正規形）と `.ksnr`（コメント付き、人が書く Rust の部分集合の入力言語。写し直した結果が `.ksn` とバイト一致することを `tests/ksnr_roundtrip.py --strict` が確かめます）です。公開するパッケージが配るのは `.ksn` だけです。旧来の `.ksnh`（コメント付きの `.ksn`）は非推奨で、`ksn strip`・`ksn sync` とともに次の版で廃止します（リポジトリの `.ksnh` は `.ksnr` に移しました）。

## 2. 動作要件

- ホスト OS: Linux（x86_64）。macOS は未対応です。Windows ホストでの開発も未対応ですが、Linux から Windows 向けへのクロスコンパイルは可能です。
- このバイナリ版 (`ksn-<版>-x86_64-linux-gnu.tar.gz`): glibc 2.30 以上の x86_64 Linux で動きます (`ksn` 本体は Debian 12・Debian 13・Arch の現行で確認する対象。tarball の `REQUIRES.txt` に要る glibc の版を書いてあります)。LLVM とリンカ (lld) は実行体に入っているので、clang・ld・LLVM は要りません。共有ライブラリは glibc の `libc` / `libm` / `libpthread` / `libdl` だけです。
- `ksn build` (ネイティブ生成) が使う、利用者のマシン側の C の開発ファイル (crt 目的ファイルと libgcc):
  - Debian / Ubuntu: `sudo apt install libc6-dev libgcc-12-dev` (Debian 12。Debian 13 は `libgcc-14-dev`。`gcc` を入れれば一式入ります)
  - Arch: `sudo pacman -S gcc glibc` (`gcc` が `/usr/lib/gcc/x86_64-pc-linux-gnu/<版>/` の crtbeginS.o・libgcc を持ちます)
- `ksn build --release` で作った実行体を動かす環境は Linux 6.7 以降に限ります。実行体は起動の直前に Landlock ABI 4 (TCP のポートを絞る。Linux 6.7 で入る) と seccomp を自分に掛け、ABI 4 が無いカーネルでは終了コード 101 で止まります (サンドボックスは弱めません)。Debian 12 (カーネル 6.1)・Ubuntu 22.04 (5.15) では `ksn` 本体は動きますが、生成した release の実行体は起動しません (Debian 13・Ubuntu 24.04 以降は可)。`ksn check` / `test` / `run` (VM) は影響を受けません。
  - 足りないとき `ksn build` は見つからないファイルと入れる package を示して失敗します。`ksn check` / `test` / `run` はこれらを要しません。
- ソースから自分でビルドするだけなら: Rust（cargo）、clang か gcc、Python 3.10 以上、git。ネイティブ生成の既定ビルドには LLVM 20 開発ファイル・zlib/zstd 開発ファイルも必要です（README の「必要な環境」）。

## 3. 導入（実際に確認した手順）

配布用の tarball（`ksn-<版>-x86_64-linux-gnu.tar.gz`）を GitHub の Release から取得して展開します。`ksn` 本体は Arch Linux と Debian 12 以降で動きます（要る glibc は 2.30 以上）。`ksn build --release` の実行体を動かせるのは Linux 6.7 以降です（2 章）。
配布用の tarball を展開し、`ksn` を PATH に置きます。ライセンスは `LICENSE-MIT` / `LICENSE-APACHE`、同梱の第三者のライセンスは `THIRD_PARTY_LICENSES`、整合の確認は `SHA256SUMS` で行います。

```bash
# ksn を PATH に置く（例）
tar xzf ksn-<版>-x86_64-linux-gnu.tar.gz
cd ksn-<版>-x86_64-linux-gnu
# ksn 単体で動作します（標準ライブラリは実行体に埋め込まれています）
mkdir -p "$HOME/.local/opt" && cp -r . "$HOME/.local/opt/ksn"
ln -sf "$HOME/.local/opt/ksn/ksn" "$HOME/.local/bin/ksn"
export PATH="$HOME/.local/bin:$PATH"

# キャッシュは既定で ~/.ksn/cache（自分だけが書ける 0700 のディレクトリ）に置かれます。
# KSN_CACHE_DIR で変える場合も、ほかの利用者が書き込める場所（/tmp など）は避けてください。

ksn --version   # ksn 0.1.0
```

`ksn` コマンドは、パッケージ（`kasane.toml` がある所）の中で実行します。下のディレクトリからでも、上へたどってパッケージを見つけます。

## 4. 10 分チュートリアル

### 4.1 パッケージを作る

```bash
mkdir -p /tmp/alpha_try && cd /tmp/alpha_try
ksn new hello && cd hello
```

生成されるファイル: `kasane.toml`、`kasane.lock`、`src/hello.ksn`。

### 4.2 コードを書く（`uses` / `panics` を使う関数とテスト）

`src/hello.ksn` を次の内容に書き換えます。

```kasane
fn hello.double(n: i32) -> i32 uses [] panics never
    (core.num.Wrapping.new(n) + core.num.Wrapping.new(n)).get()
end hello.double

fn hello.main() -> Result<(), std.io.Error> uses [io.console.out] panics never
    std.io.print_line("double: 4")?
    Ok(())
end hello.main

test hello.double.test_basic
    core.check.eq(hello.double(2i32), 4i32)
end hello.double.test_basic
```

- `uses [...]` は副作用（コンソール出力・確保など）を宣言します。
- `panics never` は panic しないことを保証します（添字 `a[i]` や整数の `+` など panic しうる式は不可）。デッドロック検出（終了コード101）、資源の枯渇、呼び出しの深さの上限（終了コード102）はこの保証の対象外です。
- `?` は `Result` の失敗を呼び出し元に伝えます。

### 4.3 検査・整形・実行

```bash
ksn fmt        # 正規形へ整える（書き方は 1 通り）
ksn check      # 診断 0 件なら何も出力しない
ksn test       # テストを実行
ksn run        # 実行 (VM)
```

`ksn test` の出力: `test hello.double.test_basic ... ok` / `1 passed; 0 failed`。
`ksn run` の出力: `double: 4`。

`ksn fmt` の出力と違うファイルは E0020（整形未済）になります。ほかの誤りも同時に出るので、`ksn fmt` で整えてから残りを直してください。

### 4.4 ネイティブ実行ファイルをビルドして動かす

```bash
ksn build --release
./target/release/hello
```

出力: `double: 4`。ビルドの最後に `built: target/release/hello (native)` と置き場所が出ます。

## 5. ドキュメントの場所

- チートシート（書き方の一覧、E0042 などの誤り例と正しい書き方）: `チートシート.md`
- 文法: `spec/grammar.ebnf`、標準ライブラリ API: `spec/stdlib/`
- チュートリアル（3 つの実例）: `docs/tutorial.md`
- 既知の制限: `docs/known-limitations.md`
- 診断コードの説明: `ksn explain <コード>`（例 `ksn explain E0042`）
- パッケージの API 文書: `ksn doc`（`target/doc/index.html`）、標準ライブラリ: `ksn doc --std`
- 実装の現状・制限: `docs/plan/実装計画.md`

## 6. 既知の制限（アルファ時点）

- `ksn run` / `ksn test` の実行系は VM（KIR → バイトコード）だけです。木走査インタプリタは削除したので、VM に下ろせない形は退避せず、`ksn: E9040: this program does not lower to the VM engine, so it cannot run: <理由>` を出して終了コード 1 で止まります（`ksn test` は下ろせないテストだけを `FAILED: E9040: ...` にして、残りは走ります）。`--engine=tree` / `KSN_ENGINE=tree` は廃止を告げて終了コード 2、`--engine=vm` は何もしません。出力がおかしいときは `ksn test --both`（VM とネイティブの比較）の結果を添えて知らせてください。`--watch` も VM です。VM は起動時に大きな仮想領域を予約するので、`ulimit -v` を付けるなら 8 GB 以上にしてください（それより小さいと、大きな入出力で `AllocError` の panic になります）。標準出力は VM・ネイティブのどちらも、1 行ごとに書き出します（大量に出すときは文字列にまとめてから 1 回で出すと速い）。
- macOS でのホスト実行・ビルドは未対応。Windows ホストでの開発も未対応（Linux からのクロスビルドは可能）。
- 配布物は x86_64 Linux（`ksn` 本体は Arch、Debian 12 以降。release の実行体を動かす環境は Linux 6.7 以降）だけです。ライセンスは MIT または Apache-2.0（`LICENSE-MIT` / `LICENSE-APACHE`、同梱の LLVM などは `THIRD_PARTY_LICENSES`）。
- 検査器（`ksn check`）は、通ってはいけないコードを拒むことを目指していますが、穴探しでまだ穴が見つかり続けています（直したものは `stage0/tests/data/unsound/` にあります）。安全性が要るコードでは、ネイティブのビルドを ASan などでも確かめてください。おかしな受理を見つけたら、ぜひ知らせてください。
- `kasane.toml` の `[native]`（C のライブラリのリンク）を使うパッケージは、依存も含めて `[unsafe]` に `native = true` を書く必要があります（無ければ E9024）。C のライブラリは起動時にコードを実行できるためで、`ksn unsafe` で一覧できます。
- 中央の公共パッケージレジストリはありません。`ksn publish --registry <URL>` でレジストリ（またはパス）へ公開できます。依存は `kasane.toml` のローカルパスまたは Git URL + コミットハッシュで指定します。
- `std.net` の非同期（`accept_async` / `read_async` / `write_async`）は Linux のみです。
- `std.process` の子には、親の環境のうち基本の組（PATH・HOME・LANG・LC_ALL・LC_CTYPE・TZ・TMPDIR・TERM。Windows では SYSTEMROOT・SYSTEMDRIVE・WINDIR・COMSPEC・PATHEXT・TEMP・TMP・USERPROFILE も）と、根の `kasane.toml` の `[scope]` の `"env.vars"` に書いた名前と前置きの変数だけが渡ります。ほかの変数（API キーなど）を子に渡すには `Command.env` で明示してください。`env_clear()` は基本の組も消します。
- `std.tls.connect` は系の CA の束を固定パス（`/etc/ssl/certs/ca-certificates.crt`・`/etc/pki/tls/certs/ca-bundle.crt`・`/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem`・`/etc/ssl/ca-bundle.pem`・`/etc/ssl/cert.pem`）の最初にあるものから読みます。`SSL_CERT_FILE`・`SSL_CERT_DIR` で CA を差し替える使い方は効きません。別の CA で検証するには `std.tls.connect_with` の `ca_file` に PEM を渡してください。
- ネイティブ生成に下ろせない形（一部の `std.tls`・FFI など）や必要なコンパイラが無い場合、`ksn build`（デバッグも `--release` も）は理由つきの E9040 で失敗します（インタプリタ同梱バンドルへの退避は廃止しました。`--allow-bundle`・`--native-required` も廃止）。`ksn test --both` は下ろせないテストだけを E9040 で失敗にします。下ろせない形は `ksn check` が先に指し、同じ意味で下ろせる書き方のある形は誤り E9041（書き換え先つき）、それ以外は警告 W9040 です。まだ下ろせない主な形は、スレッドへ渡す局所の `Mutex`、128 ビット整数の `checked_neg`・`checked_abs`・`checked_shl`・`checked_shr`・宛先が 128 ビットの `try_from_*`・`parse`、wasm32 専用の関数を使うパッケージのホスト向けのビルドです（[既知の制限](docs/known-limitations.md)）。
- 配列は Copy の値で、`let`・代入・`capture [move x]`・`for v in x`・`*r` の写しは元と記憶を共有しません（3 実行系で同じ）。局所の配列の配列の丸ごとの写しは KIR に下ろせず、`ksn build --release` は E9040 で失敗します（`docs/known-limitations.md`）。
- 手書きの `impl core.ops.Drop` の `drop` は、スコープの終わり（宣言の逆順）・再代入・`core.mem.drop`・文の終わりの一時値で呼ばれます（`ksn run` / `ksn test` / ネイティブで同じ。実行は KIR で、KIR に下ろせなければ理由付きで失敗します）。KIR に下ろせない形が含まれる場合の失敗は `docs/known-limitations.md` を参照してください。`ksn debug` / `ksn dap` も VM で走るので、手書きの `Drop` を持つパッケージもデバッグできます。
- `ksn fix` が自動修正できるのは一部の診断（E1108 / E1020 / E2041 / E2042）のみです。
- スレッドを作れずに `std.thread.spawn` が失敗したとき、ネイティブと VM は `spawn failed: ...` の panic でプログラムを止めます (終了コード 101)。`spawn` は `JoinHandle` をそのまま返し、`Err(SpawnError)` を返す形はありません (どの実行系も同じ)。
- `std.task.block_on_threads` の VM は、本物の並列ではなく 1 本のスレッドの協調で動きます（`sleep`・空の `recv`・満杯の `send`・ロックの待ち・`join` で切り替わります）。タスクの閉包がチャネルの端 (`Sender` / `Receiver`) を取り込む形も VM とネイティブで下ります。また、ロックや時刻・`sleep` を呼ばない空回りの `loop` は、他のタスクに切り替わりません。こうした形は `ksn build` のネイティブでは動きます。
- VM の `block_on_threads` で、ロックを持ったまま `std.thread.sleep` するタスクがあると、ほかのタスクがそのロックを待つ間に誤って deadlock（101）と判断されることがあります。ネイティブ（`ksn build`）では正しく動きます。
- `dyn` 型・クロージャの C 関数ポインタ渡し（`core.ffi.trampoline` が必要）など、一部は未対応または制限あり。

- 区別型・範囲型の基の型は整数 12 型だけです。範囲型の `T.new(..)` は整数リテラルだけです。範囲型を使う証明は、`x.get() ± k` の溢れ・下端が 1 以上の範囲型 (`core.num.NonZeroU8` ほか) の `n.get()` による `/` `%`・上端が N 未満の範囲型による固定長配列の添字だけで、`Vec`・スライスの添字は `panics never` で書けません。契約 `pre` / `post` の静的な証明は限られた形だけです (示せない形は E4043・E4044)。
- 環境を持つクロージャを型を消した関数値として持ち運ぶには `alloc.closure.pack(f)?` で包みます (E4040)。包んだ値は所有の `alloc.closure.Closure` (Copy / Clone でない。複製は `try_clone`) で、取り込める型はスカラー・`&str`・`move` した `Vec` / `String` です。`ksn fix` の E4040 の直しは限られた形だけです。参照を要素に持つ配列と、参照を取り込む閉包を総称の型引数に通して外へ出す形は E3060 です。
- `std.secret.Secret<T>` は `expose` が `&T` を返す形で、0 消しと定数時間比較の保証はありません。`HashMap.with_seed` の種は反復順を変えません。
- G14 の socket: 範囲つきの網の葉だけを持つ実行体は AF_UNIX (`io.display` が無いとき) と、範囲がすべて IP・CIDR のときの UDP などを拒みます (宛先は見ません。名前の範囲では UDP を通します)。`io.display` だけの実行体は AF_INET・AF_INET6 を拒むので TCP 経由の X11 は使えません。
- `[scope]` の `io.net.connect` / `io.net.listen` には `unix:/絶対パス` (UNIX ソケット) も書けます。字面の完全一致で、OS の層は宛先のパスを絞れません。入口の `heap M` が数えるのは `alloc.raw.Buf` の確保だけです。検算器の型つきの Ptr の確かめは空間の安全 (型と範囲) だけで、借用の時間の安全とデータ競合は前段の判定です (前提と範囲は [既知の制限](docs/known-limitations.md))。
- 再現可能ビルド: sysroot の識別子は中身の hash で、musl の静的リンク・`--verify-reproducible`・`ksn audit` は未です。`ksn verify-bin --rebuild` は同じ ksn・同じ sysroot の hash のときだけ一致を確かめます。
- Option / Result のコンビネータ (E2076)・`core.iter` のアダプタ (E2077)・`let _名前 = e` (E2078) は利用者のコードで禁止です。詳しくは [既知の制限](docs/known-limitations.md)。

### 効果の 22 葉への移行

効果は 22 個の葉 (`io.fs.read`・`io.console.out`・`io.handle`・`time.wall` など) だけで書きます。前の名前 (`io.fs`・`io.console`・`time` などの親) で書いたコードは E4032 になるので、パッケージの直下で `ksn fix --weaken` を 1 回打って移してください (関数の見出しは本体の葉ちょうどに、共有状態の操作に新しく要る `state` などは `--weaken` で足します)。欄の無い `extern` は E4034 で、`ksn fix` は埋めないので、外の関数の振る舞いを確かめて `uses [..] panics ..` を手で書きます。`Fn*` 境界の効果実引数の省略は E4036 で、`ksn fix` が明示の形に書き出します。`Fn*` 境界の効果実引数は葉の並び `[..]` か宣言した効果変数で、panic の実引数は `never`・`may`・宣言した panic 変数で書きます (角括弧の無い名前 `state` は E4033、親の名前 `process` は E4032 で、葉が 1 つに決まれば `ksn fix` が `[..]` に直します)。公開の関数に新しく要る葉の E4001 は素の `ksn fix` では直らず、文面が `ksn fix --weaken` を示します。

### 既存のパッケージの移行の順 (信頼の変換)

依存を使うパッケージは、次の順で直します。

1. **unsafe・native を使う依存は、根の `kasane.toml` の `[trusted]` の行が無いと止まります** (unsafe の面は E5001、面が変わると E9063、`[native]` は E9024)。`ksn fix` はこの行を書きません。止まった文面が示す 1 行 (`dep = { unsafe = { hash = "sha256:…" } }`。extern があれば `link`、`[native]` があれば `native` も) を、依存の中身を確かめた人が書きます。
2. パッケージの直下で `ksn fix` を打ちます。旧拡張子 `.ksnl` (E9049) を `.ksn` に改名します (中身は変えません。同じモジュールの `.ksn` もあるものは改名しないので、どちらかを消します)。 <!-- ksnl-keep -->
3. 人が `[trusted]` のほかに `[allow]` (依存・モジュールごとの要承認の葉の上限。超えると E9045、`ksn lock --accept` では通らない) と `[scope]` (範囲を付ける 6 葉の範囲。許した葉にキーが無いと E9046) を根の `kasane.toml` に書きます。`[allow]` に性質の葉などを書くと E9047 (`ksn fix` が消します)。根が自分の行を `[allow]` に書かなければ、根の上限も範囲も求めません。`[scope.<依存>]` は書式だけの予約です (`docs/known-limitations.md`)。
4. `ksn lock --upgrade` で lock を版 4 と今の前提 (ksn の版・標準ライブラリの hash・効果の表) に移します (E9048。記録済みのものを形だけ移し、新しいものは承認しません)。続けて `ksn lock --diff` で差分を見て、人が `ksn lock --accept <依存>@<トークン>` で承認します。

## 7. 問題の報告方法

バグや不明な点は、GitHub の Issues でお知らせください: https://github.com/sen10f/kasane-lang/issues

報告には、次のものを付けてください。

- `ksn --version` の出力と、OS（ディストリビューションと版）
- 再現できる最小のプログラム（`kasane.toml` と `src/` の `.ksn`）と、実行したコマンド
- 期待した結果と、実際の出力・終了コード（診断は `ksn check --json` の出力があると助かります）
- 実行系による違いが疑われるときは、`ksn test --both` の結果も

検査を通ってはいけないコードが通った（健全性の穴）と思われるときは、その旨を題に書いてください。

再現を送っていただける場合は、次の情報を添えてください。
- `ksn --version` の出力
- ホスト OS とアーキテクチャ（`uname -a`）
- 再現する最小の `.ksn` ソースと `kasane.toml`
- `ksn check` / `ksn run` / `ksn build` のエラーメッセージ（コピー＆ペースト可）

## 8. Edition 1 の範囲（何が入る / 何が実験的か）

Edition 1 は処理系の核だけを凍結する。

- 凍結するもの（言語・コア標準ライブラリ・ツール）：検査器（`ksn check`）、実行系（VM + LLVM ネイティブ）、`check` / `run` / `test` / `build` / `fmt` / `fix`、LSP、およびこれらが使う言語仕様とコア標準ライブラリ（`core` / `alloc` / `std` のうち Edition 1 で確定した範囲）。
- 実験的で Edition 1 の範囲外：`ui/`（UI）、WASM SPA、パッケージレジストリ / `publish`、セルフホスト（stage1/stage2）、bindgen。これらは Edition 1 の契約には含まず、v1 以降で検討する。`ui/` は std.display (ksn に埋め込んだ C の橋) を呼ぶ安全な Kasane だけで書かれ、`[unsafe]`・`[native]` を持たない。描くには実行時に libwgpu_native.so などが要る (docs/known-limitations.md の std.display の節)。
