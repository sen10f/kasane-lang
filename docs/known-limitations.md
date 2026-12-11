日本語 | [English](en/known-limitations.md)

# 既知の制限

この文書は、アルファ版 `0.1.0-alpha.1` の使用と実装上の制約をまとめます。

## ホストと配布対象

- macOS でのホスト実行と macOS 向けビルドには対応していません。動作確認済みのホストは Linux（x86_64）です。
- Windows 向け実行ファイルは Linux からクロスコンパイルできますが、Windows 上のホスト開発環境には対応していません。
- 配布用のビルド済みバイナリは x86_64 Linux（Arch、Debian 12 以降。要る glibc は 2.30 以上）向けです (`ksn` 本体の対象。`ksn build --release` の実行体を動かせるのは Linux 6.7 以降で、Landlock ABI 4 が無いと終了コード 101 で止まる。下の G14 の項)。ライセンスは MIT または Apache-2.0（`LICENSE-MIT` / `LICENSE-APACHE`）。

## パッケージレジストリ

中央の公共パッケージレジストリはありません。依存パッケージは、`kasane.toml` に記述したローカルパス、または Git の URL とコミットハッシュで取得します。バージョン範囲の指定はありません。`ksn publish --registry <URL>` でレジストリ（またはパス）へ公開でき、`ksn update` と `ksn vendor` は利用できますが、`vendor` の実ネットワーク動作は未検証です。

根の `kasane.toml` の `[trusted]`（依存ごとの `unsafe`・`link`・`native` の面の hash）は 3 項目とも効きます。依存の `[unsafe] modules` は、根の `[trusted]` の `unsafe` の hash が今の面と一致するときだけ効き、依存の `extern` の宣言はさらに `link` の hash の一致が要ります（無ければ E5001、面が変わったら E9063）。依存の `[native]` は `native` の hash の一致が要ります（無ければ E9024）。承認された依存の `[native] dynamic` の共有ライブラリは、依存の `search` から探して実行時に開くので、VM・ネイティブのどちらでも使われます。リンカに渡す (`-l` と `static` のアーカイブ) のは根の `[native]` だけです。依存の名前と項目（`dep = { unsafe = {} }` の承認待ちの `{}` でもよい）は人が書き、hash は `ksn lock --diff` のトークンでの `ksn lock --accept <依存>@<トークン>` が書きます（`ksn check` の E5001・E9024 が示す値を人が書き写してもよい。`ksn fix` と LSP は書きません）。差分を見た承認 (失効した項目のトークンでの承認) は、差分の元の面の hash を `reviewed_from` に書き、lock の `trusted` にも写します (初めての承認では書きません)。根の `[trusted]` に無い全権の依存は、枠 `/etc/ksn/policy.toml`（root の持ち物で、ファイルと `/etc/ksn`・`/etc` を group と other が書けないこと。満たさなければ警告を出して無視）が根と依存の効果をすべて上限 `effects` の中に収め、依存の面の hash を `[trusted]` に載せていれば承認済みとして扱います（G3。人が `[trusted]` に書いた依存には効かず、人の承認からの広がりは E9063・E9060 で止まります）。枠の守りは、AI のアカウントに sudo が無く ksn の実行体を AI が書けないことが前提で、WSL は Windows の側から `wsl -u root` で root になれるので OS の守りは効きません（AI のプラグインやフックの書き込みの禁止は案内であって守りではありません）。lock に承認の種類は記録しません。`ksn lock --diff` のトークンは AI も読めるので、枠に `approvals = "root"` が無いと人の承認を AI が代わりに打てます（check の要約がそれを 1 行で示します）。有効にすると（G4）、門に掛かる承認は人が `sudo ksn approve <依存>@<トークン>` で root の持ち物の `/etc/ksn/approvals/` に書いた記録でしか効かず、`ksn lock --accept` は拒まれ、記録に無い lock・`[trusted]` の広がりと、枠が覆わない記録の無い依存（基準の後に足した依存を含む）は E9064 で止まります（有効にした直後は人が今の状態を見て `sudo ksn approve --baseline`）。これも AI のアカウントに sudo が無いこと（パスワードなしの sudo や直前の sudo の記憶でも崩れるので、AI は sudo の無い専用のユーザーで動かすのが確実）と、`sudo` で走らせる ksn の実行体が root の持ち物であることが前提で、WSL では破れます。承認の記録はリポジトリと一緒に動かないので、機械ごと・CI ごとに承認します（動かすには人だけが持つ鍵の署名が要り、チームで使う段で決めます）。`path` の依存も `git`・`registry` と同じく `kasane.lock` に hash と公開の署名・効果を記録して照らすので、同じ作業ツリーの path の依存を編集するたびに E9022 で止まり、`ksn update` で記録し直す必要があります (署名・効果が変われば続けて E9060〜E9062 と `ksn lock --accept`)。`[native] static` のアーカイブもハッシュの対象なので、手元でアーカイブを作り直したときも同じです。

全権の印 (`ksn check` の `note: full power` の行と `ksn unsafe` の `full power:` の行) はパッケージ単位の表示と extern の `link` は `"<ライブラリ>:記号"` が必須で、ライブラリは論理名 `c`（libc）・`m`（libm）か、宣言したパッケージの `[native]` に挙げた名前だけです（lib の無い形は E1031、パス・ファイル名・`[native]` に無い名前は E1032。wasm の `env:` と Windows の `msvcrt` は制限の外）。確かめるのは書き方だけで、VM は `c`・`m` と static の名前の記号をホストのプロセスと `[native] dynamic` のライブラリから引くので、別のライブラリの同じ名前の記号に解決することは止めません。dynamic の名前は `ksn build` で `-l` としてつなぐので、つなぐときにライブラリが要ります（ELF は `--as-needed` なので、実行時に引くだけのライブラリは起動に要りません）。標準ライブラリのファイル（`rt_panic`・`std.tls` の `libssl.so.3`）は検査の対象外です。

Windows 版の `ksn.exe` の VM は、`extern` の呼び出しとコールバックを Microsoft x64 の規約 (引数の位置で決まるレジスタ、1・2・4・8 バイト以外の構造体は複製へのポインタと sret) で行います。割り当ては Linux の上で同じ規約の関数を呼ぶ単体試験で確かめていますが、Windows の実機と wine での確認はまだです。

`ksn lock --accept` の門だけに使います。check の合否を変えず、`kasane.lock` や証明書にはまだ載りません。全権の依存を推移的に呼ぶ関数の葉に「申告」の印を移す関数単位の推移は段 2 からです。

