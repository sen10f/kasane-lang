# arith-range-proof: `panics never` の `+` / `-` の範囲の証明 (2026-11-26 の決定 案 C)

- `stage0/src/arith_proof.rs`: 関数の中・構文の形だけ・流れに沿う証明 (迷えば証明しない)。`i + 1` (`i < n` のあと)、`x - k` (`x >= k` / `x > k-1` / `x > 0`、符号なしは `x != 0`)、`v.len() - 1` (`!v.is_empty()` のあと)。`&&` の右、`while` の本体、`if`/`else`、早期の `return`/`break`/`continue` のあとを見る。代入・`&mut`・shadow・(len は) 読み取り以外の使い方で事実が消える。閉包の中で代入される名前は事実を作らない。`*` `/` `%` は証明しない。
- `check.rs`: 証明できた `+` / `-` は E4004 を出さない。メッセージは意図別 (checked+`?` / saturating / わざとの wrapping / 守りの条件)。`explain E4004` も更新。
- 移行: 証明できる `wrapping_add(c)` / `wrapping_sub(k)` は check を通す (`arith_proof::PROVEN_WRAPPING_IS_ERROR = false` が唯一のスイッチ。誤りへの切り替えは後)。`ksn fix` が `x + c` / `x - k` に直す (`wrap_fixes`。単独に立つ文脈だけ)。fix の間は検査の差分キャッシュを切る。
- 下ろし: 変えていない。ただし「証明できた `+` / `-` は今の下ろしで動く」は成り立たない。`kir_lower.rs` は `panics never` の関数の整数演算子を自分で拒み、`kir.rs` の verify も Trap の算術を拒むので、証明できた `+` / `-` は KIR に下ろせない (AR4、下の節)。nuw/nsw は渡さない。
- 試験: `tests/arith_proof.rs`、`tests/data/arith_pending/arith_proven_ok.ksnl` (アルファで証明を切ったときに `check_ok/` から移した)、`tests/data/unsound/arith_*.ksnl` (近い誤りの 19 本)。examples・標準ライブラリはまだ移行しない。

## AR1・AR2・AR4 の掘り起こし (信頼の変換の段 0、2026-12-03)

範囲の証明はアルファで切ってある (`arith_proof::ENABLED = false`)。切った理由は `arith_proof.rs:21-22` の一言 (取りこぼしの Mythos6 AR1/AR2 と、証明した `+`/`-` を KIR が下ろせない AR4) と c971706f のコミットの文面にしか無く、Mythos6 の報告の本文はリポジトリにも手元の作業の記録にも残っていない。AR3 の中身も分からない。そこで、ENABLED を true にした ksn (共有の target とは別の `~/ksn-target/ar-probe` に、ソースを写した先でビルドした。作業ツリーのソースは false のまま) で証明器を試し、実際に再現した穴に AR1・AR2 の番号を振った。元の報告の AR1・AR2 と同じものである保証は無い。

結論: AR1・AR2 は「取りこぼし」(証明できるのに証明しない) ではなく「誤った証明」(健全性の穴) である。どちらも `panics never` の関数が `ksn check` を通り、実行すると溢れで止まる。今は証明した `+`/`-` を KIR に下ろせない (AR4) ので、VM は木走査に退避して `panic: attempt to ... with overflow` (101)、`ksn build --release` は E9040 になる。AR4 が無ければ、ネイティブでも 101 で止まる形になる。`arith_proof.rs:21` の「取りこぼし」という書き方は誤りで、段 A は「名前の文字列の事実」と「流れの合流」の両方を作り直す前提で組む。

### AR1: else が抜ける `if` の then の中で変えた変数に、条件の事実が残る

```ksnl fragment
fn t.f(i: u8, n: u8) -> u8 uses [] panics never
    let mut j = i
    if j < n {
        j = 255u8
    } else {
        return 0u8
    }
    j + 1u8
end t.f
```

