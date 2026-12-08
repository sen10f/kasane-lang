# Kasane 言語仕様

版: 0.1.0-alpha.1 / 2026-12-06（仕様の版は処理系の配布の版に合わせる。変更の記録は 10 章）

## 1. 目的

Rust系のメモリ安全性を保ちつつ、AIとgrepで扱いやすい構文と、徹底した厳格さを持つ言語。

弱い LLM が書くことを前提にする。書き方は 1 通りにそろえ、診断は直し方まで示し、`ksn fix` / `ksn fmt` が機械的に直す。依存の作者は信じず、危険な能力を使う依存は人の承認を要る（2 章の 6）。

## 2. 設計原則

1. GCなし。所有権と借用で管理する。
2. 厳格さ最優先。暗黙の挙動は4.2の一覧にあるもの以外作らない。
3. すべての定義（メソッド・テスト含む）はトップレベルに置き、grep/awkで抽出できる。参照解析は `ksn refs` を正とする。
4. コンパイルは関数単位で高速化し、キャッシュは上限付きで保つ。速度とサイズが衝突したら速度を取る。
5. 同じ意味の書き方は1つだけ。`ksn fmt` の出力が唯一の正規形で、`ksn fmt --check` も `ksn check` も、`ksn fmt` の出力と1バイトでも違うソースを誤りにする（E0020。`.ksnh` はコメントを除いた形で比べる。揺れを黙って受け入れない: 同じ意味の見た目違いに、依存の更新の差分へ紛れ込む変更を隠させないため）。`ksn fmt` は直すだけで、直した結果が検査を通るかは別に判定する。E0020 があっても、ほかの誤りは同じ実行で併せて報告する。
6. 依存の作者を信じない。依存の `unsafe`・`extern`（link）・`[native]` は、根の `kasane.toml` の `[trusted]` で人が承認したとき、または root の持ち物の枠 `/etc/ksn/policy.toml` が覆うとき（G3）だけ効く（無ければ E5001・E9024、承認した後に面が変わったら E9063。8.1）。`[trusted]` の依存名と項目は人が書き、面の hash は人が `ksn lock --diff` で面を見てから打つ `ksn lock --accept 依存@<トークン>` が書く。効いている `unsafe`・`link` の許可か `[native]` を持つパッケージ（根も依存も。std・core・alloc を除く）は全権で、`ksn check` がその旨を 1 行で示す。依存（`path` の依存を含む）の中身の hash と公開の定義の署名・効果は `kasane.lock` に記録し、記録との違いは誤りにする。中身の違いは E9022 で、`ksn update` で記録し直す。署名・効果の違いは E9060〜E9062 で、`ksn lock --diff` の差分を人が見てから受け入れる。枠 `/etc/ksn/policy.toml` に `approvals = "root"` があるときは、承認を `sudo ksn approve` で書く root の持ち物の記録に置く（E9064）。

## 3. 構文

### 3.1 定義の形

- 1定義 = 1行ヘッダ + 本体 + 明示的終端。定義の入れ子はない。
- ヘッダは行頭から始まり1行で完結する。ヘッダ行は行長上限の対象外。
- ヘッダの名前はFQN。FQNとファイルパスの不一致はエラー（3.6）。ヘッダ内の型・トレイトの参照の正規形もFQN（3.3。短縮形は `check` が受け入れ、`fmt` が直す）。
- 終端は `end <FQN>`。ヘッダと同名必須。
- 本体の全行はインデント必須（スペース4つ単位）。ただし空行は許す（下記）。未インデントの非空行はエラー。
- 文字列リテラル内の生の改行は禁止。`\n` エスケープ必須。
- ヘッダ末尾の属性は固定順で、該当するものだけを付ける。
  - `fn`: `const` → `uses` → `panics` → `stack` → `depth` → `impls` → `pub`。`uses` と `panics` はすべての関数で必ず明示する（`uses [] panics never` も書く。省略はE4020。`ksn fix` が本体から求めた値を書き足す）。値は本体の効果と完全に一致していなければならない（5.1、E4025）。`stack` は再帰する `panics never` 関数（5.3）のみ、`depth` は入口（`kasane.toml` の `entry`）のみ（呼び出しの深さの上限。5.3）、`impls` はトレイト実装メソッドのみ、`const` はコンパイル時評価可能関数（`const fn`）のみ。`const fn` の行頭は常に `fn`。
  - `type` / `enum`: `layout c` → `derive [...]` → `linear` → `pub`。
  - `trait`: `requires <FQN>[, ...]` → `pub`。
  - `const` / `static`: 末尾に `pub`。
  - 順序違反は `ksn fmt` が直す。`ksn fmt` で正規形になり、その結果が検査を通るなら、`ksn check` はエラーにしない（`fmt --check` が差分として報告する）。
- `pub` はヘッダ末尾に置く（行頭キーワードを動かさず `^fn ` 等のgrepを保つため）。省略すると同一モジュール内のみ可視。
- 可視性は2段階のみ（省略＝同一モジュール内、`pub`＝全パッケージ）。`pub` な定義のヘッダに現れる型・トレイトはすべて `pub` でなければならない（違反はE1010）。`type` のフィールドは既定でモジュール内のみ可視で、フィールド行の末尾に `pub` を付けると公開（`size: usize pub`）。`enum` のバリアントは `enum` の可視性に従う。別モジュールの非 `pub` な定義を参照する（FQN でも `import` 済みの短縮形でも、レシーバの型で決まるメソッド呼び出し `x.m()` でも）とE1119（別パッケージのモジュールも「別モジュール」）。ただし標準ライブラリの型の `pub` でないメソッド（`std.net.TcpStream` の `fd`・`read_try`・`write_try` など）を std の外から `x.m()` の形で呼ぶとE1124（`std.sys.*` を `core` / `alloc` / `std` の外から参照したときも同じ。8.2）。`impls` メソッドの可視性はトレイトと型の可視性の小さい方に自動で従い、`pub` を書くとエラー。
- 空行はインデントも空白も含まない。本体内の空行は許可（連続は不可、本体の先頭・末尾は不可）。
- トップレベルの空行: `import` 行は連続して置き空行を入れない。`import` 群と最初の定義の間、および定義と定義の間（`const` / `static` / `extern` は1行で1定義とみなす）に空行をちょうど1行置く。`impl` 行の直後に `fn` が続く場合は空行を挟まない。ファイル先頭のモジュールの説明（3.2）の直後の空行 1 行は、この規則の対象外。
- ファイル内の順序は `import` → `const` / `static` → `type` / `enum` / `trait` → `extern` → メソッドを持たない `impl` 行（`Eq` `Copy` 手動の `Send` / `Sync` 等。`impl` 行の文字列順で、互いの間に空行1行）→ `fn`（メソッドを持つ `impl` 行はその最初の `impls` メソッドの直前）→ `test`。同一群内はFQN順。順序の比較はUTF-8バイト列順（大文字が小文字より前）。

```ksn
type app.Header pub
    len: usize pub
end app.Header

enum app.ParseError pub
    Empty
end app.ParseError

fn app.main() -> () uses [] panics never
    let buf = [1u8, 2u8]
    core.mem.drop(app.parse_header(&buf))
end app.main

fn app.parse_header(buf: &[u8]) -> Result<app.Header, app.ParseError> uses [] panics never pub
    if buf.is_empty() {
        return Err(app.ParseError.Empty)
    }
    Ok(app.Header {
        len: buf.len()
    })
end app.parse_header
```

### 3.2 定義種別ごとのFQNと終端

| 種別 | FQNの形 | 終端 |
| --- | --- | --- |
| `fn`（関数） | `app.net.parse_header` | `end app.net.parse_header` |
| `fn`（メソッド） | `app.net.Header.len`（型のFQN + 名前） | `end app.net.Header.len` |
| `type` / `enum` / `trait` | `app.net.Header` | `end app.net.Header` |
| `impl` | `impl core.cmp.Ord for app.net.Header` | なし（1行宣言、本体なし） |
| `test` | `app.net.parse_header.test_empty_input`（対象FQN + `test_` で始まるテスト名） | `end app.net.parse_header.test_empty_input` |
| `const` / `static` | `app.net.MAX_LEN` | 1行で完結、終端なし |
| `extern` | `app.sys.getpid` | 1行で完結、終端なし（3.8） |

テスト本体の `?` が Err / None を返すと、そのテストは失敗する（理由は `returned Err(<Err の Debug 表示>)` / `returned None`。`ksn test --json` の `failure` も同じ文言。VM・ネイティブ・`--both` で同じ）。

- モジュール・関数・型・メソッド・定数・テストは単一のFQN名前空間を共有し、重複（モジュールと定義の同名を含む）はE1103。中断する関数 `F`（`uses` に `suspend`。5.6）の枠の補助の鍵 `F.new`・`F.poll`・`F.resume`・`F.pending` と同じFQNの定義もE1103。
- メソッドは `impl` の中に書かず、トップレベルの `fn` として置く。第1引数が `self` ならメソッドとして呼べる。
- トレイト実装のメソッドはヘッダ末尾に `impls <トレイトFQN>` を付ける（トレイトが型引数を持てば `impls core.iter.Iterator<u32, [], never>` のように `<...>` で添える）。1つの型に同名メソッドは1つしか置けない（トレイト間でも）。このため標準ライブラリのトレイトメソッド名はトレイト間で衝突しないよう設計する（例: `core.fmt.Debug.debug_fmt` / `core.fmt.Display.display_fmt`）。
- `impl` 行は対応表だけを表し、トレイトの全メソッドが `impls` 付きで揃っていなければエラー。
- impl の置き場所（孤児規則）: 置き場所は必ず 1 つに決まる（同じ（トレイト, 型）を 2 か所に置くことはない）。
  - 対象の型 `T` がこのパッケージの名義型（`type` / `enum`）なら、`impl` は `T` を定義したモジュールに置く。`T` がこのパッケージのものでなく、トレイト `Tr` がこのパッケージのものなら、`impl` は `Tr` を定義したモジュールに置く（標準ライブラリの型 `alloc.string.String` / `alloc.vec.Vec<T, A>`・基本型 `u32` などへも、自分のトレイトなら、トレイトのモジュールに実装できる）。両方が部外（標準ライブラリのトレイトを標準ライブラリの型へ、など）なら置けず E2043。
  - 型側のメソッドのFQNは `<型FQN>.<メソッド名>`、トレイト側は `<トレイトFQN>.<型FQN>.<メソッド名>`（例: `app.json.ToJson.alloc.string.String.to_json`。基本型の `<トレイトFQN>.<基本型名>.<メソッド名>` と同じ形で、型FQNはそのまま続ける）。同じ（トレイト, 型）を型側とトレイト側の両方に置くとE1114。
  - 違う場所の `impl` は E2043（メッセージが正しいモジュールを名指す）。依存パッケージのトレイトの impl は、そのトレイトのモジュールにあれば、利用側が `import` していなくてもメソッド探索（3）で見つかる。
  - 対象が基本型のときは、基本型は部外なので、トレイトを定義したモジュールに置く。メソッドのFQNは `<トレイトFQN>.<基本型名>.<メソッド名>`。
  - 型パラメータそのもの（blanket impl）は、トレイトを定義したモジュールにのみ置け、メソッドのFQNは `<トレイトFQN>.blanket.<メソッド名>`（`blanket` は予約語）。
  - タプル（`()` を含む）・`!`・参照・スライス・配列・関数型への impl はできない（名義型で包む）。
  - 同一（トレイト名, 型）は型引数が異なっても1つしか impl できない（メソッドFQNが一意のため。例: 型 `T` の `PartialEq<_>` は1つ）。例外はない。型パラメータを含めて単一化できる impl の重なりもエラー（特殊化はない）。
- メソッド呼び出し `x.m(...)` は、`x` の型 `R`（参照を剥がした型）に対し次の順で探す: (1) `<RのFQN>.m`、(2) `R` が基本型なら `core.<num|bool|char>.<R>.m`、`R` がスライス `[T]`（`&[T]` / `&mut [T]` は参照を剥がして `[T]`）なら `core.slice.m`、`str` なら `core.str.m`、配列なら `core.array.m`（タプルとユニットにメソッドはない。これらのモジュールは各型の所属モジュールとして基本型の孤児規則に準ずる）、(3) `R` を対象とする `impl` のメソッド（4.2の組み込み実装を含む。組み込み実装のメソッドはFQNを持たず、`ksn get` はトレイト定義のシグネチャを返す）のうち名前が `m` のもの（`import` に依存しない）。型パラメータ `T: B` では `B` とそのスーパートレイトのメソッドのみ。複数該当はE1108。第1引数に `self` を持つ `fn` は、FQNが `<selfの型のFQN>.<名前>` または上記の孤児規則が定めるトレイト経由の形（`<トレイトFQN>.<型FQN>.<名前>` を含む）、または (2) が定める `core.slice.<名前>` / `core.str.<名前>` / `core.array.<名前>` でなければエラー。
- ジェネリックな `impl` は型パラメータを宣言に書く: `impl[T: core.cmp.Ord] core.cmp.Ord for app.coll.Vec<T>`。この場合のメソッドは `fn app.coll.Vec.cmp[T: core.cmp.Ord](self: &app.coll.Vec<T>, ...)`。
- 本体の形（これらは「定義」ではなく本体内の宣言行）:
  - `type`: フィールド行 `name: Type [pub]` を1行以上並べる。フィールド名と、その型のメソッド名（トレイト実装を含む）は重複できない（E1115。`ksn get <型FQN>.<名前>` を一意にするため）（0行はE0002。タプル構造体・ユニット構造体はない）。型パラメータはフィールドで使わなくてもよい（5.4の未使用検査の対象外）。
  - `type` / `enum` / `trait` の本体（宣言行の並び）には、空行もコメント行も置けない。
  - `enum`: バリアント行 `Name` または `Name(Type, ...)` を並べる。
  - `trait`: 必須メソッドのシグネチャ行 `fn name[generics](self: Self | &Self | &mut Self, ...) -> T uses [...] panics P`（`[generics]` は省略可。`self` の型は `Self` / `&Self` / `&mut Self` のいずれか）のみ。デフォルト実装はない。トレイトは型パラメータを持てる（`trait core.iter.Iterator[T, E: uses, P: panics]`）が、関連型はない。
  - 必須メソッド・フィールド・バリアントは `<定義のFQN>.<名前>` の形で `ksn get` / `ksn refs` の引数に指定できる（定義のFQN空間とは別。`end` はない）。
- `test` ヘッダは `test <対象FQN>.test_<名前>`。対象FQNが存在しなければエラー。テストは対象と同じファイルに置き、リリースビルドからは除外する。テスト本体は任意の副作用を使え、panicは失敗を表す。
- 統合テスト: パッケージ直下の `tests/` 配下の `*.ksn`（`src/` の外。複数のモジュールをまたぐテストの置き場）。
  - モジュール: `tests/<名前>.ksn` のモジュール名は `<パッケージ名>.tests.<名前>`（サブディレクトリはパスの `/` を `.` にする）。モジュール `<パッケージ名>.tests` と `<パッケージ名>.tests.*` は統合テスト用に予約し、`src/` に同名のモジュールを置くとE1121（3.6）。`tests/` のファイルは `src/` のモジュールツリーの一部ではなく、ほかのモジュールから参照できない（非 `pub` の補助定義しか持たない）。
  - 置ける定義: `import`、`test`、テストだけが使う補助定義（`fn` / `type` / `enum` / `trait` / `impl` / `const` / `static`）。補助定義に `pub` は付けられず、`extern` は置けない（違反はE1120）。
  - 参照: 外部の利用者と同じく、自パッケージと依存パッケージの `pub` な定義だけ。非 `pub` の参照はE1119（3.1）。自分のファイル内の補助定義は参照できる。
  - 名前: `test <モジュール名>.test_<名前>`（例 `test shortener.tests.loopback.test_shorten_and_fetch`）。対象FQNは、そのテストファイル自身のモジュールで、`src/` の個々の定義ではない。「対象と同じファイル」の規則は自然に満たされ、特定の定義にひもづかないので、テストを無関係な関数の名前の下に置く必要がなくなる（`<モジュール名>.test_<名前>` 以外の形はE1116。`test_` の接頭辞が無いときはE0010）。
  - ツール: `ksn test` は `src/` の単体テストと `tests/` の統合テストを実行する（`--both` も同じ）。FQN接頭辞で絞り込める（`<パッケージ名>.tests` で統合テストだけ）。`ksn check` / `ksn fmt` は `tests/` も対象とする。リリースビルド（`--release`）の成果物には `tests/` を含めない。8.1 のハッシュの対象ではなく、依存パッケージの `tests/` は読み込まない（依存の `[unsafe]` の許可も依存の `tests/` には効かない）。
- `///` ドキュメントコメントは定義ヘッダ（または `const` / `static` / `extern`。`impl` 行を除く）の直前行に置く。メソッドを持つ `impl` 行がある場合は `impl` 行 → `///` → `fn` の順。`///` を含むコメントは `.ksnr` にだけ書ける（3.5。旧来の `.ksnh` も同じで、非推奨）。
- モジュールの説明: ファイル先頭（`import` より前）の `///` の塊の直後に空行をちょうど 1 行置いたものは、そのファイルのモジュールの説明になる（1 ファイルに高々 1 つ。公開の定義を持つモジュールのページの先頭に出る。`ksn index` ではモジュールの 1 行になる）。空行のない先頭の塊は、直後の定義の説明である（`import` の直前には置けない）。空行で切られた `///` の塊は、この形以外ではエラー（E0002）。
- 本文は Markdown の部分集合: 段落（空行で区切る）、`` `コード` ``、`**強調**`、`- ` で始める箇条書き（1 段）、コードの囲み（```` ``` ````。info 文字列が `ksn` の囲みはコード例、それ以外は表示だけ）、リンク `` [`FQN`] ``。見出し・表・番号付きの箇条書き・HTML は書けず、文字としてそのまま出す（HTML はエスケープする）。
- リンク: `` [`FQN`] `` は定義（`fn` / `type` / `enum` / `trait` / `const` / `static` / `extern`）またはモジュールを指す。FQN の完全一致、または末尾の名前が読み込んだ全定義（パッケージ・依存・標準ライブラリ）の中で一意な短い名前のときだけ解決する。解決しないものは E1125（`ksn check` と `ksn doc` のエラー）。フィールド・バリアント・テスト・`impl` は指せない。リンク先が非公開のとき `ksn check` は通り、`ksn doc` は公開ページでは文字として出す。
- コード例: info 文字列が `ksn` の囲みは、`src/` の定義（モジュールの説明を含む）の例であり、`ksn test` が実行する（`tests/` の統合テストと同じ扱い。`ksn test --doc` は例だけを実行する）。例の本文がその定義のモジュールの名前（末尾名か FQN の接頭辞）を使うときだけ、そのモジュールの `import` が自動で付く（使わない `import` は E1020 になるため付けない）。囲みの中身はテスト本体と同じ書き方で、インデントは 0 から書く（ツールが 4 つ下げる）。`fn main` は要らず、トップレベルの定義は書けない。見えるのは公開定義だけ（利用者と同じ）。出力の比較はしない: 確かめたいことは `core.check.eq` などで書き、失敗は panic になる。例の構文・型・lint の失敗は `ksn test` の失敗として出る。
- `const` / `static` の形: `const app.net.MAX_LEN: usize = 1_024 pub`。1行で書ききれない初期化式は `const fn` で組み立てて呼ぶ。`const fn` は `uses []` で、本体から呼べるのは `const fn` とコンパイラ組み込みのメソッドのみ（`unsafe`・`extern`・生ポインタは不可）。評価中のpanicはコンパイルエラー（E4024）で、評価ステップの上限は処理系定義（本処理系は初期化式 1 つあたり 1,000 万の式の評価。超えるとE4024）。`static` は不変のみで、型は `core.marker.Sync` かつ非線形でなければならない（E2031）（可変グローバル状態は `core.sync` のアトミック型等で表す）。内部可変の型（`core.sync` のアトミック型・`std.sync.Mutex`・`RwLock` とそれらを持つ型）の `const` はE2075、初期化式が状態を持つ `static` を読み書きする形はE4026（4.1）。

```ksn
trait app.Area pub
    fn area(self: &Self) -> i64 uses [] panics never
end app.Area

type app.Square pub
    side: i64
end app.Square

impl app.Area for app.Square
fn app.Square.area(self: &app.Square) -> i64 uses [] panics never impls app.Area
    self.side.wrapping_mul(self.side)
end app.Square.area

fn app.main() -> () uses [] panics never
    let s = app.Square {
        side: 3i64
    }
    core.mem.drop(s.area())
end app.main
```

### 3.3 抽出と参照

```bash
# 定義まるごと取得（fn / type / enum / trait / test。正は ksn get）。名前の直後は ( [ 空白 行末のいずれか
find src -name '*.ksn[lh]' -exec awk '/^(fn|type|enum|trait|test) app\.net\.Header([ (\[]|$)/,/^end app\.net\.Header$/' {} +

# const / static / extern
grep -rhE --include='*.ksn[lh]' '^(const|static|extern) app\.net\.MAX_LEN[: (]' src/

# シグネチャ一覧
grep -rhE --include='*.ksn[lh]' '^fn ' src/

# 型のメソッド一覧
grep -rhE --include='*.ksn[lh]' '^fn app\.net\.Header\.' src/