`ksn lock --accept` の門 (初めての依存・E9060・E9063・全権の印や経由の増加はトークン `依存@<8桁>` が要る) は、古い差分や読んでいない差分を誤って承認することを止めるだけです。トークンは `ksn lock --diff` の出力から誰でも (AI も) 読めるので、人の承認を AI が代わりに打つことは止まりません。前の印は `kasane.lock` の記録 (`trusted` の `unsafe`・extern・`native_libs`・`deps`) から求めるので、`ksn update` が書き直した `deps` に新しく現れた全権の依存の経由は増加として見えません。初めての依存は `ksn update` が記録を書かず、`ksn lock --diff` のトークンでだけ記録されます (段 2b の L8) が、このトークンも AI が読めます。`ksn lock --diff` が差分に使う承認した面の中身は、利用者ごとの ksn のキャッシュ (`<KSN_CACHE_DIR>/surfaces/`) にだけあり、ksn がその面の hash を求めたとき (承認の前の `ksn lock --diff` や check) に書かれます。G4 が有効なときは、`sudo ksn approve` が承認した面の中身を root の持ち物の記録の隣 (`/etc/ksn/approvals/surfaces/`) にも置くので、root の画面でもキャッシュの掃除の後でもその機械では差分が出ます。G4 が無効なとき (と G4 の基準 `--baseline` より前の承認) は、別の機械・別の利用者 (`sudo` で HOME が変わる root を含む。root はキャッシュに書きません)・キャッシュの掃除 (`KSN_CACHE_MAX`) の後では承認した中身が無いので、差分の代わりに今の全文を出します。中身を機械の間で運ぶ形は未定です。保存庫は AI も書けるので、hash の合う通常のファイルだけを 64 MiB まで読みます (FIFO などは無いものとします)。G4 が無効なとき、差分の基準は根の `[trusted]` の hash なので、AI が自分で保存庫に入れた中身に `[trusted]` を向けると差分を小さく見せられます (G4 が無効なら AI は承認そのものを打てるので、守りの差はありません)。G4 が有効なときの基準は root の持ち物の承認の記録の hash です。差分の上の「できることの変化」の要約は字句で数えます: C の関数の使用は extern の FQN そのものの道 (呼び出しと関数の値) だけを数え、数えるのは unsafe のモジュールのソースだけです。生のポインタなど extern を使わない unsafe の操作と、C のソースの中身は数えないので、`=> no new …` は「差分を読まなくてよい」ではなく、「新しく増えた C の関数・ライブラリ・unsafe のモジュール・`unsafe` は無い。変わった所は差分で読む」という意味です。緑の `=> no change in what it can do` は面がまったく同じで、門の他の行 (E9060・E9064) も無いときだけ出ます。

ベンチの FFI の課題 `ffi_tags` の雛形 (`bench/tasks/ffi_tags/fixture/`) の `[trusted]` と `kasane.lock` は、利用者の承認 (Q7) により AI が `ksn lock --accept` で書いたものです。G4 が有効な機械 (`/etc/ksn/policy.toml` の `approvals = "root"`) では人の承認の記録が無いので、この課題は check で止まります。

## `[allow]` と `[scope]`

根の `kasane.toml` の `[scope]` (範囲を付ける 6 葉の範囲) は、書式と正規形と、`[allow]` で許した範囲の葉にキーがあること (E9046) までを確かめます。`io.fs.read`・`io.fs.write` の範囲は、std.fs の入口 (Kasane で書いた本体 1 つ) が実行時に照合し、範囲の外のパスは `PermissionDenied`、根の下は根の Dir から beneath で開きます (読みは木の中の symlink を辿り、書きはどの symlink も辿らない。`"/"` でも /proc・/sys・/dev とその下の擬似 FS は含まない)。強制するのは VM (`ksn run`・`ksn test`) と Linux のネイティブだけで、`ksn kir --run`・`--native` は 101 で止め、Windows のネイティブは `ksn build` が止めます (Unsupported)。読みが木の中の symlink を辿るのは openat2 のあるカーネル (Linux 5.6 以降の x86_64・aarch64) だけで、無いホストでは読みもどの symlink も辿らず ELOOP の `Err` になります (閉じた側)。範囲つきの `exists`・`metadata` は対象を O_PATH で開いて調べます (FIFO で止まらず、読み権も要らない)。wasm は範囲を書いたときの照合後の取得が `Err` (ENOSYS) になり、範囲つきでは std.fs が使えません。根の Dir は取得ごとに開き直し (遅延の preopen の持ち越しはまだ無い)、`rename` の両端が別の根の下なら `InvalidInput` です。`io.net.connect`・`io.net.listen` の範囲は、std.net の入口 (`connect`・`connect_timeout`・`listen`・`UdpSocket.bind`・`UdpSocket.send_to`・`resolve`。Kasane で書いた本体 1 つ) が呼び出しごとに照合し、範囲の外は `std.net.Error` の code 13 (`std.io.Error` を返す `send_to`・`resolve` は `PermissionDenied`)、字面の誤りは code 22 (`InvalidInput`) です。名前は解決の前に範囲の名前と完全一致 (大文字小文字と末尾の `.` は区別しない) で照合し、一致しなければ解決しません (範囲が CIDR だけなら名前は必ず拒まれる)。名前で許すと、その名前の解決先 (DNS rebinding を含む) まで許すことになるので、内部網を守るときは CIDR で書いてください。IP の字面は CIDR とポートの範囲で照合し、IPv4 を写した IPv6 は IPv4 として照合し、IPv4 互換の IPv6 は `InvalidInput` です。`listen`・`UdpSocket.bind` は IP の字面だけで、名前は照合の前に `InvalidInput` です。`resolve` はポートを見ず名前 (か IP) だけを照合します。強制する実行系は fs と同じです (`ksn kir --run`・`--native` は 101)。範囲を書かないときの `listen` は今までどおり名前も受けます (AI_NUMERICHOST に絞るのは G14 の段)。`env.vars` の範囲は `std.env.var` の本体 (Kasane で書いた 1 つ) が照合し、範囲の外の名前は変数があっても `None` です (名前は完全一致、`{ prefix = "…" }` は前置き)。強制する実行系は io.fs.* と同じです (`ksn kir --run`・`--native` は 101)。`std.env.var` を通らない取得 (extern の C の getenv など) は絞りません (OS の層での消去は G14 の段)。`ksn test` は、根の `[scope]` にキーのある葉にだけ、試験ごとの一時ディレクトリ (io.fs.read・io.fs.write。TMPDIR に置き、env.vars には TMPDIR を足す)・`127.0.0.1:0` の listen・その試験のプロセスが listen 中か bind 済みのポートへの `127.0.0.1` の接続を自動で足します (R5)。範囲に足すのは実行ごとの一時ディレクトリの根で、試験ごとのディレクトリはその下に作り、次の試験の前に消します (VM は試験をまとめて 1 回下ろすので、範囲の表を試験ごとに変えられない)。自分の口かどうかはプロセスのソケットを見るので、VM で同じ `ksn test` の前の試験が閉じ忘れたソケットの口にもつながります。接続の自動の分は IP の字面 `127.0.0.1` だけで、`localhost` や `::1` は足しません。`process.spawn` の範囲は spawn・output が照合します (R3)。起動するプログラムを絶対パスにし (`/` を含む名前は current_dir か作業ディレクトリから、含まない名前は親の PATH から。字面を成分単位で畳み、symlink は辿らない)、範囲の絶対パスと完全一致なら PATH を見ない posix_spawn でその絶対パスを起動し、範囲の外は `PermissionDenied` です。範囲の名前 (`"git"`) はビルドの時 (VM では `ksn run`・`ksn test` の時) の PATH で絶対パスにし、ネイティブでは成果物に焼き込んで `.ksn-trust` の `spawn` に書きます (Q21)。そのためビルドした機械と実行する機械で道具の置き場が違えば拒まれ、ビルドの時の PATH に無い名前は範囲に入りません (閉じた側)。symlink を辿らないので、範囲の `/usr/bin/cc` は同じ先を指す `/usr/bin/gcc` を許しません。名前の解決は子に渡す PATH (`Command.env("PATH", …)`) ではなく親の PATH を見ます。強制する実行系は io.fs.* と同じで (`ksn kir --run`・`--native` は 101)、Windows のネイティブは `ksn build` が止めます。`ksn test` は process.spawn の範囲を自動では足しません。依存ごとの範囲 `[scope.<依存>]` は書式だけを受けて予約し、check が `note:` で知らせます (段 5 の後まで、範囲は依存を区別せずプログラム全体の和です)。根が自分の行を `[allow]` に書かないときは、根の上限は無く範囲も求めません (Q18)。

