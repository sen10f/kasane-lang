写し済み (w/docs6)

# w/s4f9: 段 4 F9 のうち Secret と HashMap の種 (実装のみ。試験は未実行)

## 何をなぜ

- `std.secret.Secret<T>` (`spec/stdlib/std/secret.ksnh` + 同 `.ksn`): `Debug`・`Display`・`Clone` を実装しない包み。欄 `value` は非公開。`Secret.new(v)` と `.expose() -> &T` だけ。整形の口 (`alloc.fmt.debug`・`push_display`) に渡すと E2030、欄の直読みは E1122。秘密の値を出力・ログへ出せなくするため (G6 の台帳の「情報の流れ」の代わりの置き物、信頼の変換 2.4・決定 21)。
- `alloc.collections.HashMap.with_seed(allocator, seed: u64)` (`collections.ksn`/`.ksnh`/`.sig`): HashMap に欄 `seed: u64` を足し、`hash_key`・`hash_str` が FNV の初期値に `seed` を XOR する。`HashMap.new` (組み込みで `new_empty` へ回る) は `seed: 0` なので初期値が従来と同じ = 既定のハッシュ・挙動は変わらない (決定 20 の「既定は固定の種のまま」)。
- `stage0/src/kir_lower_agg.rs`: `is_kasane_std_generic` に `std.secret.Secret` を 1 行足す (総称の std 型を集成体に下ろすため)。
- 試験 `stage0/tests/secret_seed.rs` (未実行)。

## 決めたこと

1. `expose` は設計の閉包形 `expose(|s| ..)` を試したが書けず、`&T` を貸す形 (`expose(self: &Secret<T>) -> &T`) を残した。閉包形 `expose[T, R, F: core.ops.FnOnce<(&T,), R, E, P>, E: uses, P: panics](self: &Secret<T>, f: F) -> R uses [E] panics P` (本体 `f(&self.value)`、閉包は `fn(v: &u32) -> u32 capture [] { .. }`。`|v|` の形は E0050) は、型検査・借用検査 (`ksn check`) は通るが、KIR への下ろしで「`t.Secret.expose<u32,u32,fn(&u32) -> u32>` の単相化に失敗: 引数の型 Closure は段階 1 の対象外」(W9040) になり、VM もネイティブも使えず木走査へ退避する (`--release` は E9040)。値渡しの閉包 (`FnOnce<(T,), ..>`) でも同じで、原因は参照ではなく「利用者・stdlib の総称関数に閉包の型を総称の実引数で渡す単相化」が KIR に無いこと (`Option.map` などは .sig の組み込みで別扱い)。直すのは `kir_lower_mono` 側 (禁止外だが範囲が広い)。代案: 閉包の単相化が KIR に入った段で `expose` を閉包形に置き換える (名前は同じ `expose` で 2 通りにならないよう、置き換え時に `&T` 版を取り除く)。それまで `&T` 版は、参照が二級の値 (欄・容れ物・チャネルに入れると E3060) なので、外へ持ち出せる範囲は局所の束縛と戻り値までに限られる。
2. Drop での 0 消しはしない (`T` が総称でバイト列を持たない)。`ct_eq` の intrinsic 化も未着手。ksnh の冒頭に `shortcut:` として書いた。台帳 (G6 / 情報の流れ) には「Drop の 0 消しと定数時間比較の最適化耐性は最善の努力ですらない (未実装)」と書くこと。
3. `with_seed` は種を引数で受け、`uses []` (信頼の変換 2.5 の 4 の `uses [rand]` ではない)。乱数の取得は呼び出し側 (`std.rand` を使う側が uses [rand] を負う)。ハッシュ関数を種の入力でも決定的に保つため。
4. **反復順は種で変わらない。** HashMap の反復は挿入順の cells の並びで、種が変えるのはハッシュ値 (索引の位置・衝突) だけ。依頼の「反復順が種で決まる」は成り立たないので、試験は「種が違っても挿入順の反復・検索が同じ」を確かめる。種の効果 (HashDoS の衝突の狙い撃ちの難しさ) は API から直接は観測できない (`hash_at` は非公開)。
5. `std.tls` は変えない: 今の API は鍵を PEM のファイルの**パス**で受け (`TlsAcceptor.load(cert_file, key_file)`)、鍵の値を文字列で持たないので包む対象が無い。設計の「最初の使い手は std.tls」は、鍵・パスワードを値で受ける口 (将来の `load_pem(Secret<String>)` など) が入るときに回す。

## 触っていないもの (必要なら)

- `stage0/src/types.rs` の `ALLOC_CTORS` に `("alloc.collections.HashMap", &["new"])` がある。`std.collections.HashMap.with_seed(seed)` のアロケータ省略の形を許すなら `"with_seed"` を足す (types.rs は禁止なので未着手)。
- `natives.rs` (木走査) は `HashMap.new` だけを組み込みにしている。`--engine=tree` で `with_seed` は未確認 (廃止予定)。

## 各文書へ書く文面

- CHANGELOG (日): 「`std.secret.Secret<T>` を追加 (Debug・Display・Clone なし、`new`・`expose`)。`HashMap.with_seed(allocator, seed)` を追加 (既定の `new` は種 0 で従来と同じハッシュ)。」
- CHANGELOG (英): "Added `std.secret.Secret<T>` (no Debug/Display/Clone; `new`, `expose`). Added `HashMap.with_seed(allocator, seed)`; `new` keeps seed 0, i.e. unchanged hashing."
- 設計_改修計画 F9 / 信頼の変換 2.4・2.5 の 4・決定 20・21: 上の決めたこと 1〜4 を「済」として反映。台帳 G6 に「固定の種は HashDoS に弱い。外部の入力を鍵にするなら `with_seed` を使う」。
- docs/known-limitations (日英): `Secret` は Drop で 0 消しをしない・定数時間比較の保証なし・`expose` は `&T` を返す形。
- guarantees.toml は変更なし (未着手の項目)。

## 検証してほしい試験

- `cargo test --release --test secret_seed` (または `par_test.py --test secret_seed`): E2030 の符号が実際に出るか (`alloc.fmt.debug` は確認済み。`push_display` の符号は未確認)、E1122、VM とネイティブの一致。
- 既存の HashMap・HashSet を使う試験すべて (`collections_more`・`arena` ほか `tier fast`)。欄が 1 つ増えたので、KIR の集成体の大きさに依存する試験・`native_ratio`・`engine_compare`・`bench/verify_reference.py` に注意。
- `stdlib` の hash が変わるので `ksn lock --upgrade` (取り込み側でまとめて)。`cargo check --release --no-default-features --bins` も。
- `ksn fmt --check` が stdlib の新しい `secret.ksn` に通るか (関数の並びは名前順にしてある)。
