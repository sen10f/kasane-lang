# w/lock: lock の更新の段 (規則の行・lock の作り直し・受け入れの台本)

CHANGELOG・設計書は未更新 (取り込み側が写す)。枝 w/lock は dev (f5616ab4) から。

## 1. 足した規則の行

- spec/rules/kverify.toml: K14 (型つきの Ptr の検算。`ptrcheck.rs` の `pub fn check`、E9073)。文面は w-s5ptr.md の「その 11」までに溜まった案 (Fixed・Rec の欄・列挙型のペイロード・容量の内の書き込み・128 ビットの狭い読み) を 1 行にまとめた。K15 (信頼の表と user の関数の帰属。`trust.rs` の `pub fn check`、E9067) は w-s5trust.md の「何をなぜ」から。
- spec/guarantees.toml: G1 の `strength.stage5` から「型つきの Ptr を入れない場合は前段のまま」を外した (DENY_UNTYPED_IN_USER = true と一致)。G1 の reason も、検算器が入ったことに合わせて直した。tests の欄は変えていない (実在の確認は check_all の guarantees で通る)。
- spec/tools/check_all.py: 「kverify の部品に規則の行がある」の例外から `trust`・`ptrcheck` を外し、古くなった注釈 2 行も消した。
- 確かめ: `python3 spec/tools/check_all.py` は ALL CHECKS PASSED。`cargo check --release --no-default-features --bins` は 0 errors。

## 2. lock の作り直し

- 対象 80 個 (`git ls-files '*kasane.lock'`)。`ksn lock --upgrade` で 79 個が書き直され (80 個目 `stage0/tests/data/unsound/name_ksn` は E9004 の予約名の試験の入力で、lock を作れない仕様どおり)、そのままでは path 依存の hash の食い違い (E9022) が残った 18 個は `ksn update` をかけて解いた。
- `ksn lock --accept` は走らせていない。

## 3. 受け入れが要る一覧 (`ksn check`。台本 scripts/accept_locks.sh の対象 17 個)

| パッケージ | 符号 | 差分の要約 |
|---|---|---|
| ui/kasane・ui/kasane/scroll・ui/kasane/widgets・examples/tutorial_ui・examples/ui_demo・stage0/tests/data/ui_parity/drv_event | E9061 | `ui_event` の公開型 `ui.event.Event` の署名の変更 (dev のソースの変更。この段の変更ではない) |
| selfhost/{borrow,driver,effects,fmt,lower,resolve,types} (7 個) | E9061 ×2 | `parse.Outcome` の `Syntax(usize,usize,u32,u32)` → 名前つきの欄、`parse.err.Error` の署名の変更 (dev のソースの変更) |
| examples/kvapp | E9071 ×3 | `kvlib.lookup.count`・`kvlib.lookup.find`・`kvlib.parse.split_line` の公開関数の本体の KIR の hash (型つきの Ptr による) |
| ui/kasane/event | E9071 ×3 | `ui_layout` の `Tree.child_at` ほかの公開関数の KIR の hash |
| stage0/tests/data/ui_parity/drv_layout | E9071 ×7 | `ui_layout` の公開関数 (`Tree.child_at` ほか) の KIR の hash |
| stage0/tests/data/ui_parity/drv_tree | E9071 ×5 | `ui_tree` の公開関数 (`Tree.child_count` ほか) の KIR の hash |

- 理由: E9071 は dev の型つきの Ptr・バンドル廃止で公開関数の KIR の文面が変わったこと、E9061 は dev のソースの変更で公開の署名が変わったこと。幅の拡大 (E9060・E9062・E9063) を出す通常のパッケージは無い。
- `ksn build --release` は、E9071 だけのパッケージ (kvapp・drv_layout・drv_tree・ui/kasane/event) は通る (build は E9071 で止まらない)。E9061 のパッケージは build も止まる。
- 受け入れの後に依存する側の lock の hash がまた食い違う (E9022) ことがあるので、台本は 2 周し、E9022 のときは `ksn update` をかけてから差分を見る。

## 4. 受け入れで解けないもの (lock と無関係。残ってよい)

- 試験の入力 (わざと誤りを持つ): `unsound/fn_cast_dep/app` (E4025・E4032・E5001。dep のソースの誤りで、`lock --diff` には unsafe の新規の差分も出る)・`unsound/self_unsafe/app` (E9048。dep が E4034 で lock を作れない)・`unsound/self_native/app` (E9024)・`unsound/name_ksn` (E9004)。`tools/wasm/await*` は W9040/E9040 (wasm32 専用の関数をネイティブへ下ろせない)。
- `examples/ffi/shapes`・`examples/tutorial_bindgen` の `ksn build --release` は E9040 (`-lshapes` など C の部品の無い環境のリンクの失敗)。lock とは別。

## 5. fast の結果

`python3 tests/par_test.py --tier fast --profile dev-fast --jobs 4`: 1614 passed / 1 failed / 1 ignored (193 バイナリ、375 秒)。失敗は `ui_parity` だけ (tests/ui_parity.rs:102、ドライバー `drv_event` などの `ksn run` が lock の E9061 で止まる)。受け入れで解ける。

fast から外れる 15 バイナリ (cache_incremental・packages など) は走らせていない。lock 由来で受け入れが要るもの: `cache_incremental`・`packages` の E9048/E9061 系 (受け入れ前の lock を読むもの)。受け入れ後に tier full または個別で確かめる。