G14 (能力の実行時の強制。段 2 の直後の R6・R7・R8) は、Linux のネイティブの実行体だけが OS の層で範囲を強制します。`ksn build` (と `ksn test` のネイティブ) は、効果の和と `[scope]` から作った Landlock の規則と seccomp の拒否表を、実行体の `.preinit_array` で起動の前に自分へ掛けます (全権の印のパッケージ・extern の C・link のライブラリ・spawn した子も同じ絞りを受け、外せません)。範囲の外の open・connect・execve は EACCES・EPERM で、今の `Result` の `Err` に入ります。保証に数えるのは `ksn build --release` の実行体だけで、実行時の環境変数で外す口はありません。Landlock の ABI が 4 (TCP のポートを絞る。Linux 6.7 以降) に足りないカーネルでは、実行体は起動時に 101 で止まります (Debian 12・Ubuntu 22.04 などでは `ksn` 本体は動くが、`ksn build --release` の実行体は動かない。サンドボックスは弱めず、配布の対象を Linux 6.7 以降に絞る。2026-12-12 の利用者の決定)。UDP と UNIX ソケットの宛先・ファイルの属性の読みは絞りません (ABI 4 は TCP だけ)。`env.args`・`env.vars` が無いプログラムの argv と environ は OS の拒否ではなく起動時の実行時の消去です。`io.fs.write` の根は起動時に作り (作れなければ規則を置かず起動を続けます)、起動時に無い `io.fs.read` の根には規則を置かないので、後からできても読めません。子は親の絞りを継承します。子に要る道 (共有ライブラリ・データ) が範囲に無いと、子の起動の EACCES が標準エラーの案内 (`[scope]` の `process.spawn`・`io.fs.read` に足す) とともに返ります。Windows・macOS・VM・wasm は強制しません (VM は入口の照合だけ)。`KSN_CLANG_ARGS` に `-fsanitize*` を含むビルドは対象外です (LeakSanitizer が `/proc/<pid>/task` と ptrace を要り、強制の下では必ず落ちる。`--untrusted-toolchain` が要り信頼しない印が付く)。測定は `docs/plan/実装計画.d/g14-measure.md`、攻撃の見本は `docs/design/攻撃の見本.md` の 1.9 にあります。

lock の記録 (段 2b の L5) の `stdlib` は、使った部分でなく標準ライブラリ全体の hash です (標準ライブラリのどこかを変えると、依存のあるすべての lock が E9048 で `ksn lock --upgrade` を求めます)。`externs` の `enforce` は今はどれも `"process"` (段 2 の直後の強制はプロセス全体の表だけ)、`unsafe_blocks` の本体の hash は波括弧を数えて本体を切り出し、文字列の中の波括弧を区別しません (本体の変化は依存の `[trusted]` の面の hash でも止まります)。葉の表の版が lock と違うときに旧いソースを新しい表で数え直す比べ方 (L4) は無く、記録を取ったときのソースと今のソースが同じかどうかだけで精密化と依存の変化を分けます。

## S4 の検査器移行

S4（検査器を TAST（型付き AST）へ移し、KIR への下ろしを TAST から行う作業）は統合済みです（コミット `97178d39`）。`KSN_CHECKER` の既定は `s4`（新しい検査 TAST）。`KSN_CHECKER=old|new|shadow` は 1 リリースだけ受け付けますが、同じ検査器が走り非推奨の旨を出力します。旧い検査器は取り外されました。

## 手書きの `Drop` の実行の範囲

手書きの `impl core.ops.Drop`（仕様 4.4）の `drop` は、スコープの終わり（宣言の逆順。外側の `drop` のあとに欄を宣言順）・再代入で捨てる古い値・`core.mem.drop`・文の終わりの一時値で呼ばれます。`return` / `?` / `break` / `continue` と、`with` の本体の出口でも、抜けるスコープの分が呼ばれます。panic とプロセスの終了では呼ばれません。move 済みの値は呼びません（条件付きの move は実行時の印で判断します）。値を `spawn` のクロージャへ move すると、スレッドの中で破棄されます。

実行は KIR（`ksn run` / `ksn test` は VM、`ksn build` はネイティブ）が担います。木走査インタプリタは削除したので、KIR に下ろせない形のときは退避せず、理由つきの E9040 (`ksn run` は終了コード 1、`ksn test` は下ろせないテストだけ失敗) で止まります。型パラメータを持つ型の `Drop` は型引数ごとに単相化して呼びます。`Fn` / `FnMut` のクロージャへ `move` した値は、クロージャの束縛のスコープの終わりで破棄され、`core.mem.drop(c)` ならその場、クロージャを値で渡したら呼び出しの後に破棄されます（クロージャがそのスコープの外へ出る形は対象外）。呼ばれなかった `FnOnce` の環境も同じ所で破棄されます。KIR に下ろせない形が含まれるときは、理由を出して失敗します。

`Drop` を持つ型の欄を `let s = g.s` で取り出す形は E3002 で拒みます。デバッガ (`ksn debug` / `ksn dap`) も VM で走るので、手書きの `Drop` を持つパッケージをデバッグできます。