`t.f(0u8, 10u8)` は `j + 1u8` で溢れる。ENABLED=true では check が通り (rc 0)、`ksn run` は 101 で止まる。原因は `arith_proof.rs` の `block` の `ExprStmt` の `If` の扱い (441-461 行)。else が抜ける形 (`!diverges(then) && diverges(else)`) では、if の後ろに「条件が真」の事実を足す。その前に `kills_of(e)` で if 全体が変えうる名前の事実を消すが、条件の事実はその後で足し直し、足した事実から消すのは条件の中の代入 (`kc`) だけである。then の中で `j` を変えても `j < n` が if の後ろに残る。正しくは、if の後ろで成り立つのは「then の出口の事実」だけで、条件の事実は then の中で変わらなかった名前にしか持ち越せない。

### AR2: `len` / `is_empty` を名前だけで見て、受け手の型を見ない

```ksnl fragment
type t.Fake
    k: u8
end t.Fake

fn t.Fake.is_empty(self: &t.Fake) -> bool uses [] panics never
    false
end t.Fake.is_empty

fn t.Fake.len(self: &t.Fake) -> usize uses [] panics never
    0usize
end t.Fake.len

fn t.f(v: &t.Fake) -> usize uses [] panics never
    if v.is_empty() {
        return 0usize
    }
    v.len() - 1usize
end t.f
```

`t.f(&t.Fake { k: 0u8 })` は `v.len() - 1usize` で溢れる。ENABLED=true では check が通り、`ksn run` は 101 で止まる。原因は `recv_method` / `key` (100-124 行) と `facts` の `is_empty` (243-251 行) が、方法の名前が `len` / `is_empty` であることだけで `v.len()` を 1 つの項とし、`!v.is_empty()` から `v.len() >= 1` を出すこと。受け手が core の Vec・スライス・str かどうかを見ない。利用者の型の `is_empty` と `len` が食い違えば偽の事実になる。呼ぶたびに値が変わる `len` (内部可変の欄を持つ型) なら、`0usize < v.len()` の後の `v.len() - 1usize` も同じく誤る。

### AR4: 正しく証明した `+` を KIR に下ろせない

```ksnl fragment
fn t.f(i: u8, n: u8) -> u8 uses [] panics never
    if i < n {
        i + 1u8
    } else {
        0u8
    }
end t.f
```

ENABLED=true では check が通るが、`ksn run` は `vm engine skipped: ... panics never の関数に整数演算子 (溢れの検査が要る); falling back to the tree walker` で木走査に退避し、`ksn build --release` は E9040 で止まる。`kir_lower.rs` が `panics never` の関数の整数演算子を arith_proof を見ずに拒むため。解き方は `設計_証明の導入.md` 2.1 の「AR4 の解き方」(Trap のまま下ろし、証明の印は別の表に持って検算器が確かめる)。

### 試したが穴ではなかった形・今は作れない形

- `capture [&mut j]` の閉包の中で `j` に代入してから呼ぶ: `poisoned` が閉包の中の代入を拾い、E4004 のまま (正しい)。
- `&mut self` の方法の受け手 (`j.bump()` の自動の `&mut`): `kills` の `Call` / `MCall` の分岐は `j#len` しか消さず `j` の事実を残すので、整数に `&mut self` の方法があれば AR1 と同じ誤りになる。ただし利用者のコードから整数に方法を足す書き方が無く (`impl ... for u8` の方法は `core.num.u8.*` にしか置けない)、標準ライブラリにも整数の `&mut self` の方法が無いので、今は再現できない。段 A で同じ形を作らないこと。

### 試験と段 A への効き

- 再現は `stage0/tests/data/unsound/arith_else_exit_then_assign.ksnl` (AR1) と `arith_len_user_type.ksnl` (AR2) に置いた。今の既定 (ENABLED=false) では E4004 で落ちる (`expect: E4004`、`cargo test --release --test check_diag unsound_programs_are_rejected`)。ENABLED=true の ksn では両方とも check を通ってしまう (rc 0) ことを確かめた。証明を戻すときにこの 2 本が落ちれば、穴が戻ったと分かる。2 段の構成 (`設計_証明の導入.md`) では、同じ 2 本を検算器の拒否の試験にも使う。
- AR4 の再現は、証明が戻るまで `check_ok/` に置けないので試験にしていない (`tests/data/arith_pending/arith_proven_ok.ksnl` と `tests/arith_proof.rs` の ignore の 2 本が同じ形を持つ)。
- AR1 は流れの合流の誤りで、TAST / KIR の支配関係の上で事実を作れば出ない。AR2 は方法の解決先 (core の `len` / `is_empty`) を見れば出ない。どちらも段 A を AST の名前の文字列の上で直さない理由になる。

