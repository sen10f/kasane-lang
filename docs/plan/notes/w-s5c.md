# w/s5c: STATIC_FN の免除の撤廃・標準ライブラリの KIR の hash の固定・所有の注記の穴 (段 5 の残りの 3 件。backlog-pre-stage7.md の 30・31)

起点は dev の 86db9346。kasane.lock・CHANGELOG・設計書・規則の表 (spec/rules/*.toml・spec/guarantees.toml) は触っていない。

## 1. STATIC_FN の免除の撤廃 (30): 一部だけ (効果 uses の免除は撤廃、panic の免除は残る)

- 撤廃した: `verify.rs` の「呼び先の uses が呼び元に無い」の免除 (`f.key.starts_with(STATIC_FN)`)。初期化の関数 (`ksn.static.*`) も普通の関数として uses を照らされる。
- 残る: 呼び先 `ksn.static.*` の `panics may` を呼び元の `panics never` に伝えない免除 (`callee.starts_with(STATIC_FN)`、1 か所)。撤廃を試みたが、static の初期化式は const の関数を呼べ、その `panics may` の const 関数 (`x + 1` など。`vm_lower_constinit`・`check_ok/const_init_ok.ksn`) は検査のとき const として評価済みなので実行では panic しない。KIR には評価済みの保証が残らず、(a) 初期化の関数を `panics never` にすると本体の呼び先 (`t.g` が may) と添字 (`[1, 2][1]`、K12 の証拠なし) で検算が落ち、床 (`vm_fallback_floor.json` の skip 0) を割って VM が木走査へ退避する、(b) `panics may` のままだと `panics never` の呼び元 (`t.main`) が E9072 になる。どちらも正しいプログラムで E9072 を新しく出すので戻した (kir_lower.rs は変更なしに戻した)。
- 証明書: `exemption STATIC_FN` の前提と段 5 を落とす条件は残す (文面は「panic を呼び元に伝えない免除。効果の免除は撤廃済み」)。試験 `place_static_lists_only_the_panic_exemption`。`kir_axioms.rs` の名前の免除の試験は `name_exemptions_are_static_panic_only` (許す前置きは STATIC_FN だけ。CONST_FN は撤廃済みなので一覧から消した)。
- 本当に消すには (別の仕事): 下ろしが const 評価済みの初期化を定数として畳み (初期化の関数に呼び先・添字を残さない)、検算器が初期化の関数を `panics never` の普通の関数として照らせる形にする。または KIR に「const 評価済みの保証」の印 (生成の補助の表のような鍵の表) を足し、名前でなく表で免除する。どちらも `kir_lower*` を広く触るので w/mlast2 との衝突を避けて見送った。
- コーパス (examples・apps・ui・selfhost) で証明書が段 5 の強さを書けるモジュールの数: 前 → 後は変わらない (場所の `ksn.static.*` を作るパッケージは無く、`examples/threads` の `static ... Mutex` は `kir_lower_sync` の領域。免除の残りで段 5 を落とすのは place static を持つ利用者のプログラムだけ)。

### 取り込み側が書く規則の表の文面 (rules_hash が変わるので変えていない)

- `spec/guarantees.toml` の G1・G2 の `strength.now`・`strength.stage3` の「前提つき: CONST_FN・STATIC_FN の免除」を「前提つき: STATIC_FN の免除 (static の初期化の panic を呼び元に伝えない。CONST_FN は撤廃済み)」に。G2 の reason の「残る名前の免除は CONST_FN・STATIC_FN だけ」も同様に STATIC_FN の panic だけと直す。設計_契約への発展.md:117・stage3-audit.md・w-s5ax.md の「STATIC_FN と CONST_FN」も同旨に。

## 2. 標準ライブラリの KIR の hash の固定 (31)

- `ksn kir --std-pins` (cli.rs の `cmd_kir` に 5 行、本体は `lockapi::std_kir_pins`): 標準ライブラリの公開 (`pub` か impl を持つ) で総称でない `fn` のうち下ろせたものの KIR の hash を `鍵<TAB>hash` の行で鍵の順に出す。hash は lock の `api.kir` と同じ `kverify::trust::func_hash` (内部で `stable_text` が `agg#N`・`ptr#N` を振り直す)。利用者のパッケージによらず同じ出力 (examples の 3 本で比べて一致)。
- 置き場: `spec/stdlib_kir.pins` (184 行)。`spec/stdlib/` の中には置かない (置くと `stdlib_hash` が変わり全 lock の前提が変わる)。
- 試験: `stage0/tests/stdlib_kir_pins.rs` `stdlib_public_kir_is_pinned`。一覧が違えば変わった・追加・削除の関数名を挙げて落ちる。受け入れ (固定の更新) は人が `cd stage0 && KSN_ACCEPT_STD_KIR=1 cargo test --release --test stdlib_kir_pins`。

## 3. 所有の注記の穴 (`borrow::exempt` の `ksn.` 頭)

- 穴: `origin=rt` で鍵が `ksn.` で始まる関数はすべて検算から外れ、偽りの `origin=rt` + `ksn.` 頭の利用者の関数が借用の検算を逃れた。
- 塞ぎ方: 外れる補助の閉じた一覧にした。`ksn.` 頭を外すと落ちたのは `ksn.notes` だけ (suspend_native・vm_task_mt・wasm32・wasm_await・certificate で確かめた。kir_suspend が足す `ksn.task.*` などは生成の補助の表か公理の表にある)。`ksn.notes` も名前だけでなく形で縛る (`is_notes`: 鍵が完全一致・引数なし・命令は `eff.note` だけの 1 ブロックで `ret`)。この形はメモリにも参照にも触れず、借用の検算に掛かる中身が無い。
- 試験: `borrow.rs` の `forged_origin_or_link_cannot_hide_a_user_function` に、`ksn.t.x` の偽りの rt が外れない・本体が `eff.note` だけの `ksn.notes` は外れる・本体に別の命令がある `ksn.notes` は外れない、を足した。

## lock・公開関数の KIR の hash (E9071) への影響

- 下ろし (kir_lower*) は変更なしなので、利用者の公開関数の KIR は変わらない。標準ライブラリの KIR の hash も、固定の一覧を作った時点のものからは動いていない。影響するパッケージは無し。
- 規則の表を変えていないので `ruleset` は動かない。`stage0/src/` の hash は変わる (build_id)。