`drop` は `uses []` です (効果の表の版 2 から Atomic・ロックの操作は `state` を求めるので、`drop` からは書けません)。破棄の順を見る試験は、入口で 1 度だけ作った生のポインタ (`core.ptr.from_mut`) を値に持たせて運び、`unsafe` の中で書きます (`stage0/tests/data/user_drop/`)。`Clone` / `PartialEq` を導出した型の破棄を見る試験は消しました。生のポインタの欄で書くと、生のポインタの比較・手書きの `PartialEq.eq` の呼び出し・入れ子の集成体の複製のどれかが要り、KIR への下ろしがまだどれも扱えないためです。

## 既知の検査の穴

通ってはいけないコードは `stage0/tests/data/unsound/` に 1 ファイル 1 ケースで置き、まだ塞げないものは `stage0/tests/check_diag.rs` の `KNOWN_HOLES` に載せる慣習です。

## `core.ffi.trampoline` に渡せる閉包の形

踏み台に渡す閉包の効果 (`uses [] panics never`、E5005) は型で決めますが、閉包の型の同一性は効果を見ないため、書き換えうる値は fail-closed で拒みます。渡せるのは、`let` と代入でクロージャ式 (と `if` / `match` の枝のクロージャ式) だけを束ねた局所 `x` の `&mut x` で、`x` を直接の呼び出しと踏み台の実引数以外に使わないもの、または境界が `core.ops.FnMut<(A,), R, [], never>` の型パラメータの値です。ほかの関数に `&mut x` を貸す・別の変数から写す・欄に入れるなどの形は、効果が `[]`・`never` でも E5005 になります。

## 実行系ごとの対応

機能ごとの対応は [実行系の対応表](engine-matrix.md) にまとめました。要点: `ksn run` / `ksn test` の実行系は VM だけ (木走査インタプリタは削除した。VM に下ろせない形は退避せず、理由つきの E9040 で止まる。`--engine=tree` は廃止を告げて終了コード 2)、`ksn build` は LLVM で、下ろせない形はデバッグもリリースも E9040 で失敗します (インタプリタ同梱のバンドルへの退避はありません)。

根つきのファイルの操作 (`std.fs.Dir.open_file_beneath`、書きの Dir `std.fs.WriteDir` の `create_beneath`・`append_beneath`) は Unix だけで、Windows と wasm では `Err` (Unsupported・ENOSYS) を返します。

## 効果の決まらない呼び出し (E4035) と効果変数で総称にした型

効果の宣言と本体の完全一致 (E4025) は、効果の決まらない呼び出し (効果変数を持つアダプタを暗に呼ぶ `for`・型の決まらない式など) だけを除いて比べ、その呼び出しを E4035 にします。依存として読まれるパッケージでは誤りです。根のパッケージでは `ksn check` の警告です (`run`・`test`・`build` には出しません)。効果変数を持つ宣言は具体名の部分だけを比べ、変数の部分 (本体がその変数を流しているか) は比べません。トレイトの impl 行を impl の全メソッドの本体の和と比べることはまだしていません。

欄に `dyn` を持つ型を効果変数で総称にした形 (`type app.Router[E: uses, P: panics]`) は検査を通りますが、効果・panic の型パラメータを持つ型は KIR に下ろせません (`ksn run` も `ksn build --release` も E9040)。型の効果実引数は、型の注釈に書いた値からだけ当てはめます (推論した型からは当てはめないので、注釈の無い値のメソッドを `panics never` の関数から呼ぶと E4002 になります)。効果実引数を当てはめに使うのは仮引数と注釈つきの `let` の束縛をそのまま使う、書き換えられない値 (`let mut` でなく、型に `&mut` を含まない) だけで、`&mut app.Router<..>` の受け手・仮引数や `let mut` の値のメソッドの呼び出し、欄・戻り値・パターン・列挙子・配列・注釈の無い合流を経た値のメソッドの呼び出しや、そうした値を効果実引数を書いた仮引数・`let` へ入れる所は、効果の決まらない呼び出し (E4035。根では `ksn check` の警告) になります (値の効果を型の同一性で運ぶ形 (型の効果実引数を型の同一性・単一化に入れる案) で解く予定ですが、効果の 22 葉への移行 (EF4) には入れず、枝 stage2a-leaves-wip0 に残してあります)。型パラメータを持つ型と、メソッドに `E`・`P` という総称が既にある型は、`ksn fix` が欄の `dyn` を展開しません。

## 下ろせない形 (E9040)

ネイティブ実行ファイルへ下ろせない形を使った場合や、必要なコンパイラがない場合、`ksn build` (デバッグも `--release` も `--target` も) は `target/<kind>` を消し、理由つきの E9040 (終了コード 1) で止まります。インタプリタ同梱のバンドルへの退避はありません。旗 `--allow-bundle` と `ksn test` の `--native-required` は廃止しました (付けると `E9040: ... was removed` で終了コード 2)。ライブラリのパッケージ (`entry` なし) は実行ファイルを作らず、`native backend skipped: library package` を出して終了コード 0 で終わります。

下ろせない形は `ksn check` が先に指します。同じ意味で下ろせる書き方のある形は誤り E9041 (「この形は書き換える:」の後に書き換え先。fix で直せる行は `ksn fix` が直す)、それ以外は非致命の W9040 です。対象は根のパッケージの定義 (試験の本体はまだ含まない) だけで、依存と標準ライブラリは誤りにしません。理由は関数ごとに最初の 1 つだけを出し、総称の関数はパッケージの中で使われたインスタンスだけを確かめます (使われていないものは `note:` の行で数を知らせる)。LSP は出しません。`ksn check --allow-unlowerable` で E9041 を W9040 に下げられます (`ksn build --release` の E9040 は変わりません)。

`ksn test --both` は、LLVM に下ろせないテストだけを `FAILED: E9040: cannot make a native executable for this test: <理由>` で失敗にします (VM の結果とは比べません)。今も E9040 になる主な形は次のとおりです。

- 局所の `std.sync.Mutex` を `m.lock()` の受け手以外に使う形 (スレッドへ `&m` を渡す・`Arc<Mutex<T>>`・返す・構造体へ入れる)。局所の `Mutex` はフレームの中に置くので、番地がフレームの寿命を超える形は下ろしません (`static` の `Mutex` は下ります)。
- 128 ビット整数の `checked_neg`・`checked_abs`・`checked_shl`・`checked_shr`、宛先が 128 ビットの `try_from_*` (`Result<u128, _>`)、128 ビットの `parse`、`Vec` の要素や構造体の欄に入れた `Option<i128>` の入れ子の深い `Display` / `Debug`。128 ビットの `Option` / `Result` のペイロード (`checked_add`・`successor`・`try_from_u128` など) は 16 バイトの包み集成体を通して下ります。
- wasm32 専用の関数 (`tools/wasm/await*` の await 系) を使うパッケージを、ホスト向けに `ksn build` する形。
- 連鎖した `std.io.stdout().flush()` (E9040 の案内の見本として意図して残してあります)。
- `extern` のシンボルの重複 (`abs` など)・clang が無い環境・C のライブラリが無い環境のリンクの失敗 (形の問題ではありません)。