## 段 A の実施 (A0・A-1・A-2。枝 w/proofA、2026-12-08)

**切っていた理由と解消。** (1) AR1 (else が抜ける if の then で変えた変数に条件の事実が残る): `arith_proof.rs` の if の後ろの事実から、then の中で変えた名前を除いた。(2) AR2 (`len` / `is_empty` を名前だけで見る): `v.len()` を項にする形 (`v.len() - 1`・`!v.is_empty()` からの `len >= 1`) を取り下げた。呼ぶたびに値が変わりうる項の同一性は「間に書き込みも呼び出しも無い」の証拠 (E4) が要り、KIR の `Call` の結果どうしの同一性の確かめは段 5 の型つきの Ptr・所有の注記の後。先に `let n = v.len()` と局所に取れば `n` の事実は SSA の値で確かめられる。(3) AR4 (証明した `+` / `-` を KIR が下ろせない): `kir_lower.rs` は前段が示した `+` / `-` を `Trap` のまま下ろし、検算器 (`kverify/arith.rs`、規則 K12) が `panics never` の関数の `Trap` の `+` / `-` ごとに、支配する分岐の辺の条件から溢れないことを SSA の値で確かめ直す。確かめられなければ検算器が関数を拒み (`ksn run` / `check` は W9040 で退避、`--release` は E9040・証明書は出ない)、前段の誤りが受理に化けない。
**A0 (影の測定と置き場の決定)。** 置き場: 前段 (TAST の上の文字列の事実) は受理の絞り込みだけに残し、受理の根拠は KIR の検算器に置く (支配は KIR の CFG の `dom.rs`、証拠は KIR の値番号)。前段と検算器の食い違いは「位置の対応」を作らず、関数単位の下ろしの失敗 (W9040 / E9040) として現れる (食い違い 0 は全コーパスと arith_proof の試験で確認)。TAST に CFG を作る案は採らない。影の件数: 既存コーパス (apps・ui・selfhost・examples、56 パッケージ) の E4004 は 0 のままで、新しく通る演算は無い (コーパスは checked_* / wrapping_* で書いてある)。新しく動くのは `PROVEN_WRAPPING_IS_ERROR` の側で、証明できる `wrapping_add` / `wrapping_sub` が `.ksn` で 115 行・34 ファイル (`.ksnh` は同数の対応行) 見つかり、すべて `ksn fix` が `+` / `-` に直す (E4037)。
**A-1。** 検算器の証拠: `br_if` の辺の入りが 1 本のブロックを支配するブロックの中で、その辺の `cmp` (と `not`・`and`・`or`・`&&` `||` の合流の bool 引数) の事実が成り立つ。確かめる形は `x + k` (上限 + k が型の最大以下)・`x - k` (下限 - k が型の最小以上)。閉路の合流では辺の時点の引数の事実を捨てる。128 ビットの型・範囲外の定数は拒む。試験は `kverify/arith.rs` の単体 4 本 (通る形・条件の向きが逆・別の値の条件・2 辺の合流・`&&` の合流・ヘッダの引数の付け替え)。
**A-2 で閉じなかったもの。** 添字 (E4003) は証拠 E4 の (i)(ii) が要り、`v.len()` の項と同じ理由で段 5 の後。`* / %`・単項 `-` は証明しない (E4004 のまま)。fuzz の `panics never` の判定・bench の取り直し (`bench/結果.md`)・check の時間の増え幅の上限の決定 15 との照合は段 3 の終わりに回す。G4 の強さは台帳 (`spec/guarantees.toml`) のとおり「構文」のまま (証明書の欄は「検算器が確かめた `+` / `-` だけ通る」と書く)。