# 呼び出し元（唯一の正）
ksn refs app.net.parse_header
```

- 本体は全行インデント（空行を除く）で、文字列に生の改行が入らないため、`^end` による範囲抽出は成立する。
- `import` は1行1モジュール: `import app.net`。モジュール単位のみで、項目単位のimportと別名は禁止。短縮形 `net.parse_header(` を使うには `import` が必要。FQN（`app.net.parse_header(`）は `import` なしでも使えるが、そのパッケージが自パッケージまたは `kasane.toml` の依存であること。`import` したモジュールは、ファイルのどこか（ヘッダでも本体でも）が短縮形かFQNで参照していれば使用済みで、どこからも参照されないときだけ未使用import（E1020）になる。
- grepで短縮形 `net.parse_header(` に一致するのは関数呼び出しだけである。メソッド呼び出し・トレイト経由（`core.cmp.Ord.i32.cmp` 形のFQN）・`blanket`・`impl` 行・ジェネリクス経由の参照は上のgrepでは列挙できないため、`ksn get` / `ksn refs` を唯一の正とする。
- grepの例はすべてERE（`-E`）で書く（BREの `\|` はGNU/BSDで挙動が分かれるため使わない）。
- 推移的依存の定義（直接の依存ではないパッケージ）はFQNで書けないが、型推論とメソッド解決の対象にはなる。
- 末尾名が衝突する2モジュールは、同一ファイルで両方を `import` できない（E1111）。両方とも `import` せずFQNで使う。
- 正規形: 定義ヘッダ内の型・トレイトの参照は常にFQN（importに依存しない。ヘッダ単体で意味が決まる）。例外はプレリュード（4.2）。本体内では、`import` 済みの他モジュールの関数・型・定数・バリアントに短縮形を使う。同一モジュールの定義は常にFQNで参照する（自モジュールの `import` は不可）。
- 参照形は1通り（原則5）。`import` 済みモジュールの型・トレイトをヘッダで短縮形（`net.Header`）で書くことも、本体で `import` 済みモジュールの定義をFQN（`app.net.parse_header(`）で書くことも誤り（`ksn fmt` の出力と違うので E0020。E1117は廃止）。ただし解決はどちらも同じ定義になる。`ksn fmt` が正規形にする: ヘッダの短縮形はFQNへ、`import` 済みモジュールの本体のFQNは短縮形へ。本体で `import` していないモジュールのFQNは正規形なので変えない（`import` の追加はしない）。FQNのまま残るのは、その先頭成分が同じ関数の局所束縛と衝突しうるとき（単独の識別子として現れるとき）も同じ。整形の結果、本体から参照されなくなった `import`（ヘッダだけが参照していたもの）は `ksn fmt` が削除する。どこからも参照されない `import` は意味の誤り（E1020）なので削除せず、`check` が報告する。`fmt --check` と `check` は非正規形を同じ誤り（E0020）として報告する。
- 解決順（ヘッダ・本体で同じ）: 名前 `a.b.c` の先頭成分 `a` を、(1) 関数の局所束縛（本体の変数・引数。一致すれば局所の値の参照で、モジュールの参照にはならない）、(2) ジェネリクス引数（ヘッダ）、(3) `import` の末尾名（`import app.net` の `net`。一致すれば `app.net` に展開）、(4) それ以外はFQNとして、の順に調べる。プレリュード名（4.2）は1成分の名前で、モジュール名と衝突しない。`import` の末尾名と同名の局所束縛はシャドーイング（E1021、4.1）、末尾名が衝突する2つの `import` はE1111（`import` の時点で拒否）なので、同じ名前がヘッダと本体で別の定義に解決されることはない。ヘッダの短縮形は、そのファイルの `import` に先頭成分がなければ未定義の型（E1102）。
- `import` 行はファイル先頭にまとめ、辞書順に並べる。

### 3.4 行頭キーワード

`fn` `type` `enum` `trait` `impl` `const` `static` `extern` `test` `end` `import` のみ。1ファイル=1モジュールなので `mod` は廃止。

### 3.5 拡張子と `unsafe` の許可

- 人がコメントを書く形式は `.ksnr`（Rust の部分集合の入力言語。設計は `docs/design/設計_入力言語と拡張子.md`）。`.ksnr` を写し直して `ksn fix`・`ksn fmt` をかけた結果が `.ksn` とバイト一致することを `tests/ksnr_roundtrip.py --strict` が確かめる（リポジトリの `.ksnh` はすべて `.ksnr` に移した）。以下の `.ksnh` の説明は旧来の形で、非推奨であり、`.ksnr` を配る版の次の版で `ksn strip`・`ksn sync` とともに廃止する。
- ソースの拡張子は `.ksn`（段 2 までは `.ksnl`）と `.ksnh`（`h` は human）。`.ksn` はコメントを持たない正規形で、LLM はこれだけを書く。`.ksnh` は `.ksn` にコメントの行（`//`・`///`）だけを足したもの。人は `.ksnh` を書き、`ksn strip`（`ksn fmt` も）が先頭の非空白が `//` の行を消して横の `.ksn` を作る（ファイル先頭のコメントの塊の直後の空行 1 行も一緒に消す）。`src/x.ksnh` と `src/x.ksn` は同じ場所に並べて両方コミットする。`.ksnh` があるモジュールでは `.ksnh` が正で、`ksn check` は `.ksnh` の `strip` が `.ksn` とバイト一致するかを確かめる（不一致・`.ksn` なしはE9050）。`.ksn` にコメントを書くとE0059。診断は `.ksnh` の行で表示し、`--json` は `file`・`line` が `.ksn`、`ksnh_line` が `.ksnh` の行。配る・`hash` の対象・`ksn vendor` が複製するのは `.ksn` だけで、依存の `.ksnh` は読まず、E9050 の検査もしない（`ksn publish` は根のパッケージの `.ksnh` が `.ksn` と一致するかを確かめ、配る・`hash` の対象には `.ksn` だけを使う。公開するライブラリ・パッケージは `.ksn` だけを持ち、`.ksnh` は作者のリポジトリに残す）。`.ksnh` が無いモジュールは `.ksn` だけ。旧拡張子 `.ksnl` のファイルが根のパッケージの `src/`・`tests/` に残っているとE9049（同じモジュールの `.ksn` もあるときも）。`ksn fix` が `.ksnl` を `.ksn` に改名する（中身は変えない。`.ksn` の双子があるものは改名せず、どちらかを消す）。依存の `.ksnl` は読まず、`.ksnl` だけの依存はE9049で依存の作者の再公開を案内する。LLM が `.ksn` を変えたあとは `ksn sync [モジュール]` が、人の `.ksnh` のコメントを定義の FQN と本体の文に結び付けて新しい `.ksn` の上に付け直す（消えた文・定義のコメントは 1 件ずつ出して `.ksnh` を書かない。`--drop-lost` で捨て、`--keep-lost` で `// LOST (消えた <FQN>): ...` として定義の直前に残す。人も同じ定義を変えていれば衝突として止め、`--take ksnh|ksn` で選ぶ）。層（高級・低級）の区別はない。 <!-- ksnl-keep -->
- `unsafe`・FFI（`extern`）・syscall・生ポインタ・アロケータ直接操作を使えるのは、`kasane.toml` の `[unsafe] modules`（8.1）に列挙したモジュールだけ。列挙は完全一致、または `a.b` が `a.b.c` を含む接頭辞一致。許可のないモジュールでの使用はE5001。`unsafe` ブロックの書き方は `unsafe "名前" "理由" { ... }`（5.4）。
- 目的は「危険なコードの所在を、`kasane.toml` の1か所で監査できること」。依存パッケージが自分の `[unsafe] modules` に挙げた許可は、それだけでは効かない: 根の `kasane.toml` の `[trusted]` が依存名・項目 `unsafe`・今の面の hash（依存の `[unsafe] modules` の文面とそのモジュールのソース）で認めたときだけ効く。依存の `extern` の宣言はさらに項目 `link`（extern のヘッダと `link` 名の面）の承認が要る。根の `[trusted]` に行が無い依存は、root の持ち物の枠 `/etc/ksn/policy.toml` が根と依存の効果と依存の面の hash をすべて覆うときも承認済みになる（G3、8.1.3）。`[trusted]` にも枠にも認められない（行が無い・承認待ちの `{}`）ときはE5001、承認の後に面が変わればE9063（8.1）。枠に `approvals = "root"` があるときは、門に掛かる承認は `sudo ksn approve` が書く root の持ち物の記録に置く（G4、8.1.4）。
- 効いている `unsafe`・`link` の許可か `[native]` を持つパッケージ（根も依存も。`core` / `alloc` / `std` を除く）は全権のパッケージで、`ksn check` は 1 行の要約（`note: full power (…)`。全権の依存を推移的に経由するパッケージも示す）を出し、`ksn unsafe` も示す。印は表示と承認の門（8.1）にだけ使い、`ksn check` の合否は変えない。
- `core` / `alloc` / `std`（同梱パッケージ、8.2）は暗黙に許可される。
- 許可は参照の規則ではない: 許可モジュールの定義は、他のどのモジュールからも通常どおり参照できる。ヘッダの `uses` / `panics` が覆う責任は関数側が負う（3.8）。
- 1ファイル=1モジュールなので、同一モジュールに複数のファイルは作れない（重複はエラー）。

### 3.6 モジュールとFQN

- ソースルートは `src/`。モジュール名 `a.b` に対応するファイルは `src/a/b.ksn`。モジュール `a` のファイル `src/a.ksn` は、同名ディレクトリ `src/a/` と共存できる。ファイル名（拡張子を除く）は `snake_case` の識別子で、予約語であってはならない（基本型名は許す。3.7）。
- パッケージ名は最上位コンポーネントと一致させる（パッケージ `app` のモジュールはすべて `app` または `app.` で始まる）。
- 名前 `core` / `alloc` / `std`（標準ライブラリ）と `ksn`（処理系が生成する補助の鍵 `ksn.thr.*` などの名前空間）は予約する。パッケージ名・依存名に使うとE9004、パッケージの定義のFQNやモジュールの道（`src/ksn/` など）がこれらで始まるとE1001（`test` / `impl` も同じ）。
- `src/` のモジュール名の第2成分に `tests` は使えない（`app.tests` と `app.tests.*` は `tests/` の統合テスト用に予約。3.2。違反はE1121）。
- ファイル内の全定義のFQNは、モジュール名で始まる（3.2）。
- FQNの区切りは `.`。コンポーネントはASCIIの識別子（3.7）。
- 循環は禁止（エラー）。循環の判定は、`import`、本体のFQN参照、定義ヘッダ内のFQN参照のすべてをモジュール間の辺として行う（プレリュード名（4.2）の参照と、基本型の所属モジュール（`core.num` / `core.bool` / `core.char` / `core.str` / `core.slice` / `core.array`）へのメソッド解決は辺に数えない）。モジュールをまたぐ相互再帰はできない（同一モジュール内のみ）。
- `entry` は `kasane.toml` の `[package] entry`（8.1）で指定する、自パッケージ内の関数FQN（例 `app.main`。ファイルは `src/app.ksn`）。省略時はライブラリで、`ksn run` はE9030。`ksn new` は `entry = "<名前>.main"` を生成する。入口の戻り値は `()` か `Result<(), E>` だけ（ほかはE4016。`Err(e)` は stderr に `Error: <e の Debug 表示>` を出して終了コード 1）。

### 3.7 字句

- UTF-8（BOMなし。不正なUTF-8はE0007、BOMはE0004）、改行はLFのみ。タブ・行末空白・ファイル末尾の余分な空行は禁止。ファイルは末尾LF1つで終わる。
- 行長上限は100文字（Unicodeスカラ値の数）。超過した行は E0055（101 文字目の列を指す）。ただし (a) インデントを除く行頭が行頭キーワード（`fn` `type` `enum` `trait` `impl` `const` `static` `extern` `test` `import` `end`）の行（トレイト本体のシグネチャ行を含む）、(b) 文字列リテラルを含む行（折り返しで解消できない単一トークンによる超過）は対象外。(a) にはクロージャ式の `fn(...)` で始まる行も含む（パラメータ列は折り返さないため）。
- コメントは `//` で始まる独立行のみ（行末コメントとブロックコメントはない）。コメントは `.ksnr`（旧来は `.ksnh`）にだけ書ける（3.5）。`.ksn` に置くとE0059。
- 1行の中のトークンの間隔は表で決まり、`ksn fmt` が直し、`ksn check` は違えば E0020 にする（行頭の字下げは4スペース単位で別）。間隔は 0 か 1 だけ。上から最初に当たる規則を使う: (1) 次が `)` `]` `,` `;` `?` `.` `::` `:` なら 0、(2) 前が `(` `[` `.` `::`・前置演算子（`&` `*` `-` `!`。`&mut` `*const` の `mut` `const` も含む）・型引数の `<` なら 0、(3) 次が型引数の `<` `>` なら 0、(4) `{` と `}` が隣り合えば 0、その他の `{` の後ろ・`}` の前・`{` の前は 1、(5) 次が `(` `[` のとき、前が呼び出し・添字の頭（名前・`)` `]` `?`・型引数を閉じる `>`・`self` `Self`・`impl[`）なら 0、`fn(`（クロージャ）も 0、それ以外（予約語・`,`・二項演算子・`derive [` `capture [` `requires` の後ろ）は 1、(6) それ以外はすべて 1（二項演算子と `->` `=>` `=` の両側、語と語の間）。`-` `*` `&` が前置か二項かは、直前が値で終わるか（名前・リテラル・`)` `]` `}` `?` `self` など）で決まり、`<` が型引数なのは直前が型名（小文字を含む UpperCamelCase）か `::` のときだけ（式の中の `<` は比較）。`- 1i32`（`-` と数字の間の空白）は前置演算子と数字が離れた形なので、`-1i32` に直す。
- 識別子はASCII。関数・変数・モジュール・フィールドは `snake_case`（先頭に `_` を1つ付けてよい。4.6の未使用の印）、型・トレイト・バリアントは `UpperCamelCase`、`const` / `static` は `SCREAMING_SNAKE_CASE`（大文字・数字・`_` のみ。`_` は必須ではない）。命名規約違反はエラー。予約語は定義名・束縛名に使えない。ただしFQNの途中成分・モジュール名・ファイル名には基本型名（`str` を含む）を許し、`blanket` はFQNの途中成分にのみ許す（`core.num.i32.checked_add`、`src/core/bool.ksn`）。`self` は引数名と式の位置、`Self` は型の位置でのみ使える。`UpperCamelCase` は連続する大文字2文字以上を含まない（`HttpServer`）。数字は直前の語に付ける（`UpperCamelCase` も `snake_case` も、語は英字で始まる。`foo2` は可、`foo_2` は不可）。
- 整数リテラル: `1_000` `0xff` `0b1010` `0o17`、型接尾辞（`10u8`）。接尾辞がなく文脈から型が決まらなければエラー。16進数字と `0x` 等は小文字のみ許す（大文字はE0002。`ksn fmt` は書き換えない）。数字区切り `_` は、10進で3桁、16進・2進・8進で4桁または2桁ごと（1つのリテラル内ではグループ幅を統一。最上位のグループのみ短くてよい）の位置にのみ置け、先頭・末尾・連続は不可。区切りの有無は任意だが、10 進で 5 桁以上は `ksn fmt` が 3 桁ごとの `_` を入れる（`100_000u32`）。進数・型接尾辞・エスケープの選択は書き換えない（原則5の例外）。浮動小数リテラルに `_` は使えない。
- 符号付き整数型のリテラルは先頭に `-` を付けられる（`-1` `-0x10i32`）。これはリテラルトークンの一部であり演算子ではなく、`-` と数字の間に空白は置けない。符号なし型への負リテラルはエラー。
- 浮動小数: `1.0` `1e-3`（`1.` や `.5` は不可）、接尾辞 `f32` / `f64`。接尾辞がなく文脈から決まらなければエラー。
- 文字列は `"..."`、`char` は `'a'`。エスケープは `\n` `\t` `\r` `\\` `\0`、`char` では `\'`、文字列では `\"`、`\xHH`、`\u{H...}`。`\xHH` は通常の文字列・`char` では `00`〜`7F`、`b"..."` と `b'..'`（u8）では `00`〜`FF`。`\u{...}` は1〜6桁の16進で、サロゲートは不可。バイト列は `b"..."`。
- 文字・エスケープの書き方は1通り（原則5。G38）。(1) ソースのどこにも（文字列・文字・コメント・`///` の中でも）そのままの形では書けない文字がある（E0004）: 表示の向きを変える文字（U+202A–202E、U+2066–2069、U+200E、U+200F、U+061C）、見えない・制御の文字（LF・タブ・CR 以外の Cc（タブと CR は別の規則で禁止）、Cf、Zl、Zp、Co、Cn、途中のBOMを含む U+FEFF）、何も描かない詰め物と異体字セレクタ（ハングルの埋め字 U+115F・U+1160・U+3164・U+FFA0、点字の空白 U+2800、U+034F、U+17B4・U+17B5、U+180B–180D、U+FE00–FE0D、U+E0100–E01EF。絵文字の提示選択子 U+FE0E・U+FE0F は書ける）、ASCII 以外の空白（Zs）。リテラルで要るときは `\u{202e}` と書く。(2) 文字列・`char` のエスケープは、構文上要る `\\`・文字列の `\"`・`char` の `\'`、名前のある `\n` `\t` `\r` `\0`、(1) の文字を表す `\u{..}`（16進は小文字・先頭の0なし）だけ。印字できる文字はそのまま書く（`"\x41"`・`"\u{41}"`・`"\u{3042}"` は E0005。`ksn fix` で直る）。通常の文字列・`char` に `\xHH` はなく、`\xHH` は `b".."` / `b'..'` の印字できないバイト（0x00〜0x1f のうち名前のないもの、0x7f〜0xff）だけに書く（小文字の16進）。(3) 文字列・コメントはUnicodeの正規化形NFC（E0006。`ksn fix` で直る）。`ksn doc` と `ksn get` などの表示は、(1) の文字を `<U+202E>` の形で出す。
- 予約語: 行頭キーワードに加え `let` `mut` `if` `else` `match` `loop` `while` `for` `in` `break` `continue` `return` `true` `false` `self` `Self` `pub` `uses` `panics` `unsafe` `move` `with` `dyn` `blanket` `const` `never` `may` と基本型名（4.5）。`stack` `depth` `impls` `derive` `linear` `layout` `requires` `capture` `link` `close` `is` はヘッダ・クロージャ・`extern`・`with` 式（4.4）・比較の位置（`式 is パターン`。4.1）でのみ特別な意味を持つ文脈キーワードで、識別子（変数・引数・フィールド名）としても使える。将来用の予約: `async` `await` `where` `ref` `as`。

### 3.8 外部関数と生ポインタ（`unsafe` 許可モジュールのみ）

- 外部関数宣言は1行: `extern app.sys.getpid() -> i32 link "c:getpid"`。C ABIのみ。呼び出しは `unsafe` ブロック内でのみ可能。
- 外部関数の効果の欄: 戻り値の型の後、`link` の前に `uses [..] panics ..` を書く（`extern app.sys.now(out: *mut i64) -> i64 uses [time.wall] panics never link "c:time"`）。欄を書いた extern は、C の側が何をするかの申告として普通の関数と同じく扱い、呼び出し元の `uses`・`panics` はこの宣言を覆わなければならない（E4001・E4002。宣言と本体の完全一致（E4025）もこの宣言から求める）。欄は必須で、欄の無い extern は E4034（`ksn fix` は葉を選べないので埋めない。例外は処理系の panic の入口 `core.panic.rt_panic` だけ）。依存の extern に欄を書くと lock と `[trusted]` の承認が要る。
- `link` は `"<ライブラリ>:記号"` と書く（区切りは最後の `:`）。ライブラリは論理名 `c`（libc）・`m`（libm）か、宣言したパッケージの `kasane.toml` の `[native]` に挙げた名前（`static` のアーカイブ `native/libfoo.a` なら `foo`、`dynamic` の名前）だけ。ライブラリの無い `link "記号"` はE1031、パス（`./libfoo.so`・`/usr/lib/..`）・ファイル名（`libc.so.6`・`libfoo.so`）・`[native]` に無い名前はE1032。例外は wasm32 の `env:`（JS の import。7.2）と Windows の `msvcrt`、および標準ライブラリのファイル。記号が `ksn_rt_` で始まる `link` は処理系専用でE1030（ライブラリを添えても同じ）。`link` を省いた形は、記号が FQN の末尾名の、ライブラリの無い extern である。
- `extern` の関数と `core.ptr` の関数は値として扱わない。呼び出しの関数位置（`t.getpid()`）にしか書けず、値としての参照（`let f = t.getpid`、フィールドへの代入、引数・戻り値・クロージャの捕捉、`if let` の束縛）は `unsafe` の中でも外でもE5003（2026-11-15 の決定。9 章）。C へ渡すコールバックは、Kasane の関数かクロージャ式を実引数に書くので（下記）対象外。
- 生ポインタ `*const T` / `*mut T` は `unsafe` 許可モジュール（3.5）のみで使え、デリファレンスとポインタ算術は `unsafe` ブロック内に限る。
- `unsafe` ブロック内の外部呼び出し・生ポインタ操作の副作用とpanicは、囲む関数のヘッダの `uses` / `panics` が覆う責任を関数側が負う（ヘッダが唯一の正）。したがって `unsafe` 許可モジュールの関数は `uses [io.fs.read, io.fs.write]` 等を宣言でき、他のモジュールからも呼べる。`ffi` という副作用名はない。`unsafe fn` もない。
- 生ポインタの生成・変換・読み書きは `core.ptr`（`add` `add_const` `as_const` `as_mut` `cast` `cast_const` `from_mut` `from_ref` `is_null` `null_mut` `read` `write`）で行い、呼び出しは `unsafe` ブロック内のみ。`add_const` と `cast_const` は `*const` を受けて `*const` を返す `add` / `cast` の版で、`*const` を `*mut` に渡せない規則 (`add` / `cast` に `*const` を渡すとE2023) の中で const のまま加算・変換するために使う。整数との相互変換はない。`*const` → `*mut`（`as_mut`）は `unsafe` 許可モジュールの `unsafe` 内のみで、データ競合の責任は `Send` / `Sync` の手動 `impl` で表明する。内部可変性を持つ型は、生ポインタを持つ（自動導出で `Send` / `Sync` でなくなる）か、`Send` / `Sync` の手動 `impl` で条件を明示する。`core.sync` のアトミック型は整数フィールドのみで自動的に `Send` + `Sync` となる唯一の例外（組み込みの内部可変性）で、3.2の `static` に置ける。null の生ポインタへの `core.ptr.read` / `write` は、どの実行系でも `panic: core.ptr.read: null pointer dereference`（終了コード101）で止まる。
- ライブラリの引き方: `c`・`m` と `static` の名前の記号はリンク時に解決する（ネイティブ生成）。`dynamic` の名前（例 `[native] dynamic = ["foo"]`・`search = ["lib"]` に対する `link "foo:記号"`）は、`search` の下の共有ライブラリ（`libfoo.so`。無ければ OS の探索規則）を実行時に `dlopen`（Windows は `LoadLibraryA`）で開き、記号を `dlsym`（`GetProcAddress`）で引いて呼ぶ。解決は最初の呼び出しで行い（`ksn check` は読み込まない）、結果は覚える。読み込めない・シンボルがないときは panic と同じ扱い: `panic: cannot load the shared library ...`（または `symbol ... was not found in ...`）を標準エラーに出して終了コード101。VM（`ksn run` / `ksn test` の既定）は `c`・`m` と `static` の名前の記号をホストのプロセスと `[native] dynamic` のライブラリから引く（別のライブラリの同じ名前の記号に解決することは止めない）。Windows の `LoadLibrary` は実装済みだが未検証。
- リンクする C のライブラリは `kasane.toml` の `[native]` で指定する（8.1。`static` は静的アーカイブのパス、`dynamic` は `-l` のライブラリ名、`search` はリンク時と実行時の探索先のディレクトリ。相対パスはパッケージのルートから。未知のキーはE9007、形の誤りはE9012）。`[native]` を持つパッケージは `[unsafe]` に `native = true` を書く（無ければE9024）。ネイティブ生成（`ksn build`・`ksn test --both` の LLVM 側）が実物をリンクする（`--emit-llvm` はリンクしない）。ELF では `[native]` のライブラリを `--as-needed` でつなぐので、実行時に引くだけのライブラリは起動に要らない。アーカイブは参照する側より後ろに、`-L` は前に置く。wasm32 は C のライブラリを持てないので `[native]` が有ればE9040。VM は `static` のアーカイブを読めないので、見つからないシンボルの診断で `ksn build` を案内する。依存パッケージの `[native]` は、依存自身の `native = true` に加えて根の `kasane.toml` の `[trusted]` の項目 `native` の hash が今の面と一致するとき（または枠が覆うとき。G3、8.1.3）だけ受け（無い・承認待ち・失効はE9024）、受けてもリンクには使わない（リンクの追加は利用者の明示のままでいる）。`git`・`registry` の依存は `[native] static` の静的アーカイブを持てず、読み込みでE9024になる（C のライブラリは自分で作って根の `[native] static` に書く。`path` の依存の `static` は受けて記録する）。`kasane.lock` に記録して比べる（足された・消えたはE9060 / E9062）。`dynamic` のライブラリを実行時に `search` の外から探すには、共にインストールするか `LD_LIBRARY_PATH` など環境の側の用意が要る（rpath は足さない）。
- コールバック（C が Kasane を呼ぶ）: `extern` の引数に関数型 `fn(*const i32, *const i32) -> i32 uses [] panics never` を書けて、実引数には Kasane の関数（ジェネリクスなし。`app.compare`）か `capture []` のクロージャ式を渡す。C には、その関数の C ABI の入口が関数ポインタとして渡る。C の境界を越える関数型は `uses [] panics never` に限る: C は副作用も panic も運べないため、`extern` のヘッダに書く関数型の効果が違えばE5004、渡す関数・クロージャが `uses [] panics never`（推論した効果を含む）でなければE5005。コールバックの引数・戻り値は整数・浮動小数・`bool`・`char`・生ポインタ・`()` と、`layout c` の構造体を値で渡す（x86_64 System V AMD64 の INTEGER / SSE / MEMORY の分類に従う。VM は x86_64 Linux と Windows x64 で対応し、他のホストでは実行時に名前つきのエラー）。ユーザーデータ（`void *`）は、生ポインタ引数をそのまま通す: C の API が `void *user` を受け渡すなら、`extern` とコールバックの両方で、指す型を書いた同じ生ポインタ型（`*mut app.Acc`）を宣言する（`void *` と `T *` は C ABI で同一）。呼び出し側は `core.ptr.from_mut(&mut acc)` で渡し、コールバックは `core.ptr.read` / `write` で状態を更新する。ユーザーデータのない API（`qsort`）はコールバックだけで足りる。コールバックの中では panic しない（`panics never`）ので、アンワインドが C のフレームを越えることはない。スタックオーバーフロー（5.2）は `panics never` の保証の対象外で、C のフレームを越えて巻き戻さずにプロセスを止める（VM は終了コード102と `stack overflow`）。
- キャプチャを持つクロージャを C のコールバックに渡すには `core.ffi.trampoline`（`closure: &mut F` を受け、`(fn(*mut (), A) -> R uses [] panics never, *mut ())` を返す）を使う。`extern` の関数型の引数に渡せるのは `capture []` のクロージャかプレーンな `fn` で、キャプチャありのクロージャはそのまま渡せない（E5005）。戻り値の関数ポインタを C のコールバックに、`*mut ()` を C の `void *user` に渡す。ユーザデータポインタの寿命は C への `extern` 呼び出しの間だけで、C が呼び出しから戻った後も保持・参照してはいけない。
- 配列・スライス・`Vec` への `core.ptr.from_mut` / `from_ref` は、先頭の要素を指す `*mut T` / `*const T` を作る（C に配列を渡す形）。C の呼び出しの後、C が書いた内容は元の値に見える。
- C互換配置の型は `type` ヘッダに `layout c` を付ける（`enum` やジェネリクスは不可、E5006）。配置は対象の C ABI の規則そのもの: フィールドは宣言順に、それぞれの自然な境界（大きさと同じ。`i8` / `u8` / `bool` は1、`i16` / `u16` は2、`i32` / `u32` / `f32` / `char` は4、`i64` / `u64` / `isize` / `usize` / `f64` / 生ポインタ / 関数型は8）に置き、間は詰め物で埋め、全体の大きさは最大の境界の倍数に切り上げる。フィールドは、これらのスカラー・入れ子の `layout c` の構造体・固定長配列 `[T; N]`（要素は C の型）に限る（E5006）。空の構造体はない（C にないため）。`layout c` でない型は配置が未規定で、`extern` の引数・戻り値に使えない（E5007）。`extern` の引数・戻り値に使えるのは、整数・浮動小数・`bool`・`char`・生ポインタ・関数型・`layout c` の構造体（値渡し・値返し）で、配列は値で渡せない（ポインタを使う）。`i128` / `u128` も使えない（E5007）。
- 構造体の値渡しは、対象の C ABI の分類に従う。x86_64 の System V AMD64 では、16 バイト以下の構造体は 8 バイトごとに INTEGER（整数・ポインタを含む）か SSE（`f32` / `f64` だけ）に分類してレジスタ（GP 6本・XMM 8本）で渡し、足りなければ構造体全体を引数領域（スタック）で渡す。16 バイトを超える構造体は MEMORY（引数領域へコピー）で、値返しは戻り先のアドレスを隠し引数に取る。ポインタ渡し（`*mut T`）はアドレスだけを渡す。ネイティブ生成は x86_64 System V・AArch64（AAPCS64）・Windows x64・Apple arm64 の規則で構造体を渡す（clang が同じ C の構造体に作る形）。VM は構造体の値渡し・値返しを x86_64 Linux と Windows x64（Win64 ABI）で対応し、AArch64 Linux では整数・ポインタ・浮動小数のスカラーの `extern` だけを呼べる（構造体は名前つきの実行時エラー）。`extern` のコールバック（Kasane の関数を C へ渡す）は VM で x86_64 Linux と Windows x64 だけ。Windows のホストは wine の上で試すだけで、実機では確かめていない。
- 引数の数に上限はない: 整数・ポインタ・`bool` は GP レジスタ、`f32` / `f64` は XMM レジスタに振り分け、あふれた分はスタックで渡す（VM も x86_64 Linux で同じ規則の呼び出しを自前で行い、6 個・8 個の制限はない）。x86_64 Linux・AArch64 Linux・Windows x64 以外の VM は、整数・ポインタ・浮動小数の 6 個まで（超える呼び出しは、名前つきの実行時エラー）。コールバックが受けるのは整数・ポインタ 6 個、浮動小数 8 個まで（VM）で、VM が同時に持てる異なるコールバックは 1,024 個まで。

## 4. 型とメモリ

### 4.1 基本

- 借用検査はRust 2021相当のNLL（2相借用・再借用・部分moveを含む）に従う。ライフタイム宣言は型パラメータ列の先頭に置く: `fn app.util.pick['a, T](x: &'a T, y: &T) -> &'a T uses [] panics never`。省略できるのは、(a) 戻り値の参照に対し引数の参照がちょうど1つ、(b) 第1引数が `self: &...` / `&mut ...` で戻り値の参照が `self` に由来、の2つだけ。(a)(b) に該当する場合は省略が正規形で、明示するとE3021。それ以外はヘッダで明示必須。`dyn` の既定ライフタイムは省略不可（`'static` も明示）。`type` / `enum` のフィールド・バリアントのペイロードに参照（と参照を含む型）は置けない（参照は二級の値。下の「参照は二級の値」、E3060。`&'static T` だけは領域を持たないので置ける）。ヘッダの入力位置の型パス（`&mut core.fmt.Formatter` など）は、ライフタイム引数を全て省略でき、それぞれ独立の新しいライフタイムとみなす（出力位置は明示必須）。入力位置に1回だけ現れるライフタイム引数は省略が正規形で（出力も省略するなら入力も省略する: `fn app.u.get(p: &app.u.P) -> &str`）、宣言して明示するとE3021（出力にも現れるとき、または入力位置に2回以上現れて入力どうしを結ぶとき（`fn app.util.keep['a](slot: &mut Option<&'a T>, x: &'a T) -> ()`）は宣言して明示する。結んだ入力の借用は呼び出しの所で `&mut` の受け手に移る）。この省略規則は `fn` ヘッダにのみ適用し、`impl` 行の対象型のライフタイム引数は省略せず `impl['a, ..]` で宣言して明示する。`Fn*` 境界の引数タプル内の `&T`（`core.ops.Fn<(&T,), bool, E, P>`）は、呼び出しごとの任意のライフタイムを取るものとみなす。省略した入力の領域の規則（E3010）: ヘッダの入力位置で省略した参照（`x: &T`・`x: Option<&T>`・`x: & &T` の内側など）は、呼び出しごとに新しい、互いに無関係な領域を持つ。この領域の借用は、(1) 省略した出力の参照へは、入力の参照がちょうど 1 つのとき（または `&self` のとき `self` の領域が）だけ流れる。(2) 名前付きのライフタイムや `'static` の出力には、返す・`Some` / タプル / 構造体に包む・参照を外す（`*x`）・`match` / `if let` / `for` / 分解で取り出す・クロージャ経由で返す、のどの形でも流れない。(3) 別の入力の指す先（`&mut` 引数の欄・要素・`*out`）へ、名前付きのライフタイムを共有せずに保存することもできない。保存・転送の組は、呼び出し先のヘッダの領域の関係（同じ名前のライフタイム、共有する型パラメータ）だけで決める。領域が読めない（決まらない）ときは、借用が流れるものとして扱う（安全側）。
- 参照は二級の値（E3060）。参照を運ぶ型 (`&T` / `&mut T`（`'static` を除く）、ライフタイム引数を持つ標準の型 `core.slice.Iter<'a, T>` `core.str.Chars<'a>` `core.str.Split<'a, 'b>` `alloc.collections.HashMapIter<'a, K, V>` `alloc.collections.BtreeMapIter<'a, K, V>` `alloc.collections.HashSetIter<'a, T>` `std.sync.MutexGuard<'a, T>`、それらを含む `Option` / `Result` / タプル / 配列 / スライス、参照を取り込んだクロージャ) は、引数・戻り値・局所の束縛にだけ置ける。次はE3060: (1) `type` / `enum` の宣言にライフタイム引数（`type app.v.View['a]`）を置く、またはフィールド・バリアントのペイロードの型が参照を運ぶ型（`Option<&T>` も）。(2) 標準の容れ物・共有・送受信の型（`alloc.vec.Vec` `alloc.collections.*`（`HashMap` `BtreeMap` `HashSet` `VecDeque` `MapEntry`）`alloc.boxed.Box` `alloc.raw.Buf` `alloc.arena.Arena` `alloc.arena.Handle` `std.sync.Mutex` `std.sync.RwLock` `std.sync.Sender` `std.sync.Receiver` `std.sync.SendError` `std.thread.JoinHandle` `std.task.Task`）と、利用者の総称の `type` / `enum` の型引数に、参照を運ぶ型を入れる（ヘッダ・`let` の注釈・式中の型引数・推論で決まった型のすべて。`Vec<&'a T>` も不可）。(3) 参照を取り込んだクロージャ（`capture [&x]` / `[&mut x]`、参照の値の `move`）を、フィールド・容れ物・チャネルに入れる、`spawn` する。(4) `impl` 行のトレイトの型引数に参照を運ぶ型を置く（`impl core.iter.Iterator<&u64, ..> for X` はE3060）。`&'static T`（`'static` を明示した参照）は領域を持たないので例外で、欄・容れ物の型引数にも置ける（推論で決まった容れ物の型引数の参照は、文字列リテラルだけを入れると示せるときに限り `'static` とみなし、それ以外は注釈 `Vec<&'static str, A>` か所有する値を要求する）。許すのは、参照を引数で受ける、戻り値で返す（省略の規則か `['a]` で引数に結ぶ）、局所の変数に参照・`Option<&T>`・`Result<&T, E>`・タプルを持つ、総称の関数の型引数に参照を入れる（`t.id(&x)`）。参照を持つ構造（パーサが入力の文字列を指す、など）は、位置の添字を持ち、元のデータを引数で渡す形に書く。
- null、例外、暗黙の型変換は存在しない。シャドーイングも存在しない: 関数（クロージャ本体を含む）内で、その時点で可視の束縛・引数・importされたモジュールの末尾名と同じ名前を宣言するとエラー（互いに見えない兄弟スコープでの同名は許可）。
- 変数は宣言時に初期化。可変は `mut` 明示。
- ヒープ確保はアロケータを引数または型で明示し、確保は常に `Result` を返す（確保失敗でpanicしない）。確保は副作用 `alloc`、解放は副作用ではない（5.1）。
- 整数には `+ - * / %` と単項 `-` の演算子がある。両辺は同じ整数型で、オーバーフロー・ゼロ除算・符号なし型の符号反転はpanicする（`panics may` を伴う。`panics never` の関数と、`panics P`（panic 変数）の関数の本体では使えず、E4004。4.3）。ただし正の整数リテラルで割る `/` `%`（`x / 2u32`・`x % 8usize`）はゼロ除算もオーバーフローも起きないので panic せず、`panics never` でも書ける（0・変数・const 項目の除数は E4004）。挙動を選ぶときは `a.checked_add(b)` / `a.wrapping_add(b)` / `a.saturating_add(b)` 形式のメソッドを使う（`checked_*` は `Option`、`wrapping_*` / `saturating_*` は値を返す）。符号反転のメソッドは `checked_neg` / `wrapping_neg` / `saturating_neg`。除算は0方向への切り捨て。符号付きの `MIN / -1` と `MIN % -1` はオーバーフロー（panic。`checked_div` / `checked_rem` は `None`）。比較・ビット演算（`& | ^ !`）は演算子で書ける。シフトは `checked_shl` / `wrapping_shl` / `checked_shr` / `wrapping_shr` メソッドで、`checked_` は量が型幅以上なら `None`、`wrapping_` は量を型幅で剰余して適用する。浮動小数には `+ - * /` と単項 `-` がある（panicしない）（`%` はなく `rem` メソッド）。
- 添字 `a[i]` の対象は配列 `[T; N]` とスライス `[T]` のみ（添字は `usize`）。添字は範囲外でpanicするため `panics may` を伴う。`panics never` が必要な場所では `a.get(i)`（`Option` を返す）を使う。範囲構文 `..` はなく、`core.iter.range(a, b)`（半開区間）と `a.sub(i, j)`（`Option<&[T]>`）を使う。
- `match` の腕は改行で区切り、腕の末尾に `,` は付けない。腕の末尾の `,` は E0049 (`ksn fix` と同じ消し方で `ksn fmt` が消す。腕の本体が複数行になる `=> {` のブロックや呼び出しの引数の末尾の `,` も腕の末尾と見る。引数リスト・タプル・配列の中の `,` は関係しない)。
- `match` は網羅必須。`_` が使えるのは整数型・`char`・`&str`・浮動小数のスクラティニーに限る。`enum` と `bool` に `_` と束縛だけの腕（`x => ..`）は使えず（E2021）、全バリアントを列挙する。 網羅の判定は入れ子のパターン（`Some(None)`・列挙子のペイロードのリテラル・タプル）も列ごとに分解して行い、整数・`char`・`&str` のリテラルだけの `match` は `_` か束縛の腕がなければ網羅していない（E2021）。前の腕に覆われて到達しない腕（`_` の後の腕、同じパターンの重複）はE2052。
- 1 つの形だけを見るには `if let` と `is` を使う（`enum` に `_` を使えないままにするための構文で、`match` の全列挙の強制は変えない）。
  - `if let パターン = 式 { .. } [else { .. } | else if ..]` は `match 式 { パターン => { .. }, 他の全部 => else側 }` と同じ規則で検査・実行する（`else` を省くと `else` 側は空のブロック `()`）。パターンで束縛した名前の型・借用・move は `match` の 1 腕と同じで、`then` の中だけで見える。「他の全部」の腕は構文が作るので、`enum` / `bool` でも E2021 にならない。スクラティニーが線形な値（または線形な値を含み、パターンが取り出さない部分）なら、`else` 側（`else` がなければ暗黙の空の `else`）でその値を捨てることになり、`match` の `_` と同じく E3003。
  - `式 is パターン` は `bool` を返す。`match 式 { パターン => true, 他の全部 => false }` と同じ。パターンは名前を束縛できない（束縛したい部分は `_`。構文エラー E0002）。優先順位は比較演算子と同じ非結合で、`a is P && b is Q`・`!(a is P)` と書く。`is` は文脈キーワードで、変数名にも使える。線形な値の `_` で受ける部分は `match` と同じく E3003。
  - `Option` / `Result` の形の判定もこの 2 つで書く。値を使うなら `if let Some(x) = o { .. }`、判定だけなら `o is Some(_)`（`is None`・`is Ok(_)`・`is Err(_)` も同じ）。`o.is_some()` / `is_none()` / `is_ok()` / `is_err()` と `o == None` / `o != None` は E2055 で、`ksn fix` が `is` の形に直す。
- `?` は `Result<T, E1>` の式を `Result<U, E2>` を返す関数（クロージャ）で使うとき、(a) `E1` と `E2` が同じ型ならそのまま返し、(b) 異なるときは、`E2` が `derive [From]`（4.3）を宣言した `enum` で、ペイロードがちょうど 1 つでその型が `E1` と一致するバリアント `V` をちょうど 1 つ持つときに限り、エラーを `E2.V(err)` に包んで返す。どちらでもなければE2020（診断は「`derive [From]` の `enum` に `V(E1)` を足す、または `map_err` を書く」の両方を示す）。`E1` を運ぶバリアントが 2 つ以上あるときはE2049（診断はバリアント名を挙げる。曖昧さは黙って解決しない）。変換は 1 段のみ（`E1` を直接運ぶバリアントだけを引く。連鎖・逆向き・恒等変換はなく、型引数を持つ `enum` も対象外）。`E1` の中身を一部だけ残す、複数の `E1` を 1 つのバリアントにまとめるといった自由な変換は、呼び出し側または補助関数で `map_err` を書く。`?` の戻り値型はクロージャ内では当該クロージャの戻り値型。`Option` の `?` に変換はなく、`Option` を返す関数で `Option` にのみ使える。包むのはバリアントの構築だけなので、`?` の効果・panicは変わらない。

### 4.2 許容する暗黙挙動（これ以外はない）

| 挙動 | 条件 |
| --- | --- |
| Dropの自動呼び出し | 値の最後の持ち主が手放した時点（4.4）。スコープ終端では宣言の逆順（フィールドは宣言順、一時値は文の終端）。条件付きmove後は実行時フラグで制御し、move済みはDropしない。Dropは `uses [] panics never` に限る（4.4） |
| 後始末の実行（`with`） | `with` 式（4.4）の `close` 式だけ。本体を抜けるすべての経路（末尾・`return`・`?`・`break`・`continue`）で、出口の値を決めたあと、制御が離れる前にちょうど1回実行される。panic・`std.process.exit` では実行されない（5.2）。書かれた位置の制御構文であり、暗黙の `Drop` とは別 |
| 自動参照外し・自動参照 | メソッド呼び出しのレシーバのみ（`self` の型に合わせ `&` / `&mut` を補う） |
| コピー | `Copy` を実装した型のみ。それ以外はmove |
| 参照の弱化・再借用 | `&mut T`→`&T`、および再借用 |
| never型の変換 | `!` から任意の型へ |
| 効果の部分型 | 5.1の `uses` / `panics` の部分型関係による関数値・`dyn` の変換と、トレイト境界の効果実引数の共変（4.3）のみ |
| `dyn` と関数ポインタへの変換 | `&T` → `&dyn Tr + 'a`、`&mut T` → `&mut dyn Tr + 'a`、および参照の弱化との合成（`&mut T` → `&dyn Tr + 'a`）（`T: Tr`、`Tr` は dyn 安全、`T: 'a`）。関数・キャプチャなしクロージャ → 対応する `fn(..)` 型。`alloc.boxed.Box<T, A>` → `Box<dyn ..>` は暗黙にせず `alloc.boxed.Box.into_dyn` で明示する（5.1） |
| 配列→スライス | `&[T; N]`→`&[T]`、`&mut [T; N]`→`&mut [T]`、および参照の弱化との合成（`&mut [T; N]`→`&[T]`）。参照の直下だけで、`Option<&[T; N]>` のような容れ物の中の変換は不可 |
| `?` のエラー変換 | `Result<T, E1>` に `?` を使う関数（クロージャ）が `Result<U, E2>` を返し、`E1` ≠ `E2` で、`E2` が `derive [From]` の `enum` かつ `E1` を唯一のペイロードに持つバリアント `V` がちょうど 1 つあるとき、エラーを `E2.V(err)` に包む（4.1）。1段のみ。`Option` と `E1` = `E2` は対象外 |
| 自動実装 | `core.ops.Fn*`（4.3）、`core.marker.Send` / `Sync`（5.5）、および組み込み実装: 整数・`bool`・`char` は `Clone` / `Copy` / `PartialEq<Self>` / `Eq` / `PartialOrd<Self>` / `Ord` / `Hash` / `Debug` / `Display`、浮動小数は `Eq` / `Ord` / `Hash` を除く同じ集合を持つ。`&T` は `Copy` + `Clone`（`&mut T` はどちらも不可）。`()`・タプル・`[T; N]`・`&[T]`・`&str` は、構成要素が実装するとき `Clone` / `Copy`（全要素が `Copy` のとき）/ `PartialEq<Self>` / `Eq` / `PartialOrd<Self>` / `Ord` / `Hash` / `Debug` を持つ（`&[T]` と `&str` は参照なので `Clone` / `Copy` は常に可）。`fn(T) -> U uses [E] panics P` は `Fn<(T,), U, E, P>` とそのスーパートレイト（`FnMut` / `FnOnce`）を実装する。`&T` / `&mut T` は `T` が実装するとき `PartialEq<Self>` / `Eq` / `PartialOrd<Self>` / `Ord` / `Hash` / `Debug` を転送実装する。組み込み実装は孤児規則（3.2）の対象外 |
| プレリュード | `Option` `Some` `None` `Result` `Ok` `Err` と基本型（4.5）のみ。名前解決なしで使える。裸で書くのが正規形で、`core.option.Option` 等のFQN形で型・パターンに書くとE1110（メソッドFQNの `core.option.Option.map` は従来どおり）。`import core.option` は他の項目を使うときのみ許す。プレリュード名は3.3の「同一モジュールはFQN」より優先する（`core.option` / `core.result` 内でも `Option` / `Some` は裸で書く） |

型引数・タプルの要素・`Option` / `Result` の中身の参照の段数は暗黙に調整しない（`&u32` と `u32` は別の型。`Some(&x)` と比べる、または `match o { Some(x) => Some(*x), None => None }` と書く）。

演算子（算術・ビット・比較・単項）の被演算子も参照を外さない。参照の段数が違う組は E2024（`c: &u8` に対し `c == b' '` ではなく `*c == b' '`、`o: &Foo` に対し `*o == f`）。同じ段数の参照どうし（`&str == &str`、`&Foo == &Foo`）は、`&T` の転送実装（4.2 の自動実装）による比較として通る。

### 4.3 型システム

- 型推論は関数内のみ。ヘッダは全て型注釈必須。
- ジェネリクスは単相化。トレイトは `impl` で明示実装のみ（継承・特殊化・オーバーロードなし）。型パラメータの境界は `[T: A + B]` とヘッダ内で書く（`where` はない）。トレイトのスーパートレイトはヘッダの `requires` で宣言する: `trait core.cmp.Ord requires core.cmp.Eq, core.cmp.PartialOrd<Self> pub`。`T: Ord` のとき `T: Eq` も成立する。型パラメータを持つトレイトの境界・`requires` では引数を全て明示する（`T: core.cmp.PartialEq<T>`）。
- 効果変数・panic変数は型パラメータ列で種を明示する: `E: uses`、`P: panics`。実引数は `uses` 集合（`[io.fs.read, time.mono]`）と `never` / `may`。`uses [alloc, E]` は集合の和。要素の並びは固定: `uses` は具体名をUTF-8バイト列順、効果変数は末尾。`derive` は4.3記載順。`requires` と `+` 境界はFQNのバイト列順で、`linear` は先頭、ライフタイム境界は末尾。`uses` に同じ要素を重ねて書くとE0021。`capture` は識別子順。型パラメータ列は宣言順。定数パラメータは `[T, const N: usize]`（`N` は整数型 / `bool` / `char`）。実引数はリテラルまたは `const` 名: `app.arr.Buf<u8, 16>`。
- 宣言は `[...]`、型・トレイトの適用は `<...>`、式中の明示型引数は `f::<T, U, [io.fs.read], never>(x)`。
- 比較演算子: `==` `!=` は `core.cmp.PartialEq`、`<` 等は `core.cmp.PartialOrd` に対応する。`PartialEq` / `PartialOrd` は右辺の型を型パラメータに取り（`a == b` は `A: PartialEq<B>`）、deriveは `<Self>` の実装を生成する。`Eq` は `PartialEq<Self>` を、`Ord` は `Eq` と `PartialOrd<Self>` を、`Hash` は `Eq` を `requires` する。`!=` は `eq` の否定、`<` 等は `partial_cmp` から導く（デフォルト実装はないので、トレイトは `eq` と `partial_cmp` のみ持つ）。`f32` / `f64` は `Partial*` のみ実装し、`Eq` / `Ord` / `Hash` は実装しない。`T: Ord` の型引数に浮動小数を入れる呼び出し（`v.sort()`・配列・スライスの `sort`・`binary_search` など）と構造体リテラルは E2030。全順序が要るときは `a.total_cmp(b)`（`f32` / `f64`。IEEE 754 の全順序で -NaN < -∞ < … < -0 < +0 < … < +∞ < NaN。`core.cmp.Ordering` を返す）を `sort_by` の閉包などで使う。ユーザー定義の演算子オーバーロードはない（比較の `Partial*` のみ）。
- 定型実装は組み込みの `derive [Debug, Clone, Copy, TryClone, Drop, PartialEq, Eq, PartialOrd, Ord, Hash, From, ToJson, FromJson]` を `type` / `enum` ヘッダに書く（`From` は `enum` のみ）。`TryClone` はトレイト `alloc.alloc.TryClone`（8.3）の実装を生成し、フィールド（ペイロード）ごとに `try_clone` を呼んで `?` で伝える。全フィールドが `TryClone` でなければE2036（`Clone` を実装する型は `TryClone` も持つので、基本型・`Clone` の型・`alloc.vec.Vec<T, A>`（`T: TryClone`）を含められる）。`linear` 型の扱いは `Clone` と同じ（`TryClone` もderiveできない）。`Drop` は再帰する型の破棄を処理系が生成する（5.3）。トレイト `core.ops.Drop` の実装を与え、E4013（再帰型の `Drop` の明示要求）を満たす。対象は、自分の型パラメータをそのまま渡した `Self` への再帰（多相再帰は不可）を 1 つ以上持ち、その出現が `Box<Self, A>`（`enum` のペイロード・`type` のフィールド）か `Option<Box<Self, A>>` だけの `type` / `enum`（型パラメータを持ってよい）。それ以外はE2051（`Vec<Self>`・タプル・参照などを経由する再帰、他の型との相互再帰、`Copy` の derive との併用、手書きの `impl core.ops.Drop` との併用）で、`linear` 型はE2032（`Clone` `Copy` と同じ）。フィールドの型には何も要らない（所有物は通常どおり破棄される）。生成物は、深さに依らない一定のスタックで木全体を破棄する（5.3）。生成された実装は `ksn get --derived <FQN>` で通常の定義と同じ形で表示できる。`ToJson` / `FromJson`（8.3 の `std.json`）は JSON の入出力を生成する。`ToJson` はトレイト `std.json.ToJson` の実装 `to_json(self: &Self, out: &mut alloc.string.String<std.alloc.System>) -> Result<(), alloc.alloc.AllocError> uses [alloc] panics never` を生成し、構造体はフィールド名をキーにしたオブジェクト（宣言順。`{"x":1,"y":2}`）、列挙はペイロードなしのバリアントを文字列 `"V"`、ペイロード 1 つを `{"V":値}`、2 つ以上を `{"V":[値, ..]}` に書く。`FromJson` は、メソッドを持たない印のトレイト `std.json.FromJson` の実装と、関連関数 `T.from_json(doc: &std.json.Doc, v: std.json.Value) -> Result<T, std.json.Error> uses [alloc] panics never` を生成する（トレイトのメソッドは `self` が必須で（3.2）、型パラメータから静的には呼べないので、解読は型ごとの関連関数とし、フィールドの型から展開する。構造体は未知のキーを無視し、欠けたキーは `MissingField`（`Option` のフィールドも省略できず、`None` は `null`）、列挙は 1 キーのオブジェクトか文字列）。フィールド（ペイロード）の型は、整数・`bool`・`alloc.string.String<std.alloc.System>`・`alloc.vec.Vec<T, std.alloc.System>`・`Option<T>`・当該トレイトを実装する名義型に限る（`FromJson` は型パラメータを持つ型に derive できない。手書きの解読は `impl std.json.FromJson for T` と `fn T.from_json` を書く。`ToJson` / `FromJson` とも、バリアントのない `enum` と、ライフタイム・定数・境界付きの型パラメータを持つ型には derive できない）。それ以外（浮動小数・`char`・タプル・配列・参照・`Result`・実装しない名義型）はE2036。生成物は通常の定義として型の行から始まる行番号で検査・実行される（組み込みの特別扱いではない）。ユーザー定義マクロはない。`derive` は、生成するトレイトの `requires` が全て揃う場合のみ可能（`Copy` は `Clone` を要する）。型パラメータの境界は「当該トレイトを実装」を付ける（`type app.coll.Vec[T] derive [Clone]` は `impl[T: Clone]`）。`Ord` のderiveはフィールド宣言順の辞書式（`enum` はバリアント宣言順→ペイロード辞書式）。`Ord` を derive した型は `Ord` の提供メソッド `min` / `max` を持つ（`a.min(b)` / `a.max(b)` は `Self` を返す。`cmp` に従い、等しいとき `min` は `self`、`max` は `other`）。`Copy` は全フィールドが `Copy` のときのみ可能で、`Drop` を実装できない。`linear` 型には `Clone` `Copy` をderiveできない。`From` は `?` のエラー変換（4.1）を有効にする印で、トレイトの実装は生成しない。`enum` にだけ書け、型パラメータを持たず、ペイロードがちょうど 1 つのバリアントを 1 つ以上持たなければならない（`type` への `derive [From]`、またはそのようなバリアントのない `enum`、型パラメータを持つ `enum` はE2050）。生成される変換は `ksn get --derived <FQN>` に、ペイロードの型ごとに包むバリアントとして表示される（同じ型を運ぶバリアントが複数あれば曖昧と示す）。`Copy` / `Clone` の条件はペイロードにそのままかかる（`derive [Copy, From]` はすべてのペイロードが `Copy` のときだけ可能。`std.io.Error` や `alloc.alloc.AllocError` のような `Copy` の型を運ぶ `enum` は `Copy` のまま）。
- クロージャ式は `fn(x: i32) -> i32 capture [&a, move b] { ... }`（`capture` は戻り値型の直後、省略不可）。クロージャは固有の無名型を持ち、キャプチャの使い方に応じて `core.ops.Fn`（読むだけ。共有借用で呼べる）、`core.ops.FnMut`（変更する。可変借用で呼ぶ）、`core.ops.FnOnce`（moveで消費する。値渡しで1回だけ呼べる）のうち成立するものを自動実装する。クロージャの `uses` / `panics` は本体から推論する。本体が参照する外側の束縛は `capture` に必ず列挙する（漏れはE1101）。`&a` / `&mut a` でキャプチャした `a` は本体で `a` と書き、型は `&T` / `&mut T`、`move a` は `T`（`Copy` の型でも同じ。値として使うには `*a` と書く。例: `let k = 1u32` に対し `fn(n: u32) -> u32 capture [&k] { n.wrapping_add(*k) }`。`n.wrapping_add(k)` は E2023、`capture [&k, &mut total]` の本体での `total = k` は E2024）。高階関数は `[F: core.ops.Fn<(T,), U, E, P>]` のように境界で受ける。関数型 `fn(T) -> U uses [E] panics P` は環境を持たない関数ポインタ型で、関数とキャプチャなしクロージャのみが代入できる。`f(a, b)` で `f` の型が `Fn*` を満たすときは `f.call((a, b))`（`FnMut` は `call_mut`、`FnOnce` は `call_once`）に脱糖し、成立する最も弱い境界を選ぶ。`Fn*` の手動 `impl` は不可（E2034）。トレイト境界・`impl` の効果実引数は共変とする: `impl Tr<.., E0, P0> for X` は `E0 ⊆ E` かつ `P0 ⊑ P`（`never ⊑ may`）のとき `X: Tr<.., E, P>` を満たす。同一の `E` / `P` が複数の境界に現れる場合は各実引数の和（`P` は `may` 優先）に解決する（例: `uses [io.console.out]` のクロージャを `uses []` のイテレータ源に `map` できる）。`Fn*` 境界の効果実引数 `E` / `P` は省略できない（`F: core.ops.Fn<(usize,), u8>` は E4036。`ksn fix` が境界の型パラメータ `F` から名前を決めた明示の形 `F: core.ops.Fn<(usize,), u8, EF, PF>`・`EF: uses, PF: panics`・`uses [EF]`・`panics PF` に書き出す。前の版で受け付けた省略形は効果の 22 葉への移行で廃止した）。
- `panics P`（panic 変数）の関数の本体は、`panics never` の本体と同じ規則で検査する。`P` は `never` で実体化されうるので、本体で panic してよいのは `P` で実体化される呼び出し（境界のクロージャの呼び出しなど）だけで、添字（E4003）・整数の演算子（E4004）・`panics may` の関数やクロージャの呼び出し（E4002）は誤り。

### 4.4 Dropと線形型

- Dropは `uses [] panics never` でなければならない。これによりDropが副作用やpanicの抜け道にならない。`core.ops.Drop.drop` はメソッド呼び出し・FQN呼び出しとも直接呼べない（E3004。二重dropを防ぐ）。破棄は `core.mem.drop(x)` のみ。
- `Drop` の呼ばれ方（実装は KIR。`ksn run` / `ksn test` の既定の VM と `ksn build` のネイティブが呼ぶ。木走査は値の所有を追跡せず `Drop` を呼ばないので、手書きの `Drop` があるパッケージは `--engine=tree` を明示しても VM で実行し、KIR に下ろせなければ理由を出して失敗する。`ksn build` もバンドルへ退避せず E9040 で止まる）: 値は最後の持ち主が手放した時点で捨てる。値が生きたまま (move されずに) 次の点に達したとき、その値の `drop` を 1 回呼び、続けて欄を宣言順に破棄する。点は、束縛のスコープの終わり（宣言の逆順。`return` / `?` / `break` / `continue` で抜けるスコープの分を内側から）、初期化済みの場所への代入（新しい値を評価したあと、書き込む前に古い値）、`core.mem.drop(x)`（その場）、文の終わりの一時値（`let r = &式` の一時値は `r` のスコープの終わり。一時値の欄を読む形 `t.mk().id` の一時値も文の終わりまで持つ）。別の束縛へ move した値は、移った先のスコープの終わりに捨てる（ロックのガードも同じで、移った先のスコープの終わりでロックを離す）。`match` / `if let` の対象の一時値と、束縛する腕で束縛しなかった部分は、腕の束縛の後、`match` の終わり（else の腕・腕の中からの `return` / `break` を含む）に捨てる。ブロックの値になる式の一時値は、ブロックの局所より先に捨てる。関数に値で渡した引数は呼ばれた側が破棄する。`move` でクロージャに取り込んだ値はクロージャの値が所有し、`core.mem.drop(c)` ならその場、クロージャの束縛のスコープの終わり、クロージャを値で渡したら呼び出しの後に捨てる。一部の欄だけ move した値は、残りの欄だけを破棄する（`Drop` 型自身の欄の move は E3002）。`spawn` のクロージャへ move した値は、そのスレッドで破棄する。panic・`std.process.exit` では呼ばない。KIR に下ろせず理由を出して断る形（ガードを値で関数に渡す形など）は `docs/known-limitations.md` にある。
- 破棄に副作用が要る型（ファイル、ソケット、トランザクション）は `type ... linear` と宣言する。線形型の値は消費せずにスコープを出るとコンパイルエラー。早期 `return` と `?` を含む全経路で検査する。標準ライブラリの線形型は `std.fs.File` / `Dir` / `WriteDir`、`std.net.TcpStream` / `TcpListener` / `UdpSocket`、`std.tls.TlsStream` / `TlsAcceptor`、`std.process.Child` / `Command`、`std.thread.JoinHandle` で、どれも `close` などの `self` を値で受ける関数で消費する。
- 型が線形であるのは、`linear` と宣言された場合、または線形な値を含む場合（フィールド・バリアントのペイロード・タプル要素・配列要素・クロージャのキャプチャ・型引数）。型パラメータは既定で非線形で、線形型を受けるには `[T: linear]` と書く（`T: linear` ではDropを要する操作は使えない）。
- クロージャが `move` で取り込んだ線形値の義務はクロージャへ移り、クロージャ本体がその値を全経路で消費しなければならない（本体の中の線形な束縛と同じ検査。消費しない経路は E3003）。クロージャ自身も線形になり、呼ばれる（または `spawn` される）ことで消費される。例外として `std.sync.Sender<T>` は `T` が線形でも線形にならない（落としても、キューの値の持ち主は受信側のまま。5.5）。
- 値の消費は、`self` を値で受ける関数に渡す、または分解（`let app.net.Header { len: len, buf: buf } = self`。フィールド名の省略形はない）によって行う。`core.mem.drop(x)` は `x` の型が非線形のときのみ呼べる。`linear` 型は `Drop` を実装できない。`Drop` 実装型（手書き・`derive [Drop]`）は、欄を束縛するパターンで所有値のまま分解できない（E3002）。
- 線形な値を値のまま分解する `let`・`match`・`if let` は、パターンに依らず（`_` だけ・Copy の欄だけの分解も）常に消費で、その後の使用は E3002（`with` の本体なら E3040）。中を覗くだけなら `match &r { .. }` のように借りて分解する（借りた分解は消費しない）。
- パターンの `_` は束縛せず値を動かさない。名前（`_` で始まる名前も）は束縛して値を動かす。破棄の見える所有物を `_名前` で受けると E2056（4.6）。
- スコープ付きの後始末 `with 名前 = 初期化式 close 後始末式 { 本体 }`（式。値は本体ブロックの値）。線形値（ファイル・ソケット）は暗黙には閉じられず、`?` の早期 `return` でも消費が要るため、使う場所に消費を明示する構文として置く。
  - `初期化式` を先に評価して `名前` に束縛する（`with mut 名前 = ..` で可変。パターンは使えず、単純な識別子のみ）。初期化式が `?` などで抜けたときは何も束縛されておらず、後始末も走らない。`close` は `with` の位置でだけ意味を持つ文脈キーワード（メソッド・変数・フィールドの名前には使える）。
  - `後始末式` は、本体を抜けるすべての経路（末尾・`return`・`?`・`break` / `continue`）で、出口の値（`return` の値・`?` が返す `Err`・ブロックの値）を決めたあと、制御が離れる前に、ちょうど1回実行される。入れ子の `with` は内側から先に後始末する。panic（5.2）と `std.process.exit` では実行しない。後始末式の `uses` / panic は、囲む関数の本体のものとして数える。
  - `後始末式` は `名前` をちょうど値として消費し（`core.mem.drop(s.close())` など。`if` / `match` / ループの中だけで消費する書き方は不可。E3041）、型は `()` でなければならない（値を黙って捨てないので、`Result` を返す `close` は `core.mem.drop(..)` か `match` で扱う。E2045）。`return` / `break` / `continue` / `?` は書けない（E3042）。`close` の失敗を呼び出し元へ返す必要がある場合は `with` を使わず、結果を手で扱う。
  - 本体では `名前` を借用して使える（`&self` / `&mut self` のメソッド。`&mut` には `with mut`）が、move・消費・再代入はできない（後始末が move 済みの値を使うことになる。E3040）。本体の値が `名前` から借りた参照であってはならない（E3043）。`名前` は `with` の中だけで見え、シャドーイングの規則（4.1）が適用される。
  - 書き込みと `close` の失敗: `with` の後始末で `close` の `Err` を捨ててよいのは、`close` がデータを失い得ない資源（読み取り用のファイル、やり取りの完了した後のソケット）に限る。書き込み中のファイルでは、データを書き出せなかった失敗が `close` で初めて表に出ることがあるため、本体の末尾を `f.sync()?`（永続性が要らなければ `f.flush()?`）で終え、書き出しの失敗を `?` で呼び出し元へ返す。そのうえで後始末の `core.mem.drop(f.close())` は捨ててよい。`std.fs.File.sync` はバッファを書き出し、OS に永続化を求める（POSIX は `fsync`、Windows は `FlushFileBuffers`）。
  - 線形な `名前` は、本体のどの出口でも後始末が消費するので、漏れとして報告しない（外側の線形値は従来どおり）。
  - 例（`app.save` は書き込み、`app.read_some` は読み取り。`with` の値が関数の値になる）:

```ksn
fn app.read_some(path: &str, buf: &mut [u8]) -> Result<usize, std.io.Error> uses [io.fs.read] panics never pub
    with mut f = std.fs.open(path)? close core.mem.drop(f.close()) {
        f.read(buf)
    }
end app.read_some

fn app.save(path: &str, data: &[u8]) -> Result<(), std.io.Error> uses [io.fs.write] panics never pub
    with mut f = std.fs.create(path)? close core.mem.drop(f.close()) {
        core.mem.drop(f.write(data)?)
        f.sync()?
    }
    Ok(())
end app.save
```

### 4.5 基本型

- 整数: `i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize`。`usize` / `isize` の幅はターゲット依存: x86_64 と aarch64 は64bit、wasm32は32bit。`usize` と `isize` は `u64` / `i64` ともほかの整数型とも別の型で、型の間の変換は `try_from_*` / `from_*` で明示する（`as` はない）ので、ターゲットが変わっても暗黙に幅は変わらない。値の溢れ方がターゲットで変わりうる箇所は、検査で次のように扱う: (1) `usize` / `isize` 型に束縛される整数リテラル・`const` の定数式は、検査・ビルドの対象ターゲットの幅で範囲を確かめ、収まらなければ他の整数型と同じリテラルの範囲外エラーにする（64bitターゲットでは通り、wasm32 を対象にすると `usize` で 4294967295 を超える値がエラーになる。警告は作らない: 5.4）。`ksn check --target wasm32-unknown-unknown` と `ksn build --target wasm32-unknown-unknown` が同じ検査をする。(2) 32bitターゲットでの `try_from_*` の失敗や `+ - *` のオーバーフローpanicは実行時の規則（5.2）のとおりで、静的検査は増やさない。(3) `usize` / `isize` の最大値・ビット幅を返す関連定数 `core.num.usize.MAX` / `core.num.usize.BITS` / `core.num.isize.MAX` / `core.num.isize.BITS` はターゲットの値になる。32bit のターゲットでは値を失いうる変換 `usize.from_u64`・`isize.from_i64`・`isize.from_u32` が無く、代わりに `try_from_*`（`Result` を返す）を使う（64bit の `core.num` の規範シグネチャを、検査・ビルドの対象が wasm32 のときだけこの 3 つと定数の行で読み替える）。
- `f32` `f64`（IEEE 754）、`bool`、`char`（Unicodeスカラ値）、ユニット `()`、never型 `!`。
- 複合: タプル `(A, B)`、配列 `[T; N]`、スライス `&[T]` / `&mut [T]`、文字列スライス `&str`（UTF-8。`str` は `&str` の形でのみ現れる）。タプルの要素は `let (a, b) = t` の分解でのみ取り出す（`t.0` はない）。
- 基本型 `T` のメソッド・関連関数のFQNは `core.num.<T>.<名前>`（例: `core.num.i32.checked_add`）。`bool` / `char` は `core.bool.bool.<名前>` / `core.char.char.<名前>`（例: `core.char.char.to_u32`）。基本型の所属モジュールは `core.num` / `core.bool` / `core.char`（3.2の孤児規則）。プレリュードにより本体では `i32.try_from_i64(x)` / `a.checked_add(b)` と書ける。
- `as` キャストはない。整数↔整数は `try_from_*`（`Result`）/ `from_*`（必ず収まる向き）、整数↔浮動小数は丸め方を名前で明示するメソッド（正確に表せる向きの `to_f64`、最も近い値に丸める `nearest_to_f64` / `f64.from_i64_nearest`、0 方向に切り捨てて範囲外・NaN を `None` にする `trunc_to_i64` 等）、`char`↔`u32` は `char.try_from_u32`（`Option`）/ `c.to_u32()`。いずれも `core` が提供する。
- リテラルの静的な昇格: リテラルと、リテラルだけの算術（`3i32 + 4i32`）への参照（`&10u32` / `&(3i32 + 4i32)`）は、`const` / `static` の初期化式で `'static`（静的な領域）に置かれる。`static X: &u32 = &10u32` は `static X: &'static u32 = &10u32` と同じく通り、`static` の型の参照の `'static` は省略してよい（省略形と明示形の両方を受理する）。`let r: &'static u32 = &10u32` も受理する。関数の戻り値の `&10u32` は昇格されず、`-> &'static u32` と書いても E3030 で拒否する。

### 4.6 式と文

- 文は改行で終わり、`;` はない (行末の `;` は `ksn check` が E0040 で拒み、`ksn fmt` / `ksn fix` が消す)。字句層の規則: 行末が `(` `[` `,` の行、または次行が `.` で始まる行では改行を文の終端としない。折り返しの基準行は開き括弧を含む物理行とし、引数・要素の行は基準行より4スペース深く、閉じ括弧は基準行と同じ深さの単独行に置く（入れ子では内側の開き括弧の行が基準行になる）。メソッドチェーンの `.` で始まる行は文頭行より4スペース深く、累積しない。`{` の直後では必ず改行する（1行ブロックはない。4.3の例の `{ ... }` は本体の省略）。`return` `break` `continue` は型 `!` の式で、`match` の腕や `let` の右辺に書ける。折り返す引数・配列要素は1行1要素とし、最終要素にも `,` を付ける（折り返さない場合の末尾 `,` は禁止）。折り返しは100文字を超える場合のみ行い（`ksn fmt` が決める）、超えない文の折り返しはエラー。引数にブロック（クロージャ・`if`・`match`）を含む呼び出しは、常に1行1要素の折り返し形にする。コメント行（`//` と `///`）は改行抑止の対象外（行末が `,` や `(` でも次行と結合しない）。パラメータ列（ヘッダ・クロージャ）は折り返さない。構造体リテラルと構造体のパターンは、いつも1行に1欄で書く（欄は改行で区切り、`,` は書かない。`}` は `{` を書いた行と同じ深さの行頭に置き、`}` の後ろに `)` `?` `=>` などが続いてよい）: `let p = t.P {` / `    x: 1u32` / `    y: 2u32` / `}`。旧い1行の形 `t.P { x: 1u32, y: 2u32 }` と欄の末尾の `,` は `ksn fmt` が直す（E0020。E0053は廃止）。`if` / `while` / `match` / `for` の先頭式に構造体リテラルを直接書くことはできない（括弧で囲む）。
- コメント行は、トップレベルでは定義の直前（`///` の前）、本体では文と同じ深さの独立行にのみ置ける。トップレベルの例外は、ファイル先頭のモジュールの説明（3.2。空行 1 行で切る）だけ。ブロックの `}` は `{` を含む行と同じ深さに置き、内側はそれより4スペース深い。 `ksn fmt` は、空行を挟んで定義の前に置かれたコメントを空行を詰めて次の定義の直前に付け（定義と一緒に動く）、最後の定義より後のコメントはファイル末尾に残す（後者は直せないので違反のまま報告する）。コメントを消すことはない。
- 内部ブロックは `{ }`。インデントは `ksn fmt` が正規化する書式で意味を持たない。
- 制御構文: `if` / `else`、`if let`（4.1）、`match`、`式 is パターン`（4.1）、`loop`、`while`、`for x in <Iterator>`、`with`（4.4）、`break` / `continue` / `return`。ブロックと `if` / `match` / `with` は式として値を返せる。`with` の見出し行（`with` から `{` まで）は、他の文と同じ折り返しの規則（引数の折り返し・チェーンの `.` 行）に従い、行長上限100文字の対象。閉じ括弧の行に `)? close g(` や `) {` と続きを書いてよい。
- ブロックの最後の文が式であればその値がブロックの値になる。関数本体の最後の式の値が戻り値で、末尾位置での `return`（関数・クロージャの本体の最後の式、`else` のある `if` の枝、`match` の腕）は禁止（`ksn fmt` が値を取り出して直し、`check` は E0020。値のない `return` は `()`）。`while true {` も禁止（`ksn fmt` が `loop {` に直す）。`()` 以外の値を捨てる式文はエラー。値を捨てる場合は `core.mem.drop(x)` を使う。途中の文に置いた `else` の無い `if` は、then 枝の値（末尾の式の値）を捨てることになるので、then 枝の型が `()` / `!` 以外なら E2042（`return` にするか `core.mem.drop(x)` で明示する）。途中の文のブロック・`unsafe`・`with` の値も同じく E2042。`while` / `loop` / `for` の本体の末尾の値も捨てるので、`()` / `!` 以外なら E2042（`break` は値を取らない）。`else` のある `if` と `match` の文、関数・メソッドの呼び出し（`Result` を返す `std.io.print_line(..)` や `v.push(x)` を含む）の値も、`()` / `!` 以外なら E2042。`Result` は `?` で伝えるのが基本（`v.push(x)?`）で、捨てるなら `core.mem.drop(..)`。`let _x = ..` とブロックの末尾の式は対象外。
- 代入は文であり式ではない: `<place> = <expr>`。place は `let mut` 束縛、`*r`、フィールド連鎖 `a.b`、添字 `a[i]`（`panics may`）。右辺を先に評価してから place に書き込む。複合代入（`+=` 等）はない。
- `let pattern[: Type] = expr`（可変は `let mut x = ...`、パターン内の `mut` は使わない）。パターンによる分解は `match` と `let` で使え、`let` では反駁不能パターンのみ。型の注釈は右辺だけで型が閉じないとき（`let v: alloc.vec.Vec<u32, std.alloc.System> = ..`、`let n: Option<u32> = None` など）に書き、型が決まらなければ E2044。右辺だけで型が決まるときの注釈は冗長で E2053（`let x: u32 = 1u32` は `let x = 1u32`）。
- 演算子は強い順に、単項（`-`、`!`（boolは論理否定、整数はビット反転）、`&`、`&mut`、`*`）、`*` `/` `%`、`+` `-`、`&`、`^`、`|`、比較（`==` `!=` `<` `<=` `>` `>=`、非結合）、`&&`、`||`。厳密な文法は `spec/grammar.ebnf`。`&` を2つ続ける場合は `& &x` と空白を入れる（`&&` は論理積の1トークン）。
- 意図的に未使用の変数・引数は `_` で始まる名前（`_buf`）にする。`_` で始まる名前を使うとエラー（E1020）。`_` 単独は `match` のワイルドカードにのみ使える。値の破棄は `core.mem.drop(x)` のみ（`let _ = e` は禁止。E2041）。ただし、破棄の見える所有物（利用者の型で `core.ops.Drop` を手書き・`derive [Drop]` したもの、`std.sync.MutexGuard` / `RwLockReadGuard` / `RwLockWriteGuard`、それらを欄・タプル・型引数・標準の容れ物に値で持つ型。`match` の腕では型引数 `T` も）を `_名前` で受けると E2056（`let`・`match` / `if let` の腕・`for`・関数と閉包の引数。参照越しの束縛は対象外）。`_名前` は束縛して値を動かすので、いつ破棄されるか（ロックをいつ放すか）が読み手に分からない。`_`（値を動かさず、元の持ち主と一緒に破棄される）か、使う名前（破棄する所で `core.mem.drop(d)`）にする。`ksn fix` は `match` / `if let` の腕の `_名前` を `_` に直し、`let`・引数・`for` は直すと破棄の時が変わるので直し方を示すだけにする。

## 5. 厳格さ

### 5.1 副作用とpanic

- 関数ヘッダに `uses [...]` と `panics never | may` を宣言。未宣言の副作用・panicはエラー。`uses` と `panics` はすべての関数で省略できない（E4020）。宣言は本体の効果と完全に一致していなければならない（E4025）: 本体の効果は呼び出し先の宣言の効果の和（クロージャの本体を含む）に、整数の算術（正の整数リテラルで割る `/` `%` を除く）・添字による `panics may` を足したもので、広すぎても狭すぎても誤り（狭すぎる場合は従来どおりE4001 / E4002 / E4003 / E4004）。理由: 宣言を広くしておいて後から本体に通信などを足すと、依存のロックが記録する公開の署名と効果をすり抜けられるため。トレイトの実装のメソッド（`impls`）だけは、本体ではなく `impl` 行で約束した効果（トレイトの宣言を `impl` 行の実引数で実体化したもの）と一致させる（違反はE4025）。呼び出し先の効果変数・panic 変数は、境界の impl の効果実引数・受け手と実引数の型に書いた効果実引数（`r: &app.Router<[io.console.out], may>`）・`dyn Tr<..>` の実引数・渡した関数とクロージャの値の型・明示型引数・呼び出し元の型パラメータの境界（呼び出し元の変数を流す形）から当てはめる。効果変数を持つ宣言は、具体名の部分だけを本体の具体名と比べる。それでも効果の決まらない呼び出し（効果の異なる複数候補のメソッド・効果変数を持つアダプタを暗に呼ぶ `for`・型の決まらない式など）は、その呼び出しだけを除いて一致を検査し、呼び出しを E4035 にする（依存として読まれるパッケージでは誤り、根のパッケージの `ksn check` では警告。型の注釈・型の効果実引数・完全修飾の名前で決まる形に直す。欄の無い `extern` を呼ぶ関数は外部関数の節のとおり）。`ksn fix` が宣言を書き直す。
- 標準の副作用は 22 個の葉（ユーザー定義の副作用はない。効果の表の版 2）。要承認の葉 13 個: `io.fs.read`・`io.fs.write`（ファイルを開く・作る・消す）、`io.net.connect`・`io.net.listen`、`io.console.in`・`io.console.out`・`io.console.err`（標準入出力の取っ手を得る・書く）、`io.display`、`io.clipboard.read`・`io.clipboard.write`、`process.spawn`、`env.args`、`env.vars`。性質の葉 9 個: `io.handle`（開いた取っ手の読み書き・閉じ）、`process.exit`（`std.process.exit` / `abort`）、`time.mono`（単調時計）、`time.wall`（実時刻）、`rand`、`thread`、`state`（共有状態の操作）、`suspend`（中断。5.6）、`alloc`。`uses` と効果実引数には葉だけを書く。親の名前（`io`・`io.fs`・`io.net`・`io.console`・`io.clipboard`・`process`・`env`・`time`）を書くと E4032、表に無い名前は E4033（候補が 1 つなら `ksn fix` が直す。親は関数の見出しなら本体の葉に、それ以外は親の下の葉に直す）。効果の並びの大文字の名前（効果変数）は、その関数・型・トレイト（メソッドの型パラメータを含む）が `X: uses` で宣言したものに限り、宣言の無い名前は E4033（どの効果にも当てはまらず数えられないため）。`Fn*` 境界の効果実引数は葉の並び `[..]` か宣言した効果変数、panic の実引数は `never` / `may` か宣言した panic 変数で、角括弧の無い名前（`Fn<(), (), state, never>`）は E4033（親の名前なら E4032。葉が 1 つに決まれば `ksn fix` が `[..]` に直す）。`[]` は副作用なし。
- `alloc` は確保（`alloc` / `realloc`）のみを指す。解放は副作用ではない。ヒープを所有する型はアロケータ（またはそのハンドル）をフィールドに持ち、Dropはそれ経由で解放する。アロケータトレイトの `dealloc` は `uses [] panics never` を要求する。
- 葉の包含は 1 つだけ: `io.handle` 以外の `io.*` の葉と `process.spawn` は `io.handle` を含む（取っ手を得る関数はその取っ手の操作もできる）。少ない副作用の関数は多い副作用が許される場所に渡せる（部分型）。`panics never` は `panics may` の部分型。
- 効果を検査器が確かめられるのは、検査器が中身を見られるコードだけである。効いている `unsafe` の許可・`link` の許可・`[native]` を持つパッケージ（根も依存も。`std`・`core`・`alloc` を除く）は全権で、何でもでき、その関数の `uses` / `panics` は申告にすぎない（`extern` の先の C の効果は本体から分からない）。`ksn check` は全権のパッケージとそれを経由する依存を `note: full power (…)` の 1 行で示す（表示だけで合否は変えない）。依存を全権にする承認は 3.5 と 8.1。
- `dyn Tr<E0, P0>` は `E0 ⊆ E` かつ `P0 ⊑ P` のとき `dyn Tr<E, P>` の部分型で、`&` / `&mut` の背後で変換できる。関数型 `fn(A) -> R uses [E] panics P` は、戻り値側で共変、引数の関数型については反変。
- impl のメソッドの署名はトレイトの宣言と一致しなければならない（違反はE1122）。トレイトの宣言の `Self` を impl の対象型に、トレイトの型パラメータを `impl` 行の実引数に置き換えた署名と、引数の数・受け手 `self` の形（`&Self` / `&mut Self` / `Self`）・各引数の型・戻り値の型を照らす。メソッド自身が型パラメータを持つときは、型の照合は引数の数と受け手の有無に限る。効果（`uses` / `panics`）は次項のE4021が見る。
- impl のメソッドの効果はトレイト宣言の効果を超えてはならない（違反はE4021）。`impl Tr for X` のメソッド `m` について、(1) `m` の `uses` の具体名の各要素は、トレイトの `m` の宣言の `uses` のいずれかに覆われる（効果の表の版 2 の包含に従う: 取っ手の `io.handle` は io.* の葉と `process.spawn` が覆い、ほかの葉は同じ名前だけが覆う。宣言が `io.fs.read` なら impl は `io.fs.read` か `io.handle` を持てるが、`io.fs.write` は持てない）。impl 側の効果変数は比べない。(2) トレイトの `m` が `panics never` なら impl も `panics never`（`never ⊑ may` により、`panics may` の impl は不可）。トレイトの効果変数・panic 変数は、impl 行の実引数（`impl core.iter.Iterator<T, [io.fs.read, io.fs.write], never> for X` の `[io.fs.read, io.fs.write]` と `never`）で置き換えてから比べる。実引数で束縛できない効果変数が宣言に残るとき、その比べは行わない（黙る）。トレイトのメソッドの宣言に `uses` / `panics` を書いていないときも比べない。トレイトのメソッドのシグネチャには `stack` を書けないので、`stack` の上界に impl の規則は設けない。
- 確保元を型消去して保持する型（`std.sync.Sender` / `Receiver`）は、生成時に `A: Allocator + Send + 'static` を要求し、解放は `Drop` が型消去したアロケータで行う。
- 関数型は `uses` と `panics` の両方を型に持つ: `fn(T) -> U uses [E] panics P`。`dyn Tr` は、`Tr` とそのスーパートレイトの全メソッドがジェネリクスを持たず、`Self` を値渡し・戻り値・引数に使わない場合のみ可（型パラメータは `Sized` で、`dyn` は `&` / `&mut` の背後にのみ現れる。`x.m()` で `x: &dyn Tr` のときは `Tr` とそのスーパートレイトのメソッドを探す。違反は E2033。参照越しの `&Self` と、スーパートレイトの引数への `Self` の代入も不可。したがって `Fn` `FnMut` `FnOnce` `Copy` `Clone` `Eq` `Ord` `Hash` は `dyn` にできず、環境付きクロージャは `dyn` ではなくジェネリクスで受ける）。トレイトオブジェクトは効果をトレイトの型引数で受ける: `dyn std.net.Handler<[io.net.connect, io.net.listen], never> + 'static`（`trait std.net.Handler[E: uses, P: panics]` は `fn handle(self: &Self, request: &[u8]) -> Result<(), std.net.Error> uses [E] panics P` を持ち、ジェネリクスも `Self` の値渡しもないので `dyn` にできる）。
- `dyn Tr<E, P>` 越しの呼び出しは、`Tr` のメソッドの宣言 `uses [E] panics P` を `dyn` の型引数で実体化した効果を持つ（`dyn std.net.Handler<[io.net.connect, io.net.listen], never>` の `handle` は `uses [io.net.connect, io.net.listen] panics never`）。呼び出し元の `uses` / `panics` が覆わなければE4001 / E4002で、`&dyn` / `&mut dyn` / `Box<dyn>` のどれでも同じ。実際の `impl` 側の効果は、トレイトの型引数が覆う範囲に収まる（4.3の共変）ので、これが上限になる。
- 型の欄に `dyn` を持つ型（ハンドラの表 `type app.Router[E: uses, P: panics]` の欄 `std.vec.Vec<std.boxed.Box<dyn app.Handler<E, P> + 'static>>`）は、欄の `dyn` に呼び出し側が無く効果の実引数を決められないので、効果変数で総称にするのを既定の形にする（作者が使う側の葉を知っている型は `dyn app.Handler<[io.console.out], never>` のように具体の葉も書ける）。その型のメソッド `fn app.Router.run[E: uses, P: panics](self: &app.Router<E, P>, ..) uses [E] panics P` の `E`・`P` は、受け手（と実引数）の型に書いた効果実引数で呼び出しごとに当てはめる（`r: &app.Router<[io.console.out], may>` の `r.run(..)` は `uses [io.console.out] panics may`）。型に効果実引数を書いていない値（推論した型）からは当てはめないので、使う側は型の注釈に効果実引数を書く。型の効果実引数は型の同一性には入らないので、当てはめに使うのは、呼び出し元の仮引数と注釈つきの `let x: T = ..` の束縛をそのまま使う値（その関数で束縛がその 1 つだけの名前で、`let mut` でなく、型に `&mut` を含まない、つまり書き換えられない値）の型に書いたものだけである。呼び先の同じ効果変数が複数の実引数から当てはまるときは、全部が一致しなければ当てはめない。そこへ入る値（実引数・注釈つきの `let` の初期値・代入。`if` / `match` の合流は腕ごと）は、受け側の効果実引数が渡す側のものを覆わなければならない（`&app.Router<[io.console.out], may>` を `&app.Router<[], never>` の仮引数へ渡すと E4001 / E4002。狭い側から広い側へは移せる）。欄・戻り値・パターン・列挙子・配列を経た値や、注釈の無い合流の値は、効果実引数を信じないので、その呼び出しは効果の決まらない呼び出し（E4035）になる。呼び出し元の効果変数を書いた型（`&app.Router<E2, P2>`）からは、その変数で当てはめる。`panics may` の呼び出し元は、呼び出し先の panic 変数をどちらに実体化しても覆う。`ksn fix` は、欄に効果実引数を省いた `dyn Tr`（`Tr` の型パラメータがすべて効果・panic の変数）を持つ型（型パラメータを持たず、その型のメソッドに `E`・`P` という総称が無いもの）を、型の定義・`impl` 行・その型のメソッドの署名まで `E`・`P` に展開する（型を引数に受けるメソッドは `uses` に `E` を足し `panics never` を `panics P` にする）。効果・panic の型パラメータを持つトレイトの `dyn` に実引数を書かないと E4036（欄の `dyn` は上の展開で直る）。
- `dyn` の所有版として `alloc.boxed.Box<dyn Tr<E, P> + 'static, A>` を提供する（フレームワークの拡張点・イベントハンドラのように、型を消した値を保持する用途。ジェネリクスだけでは実体ごとにコードが増える）。`dyn` を書けるのは `&` / `&mut` の背後と `alloc.boxed.Box` の第1型引数だけで、それ以外（他の型の型引数・フィールド・`Vec` の要素など）に直接書くとE2047（`Vec<Box<dyn ..>>` は可）。`Box` に入れる `dyn` のライフタイム境界は `'static` のみで、省略や他のライフタイムはE2047。`dyn` 安全性の規則（上記）は変えない（違反はE2033）。
  - 変換は暗黙にせず（4.2の表には加えない）、`alloc.boxed.Box.into_dyn(b)` で明示する: `T: Tr`（`Tr` と、そのスーパートレイトの `impl` が揃うこと）かつ `T` が参照を持たない（`'static`）の `Box<T, A>` を、同じアロケータ `A` の `Box<dyn Tr<E, P> + 'static, A>` にする。変換先の型は式の期待型（`let` の注釈・引数・戻り値・フィールド）から決まる（決まらなければE2044）。変換先が `dyn` でない、`T` が `Tr` を実装しない、`T` が参照を持つ場合はE2046。暗黙にしない理由: 変換が確保した値の型を消し、効果（`E` / `P`）と所有の扱いが変わる点なので、4.2の「暗黙は表の挙動だけ」を保つ。一般的な使い方（`Box.new` → `into_dyn` → `push`）は1式の追加で済み、期待型が必須なので型注釈の負担は増えない。
  - `Box<dyn Tr>` の `x.m()` は、`Tr` とそのスーパートレイトのメソッドを探す（レシーバの自動参照外し。4.2）。`as_ref` / `as_mut` は `&dyn Tr` / `&mut dyn Tr` を返し、`into_inner` は `T` が `dyn` のとき呼べない（E2046）。
  - 破棄は、保持する具象型の drop glue（フィールドの破棄と `Drop` 実装）を実行してから、`Box` が持つアロケータ `A` で解放する（ちょうど1回）。線形型は `Box` に入れられない（8.3。`Box<T, A>` の `T` は非線形）。`Send` / `Sync` は5.5。
- イテレータ等で処理を後から実行する場合、副作用とpanicは実際に実行する側（`next` の `uses` / `panics`）が持つ。標準ライブラリ `core.iter` の宣言（`core/iter.sig` からの抜き出し。本体は略）:

```ksn fragment
impl[I: core.iter.Iterator<T, E, P>, F: core.ops.Fn<(T,), U, E, P>, T, U, E: uses, P: panics] core.iter.Iterator<U, E, P> for core.iter.Map<I, F, T, U, E, P>
fn core.iter.Map.next[I: core.iter.Iterator<T, E, P>, F: core.ops.Fn<(T,), U, E, P>, T, U, E: uses, P: panics](self: &mut core.iter.Map<I, F, T, U, E, P>) -> Option<U> uses [E] panics P impls core.iter.Iterator<U, E, P>
    ...
end core.iter.Map.next

fn core.iter.map[I: core.iter.Iterator<T, E, P>, F: core.ops.Fn<(T,), U, E, P>, T, U, E: uses, P: panics](it: I, f: F) -> core.iter.Map<I, F, T, U, E, P> uses [] panics never pub
    ...
end core.iter.map
```

（並び順はUTF-8バイト列順のため、`core.iter.Map.next`（`M`）が `core.iter.map`（`m`）より先。）

### 5.2 panicの動作

- `panics never` は、明示的なpanic（`core.panic.panic`）・`panics may` の関数の呼び出し・添字範囲外が起きないことを保証する。OOMは `Result` で返るためpanicではない。デッドロック検出（終了コード101）、資源の枯渇、呼び出しの深さの上限（終了コード102）はこの保証の対象外（5.2、5.3）。
- panicはアンワインドしない（`with` の `close` 式も実行しない。4.4）。メッセージを標準エラーに出して即座にプロセスを中断する（終了コード101。デッドロック検出でも同じ終了コード101になるが、その検出は`panics never`の約束の対象外、5.2）。捕捉できない。スレッド内のpanicもプロセス全体を中断する。panic中にDropは走らない。Dropが `panics never` である制約（4.4）と両立する。
- スタックオーバーフローはpanic（101）ではなく、呼び出しの深さの上限による資源の上限での停止（標準エラーに `stack overflow`、終了コード102。上限の値は5.3）であり、`panics never` の保証の対象外。C から呼ばれるコールバック（3.8）の中で起きても同じで、C のフレームを越えて巻き戻さずにプロセスを止める。

### 5.3 スタックと再帰

- `panics never` の関数が再帰（相互再帰、`dyn` / 関数ポインタ経由を含む）するなら、ヘッダに `stack <バイト数>` が必須（例: `... panics never stack 4096`。無ければE4010）。コンパイラが当該関数を根とする呼び出しグラフの最大スタック使用量を静的に計算し、宣言値を超えればコンパイルエラー（E4012）。間接呼び出しは、呼び出し先の `uses` と `panics` が（部分型の意味で）一致する全関数を候補として計算する（`&dyn` / `Box<dyn>` 越しの呼び出しは、そのトレイトの全 `impl` の当該メソッドが候補）。
- 呼び出しの深さの上限: すべての実行系（木走査・VM・KIR の参照実行器・ネイティブ（LLVM）・wasm32）で、同時に生きている呼び出し（入口 `main` を 1 回目と数える）が **100000** を超える呼び出しを始めようとすると、標準エラーに `stack overflow` を出して終了コード 102 でプロセスを止める。実行系によらず同じ深さで同じように止まる（スレッドごとに数え、`spawn` したスレッドも同じ上限）。入口を含めて 100000 回目までの呼び出しは通る。この停止は panic（101）ではなく資源の上限による停止で、`panics never` の約束の外（5.2）。`stack N` は 1 回の呼び出しの枠（スタックの使用量）の上界の宣言で、深さは保証しない（`stack` の値が小さくても、深さが 100000 に達すれば 102 で止まる）。ネイティブの主スレッドは 1 GiB 以上、`spawn` したスレッドは 64 MiB のスタックを確保し（仮想メモリの予約）、枠が 1 回あたり約 8 KiB 以下なら主スレッドは上限の深さまで足りる（`selfhost/` の再帰下降の最大の枠は約 5 KiB）。wasm32 の影のスタックは 256 MiB で確保するが、JS エンジン自身の呼び出しスタック（node の主スレッドは約 1 MB）は処理系の外で、先に尽きると trap になる（同梱の実行器 `tools/wasm/run.mjs` / `run_wasi.mjs` は 512 MiB のスタックの Worker で動かす）。木走査は Rust のスタックが先に尽きそうなときも同じ 102 で止める（深さが上限より浅くなりうる）。深さの上限をプログラムの中から変える書き方は次の項。
- 深さの上限を変える書き方は 2 つだけ（決定と理由は `docs/design/設計_深さの上限.md`）。(1) 入口（`kasane.toml` の `entry` が指す関数）のヘッダに `depth M`（`stack N` の次。`M` は 1 以上 10000000 以下の整数、範囲外は E4015）: 主スレッドの上限が `M` になる（省略は 100000）。入口以外の関数・ライブラリの関数に書くと E4014。(2) `spawn` したスレッドは既定の上限が 100000 のままで、深くするスレッドだけ `std.thread.spawn_deep(allocator, f, depth)`（`spawn` と同じ型で、第 3 引数 `depth: usize` がそのスレッドの上限。1〜10000000 に丸める）で上げる。`std.task.spawn_local` のタスクは、タスクを作ったスレッドの上限を使う。深さの数え方は上と同じ（スレッドごと、上限ちょうどの呼び出しまでは通る）。スタックの大きさは上限から決める: 主スレッドは `max(1 GiB, M × 8 KiB + 64 MiB)`、`spawn` したスレッドは 64 MiB（`spawn_deep` は `depth × 8 KiB + 64 MiB`）。1 回の枠が 8 KiB を大きく超える関数を深く再帰させると、深さの上限より先に OS のスタックが尽きるので、ネイティブ・木走査はスタックの残り（底から 1 MiB 手前）を検査して、尽きる前に `stack overflow`・終了コード 102 で止める（SIGSEGV にしない）。VM・KIR の参照実行器は呼び出しの枠を OS のスタックに積まないので、深さの上限だけが働く。
- `stack` は再帰する `panics never` 関数にのみ書ける。それ以外に書くとE4011。再帰しない関数のスタック上界はコンパイラが計算し、外部面に含める（6）。
- 再帰を含む型のDrop glueは自動生成されない。再帰型にはDropの明示実装を要求し、なければE4013。Dropは `uses []` で確保できないため、実装は `unsafe` 許可モジュールでの `unsafe` による解体、または添字（アリーナ）表現で行う。
- `derive [Drop]`（4.3）は、自己再帰する型（再帰が `Box<Self>` / `Option<Box<Self>>` だけ）の破棄を処理系が生成して、E4013を満たす。生成される破棄は反復で、再帰呼び出しをせず、確保もしないので、木・連結リストの深さ（100 万でも）に依らずスタックを使い切らず、確保の失敗もない。手順: 値の再帰でない所有物のフィールドを通常どおり破棄し、子の `Box<Self>`（k 個）を集める。k = 0 なら節の確保を返して作業リストの次へ、k = 1 なら確保を返してその子へ進み、k ≥ 2 なら先頭の子へ降りて残りの k − 1 個を（中身を読み終えた）節の確保自身に「作業の枠」として書き、作業リストに積む（枠が空になったら確保を返す）。作業リストを親の確保の中に置くので、`Vec` も確保の失敗も要らず、破棄は `uses [] panics never` のまま。破棄の順序は未規定（観測できない: 非線形で `Drop` は効果を持てない）。`Vec<Self>` などを経由する再帰、相互再帰は対象外（E2051）。それらは手書きの `Drop`（`unsafe`）か添字（アリーナ）表現にする。実装: 木走査と VM は実行系の値の破棄、KIR / LLVM は型ごとの補助関数 `drop.<FQN>`（`kir_lower_drop.rs`。ネイティブでは `Box<Self>` を `enum` のペイロードに持つ型を下ろせる。`Option<Box<Self>>` の欄を持つ型は KIR の対象外で、デバッグビルドはバンドルに退避し、`--release` では E9040 で止まる）。

### 5.4 その他

- 警告は存在しない。未使用の変数・引数・importもエラー（E1020）。
- ただし `ksn run` に限り、未使用系のエラー（未使用の変数・引数・import）を `"fatal": false` の診断として出力し、実行を続ける。この場合の終了コードはプログラムのものに従う。`ksn check` / `build` / `test` では常にfatal。リリースビルドは常に厳格。
- 新しい検査は次のeditionでのみ有効化する。ただし健全性（借用検査・型検査の穴）の修正は即時適用。版が `0.x` の間（アルファ）はこの限りでなく、言語の仕様・標準ライブラリ・道具は互換性の無い形で変わることがある（`ALPHA.md`）。
- `unsafe` は許可モジュール（3.5）内の名前付きブロックのみ。理由文字列必須: `unsafe "name" "理由" { ... }`（`unsafe {` だけではE0002）。依存の `[unsafe] modules` は、根の `kasane.toml` の `[trusted]` がその依存の今の面の hash を認めたとき（または枠 `/etc/ksn/policy.toml` が覆うとき。G3）だけ効く。依存の `extern` はさらに項目 `link` の承認が要る（無ければE5001。3.5、8.1）。`ksn unsafe` が `unsafe` の一覧と全権の印を示す。

### 5.4.1 Edition 1 の範囲（凍結対象と実験的対象）

Edition 1 は処理系の核だけを凍結する。凍結はまだ行っていない（アルファで寄せられた声を受けてから行う。`ALPHA.md`）。

- 凍結するもの：言語仕様（構文・型・所有権・効果など）、コア標準ライブラリ（`core` / `alloc` / `std` のうち Edition 1 で確定した範囲）、およびツール `check` / `run` / `test` / `build` / `fmt` / `fix` と LSP。実行系は VM と LLVM ネイティブ。
- 実験的で Edition 1 の範囲外：`ui/`（UI）、WASM SPA、パッケージレジストリ / `publish`、セルフホスト（stage1/stage2）、bindgen。これらは Edition 1 の契約には含まず、v1 以降で検討する。

### 5.5 スレッド

- マーカートレイト `core.marker.Send` / `core.marker.Sync` は本体を持たず自動導出される（全フィールド・バリアントのペイロード・タプル要素・配列要素が `Send` なら `Send`、`Sync` なら `Sync`）。`&T` は `T: Sync` のとき `Send`、`&mut T` は `T: Send` のとき `Send`、`&T` / `&mut T` は `T: Sync` のとき `Sync`。`dyn Tr` は `Tr` の `requires` に `core.marker.Send` / `Sync` を含むときのみ `Send` / `Sync`（`alloc.boxed.Box<dyn Tr, A>` も同じ条件で、`A` も `Send` / `Sync` のとき。`alloc.boxed` の手動 `impl` は `T` に `dyn` を取れるので、この規則で表明する）。生ポインタはどちらでもない。基本型・`()`・`!`・`&str`・関数ポインタは `Send` + `Sync`、`[T]` / `[T; N]` は `T` に従う。クロージャは、キャプチャの実際の型（`&a` は `&T`、`&mut a` は `&mut T`、`move a` は `T`）がすべて `Send` / `Sync` のとき `Send` / `Sync`。再帰型の判定は循環を成立とみなす（coinductive）。`dyn Tr` の `requires` はスーパートレイトを推移的に辿る。これらは4.2の自動実装の規則に従う。`alloc.arena.Handle<T>` は `usize` と `u32` だけの値なので自動的に `Send` + `Sync`（単体では何のアクセスも与えない）、`alloc.arena.Arena<T, A>` は `Buf`（生ポインタ）を持つので自動導出は不成立で、`spec/stdlib/alloc/arena.sig` の手動 `impl`（`T` と `A` が `Send` / `Sync` のとき）で表明する。
- `fn std.thread.spawn[A: alloc.alloc.Allocator + core.marker.Send + 'static, F: linear + core.marker.Send + core.ops.FnOnce<(), T, E, P> + 'static, T: linear + core.marker.Send + 'static, E: uses, P: panics](allocator: A, f: F) -> Result<std.thread.JoinHandle<T, A>, std.thread.SpawnError<F>> uses [alloc, thread, E] panics P pub`（確保はアロケータ引数で明示する。4.1。呼び出しの深さの上限を上げたいスレッドは同じ型の `std.thread.spawn_deep(allocator, f, depth: usize)`。5.3）。クロージャの効果 `E` とpanic `P` は `spawn` の呼び出し側が負う。`JoinHandle<T, A>` は線形型で、`join(self)` が消費する（`uses [thread] panics never`。スレッド内のpanicはプロセス中断のため。5.2）。ほかに `std.thread.sleep(milliseconds: u64)`（`uses [thread, time.mono]`）と `std.thread.yield_now()`（`uses [thread]`）がある。
  - `SpawnError<F>`（欄 `code: i32` と、渡した閉包 `closure: F`）は閉包を返すので、閉包が線形の値（`File`・ソケットなど）を取り込んでいれば `SpawnError<F>` も線形で、`Err` の腕は `closure` を取り出して消費しなければならない（捨てると E3003）。型の上では `Err` の腕を書く。
  - 実行時に `Err(SpawnError)` を返すのは、木走査（`--engine=tree`）の試験用の旗（環境変数 `KSN_TEST_SPAWN_FAIL`）のときだけである。VM とネイティブは、スレッドを作れなければ `spawn failed: ...` の panic でプログラムを止める（終了コード 101。`docs/known-limitations.md`）。`spawn` の失敗を全実行系で panic にし、`SpawnError` を除いて `JoinHandle` をそのまま返す形に変える予定（`docs/design/設計_意味の基準.md` の T2）。
  - `'static` の境界を持つ位置（`&'static T` の引数、`'static` 境界の型パラメータ `F` / `T` の型を含む引数。`spawn` / `spawn_local` の `f` を含む）へ渡す値は、型が局所の借用を含みえないか、出どころが `'static` と分かる（文字列リテラル・`const`・`&'static` を返す関数の結果・`&'static` の引数、およびその別名）ものでなければならず、違反は E2037。`&a` / `&mut a` の取り込みを持つクロージャ、参照を持つ型、`'static` 境界のない型パラメータの型、型が決まらない値は局所の借用を含みうるとみなす（fail-closed）。呼び出し先がクロージャ変数・ラッパー関数を介していても同じ。
  - `spawn` の結果型や取り込んだ値の型が `Send` でなければ E2040（取り込みは `move x` なら `T`、`&x` なら `&T` として見る）。
- 線形値のスレッド間 move: `spawn` の `F` と `T`、`channel` の `T` は `linear` を許す（`spawn[.., F: linear + .., T: linear + ..]`）。(1) `capture [move x, ..]` した線形値の義務はクロージャへ移り、クロージャ本体は取り込んだ線形値を全経路で消費しなければならない（クロージャ一般の規則。4.4。消費しないと E3003）。(2) クロージャが線形値を返すとき、`JoinHandle<T, A>` が `T` の義務を運び、`join` が `T` を呼び出し側へ返す（`join` で受けた値は通常の線形束縛）。`JoinHandle` は元から線形なので、`join` しないスレッドは漏れとして報告される。
- チャネル: `fn std.sync.channel[T: linear, A: alloc.alloc.Allocator + core.marker.Send + 'static](allocator: A, capacity: usize) -> Result<(std.sync.Sender<T>, std.sync.Receiver<T>), alloc.alloc.AllocError> uses [alloc]` が線形値も運べるチャネルを作る。`Sender<T>.send` は値を消費する（受信側が落ちていて送れなかったときは `Err(SendError { value })` で値が戻る。値を持ち主が処理する）。`Receiver<T>.recv` は値を返す（`Result<T, std.sync.RecvError>`）。どちらも `uses [thread]`。(1) `Sender<T>` は `T` が線形でも非線形で、落としてよい（キューに残った値の持ち主は受信側であり、送信側を落とすことは「これ以上送らない」を意味するだけ）。(2) `Receiver<T>` は型引数の規則（4.4）により `T` が線形なら線形で、`T` が非線形なら `Drop` が残りの値を破棄する。線形な `Receiver<T>` は `Receiver.close(self) -> Result<(), Receiver<T>>` で消費する。`close` は、ほかに受信側が残っていれば自分の分を畳んで `Ok(())`、最後の受信側でキューが空なら端を閉じて（以後の `send` は `Err`）`Ok(())`、最後の受信側でキューに値が残っているなら閉じずに `Err(self)` でその受信側を返す（呼び出し側は `recv` で残りを受け取り処理してから、また `close` する）。コンテナを返す `close(self) -> Vec<T>` は、コンテナが線形値を持てない（8.3）ことと矛盾するため採らない。残った値の処理を呼び出し側に強いる再試行の形にして、漏れも二重解放も構造的に起こさない。閉じる判定とキューの空の確認は、チャネルの内部ロックの下で 1 回で行う。
- 送信側・受信側の複製: `Sender.clone(self: &Sender<T>) -> Sender<T>` と `Receiver.clone(self: &Receiver<T>) -> Receiver<T>`。どちらも同じチャネルへの端を増やすだけで確保しない（端の参照数を数える）ので、確保に失敗しうる複製の規約（`try_clone`、8.3）ではなく `clone` と呼ぶ。端の参照数が 0 になった側が「閉じた」とみなされる: 送信側がすべて落ちると、キューが空になった `recv` は `Err`、受信側がすべて落ちる（`close` を含む）と `send` は `Err`。受信側を複製すると、1 つのキューから複数のスレッドが仕事を取り合える（各値はどれか 1 つの受信側にだけ渡る）。
- 境界の検査: `fn w[T: core.marker.Send](x: T)` のような利用者の総称の `Send` / `Sync` の境界は、呼び出し側が実引数の型を `spawn` と同じ規則で確かめる（生ポインタを含む型などは E2030）。総称型への手動の `impl[T: core.marker.Send] core.marker.Send for W<T>` は、型パラメータに同じマーカーの境界を書く（E5008）。
- 状態の共有（ワーカープール）: 複数のスレッドが共有する可変の状態（例: ストア）は、`static` の `std.sync.Mutex<T>` に置く。`T` は数でも構造体（`Vec` / `String` / `HashMap` を持つもの）でもよく、初期値は引数なしの `const fn` の呼び出しで書き、最初に使うときに 1 回だけ評価する（`static app.STORE: std.sync.Mutex<app.Store> = std.sync.Mutex.new(app.mk())`）。初期化式は状態を持つ `static` を読み書きしない（E4026）。内部可変の型（`core.sync.Atomic*`・`Mutex`・`RwLock` とそれらを持つ型）は `const` に置けない（E2075）。`lock` は `&self` で受け、`let mut g = app.STORE.lock()` → `g.get_mut()` で書き換える。読みが多い状態は `std.sync.RwLock<T>`（`read` → `get`、`write` → `get` / `get_mut`）。ガードは束縛の終わり（または `core.mem.drop(g)`）まで持たれ、ガードから参照を持ち出すことはできない（E3030）。同じスレッドが持っているロックを取り直すと、どの実行の経路でも deadlock（101、`panics never` の約束の対象外）。共有所有権（`Arc`）は言語に足さない。容量 1 のチャネルに状態を 1 つ入れて持ち回す形（`recv` で取り出し、使い終わったら `send` で戻す）も正しいが、働き手が増えると詰まるので勧めない。ワーカー群は仕事用のチャネル（受信側を複製して共有）から仕事を取る。
- 容量: `channel(allocator, capacity)` の `capacity` は待っている要素の上限（0 は 1 として扱う。待ち合わせ（rendezvous）ではない）。`send` はキューが満杯のあいだ、`recv` が空きを作るか受信側がすべて落ちる（そのときは `Err(SendError { value })`）まで待つ（Rust の `sync_channel` と同じ）。待ち手が全員待ちなら deadlock（101、`panics never` の約束の対象外、`send() on a full channel ...`）。
- 2 つの実行の意味（決定 2026-11-14。同じ `spawn` / `join` / チャネルのプログラムを、実行の経路ごとに次のどちらかで動かす）:
  - 決定的な協調実行（`ksn run` / `ksn test` の既定の VM、廃止予定の木走査 `--engine=tree`、KIR の参照実行器）: スレッドは `spawn` 時には走らせず、`join` と、空のキューへの `recv`（送信側が生きているとき）で、待っている側から 1 つずつ最後まで走らせる（中断はしない）。走らせる順は固定の規則で決まるので、同じプログラムは何度動かしても同じ結果になり、テストは決定的になる。走っているスレッドを中断しないため、どのスレッドを先に走らせても進まないプログラム（往復の要求と応答など）は `deadlock` の panic（終了コード 101）になる。受け付けた接続を全部入れて送信側を落としてから `join` する形のプールは、この方式でネイティブと同じ結果になる。VM と参照実行器のスレッドの表は 1024 項目で、`join` していないスレッドが 1024 本あると `thread table full` の panic になる（`join` した項目は、表の末尾から続く分だけ使い回す）。
  - 実スレッド（`ksn build` のネイティブ、LLVM）: `spawn` ごとに OS のスレッド（pthread）を作り、並行に走らせる。スレッドの本数に固定の上限はない（生成できなければ上の `spawn failed` の panic）。スケジュールは非決定で、実行のたびに順序が変わりうる。wasm32 はスレッド（`spawn`・`join`・チャネル・`Mutex`）を持たず、`ksn build --target wasm32-*` は E9040 で止まる。
  - 容量と実行の意味: 実スレッドでは満杯の `send` は実際に待つ。協調実行は、待つ代わりに保留のスレッドがあるか、上の枠が同じチャネルの `recv` で止まっているあいだだけ、容量を超えて値を持てる（受け手がいずれ引き抜くので値の順は同じ）。
  - それ以外（保留のスレッドも、同じチャネルを待つ受け手も無い。`join` や別のチャネルの `recv` で待っている場合を含む）の満杯の `send` は、実スレッドと同じく deadlock（101、`panics never` の約束の対象外）になる。
  - 正しいプログラムの結果: データ競合がないプログラム（共有する可変の値は `Mutex` かチャネルで受け渡し、`Send` / `Sync` の検査を通る）は、結果（標準出力・終了コード・`join` で受けた値）がスケジュールに依存しないなら、2 つの実行で同じ結果になる。上の受け付けたプールの例がこれに当たる。
  - 結果がスケジュールに依存する形: データ競合がなくても、2 つの実行で結果が違いうる。(1) 協調実行では進み、実スレッドでは結果が変わりうる形: 2 本のスレッドがそれぞれ `print_line` し、そのあとで `join` する。協調実行は `join` の順（生成順）に出力し、実スレッドは先に走ったほうから出力する。どちらも正しい実行。(2) 協調実行では進まず、実スレッドでは進む形: メインスレッドが要求をワーカーへ送り、その応答を受けてから次の要求を送る往復。協調実行ではワーカーが走り出すと次の要求を待ったまま完了できないので `deadlock` になる。実スレッドでは進む。同じく、受付ループが件数の上限に達するまでワーカーを `join` しない形は、協調実行では応答が最後まで出ず、実スレッドでは並行に応答する。
  - 結果がスケジュールに依存する形（容量）: 協調実行は、満杯の `send` に出会ったとき保留のスレッドが残っていれば容量を超えて続ける。実スレッドは、そのどのスレッドもこのチャネルから `recv` しないなら deadlock（101、`panics never` の約束の対象外）になる。違いが見えるのは、実スレッドで deadlock するプログラムだけである。
- `ksn test --both`: 協調実行（VM。VM に下ろせないテストは理由を出して木走査）の結果と、LLVM の実行ファイル（実スレッド）の結果を比べ、食い違いは FAILED として報告する。LLVM の実行ファイルを作れないテストは、理由を出してバンドル（インタプリタ同梱）と比べる（`--native-required` を付けるとそのテストを失敗にする）。したがって比べられるのは、結果がスケジュールに依存しないテストだけである。スケジュールに依存するテストは、プログラムが正しくても食い違いになる。テストは `join` や `recv` で出力の順序を決めて書く。(2) の形は、協調実行が `deadlock` の panic、LLVM が進んだ結果になり、食い違いとして現れる。
- 内部可変性の実装と、`core.marker.Send` / `Sync` の手動 `impl` は、`unsafe` 許可モジュール（`kasane.toml` の `[unsafe] modules`）にのみ書ける（違反はE5002）。手動の `Send` / `Sync` の `impl` は、その型を定義したモジュールにだけ書ける（別モジュール・別パッケージの型・標準の型への `impl` は E5010、欄がすべて数値・`bool`・`char` の型のように自動で成り立つ型への `impl` は E5011、同じ型への二重の `impl` は E1114。標準ライブラリ自身は除く）。アトミック型は `core.sync` が提供する（`AtomicBool`・`AtomicU64`・`AtomicUsize` など）。生ポインタを持つ `alloc.raw` / `alloc.boxed` / `alloc.vec` / `alloc.collections` / `alloc.arena` や `std.sync` / `std.thread` は、この規則で `Send` / `Sync` を表明する（例: `impl[T: core.marker.Send, A: alloc.alloc.Allocator + core.marker.Send] core.marker.Send for alloc.vec.Vec<T, A>`）。手動の `impl` があるトレイトについては、自動導出の代わりに手動 `impl` が使われる。参照を保持する型（`std.sync.MutexGuard` と `RwLock` の読み・書きのガード）は、共有して安全な条件を `Sync` の手動 `impl` で表明する（`T: Sync`）。

### 5.6 中断 `suspend`（決定 2026-11-14。第 1 段の決定と実装は 0.10.15）

非同期は `async` / `await` と関数の色分けではなく、効果 `suspend` で入れる。`async` / `await` は予約語のままで、構文としては導入しない。

- 効果: 標準の副作用階層（5.1）に `suspend` を足す。`suspend` は `io.fs.read` などと並ぶ 22 個の葉の 1 つで、子を持たない。意味は「呼び出しの途中で実行を一時中断し、あとで再開しうる」。`uses []` の関数は中断しない。
- どの関数が中断しうるか: ヘッダに `uses [suspend, ..]` を持つ関数と、それを（推論を含む効果の和で）呼ぶ関数だけ。通常の効果の規則に従い、`suspend` を持つ関数は `suspend` を持つ関数（またはそれを許す効果変数 `E`）からしか呼べない。覆わなければ E4001（5.1）。非 `pub` の推論（5.1）も同じ規則で `suspend` を和に含める。部分型は `uses [] ⊆ uses [suspend]` なので、中断しない関数は中断しうる場所に渡せる。逆は不可で、リアルタイムの経路は `uses []` で中断を締め出せる。
- 中断点: `suspend` を持つ関数の呼び出し式が中断点。中断点は呼び出しの位置として見える（`await` のような目印の構文は足さない。呼び出される関数の `uses` が見える情報）。`panics never` と `suspend` は独立で、中断点は panic しない。
- 実行器（executor）: 中断した計算を持ち、再開するスケジューラは標準ライブラリ（`std.task`）が持つ。言語は `suspend` の効果と中断点の意味だけを定め、実行器の API は `std` の規範シグネチャ（8.3、`spec/stdlib/std/task.sig`）に定める（下の「決定 (第 1 段)」）。
- 実現: `uses [suspend]` の関数は、中断点ごとに再開できる状態機械に変換する（`docs/design/設計_KIR.md` 26 章）。実行器は KIR で書かれ（`stage0/src/kir_suspend_exec.kir`、複数スレッドの核は `kir_suspend_exec_mt.kir`）、VM とネイティブが同じものを走らせる。`block_on` は呼んだスレッドの上でタスクを 1 つずつ切り替え、`block_on_threads` はネイティブでは実スレッド（5.5）の上にタスクを載せる。WASM（wasm32）では、ブラウザのイベントループが実行器の外側で、JS の待ちは中断点で JS へ戻り、完了のコールバックで再開する（下の「決定 (第 5 段)」）。
- 線形型・借用との関係: 中断点をまたいで生きる値は、タスクの状態に保存される。(1) 線形値は保存されても義務は消えない（取り消しで枠の値を後始末せずに捨てるのは、解放の要る値を持たない枠に限るので（E4022）、中断の間に義務が失われることはない。通常の規則 E3003 などがそのまま効く）。(2) 中断点をまたぐ `&` / `&mut` 借用は E3050（決定 (第 1 段) 3 を参照）。ロックのガード（`MutexGuard` / `RwLock` の読み・書きのガード）の束縛が中断点の後でも使われる形も E3050（ガードは中断点の前に `core.mem.drop` する）。取り消しの検査 E4022 は、閉包の中の束縛と、Copy でない構造体・配列・タプルの一時値（引数の位置も）の型も見る。
- `Send` との関係: タスクが実行器のスレッド間を移りうるなら、中断点をまたいで生きる全ての値が `Send` でなければならない（5.5）。`block_on` + `spawn_local` は 1 本のスレッドで走るので `Send` を要求しない。WASM は単一スレッドなので `Send` を要求しない。
- 複数スレッドの実行器: `std.task.block_on_threads(allocator, n, f)`（`uses [alloc, thread, E]`、`panics may`）は `n` 本のワーカー（呼んだスレッドを含む）で根のタスク `f` を走らせ、`f` が終わって全タスクが終わったら結果を返す（`block_on` と同じ構造化。入れ子は実行時 panic）。タスクは `std.task.spawn(f)` で作る（`block_on_threads` の中だけ。`block_on` の中で呼ぶ・`block_on_threads` の中で `spawn_local` を呼ぶ、の取り違えは実行時 panic）。`std.thread.spawn` と同じく `A` / `F` / `T` は `core.marker.Send + 'static` で、取り込み・結果が `Send` でなければ E2040、局所の借用を持ち出せば E2037 / E3060。タスクは中断のたびにスレッドを移りうるので、`spawn` / `block_on_threads` のタスクから（呼び出しの推移閉包で）呼ばれる関数の、中断点をまたいで生きる局所は `Send` でなければならない（**E2074**。型パラメータは `T: core.marker.Send` が要る。型や呼び出し先が決まらないときは保守側で誤り）。入口を分けるのは、`Send` を求めるか（`Send` でない値を持つ仕事は `block_on` + `spawn_local`）が意味の違いだから。取り消し（`Task.cancel`）は、まだ始まっていないタスクならすぐ捨て、別のワーカーで走っているタスクは次の中断点で止まる（走っている途中では止めない）。
  - 実行の経路ごとの違い: Linux のネイティブ（LLVM）は `n` 本の実スレッドで並行に走らせ、順序は非決定。ほかのネイティブのターゲットは今は呼んだスレッドの上だけで走る。VM は `n` 本のワーカーを 1 本の OS スレッドの上の協調ワーカーとして走らせ、切り替えは待ち（`sleep`・空の `recv`・満杯の `send`・持たれたロック・`join`・実行器の眠り）と、一定回数ごとのロックの取得・原子操作・時計の呼び出しでだけ起こる（決定的。`docs/design/設計_VM一本化.md` 7 章）。木走査は `n` を無視して、`block_on` と同じ id の順の round-robin で走らせる（`Send` の検査はどれも同じ）。結果がスケジュールに依らないプログラムは、どの実行の経路でも同じ結果になる（5.5）。
  - VM の既知の差: 切り替え点の無い空回りの `loop` で別のタスクの変更を待つ形は止まる。タスクの閉包がチャネルの端を取り込む形は木走査へ退避し、他のタスクを待つと deadlock（101）になることがある。ロックを持ったまま `std.thread.sleep` するタスクがあると、誤って deadlock と判断されることがある。これらはネイティブでは動く（`ALPHA.md`）。
  - wasm32 はスレッドを持たないので `block_on_threads` は E9040 で止まる（`docs/engine-matrix.md`）。
- 実装状況: 第 1 段（下の「決定 (第 1 段)」の範囲）は木走査で実装した（0.10.15）。第 2 段（0.10.18）でネイティブ（KIR / LLVM）と wasm32 を実装した。`uses [suspend]` の関数は、中断点（中断しうる関数の呼び出し）ごとに再開できる状態機械に変換する（枠は `heap` の領域に置き、中断点をまたぐ値は枠へ保存する）。実行器は KIR で書き、`block_on` / `spawn_local` / `yield_now` / `join_task` を下ろす（`docs/design/設計_KIR.md` 26 章）。今の既定の VM（`ksn run` / `ksn test`）も同じ KIR の実行器を走らせ、下ろせない入口は理由を出して木走査へ退避する。木走査と同じ出力と終了コードになる。第 3 段（0.10.21）で `Result` を枠に置けるようにし、ネイティブで E9040 のまま残るのは `Option` の中の `Result`（`Option<Result<..>>`。包みの集成体が `Result` のフィールドを持てない、LLVM の制約）と、枠に置けない型だけになった。`block_on` の結果が `Option<Result<..>>` の形も同じ理由で E9040 のまま。

#### 決定 (第 1 段、0.10.15)

未決の点のうち、第 1 段に必要なものを次のように決めた。第 2 段以降に持ち越した点は最後に挙げる。後の段で置き換えた項目は、その旨を書く。

1. 実行器と API（`std.task`、8.3 に規範シグネチャ）。単一の協調実行器で、タスクは `spawn_local` で作り、`join_task` で結果を受け、`yield_now` で他のタスクへ譲る。
   - `std.task.block_on(f) -> T`: 根のタスクとして `f` を走らせる。`f` が終わったあと、まだ終わっていないタスクを全部待ってから `T` を返す（構造化）。`uses [E]`（`f` の効果）、`panics may`。入れ子は不可（実行時 panic）。
   - `std.task.spawn_local(f) -> std.task.Task<T>`: タスクを作る。走らせるのは `block_on` の中で、他のタスクが譲ったり待ったりしたとき。`f` は `'static`、`uses [E]`、`panics may`（実行器の外で呼ぶと実行時 panic）。
   - `std.task.Task<T>` の欄は非公開で、利用者は作れない（`TcpStream` の記述子と同じ。欄に触れると E1122）。`Task` は作った `block_on` の世代を持ち、別の `block_on` で `join_task` / `cancel` すると実行時 panic。
   - `std.task.yield_now()`: `uses [suspend]`、`panics never`。走れる他のタスクがあれば譲る。実行器の外では何もしない。
   - `Task<T>.join_task(self) -> T`: `uses [suspend]`、`panics may`（循環の待ちは deadlock の panic）。名前を `join` にしないのは、`std.thread.JoinHandle.join`（中断しない）と名前で区別できないため（借用検査の判定は名前で行う）。
2. ハンドル `Task<T>` は線形でない。`join_task` しなくてもよく、`block_on` の終わりで必ず完了させる（取り消しは第 4 段（0.10.28）で `cancel` を追加した。下の「決定 (第 4 段)」）。
3. 中断をまたぐ借用（E3050）。中断点（`uses [suspend]` の関数の呼び出し。関数は解決した定義の `uses`、メソッドは同名の候補のどれかが `suspend` を持てば中断点とみなす）の後で使われる借用は、持ち主（変数・保存場所・同じ式の一時）によらず E3050。中断点の後で使わない借用と、中断点の呼び出しに引数として渡す借用（呼び出しの間だけ生きる）は対象外。関数の参照パラメータ（`fn t.b(p: &t.P)` の `p`）も対象外で、その定義の中で中断点を越えて使える（持ち主が呼び出し元にあり、呼び出し元が呼び出しの間の生存を保証する）。局所の借用は E3050。保守側の規則で、後で緩める余地がある。
4. 実行は決定的な協調実行。タスクの id の順の round-robin で切り替える。中断点で、次の id から順に、走れるタスク、または待っていた相手が終わったタスクを選ぶ。`block_on` の本体は id 0。第 1 段の実装は木走査（`stage0/src/task.rs`）で、タスクごとに OS スレッドを 1 本作り、「今走ってよいのは 1 つ」の合図を渡す。合図を持つスレッドだけがインタプリタに触れるので、値は共有されない。VM とネイティブの `block_on` は KIR の実行器で同じ順に切り替える。`block_on` の実行器には `Send` を要求しない（同時に 1 つしか走らせないことで満たす）。
5. 実行器の境界: `block_on` の効果は `E`（`f` の効果）で、実体化すると `f` 本体の効果になる。呼び出し側は `E` を宣言するので、`f` が中断するとき（`E` に `suspend` が入るとき）だけ `suspend` が要り、中断しない `f` を渡すなら要らない（E4001 は既存の効果の規則のまま）。`block_on` だけの特別な規則（`E` から `suspend` を差し引く形）は作らない。
6. ネイティブ（KIR / LLVM）は第 1 段では下ろさなかった。第 2 段（0.10.18）で下ろした（上の「実装状況」）。
7. 取り消し（タスクの破棄・キャンセル）は第 1 段では入れなかった（第 4 段（0.10.28）で `Task<T>.cancel` を入れた。下の「決定 (第 4 段)」）。取り消せる枠は解放の要る値を持たないことを検査する（E4022）ので、中断中に義務が失われず、線形値の規則は変えない。
8. `dyn Tr<E, P>` の `E` に `suspend` を渡す形は、5.1 の規則どおりに検査する（第 3 段の決定 3 で確かめた）。

第 2 段以降に持ち越した点: (a) ネイティブの実行器（実スレッドの上のタスク）と中断の実装方式（状態機械か別スタックか）、(b) 実行器の `Send` の要求、(c) 中断を実行器の境界で止める規則（`block_on` の `E` からの差し引き）、(d) `Fn*` 境界の効果実引数の書き方（4-6 の結果を待つ）、(e) `std.net` / `std.fs` の `suspend` 版（型で選ぶか、版を分けるか）、(f) 取り消しと、`Task<T>` を線形にするか、(g) 中断をまたぐ借用の緩和（引数の借用、WASM での扱い）、(h) `dyn` 越しの中断の検査。(a) は第 2 段で状態機械に決め、(b) は複数スレッドの実行器（`block_on_threads` と E2074）で、(f) の取り消しは第 4 段で入れた。

#### 決定 (第 3 段、0.10.21)

上の持ち越しのうち、次を決めた。(a) (b) (c) (e) (g) は第 4 段に残した。

1. `Result` の中断（第 2 段の E9040）: 実装した。`Result` を返す中断関数と、`Result` を中断をまたぐ値として持つ形（`block_on` / `spawn_local` の結果の型を含む）を、ネイティブでも木走査と同じ結果にする。枠の中では `Result` をタグ（1 バイト、Err のとき 1）と Ok・Err の 2 つのペイロードの欄に分けて置く。読み書きは、型ごとに変換が作る補助関数 `ksn.res.put<T>` / `ksn.res.get<T>` で行い、タグで分岐して片方の欄だけを読む・書く。`?` を中断関数の中で使う形（`t.step(n)?` の呼び出しを中断点にする形）も、木走査とネイティブで同じ結果になる。E9040 が残るのは `Option<Result<..>>` のように、包みの集成体が `Result` のフィールドを持つ形と、枠に置けない型だけ。
2. 取り消し（f）: 第 3 段では入れなかった。取り消したタスクの枠にある所有する値（`Vec` など）を、中断点ごとに後始末する仕組みが要る。さらに、取り消せる条件（枠に線形の値が無いこと）を検査で保証する規則と、`Task<T>` を線形にするかの決定が要る。第 4 段で、これらを一緒に決めた。
3. `dyn` 越しの中断（h）: 検査は既存の規則どおり、トレイトのメソッドの `uses` で判定する（`dyn` の先のメソッドが `suspend` を持てば、呼び出し側に `suspend` を要求する）。中断するメソッドを `block_on` の中から `dyn` 越しに呼ぶ形が動くこと、`suspend` を宣言しない関数から呼ぶと E4001 になることを確かめた。
4. `Fn*` 境界（d）: 効果実引数 `E` に `suspend` が入る形（`fn t.apply[F: core.ops.FnOnce<(), u32, E, P>, E: uses, P: panics](f: F) -> u32 uses [E]` に中断する閉包を渡す）は、`block_on` の中で実行でき、宣言しない呼び出し側では E4001 になる。4-6 の効果実引数の省略の文法は変えない。
5. wasm32 の JS の Promise を待つ中断（`std.task.await_js` の形）: 第 5 段に送った。方針: JS の完了を待つのは実行器の外側でしかできないので、実行器は「全タスクが JS の完了を待つ」ことを戻り値で返し、`block_on` の呼び出し側を中断点として状態機械に含める。そのため `ksn_main` の戻り値に「待ち」を足し、完了のあと JS が再開の export を呼ぶ ABI を入れる。既存のイベント駆動の SPA（`apps/todo_spa`、`ksn_fetch_done` の形）は変えない。

#### 決定 (第 4 段、取り消し、0.10.28)

第 3 段で持ち越した取り消し（f）を決める。wasm32 の JS の Promise を待つ中断（5.6 の決定 5）は、取り消しとは独立に次の段で決める（下の「決定 (第 5 段)」）。

1. API: `std.task.Task<T>.cancel(self) -> ()`（`uses []`、`panics never`。中断しない）。値を消費する (`cancel(self)`)。二度取り消す・取り消したあとで `join_task` する、は移動済みの値の E3002。
2. 意味: 取り消したタスクは、中断点（取り消されたときに止まっていた場所）で本体を抜けて終わり、結果を持たない。始まる前に取り消したタスクは本体を一度も走らせない。`block_on` の中の取り消しは同期的で、取り消した側は戻ったときには取り消しが済んでいる（`block_on_threads` で別のワーカーが走らせているタスクは、次の中断点で止まる。上の「複数スレッドの実行器」）。取り消しは他のタスクの順（round-robin、決定 4 の第 1 段）を変えない。取り消されたタスクの枠の値は、後始末（解放・線形の義務）を行わずに捨てる。だから 3 の検査で、取り消せる枠は解放の要る値を持たないことを保証する。`join_task` で取り消されたタスクの結果を読むことは型の上で起きない（取り消しは handle を消費する）。実行器には防御として "the task was cancelled" の panic を置く。
3. 検査（E4022。保守側の規則）: `t.cancel()` は、次をすべて満たす `let t = std.task.spawn_local(閉包)` の束縛 `t` でだけ通す（同じ定義の中で、`t` を再代入・再束縛していないこと）。
   - (a) 閉包の結果の型（`fn() -> T` の `T`）が、数・`bool`・`char`・単位・参照・要素のすべてが同様のタプル・`std.task.Task`（番号だけの値）。
   - (b) 閉包の中の束縛（`let`・パラメータ・`match` の腕・`for`）の型と、`move` で取り込んだ局所の型が、(a) と同じ（型が決まらないものは不可）。Copy でない構造体・配列・タプルの一時値（引数の位置のものも）の型も同じ条件を満たすこと。
   - (c) 閉包が、中断しうるユーザの関数を呼ばない（`std.task.yield_now` と `join_task` は可）。ユーザの中断しない関数は、結果が (a) の型なら呼んでよい。
   - (d) 閉包の中のメソッド呼び出しは、レシーバが `Task` か数の型のものだけ（`join_task` を含む）。
   - (e) 取り消す相手が引数・構造体の欄など、`let` の束縛でない handle（出どころが分からない）なら不可。`std.task.Task.cancel(t)` の関数の形は扱わず、メソッドの形 `t.cancel()` だけを通す。
   違反は E4022（`ksn check`。どの実行の経路でも同じ検査）。E4022 は取り消しの一点だけを見るので、`spawn_local` の側は普通に書ける（解放の要る値を持つタスクも作れる。取り消せないだけ）。
4. 実装: 木走査は、取り消したタスクの合図を受けたとき本体を `Err(Ctl::Cancel)` で巻き戻し（エラーにはしない）、取り消した側へ合図を返す。KIR の実行器（VM とネイティブ）は、`ksn.task.cancel` が、タスクが待っている葉の枠（`yield_now` と `join_task` の枠）と、タスクの枠を解放し、状態を「取り消し」（3）にする。実行器の表の項目は欄 `[32]` に「いま待っている葉の枠」を記録する（葉の枠は親の枠が持つ子の枠で、親の枠だけでは解放しきれない）。
5. 残り: 取り消せる条件の広げ（解放の要る値を、中断点ごとの後始末で解放する）、handle の出どころを越える検査（関数の境界・構造体の欄の handle）、`Task<T>` を線形にするか。

#### 決定 (第 5 段、await_js、0.10.29)

wasm32 の JS の Promise を待つ中断（5.6 の決定 5）を実装した。JS の完了を待つのは実行器の外側でしかできないため、`block_on` の呼び出し側を中断点として状態機械に含める。`ksn_main` の戻り値に「待ち」を足し、完了のあと JS が再開の export を呼ぶ ABI を入れる。既存のイベント駆動の SPA（`apps/todo_spa`、`ksn_fetch_done` の形）は変えない。

1. API: `std.task.await_js(handle: u32) -> i32 uses [suspend] panics never`（`spec/stdlib/std/task.sig`）。`handle` は JS 側で作った Promise を識別する番号（JS の import `ksn_timer_start` などが返す）。結果は JS が `ksn_resume(handle, 値)` で渡した `i32`。`uses [suspend]` が必須で、wasm32 だけで使える（木走査・ネイティブでは panic/E9040）。
2. ABI: wasm32 の入口 `ksn_main() -> i32` は、プログラムが終わったときは終了コード（正常 0、Err 1、panic 101 など）、JS の完了を待つときは -1 を返す。待ちの Promise が解決したら、JS は `ksn_resume(handle: i32, value: i32) -> i32` を呼ぶ。その戻り値も同じ決まりで、-1 のあいだは待ちが続く。`ksn_resume` は export され、JS から呼べる。
3. 実行器の形: `block_on` は `ksn.task.run.new` / `ksn.task.run.poll` に変換され、`poll` が全タスクが完了すれば `true`、JS の完了を待つタスクがあれば `false` を返す（`ksn.task.run.poll` の実装は `ksn.task.js_waiting` で待ちがあるかを判定）。入口の包み関数（`ksn_main` の元の鍵の関数）は、最初の `poll` のあと待ちが残っていれば -1 を返す（`ksn_main` の ABI）。再開は `ksn_resume` → `ksn.js.put`（結果を置き場に入れる） → `.resume`（枠を進める） → `.pending`（待ちが残るか）で同じ形を繰り返す。
4. 置き場: JS の完了を待つ結果を一時的に保持する大域の配列 `ksn.js.tab`（16 項目、各 24 バイト：`u32` 状態、`usize` handle、`i32` 値）を使う。`ksn.js.put` は空き項目に handle と値を書く。`ksn.task.await.poll`（葉の中断点）は `ksn.js.take` で自分の handle の値を取り出し、枠の状態を「完了」にして `true` を返す。
5. 検査: `await_js` は wasm32 だけで使える（`ptrwidth` が 32 のときだけ）。木走査では「JS の相手がいない」理由で panic（終了コード 101）。ネイティブの `--release` ビルドは E9040 で止める（`std.task.await_js は wasm32 のビルドだけで使える`）。`ksn check` は wasm32 ターゲットで通す。

## 6. コンパイルとキャッシュ

- 定義ごとに「外部面」を持つ。関数はヘッダ、`type` / `enum` / `trait` は定義全体（フィールドとレイアウトを含む）、ジェネリック関数と `const fn` は定義全体、`const` / `static` は定義全体、`impl` は行全体。今の実装で外部面を使うのはホットリロード（`ksn run --watch`）だけで、外部面の変わらない関数本体の変更だけをその場で差し替える（関数はヘッダの文字列、`type` / `enum` / `trait` / `const` / `static` / `impl` は定義の文面全体を比べる。ハッシュではない。ジェネリック関数の変更は再起動が要る。VM では、本体を持つ非ジェネリックの関数を新しく足すことも反映する）。
- コンパイルの単位はビルド全体。`ksn build` は入口から届く関数（依存パッケージのものを含む）をまとめて KIR に下ろし、単相化し、1 つの LLVM のモジュールにする。`ksn run` / `ksn test` も実行のたびに KIR に下ろす。関数単位のコンパイルと、単相化結果のキャッシュは無い。
- 最適化: `ksn build` のデバッグ（`--release` なし）は LLVM の `-O1`、リリースは `-O3`。
- キャッシュの置き場は `KSN_CACHE_DIR`（既定 `~/.ksn/cache`）。無ければ 0700 で作る。Unix では、自分のものでないか、グループ・他人が書けるときは 1 行出してそのビルドだけ私的な一時の置き場を使う（Windows は検査しない）。置き場には次のものが入る。
  - ビルドキャッシュ: 1 回のビルドを 1 エントリにする。キーは、ksn の版・edition・ビルド種別（debug / release）・ターゲット・バックエンド・clang とその版と追加の引数・パッケージと依存のソースのハッシュ・パッケージの場所・`[native]` のアーカイブ（名前・大きさ・更新時刻）・標準ライブラリ・ksn 実行体の中身。デバッグでは `tests/` も入れる。1 バイト変われば全体を作り直す。エントリはインタプリタ同梱のバンドル（ksn・標準ライブラリ・パッケージと依存の写し）と、作れたときはネイティブの生成物を持ち、中身の SHA-256 の一覧で命中のたびに照合する（合わなければ消して作り直す）。サイズ上限は `KSN_CACHE_MAX`（バイト、既定 2 GiB）で、超えたら最後に使った時刻の古いものから消す（LRU）。作ったばかり・使ったばかりのエントリは `KSN_CACHE_GRACE` 秒（既定 60）消さない。
  - 検査のキャッシュ `<KSN_CACHE_DIR>/check/`: `ksn check` が、ソースファイル 1 本の文面だけで決まる検査（lint・文法）の結果を定義ごとに保存する。キーは ksn 実行体の識別子・ファイルのパス・定義の文面。型・効果・借用などの意味の検査は他の定義に依存するので毎回やり直す。既定で有効（`KSN_CHECK_CACHE=0` で無効）。上限はビルドキャッシュとは別で、`KSN_CHECK_CACHE_MAX`（既定 64 MiB）と `KSN_CHECK_CACHE_ENTRIES`（既定 8192）。
  - 標準ライブラリの構文解析結果 `<KSN_CACHE_DIR>/std/`（キーは ksn 実行体の識別子と全ファイルの文面）。
  - 承認した面の中身の保存庫 `<KSN_CACHE_DIR>/surfaces/`（`ksn lock --diff` が差分の基準に使う。8.1）。ビルドキャッシュの掃除で消えうる。
- 壊れた・合わないキャッシュは黙って捨てて作り直す。書き込みは一時ファイルからの `rename` で置き換えるので、同時に動く `ksn` が中途半端なものを読まない。

## 7. ツール

| コマンド | 内容 |
| --- | --- |
| `ksn get <FQN>` | 定義全体を出力（抽出の正） |
| `ksn get --derived <FQN>` | deriveで生成された実装を出力 |
| `ksn sig <FQN>` | ヘッダ1行のみ出力 |
| `ksn unsafe [--json]` | 読み出し専用の `unsafe` の一覧。パッケージと依存ごとに、`[unsafe] modules`・`[native]` のライブラリ・手動の `core.marker.Send` / `Sync` の `impl`・`unsafe "名前" "理由"` のブロック・`extern`（`link` 名つき）・生ポインタを持つ型を、ファイルと行つきで出す（ルート、依存は名前順。同じ入力なら出力も同じ）。各パッケージに全権の印（`full power: yes (unsafe, link, native)` などと、全権の依存を経由するか）を添える。`unsafe impl` の書き方は無く、レビューの見る場所はこの一覧で補う（3.8・5.5） |
| `ksn refs <FQN>` | 参照元一覧（参照解析の正。`impls` 経由・ジェネリック経由の参照を含む） |
| `ksn rename [--dry-run] <旧FQN> <新FQN>` | ヘッダ・`end`・参照元・ファイルパスを一括更新。衝突があれば何も変更せず失敗 |
| `ksn fmt [--check] [<パス>…]` | 正規形へ整形（冪等）。`--check` は差分があれば終了コード1。パスを付けると、パッケージの外のファイル・ディレクトリを整形だけする（検査はしない） |
| `ksn check [--json] [--native] [--signatures-only] [--target <T>]` | 型・所有権・副作用の検査。`--json` は1診断1行（7.1）。`--native` は通常の検査に加え、ネイティブ（KIR）に下ろせない関数を非致命の警告 W9040 で指す（`ksn build --release` の E9040 を先に見るため）。`--signatures-only` は本体の無い `fn`（ヘッダの直後に `end`）を本体なしの宣言として検査する（`build` / `run` / `test` は受けない、E0067）。`--target` は検査の対象ターゲット（4.5。wasm32 の幅で `usize` / `isize` を範囲検査）。全権の依存があれば、診断の後に全権の印の要約を 1 行出す（`--json` では `{"full_power": …, "via_full_power": …}` の 1 行）。合否は変えない |
| `ksn context <FQN>` | 定義全体と、そこから参照される定義の署名（型・列挙は全体）を出力する。小さな文脈で1定義を読み書きするための表示。LLM は `ksn index` で FQN を探し、この表示か `ksn get <FQN>` で読む |
| `ksn doc [--std] [--private]` | 公開 API の静的 HTML を `target/doc/` に作る（`--std` は標準ライブラリを `target/doc/std/` に、`--private` は非公開も載せる）。`///` の本文・モジュールの説明・リンク・コード例の表示（3.2）を載せる。リンク切れは E1125 で終了コード 1（ページは書かない） |
| `ksn index [--std]` | LLM 向けの索引。定義ごとに 1 行の JSON を、FQN のバイト順で出す。欄は `fqn` `kind` `file` `start` `end`（行番号は出力のたびに計算し、ソースや文書には書かない）`header` `doc`（`///` の本文）`uses` `panics`（推論済み）`tests`（その定義を対象にする `test` の FQN）`pub`。既定はパッケージの全定義（非公開も含む。`pub` 欄で区別する）。`--std` で標準ライブラリの公開定義を足す。モジュールの説明のあるモジュールは種別 `module` の行になる。LLM は索引で FQN を探し、`ksn get <FQN>` で読む |
| `ksn fix` | 構文として読めない Rust 風の表面の形のうち、直し方が 1 つに決まるもの（1 行のブロック・`enum X: A, B` など）を正規形へ書き換え、次に `ksn check` の診断に付いた修正案（`fix`）をすべて適用し、`ksn fmt` で整える（例: 未使用の `_` 化、`let _ = e` と値を捨てる式文の `core.mem.drop`、存在しないメソッド名の近い名前への置換）。`kasane.toml` の `[trusted]` は書かない |
| `ksn build [--release] [--allow-bundle] [--target <T>] [--backend llvm\|c] [--emit-llvm <ファイル>] [--emit obj <ファイル>]` | ビルド（下の「`ksn build`」の項） |
| `ksn test [--both [--native-required]] [--doc] [--json] [--engine=vm\|tree\|both] [<FQN接頭辞>]` | テスト実行（`src/` の単体テストと `tests/` の統合テスト。3.2）。テストは名前の順に 1 つずつ走らせ、panic は失敗。実行系は `ksn run` と同じ（既定は VM）。`--both` は、各テストを LLVM でネイティブにしたものとも走らせて結果が一致することを確かめる（ネイティブに下ろせないテストは理由を出してバンドルで走らせる。`--native-required` を足すとそれを失敗にする）。`--engine=both` は木走査と VM の結果を比べる。`--doc` は `///` のコード例（3.2）だけを実行する（既定の `ksn test` は例も実行する） |
| `ksn run [--watch] [-- <引数>…]` | 実行。既定は VM（KIR のバイトコードインタプリタ）。VM に下ろせない形は理由を標準エラーに出して木走査へ退避する。`--engine=tree`（か `KSN_ENGINE=tree`）で木走査、`--engine=vm`（か `KSN_ENGINE=vm`）は退避せず理由を出して失敗する。手書きの `Drop` を持つパッケージは常に VM で走り、VM に下ろせなければ失敗する。`--watch` はホットリロード（6）。`extern` 呼び出しはホストのCライブラリを動的に呼ぶ（3.8。x86_64 Linux では、整数・ポインタ・浮動小数・`bool` の引数と `layout c` の構造体の値渡し・値返し・コールバックを自前の呼び出し機構で行い、引数の個数の上限はない。生ポインタ操作（`core.ptr`）もインタプリタで動く） |
| `ksn debug [--json] [--test <FQN>] [-- <引数>]` / `ksn test --debug <FQN>` / `ksn dap` | ソースレベル・デバッガ。既定は VM の上で動き、`--engine=tree` で木走査の上で動く。ブレークポイント（`ファイル:行`・関数のFQN・条件付き）、step in / over / out、呼び出し列とローカル変数、panic での停止、テスト1つのデバッグ。`ksn debug` は標準入力の1行1コマンド（`--json` は1事件1行のJSON）、`ksn dap` は Debug Adapter Protocol（エディタ用）。条件と `print` の式は `uses [] panics never` の範囲だけを評価する |
| `ksn lsp` | Language Server Protocol のサーバ（標準入出力）。検査・定義・参照・改名・整形は CLI と同じものを使う |
| `ksn new <名前>` | パッケージ雛形（`kasane.toml`、`kasane.lock`、`src/<名前>.ksn`）を作る。予約の名前（`ksn` など）は拒む |
| （非推奨） `ksn strip [--check]` / `ksn sync [<モジュール>] [--drop-lost\|--keep-lost] [--take ksnh\|ksn]` | `.ksnh`（コメントを書く形）と `.ksn` の行き来。`strip` は `.ksnh` からコメントを外して横の `.ksn` を書く（`--check` は書かず食い違いだけ出す）。`sync` は変わった `.ksn` の上に `.ksnh` のコメントを付け直す |
| `ksn bindgen <定義ファイル>` / `ksn bindgen --c <header.h> [--prefix <名前>] --link <名前> -o <出力.ksnh>` | 束縛の生成。前者は wasm32 の JS との接続（7.2）、後者は C のヘッダから `extern` を作る（libclang を実行時に開く。`--link` はライブラリの名前で、パスやファイル名は拒む） |
| `ksn vendor` | git 依存（推移的なものを含む）を取得元から取り直し、`vendor/<名前>/` に複製する。`kasane.lock` に記録があれば、その hash と照合してから複製する |
| `ksn lock --accept <依存>[@<トークン>]…` / `--accept --all` / `--diff` / `--upgrade` | `kasane.lock`（版 4）の公開の署名と効果の記録を扱う（8.1）。`--diff` は書かずに、依存ごとの差分と承認のトークン `依存@<8桁>` を出す（差があれば終了コード 1）。`--accept` は今のヘッダを記録し直す（`hash` は保つ）。効果の広がり（E9060）・`[trusted]` の面の hash の変化（E9063）・全権の印や経由の増加は、`--diff` が出したトークンを添えた `--accept 依存@<トークン>` でしか承認できず、名前だけと `--all` は拒む（何も書かず終了コード 2）。トークンでの承認は、人が書いた根の `[trusted]` の項目に今の面の hash も書く。`--upgrade` は版 1〜3 を版 4 に移す（記録を保ち、記録の無い依存には記録を作らない。E9048） |
| `sudo ksn approve <依存>@<トークン>…` / `sudo ksn approve --baseline` | G4（`/etc/ksn/policy.toml` に `approvals = "root"`）のときの承認。`ksn lock --accept` と同じ門を通したうえで、承認した状態を root の持ち物の `/etc/ksn/approvals/` に記録する。`--baseline` は今の `kasane.lock` と `[trusted]` をそのまま記録する（人が先に読む）。実効 uid が root でなければ終了コード 2 |
| `ksn update [<名前>]` | 依存を再解決し `kasane.lock` を書く。`git` 依存は取得元から取り直してハッシュを記録する。`<名前>` を付けるとその依存だけを取り直し、ほかの記録は保つ。公開の署名と効果の記録が既にある依存は、その記録を書き換えない（書き換えは `ksn lock --accept`）。記録の無い依存（初めての依存）にも記録を作らず、`ksn lock --diff` のトークンでの承認に回す |
| `ksn git tags <url>` / `ksn registry index <レジストリ> <名前> [--offline]` / `ksn publish --registry <url\|パス>` / `ksn yank [--undo] --registry <url\|パス> <名前> <版>` | 版つきの依存とレジストリの道具（8.1）。`git tags` は `vMAJOR.MINOR.PATCH` のタグを版順に、`registry index` は索引の版（yanked を除く）を出す。`publish` は検査・整形・試験と版とタグを確かめて索引に 1 版を足す。`yank` は版の yanked の印を切り替える |
| `ksn explain <Exxxx>` | 診断コードの説明を出力（`W9040` も） |

- パッケージのコマンドは、パッケージ直下かその下のディレクトリで実行する（`kasane.toml` を上へ探す）。`ksn help <コマンド>` と `ksn <コマンド> --help` は使い方を出す。
- ツールの終了コード: 成功0、検査/テスト失敗1、内部エラー2。使い方の誤りと、承認の門での拒否も 2。ツール自身の失敗は標準エラーに `ksn:` で始まる行を出す。`ksn run` の終了コードはプログラムのもの（`Err` なら1、panicなら101、呼び出しの深さの上限を超えたら102、`std.process.exit(n)` なら n）で、ツールの終了コードとは独立。
- エントリポイント（3.6の `entry`）の戻り値は `()`、`Result<(), E>`、`!` のどれか（ほかは E4016）。`()` と `Ok(())` は終了コード 0。`Err(e)` なら標準エラーに `Error: <e の Debug 表示>` を出して終了コード1。

#### `ksn build`

- ネイティブ生成のバックエンドは LLVM（`--backend llvm`、既定）。KIR から LLVM IR を作り、デバッグ・リリースとも LLVM で機械語にする。既定のビルドの ksn は LLVM 20 と lld を組み込んでいるので、外の clang とリンカは要らない（組み込みの無い ksn、`KSN_CODEGEN=clang`、`KSN_LINKER=external` では clang と外のリンカを使う）。外の道具を差し替える環境変数（`KSN_CLANG`・`KSN_CLANG_ARGS`・`KSN_CODEGEN`・`KSN_LINKER`・`KSN_SYSROOT`・`KSN_WASM_LD`・`KSN_THREAD_MAIN`）は旗 `--untrusted-toolchain` を付けた `build`・`kir --native/--llvm`・`test --both` だけが読み、旗なしで設定されていればE9044で止まる。旗なしの `--release` は組み込みの道具だけを使い、組み込みの無い ksn ではE9040で止まる。LLVM が要るのはネイティブ生成だけで、`check` / `run` / `test` は LLVM なしで動く。
- ネイティブ生成は LLVM（`--backend llvm`、既定）だけ。C バックエンド（`--backend c`）と Cranelift（`--backend clif`）は削除済みで、指定すると廃止を告げて `--backend llvm` を案内し、E9040 で失敗する。
- `--target` は `x86_64-linux-gnu` / `aarch64-linux-gnu` / `x86_64-windows-gnu`（MinGW-w64、出力は `.exe`）/ `aarch64-apple-darwin` / `x86_64-apple-darwin` / `wasm32-unknown-unknown` / `wasm32-wasi`（省略・`host` は今の機械。wasm32 は 7.2）。LLVM IR に `target triple` と `target datalayout` を書く。C の開発ファイルと libc は対象ごとの既定の場所から探す（aarch64 は `/usr/aarch64-linux-gnu`、Windows は `/usr/x86_64-w64-mingw32`）。`KSN_SYSROOT` で上書きする（旗 `--untrusted-toolchain` の下）。macOS 向けのリンクには macOS SDK が要り、`KSN_SYSROOT`（旗の下）が無ければ理由を出して失敗する。対応しない三つ組は E9040 で理由（対応一覧）を出す。
- 出力の場所は `target/{debug,release}/`、`--target` を付けたときは `target/<三つ組>/{debug,release}/`。実行ファイルの名前は `<名前>`（拡張子なし。`x86_64-windows-gnu` は `<名前>.exe`、wasm32 は `<名前>.wasm`）。最後の行 `built: <パス> (native)` か `built: <パス> (interpreter bundle: …)` が作ったものを示し、`target/<…>/.ksn-artifact`（中身は `native` か `bundle`）にも書く。前のビルドの `<名前>.native` は残さない。
- デバッグ（`--release` なし）は出力の場所にインタプリタ同梱のバンドル（起動スクリプト `<名前>` と Windows 用の `<名前>.cmd`）も置く。ネイティブが作れたときは `<名前>` がその実行ファイルになる。ネイティブ生成できないプログラムは、理由を出してバンドルだけにし、終了コード 0 で終わる。ただし手書きの `core.ops.Drop` を持つパッケージは、バンドルが `Drop` を呼ばないので退避せず E9040 で止まる。
- `--release` はバンドルを置かず、ネイティブの実行ファイルだけを作る。作れなければ退避せず、理由を出して E9040 で終了コード 1 にする（成果物を残さない）。`--allow-bundle` を付けると、`--release` でも退避を許す（理由を出し、終了コード 0。手書きの `Drop` があれば許さない）。ライブラリパッケージ（`entry` なし）は実行ファイルを作らないので、`--release` でも退避扱い（終了コード 0）。LLVM・clang・リンカが無い・失敗した場合も、下ろせない場合と同じ扱い。
- 対象が今の機械でないときは、バンドル（ホストの ksn）を作らず、ネイティブが作れなければ理由を出して E9040 で終了コード 1。
- `--emit-llvm <ファイル>` はネイティブを作らず、LLVM IR（`.ll`）を `<ファイル>` に書き出す（入口の `main` とランタイムの宣言を含む）。`--emit obj <ファイル>` はリンクせずに目的ファイル（`.o`）だけを書き出す（組み込みの LLVM が要る）。どちらも `entry` が要る。

### 7.1 診断

- 固定の診断コード `Exxxx`。範囲: E0xxx 字句・構文・正規形、E1xxx 名前・モジュール・可視性、E2xxx 型・トレイト、E3xxx 所有権・借用・線形型、E4xxx 副作用・panic・スタック、E5xxx `unsafe` の許可と `extern`、E9xxx ツール・パッケージ・依存の承認。非致命の警告は `W` で始まる（今は `ksn check --native` の W9040 だけ）。個々のコードの説明は `ksn explain` が正。
- JSONの1行は `{"code": "E0001", "fatal": true, "fqn": "...", "file": "...", "line": 1, "col": 1, "message": "...", "fix": [{"file": "...", "line": 1, "col": 1, "end_line": 1, "end_col": 10, "replace": "..."}]}`。`fix` の範囲は半開区間、`line` と `col` は1始まり、`col` はUnicodeスカラ値単位。挿入は開始＝終了。修正案がなければ `fix` は空配列。定義の外の診断は `"fqn": null`、ファイルに結び付かない診断は `"file": null`。`.ksnh` の診断は `file` と `line` を対応する `.ksn` のものにし、`.ksnh` の行を `ksnh_line` に足す。
- 人向けの出力は `ファイル:行:列: コード: 文面` の1行で、致命の診断には該当するソース行と列を示す `^` の行を添える。非致命の診断はコードの後ろに ` (non-fatal)` が付く。ファイルに結び付かない診断は位置の代わりに `<project>` を出す。修正案のある診断は文面の末尾に `` (`ksn fix` で直せる) `` が付く。
- 診断の順序は、ファイルパス → 行 → 列 → コードで安定。

### 7.2 WASM ABI（`wasm32-unknown-unknown`）

`ksn build --target wasm32-unknown-unknown` は、LLVM IR を素の `.wasm` にする（`target/wasm32-unknown-unknown/<debug|release>/<名前>.wasm`）。既定のビルドの ksn は組み込みの LLVM と lld で作り、組み込みが無いときは clang（wasm32）と `wasm-ld` を使う（`KSN_CLANG` / `KSN_WASM_LD` で上書き。上書きは旗 `--untrusted-toolchain` の下。`wasm-ld` の既定は `wasm-ld-20`）。実行時の C（`stage0/src/wasm/rt.c` と `kir_rt.c`）も一緒につなぐ。ブラウザが主目標で、WASI は要らない（ファイル・ソケット・時刻は外へ出す形にせず、対応しないものは理由つきで止める）。WASI が要るときは `wasm32-wasi`（下の「WASI の項」）を使う。

- ポインタの幅は 32 ビット。`usize` / `isize` / 生ポインタ / 参照は i32、`size_of` もそれに従う（4.5）。データレイアウトは `e-m:e-p:32:32-…-ni:1:10:20`。
- import は `env` の 2 つ（使うものだけ付く）と、JS の関数の import（下の「JS との接続」）:
  - `ksn_write(fd: i32, ptr: i32, len: i32) -> i32`: 線形メモリの `[ptr, ptr+len)` を `fd`（1 = 標準出力、2 = 標準エラー）へ書く。書けたバイト数、失敗は負。`std.io.print_line` などの出力と、panic の文言・`Error: …` はこれで出す。
  - `ksn_exit(code: i32)`: 終了する。戻らない（呼び出し元へは戻らず、ホストが終了コードを受け取る）。
- export は次のとおり:
  - `memory`: 線形メモリ。確保はこの上の `malloc` / `realloc` / `free`（空きリスト付きの first-fit、`memory.grow` で伸ばす。上限はホストの都合）。
  - `ksn_main() -> i32`: 入口。戻り値が終了コード。
  - 名前が `ksn_` で始まる関数（FQN の最後の成分。`ksn_rt_` と `ksn_main` は予約）: その名前で export される（`wasm-export-name`）。JS から呼べる（イベントの受け口など）。引数・戻り値は整数・ポインタ・`bool`・`()` だけ（構造体は不可、E9040）。同じ名前の関数が二つあれば E9040。
- JS との接続: Kasane の `extern` の `link "env:名前"` は、JS の `env.名前` の import になる（wasm32 だけ。ほかの三つ組では理由つきで失敗する）。`env:` はライブラリの名前の制限（`c`・`m`・`[native]` の名前だけ。Windows の `msvcrt` も例外。3.8）の外にある。宣言の形は `extern app.dom.create(tag_ptr: *const u8, tag_len: usize) -> u32 link "env:ksn_dom_create"`。引数・戻り値は整数・ポインタ・`bool`・`()` の ABI のスカラーに限る。文字列は `(ptr: *const u8, len: usize)` の 2 つの引数で渡す（UTF-8、線形メモリ上）。JS が文字列を Kasane に返すときは、呼び出し側が渡した `(ptr, cap)` の領域へ書き、書いた長さを返す（`ksn bindgen` が生成する形）。`link "env:名前"` は C の関数のリンクではないので、`ksn check` は通るが `ksn build`（ネイティブ）では解決されない。
- `ksn bindgen <定義ファイル>`: 定義ファイル（1 行 1 指定。`module` / `ksn` / `js` / 省略可の `prefix` / `op <名前>` を並べる。`#` は注釈）から、Kasane の `extern`（`<モジュール>.raw_<操作>`、`link "env:<接頭辞><操作>"`）と、`unsafe` の中で呼ぶ安全な関数 `<モジュール>.<操作>`（`pub`）と、JS の接着コード（`makeImports(host)`）を作る。組み込みの操作は DOM の要素の作成・属性・テキスト・子の追加と削除、`listen`（`ksn_event(tag)` を呼ぶ）、入力の値、`localStorage` の get / set、`fetch`（完了は `ksn_fetch_done(tag, status)`、本体は `fetch_body` で読む）。生成したモジュールは `[unsafe] modules` に入れる。定義の誤りは行番号つきで終了コード 2（何も書かない）。
- JS の Promise を待つ中断（`await_js`、5.6）: `std.task.await_js(handle: u32) -> i32 uses [suspend] panics never` を使うとき、wasm32 の入口と再開の export は次の形になる。
  - 入口 `ksn_main() -> i32`: 最初の `poll` のあと、JS の完了を待つタスクがあれば -1 を返す（待ち）。待つタスクがなければ（プログラムが終わっていれば）通常の終了コード（0 / 1 / 101 / 102）。
  - 再開の export `ksn_resume(handle: i32, value: i32) -> i32`: JS が待っていた Promise の結果を渡して再開する。戻り値は `ksn_main` と同じ（待ちなら -1、完了なら終了コード）。プログラムが既に終わっている（正常に終わった、または panic などで `ksn_exit` を呼んだ）ときは、何もせず -2 を返す（ランナーはこの値を無視し、終了コードとしない）。
  - 置き場: 実行器の内部で `ksn.js.tab`（大域の配列、16 項目）を使い、JS が `ksn_resume` で渡した結果を `ksn.js.put` で一時的に保存する。葉の中断点 `ksn.task.await.poll` は `ksn.js.take` で自分の handle の値を取り出す。
  - import: 例では `env.ksn_timer_start(ms: i32) -> u32`（ms 後に値 7 で解決するタイマーを作り番号を返す）を使う。他の JS の関数も `link "env:名前"` で import できる（上の「JS との接続」）。
  - 確かめ方: `node tools/wasm/run_await.mjs <file.wasm>` がこの規約で走らせる（import を与え、`ksn_main` を呼び、待ちなら `ksn_resume` を繰り返して終了コードで終わる）。
- 終了コードは x86_64 のネイティブと同じ: 正常 0、入口が `Err(e)` なら `Error: <e の表示>` を標準エラーに出して 1、panic は `panic: <文言>` を標準エラーに出して 101、呼び出しの深さが上限（既定 100000、5.3）を超えたら `stack overflow` を出して 102。
- 対応しない機能は生成の前に理由つきで失敗する（E9040）: スレッド（`spawn` / `join` / チャネル / `Mutex`）、ファイル（`std.fs`）、ソケット（`std.net`）、外部コマンド（`std.process`）、環境・引数（`std.env`）、実時刻（`std.time.SystemTime`）、単調時計（`std.time.Instant`）と sleep、浮動小数の書式化（表示・文字列化。最短の往復表示に libc の `snprintf` / `strtod` が要る）、C の関数を呼ぶ `extern`（FFI）、`[native]` のライブラリ。
- 確かめ方: `node tools/wasm/run.mjs <file.wasm>` が上の規約で走らせる（import を与え、`ksn_main` を呼んで終了コードで終わる）。`node tools/wasm/run.mjs --abi <file.wasm>` は import と export の一覧を JSON で出す。JS 接続の確かめ（TODO の SPA を偽の DOM で動かす）は `node tools/wasm/spa_check.mjs <web ディレクトリ> <todo_spa.wasm> <API の接頭辞>`（`apps/todo_spa`、`stage0/tests/wasm_spa.rs`）。
- 128 ビット整数の乗除・シフトは wasm32 では LLVM が `__multi3` などの libcall にする。その実装は `stage0/src/wasm/rt.c` が持つ（結果は第 1 引数のポインタへ書く、LLVM の呼び出し規約）。x86_64 の結果と同じ値・同じ範囲の誤りになることは `stage0/tests/wasm_spa.rs` で確かめる。
- 検査 `ksn check --target wasm32-unknown-unknown`: `usize` / `isize` のリテラルを 32 ビットで範囲検査する（4.5）。ほかの検査は変わらない。
- WASI の項（`wasm32-wasi`）: `ksn build --target wasm32-wasi` は同じ LLVM IR を WASI preview 1 の `.wasm` にする（三つ組は `wasm32-wasi`、LLVM の triple は `wasm32-unknown-wasi`、出力は `target/wasm32-wasi/<debug|release>/<名前>.wasm`）。ポインタの幅は 32 ビットで、上の素の wasm と同じ（4.5）。実行時の C に `wasi.c` が加わる。
  - import は `wasi_snapshot_preview1` の関数だけ（`env` の import は付かない）。`link "env:名前"` の JS の関数は、WASI でも `env.名前` の import のまま。
  - export は `memory`、`_start`（入口。`main` を引数つきで呼び、戻り値を `proc_exit` する）、`ksn_` で始まる関数（上の JS との接続の規則のまま）。`ksn_main` は素の wasm と同じく残す。
  - 使う WASI の関数: `fd_write`（標準出力・標準エラー・ファイル）、`fd_read`、`fd_close`、`fd_sync`、`fd_readdir`、`fd_prestat_get`、`path_open`、`path_filestat_get`、`path_unlink_file`、`path_create_directory`、`path_remove_directory`、`path_rename`、`args_sizes_get`・`args_get`、`environ_sizes_get`・`environ_get`、`clock_time_get`（実時刻）、`random_get`（`std.rand.fill_secure` と `Rng.from_entropy` の源）、`proc_exit`。
  - ファイル（`std.fs`）: 相対のパスは前開きのディレクトリ（`fd_prestat_get` で最初に見つかるもの）からの相対。先頭の `/` は外す（絶対パスも前開きの下の相対と読む）。前開きの場所は実行器が決める（`tools/wasm/run_wasi.mjs --dir <dir>`、省略はカレント）。ホストの外へ出るパスはホストが拒む。
  - エラー: `std.io.Error` の `kind` は素の wasm と同じ規約。`code` は OS のエラー番号で、WASI の番号を Linux の番号に直した値（`ENOENT` は 2）。
  - 引数・環境（`std.env`）: `arg_count` と `arg` は `args_get` の並びで、`arg(0)` は最初の利用者の引数（プログラム名は含まない）。`var` は `environ_get` の値。
  - 対応しない（E9040、理由つき。生成の前に止める）: スレッド、`std.net`（ソケット）、`std.process`（外部コマンド）、単調時計（`std.time.Instant`）と sleep、浮動小数の表示（書式化）、C の関数を呼ぶ `extern`（FFI）、`[native]` のライブラリ。
  - 確かめ方: `node tools/wasm/run_wasi.mjs <file.wasm> [引数...]` が走らせる（`node:wasi`。終了コードは `proc_exit` の値）。`node tools/wasm/run_wasi.mjs --abi <file.wasm>` は import と export の一覧を JSON で出す。`stage0/tests/wasm_wasi.rs`。

## 8. 各項目の方針

| 項目 | 方針 | 状態 |
| --- | --- | --- |
| 言語名・拡張子 | Kasane、`.ksn`、コマンド `ksn`。衝突調査結果（2026-11-08、Web検索）: 同名のプログラミング言語は見つからず、拡張子 `.ksn` / `.ksnl` に既知のファイル形式はない（近い名前は `.nksn`＝Native Instruments Kontakt、略称KSN＝Kaspersky Security Network）。`ksn` という名前のCLIも crates.io / npm / PyPI / GitHub で見つからなかった（近い名前は PyPI の `ksns`）。唯一の重なりは、Kakoune用フロントエンド「Kasane」（Rust製、Cargoで公開）で、分野が異なるため共存する。混同を避けるため、Cargo等に載せる配布名は `kasane-lang`、文書上の表記は「Kasane言語」とする | 決定（商標の正式調査は公開前に行う） | <!-- ksnl-keep -->
| 実装言語 | Rust | 決定 |
| バックエンド | ネイティブ生成は LLVM（KIR から生成。LLVM はネイティブ生成にのみ必須）。開発時の実行（`ksn run` / `ksn test`）・ホットリロード・デバッガは VM（KIR のバイトコード）。木走査のインタプリタは廃止予定（`docs/design/設計_VM一本化.md`）。LLM による最適化の判断を、KIR 上の判断と LLVM のパスの判断の両方に組み込む（結果を変えない性能の判断だけ。`docs/design/設計_KIR.md`）。Cranelift は 2026-11-14 に削除済みで、`--backend clif` は廃止を告げて E9040 で失敗する（7） | 決定（2026-11-13 に Cranelift から変更） |
| モジュール | 1ファイル=1モジュール。既定は非公開、`pub` はヘッダ末尾（3.1） | 確定（2026-11-26） |
| エラー | `Result` と `?`（`derive [From]` の `enum` へ 1 段だけ包む）。例外なし | 確定（2026-11-26） |
| 並行性 | スレッド＋チャネル、Send/Sync（5.5）。非同期は `std.task`（`suspend` の効果。単一スレッドの協調実行器 `block_on` と、複数スレッドの実行器 `block_on_threads` + `spawn`、5.6） | 確定（2026-11-26） |
| FFI | C ABIのみ、`unsafe` 許可モジュール限定（3.8）。`extern` は `link "<ライブラリ>:記号"` が必須で、ライブラリは論理名 `c`（libc）・`m`（libm）か、宣言したパッケージの `[native]` に挙げた名前だけ（lib の無い形は E1031、パス・ファイル名・`[native]` に無い名前は E1032。wasm の `env:` と Windows の `msvcrt` は制限の外）。依存の `unsafe`・`extern`・`[native]` は根の `[trusted]` の承認があるとき（または枠が覆うとき）だけ効く（8.1.1、8.1.3） | 確定（2026-12-06。link の制限と `[trusted]` は信頼の変換 段 1a） |
| コンパイル時評価 | `const fn` のみ。マクロなし（deriveは組み込み） | 確定（2026-11-26） |
| 字句 | 3.7参照 | 確定（2026-11-26） |
| テスト・doc | `test` 定義（3.2）。doc は直前行の `///`。モジュールの説明は先頭の `///` と空行 1 行、本文は Markdown の部分集合・FQN のリンク・`ksn` の囲みのコード例（3.2）。索引は `ksn index`（7） | 確定 |
| 標準ライブラリ | core / alloc / std の3階層（8.2）。数学関数はcoreに自前実装（libm非依存） | 確定（2026-11-26） |
| パッケージ | `kasane.toml` と `kasane.lock`、内容ハッシュ、依存の版、公開の署名と効果の記録と承認の門、根の `[trusted]` による依存の全権の承認、ベンダリング標準（8.1）。公開するパッケージは `.ksn` だけを持つ。レジストリ（`ksn publish --registry`）は実験的で Edition 1 の外 | 確定（2026-12-06） |
| 挙動一致 | 固定幅整数、IEEE 754厳密（丸めはroundTiesToEven、FMA縮約・fast-math禁止、`f32` は `f32` 精度で演算）、評価順は左から右。この一致は VM（`ksn run` / `ksn test`）と LLVM のネイティブの間で保証する（木走査は廃止予定）。NaNのビット列は、ビットが見える所（`to_bits`・FFIの引数）で単一のquiet NaNに正規化（演算ごと・メモリへの書き出しごとには行わない。見えない途中のペイロードは実装によらず保証しない。`unsafe` の生ポインタで浮動小数のメモリを整数やバイトとして読んだときのNaNのペイロードも保証しない）。標準HashMapの反復順は挿入順で、削除後も残りの相対順を保つ。一致保証はシングルスレッド・coreの数学関数の範囲で、ポインタの整数化は対象外 | 確定（2026-11-26） |
| 診断出力 | 7.1参照 | 確定（2026-11-26） |
| ターゲット | `x86_64-linux-gnu` / `aarch64-linux-gnu` の Linux と `x86_64-windows-gnu`（MinGW-w64。組み込みの lld でつなぐ。crt・import ライブラリは `/usr/x86_64-w64-mingw32`、`KSN_SYSROOT` で上書き。上書きは旗 `--untrusted-toolchain` の下）を `ksn build --target` で対象にできる（LLVM）。Windows の `extern` は `link "<名前>:記号"` のライブラリを `LoadLibraryA` で引く（`[native] dynamic` の名前は search の下の DLL から引き、`msvcrt` も書ける）。std.process は `CreateProcessW` で動く（シグナルはなく `signal` は常に 0）。構造体の値渡しは未対応。macOS は未対応（クロスコンパイルの対象外は E9040）。wasm32（`wasm32-unknown-unknown` / `wasm32-wasi`）も対象（実験的。`wasm32-unknown-unknown` / `wasm32-wasi` は Edition 1 の外）。 | 確定（2026-11-26。Linux と Windows） |
| 互換性 | edition制（`kasane.toml` の `edition` に整数）。0.xは破壊的変更可、1.0以降は同edition内で後方互換（健全性修正を除く） | 確定（2026-11-26） |
| 文法定義 | `spec/grammar.ebnf` を正とする | 確定（2026-11-26） |
| ホットリロード | 外部面不変の関数本体変更のみ実行中に差し替え。ヘッダ・型定義・ジェネリック関数の変更は再起動 | 確定（2026-11-26。VM で実行） |
| セルフホスト | stage0（Rust）→ stage1 → stage2。stage1とstage2の出力一致で合格。実験的で Edition 1 の外 | 確定（2026-11-26。実験的として） |

### 8.1 パッケージ

`kasane.toml`（プロジェクトルート）:

```toml
[package]
name = "app"
version = "0.1.0"
edition = 1
entry = "app.main"

[unsafe]
modules = ["app.sys"]
native = true

[native]
static = ["vendor/libapphelp.a"]
dynamic = ["m", "SDL3"]
search = ["vendor"]

[trusted]
local = { link = { hash = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef" }, unsafe = { hash = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef" } }

[dependencies]
local = { path = "../local" }
pinned = { git = "https://example.org/pinned.git", rev = "0123456789abcdef0123456789abcdef01234567" }
ranged = { git = "https://example.org/ranged.git", version = ">=1.2.0, <2.0.0" }
exact = { git = "https://example.org/exact.git", version = "=1.2.3" }
registry_pkg = { registry = "https://example.org/kasane-registry.git", version = ">=1.0.0, <2.0.0" }
```

- `kasane.toml` に書ける表は `package`・`unsafe`・`native`・`trusted`・`allow`・`scope`・`dependencies` だけで、他の表と未知のキーはE9007。節の順は `package, unsafe, native, trusted, allow, scope, dependencies` が正規形（`[scope.<依存>]` は `[scope]` の後。`[allow]`・`[scope]` のキーは名前の順で、点を含む名前は引用符で囲む）（`ksn fmt` / E0020。`kasane.toml` と `kasane.lock` も `.ksn` と同じく `ksn check` が正規形と比べる）。
- `[package]` の `name` は最上位モジュール名と一致させる（3.6）。`[a-z][a-z0-9_]*` で（違反はE9003）、予約語（3.7）と予約の名前 `core`・`alloc`・`std`・`ksn` は不可（E9004）。`version` は `MAJOR.MINOR.PATCH`（0 以外の先頭 0、pre-release、build metadata は不可。違反はE9005）。`edition` は整数（違反はE9006）。`entry` は実行可能パッケージのみに書く文字列で（文字列でなければE9007）、省略するとライブラリ。
- `[unsafe]` は省略でき、`modules`（モジュール名の配列）で `unsafe`・`extern`・生ポインタの使用を許すモジュールを列挙する（3.5）。各要素は `[a-z][a-z0-9_]*` を `.` でつないだモジュール名で、自パッケージのモジュール（最上位成分がパッケージ名）でなければならない（形の誤りはE9012）。依存が自分の `[unsafe] modules` に挙げたモジュールは、根の `[trusted]` が認めたとき（または枠が覆うとき）だけ効く（8.1.1、8.1.3）。存在しない入口（`ksn run`）はE9030、未知のキーはE9007。
- `[native]` を持つパッケージ（依存を含む）は `[unsafe]` に `native = true` を書いて明示する（無ければE9024。C のライブラリは起動時にコードを実行できる）。依存の `[native]` は、さらに根の `[trusted]` の `native` の承認が要る（8.1.1）。`ksn unsafe` は `[native]` の全ライブラリを列挙する。`[native] static` のアーカイブは `hash` の対象（差し替えはE9022）。
- `[native]` は省略でき、`static`（静的アーカイブのパスの配列）・`dynamic`（`-l` のライブラリ名の配列）・`search`（リンク時の探索先のディレクトリの配列）で C のライブラリを指定する（3.8）。相対パスはパッケージのルートから。`static` はパッケージの中の相対パスでなければならない（絶対パス・`..` はE9016）。キーの順は `static, dynamic, search` が正規形（`ksn fmt` / E0020）。未知のキーはE9007、形の誤り（表でない・配列でない・文字列でない・空や `-` 始まり・`dynamic` の `:`・パス区切り・拡張子）はE9012。`extern` の `link "<名前>:記号"` に書ける名前は、`static` のアーカイブの名前（`native/libfoo.a` なら `foo`）と `dynamic` の名前（FFI の行）。依存パッケージの `[native]` はリンクに使わず、`kasane.lock` の `native_libs` に記録して比べる（下記）。
- `[trusted]` は根の `kasane.toml` にだけ効く（依存の `kasane.toml` の `[trusted]` は読んでも効かせない）。書き方と意味は8.1.1。
- `[dependencies]` のキーは依存パッケージ名（その最上位モジュール名）。`core`・`alloc`・`std`・`ksn` はE9004、自分自身はE9011。書き方は次の一通りだけとする。
  1. 取得元は `path`、`git`、`registry` のちょうど1つ。
  2. `path` には `rev`・`version`・`tag` を置けない。
  3. `git` には `rev` と `version` のちょうど1つ。`rev` は小文字40桁の16進、`version` は下記の範囲式。
  4. `registry` には `version` が必須で、`rev` は置けない。別のレジストリを直接 URL で指定し、別名や暗黙のレジストリは導入しない。
  5. `name = "1.2.3"` 等の省略形、branch、HEAD、`tag` キーは採らない。Git の版は semver タグに限る。
  6. 依存名・URL・版に同じ意味の別記は許さない。未知のキーはE9007、型・範囲・URL・`rev`・`tag` の誤りはE9008。
- 依存の版に使える範囲文法は次の一つだけとする。

```text
range      := comparator ("," comparator)*
comparator := ("=" | ">=" | "<=" | ">" | "<") version
version    := MAJOR "." MINOR "." PATCH
```

  - 範囲の例は `=1.2.3`、`>=1.2.0, <2.0.0` だけである。比較子の間の空白は `, ` の形だけ。比較子と版の間には空白を置かない。
  - 各版は `MAJOR.MINOR.PATCH` の十進整数。0 以外の先頭 0、pre-release、build metadata は採らない。
  - `^`、`~`、`*`、`x`、ハイフン範囲、`||`、npm の複数形は採らない。
  - Git の候補タグは厳密に `vMAJOR.MINOR.PATCH` だけ。`v1.2` や `release-1` は版ではなく、候補にならない。
  - 同じタグ名が2つのコミットを指すときと、同じ semver に複数のコミットが該当したときは、自動選択せず重複エラーにする。
- `kasane.lock`（TOML、コミット対象）の正規形の例（版4）:

```toml
version = 4

[[package]]
name = "ranged"
source = "git+https://example.org/ranged.git#0123456789abcdef0123456789abcdef01234567"
version = "1.4.0"
hash = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
deps = []
trusted = {}
[[package.api]]
fqn = "ranged.parse.split"
sig = "fn ranged.parse.split(text: &str) -> Option<(&str, &str)> uses [] panics never pub"
```

  - `[[package]]` は依存ごとに1つ（推移的な依存も平らに並べ、名前の順）。キーの順は `name, source, registry, repository, version, hash, deps, native_libs, trusted` で、その後に `[[package.api]]`（`fqn, sig, term`）を FQN のバイト順に並べる。未知のキーとインラインの `package = [...]` はE9007で、黙って無視しない。版4の鍵は信頼の変換 3.5 の表のとおりで、中身を作る段の前の鍵（最上位の `ksn, stdlib, effect_table, scope, full_power, ruleset`、`[[package]]` の `full_power, effects, allow_expand, externs, unsafe_blocks, panic_points, props`、`[[package.api]]` の `term, kir`）は書かれていれば受け、この順で正規形に残す（省いたことと空の値は区別する）。`[[package]]` の `hash` の後の `recorded_from` は L4 の鍵（記録を取ったときのソースの hash。`ksn update` が記録を保ったまま `hash` を進めたときだけ書く）。版4に `unsafe_modules` は無く（E9007）、依存の `[unsafe] modules` は `trusted = { unsafe = { modules = [..] } }` に書く。
  - `version`（最上位）は lock の版。`ksn update`・`ksn lock`・`ksn new` は版4を書く。版1〜3の lock は読めるが、`[[package]]` を持つものは `ksn check`・`ksn update`・`ksn lock --accept` がE9048で止まる。`ksn lock --upgrade` が記録（`api`・`unsafe_modules`・`native_libs`）を保ったまま形だけ版4に移し、新しいものは承認しない。記録の無い依存（版1から）には記録を作らないので、続く check が「記録なし」（E9021）で止まり、人が `ksn lock --diff` を見て `ksn lock --accept` で記録する。`[[package]]` の無い版1〜3の lock（依存の無いパッケージの `version = 1`）は移す記録が無いのでそのまま受ける。
  - 版4の記録（L5）: 依存のある lock は最上位に前提 `ksn`（書いた ksn の版）・`stdlib`（標準ライブラリの `.sig`・`.ksn`・`.ksnh` の相対パスと中身の hash）・`effect_table`（葉の表の版。5.1）を書き、根の `[scope]` があれば正規形の字面を `scope`（表）に写す（Q21: 絶対パスへの解決は `ksn build` で、lock は字面を写す）。記録のある依存の `[[package]]` には `trusted` の後に `full_power = { fns = [..], why = [..] }`（全権の印の理由と、全権の依存を経由するか process.spawn に届く公開の関数）、`effects = { declared = [..], parents = [..], verified = [..] }`（公開の関数と impl の検算した葉の和、extern の申告の葉、その親の要約）、根の `[allow]` の行が親の略記を使うときだけ `allow_expand`（親 → 要承認の子の展開）、`externs`（`fqn`・`link`・`symbol`・`uses`・`panics`・`enforce`）、`unsafe_blocks`（`fqn`・`tag`・`reason`・本体の `body` の hash）を書く。これらの中身の知らない鍵はE9007、型の誤りと正規形でない `scope` の項目はE9021。`allow_expand` は根の `[allow]` の親の略記の展開を固定するもので、上限（E9045）はこの展開で照らし、葉の表の版上げで親に子が増えても `ksn lock --upgrade` や承認は記録のある親の展開を書き換えない（増えた子を許すには人が行に子を書く）。前提が今と違う lock と、記録の鍵（`allow_expand` 以外）の欠けた記録はE9048で、`ksn check`・`ksn update`・`ksn lock --accept` が止まる。`ksn lock --upgrade` は前提を今の値で書き直し、依存が変わっていない（記録を取ったときのソースと記録が今と同じ）依存の欠けた鍵をトークンなしで埋める。それ以外は人が `ksn lock --diff` を見てトークンで承認する（ksn の版上げのたびに止まることは Q19）。
  - 門（L5）: 依存の公開の関数が `full_power.fns` に無いのに全権の印を持てば、check はE9060で止め、`ksn lock --diff` のトークンでしか承認できない。根の `[scope]` が lock の `scope` より広がった（根の追加・前置きの短縮・ポートの範囲の拡大。項目ごとに L2 の包含で見る。パスの包含は成分の前置きで、先頭の `..` の数が同じものどうしだけを比べ、`"/"` は `/proc`・`/sys`・`/dev` を覆わない）ら check はE9060で止め（lock が無ければ、依存の無いパッケージでも空の範囲と比べる）、根のパッケージの名前のトークン `ksn lock --accept <根>@<トークン>` で承認する。狭まりは `note:` で知らせ、`ksn lock --upgrade` などがトークンなしで写す。`ksn lock --diff` は先頭に前提の差分を 1 行ずつ出し、依存ごとの見出しの下に効果の変化を親の単位（`effects under io: +io.fs.write`）で出す。
  - `git` 依存の `source` は manifest の URL ではなく、**解決後の commit**。`git+URL#COMMIT` とし、`tag` を動かしても lock 済み build は変わらない。
  - `registry` 依存の `source` は `registry+<索引のURL>#<commit>` で、`registry = "<索引のURL>"` と取得元のリポジトリ `repository = "<URL>"` も記録し、索引の由来を残す。
  - `path` 依存の `source` は `path+<相対パス>`（常にルートパッケージのディレクトリからの正規化済み相対パス。`..` 可、`/` 区切り）。
  - 版3・4の `version`（`[[package]]` の中）は選んだ package の `kasane.toml` の `package.version`。`git`・`registry` 依存は必須で、食い違いはE9021。`path` 依存は版を記録しない。
  - `hash` は `git`・`registry`・`path` の3種とも持つ（下記の算出）。commit ID だけでなく分配バイト列も固定する。`path` 依存も同じ作業ツリーにあることを信頼の理由にせず記録して照らすので、本体を編集するとE9022で止まり、`ksn update` で記録し直す。
  - `deps` は依存先の `kasane.toml` の `[dependencies]` のキーの並び。
  - 制約文を lock に複製しない。選択済み `version` が manifest の制約を満たすかを検査器が確認する。
  - `ksn update`、`ksn lock`（`--accept` / `--upgrade`）と `sudo ksn approve`（8.1.4）だけが lock を書く。直接編集した lock は正規形からの差分でE0020、`kasane.toml` との食い違いでE9021にする。
- 版2〜4では、3種の依存とも `hash` に加えて**公開の定義の正規のヘッダの全文**を `[[package.api]]`（`fqn` と `sig`、FQN のバイト順）で記録し、`trusted` の `unsafe` の `modules`（版2・3は `unsafe_modules`。以下まとめて `unsafe_modules` と書く）に依存の `[unsafe] modules` を、`native_libs` に依存の `[native]` の C のライブラリ（`static` のパスと `dynamic` の名前を合わせてバイト順、空なら書かない）を記録する（3.8）。記録の対象は `pub` の `fn` / `type` / `enum` / `trait` / `const` / `static`（`type` / `enum` / `trait` は欄・バリアント・メソッドを含む全体）、`impl` 行、トレイトの `impls` の関数のヘッダ（`uses` / `panics` を含む）と、`pub` に関係なくすべての `extern`（鍵 `extern:<FQN>`、`link` 名つきのヘッダ）。`ksn check` / `build` / `test` / `run` は、依存の今の公開のヘッダと記録を比べ、効果が広がった（`uses` が増えた・`panics never` → `may`・`unsafe_modules` が増えた・`extern` が増えた・`extern` の `link` 名が変わった・`native_libs` が増えた）ならE9060、署名が変わった・公開の定義が消えたならE9061、狭まった・公開の定義が増えた・`extern` が消えた・`unsafe_modules` や `native_libs` が減ったならE9062で止める（すべて致命。前 `-` と今 `+` のヘッダの差分を出す。狭まりと追加も、基準を最新に保つために止める）。受け入れ方は8.1.2。`ksn update` は `source` / `hash` / `deps` / `version` を更新するが、記録のある `api`・`unsafe_modules`・`native_libs` は書き換えず、記録の無い依存（初めての依存）にも記録を作らない（`ksn lock --upgrade` も作らない）。記録の無い依存はE9021で、人が `ksn lock --diff` を見て、そのトークンでの `ksn lock --accept 依存@<トークン>` で初めて記録する（名前だけと `--all` は拒む）。
- 効果の比べ方（版4、L4）: ヘッダの中のすべての効果の並び（`uses [..]`・`impls T<[..]>`・`impl T<[..]> for`・境界と総称の実引数の `<[..]>`・関数値の型の `uses [..]`。`<[..]>` は中身がすべて効果の名前か `X: uses` で宣言した効果変数のときだけ）と `panics` を切り出し、残りの字面が同じなら並びごとに包含（5.1 の表。旧い表の親は子を覆う）で比べる（効果の並びだけの書き換えはE9061にしない）。要承認の葉・親・効果変数が増えた・`panics` が広がったならE9060で、依存のソースが記録を取ったときと同じなら「葉の表の版上げで初めて見えた」と文面を分ける。性質の葉（5.1）だけが増えたのは門に掛けず `note:` で知らせ（`time.wall` は目立たせる）、ソースが同じまま狭まったのは精密化として `note:` で知らせる。どちらも `ksn lock --upgrade` がトークンなしで記録を書き直す。依存のソースが変わって狭まったのは今どおりE9062。記録を取ったときのソースの hash は `hash` で、`ksn update` が記録を保ったまま `hash` を進めたときだけ `[[package]]` に `recorded_from` を書いて残す（承認が記録を書き直すと消える）。
- 版4では、依存の総称でない（ライフタイムの引数だけは可）`pub` の `fn` の `[[package.api]]` に停止の印 `term`（`"total"` か `"may_diverge"`。G13）を書く。印は依存を単相化の後の KIR に下ろして判定する（輪が無く、閉路は数え上げのループだけで、間接呼び出し・extern・待つ操作が無く、呼び先も total なら total）。依存のソースに致命の診断があるときは印を書かない。記録の印から total → may_diverge に変わればE9060（広がり。トークンが要る）、may_diverge → total ならE9062で止める。印の1つも無い版4の記録はE9048で、`ksn lock --upgrade` が依存の変わっていない（`hash` と記録が今と同じ）ときだけ今の印で埋める。それ以外はトークンの承認だけが印を書く（名前だけと `--all` は拒む。印の無い記録の依存が変わっていれば `ksn update` も `hash` を進めずE9048で止まる）。記録の `api` にある関数の印が欠けた記録もE9048、`term` の値が `"total"`・`"may_diverge"` 以外ならE9021。dyn のメソッドと解放の呼び出しは間接呼び出しと数える（呼び先の impl は根が足しうる）。
- 取ってきた依存先（`git`・`registry` 依存）の `kasane.toml` が手元を指す依存（`path` 依存か、URL が `https://` でも `ssh://` でもない `git` 依存。ローカルパス・`file://` は `ksn` を起動した場所や利用者の手元の任意のリポジトリを指せる）を持つとE9013（手元を指す依存を持てるのはルートとその `path` 依存先だけ）。`ksn publish` も、出版するパッケージがそうした依存を持てば同じE9013で拒む。
- `hash` の算出: 対象は、パッケージルート直下の `kasane.toml` と `src/` 配下の `*.ksn` と `[native] static` のアーカイブ（`vendor/` `target/` `kasane.lock` は含めない）。パッケージルートは `git` 依存ではリポジトリルート（サブディレクトリ指定は不可）。パスはルートからの相対（先頭 `./` なし、`/` 区切り）で、UTF-8バイト列順に並べる。各ファイルを「パス, 0x00, 内容長(u64 LE), 生バイト列」で連結してSHA-256を取り、`sha256:` + 小文字16進64桁で記す。内容はバイト列のまま（改行変換なし。CRLFは3.7でE0001）。対象のファイルと途中のディレクトリのシンボリックリンクはE9016。
- `kasane.toml` と `kasane.lock` の食い違い（依存集合・`source`・`version`・`deps` の不一致、記録の欠け）はE9021、依存のハッシュ不一致はE9022で、`ksn check` / `build` が失敗する。依存が1つ以上あるのにロックが無い場合は作成せず、E9020で `ksn update` を促す（依存0件ではロックなしでも通る）。ロックの更新は `ksn update [<名前>]`（名前が依存に無ければE9017）と `ksn lock --accept` / `--upgrade`（署名の記録のみ）が行う。
- 依存グラフ全体で同名パッケージは1つの `source` のみ。異なる `source` が現れたらE9014（版の自動調停はしない）。依存先の `kasane.toml` の `name` が依存キーと一致しなければE9011、根に戻る循環はE9015。
- `check` / `build` / `test` / `run` / `vendor` は `kasane.lock` に記録された commit だけを使う。ネットワークに出ず、範囲の候補を選び直さない。`ksn update` だけが registry のスナップショットと Git の remote tag 一覧から候補を選び直す。同じ依存名への制約は積とし、候補は SemVer の数値順で比べ、条件を満たす**最大の版**を選ぶ。積が空ならE9023、満たす版が無ければE9010で、衝突した制約と版を報告する。選択後に子依存の制約が親選択と矛盾しても別の親版へ backtrack しない。
- `ksn vendor` は `git` 依存（推移的なものを含む）を取得元から取り直し、`vendor/<名前>/` に複製する（`.git` は含めない）。`registry` 依存は取得してキャッシュに置く（`vendor/` には複製しない）。`kasane.lock` に記録があり、取得した内容のハッシュがそれと違えば、複製せずE9022で失敗する。`ksn check` / `build` / `test` / `run` はこれらの依存を `vendor/<名前>/`、なければ処理系のキャッシュ（`ksn update` が取得したもの）から読み、どちらにも無ければE9010で `ksn vendor` / `ksn update` を促し、ネットワークには出ない。`vendor/<名前>/` が別の取得元から複製されたものならE9019。依存の取得でネットワークに出るのは `ksn update` と `ksn vendor` だけ。取得の失敗はE9018。`git` の URL は `git clone` が受け付けるもの（`https://` `ssh://` `file://`、ローカルパス。ただし取ってきた依存先が書けるのは `https://` `ssh://` だけで、ほかはE9013）、registry の URL は HTTPS または SSH で、空やオプション風はE9008。`path` 依存はベンダリング対象外で、常に `path` を優先する。ビルド成果物は `target/`。
- 最小レジストリは Git バックエンドの索引を使う（実験的で Edition 1 の外）。中央 HTTP API は不要で、現在の Git 取得・cache・vendor を再利用できる。

```text
kasane-registry.git/
  index/foo.json
  index/bar.json
```

  - package ごとに JSON を分けるので、異なる package の出版が競合しない。
  - `index/<name>.json` は、版の厳密な昇順の配列。entry の形は次の並びだけにする（未知のキーは誤り）。

```json
{"version":"1.2.3","tag":"v1.2.3","repository":"https://example.org/foo.git","commit":"0123456789abcdef0123456789abcdef01234567","hash":"sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","owner":"https://example.org/foo.git","yanked":false}
```

  - `version` は `MAJOR.MINOR.PATCH`、`tag` は `v` + `version` だけ、`commit` は小文字40桁の16進、`hash` は上記の配布 SHA-256。`repository` は source repository、`owner` は出版した source repository の URL。
  - 出版は `ksn publish --registry <URL またはパス>`。作業ツリーがきれいで、HEAD に `v<version>` のタグがあり、`version` が索引の既存のどの版（yank した版を含む）より大きいときだけ、索引に 1 版を足すコミットを作る。パスで指定したレジストリにはそのコミットを反映する。URL（HTTPS/SSH）のレジストリには push せず、足すコミットを示して止まる。同じ name/version は付け替えられない。訂正は yank して新しい version にする。
  - `ksn yank [--undo] --registry <URL またはパス> <name> <version>` で `yanked` を切り替える。`yanked` を true にした版は新しい解決では選ばないが、既存 lock がその版を持つ場合は offline 再現性を保つため usable とする。
  - `core`、`alloc`、`std`、`ksn` は依存名にもパッケージ名にも使えない（E9004）ので、レジストリの同名のパッケージには依存できない。
  - MVP の必須 integrity は immutable commit + 配布 SHA-256 + lock の三重固定である。index entry にも同じ hash を入れる。registry transport は HTTPS/SSH と trusted registry URL を前提にする。SHA-256 は改ざん検出であり、registry 運営者の信頼までは代替しない。
- `core` / `alloc` / `std` はコンパイラ同梱の暗黙の依存で、`kasane.toml` / `kasane.lock` に書かない（版はコンパイラ版で固定）。この3名と `ksn` はパッケージ名として予約し、ユーザーパッケージが名乗るとE9004。`ksn` は処理系が生成する補助の鍵（`ksn.thr.*` など）の名前空間で、定義の FQN やモジュールの道が `ksn` で始まる形もE1001。ユーザーパッケージは `core` / `alloc` / `std` の3つとも参照できる（3.3の「依存のみ」の例外）。

#### 8.1.1 `[trusted]` (依存の全権の承認)

依存の `unsafe`・`extern`・`[native]` は、根の `kasane.toml` の `[trusted]` が認めたとき（または枠が覆うとき。8.1.3）だけ効く。依存自身の `kasane.toml` の `[unsafe] modules` と `native = true` だけでは効かない。`path` の依存も同じである。

- 1 行は「依存名 = { 項目 = { hash = "sha256:<64 桁の小文字の 16 進>" }, ... }」。項目は `unsafe`・`link`・`native` の 3 つだけ（他はE9007）。正規形では項目を名前の順（`link`・`native`・`unsafe`）に並べる。
- 各項目の hash は、依存の**面**の hash である。面とは、その項目で認める力に関わる部分の中身をいう。
  - `unsafe`: 依存の `[unsafe] modules` の文面と、そのモジュールの `src/` の `.ksn`。認めると、依存の `[unsafe] modules` が効く。
  - `link`: 依存の `extern` の正規のヘッダ（`link` 名を含む）を FQN の順に並べたもの。認めると、依存の `extern` の宣言を受ける。`extern` は `unsafe` の中でしか呼べないので、`link` は `unsafe` の承認を前提にする。
  - `native`: 依存の `[native]` の表と、`static` のアーカイブと同じディレクトリ（直下）の C・C++・アセンブリのソースと作る手順（`Makefile` など）。アーカイブのバイト列は入れない。認めると、依存の `[native]` を受ける。
- 面の連結の形は `hash` の算出と同じ。依存の版を上げても面が変わらなければ承認は続き、変われば失効する（E9063。旧 → 新の hash と変わった部品の名前を出す）。
- 承認の無い依存の `unsafe` と `extern` はE5001、`[native]` はE9024で止まる。文面は「根の `[trusted]` に無い」「項目が無い」「承認待ち」「承認が失効した」を言い分け、今の面の hash を並べた書くべき 1 行を示す。
- hash の無い `{}`（`dep = { unsafe = {} }`）は承認待ちで、承認ではない。項目の無い行、中身があるのに `hash` の無い項目、`sha256:` の形でない `hash`・`reviewed_from` はE9012。`reviewed_from` は差分を見た承認の元の面の hash で、失効した項目（E9063）をトークンで承認したときだけ `ksn lock --accept` が書く（初めての承認では書かない）。lock の各 `[[package]]` の `trusted` は根の `[trusted]` のその依存の行の写しで、`reviewed_from` も写す。
- 依存名と項目を書くのは人だけである。`ksn fix` と LSP は `[trusted]` を書かない。hash は、人が書いた項目（承認待ちの `{}`・失効した hash）に、トークンでの承認（8.1.2）が今の値を書く。人が診断の示す hash を書き写してもよい。
- **全権の印。** 効いている許可（根は自分の `[unsafe] modules` と `[native]`、依存は根の `[trusted]`（または枠）の `unsafe`・`link`・`native` の承認）を持つパッケージ（`core`・`alloc`・`std` を除く）は、何でもできるので全権の印を持つ。それに依存するパッケージには「全権の依存を経由」の印が付く。`ksn check` は印があるとき 1 行の要約（`note: full power (…): …; via full power: …`）を出し、`ksn unsafe` は各パッケージに `full power:` の行を出す。印は表示と承認の門（8.1.2）にだけ使い、`ksn check` の合否は変えない。

#### 8.1.2 承認の門 (`ksn lock --diff` とトークン)

依存の変化を受け入れるのは `ksn lock --accept` である。変化のうち、依存にできることを増やしうるものは門に掛かり、人が差分を見た印のトークンが要る。

- 門に掛かる変化: 初めての依存の記録、E9060 の広がり、根の `[trusted]` の面の hash と今の面の食い違い（E9063）と承認待ちの項目、全権の印や「経由」の増加。
- `ksn lock --diff` は lock を書かず、依存ごとに見出し、診断のコードと平易な説明、承認した面の中身と今の中身の部品ごとの unified diff、トークン `依存@<8桁>` を出す。承認した中身がこの機械に無いときと初めての承認では、今の全文を行番号付きで出す。見出しのすぐ下には、ksn が承認した面と今の面から数えた「できることの変化」の要約（`extern` の増減とその使用の回数、unsafe のモジュールと `unsafe` の数、native の変化）と結論の行を出す。制御文字・双方向の書き換え・幅の無い文字などの見えない文字は `\u{XXXX}` で出して警告する。端末では色を付ける（`NO_COLOR` で止める）。
- トークンは今の差分から作る。門に掛かる依存は `ksn lock --accept <依存>@<トークン>` でしか承認できない。名前だけ・`--accept --all`・違うトークン・古い差分のトークンは終了コード 2 で拒み、何も書かない。
- E9061・E9062 だけの依存は、名前だけの `ksn lock --accept <依存>`（`--accept --all` で全部）で通る。
- トークンでの承認は、lock の記録と一緒に、人が書いた `[trusted]` の項目に今の面の hash を書く（`kasane.toml` は正規形で、コメントを保って書く）。
- トークンは `ksn lock --diff` の出力から AI も読める。人の承認を AI が代わりに打てないようにするには 8.1.4 を使う。

#### 8.1.3 枠 (`/etc/ksn/policy.toml`)

枠は、機械の管理者が置く全体の許可である。置き場は `/etc/ksn/policy.toml` の 1 か所だけで、環境変数・利用者の設定・パッケージの中からは上書きできない。Linux 以外では枠は無い。

- ksn は読む前に、ファイルと `/etc/ksn`・`/etc` が root の持ち物で、group と other が書けないことを確かめる。満たさなければ枠を無視して警告を 1 行出す。
- 書けるキーは `effects`（効果の上限の配列）、`[trusted]`（根の `[trusted]` と同じ形。全権の依存の名前と面の hash）、`approvals = "root"`（8.1.4）だけである。
- 根と依存の関数の効果（`uses`）が上限の中にあり、根の `[trusted]` に無い全権の依存の面の hash がすべて枠の `[trusted]` に載っていれば、それらの依存を承認済みとして扱う（検査のたびに計算し直す）。このとき `ksn check` と `ksn lock --diff` は `note: approved by: <依存> (policy sha256:…)` を出す。外れたら、E5001・E9024 が枠からはみ出した所を示す。
- 人が根の `[trusted]` に書いた依存（失効・承認待ちを含む）には枠を効かせない。人の承認からの広がりは、枠の中でも E9063 と E9060 で止まる。
- 前提: AI のアカウントに sudo が無く、ksn の実行体を AI が書けないこと。WSL は Windows の側から `wsl -u root` で root になれるので、そこでは守りが効かない。

#### 8.1.4 root の持ち物の承認 (`sudo ksn approve`)

枠に `approvals = "root"` があると、門に掛かる承認は、人が root で書いた承認の記録でしか効かない。`kasane.lock`・`[trusted]` と `ksn lock --accept` は AI も書け・打てるので、それだけでは人の承認と数えない。

- 承認は `sudo ksn approve <依存>@<トークン>` で行う。トークンの門は `ksn lock --accept` と同じで、lock と `[trusted]` を書いた後に、記録を `/etc/ksn/approvals/<根の正規の絶対パスの sha256 の先頭 16 桁>.toml`（root の持ち物・0644）に書く。承認した面の中身も記録の隣 `/etc/ksn/approvals/surfaces/` に置く。`ksn approve` は実効 uid が root でなければ終了コード 2 で拒む。依存は vendor とキャッシュからだけ読み、ネットワークに出ない。
- 有効なとき、`ksn lock --accept` は門に掛かる依存を終了コード 2 で拒み、`sudo ksn approve` を案内する。`ksn lock --diff` は記録からの差も差分とトークンに入れ、差分の基準を記録の hash にする。
- `ksn check` / `build` / `run` / `test` は、今の lock と `[trusted]` を記録と比べ、門に掛かる差（手で書き換えた広がりを含む。狭まりは止めない）をE9064で止める。記録の無い依存も、根の `[trusted]` に無く枠が覆うもの以外はE9064で止まる。
- 有効にした直後で記録が無ければ、人が今の `kasane.lock` と `[trusted]` を見たうえで `sudo ksn approve --baseline` を打ち、今の状態を記録する。
- 記録とその置き場が root の持ち物でない、または group か other が書ける記録は、無いものとして警告を出す。
- 前提は 8.1.3 と同じ（AI のアカウントに sudo が無い、`sudo` で走らせる ksn の実行体が root の持ち物、WSL では破れる）。承認の記録はリポジトリと一緒に動かないので、機械ごと・CI ごとに承認する。

#### 8.1.5 `[allow]` と `[scope]` (要承認の葉の上限と範囲)

根の `kasane.toml` だけに効く（依存の `kasane.toml` の `[allow]`・`[scope]` は形だけ確かめる）。

```toml
[allow]
app = ["env.args", "io.console.out", "io.fs.read", "io.fs.write"]
dep_a = ["io.fs"]

[scope]
"io.fs.read" = ["./data", "/usr/share/fonts"]
"io.fs.write" = ["./out"]
"env.vars" = ["HOME", { prefix = "MYAPP_" }]

[scope.dep_a]
"io.fs.read" = ["/usr/share/fonts"]
```

- `[allow]` のキーは依存名か自パッケージ（とそのモジュール）の名前で、値は要承認の 13 葉（5.1 の「要承認の葉」）か、その親の略記（`io`・`io.fs`・`io.net`・`io.console`・`io.clipboard`・`process`・`env`）の配列。親は要承認の子の葉だけに展開して読む。性質の 9 葉と子が性質の葉だけの親（`time`）はE9047（`ksn fix` が消す）、知らない名前もE9047（近い葉を候補に出す。直さない）。キーが依存でも自パッケージの名前でもなければE9012。
- `[scope]` のキーは範囲を付ける 6 葉（`io.fs.read`・`io.fs.write`・`io.net.connect`・`io.net.listen`・`process.spawn`・`env.vars`）で、値は範囲の配列。字面は 1 つの関数で正規形にして比べる。パスはパッケージの根からの相対（`./data`）か絶対パスで、`.`・`..`・重なった `/` を成分単位で畳む（symlink は辿らない。`./data` は `./data/x` を含み `./database` を含まない）。宛先は `host:port`・`IP:port`・`CIDR:port`（ポートは数か `a-b`）で、名前は小文字にして末尾の `.` を除き、IPv4 を写した IPv6（`::ffff:10.0.0.1`）は IPv4 に戻し、IPv4 互換の形（`::10.0.0.1`）は拒む。待ち受けは IP の字面だけで（`:0` は OS が選ぶ空きポート）、名前と CIDR は書けない。コマンドは名前か絶対パス。環境変数は名前か `{ prefix = "…" }`（`{ prefix = "" }` はすべて）。glob は無い。読めない字面と 6 葉以外のキーはE9012。
- 範囲を付ける葉を `[allow]` のどの行かで許したのに `[scope]` に同じキーが無ければE9046（キーが無いことを「全部」とも「何も無し」とも読まない。全部を許すときは `"/"`・`"0.0.0.0/0:1-65535"` と `"::/0:1-65535"`・`{ prefix = "" }` と明示で書く。`"/"` も /proc・/sys・/dev を含まず、check は注意を `note:` で出す）。文面は、根の本体の取得点の呼び出しに書いた文字列のリテラルを候補として示す。
- `[scope.<依存>]` は書式だけを受け、check が `note:` で「依存ごとの範囲は段 5 の後に強制する。今は全体の和で照合する」と知らせる。依存の範囲が根の `[scope]` の外ならE9046。依存でない名前はE9012。
- 上限の照合（E9045）: 依存の葉は、その依存の公開の関数と trait の実装の検算した `uses` の和で、行の展開に含まれない要承認の葉があればE9045（`ksn lock --accept` では通らない。人が理由を確かめて行を広げる。`ksn fix` は `[allow]` を書かない）。行の無い依存は要承認の葉を 1 つも使えない。性質の葉は行に関係なく許す。根の行（自パッケージ名かモジュール名。長く一致する行が勝つ）は、そのモジュールの `fn` と `extern` の `uses` を縛り、超えればE9045で、`ksn fix` の効果の直し（E4002 など）は上限を超える葉を足さない（直しを出さずに理由を書く）。行のあるモジュールの効果の決まらない呼び出し（E4035）もE9045として止める。
- `io.fs.write` の範囲が `/proc`・`/sys`・`/dev` かその下を明示で覆う項目（`"/proc/self"` など。`"/"` は覆わない）は、process.spawn と同じ全権の印で、check が `note: full power through [scope] io.fs.write /proc/self` と出し、lock の最上位の `full_power` に写す（L9。`/proc/self/mem` などへの書き込みは何でもできる）。根より上へ出る相対パス（`"../../../proc"` など）は check の時点のパッケージの根の絶対パスから字面で解いて照らし（`io.fs.write ../../../proc (= /proc)` と出す。symlink は辿らない）、パスの字面にドライブ文字（`C:/x`）と glob の文字（`*`・`?`・`[`）はE9012（範囲は成分単位の前置きなので、`"./data/*"` は `"./data"` と書く）。
- 根に自分の行が無いときは、根の上限は無く範囲も求めない（今と同じ）。
- `io.fs.read`・`io.fs.write` の範囲は実行時に照合する。パスで取る `std.fs` の公開の関数（`open`・`create`・`open_append`・`exists`・`metadata`・`read_dir`・`remove_file`・`remove_dir`・`create_dir`・`rename`・`write_atomic`・`Dir.open`・`WriteDir.open` など）の本体が、パスを作業ディレクトリから成分単位で畳み、その葉の根のうち成分単位で最も長く一致するものを選び、無ければ `PermissionDenied`（`code` 0）にする。根の下は根の Dir を開いて beneath で開く（上の根つきの `Dir` と同じ規則）。表は下ろしが根の `kasane.toml` から作る定数で、`[scope]` にその葉のキーが無ければ照合しない。`exists` は範囲の外で `false`。強制するのは VM と Linux のネイティブで、木走査は起動時に止め、Windows のネイティブは `ksn build` が止める。`io.net.connect`・`io.net.listen` の範囲は、std.net の `connect`・`connect_timeout`・`listen`・`UdpSocket.bind`・`UdpSocket.send_to`・`resolve` の本体が呼び出しごとに照合する。`host:port` を最後の `:` で分け、名前は解決の前に範囲の名前の行と完全一致（大文字小文字と末尾の `.` は区別しない）で照合し、一致しなければ解決しない（範囲が CIDR だけなら名前は必ず拒まれる。名前で許すと解決先まで許す）。IP の字面は CIDR とポートの範囲で照合し、IPv4 を写した IPv6 は IPv4 に戻し、IPv4 互換は `InvalidInput`。`listen`・`UdpSocket.bind` は IP の字面だけを受け、名前は照合の前に `InvalidInput`。`resolve` はポートを見ない。範囲の外は `std.net.Error` の `code` 13（`std.io.Error` では `PermissionDenied`）、字面の誤りは `code` 22（`InvalidInput`）。`env.vars` の範囲は `std.env.var` の本体が照合し、範囲の外の名前は変数があっても `None` にする（名前は完全一致、`{ prefix = "…" }` は前置き、`"env.vars" = []` は何も読ませない）。強制する実行系は上の 2 葉と同じ。`std.env.var` を通らない取得（extern の C の getenv など）は絞らない。`ksn test` は、`[scope]` にキーのある葉にだけ、試験ごとの一時ディレクトリ（io.fs.read・io.fs.write。試験は `std.env.var("TMPDIR")` で読み、env.vars には `TMPDIR` を足す）・`127.0.0.1:0` の listen・その試験のプロセスが listen 中か bind 済みのポートへの `127.0.0.1` の接続を自動で足す。`process.spawn` の範囲は `Command.spawn`・`Command.output` が照合する。起動するプログラムを絶対パスにし（`/` を含む名前は `current_dir`（無ければ作業ディレクトリ）から、含まない名前は親の PATH の順に実行できる通常ファイル。字面を成分単位で畳み、symlink は辿らない）、範囲の絶対パスと完全一致ならその絶対パスを PATH を見ずに起動し、範囲の外は `PermissionDenied`、見つからなければ `NotFound`。範囲の名前はビルドの時の PATH で絶対パスにして成果物に焼き込み、`.ksn-trust` の `spawn` に書く（lock には字面のまま）。強制する実行系は上の葉と同じ。

### 8.2 標準ライブラリの最小構成

- `core`（OS・アロケータに依存しない）: `core.num`（基本型のメソッド）、`core.bool`、`core.char`、`core.str`、`core.slice`、`core.array`、`core.cmp`（`PartialEq` `Eq` `PartialOrd` `Ord` `Ordering`）、`core.ops`（`Fn` `FnMut` `FnOnce` `Drop` `Copy` `Clone`）、`core.marker`（`Send` `Sync`）、`core.mem`（`drop` `swap` `replace` `size_of`）、`core.check`（テスト用の表明: `eq` `is_true`。失敗はpanic。`test` は予約語のためモジュール名に使えない）、`core.panic`（`panic`。`todo` と `unreachable` は廃止で E2057、`ksn fix` が `core.panic.panic("..")` に直す）、`core.fmt`（`Debug` `Display`。メソッド名は `debug_fmt` / `display_fmt`）、`core.hash`（`Hash` と固定アルゴリズムのハッシャ）、`core.iter`（`Iterator` `Step` `range` `Map` ほか）、`core.option`、`core.result`、`core.sync`（アトミック型）、`core.ptr`（生ポインタ操作）、`core.ffi`（閉包を C の関数ポインタと利用者データの組にする `trampoline`）。数学関数は `core.num` に自前実装。`core.num` / `core.bool` / `core.char` の算術・変換・ビット再解釈（`checked_add`、`from_bits` など）はコンパイラ組み込みで、ソース本体を持たない（浮動小数の `total_cmp` だけは `core/num.ksn` に Kasane で書く）。`core.ptr` と `core.sync` のアトミック型メソッドもコンパイラ組み込み（本体なし）。具象ハッシャ `core.hash.Fnv64`（固定アルゴリズム）を提供する。
- `alloc`（`core` のみに依存）: `alloc.alloc`（トレイト `Allocator`: `alloc` / `realloc` は `uses [alloc] panics never` で `Result` を返し、`dealloc` は `uses [] panics never`）、`alloc.raw`（`Buf`。8.3）、`alloc.boxed`、`alloc.vec`、`alloc.string`、`alloc.collections`（`HashMap` は挿入順、`HashSet`、`BtreeMap`、`VecDeque`）、`alloc.arena`（`Arena` と `Handle`）、`alloc.fmt`（`String` への整形）。確保を伴う関数はアロケータを引数に取る。
- `std`: `std.alloc`（`System` アロケータと定数 `std.alloc.SYSTEM`）、`std.io`（`Read` `Write`、コンソール）、`std.fs`、`std.net`、`std.thread`（`spawn` `JoinHandle`）、`std.sync`（`channel` `Sender` `Receiver` `Mutex` `RwLock`）（この2つは `Send` / `Sync` の手動 `impl` と生ポインタを持つため `unsafe` 許可モジュール（同梱の `std` は暗黙に許可）で書く）、`std.process`（`exit` `abort`、外部コマンドの実行 `Command` `Child`）、`std.env`、`std.time`、`std.rand`、`std.task`（協調実行器。5.6）、`std.json`、`std.http` / `std.tls`、`std.path`、`std.datetime` / `std.log`。
- 既定のアロケータ `std.alloc.System` を型引数に入れた短縮名がある: `std.vec.Vec<T>` は `alloc.vec.Vec<T, std.alloc.System>` と同じ型で、`std.string.String`・`std.collections.HashMap` / `HashSet` / `BtreeMap` / `VecDeque`・`std.boxed.Box` も同様。短縮名のコンストラクタ（`std.vec.Vec.new()`、`std.string.String.new()` など）はアロケータの引数を省き、処理系が `std.alloc.SYSTEM` を補う。長い形式（`alloc.vec.Vec.new(..)`）ではアロケータを省けない。
- `std.sys.` 配下の名前は標準ライブラリの内部として予約し、`core` / `alloc` / `std` 以外のパッケージからの参照（`import` を含む）をE1124とする。今の同梱の `std` に `std.sys.*` のモジュールは無く、OS に触る関数は `.sig` に本体なしで宣言し、処理系が組み込みで提供する。標準の型の `pub` でないメソッド（`std.net.TcpStream` の `fd`・`read_try`・`write_try`、`std.http.Decoder.consume` など）を std の外から `x.m()` の形で呼ぶのも E1124 である（道の形 `std.x.f(..)` の非 `pub` は E1119）。ランタイムシンボル（`link` 名が `ksn_rt_` で始まるもの）は処理系同梱のランタイムが提供する。`core` / `alloc` / `std` の外の `extern` は `ksn_rt_` を `link` に使えず、使うとE1030（`link "c:ksn_rt_x"` のようにライブラリを添えても記号で見る）。`core.panic.panic` はコンパイラ組み込みである。
- 利用者のパッケージ名・依存名に `core` / `alloc` / `std` / `ksn` は使えない（E9004）。定義の FQN とモジュールの道（`src/<名前>/`）の先頭もこの 4 つにできない（E1001）。`ksn` は処理系が生成する補助の鍵（`ksn.thr.*` など）の名前空間である。
- `core` 内のモジュールの層順の例: `marker` / `ops` → `fmt` → `cmp` → `option` / `result` / `hash` / `iter` ...（`cmp.Ordering` が `Debug` をderiveするため `fmt` が `cmp` より先）（プレリュード名の参照は循環判定の辺に数えない。3.6）。
- 依存方向は `std` → `alloc` → `core`（逆はエラー。同梱パッケージ内の `import` とFQN参照で検査する）。プレリュード（4.2）の `Option` / `Result` は `core.option` / `core.result` の再公開ではなく、言語組み込みの名前解決として扱う。個々のAPIシグネチャは8.3の `spec/stdlib/` を規範とする。

### 8.3 標準ライブラリのAPI（規範）

標準ライブラリのAPIは `spec/stdlib/` が規範で、`spec/tools/check_all.py` が文法・lint・相互参照を機械検証する（8.4）。`spec/stdlib/` の全ファイルはビルド時に `ksn` の実行体へ埋め込まれ、配布物に `stdlib/` のディレクトリは無い。一部のモジュールには、説明のコメントを足した `.ksnr` を同じ名前で並べて置く（旧来の `.ksnh` は `.ksnr` に移した）。`.ksnr` を写し直したものが `.ksn` で、規範と検査の対象は `.ksn` である。

- `.ksn`: 本体まで Kasane で書いた定義。対応表:

| ファイル | 内容 |
| --- | --- |
| `core/cmp.ksn` | `PartialEq[Rhs]`（`eq`）、`Eq`、`PartialOrd[Rhs]`（`partial_cmp`）、`Ord`（`cmp`）、`Ordering` |
| `core/ops.ksn` | `Clone`（`clone`）、`Copy`、`Drop`（`drop`）、`Fn`（`call`）、`FnMut`（`call_mut`）、`FnOnce`（`call_once`） |
| `core/marker.ksn` | `Send`、`Sync`（本体なし・自動導出） |
| `core/fmt.ksn` | `Debug`（`debug_fmt`）、`Display`（`display_fmt`）、`Formatter`（`new` `write_str` `written`）、`Error` |
| `core/hash.ksn` | `Hash`（`hash`）、`Hasher`（`write_bytes` `finish`。`write` は `std.io.Write.write` と衝突するため避ける）、`Fnv64` の実装 |
| `core/iter.ksn` | `Iterator[T, E, P]`（`next`） |
| `core/num.ksn` | `f32` / `f64` の `total_cmp`（全順序の比較。浮動小数は `Ord` を持たない） |
| `core/str.ksn` | `str` の `rfind` |
| `core/slice.ksn` | スライスの整列・検索（`sort` `sort_by` `sort_unstable` `sort_unstable_by` `binary_search` `reverse`）と、秘密の比較 `ct_eq`。安定性と計算量は下の「整列と検索」。メソッドの呼び出し形のためシグネチャは `core/slice.sig` にも置く（同じ行） |
| `alloc/alloc.ksn` | `Allocator`（`alloc` `realloc` は `uses [alloc]`、`dealloc` は `uses []`）、`Layout`、`AllocError`、`TryClone` |
| `alloc/vec.ksn` | `Vec` のメソッド（`push` `pop` `insert` `remove` `reserve` `truncate` `clear` `len` `is_empty` `capacity` `as_slice` `as_mut_slice` `extend_from_slice`（`T: TryClone`）`append` `dedup`（`T: PartialEq`）`contains`）。`alloc.raw.Buf` の上に `unsafe` なしで書く。型と `new` / `with_capacity` / `Drop` / `Debug` / `TryClone` は `vec.sig` に置き、ほかのメソッドのシグネチャはこのファイルが規範（`vec.sig` には置かない。xref が重複を拒むため） |
| `alloc/string.ksn` | `String` のメソッド（`len` `is_empty` `clear` `push` `push_str` `push_bytes` `push_i64` `push_u64`、新しい `String` を返す `join` `replace`） |
| `alloc/collections.ksn` | `HashMap` / `HashSet` / `BtreeMap` のメソッド（`String` の鍵を `&str` で引く `get_str` などを含む） |
| `alloc/arena.ksn` | `Arena<T, A>` と `Handle<T>`（下の「共有の取っ手」） |
| `alloc/fmt.ksn` | `Spec`（幅・埋め・左詰め・進数・大文字）、`write` / `debug`（`String` へ追記）、`write_u64` / `write_i64` / `write_str` |
| `std/fs.ksn` `std/net.ksn` `std/time.ksn` | `.sig` の組み込みの上に Kasane で書いた部分（下の各項） |
| `std/path.ksn` `std/http.ksn` `std/json.ksn` `std/tls.ksn` `std/datetime.ksn` `std/log.ksn` | 全体を Kasane で書いたモジュール（`.sig` は持たない。下の各項） |

- 整列と検索（`core.slice`、本体は Kasane、確保しない）: `sort[T: Ord](&mut [T])` と `sort_by[T, F: Fn<(&T, &T), Ordering, E, P>](&mut [T], F)` は**安定**（等しい要素の順序を保つ）で、長さ n に対し比較 O(n log n)・要素の移動 O(n log² n)・追加の記憶は再帰の深さ O(log n) の分だけ（12 要素ずつの挿入整列のあと、`SymMerge`（回転による併合）で倍々に併合する。マージソートの補助配列は確保が要るので使わない）。`sort_unstable` / `sort_unstable_by` は**不安定**（等しい要素の順序を規定しない）。`sort_unstable_by` はヒープソートで、最悪でも比較 O(n log n)・追加の記憶 O(1)。`sort_unstable` は今は `sort` と同じ併合で書かれている（結果が安定であることを当てにしない）。要素が整数・`bool` の `sort()` は、等しい要素を見分けられず結果が 1 通りなので、KIR への下ろしが確保なしのイントロソートに差し替える。`binary_search[T: Ord](&[T], &T) -> Result<usize, usize>` は整列済みの入力に対し比較 O(log n) で、見つかれば `Ok(位置)`（等しい要素が複数ある場合はどれかは未規定）、なければ挿入すべき位置を `Err` で返す。整列済みでない入力でも `panics never` で `Ok` / `Err` のどちらかを返す（結果は未規定）。`reverse(&mut [T])` は O(n)。`sort` `sort_unstable` `binary_search` `reverse` は `uses [] panics never`、`sort_by` / `sort_unstable_by` は比較関数の効果 `uses [E] panics P` を持つ。比較関数が全順序でないときも、結果の順序は未規定だが、比較関数が panic しなければ panic せず、要素の増減はない。`f32` / `f64` を `T: Ord` に入れる呼び出し（`sort()`・`binary_search` など）は E2030 で、`sort_by` の閉包で `a.total_cmp(b)` を返す。
- `.sig`: モジュールのAPI一覧（シグネチャ専用。文法の `sig_file`）。`fn` は本体と `end` を持たない1行のヘッダで、`type` / `enum` / `trait` は完全な定義。`const` / `extern` / `impl` の行も置ける。本体を持たない `fn` はコンパイラ組み込みで提供される。同名の `.ksn` があれば、そのモジュールの定義を補完する。順序は3.1と同じで、`spec/tools/fmtsig.py` が整形する。空行は群の間と複数行定義の前後に1行で、1行定義どうしは詰める。整形済みであること（`fmtsig` の冪等性）は `check_all.py` が検査する。

| モジュール | 主な内容 |
| --- | --- |
| `core.num` | 整数12種・浮動小数2種の全メソッド（`checked_*` `wrapping_*` `saturating_*` `from_*` `try_from_*` `to_*` `trunc_to_*`、`parse` `parse_decimal` `from_str_radix`、定数 `MIN` `MAX` `BITS` `EPSILON` `INFINITY` `NAN` ほか、`Step` の実装）。`spec/tools/gen_num_sig.py` が生成 |
| `core.option` / `core.result` | `Option` / `Result` と `is_some` `unwrap` `unwrap_or` `map` `and_then` `ok_or` `map_err` ほか |
| `core.bool` / `core.char` / `core.str` / `core.slice` / `core.array` | 基本型・スライス・配列のメソッド（`slice.get` `sub` `iter` `copy_from` `contains`、`str.chars` `find` `split` `trim` `strip_prefix` `split_once` ほか） |
| `core.mem` / `core.ptr` / `core.panic` / `core.check` / `core.sync` / `core.iter` / `core.ffi` | `drop` `swap` `replace` `size_of`、`panic`、テスト用表明、アトミック型（`AtomicBool` `AtomicU64` `AtomicUsize`）、`range` `map` `filter` `enumerate` `take` `count` `fold`、`trampoline` |
| `alloc.raw` | `Buf<T, A>`: 容量付きで先頭から `len` 個だけ初期化済みの箱。処理系が組み込みで持つ部品で、API はすべて安全。`new`（確保しない空の箱）、`with_capacity` / `grow`（確保。`uses [alloc]` で `Result`）、`push_within_cap` / `insert_within_cap`（容量が無ければ値を `Err` で返す）、`pop` / `remove` / `swap_remove` / `get` / `get_mut`（範囲外は `Option`）、`as_slice` / `as_mut_slice`、`truncate` / `clear`、`Buf<u8, A>` の `append_str_within_cap` / `as_str`（UTF-8 の検査つき。失敗は `Result`。この検査は `Buf` を直接使う者のためで、`String` の `as_str` は検査を省く。下の `alloc.string` の行を参照）。panic しない。`Drop` で初期化済みの要素だけを破棄してから `A` で解放する。`Vec` / `String` / `HashMap` / `HashSet` / `BtreeMap` / `Arena` はこの上に Kasane（`unsafe` なし）で書く。`Box` と `VecDeque` は組み込みのまま |
| `alloc.arena` | `Arena<T, A>`（下の「共有の取っ手」の項） |
| `alloc.boxed` / `alloc.vec` / `alloc.string` / `alloc.collections` / `alloc.fmt` | `Box` `Vec` `String`（比較・`Debug` / `Display` を持つ）`HashMap` `HashSet` `BtreeMap` `VecDeque`（アロケータを型引数に持ち、確保は `uses [alloc]` で `Result`）、`alloc.fmt`（`Spec` と `write` / `debug`。8.3）。`String` の `as_str` は組み込みで、UTF-8 の検査を省いて O(1) で借りる。根拠: `String` のバイト列は非公開で、書くのは UTF-8 を保つ `push` / `push_str` / `push_bytes`（`core.str.from_utf8` の検査を通す）と整数の桁だけ。`push(char)` は 1〜4 バイトの容量を先に確保してから書く。`len` / `is_empty` / `as_str` は内容を複製しない |
| `std.io` / `std.fs` / `std.net` | `Read[E]` `Write[E]`（`E` は効果変数）、`stdin` `stdout` `stderr`（`Stdin` `Stdout` `Stderr`）、`print_line` `write_stderr`、`File` `Dir` `WriteDir` `TcpStream` `TcpListener` `UdpSocket`（線形型）、`Handler[E, P]` |
| `std.json` | `Doc` `Value` `Node` `Error` `Kind`、`parse` `write` `to_string`、トレイト `ToJson` / `FromJson`（`derive`、4.3）、解読の補助関数 `decode_*` |
| `std.task` | 協調実行器（5.6）: `block_on`、`block_on_threads`（複数スレッド）、`spawn_local`、`spawn`（`block_on_threads` の中。`Send` が要る）、`yield_now`、`Task<T>.join_task`、`Task<T>.cancel`、`await_js`（wasm32 専用）。`spec/stdlib/std/task.sig` |
| `std.process` | `exit` `abort`（終了コード 101。どの実行系でも同じ）、外部コマンドの実行 `Command` `Child`（線形型）`ExitStatus`（下の `std.process` の項） |
| `std.http` / `std.tls` | HTTP/1.x の要求の解析・応答の組み立て・keep-alive（`Decoder` `Request` `render` `read_request` `write_all`、上限つき）と、上流の応答の解析（`ResponseDecoder` `Response`）。TLS（`TlsAcceptor` `TlsStream` `connect` `connect_with`、OpenSSL を動的に読む。下の項） |
| `std.path` | `&str` 上の純粋な文字列関数（`/` 区切り）: `join` `parent` `file_name` `file_stem` `extension` `is_absolute` |
| `std.thread` / `std.sync` / `std.env` / `std.time` / `std.rand` / `std.alloc` | `spawn` `spawn_deep` `sleep` `yield_now` `JoinHandle`、`channel` `Mutex` `RwLock`、`arg` `arg_count` `var`、`Instant` `Duration`、`SystemTime`、`Rng`、`System` |

- `std.fs` の追加分（`spec/stdlib/std/fs.sig` と `fs.ksn`、効果は開く・作る・消す操作の `io.fs.read` / `io.fs.write` と、開いた `File` の読み書きの `io.handle`、エラーは `std.io.Error`）: `open_append(path)`（追記で開く。なければ作る。`File` を返す）、`rename(from, to)`、`create_dir(path)`（親は作らない）、`create_dir_all(path)`（既にあるディレクトリは成功。途中がファイルならそのエラー）、`remove_dir(path)`（空のディレクトリだけ）。`write_atomic(path, bytes: &[u8])` は同じディレクトリの一時ファイル `<path>.ksn-tmp-<乱数の 12 文字>`（O_EXCL で新しく作る。あれば別の名前でやり直し、symlink は辿らない）に書いて `sync` し、`rename` で置き換える（失敗したら一時ファイルを消す。`path` は書き込み中も古い内容か新しい内容のどちらかで、壊れた内容を見せない）。`read_dir(path) -> Result<std.vec.Vec<DirEntry>, std.io.Error>` は `.` と `..` を除いた各項目を **名前のバイト列の辞書式の昇順** に整列して返す（順序は実装・OS によらず決定的。大文字は小文字より前）。`DirEntry { name: std.string.String, kind: FileKind }`、`FileKind` は `Dir` / `File` / `Other`（リンクは辿った先の種別）。名前が UTF-8 でない項目があれば `InvalidInput`、確保の失敗は `OutOfMemory`（`std.io.Error`。確保は `uses [alloc]`）。`metadata(path) -> Result<Metadata, std.io.Error>` はリンクを辿り、`Metadata { size: u64, kind: FileKind, modified_ns: u64 }`（`modified_ns` は UNIX 時刻からのナノ秒で、範囲外は 0）を返す。開いた `File` には `File.metadata()` と、上限つきで全部読む `File.read_to_end_limited(max)`（上限を超えたら `Err`）がある。低水準の `stat_raw` / `stat_fd_raw` / `read_dir_raw` / `open_dir_raw` / `open_beneath_raw` は `metadata` / `read_dir` / `Dir` の土台で、直接は使わない。`std.path` は `.ksn`（Kasane で書いた規範）で、すべて `panics never`。`join(base, part)` は `part` が `/` で始まるか `base` が空なら `part`、そうでなければ区切りが 1 つになるよう `base` と `part` をつなぐ（確保は `Result<String, AllocError>`）。`parent("a/b")` は `Some("a")`、`parent("a")` は `Some("")`、`parent("/a")` は `Some("/")`、`parent("/")` と `parent("")` は `None`（末尾の `/` は無視）。`file_name` は最後の成分（`/` と `..` で終わる経路と空は `None`）、`file_stem` / `extension` は最後の `.` で分け、先頭の `.` だけの名前（`.bashrc`）は拡張子なし。Windows の `read_dir` は未対応で `Err` を返す。
- 根つきの `Dir`（`std.fs.Dir` と `std.fs.WriteDir`。どちらも線形型で `close` で閉じる）: 根のディレクトリを開いて、その下だけを開く。読みは `std.fs.Dir.open(path)` で根を開き、`open_file_beneath(rel)` で `File` を得る。書きは `std.fs.WriteDir.open(path)` で根を開き、`create_beneath(rel)`（作る。あれば切り詰める）か `append_beneath(rel)`（追記。無ければ作る）で `File` を得る。`rel` は `..`・絶対パス・NUL を拒む。Linux は `openat2` で、読みは `RESOLVE_BENEATH` だけ（木の中で閉じる symlink は辿り、木の外へ向くものは拒む）、書きは `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS`（どの symlink も辿らない）。`openat2` が無ければ成分ごとの `O_NOFOLLOW`（読みも辿らない側に倒れる）。開いた先が procfs・sysfs・/dev（とその下の擬似 FS）で根がそこに無ければ `Err`。ほかに `open_dir_beneath(rel)`（下のディレクトリを同じ型で開く）、`WriteDir` の `make_dir_beneath`・`remove_beneath`・`remove_dir_beneath`・`rename_beneath`（親までを書きの規則で開いてから最後の成分に `mkdirat`・`unlinkat`・`renameat`）がある。読みの `Dir` に書くメソッドは無く（呼ぶと E1108）、`Dir` から `WriteDir` へ変える関数も無い。`descriptor` 欄は非公開で、外から作れない（E1122）。効果は根を開く `Dir.open` が `io.fs.read`、`WriteDir.open` が `io.fs.write`、根の下を開く操作が `io.handle`。Windows と wasm では `Err` を返す。
- `std.net` の追加分（`spec/stdlib/std/net.sig` と `net.ksn`、効果は開いたソケットの操作が `io.handle`、`connect` と `resolve` が `io.net.connect`、`listen` と `UdpSocket.bind` が `io.net.listen`）: `TcpStream` の `set_read_timeout(millis: u64)` / `set_write_timeout(millis: u64)` は読み書きの時間切れを決める（`0` はタイムアウトなし）。`set_read_deadline(ms_from_now)` / `set_write_deadline(ms_from_now)` は今からの期限を決め、`clear_deadlines()` で外す。時間切れの読み書きは `Err(std.io.Error { kind: TimedOut, .. })` になる（OS の番号は EAGAIN / ETIMEDOUT）。`set_nodelay(on)`、`TcpListener.accept_timeout(ms)`、`connect_timeout(address, ms)` もある。`shutdown(how: std.net.Shutdown)` は `Read` / `Write` / `Both` のどれかを閉じる（`Write` は送信側を閉じ、相手の読みは EOF の `0` になる。閉じた側の読みは `0`）。`peer_addr()` / `local_addr()` は `Result<std.string.String, std.io.Error>` で `ip:port` を返す（IPv6 は `[ip]:port`。`net.sig` の `peer_addr_raw` / `local_addr_raw` / `resolve_raw` / `UdpSocket.recv_from_raw` はこれらの土台で、直接は使わない。`std.fs` の `_raw` と同じ）。`resolve(host: &str, port: u16) -> Result<std.vec.Vec<std.string.String>, std.io.Error>` は `getaddrinfo` の結果を取得順に返す（失敗は `Other`、番号 0。結果は 4096 バイトまで。超えたら `InvalidInput`）。`connect` / `listen` / `UdpSocket.bind` / `UdpSocket.send_to` の宛先は、ホスト名も受ける（`"localhost:8080"`。同じ候補の順で試す）。`UdpSocket`（線形）は `bind(address) -> Result<UdpSocket, std.net.Error>`、`send_to(buffer: &[u8], address: &str) -> Result<usize, std.io.Error>`、`recv_from(buffer: &mut [u8], from: &mut std.string.String) -> Result<usize, std.io.Error>`（受けたバイト数を返し、送り元を `from` に `ip:port` で書く。`from` は 127 バイトまで。入らなければ `InvalidInput` で、データグラムは捨てる）、`local_port()`、`close()`。タイムアウトは TCP の読み書きだけで、UDP にはない。`listen` の待ち行列は 1024。
- `std.net` の非同期ソケット（`net.ksn`、効果は `io.handle`・`io.net.connect`・`io.net.listen` と `suspend`。`docs/design/設計_多重化したネット.md`）: `TcpListener.accept_async(&self) -> Result<TcpStream, std.net.Error>`・`TcpStream.read_async(&mut self, buffer: &mut [u8]) -> Result<usize, std.io.Error>`・`TcpStream.write_async(&mut self, buffer: &[u8]) -> Result<usize, std.io.Error>` は、ブロッキング版の `accept` / `read` / `write` と同じ形で、`uses [io.net.listen, suspend]` の中断点になる。読めない・書けないソケットなら、`std.task` の実行器 (`block_on`) の中でそのタスクを中断し、ほかのタスクを走らせる。準備ができたら再開して、続きの読み書きをする（`read_async` は届いた分だけ、`write_async` は 16384 バイトまでを書いて書けた数を返す。ブロッキング版と同じく部分書き込みを返しうる）。借用 (`&mut buffer`) は呼び出しの引数なので中断をまたいで持てる（E3050 の対象外）。期限は既存の `set_read_timeout` / `set_read_deadline` などがそのまま効き、期限が切れたら `Err(std.io.Error { kind: TimedOut, .. })`（`accept_async` は `std.net.Error { code: 110 }`）。実行器の外 (`block_on` の外) で呼ぶと中断せず、ブロッキング版と同じに待つ。公開するのはこの 3 つだけで、待ち合わせの仕組み（Linux の epoll）・fd の番号・EAGAIN は利用者に見せない。Linux の VM とネイティブ（LLVM）は実行器が epoll で多数の fd を待つ（`std.task.wait_io` は内部の中断点で `.sig` に `pub` を持たない）。Windows はネイティブを E9040（epoll が無い）、wasm32 は `std.net` ごと未対応。`std.task.block_on` / `spawn_local` の閉包は `linear` を許す（`TcpStream` を `move` で取り込んで接続ごとのタスクに渡すため。タスクは最後まで走るので、取り込んだ値は本体が消費する）。
- `std.net` の `TcpStream.fd()` は `pub` を持たず、標準ライブラリの中（`std.tls` が `SSL_set_fd` に渡す）だけで使う。std の外から `x.fd()` と呼ぶと E1124 で、`read_try` / `write_try`（期限を飛ばす低水準の読み書き）も同じ。`descriptor` フィールドは非公開で、外部から任意の fd で `TcpStream` を偽造できない（E1122）。
- `std.http`（`spec/stdlib/std/http.ksn`。全体を Kasane で書いた規範で、`.sig` は持たない。解析と組み立ては `alloc`、読み書きは渡した読み書き先の `std.io.Read` / `std.io.Write` の impl の効果 `E`）: HTTP/1.0・1.1 の要求の解析と応答の組み立て。`Decoder.new(max_head: usize, max_body: usize)` は読み残しを持つ解析器で、`feed(&[u8])`（または `feed_part(chunk, n)` で先頭 `n` バイト）でバイトを足し、`next() -> Result<Option<Request>, Error>` で 1 件ずつ取り出す（足りなければ `None`、読み残しは残る。keep-alive の 1 接続で複数の要求を順に取れる）。`Request` は `method` と `path`（`String`）、`headers`（`Header { name, value }` の列）、`body`（`Vec<u8>`）、`http11: bool`。`Request.header(name)`（大文字小文字を区別しない最初の値）、`Request.header_unique(name)`（同じ名前が 2 つ以上あれば `BadRequest`）と `Request.keep_alive()`（1.1 は既定で保ち、1.0 は既定で閉じる。`Connection` で上書き）。上限: 要求行と空行までの大きさは `max_head`、本体（`Content-Length` または chunked の合計）は `max_body`。超えたら `HeadTooLarge` / `BodyTooLarge` を返し、それ以上は読まない。`Transfer-Encoding` は `chunked` だけを受け（ほかは `Unsupported`）、`Content-Length` との併用は `BadRequest`。`read_request[R: linear + std.io.Read<[E]>, E: uses](source: &mut R, decoder: &mut Decoder)`（`uses [alloc, E]`）は要求を 1 件返す（接続が要求の境目で閉じたら `None`、途中で閉じたら `Truncated`）。`write_all[W: linear + std.io.Write<[E]>, E: uses](out: &mut W, bytes: &[u8])`（`uses [E]`）。`E` は `TcpStream`・`TlsStream` なら `io.handle`。応答は `render(status: u16, head: &str, body: &[u8], keep_alive: bool) -> Result<Vec<u8>, Error>`（`head` は追加のヘッダ行で、各行は CRLF で終わる。`Content-Length` と `Connection` は処理系が付ける）。`reason(status)` は理由句（知らない番号は `Unknown`）。上流の応答は `ResponseDecoder.new(max_head, max_body)` に `feed` で足して読み、`has_response()` の後に `response()` で `Response { status, reason, headers, http11 }` を、`take_body()` で本体を取り出し、`finish()` で閉じるまでの本体を確定させる。枠組みは `Content-Length`・chunked・閉じるまでの 3 つで、1xx は途中の応答として読み捨てる（101 は `Unsupported`）。読み残しは `reset_next()` で次の応答へ進める。要求の方法を知らないので、HEAD への応答の本体は呼び手が頭だけで止める。`Error` は `Alloc` `BadRequest` `BodyTooLarge` `HeadTooLarge` `Io(std.io.Error)` `Truncated` `Unsupported`。
- `std.tls`（`spec/stdlib/std/tls.ksn`。OpenSSL の `libssl.so.3` と `libcrypto.so.3` を `extern` で動的に読む（`link "ライブラリ:名前"`、3.8）。同梱の `std` が `unsafe` を暗黙に許可する。標準ライブラリのファイルなので、`link` のライブラリ名の制限（E1031・E1032）の外にある。実行時にどちらかが無ければ、3.8 の読み込み失敗として終了コード 101）。サーバ: `TlsAcceptor.load(cert_file: &str, key_file: &str)` が PEM の証明書チェーンと秘密鍵を読む（合わなければ `Load`）。`TlsAcceptor.accept(&self, tcp: TcpStream) -> Result<TlsStream, Error>` は握手をする（失敗のとき `tcp` は閉じている）。`TlsAcceptor.close(self)`。クライアント: `connect(address: &str, host: &str)` と `connect_with(address, host, ca_file: &str)` は証明書とホスト名の検証を既定で行う（`ca_file` が空なら系の CA の束を固定パスの一覧 (`/etc/ssl/certs/ca-certificates.crt`・`/etc/pki/tls/certs/ca-bundle.crt`・`/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem`・`/etc/ssl/ca-bundle.pem`・`/etc/ssl/cert.pem`) の最初に読めたものから読み (環境変数 `SSL_CERT_FILE`・`SSL_CERT_DIR` は読まない。どれも無ければ `Err(Load(0))`)、空でなければその PEM の CA。`host` は SNI にも使う）。`TlsStream` は線形で、`std.io.Read<[io.handle]>` と `std.io.Write<[io.handle]>` を実装する（1 回の読み書きは `MAX_CHUNK` = 16384 バイトまで。`read` は接続の終わりで `Ok(0)`）。`close(self) -> Result<(), std.net.Error>` は close_notify を送り、セッションを解放して、TCP を閉じる。`Error` は `Alloc` `Io(std.io.Error)` `Load(u64)`（OpenSSL のエラーの値）`Name`（パスかホストに NUL）`Net(std.net.Error)` `Ssl(i32)`（`SSL_get_error` の値）`Verify(i64)`（検証の理由の値）。TLS は 1.2 以上。
- 規約: 値を返す確保は `Result<_, alloc.alloc.AllocError>` を返し、失敗時は引数の値を破棄する（値が非線形のとき）。`Clone.clone` は `-> Self uses [] panics never` で確保できないため、ヒープを所有する型は `Clone` を実装せず、トレイト `alloc.alloc.TryClone`（`fn try_clone(self: &Self) -> Result<Self, alloc.alloc.AllocError> uses [alloc] panics never`）を実装する（`alloc.vec.Vec<T, A>` は `T: TryClone` のとき）。トレイトを `alloc.alloc` に置くのは、`AllocError` が `alloc` 層にあり `core` からは参照できないため（層順は `core` → `alloc`）。`Clone` を実装する型は `TryClone` も持つ（組み込みの含意。`T: TryClone` の汎用コードは `Clone` の型も受ける）。`derive [TryClone]` は4.3。イテレータのアダプタは `Iterator` にデフォルトメソッドを持たせず、`core.iter.map(it, f)` のような自由関数と `Map` のような型で表す。
- 線形型（4.4）を型引数に取れる標準ライブラリの型は `Option` と `Result`（とそのメソッド）、およびスレッド間の受け渡しのための `std.sync.Sender` / `Receiver` / `SendError`、`std.thread.JoinHandle`、`spawn`、`channel`（5.5）だけで、`Box` / `Vec` / `HashMap` / `Arena` などのコンテナは非線形の要素だけを持つ（コンテナの `Drop` が要素を破棄するため。`Arena<T, A>`・`Handle<T>` の `T` も非線形に限る）。`Option` / `Result` は `T: linear`（`Result` は `X: linear` も）で、線形値を返す `std.fs.open` などの戻り値型として使える。破棄する側（`unwrap_or` の既定値、`Option.ok_or` のエラー値、`Result.ok` のエラー値）は非線形に限る。
- 共有の取っ手（`spec/stdlib/alloc/arena.sig` と `arena.ksn`、`docs/design/設計_共有の取っ手.md`）: `alloc.arena.Arena<T, A>` は要素を 1 本の `alloc.raw.Buf<Slot<T>, A>` に持つ入れ物で、`insert`（`uses [alloc]` で `Result`）・`get`・`get_mut`・`remove`・`contains`・`len`・`is_empty` を持つ（`get` 系は `Option` を返し panic しない）。`alloc.arena.Handle<T>` は `index: usize` と `generation: u32` だけの `Copy` の値で、作れるのは `Arena` の側だけ（欄は非公開。`Arena.insert` が返す）。`remove` は要素を返し、スロットの世代を 1 つ上げて空きリストへ戻すので、古い取っ手は `get` が `None`（弱い参照と同じ意味。dangling にならない）。`Slot<T>` は `Free(世代, 空きの次)`・`Taken(世代, T)` の列挙で、要素の添字は `grow` で動かない（チャンクは切らない）。共通の持ち主（`Rc` / `Arc`）は持たない（循環のリークがない）。`Handle<T>` は `Clone` / `Copy` を手書きの `impl[T]` で実装する（`derive [Copy]` は `T: Copy` を境界に足し、`Handle<String>` が使えなくなるため）。`Send` / `Sync` は5.5。
- 基本型（整数・`bool`・`char`）の `Clone` `Copy` `PartialEq` `PartialOrd` `Debug` `Display`、整数・`bool`・`char` の `Eq` `Ord` `Hash` は組み込み実装（4.2）で、浮動小数は `Eq` `Ord` `Hash` を除く。`alloc.string.String<A>` も `PartialEq<Self>` / `Eq` / `PartialOrd<Self>` / `Ord`（バイト列の辞書式）/ `Hash` / `Debug`（引用符つき）/ `Display`（そのまま）を実装する（`alloc/string.sig` に `impl` を置く。`Clone` は持たず、複製は `TryClone`）。
- `std.process`（`spec/stdlib/std/process.sig`。効果は起動 (`spawn` / `output`) が `process.spawn`、設定のメソッドと `output` が `alloc`、`Child` の読み書きと待ちが `io.handle`、`std.process.exit` が `process.exit`。外部コマンドの実行）: `std.process.Command.new(program: &str) -> Command` は設定の入れ物で、`program` は `PATH` から探す。`Command` は線形型（`spawn` / `output` / `cancel` のどれかで消費する。これらが設定を使い切る）。設定は `&mut self` のメソッド: `arg(&str)`（`argv[0]` はプログラム名）、`env(key, value)` / `env_remove(key)` / `env_clear()`（呼んだ順に適用する。何もしなければ親の環境のうち基本の組 PATH・HOME・LANG・LC_ALL・LC_CTYPE・TZ・TMPDIR・TERM だけを渡し (Windows では SYSTEMROOT・SYSTEMDRIVE・WINDIR・COMSPEC・PATHEXT・TEMP・TMP・USERPROFILE も)、根の `[scope]` の `"env.vars"` に書いた名前と前置き (8.1.5) の変数も渡し、ほかの変数は `env` で明示して渡す。`env_clear()` は基本の組も消す。基本の組は処理系の版つきの表 (sysrt.c の `ksn_child_env_base`))、`current_dir(path)`、標準入出力は既定で継承し、`stdin_piped()` / `stdin_null()` / `stdout_piped()` / `stdout_null()` / `stderr_piped()` / `stderr_null()`（パイプ・捨てる）で変える。`spawn(self) -> Result<Child, std.io.Error>` は待たずに起動し、`Child { pid, stdin, stdout, stderr }`（線形型。パイプにしなかったものの記述子は `-1`）を返す。`Child.wait(self) -> Result<ExitStatus, std.io.Error>` は標準入力を閉じてから終了を待ち、残りのパイプを閉じる（待たずに `Child` を捨てられない）。`ExitStatus { code: i32, signal: i32 }` は、通常終了なら `code` が終了コードで `signal` が `0`、シグナルで死んだなら `code` が `-1` で `signal` がその番号。`Child` のメソッドは、`write_stdin(&mut self, &[u8])`（全部書く）・`close_stdin(&mut self)`（`stdin` を `-1` にする。子が入力の終端を待つときに呼ぶ）・`read_stdout` / `read_stderr(&mut self, &mut [u8])`（1 回の読み出し。0 は終端）・`kill(&mut self)`（`SIGKILL`）・`id(&self) -> i32`。パイプを使わなかった側に呼ぶと `Err(InvalidInput)`（番号 `-1`）。`output(self, out: &mut Vec<u8, A>, err: &mut Vec<u8, A>) -> Result<ExitStatus, std.io.Error>`（効果 `alloc` も持つ）は、標準入力を捨て、標準出力と標準エラーを末尾へ足して終了を待つ（`stdout_*` / `stderr_*` の設定は使わない。2 つのパイプの詰まりで止まらない）。起動の失敗（プログラムがない `NotFound`、実行できない `PermissionDenied`、作業ディレクトリがない `NotFound` など）はすべて `Err(std.io.Error)` の値で、panic しない。`cancel(self)` は起動せずに設定を捨てる。ネイティブ（`ksn build`）は POSIX では `posix_spawnp` と `waitpid`（複数スレッドから呼んでも安全。パイプの親側は `O_CLOEXEC`）、Windows では `CreateProcessW` で起動する（Windows にシグナルは無く `signal` は常に `0`、`kill` は終了コード 1 で終わらせる）。`output` の出力は、ネイティブは無名のファイル（Linux は memfd）、VM はパイプで受ける（名前のある一時ファイルは作らない）。`ksn run` の子の標準出力は、起動の前に親の出力を書き出してから継承する。
- 整形（マクロなし）: `alloc.fmt`（`alloc/fmt.ksn`、本体は Kasane）が `String` へ追記する。`alloc.fmt.write[A, T: Display](b: &mut String<A>, x: &T)` と `alloc.fmt.debug[A, T: Debug](..)`（実体は `String.push_display` / `push_debug`）、整数・文字列を指定つきで書く `write_u64` / `write_i64` / `write_str(b, 値, &Spec)`。指定は値 `alloc.fmt.Spec { width, fill, left, radix, upper }`（`Spec.new()` に `with_width` / `with_fill` / `with_left` / `with_radix` / `with_upper` で足す。幅は文字数ではなくバイト数、`radix` は 2〜36、負数で `fill` が `'0'` のとき符号の後に 0 を埋める）。確保の失敗は `Result<_, alloc.alloc.AllocError>`。`core.fmt.Formatter`（固定バッファ）は変えない。
- `std.time` の実時刻・`std.datetime`・`std.log`（効果は実時刻の `time.wall`、単調時計の `time.mono`、標準エラーの `io.console.err`、`alloc`）: `SystemTime`（UNIX 時刻からのナノ秒を `nanos: i64` に持つ `Copy` の値。`spec/stdlib/std/time.sig` と `time.ksn`）は `SystemTime.now()`、`unix_seconds(&self) -> i64`（床の秒）、`unix_nanos(&self) -> i64` を持つ。処理系の組み込みは `std.time.system_nanos() -> i64` の 1 つだけ（`clock_gettime(CLOCK_REALTIME)`、失敗は 0。KIR の命令 `time.now_ns.wall`。単調時計の本体は `time.now_ns.mono`）で、ほかは Kasane で書く。単調時計は `Instant`（`now` `elapsed` `since`）と `Duration`（`from_millis` `as_nanos`）。`std.datetime`（`spec/stdlib/std/datetime.ksn`。全体を Kasane で書いた規範、`.sig` は持たない、`panics never`）は UTC の `DateTime { year, month, day, hour, minute, second, nanos }`（すべて `i64`、閏秒なし）を持ち、`from_unix_seconds` `from_unix_nanos` `from_system_time`、`make`（7 つの欄から作る）`with_time`（時刻の欄だけ差し替える）`date_of_days`、`DateTime.unix_seconds`、`DateTime.now()`、`days_from_civil` `days_in_month` `is_leap_year`（Howard Hinnant の算法）、`DateTime.to_rfc3339() -> Result<String, AllocError>`（`2026-11-14T10:20:30Z`。ナノ秒が 0 でなければ `.` と 9 桁の小数で、末尾の 0 は省く）、`parse_rfc3339(text) -> Result<DateTime, Error>` を持つ。解析は `T`/`t`・`Z`/`z`・`±HH:MM` を受け、結果は UTC に直す。小数は 9 桁まで（以降は切り捨て）。`Error` は `Eof(位置)` `Unexpected(位置)` `OutOfRange(欄の先頭の位置)` `Trailing(位置)`（位置はバイトの添字）。`std.log`（`spec/stdlib/std/log.ksn`）は水準 `Level { Debug, Info, Warn, Error }`（`Level.name()` が JSON の値）と `debug` `info` `warn` `error` `emit`（`msg: &str`、`fields: &[(&str, &str)]`）を持ち、1 行 1 件の JSON を標準エラーへ書く（`{"ts":"…","level":"info","msg":"…","k":"v"}`。`ts` は UTC の RFC 3339、値はすべて JSON の文字列、エスケープは `std.json.push_quoted`）。`line` は書かずに 1 行分（改行付き）を `String` で返す。欄の鍵が `ts` `level` `msg` と重なると `InvalidInput`。戻り値は `Result<(), std.io.Error>`（確保の失敗は `OutOfMemory`）で、水準による絞り込みはしない。`std.io.write_stderr(buffer: &[u8]) -> Result<usize, std.io.Error>`（効果 `io.console.err`）は標準エラーへの 1 回の書き込みで、書いたバイト数を返す。`std.io.stderr()` の `Stderr` は `std.io.Write<[io.handle]>` を実装する。ネイティブ（LLVM）は `write(2, …)` と `clock_gettime` で下り、`ksn run` とネイティブの出力は `stage0/tests/time_log.rs` で一致を確かめる。
- `std.rand`（`spec/stdlib/std/rand.sig`。効果は `rand`）: `Rng` は 64 ビットの状態を持つ splitmix64 の生成器。`Rng.from_seed(s)` の出す列は、同じ `s` なら実行系によらず同じ（決定的）。`Rng.from_entropy()` は OS の乱数（Linux は `getrandom(2)`、無ければ `/dev/urandom`。Windows は `rand_s`）から 64 ビットの種を 1 つ取るだけで、**暗号用途には使えない**（CSPRNG ではない。出力から状態を復元でき、次の値を予測できる。鍵・トークン・nonce に使わない）。暗号用途の乱数は `std.rand.fill_secure(buf: &mut [u8]) -> Result<(), std.io.Error>` を使う。これは OS の乱数を毎回直接読んで `buf` を埋める（OS の CSPRNG と同じ源）。OS の乱数源が読めないとき、`fill_secure` は `Err` を返し、`from_entropy` は標準エラーに `ksn: std.rand.Rng.from_entropy: OS の乱数源が読めない` を出して終了コード 101 で止まる（panic ではない。`panics never` のまま）。`wasm32-unknown-unknown` には OS の乱数源がないので、`fill_secure` は `Err`、`from_entropy` は同じ文言で終了する。`wasm32-wasi` では WASI の `random_get`（7.2）が源で、`fill_secure` は成功する。
- `std.json`（`spec/stdlib/std/json.ksn`。全体を Kasane で書いた規範で、`.sig` は持たない）: 値は再帰型にせず（再帰型は `Drop` の明示実装が要る。5.3）、`Node` の配列 `Doc` で持つ（`examples/json` と同じ配列式）。`std.json.parse(text: &str) -> Result<std.json.Doc, std.json.Error> uses [alloc] panics never` は RFC 8259 の構文（深さ 128 まで）を解析し、数は字句のまま `Node.Number` に持つ。`Doc.root(self: &Doc) -> std.json.Value` の `Value` は `Doc` の中の位置だけを持つ `Copy` の添字（参照を持たない）。読む関数は `Doc` を別に取る（`std.json.decode_i32(doc: &Doc, v: Value)` など）。`Doc.value_at(self: &Doc, at: usize) -> Option<std.json.Value>` で任意の位置の `Value` を得る（範囲外は `None`）、`Value.index(self: &Value) -> usize` で現在の位置を得る。`Value` の `at` 欄は非公開（`std.json.Doc.root` / `std.json.Doc.value_at` / `std.json.Value.index` 経由でしか作れない）。`std.json.write(doc: &Doc, v: Value, out: &mut std.string.String) -> Result<(), alloc.alloc.AllocError>` は空白なしで書き出し、`std.json.to_string[T: ToJson](value: &T)` は `ToJson` の型を `String` にする。`Error` は `Alloc(AllocError)`（`derive [From]`）、位置付き（バイトの添字）の `Unexpected` `BadEscape` `BadNumber` `Trailing` `Depth`、`Eof`、解読の `TypeMismatch(Kind)`（見つかった値の種類）`MissingField(フィールドの番号)` `MissingPayload` `OutOfRange` `UnknownVariant`。`ToJson` は 整数・`bool`・`alloc.string.String<A>`・`alloc.vec.Vec<T, A>`・`Option<T>`（`None` は `null`）・`std.json.Doc` に実装済み（3.2 のトレイト側の `impl`。プレリュードの `Option` は型の FQN `core.option.Option` で書く）。`FromJson` は印のトレイトで、整数・`bool`・`std.string.String`・`std.vec.Vec<T>`・`Option<T>` が実装し、解読は `std.json.decode_u8` `decode_bool` `decode_string` `decode_len` `decode_item` `decode_field` `decode_variant` `decode_payload` `decode_tuple` ほかの関数と、型ごとの `T.from_json` が担う（`derive`。4.3）。文字列は `\uXXXX`（サロゲート対を含む）を解釈し、制御文字は `\u00XX` で書き出す。浮動小数の `ToJson` / `FromJson` は未実装。
- `Allocator` は生ポインタ（`*mut u8`）を使うため、その実装は `unsafe` 許可モジュールでのみ書ける。`derive` の並びは4.3の記載順に従う。
- `Box` と `VecDeque` の内部表現（生ポインタのフィールド）と `alloc.raw.Buf` の中身は処理系の組み込みに閉じ、公開メソッド経由でのみ操作する。`Vec` `String` `HashMap` `BtreeMap` `Arena` は `Buf` の欄を持つ普通の型で（`HashSet` は `HashMap` の欄を持つ）、Kasane のソースに生ポインタは現れない。

### 8.4 機械検証

`python -I spec/tools/check_all.py` が次を一括実行する。`ksn check` / `ksn fmt` とは別に、文法・標準ライブラリ・例を Python で検める参照実装で、フル検証 `tests/run_tests.py` から呼ばれる。

| ツール | 内容 |
| --- | --- |
| `spec/tools/ebnfcheck.py` | `spec/grammar.ebnf` を読み込み、ソースが `file`（`.sig` は `sig_file`）で導出できるかを判定。3.7の機械的な字句規則（BOM / CR / タブ / 末尾LF / 行末空白 / 行長 / エスケープ / リテラル形式 / 数字区切りの位置 / 定義内の空行）も検査。`check_all.py` は文法の規則の参照（未定義・未使用の規則がない）も確かめる |
| `spec/tools/ksnlint.py` | FQNとパスの一致・`end` の同名、命名規約、定義順・群内FQN順・`derive` / `uses` / `requires` / 境界 / `capture` の並び、トップレベルの空行、インデント深さ、未使用の変数・引数・import、`_` 始まりの使用、`pub` が非公開の型を参照、`uses` の冗長 |
| `spec/tools/xref.py` | 型・トレイト参照の解決（`core.` / `alloc.` / `std.` のみ。`app.*` は解決しない。短縮名 `std.vec.Vec` などは正式名で引く）、`impl` と `impls` メソッドの過不足（双方向）、同一（トレイト, 型）の重複 `impl`、同名メソッドの重複、フィールド名とメソッド名の衝突、`dyn` 安全性（スーパートレイトとその引数への `Self` を含む）、依存方向（`core` → `alloc` → `std` の逆参照）、`impl` のメソッドの効果がトレイトの宣言を超えないこと（E4021 に当たる） |
| `spec/tools/fmtsig.py` / `gen_num_sig.py` | `.sig` の整形（`impl` 行はそのメソッド群の最初の直前）/ `core.num` の生成。`check_all.py` は `.sig` が整形済みであることと、生成物と `gen_num_sig.py` の出力の一致も検査する |
| `spec/tools/check_guarantees.py` | 保証の台帳 `spec/guarantees.toml`（G1〜G14）の各行がそろい、書いた試験の名前が実在する `#[test]` の関数かファイルであること。G11 の取っ手の型の表 `[handles]` が `spec/stdlib` の `linear` の宣言と合うこと |
| （`check_all.py` の中） | KIR の検査（`stage0/src/kir.rs`）が、呼ぶ側・呼ばれる側の関数を名前の前置きで免除していないこと |

- 例: `spec/examples/ok/`（導出でき、lintも通る）、`spec/examples/fail/`（文法が拒否。`lex_` で始まる名前は字句・事前検査での拒否も可）、`spec/examples/lint_fail/`（文法は通り、ファイル名の先頭語に対応するlintコードを報告する）、`spec/examples/xref_fail/`（同様に `xref` のコードを報告する）。
- 検証範囲外（`ksn check` 本体が担う。以下は主なもので、これ以外の意味検査も含む）: 生ポインタ・`unsafe`・手動 `Send` / `Sync` が `unsafe` 許可モジュール限定であること、`extern` の `link` の制限（E1030〜E1032）、`static` が `Sync` かつ非線形であること、型検査、借用検査、ジェネリクスの線形境界（`T: linear`）の整合、3.6の循環判定（モジュール間の辺の構築）、`uses` / `panics` の整合、クロージャの `capture` 漏れ、メソッド解決とメソッドの可視性（E1124 など）、`dyn` 安全性の推移的検査（スーパートレイトを含む）、未使用変数の厳密な判定（lintは字面に基づく近似）、トップレベル以外の命名（型パラメータなど）、`const` / `static` の初期化式が1行であること、`gparam` の順序。
- 既知の曖昧さ: `&&x` は `&&` 1トークンになるため、2つの `&` は空白を入れて `& &x` と書く（4.6）。
- この検証で、`const` の定義順、`test` が予約語であることによる `core.test` の不可、フィールド0個の `type`、トレイトメソッドのジェネリクス、空行規則、行長の例外範囲、`BTreeMap` の命名規約違反（`BtreeMap`）といった、文法・例・仕様の誤りが見つかり修正した。

## 9. 決定ログ（v0.4の未決事項の結論）

この章は、言語と処理系の方針の決定を短く記録する。1〜20 は v0.4 の未決事項と 2026-11 の決定、21 以降は信頼の変換への改修（`docs/plan/実装計画.d/trust-overhaul.md`）の中で決めたもののうち、言語と道具の挙動に関わるものである。改修の決定の全体は `docs/decisions/README.md` と、そこが指す各設計文書の決定の節が正本である。

1. 間接呼び出し経由の再帰: 候補関数を全て含めた呼び出しグラフでスタック上界を静的計算する（5.3）。
2. 演算子優先順位: 4.6の優先順位で確定。内部ブロックは `{ }`。
3. 関連型: 持たない。トレイトの型パラメータで表す（3.2）。
4. スレッド・Send/Sync: 5.5で確定。チャネル等は8.2の `std.sync`。
5. `kasane.toml` / `kasane.lock`: 8.1で確定。
6. 言語名・拡張子・コマンド名: 衝突調査を実施し、現名称で確定（8章）。ライセンス・商標・外部への公開は今のまま変えない（決定 2026-12-06。信頼の変換への改修では触れない）。
7. 標準ライブラリのAPIシグネチャは `spec/stdlib/`（`.ksn` / `.sig`）を規範とし、`spec/tools/check_all.py` で機械検証する（8.3, 8.4）。保証の台帳 `spec/guarantees.toml` も `check_all.py` から呼ぶ `spec/tools/check_guarantees.py` で照らす（各行の試験が実在する `#[test]` か）。
8. 決定 (2026-11-14) 4-1 非同期: 中断を効果 `uses [suspend]` として入れる。関数の色分け（`async` / `await`）はしない（5.6）。
9. 決定 (2026-11-14) 4-2 `usize` / `isize` の幅: ターゲット依存（x86_64・aarch64は64bit、wasm32は32bit）。対象ターゲットの幅に収まらない `usize` の定数はリテラルの範囲外エラー E2026（4.5。警告は作らない）。`const` / `static` / 配列の長さを範囲検査し、`core.num.usize.MAX` / `BITS` などの関連定数はターゲットの値になる。32bit で値を失いうる変換は `try_from_*`。
10. 決定 (2026-11-14) 4-3 孤児規則: トレイトを定義したモジュールにも `impl` を置けるように緩める（3.2。実装済み: 型がこのパッケージのものでなく、トレイトがこのパッケージのものなら、`impl` はトレイトを定義したモジュールに置く。型パラメータへの `impl` もトレイトのモジュールだけ。違反は E2043）。
11. 決定 (2026-11-14) 4-4 整形 API: マクロなしのビルダ形式を足す（実装済み: 確保が要るので `core.fmt` ではなく `alloc.fmt` に置いた。`alloc.fmt.write` / `debug` と、幅・埋め・進数を値で渡す `alloc.fmt.Spec`。8.3）。`String` には `PartialEq` / `Eq` / `PartialOrd` / `Ord` / `Hash` / `Debug` / `Display` を実装した。
12. 決定 (2026-11-14) 4-5 シリアライズ: `derive` に JSON の入出力を足す。4-3 が前提（実装済み: `derive [ToJson, FromJson]` と `std.json`。4.3 / 8.3。`FromJson` はトレイトメソッドが `self` 必須（3.2）のため印のトレイト + 関連関数 `T.from_json`）。
13. 決定 (2026-11-14) 4-6 効果変数の省略: `Fn*` 境界の効果実引数を省略可能にする（実装済み: 省略すると、渡したクロージャの `uses` / `panics` がそのまま呼び出し側に伝わる。1 関数に省略できる境界は 1 つ。4.3）。
14. 決定 (2026-11-14) 4-7 `TryClone`: トレイト `alloc.alloc.TryClone` にし、`derive [TryClone]` を足す（実装済み。`Clone` を実装する型は `TryClone` も持つ）。
15. 決定 (2026-11-14) 3-3 `Vec` / `String` の土台: unsafe の原始操作（`from_raw_parts` など）は足さず、処理系が安全な箱 `alloc.raw.Buf<T, A>` を 1 つだけ組み込みで持つ（8.3）。`Vec` / `String` はその上に unsafe なしの Kasane で書く。
16. 決定 (2026-11-14) `enum` の `match` の `_` は禁止のまま（全列挙の強制で、列挙子を足すと全 `match` が検査で止まる性質を保つ。E2021）。1 つの形だけを見る `if let` と `式 is パターン` を足す（4.6。セルフホストの試作 `selfhost/README.md` 6 章の 6）。
17. 決定 (2026-11-14) 再帰する型の破棄: `derive [Drop]` を足し、処理系が深さに依らない（再帰呼び出しをしない）破棄を生成する。スタックが溢れない保証は保つ（5.3、E4013。対象外の型は E2051。`selfhost/README.md` 6 章の 7）。
18. 決定 (2026-11-15) 4-1 非同期の第 1 段（5.6 の「決定 (第 1 段)」）: 協調実行器 `std.task`、中断をまたぐ借用は E3050（保守側）、タスクの待ちは `join_task`（`JoinHandle.join` と名前で区別する）。第 1 段で決めた「取り消しは無し」「`block_on` の呼び出し側も `suspend` を宣言」「ネイティブは E9040」は後の段で置き換えた: ネイティブへの下ろし（第 2 段）、取り消し `Task<T>.cancel`（第 4 段、解放の要る値を持つタスクは E4022）、`suspend` は渡す閉包が中断するときだけ要る。複数スレッドの実行器 `block_on_threads` / `spawn` もある（5.6）。どの実行系で動くかは `docs/engine-matrix.md`。
19. 決定 (2026-11-15) `extern` と `core.ptr` の関数の値化: 値として扱わない（3.8）。`unsafe` の中でも変数・フィールド・クロージャ・戻り値・`if let` の束縛に入れられず、外から普通の関数として呼べる穴を塞ぐ。2026-11-15 の「`unsafe` の中での値としての参照は受理」を取り消し、E5003 で拒否する。
20. 決定 (2026-11-15) ドキュメント: 定義を指す鍵は FQN。行番号はソースにも文書にも書かず、`ksn` が出力のたびに計算する（編集や `ksn fmt` の並べ替えでずれないため）。`///` の中のリンクは FQN（3.2。解決しなければ E1125）。LLM 向けの索引は `ksn index`（7）。コード例（`ksn` の囲み）は `ksn test` が実行する（`--doc` で例だけ。3.2）。モジュールの説明は、ファイル先頭の `///` と空行 1 行で書く（文法の字句層の例外。`spec/grammar.ebnf`）。
21. 決定 (2026-12-02) 設計文書の決め方: 各設計文書の「利用者に決めてもらう項目」は、書かれた推奨を既定として採る。推奨どうしが食い違うときは、信頼の変換 > 改修計画 > 証明の導入 > エフェクトの細分化 > 入力言語と拡張子 > 書き方の想定例 の順で上の文書の推奨を採る。推奨を採らなかったもの・利用者が直接決めたものだけを `docs/decisions/README.md` に記録する。
22. 実行系の一本化: `ksn run` / `ksn test` の既定は KIR のバイトコード VM とし、木走査（`--engine=tree`）は廃止予定とする（`docs/design/設計_VM一本化.md`）。実行系を黙って切り替えない: 既定の VM が下ろせずに木走査で走らせるときは必ず標準エラーに 1 行の理由を出し、`--engine=vm` / `KSN_ENGINE=vm` は木走査へ退避しない。`ksn build --release` で下ろせない形は E9040 で止まる。
23. 決定 (2026-12-03, 2026-12-06) 保証の範囲: 保証する性質は G1〜G14 とする。2026-12-03 に資源の漏れなし（G11）・スタックの静的な上界（G12）・停止の一部（G13）・能力の実行時の強制（G14。Linux では保証する）を足した。2026-12-06 に信頼の変換（`docs/design/設計_信頼の変換.md`）0 章・1 章の範囲をそのまま承認した: G1〜G14 とその主張の範囲・確かめ方の強さ、保証しないものの一覧、攻撃者 4 種（弱い LLM・悪意の依存・改ざんされた配布物・信頼できない実行時の入力）。`ksn` の実行体と OS は信頼の土台に入れる。機械で読める写しは `spec/guarantees.toml`。
24. 決定 (2026-12-03) `extern` のライブラリ（段 1a の S1・S5）: `link "<ライブラリ>:記号"` と書き、ライブラリは論理名 `c`（libc）・`m`（libm）か、宣言したパッケージの `[native]` に挙げた名前だけ（3.8）。ライブラリの無い `link "記号"` は E1031、パス・ファイル名・`[native]` に無い名前は E1032。static の名前はリンク時に解決し、VM も `[native]` のライブラリからだけ引く。wasm の `env:` の import と Windows の `msvcrt` はこの制限の外。
25. 名前 `ksn` の予約（段 1a の R1）: `ksn` は処理系が生成する補助の名前空間（`ksn.thr.*` など）なので、パッケージ名・依存名の `ksn` は E9004、定義の FQN やモジュールの道が `ksn` で始まる形は E1001。
26. 依存の許可（段 1a）: 依存の `[unsafe] modules`・`extern`・`[native]` は、根の `kasane.toml` の `[trusted]` の項目 `unsafe` / `link` / `native` の hash が今の面の hash と一致するとき（または 27 の枠の中のとき）だけ効く（8.1）。`path` と `registry` の依存も `git` と同じく `kasane.lock` に hash と公開の署名・効果を記録して照らす。許可を広げる変更・`[trusted]` の面の変更・新しい全権の印は承認の門に掛かり、`ksn lock --diff` が出すトークンを添えた `ksn lock --accept 依存@<トークン>`（27 の `approvals = "root"` のときは `sudo ksn approve`）でしか通らない。
27. 決定 (2026-12-03, 2026-12-04) 人の承認: 許可を広げるのは人だけとする。人が置く全体の許可（枠）は固定の場所 `/etc/ksn/policy.toml` の 1 か所で、ファイルと `/etc/ksn`・`/etc` が root の持ち物でなければ無視する（環境変数・`~/.config`・パッケージの中からの上書きは無い。Linux 以外では無い）。枠で自動で承認するのは人の承認の記録が無いものだけで、人が承認済みの状態からの広がりは枠の中でも門に掛ける。枠に `approvals = "root"` を置くと、門に掛かる承認は人が `sudo ksn approve 依存@<トークン>` で `/etc/ksn/approvals/` に書いた root の持ち物の記録でしか効かない。前提は AI のアカウントに sudo が無く、sudo で走らせる `ksn` を AI が書けないこと。WSL は Windows の側から root になれるので、そこではこの守りは効かない。
28. 決定 (2026-12-03) Edition 1 の凍結の時期: アルファ版の間は凍結の時期を気にしない（改修計画の段 7 は最後に回す）。
29. 決定 (2026-12-06) 仕様書の扱い: この仕様書を作り直してリポジトリに入れ、正本にする。決定の記録は公開してよいものだけを移す。

## 10. 変更履歴

変更は `CHANGELOG.md` に記録する（実装計画の番号ごとに新しい順）。この仕様書の版はリリースの版に従い、今は `0.1.0-alpha.1` である。リポジトリの外にあった簡易仕様書の 0.10.45（2026-11-26）までの版ごとの履歴は持ち込まない。それ以降の変更は `CHANGELOG.md` を見る。

互換性: 版が `0.x` の間（アルファの間）は、言語の仕様・標準ライブラリ・道具が互換性の無い形で変わることがある。同じ edition の中で受理を減らさない約束（健全性の修正だけ例外）は、Edition 1 の凍結から課す（9 章 28、`docs/design/設計_信頼の変換.md`）。