Windows の VM の `std.process` は、実行時に `io::Error` (`Unsupported`) を返します (診断にはしていません。Windows のホスト開発は対象外です)。

## ネイティブの呼び出し深さの検査

ネイティブは呼び出しの深さと残りのスタックを検査し、上限で `stack overflow` (102) で止まります。信頼のビルド (`ksn build --release` で、wasm でなく `--untrusted-toolchain` を付けないもの) は、この検査を全関数に残します (例外は、基本メソッドどうしで輪に入らないことを呼び出しの図で確かめた Vec/String の基本メソッドで、これは展開されて呼び出し側の検査に含まれます)。debug・wasm・`--untrusted-toolchain` は、推定した純粋域 (呼び出しの輪の外にあり、間接呼び出しも関数のアドレス取りもなく、鎖の高さと枠が見積もれる関数の群) では検査を入口の 1 回にまとめた速い複製を使いますが、その見積もりは検算器が確かめていないので、根拠を検算できるようになる (段 5) まで信頼のビルドでは使いません。そのため、純粋域に入る小さな関数を深く・頻繁に呼ぶコードは、release の方が少し遅くなることがあります。

## 外の道具 (`--untrusted-toolchain`)

ネイティブ生成の道具を差し替える環境変数 (`KSN_CLANG`・`KSN_CLANG_ARGS`・`KSN_CODEGEN`・`KSN_LINKER`・`KSN_SYSROOT`・`KSN_WASM_LD`・`KSN_THREAD_MAIN`) は、旗 `--untrusted-toolchain` を付けた `ksn build`・`ksn kir --native/--llvm`・`ksn test --both` だけが読みます。旗なしで設定されていれば E9044 で止まります (機械の移行はありません。旗を足すか変数を外してください)。旗なしの `ksn build --release` は組み込みの LLVM・lld・実行時のビットコードだけを使うので、それらを持たない ksn (`--no-default-features` のビルド) ではリリースを作れず E9040 になります。macOS 向け (KSN_SYSROOT が要る) と aarch64 のクロスビルドで sysroot を上書きするときは常に旗が要ります。標準ライブラリの場所 `KSN_STDLIB` も、中身が ksn に埋め込んだ標準ライブラリと違えば同じ扱いで、旗なしなら E9044 になります (同じ中身を指すだけなら止まりません)。wasm32 は外の `wasm-ld` を使いますが、成果物は信頼しない扱いなので旗なしでも作れます。

ビルドの再現: 同じ機械・同じ ksn では、パッケージの置き場を変えても `ksn build --release` の実行ファイルは一致し、ソースの置き場を変えて作った ksn も一致することを確かめています (docs/design/攻撃の見本.md の 2.4)。`target/<kind>/.build-key` は置き場の絶対パスを意図して含むので一致しません。別の機械・別の CARGO_HOME (ksn の中に Rust の依存のパスが入ります)・`--target` のクロス・static のアーカイブを持つパッケージ・debug のバンドルは比べていません。

## 配列の写し

配列 `[T; N]` は Copy の値で、`let`・代入・`capture [move x]`・`for v in x`・`*r`・構造体の欄への出し入れは写しになります (3 実行系で同じ)。残る制限:

- 局所の配列の配列の丸ごとの写し (`let bb = aa`、`aa: [[u64; 2]; 2]`) は KIR に下ろせません。`ksn run` も `ksn build --release` も E9040 で失敗します (書き換えない使い方でも同じ)。
- タプル・Option・引数・戻り値・`Vec.push`・`clone` に入る配列は KIR に下ろせず、同じく E9040 になります。配列の中の構造体の欄の配列の読み書き (`os[i].inner.arr[j] = v`) と、参照の先・添字の要素の配列の欄を受け手にするメソッド (`self.arr.sort()`、`ss[i].arr.reverse()`) は下ろせます。ただし結果が写しを指しうるメソッド (`first()` など) と、要素が型つきにできない配列 (配列の配列など) の欄は E9040 です (受け手の欄を枠の領域へ写して呼び、`&mut` なら終わりに書き戻すので、呼び出しの途中の panic では書き戻しません)。
- ループの中で `capture [move x]` のクロージャを作ると、写しの領域が回数だけ増えます (関数を抜けるまで返りません)。

## spawn の失敗

スレッドを作れずに `std.thread.spawn` が失敗したとき、ネイティブと VM は `spawn failed: ...` の panic でプログラムを止めます (終了コード 101)。`spawn` は `JoinHandle` をそのまま返し、`Err(SpawnError)` を返す形はありません (どの実行系も同じ)。

## panic と入口の Err の文言の上限

`panic: ...` と入口の `Error: ...` の行は、1 回の実行で 1 件だけ書きます。文言の制御文字・DEL・C1・bidi・ゼロ幅の文字と不正な UTF-8 は 1 バイトごとに `\xNN` にし、そのうえで 256 バイトを超える分は文字の境目で切って ` ...[truncated]` を付けます (VM・ネイティブで同じ)。長い値の `core.check.eq` や、長い Err の Debug 表示は後ろが見えません。実行時の deadlock の文言 (約 330 バイト) も切れて、後ろの直し方の案内が見えなくなります。ほかのスレッドが続けて panic すると、2 件目以降は `panic: (a further panic or error message was suppressed)` の 1 行になります (ネイティブでは先に書いたスレッドが終了させるので、この行が出ないこともあります)。`ksn test` は試験 1 本ごとに同じ規則を掛けます。`ksn debug` (DAP) には掛けません。

## 初期化式の純粋さ (E4026)

`const` / `static` の初期化式から状態を持つ `static` (Atomic・Mutex・RwLock を含む型) に届く形は、評価しない枝の中でも拒みます (保守側の検査)。状態を持つ `static` の番地を値として置くだけの形は、初期化式の根から配列・タプル・構造体の構築だけを通る位置 (`static t.R: &core.sync.AtomicU64 = &t.C`) なら通りますが、`Some(&t.C)` のような列挙子の構築や、`&t.C` を返す関数を通すと拒まれます。依存パッケージの本体の中のメソッド呼び出しは、同じ名前のメソッドすべてを候補にするので、依存パッケージに状態を読む同じ名前のメソッドがあると拒まれることがあります。

