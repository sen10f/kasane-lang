# w/s5c: STATIC_FN の免除の撤廃・標準ライブラリの KIR の hash の固定・所有の注記の穴 (段 5 の残りの 3 件。backlog-pre-stage7.md の 30・31)

起点は dev の 86db9346。kasane.lock・CHANGELOG・設計書・規則の表 (spec/rules/*.toml・spec/guarantees.toml) は触っていない。

## 1. STATIC_FN の免除の撤廃 (30)

- 検算器 `verify.rs` の呼び元・呼び先の 2 か所 (`callee.starts_with(STATIC_FN)`・`f.key.starts_with(STATIC_FN)`) の免除を消した。`cert.rs` の `stage5` は `attributed` だけで決め、前提 `exemption STATIC_FN` の行も消した。`kir_axioms.rs` の試験 `name_exemptions_are_static_fn_only` は `name_exemptions_are_none` に直し、許す前置きの一覧を空にした (CONST_FN は既に撤廃済みなので一覧からも消した)。`kir::STATIC_FN` の定数は鍵の命名として下ろしが使うので残す。
- 下ろし (`kir_lower.rs` の 1 行): `ksn.static.*` の関数の `may_panic` を false にした。宣言に `panics` の欄が無いため従来は may になり、`panics never` の関数が static を読むと検算器が落ちた (名前の免除で隠れていた)。static の初期化式は const の関数しか呼べない (E2038) ので panic しない。初期化式の効果・panic は検算器が普通に照らす。
- **残った免除 (正直に)**: 効果・panic の照合の免除は消えたが、`verify.rs` の K12 (添字・算術の証明、`arith::unproven`) だけは `ksn.static.*` を名前で外している。`static t.S: u32 = [1u32, 2u32][1usize]` のような初期化式は検査のとき const として評価済み (E2038・const_eval) で、通常の関数では E4003 で書けない添字が KIR に証拠なしで残るため (免除なしだと engine_compare の `check_ok/const_init_ok.ksn` が「下ろせない」に退避し、床の skip が 0 を超える)。この形を使う static があるモジュールだけ、証明書は前提 `exemption STATIC_FN` (K12 のみ) を載せ G2・G6 を段 3 の列に下げる (`cert.rs` の `static_k12`)。本当に消すには、下ろしが const 評価済みの添字を `index.check` なしの形で出すか、検算器が定数の配列リテラルの添字を示せるようにする (どちらも kir_lower*・arith.rs の別の仕事)。試験 `name_exemptions_are_static_k12_only`・`static_with_const_index_lists_the_k12_exemption`。
- 試験: `certificate.rs` に `place_static_gets_no_name_exemption` (place static を持つプログラムの証明書に STATIC_FN の前提が無く、G2 が台帳の stage5 の列の強さ)。既存の `vm_lower_static` の 10 本は通る。
- コーパス (examples・apps・ui・selfhost) で証明書が段 5 の強さを書けるモジュールの数: 場所の static (`ksn.static.*`) を使うパッケージは 0 本 (`examples/threads` の `static ... Mutex` は `kir_lower_sync` の領域で `ksn.static.*` を作らない)。したがって前 → 後は 0 → 0 の差 (動いた数は無し)。免除が効いていたのは place static を使う利用者のプログラムだけで、それは今後 stage5 の列で書ける。

### 取り込み側が書く規則の表の文面 (rules_hash が変わるので変えていない)

- `spec/guarantees.toml` G1 (または名前に STATIC_FN を含む行) の `strength.now`・`strength.stage3` の「前提つき: CONST_FN・STATIC_FN の免除、」を、「前提つき: static の初期化の添字・算術の証明の免除 (STATIC_FN)」に直す (stage5 の列は元から無い。K12 の免除が残るので、文面に残すなら K12 に限ると書く)。同じ台帳の G2 の reason 末尾近くの「残る名前の免除は CONST_FN・STATIC_FN だけ (check_all.py が grep で見る)」は「名前による免除は無い (check_all.py の 7 と試験 name_exemptions_are_none が見る)」に。
- 設計_契約への発展.md:117 の「STATIC_FN の免除」・stage3-audit.md の公理の項の「名前による免除は STATIC_FN と CONST_FN のみ」・w-s5ax.md の同旨は、免除なしと直す。改修計画 CONS-1 の「名前による免除は STATIC_FN だけ」も済に。

## 2. 標準ライブラリの KIR の hash の固定 (31)

- `ksn kir --std-pins` (cli.rs の `cmd_kir` に 5 行、本体は `lockapi::std_kir_pins`): 標準ライブラリの公開 (`pub` か impl を持つ) で総称でない `fn` のうち下ろせたものの KIR の hash を `鍵<TAB>hash` の行で鍵の順に出す。hash は lock の `api.kir` と同じ `kverify::trust::func_hash` (内部で `stable_text` が `agg#N`・`ptr#N` を振り直す)。利用者のパッケージによらず同じ出力 (examples の 3 本で比べて一致)。
- 置き場: `spec/stdlib_kir.pins` (184 行)。`spec/stdlib/` の中には置かない (置くと `stdlib_hash` が変わり全 lock の前提が変わる)。
- 試験: `stage0/tests/stdlib_kir_pins.rs` `stdlib_public_kir_is_pinned`。一覧が違えば変わった・追加・削除の関数名を挙げて落ちる。受け入れ (固定の更新) は人が `cd stage0 && KSN_ACCEPT_STD_KIR=1 cargo test --release --test stdlib_kir_pins`。

## 3. 所有の注記の穴 (`borrow::exempt` の `ksn.` 頭)

- 穴: `origin=rt` で鍵が `ksn.` で始まる関数はすべて検算から外れ、偽りの `origin=rt` + `ksn.` 頭の利用者の関数が借用の検算を逃れた。
- 塞ぎ方: 外れる補助の閉じた一覧にした。`ksn.` 頭を外すと落ちたのは `ksn.notes` だけ (suspend_native・vm_task_mt・wasm32・wasm_await・certificate で確かめた。kir_suspend が足す `ksn.task.*` などは生成の補助の表か公理の表にある)。`ksn.notes` も名前だけでなく形で縛る (`is_notes`: 鍵が完全一致・引数なし・命令は `eff.note` だけの 1 ブロックで `ret`)。この形はメモリにも参照にも触れず、借用の検算に掛かる中身が無い。
- 試験: `borrow.rs` の `forged_origin_or_link_cannot_hide_a_user_function` に、`ksn.t.x` の偽りの rt が外れない・本体が `eff.note` だけの `ksn.notes` は外れる・本体に別の命令がある `ksn.notes` は外れない、を足した。

## lock・公開関数の KIR の hash (E9071) への影響

- 利用者の公開関数の KIR は変えていない (変えたのは static の初期化の関数 `ksn.static.*` の `may_panic` だけで、`api.kir` は公開の fn の hash)。標準ライブラリの KIR の hash も、固定の一覧を作った時点のものからは動いていない。影響するパッケージは無し。
- 規則の表を変えていないので `ruleset` は動かない。`stage0/src/` の hash は変わる (build_id)。