効果の表の版 2 (段 2a) から、Atomic・ロックの操作は `state` を求めます。`const fn` と初期化式から呼ぶ関数は `uses []` でなければならないので、状態を読む関数を通す形は先に E2038 で止まり、E4026 はほとんど出ません。E4026 が出るのは、初期化式の中で状態を持つ `static` を直接読む形 (`const t.K: u64 = t.HITS.load(..)`) などに限られます。

## 捨てる時点の残り (意味の基準 D1〜D4)

- `Option<MutexGuard<T>>`・`Result<MutexGuard<T>, E>` を返す呼び出しと、ガードを値で関数に渡す形は VM・ネイティブで下ります (ガードを構造体 `std.sync.MutexGuard<T>` にして、手書きの `Drop` と同じ追跡で 1 度だけ解錠します。`T` は 64 ビット以下のスカラーか構造体)。ガードを `move` で取り込むクロージャ、`RwLock` のガードを値で持つ形、局所の `Mutex` を返す関数のガードは KIR に下ろせず E9040 です。ガードを代入 (`h = g`) で外側の束縛へ移すと、元の束縛のスコープの終わりまでロックを保ちます。
- 手書きの `Drop` の値を取り込んだクロージャを値で受けた呼び先が、そのクロージャをさらに渡す・取り込む・返す形と、`FnOnce` のクロージャを必ず呼ぶとは限らない呼び先へ渡す形は、理由を出して断ります。
- `let (a, _) = t.two()` の束縛しない部分は、文の終わりではなく分解の時点で捨てます。
- `ksn fmt` は、型を見ずに 1 行の match の腕の `_名前` を `_` に書き換えます (E2056 の直しと同じ向きで、値は動かず元の持ち主と一緒に捨てられます)。標準ライブラリのチャネルの端・`Vec`・`String` そのものは E2056 の対象外です。

## `ksn fmt` が見送る書き換え (W0020)

`ksn fmt` の書き換え (1 文のブロックの腕を 1 行にするなど) の結果が 100 文字を超え、`let` への括り出しや引数 1 つ 1 行の畳みでも縮められないとき (閉包の頭の行など) は、書き換えを見送ります。その形は受理され、`ksn check` は非致命の W0020 を出します。件数は `tests/fold_floor.json` で増えないようにしています。見送りを誤りにするのは、fmt がその見送りの分岐を畳めるようになって理由の件数が 0 になったときです (今の理由は 1 つで、まだ誤りにしていません)。

## 実行時の残り (意味の基準 U1・P1・P2・T3)

- VM のスレッドの表は 1024 項目です。join した項目は、表の末尾から続く分だけ使い回すので、join していないスレッド (またはその後ろに作って join していないスレッド) が 1024 本あると `thread table full` の panic になります。ネイティブに上限はありません。
- 起動時に閉じていた標準の記述子 (fd 0〜2) への読み書きは、VM・ネイティブとも EBADF の Err です (木走査インタプリタの削除で、/dev/null へ書いて Ok を返す差は無くなりました)。
- `std.rand.Rng.from_entropy` は OS の乱数源が読めないと 101 で止まるので `panics may` です (段 1b の RN。前は `panics never` でした)。`panics never` の関数から呼んでいた所は E4002 になるので、`ksn fix --weaken` で呼び出し元を `panics may` に広げるか、`std.rand.fill_secure` の `Err` を扱って種を作ります。

## 配列の static

- 配列の `static` を値で読む `let a = t.A` は写しで、`a` を書き換えても `t.A` は変わりません (V1)。3 実行系で同じです。配列への参照 (`&[T; N]`) の `static`、配列を要素に持つタプルの `static`、配列の配列の `static`、`t.A[i]`・`for x in t.A` の形は、理由を出して下ろしません (`let r = &t.A` を通せば下ろせます)。

## 初期化式の評価と `size_of`

`const` / `static` の初期化式は、検査の後・下ろしの前に、KIR の参照実行器 kir_exec で評価します (`const_eval.rs`)。初期化式を KIR の関数 `ksn.const.<名前>` に下ろして評価し、手数 (KIR の命令。上限 1,000 万) と確保量 (累計 64 MiB) の上限を超えたもの・panic・循環・extern・利用者の `unsafe`・`std.process` に届くものは E4024 です。`core.mem.size_of` も KIR の配置 (ネイティブと同じ) で評価するので、検査のときの値と実行時の値は一致します。手数は式でなく KIR の命令で数えます。

スカラー (整数・浮動小数・bool・char) の `const` の値は命令の定数になり、`CONST_FN` (`ksn.const.*`) の名前による免除はありません (段 3 の照合 E9066 は、評価を kir_exec に置き換えたときに消えました)。`STATIC_FN` (`ksn.static.*`) の名前による免除も撤廃しました (効果の免除は w/s5c、panic の免除は w/s5d)。`static` の初期化式を評価した値 (スカラー、および構造体・タプル・配列のスカラーの葉の木) は、`ksn.static.*` の本体の式を下ろさず定数として組むので、panic しうる呼び先・添字は KIR に残りません。畳めない値 (葉にポインタ・参照・`&str`・Option・Result・列挙型・配列の中の配列を含むもの) は本体の式を下ろし、panic しうる部分が残る形だけが検算器に止められて使う側ごと E9040 になります (E9072 にはなりません)。KIR に下ろせない初期化式 (`static` の `Mutex.new` など) と kir_exec が扱えない形は評価せず、数えて証明書の前提 `const_unchecked` に載せます 。集成体の `const` は評価して panic だけを見て、値は使う所で式を下ろします。

## 型つきの Ptr の検算 (G1) の範囲

- 検算器は、全権の印の無いパッケージの関数の番地の読み書き (`mem.load`・`mem.store`・`ptr.add`・参照との変換) を、KIR の区域の表で型と範囲まで確かめ直します。確かめるのは空間の安全 (型と範囲) だけで、借用の時間の安全 (寿命・解放後の使用) とデータ競合は前段 (検査器と `kir_borrowck`) の判定のままです。
- 前提は証明書に名前で載ります: `alloc.raw.Buf` と、その上の総称の標準ライブラリの関数の長さの不変条件 (見出しの長さ ≤ 容量 ≤ 確保した要素の数)。型なしの Ptr の命令は、標準ライブラリのインスタンス・下ろしの補助と、全権の印のパッケージの関数の中にしか置けず、これらは検算の外です。
- 利用者の関数に型なしの Ptr の命令が残ると E9073 (処理系の不具合) で止まり、回避はありません (報告してください)。VM (`ksn run` / `ksn test`) は検算器を通らないので動きます。
- 依存の関数の全権の扱いは、依存だけを下ろした関数の hash の一覧との照合 (K15) で決めます。総称のインスタンスは hash で照らせないので前提 `user_generic_instance_origin` に本数が載り、一覧に無い関数は `trust = none` の user に格下げされます (誤りにはなりません)。測った試料 (`examples/kvapp`・`examples/ui_demo` など) では食い違いは 0 件でした。
- KIR の文面の版 (`kir 2`) が変わったので、`kasane.lock` の `api.kir` の hash を持つ依存は、取り込んだ後の最初の `ksn check` で E9071 などを出すことがあります (`ksn lock --upgrade` で作り直し、承認が要るものは `ksn lock --accept`。`scripts/accept_locks.sh` に台本があります)。

## 入口の `heap M`

`heap M` が数えるのは `alloc.raw.Buf` の確保 (`with_capacity`・`grow`・`std.alloc.System` の `alloc` / `realloc`) の生きている要求バイトだけで、`Vec`・`String`・チャネル・クロージャなど組み込みの下ろしが行う確保は数えません。数えるのはプロセス全体 (スレッドを跨ぐ) で、入口ごと・スレッドごとにはしません。

## デバッガ (`ksn debug` / `ksn dap`) の範囲

VM の上で動きます。式の評価ではメソッド呼び出し (値渡しの `self`・構造体の引数を含む。`&mut self` は写しの上で走り、元の値は変わりません)・`Vec<スカラー>` と `HashMap` の中身 (`{k: v}`、最大 64 個) が使えます。残る制限: 端末版は止まっているワーカー以外のスタックを読めません (DAP は読めます)。式の中の関数呼び出しは他のワーカーのフレームでは使えません。`std.thread.spawn` は協調実行 (join まで走る) なのでスレッドは増えません。

## 資源の漏れなし (G11) の範囲

- std の OS の取っ手 (File・Dir・WriteDir・TcpStream・TcpListener・UdpSocket・TlsStream・TlsAcceptor・Child・Command・JoinHandle) は、検査器がすべての経路で消費する関数 (`close`・`wait` など) にちょうど 1 回渡ることを求めます。記述子が漏れないことは、記述子を持つ取っ手 (File・Dir・WriteDir・TcpStream・TcpListener・UdpSocket・TlsStream の接続・Child・Command) について、Linux の VM とネイティブで記述子の上限を 40 にした繰り返しの試験で確かめています。JoinHandle (スレッド) と、TlsAcceptor・TlsStream が持つ OpenSSL の記憶は記述子に出ないので試験が無く、標準ライブラリの公理 (消費する関数が解放すること) にだけ依ります。Windows では確かめていません。
- panic・102・`std.process.exit`・abort で終わる経路では、close も子の wait も走りません。記述子は OS がプロセスの終わりに回収しますが、待たれない子・TLS の close_notify・fsync は残りません。止まらない経路で持ち続ける取っ手、Stdin・Stdout・Stderr、全権の印のパッケージと extern が返す取っ手も対象の外です。
- VM の `std.thread` は 1 本の OS スレッドの上の協調で動き、`accept`・`read` などの待つ入出力の中では他のスレッドへ切り替わりません。同じプロセスのスレッドを相手に待つ入出力 (片方のスレッドで `accept`、もう片方で `connect` など) は止まったままになります。`ksn build` のネイティブでは動きます。

## std.display (窓・GPU・文字)

- 実体は Linux x86_64 だけです。ほかの OS では窓・GPU・文字の関数が失敗 (`Unavailable`・0) を返します (PNG の書き出しはどこでも動きます)。wasm では使えません。
- 外部ライブラリ (libSDL3.so.0・libwgpu_native.so・libfreetype.so.6・libharfbuzz.so.0) は初めて要るときに系の名前で dlopen します。LD_LIBRARY_PATH か系の探し先に置いてください。無ければ作る関数が `Err(Unavailable)` か 0 を返し、panic しません。wgpu-native は `ui/tools/fetch_wgpu.sh` がピンした版と SHA-256 で `~/ksn-deps` の下に取ってきます。
- GPU の装置は同時に 1 つだけです (使っている間の 2 つ目の `Gpu.create` は `Err`)。
- 効果 (効果の表の版 2) は、窓・GPU・事象が `io.display`、クリップボードが `io.clipboard.read` / `io.clipboard.write`、ファイルを書く `png_write` が `uses [io.fs.write]`、フォントを開く `shape_text`・`raster_glyph`・`line_height` が `uses [alloc, io.fs.read]` です。
- 入口は 1 本の mutex で直列化しているので、複数のスレッドから呼べますが同時には進みません。
- 窓・事象・IME・クリップボード (SDL3) の道は、開発の環境に SDL3 が無いので実機で試していません。文字の道は金色画像の Noto Sans CJK の代わりの字形で、VM とネイティブが同じ PNG を書くことだけを確かめています。グリフの覆い・位置と四角のつなぎ目の直しの後、`ui/golden/linux-llvmpipe/text.png` は作り直していません (直す前の誤った絵のままです)。作り直すと、グリフのほかに背景も変わります。この場面は `draw_glyphs` だけを呼ぶので、直す前は背景が一度も塗られず透明な黒 (0, 0, 0, 0) でしたが、今は `begin` の色 (灰色 0.1) で塗られます。Noto Sans CJK のある環境で `GOLDEN_UPDATE=1 ui/tools/run_golden.sh` を回して作り直す必要があります。

## 区別型・範囲型・契約

- 区別型・範囲型の基の型は整数 12 型だけです (浮動小数・`bool`・`char`・構造体は不可)。1 欄の構造体の包みを区別型に直す `ksn fix` はありません。FFI (`extern`)・`bindgen` は区別型・範囲型を使いません。`Debug` の出力は `NodeId { value: 3 }` です。区別型を `HashMap` のキーにする形が KIR に下りるかは確かめていません (派生 `Hash` の構造体は下りますが、区別型の `hash` の下ろしは別の経路です)。下ろせなければ `ksn run` は E9040 で止まります (`ksn check` は W9040)。
- 範囲型の `T.new(..)` は整数リテラルだけを受けます (const 名・式は `try_from_<基>` を通します)。範囲型を使う証明は、`panics never` の関数での `x.get() + k` / `k + x.get()` / `x.get() - k` (区間から溢れない)・下端が 1 以上の範囲型 (`core.num.NonZeroU8` `NonZeroU16` `NonZeroU32` `NonZeroU64` `NonZeroUsize` と、自分で書く `type app.Parts = u32 range 1..=64 pub`) の `n.get()` を直接書いた `/` `%` の除数・上端が N 未満の範囲型の `i.get()` による固定長配列 `[T; N]` の `a[i.get()]` (E4003 の例外) だけです。NonZero は符号なしだけで (符号つきと `u128` はありません)、`let x = n.get()` を経由すると通らず、`Vec`・スライスの添字 (IxVec) は `panics never` で書けません。範囲型の値を `unsafe`・FFI で作る形は検算器の確かめの外です。それ以外の範囲型の値の算術の証明は基の型の全範囲で行います。入れ子の範囲のパターン (`Some(0..=5)`) の網羅と `u128` の `match` の網羅は数えません (`_` が要ります)。`u128` 基の範囲型の上端は `i128::MAX` までです。
- 契約 `pre` / `post` は公開で総称でない関数だけです。`result.len()`・128 ビットの引数・`&mut` / 所有の引数の `len()` は書けません。静的な証明は限られた形だけです: `panics never` の関数から `pre` を持つ関数を呼べるのは、呼ぶ直前に支配する条件か自分の `pre` から、局所の名前・リテラルの比較と、入口のままの共有の `&[T]` の引数の `v.len()` の項として言えるときだけです (`&Vec`・`&mut`・`&str`・書き換えた後の値・メソッド呼び出し・関数値は示せず E4043)。`post` は全出口で引数 ± 整数が返るときだけ示せます (E4044)。`panics never` の呼び先の `pre` の確かめは KIR の下ろしだけです。
- `ksn lock` の契約・範囲型の変化の門 (E9060・E9062) は署名の文字列の比べで、KIR の `contract` の表との突き合わせはありません。

## 包んだ関数値 (`alloc.closure.pack`)

- 環境を持つクロージャを型を消した関数値として持ち運ぶには `alloc.closure.pack(f)?` で包みます (E4040)。包んだ値は所有の `alloc.closure.Closure` で、Copy でも Clone でもありません (複製は `alloc.closure.try_clone`)。取り込める型はスカラー・`&str`・`move` した `Vec` / `String` (要素が所有物でないもの) です。ほかは下ろせない理由を出して E9040 で止まります。`ksn fix` の E4040 の直しは、戻り値の位置など限られた形だけです (呼び出し側は人が直します)。型を消した関数値を組にするのは `pack` を使うプログラムだけです。
- 参照を要素に持つ配列 (`[&T; N]`・`[&mut x]`) は E3060 で拒みます。参照を取り込む閉包を総称の型引数 `T` に通して呼び出しの外へ出す形も E3060 です。

## `Secret` と `HashMap.with_seed`

- `std.secret.Secret<T>` は `Debug`・`Display`・`Clone` を持たず、`expose` は `&T` を返す形です (閉包形は KIR の単相化が対応するまで入れていません)。Drop での 0 消しと定数時間比較の保証はありません。
- `alloc.collections.HashMap.with_seed(allocator, seed)` の種はハッシュ値だけを変えます (反復順は挿入順のまま)。既定の `new` は種 0 で、固定の種のままです。外部の入力を鍵にするときは `with_seed` を使ってください。

## 能力の実行時の強制 (G14) の socket

- 範囲つきの `io.net.connect` / `io.net.listen` だけを網の葉に持つ実行体は、AF_UNIX の socket (`io.display` が無いとき) と、範囲がすべて IP・CIDR のときの TCP 以外の AF_INET・AF_INET6 の socket (UDP など) を seccomp で拒みます。宛先は見ません (sockaddr は seccomp から見えません)。範囲に名前を書くと UDP (DNS) は通ります。`io.display` があるとパス名の UNIX は拒めません。
- `io.net.connect` / `io.net.listen` の範囲には `unix:/絶対パス` の項目も書けます (UNIX ソケット。`std.net.connect("unix:/run/app.sock")`・`listen("unix:…")`)。字面の完全一致で、相対・`..`・末尾の `/`・抽象ソケットは `InvalidInput`、範囲の外は `PermissionDenied` です。OS の層は宛先のパスを絞れない (Landlock ABI 4 と seccomp は見られない) ので、範囲に `unix:` を書いた実行体は AF_UNIX の socket を拒みません。接続は `TcpStream`・`TcpListener` で返り、`local_port`・`peer_addr` は `Err` です。`ksn kir --run`・wasm・Windows は未対応です。UDP の宛先は入口の照合だけで、OS の層では絞れません。
- `io.display` だけで網の葉が無い実行体は AF_INET・AF_INET6 の socket を拒むので、TCP 経由の X11 (`DISPLAY=host:0`) は使えません (`io.net.connect` を足してください)。Wayland・ローカル X11 の UNIX ソケットは通ります。

## 再現可能ビルド (G10)

- sysroot の識別子は、リンクが読む crt・libgcc・libc の中身の hash です。musl の静的リンクは未で、同じ sysroot の hash のときに限り再現します。`ksn verify-bin --rebuild` は、証明書の ksn の識別子と sysroot の hash が今のものと同じときだけ一致を確かめ、違えば止まります。`kasane.toml` の path 依存がパッケージの外にあると写せず失敗します。`ksn build --verify-reproducible`・`ksn audit`・出どころの記録の署名は未です。ksn 自身の再現は、手動起動の CI の `repro` ジョブと `tests/repro_check.py ksn` (作業ツリーの絶対パス・TZ・LANG・USER・SOURCE_DATE_EPOCH・cargo の並列数を変えて 2 回作って比べる) で確かめています。同じ機械・同じ道具 (rustc・clang・LLVM 20・lld・crt と libc) のときに限り、別の機械・コンテナ・多様な二重コンパイルは未です。

## 書き方の全面禁止 (B4)

- Option / Result のコンビネータ (E2076)・`core.iter` のアダプタ (E2077)・`let _名前 = e` (E2078) は利用者のコードで禁止です。標準ライブラリの定義は下ろしの試験のために残してあります。`ksn fix` は E2077 を直しません。

## `Wrapping<T>`・`Saturating<T>` の範囲 (決定 29)

- 素の整数に巻き戻し・打ち止めのメソッド (`wrapping_*`・`saturating_*`) は無く、`core.num.Wrapping<T>`・`core.num.Saturating<T>` に包んで書きます (E2093。`ksn fix` が書き換えます)。
- `Wrapping<T>` に `/ %` と `!` はありません (E2092)。`/ %` は `.get()` で値に戻して `checked_div` / `checked_rem` を使います。`!` は保留です。`Saturating<T>` は `+ - *` と比較だけで、ビット演算・シフト・単項 `-` もありません。
- `u32` から `u64` などへの直の変換はありません。幅を変えるときは `.get()` で値に戻して `u64.from_u32(x)` を通します。
- 包んだ型どうしの混ぜ書き (`Wrapping<u32>` と素の `u32`) は E2091 で、型を合わせて `core.num.Wrapping.new(..)` で包みます。
- 素の整数の `<<` `>>` はなく、`Wrapping<T>` の値にだけ書けます。複合代入のシフト `<<=` `>>=` は E0044 です。
