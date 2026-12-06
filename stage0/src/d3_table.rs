//! D3 の「対象外」の 3 分けの表 (docs/plan/実装計画.d/d3-unsupported.md) を、下ろしの理由の文から引く形にしたもの (段 1b の 1bS)。
//! 1bS では `ksn check --native --json` の W9040 に分類と表の行を載せ、tests/d3_tally.py が数えるのに使うだけで、合否は変えない。
//! 行の `pat` は理由の文そのもの (`{}` は下ろしが埋める所) で、md の表の 225 行のうち同じ文を 1 行にまとめた 179 行と、表の外で見つかった 4 行 (226〜229) である。
//! fix と正規形は 11 行 (md の 12 行。83 と 84 は同じ文)。行 150 (所有物を持つ ok_or) は D3-0 で下ろしを直して消した。
// shortcut: 文字列で照合する。理由に番号を振るとき (D3 の後半) に番号の照合へ移す。

/// 分類。`Fix`・`Canon` は書き換え先があり、段 1b で誤り (E9041) にする候補。`Lower` は警告と `trusted = false` に留める。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Fix,
    Canon,
    Lower,
}

impl Class {
    pub fn name(self) -> &'static str {
        match self {
            Class::Fix => "fix",
            Class::Canon => "canon",
            Class::Lower => "lower",
        }
    }
}

pub struct Row {
    /// 理由の文。`{}` は任意の文字列に当たる。
    pub pat: &'static str,
    pub class: Class,
    /// d3-unsupported.md の表の番号 (同じ文の行が複数あるときは最初の番号)。
    pub row: u32,
    /// 書き換え先 (`Lower` は空)。
    pub to: &'static str,
}

pub const ROWS: &[Row] = &[
    Row { pat: "match の腕の値になるクロージャは段階 1 の対象外", class: Class::Lower, row: 1, to: "" },
    Row { pat: "型 {} は段階 1 の対象外", class: Class::Lower, row: 2, to: "" },
    Row { pat: "引数の型 {} は段階 1 の対象外 ({})", class: Class::Lower, row: 3, to: "" },
    Row { pat: "戻り値の型 {} は段階 1 の対象外 ({})", class: Class::Lower, row: 4, to: "" },
    Row { pat: "! を返す関数 {} の本体が戻りうる (発散しない形は段階 1 の対象外)", class: Class::Lower, row: 5, to: "" },
    Row { pat: "式 {} は段階 1 の対象外", class: Class::Lower, row: 6, to: "" },
    Row { pat: "リテラル {} は段階 1 の対象外", class: Class::Lower, row: 7, to: "" },
    Row { pat: "型引数付きの名前は段階 1 の対象外", class: Class::Lower, row: 8, to: "" },
    Row { pat: "名前 {} は段階 1 の対象外 (名前の一部だけが解決される)", class: Class::Lower, row: 9, to: "" },
    Row { pat: "名前 {} は段階 1 の対象外", class: Class::Lower, row: 10, to: "" },
    Row { pat: "定数 {} の形が対象外", class: Class::Lower, row: 11, to: "" },
    Row { pat: "定数 {} は段階 1 の対象外 (整数のフィールドだけ)", class: Class::Lower, row: 12, to: "" },
    Row { pat: "定数 {} は段階 1 の対象外", class: Class::Lower, row: 13, to: "" },
    Row { pat: "型 {} の比較は段階 1 の対象外", class: Class::Lower, row: 14, to: "" },
    Row { pat: "整数のビット演算は段階 1 の対象外", class: Class::Lower, row: 15, to: "" },
    Row { pat: "演算子 {} は段階 1 の対象外", class: Class::Lower, row: 16, to: "" },
    Row { pat: "整数のビット反転は段階 1 の対象外", class: Class::Lower, row: 17, to: "" },
    Row { pat: "単項演算子 {} は段階 1 の対象外", class: Class::Lower, row: 18, to: "" },
    Row { pat: "式を呼ぶ形は段階 1 の対象外", class: Class::Lower, row: 19, to: "" },
    Row { pat: "std.thread.spawn は段階 1 の対象外", class: Class::Lower, row: 20, to: "" },
    Row { pat: "メソッド {} は段階 1 の対象外 (利用者の型のメソッド呼び出しは未対応。&mut の受け手は参照の対応が要る)", class: Class::Lower, row: 21, to: "" },
    Row { pat: "メソッド {} は段階 1 の対象外", class: Class::Lower, row: 22, to: "" },
    Row { pat: "メソッド {} の受け手や引数が段階 1 の対象外", class: Class::Lower, row: 23, to: "" },
    Row { pat: "呼び出し {} (列挙子の値のメソッド) は段階 1 の対象外", class: Class::Lower, row: 24, to: "" },
    Row { pat: "局所 {} の関数値の呼び出しは段階 1 の対象外", class: Class::Lower, row: 25, to: "" },
    Row { pat: "呼び出し {} は段階 1 の対象外", class: Class::Lower, row: 26, to: "" },
    Row { pat: "関数値の引数の型は段階 1 の対象外", class: Class::Lower, row: 27, to: "" },
    Row { pat: "戻らない関数値の呼び出しは段階 1 の対象外", class: Class::Lower, row: 28, to: "" },
    Row { pat: "関数値の戻り値の型は段階 1 の対象外", class: Class::Lower, row: 29, to: "" },
    Row { pat: "呼び先 {} は段階 1 の対象外 (メソッド・本体なし)", class: Class::Lower, row: 30, to: "" },
    Row { pat: "呼び先 {} の引数の型は段階 1 の対象外", class: Class::Lower, row: 31, to: "" },
    Row { pat: "呼び先 {} の戻り値の型は段階 1 の対象外", class: Class::Lower, row: 32, to: "" },
    Row { pat: "型引数付きのメソッドは段階 1 の対象外", class: Class::Lower, row: 33, to: "" },
    Row { pat: "wrapping_* の受け手か引数が段階 1 の対象外", class: Class::Lower, row: 35, to: "" },
    Row { pat: "ブロック・if の値になるクロージャは段階 1 の対象外", class: Class::Lower, row: 36, to: "" },
    Row { pat: "文 {} は段階 1 の対象外", class: Class::Lower, row: 37, to: "" },
    Row { pat: "行 {}: if の型 {} は段階 1 の対象外", class: Class::Lower, row: 38, to: "" },
    Row { pat: "Box の中身の型 {} は対象外", class: Class::Lower, row: 39, to: "" },
    Row { pat: "{}<{}> は段階 1 の対象外 (要素は 64 ビット以下のスカラーか集成体だけ)", class: Class::Lower, row: 40, to: "" },
    Row { pat: "型 {} は型引数付きで段階 1 の対象外", class: Class::Lower, row: 41, to: "" },
    Row { pat: "{} は段階 1 の対象外 (この型は KIR の型表に入らない: 構造体・列挙型でない、または型引数付き)", class: Class::Lower, row: 42, to: "" },
    Row { pat: "参照の指す先 {} は段階 1 の対象外", class: Class::Lower, row: 43, to: "" },
    Row { pat: "ユニット型のフィールドは段階 1 の対象外", class: Class::Lower, row: 44, to: "" },
    Row { pat: "入れ子の Option のフィールドは段階 1 の対象外", class: Class::Lower, row: 45, to: "" },
    Row { pat: "Result のフィールドは段階 1 の対象外", class: Class::Lower, row: 46, to: "" },
    Row { pat: "型 {} は段階 1 の対象外 (構造体・列挙型でない、またはジェネリクス)", class: Class::Lower, row: 47, to: "" },
    Row { pat: "再帰的な型 {} は段階 1 の対象外", class: Class::Lower, row: 48, to: "" },
    Row { pat: "型 {} は段階 1 の対象外 (型パラメータ以外のジェネリクス、または型引数の個数が違う)", class: Class::Lower, row: 49, to: "" },
    Row { pat: "添字で借りた要素のフィールドの所有物を値で使う (移す) 形は段階 1 の対象外", class: Class::Lower, row: 51, to: "" },
    Row { pat: "一時の値のフィールドからの所有物の移動は段階 1 の対象外", class: Class::Canon, row: 52, to: "`let u = make_user(); let name = u.name;`" },
    Row { pat: "構造体リテラルの名前が段階 1 の対象外", class: Class::Lower, row: 54, to: "" },
    Row { pat: "フィールド {} の型 {} への参照は段階 1 の対象外", class: Class::Lower, row: 55, to: "" },
    Row { pat: "列挙型 {} は段階 1 の対象外", class: Class::Lower, row: 56, to: "" },
    Row { pat: "共有参照 &T を通した代入は段階 1 の対象外", class: Class::Lower, row: 57, to: "" },
    Row { pat: "パターン {} は段階 1 の対象外", class: Class::Lower, row: 58, to: "" },
    Row { pat: "リテラルのパターン {} は段階 1 の対象外", class: Class::Lower, row: 59, to: "" },
    Row { pat: "参照越しのタプルのフィールドの型は段階 1 の対象外", class: Class::Lower, row: 60, to: "" },
    Row { pat: "参照越しのタプルの集成体のフィールドは段階 1 の対象外", class: Class::Lower, row: 61, to: "" },
    Row { pat: "参照越しの列挙子のペイロードの型は段階 1 の対象外", class: Class::Lower, row: 62, to: "" },
    Row { pat: "パターン {} は集成体の型に対して段階 1 の対象外", class: Class::Lower, row: 65, to: "" },
    Row { pat: "行 {}: match の型 {} は段階 1 の対象外", class: Class::Lower, row: 66, to: "" },
    Row { pat: "空の配列リテラルは段階 1 の対象外", class: Class::Lower, row: 67, to: "" },
    Row { pat: "配列の要素の型は段階 1 の対象外 (要素は整数・浮動小数・bool・ptr、所有物を持たない集成体だけ)", class: Class::Lower, row: 68, to: "" },
    Row { pat: "配列の要素の大きさが決まらない (段階 1 の対象外)", class: Class::Lower, row: 69, to: "" },
    Row { pat: "配列が大きすぎる (段階 1 の対象外)", class: Class::Lower, row: 70, to: "" },
    Row { pat: "長さか要素の型が分からない配列の写しは段階 1 の対象外", class: Class::Lower, row: 71, to: "" },
    Row { pat: "配列の配列の写しは段階 1 の対象外 (局所の配列は要素を {ptr, len} で並べ、写すと中の配列を共有する)", class: Class::Lower, row: 72, to: "" },
    Row { pat: "{} の要素の型 {} は段階 1 の対象外", class: Class::Lower, row: 76, to: "" },
    Row { pat: "Buf の要素の型が段階 1 の対象外", class: Class::Lower, row: 77, to: "" },
    Row { pat: "swap_remove の要素の型が対象外", class: Class::Lower, row: 78, to: "" },
    Row { pat: "チャネルの端のメソッド {} は段階 1 の対象外 (send / recv / clone / Receiver.close だけ)", class: Class::Lower, row: 79, to: "" },
    Row { pat: "型 {} の比較は段階 1 の対象外: 所有物を持つ型の == / != は値渡しで所有が移るため", class: Class::Lower, row: 80, to: "" },
    Row { pat: "型 {} の比較は段階 1 の対象外: {}", class: Class::Lower, row: 81, to: "" },
    Row { pat: "パターン {} は所有物を持つ型に対して段階 1 の対象外", class: Class::Lower, row: 82, to: "" },
    Row { pat: "フィールドの値を所有物を束縛する match の対象にする形 (部分的な移動) は段階 1 の対象外", class: Class::Fix, row: 83, to: "`let name = s.name; match name { .. }`" },
    Row { pat: "参照を通したフィールドの移動は段階 1 の対象外 (借用の中身を移すことになる)", class: Class::Lower, row: 86, to: "" },
    Row { pat: "ペイロードを持つ列挙型のフィールドの移動は段階 1 の対象外", class: Class::Lower, row: 87, to: "" },
    Row { pat: "Result のフィールドの移動は段階 1 の対象外", class: Class::Lower, row: 88, to: "" },
    Row { pat: "クロージャの変数への代入は段階 1 の対象外", class: Class::Lower, row: 89, to: "" },
    Row { pat: "core.mem の引数の HashMap は段階 1 の対象外 (ヘッダの種類を保てない)", class: Class::Lower, row: 90, to: "" },
    Row { pat: "core.mem の引数の指す先の型 {} は段階 1 の対象外", class: Class::Lower, row: 91, to: "" },
    Row { pat: "所有する Vec / String の &mut の形が段階 1 の対象外", class: Class::Lower, row: 92, to: "" },
    Row { pat: "呼び先 {} は段階 1 の対象外 (型引数の単相化は自由関数だけ)", class: Class::Lower, row: 93, to: "" },
    Row { pat: "手書きの Drop を含む値を取り込んだクロージャを値で受けた {} が、呼ぶ以外に使う (転送・取り込み) 形は段階 1 の対象外", class: Class::Lower, row: 94, to: "" },
    Row { pat: "手書きの Drop を含む値を取り込んだ FnOnce のクロージャを、必ず呼ぶとは限らない {} へ値で渡す形は段階 1 の対象外", class: Class::Lower, row: 95, to: "" },
    Row { pat: "手書きの Drop を含む値を取り込んだクロージャを {} へ値で渡す形 (FnOnce の境界・戻り値に含む) は段階 1 の対象外", class: Class::Lower, row: 96, to: "" },
    Row { pat: "try_clone の要素の型 {} は段階 1 の対象外", class: Class::Lower, row: 103, to: "" },
    Row { pat: "try_clone の要素の型 {} は段階 1 の対象外 (入れ子の所有物か構造体)", class: Class::Lower, row: 104, to: "" },
    Row { pat: "メソッド {} は段階 1 の対象外 (戻り値が Option / Result / 参照のため)", class: Class::Lower, row: 106, to: "" },
    Row { pat: "メソッド {} の引数は段階 1 の対象外", class: Class::Lower, row: 107, to: "" },
    Row { pat: "取り込みのあるクロージャをここに渡すのは段階 1 の対象外", class: Class::Lower, row: 109, to: "" },
    Row { pat: "関数 {} の型は段階 1 の対象外", class: Class::Lower, row: 111, to: "" },
    Row { pat: "sub の要素の型 {} は段階 1 の対象外", class: Class::Lower, row: 112, to: "" },
    Row { pat: "sub の要素が配列 ({}) のものは段階 1 の対象外 (要素の幅が置き場で食い違う)", class: Class::Lower, row: 113, to: "" },
    Row { pat: "contains の要素の型 {} は段階 1 の対象外 (スカラーだけ)", class: Class::Lower, row: 115, to: "" },
    Row { pat: "contains の要素の型 {} は段階 1 の対象外", class: Class::Lower, row: 116, to: "" },
    Row { pat: "要素の型 {} は段階 1 の対象外", class: Class::Lower, row: 118, to: "" },
    Row { pat: "長さの分からない &[T; N] の局所は段階 1 の対象外", class: Class::Lower, row: 119, to: "" },
    Row { pat: "要素への参照の指す先の型は段階 1 の対象外", class: Class::Lower, row: 120, to: "" },
    Row { pat: "for の本体で反復中の Vec を変更する形は段階 1 の対象外 (再確保で反復が解放後の領域を読む)", class: Class::Lower, row: 122, to: "" },
    Row { pat: "共有の参照の先の Vec を可変で回す形は段階 1 の対象外", class: Class::Lower, row: 123, to: "" },
    Row { pat: "フィールドの所有物の Vec を値で回す for は段階 1 の対象外 (借用の先から要素を移せない)", class: Class::Fix, row: 124, to: "`let items = s.items; for x in items { .. }`" },
    Row { pat: "可変の借用で回す要素の型は段階 1 の対象外", class: Class::Lower, row: 126, to: "" },
    Row { pat: "クロージャの引数か戻り値の型は段階 1 の対象外", class: Class::Lower, row: 128, to: "" },
    Row { pat: "move で取り込んだ {} を本体が変更する形は段階 1 の対象外 (呼び出しをまたぐ状態が要る)", class: Class::Lower, row: 129, to: "" },
    Row { pat: "取り込み {} の型を下ろせない (段階 1 の対象外)", class: Class::Lower, row: 130, to: "" },
    Row { pat: "capture の {} は解放の要る値を取り込むクロージャで、段階 1 の対象外", class: Class::Lower, row: 131, to: "" },
    Row { pat: "ロックのガード {} を move で取り込むクロージャは段階 1 の対象外 (木走査はクロージャを捨ててもガードを外さないので、外す時点を合わせられない)", class: Class::Lower, row: 132, to: "" },
    Row { pat: "capture の {} は解放の要る値を持つので段階 1 の対象外 (所有の移動と解放の規則が要る)", class: Class::Lower, row: 133, to: "" },
    Row { pat: "capture の {} は参照の変数で、取り込みは段階 1 の対象外", class: Class::Lower, row: 134, to: "" },
    Row { pat: "capture の {} のアドレスを取れない (段階 1 の対象外の型)", class: Class::Lower, row: 135, to: "" },
    Row { pat: "copy_from の要素の型 {} は段階 1 の対象外", class: Class::Lower, row: 136, to: "" },
    Row { pat: "dyn にする型 {} は対象外 (型引数付きなど)", class: Class::Lower, row: 137, to: "" },
    Row { pat: "&dyn にする値の型 {} は対象外 (構造体・列挙型への借用だけ)", class: Class::Lower, row: 139, to: "" },
    Row { pat: "Box のメソッド {} は対象外", class: Class::Lower, row: 141, to: "" },
    Row { pat: "Box<dyn> の {} は対象外", class: Class::Lower, row: 143, to: "" },
    Row { pat: "trunc_to_{} は段階 1 の対象外 (64 ビット以下の整数だけ)", class: Class::Lower, row: 144, to: "" },
    Row { pat: "メソッド take は型 {} に対して段階 1 の対象外", class: Class::Lower, row: 145, to: "" },
    Row { pat: "メソッド {} は型 {} に対して段階 1 の対象外", class: Class::Lower, row: 146, to: "" },
    Row { pat: "所有物を持つ Option / Result の unwrap_or は段階 1 の対象外 (捨てる側の解放が要る)", class: Class::Fix, row: 147, to: "`let d = <既定>;` の後 `match name { Some(x) => x, None => d }` (Result は `Ok(x)` / `Err(_)`)。`Some` の腕では `core.mem.drop(d)` してから x を返す" },
    Row { pat: "所有物を持つ Option の {} は段階 1 の対象外", class: Class::Fix, row: 149, to: "`match o { Some(s) => Some(<閉包の本体>), None => None }`" },
    Row { pat: "{} を型 {} で作る形は段階 1 の対象外", class: Class::Lower, row: 151, to: "" },
    Row { pat: "リテラル {} のパターンは型 {} に対して段階 1 の対象外", class: Class::Lower, row: 155, to: "" },
    Row { pat: "パターン {} は型 {} に対して段階 1 の対象外", class: Class::Lower, row: 156, to: "" },
    Row { pat: "行 {}: 型 {} は段階 1 の対象外", class: Class::Lower, row: 160, to: "" },
    Row { pat: "型 {} は借用の判定の対象として段階 1 の対象外", class: Class::Lower, row: 161, to: "" },
    Row { pat: "借用の組の欄の型は段階 1 の対象外", class: Class::Lower, row: 162, to: "" },
    Row { pat: "Option<&T> の Some の中のパターン {} は段階 1 の対象外 (名前・_・構造体・列挙子のパターンだけ)", class: Class::Canon, row: 163, to: "`Some(p) => match p { .. }` (名前で受けて内側を入れ子の match にする)" },
    Row { pat: "? の値の型 {} は戻り値の型 {} と対応しない (段階 1 の対象外)", class: Class::Lower, row: 164, to: "" },
    Row { pat: "列挙子のフィールドの型 {} は借用の対象として段階 1 の対象外", class: Class::Lower, row: 167, to: "" },
    Row { pat: "借用の列挙子の中のパターン {} は段階 1 の対象外 (名前・_・リテラルだけ)", class: Class::Canon, row: 168, to: "`Shape.Rect(s) => { let w = s.w; .. }` か入れ子の match" },
    Row { pat: "型 {} は借用の対象として段階 1 の対象外", class: Class::Lower, row: 169, to: "" },
    Row { pat: "swap の要素の型が段階 1 の対象外", class: Class::Lower, row: 170, to: "" },
    Row { pat: "メソッド {} の引数の型は段階 1 の対象外", class: Class::Lower, row: 171, to: "" },
    Row { pat: "メソッド {} の戻り値の型は段階 1 の対象外", class: Class::Lower, row: 172, to: "" },
    Row { pat: "core.ptr.{} は段階 1 の対象外", class: Class::Lower, row: 173, to: "" },
    Row { pat: "fs の受け手の型 {} は段階 1 の対象外", class: Class::Lower, row: 176, to: "" },
    Row { pat: "所有物を持つ利用者の反復子の連なりは段階 1 の対象外", class: Class::Lower, row: 177, to: "" },
    Row { pat: "iter() の要素の型は段階 1 の対象外", class: Class::Lower, row: 178, to: "" },
    Row { pat: "メソッド {} の self の型は段階 1 の対象外", class: Class::Lower, row: 179, to: "" },
    Row { pat: "メソッド {} は &mut self で参照を返す。受け手がアドレスを取られていない局所のときは対象外", class: Class::Lower, row: 182, to: "" },
    Row { pat: "受け手 {} の型は段階 1 の対象外", class: Class::Lower, row: 183, to: "" },
    Row { pat: "局所 {} の型は段階 1 の対象外", class: Class::Lower, row: 185, to: "" },
    Row { pat: "共有参照を通した &mut の受け手は段階 1 の対象外", class: Class::Lower, row: 186, to: "" },
    Row { pat: "受け手の型は段階 1 の対象外", class: Class::Lower, row: 187, to: "" },
    Row { pat: "clone の対象のペイロードに集成体がある (段階 1 の対象外)", class: Class::Lower, row: 188, to: "" },
    Row { pat: "clone の対象の欄に入れ子の集成体がある (段階 1 の対象外)", class: Class::Lower, row: 189, to: "" },
    Row { pat: "{} は {} のパラメータ ({}) を持つので、単相化は対象外", class: Class::Lower, row: 190, to: "" },
    Row { pat: "net の受け手の型 {} は段階 1 の対象外", class: Class::Lower, row: 191, to: "" },
    Row { pat: "pop の要素の型 {} は段階 1 の対象外", class: Class::Lower, row: 192, to: "" },
    Row { pat: "remove の要素の型 {} は段階 1 の対象外", class: Class::Lower, row: 193, to: "" },
    Row { pat: "clear の要素の型は段階 1 の対象外 (スカラーと所有物だけ)", class: Class::Lower, row: 194, to: "" },
    Row { pat: "get_mut の要素の型 {} は段階 1 の対象外", class: Class::Lower, row: 196, to: "" },
    Row { pat: "行 {}: match の型 {:?} は段階 1 の対象外", class: Class::Lower, row: 197, to: "" },
    Row { pat: "Option<&T> (T は所有物を持つ型) の unwrap は段階 1 の対象外 (借用として取り出す形は `match` の `Some(x)` で書く)", class: Class::Canon, row: 198, to: "`match m.get(k) { Some(v) => v, None => core.panic.panic(\"..\") }`" },
    Row { pat: "unwrap の Err の値の表示は段階 1 の対象外 (表示を下ろせるのは整数・() と、派生の Debug を持つ型だけ)", class: Class::Canon, row: 199, to: "`match r { Ok(v) => v, Err(e) => core.panic.panic(\"..\") }`" },
    Row { pat: "メソッド unwrap は型 {} に対して段階 1 の対象外", class: Class::Lower, row: 200, to: "" },
    Row { pat: "process の受け手の型 {} は対象外", class: Class::Lower, row: 201, to: "" },
    Row { pat: "局所 {} のアドレスを取れない (段階 1 の対象外の型)", class: Class::Lower, row: 202, to: "" },
    Row { pat: "局所 {} のフィールドのアドレスを取れない (段階 1 の対象外の型)", class: Class::Lower, row: 203, to: "" },
    Row { pat: "所有物を持つ型の借用の中身 (*r) を丸ごと読むのは段階 1 の対象外 (借用元と同じ領域を指す所有値ができる)", class: Class::Lower, row: 204, to: "" },
    Row { pat: "{} から {} への変換は段階 1 の対象外", class: Class::Lower, row: 206, to: "" },
    Row { pat: "hash の受け手の整数の型が段階 1 の対象外", class: Class::Lower, row: 207, to: "" },
    Row { pat: "static {} の型は段階 1 の対象外 (配列への参照・配列を要素に持つタプルの static)", class: Class::Lower, row: 209, to: "" },
    Row { pat: "static {} の型は段階 1 の対象外", class: Class::Lower, row: 210, to: "" },
    Row { pat: "static {} の配列は段階 1 の対象外 (要素が配列)", class: Class::Lower, row: 211, to: "" },
    Row { pat: "static {} の配列は段階 1 の対象外 (要素が所有物か、要素が {} 個より多い)", class: Class::Lower, row: 212, to: "" },
    Row { pat: "static {} の可変の参照 (&mut) は段階 1 の対象外", class: Class::Lower, row: 213, to: "" },
    Row { pat: "static {} (Mutex・RwLock) の参照は段階 1 の対象外 (lock() で使う)", class: Class::Canon, row: 215, to: "`LOCK.lock()` を直接呼ぶ" },
    Row { pat: "static {} の配列の参照の形は段階 1 の対象外", class: Class::Lower, row: 216, to: "" },
    Row { pat: "static {} の型への参照は段階 1 の対象外", class: Class::Lower, row: 217, to: "" },
    Row { pat: "メソッド split の受け手・区切り・結果の型が段階 1 の対象外", class: Class::Lower, row: 218, to: "" },
    Row { pat: "メソッド {} は段階 1 の対象外 (core.str.{} の Kasane 版がない)", class: Class::Lower, row: 219, to: "" },
    Row { pat: "文字列の比較の被演算子の型 {} は段階 1 の対象外", class: Class::Lower, row: 220, to: "" },
    Row { pat: "Atomic のメソッド {} は段階 1 の対象外", class: Class::Lower, row: 221, to: "" },
    Row { pat: "static {} の Mutex の値の型 {} は段階 1 の対象外", class: Class::Lower, row: 222, to: "" },
    Row { pat: "{}行: std.task の結果の型 {} は段階 1 の対象外", class: Class::Lower, row: 223, to: "" },
    Row { pat: "spawn の戻り値の型 {} は段階 1 の対象外", class: Class::Lower, row: 224, to: "" },
    Row { pat: "spawn のアロケータの型 {} は段階 1 の対象外", class: Class::Lower, row: 225, to: "" },
    // 表の外で見つかった理由 (d3-unsupported.md の末尾の節。「対象外」の語を使わない)。
    Row { pat: "下ろしの検査に失敗: {}", class: Class::Lower, row: 226, to: "" },
    Row { pat: "for の対象は core.iter.range(a, b) か、要素型の分かる Vec の変数・利用者の反復子の変数だけ段階 1 の対象", class: Class::Lower, row: 227, to: "" },
    Row { pat: "Vec / String の借用は局所変数だけ段階 1 の対象", class: Class::Lower, row: 228, to: "" },
    Row { pat: "Option<&T> の unwrap の結果が集成体への参照でない", class: Class::Canon, row: 229, to: "`match m.get(k) { Some(v) => v, None => core.panic.panic(\"..\") }`" },
];

/// `pat` の `{}` の外の文字列が、この順に `s` に現れるか。
fn matches(pat: &str, s: &str) -> bool {
    let mut rest = s;
    for seg in pat.split("{}").filter(|g| !g.is_empty()) {
        match rest.find(seg) {
            Some(i) => rest = &rest[i + seg.len()..],
            None => return false,
        }
    }
    true
}

fn lit_len(pat: &str) -> usize {
    pat.split("{}").map(str::len).sum()
}

/// 下ろしの理由の文 (`行 N: ` を除いたもの) を表の行に当てる。当たる行のうち `{}` の外の文字が最も長いもの (最も細かい行) を返す。
pub fn classify(why: &str) -> Option<&'static Row> {
    ROWS.iter().filter(|r| matches(r.pat, why)).max_by_key(|r| lit_len(r.pat))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &[&str] = &[
        include_str!("kir_lower.rs"),
        include_str!("kir_lower_agg.rs"),
        include_str!("kir_lower_array.rs"),
        include_str!("kir_lower_buf.rs"),
        include_str!("kir_lower_chan.rs"),
        include_str!("kir_lower_check.rs"),
        include_str!("kir_lower_coll.rs"),
        include_str!("kir_lower_drop.rs"),
        include_str!("kir_lower_dyn.rs"),
        include_str!("kir_lower_enum.rs"),
        include_str!("kir_lower_env.rs"),
        include_str!("kir_lower_ext.rs"),
        include_str!("kir_lower_fb.rs"),
        include_str!("kir_lower_ffi.rs"),
        include_str!("kir_lower_for.rs"),
        include_str!("kir_lower_fs.rs"),
        include_str!("kir_lower_iter.rs"),
        include_str!("kir_lower_method.rs"),
        include_str!("kir_lower_mono.rs"),
        include_str!("kir_lower_net.rs"),
        include_str!("kir_lower_own.rs"),
        include_str!("kir_lower_panic.rs"),
        include_str!("kir_lower_proc.rs"),
        include_str!("kir_lower_refs.rs"),
        include_str!("kir_lower_scalar.rs"),
        include_str!("kir_lower_static.rs"),
        include_str!("kir_lower_str.rs"),
        include_str!("kir_lower_strord.rs"),
        include_str!("kir_lower_sync.rs"),
        include_str!("kir_lower_task.rs"),
        include_str!("kir_lower_thread.rs"),
    ];

    #[test]
    fn every_row_is_a_reason_in_the_lowering() {
        let bad: Vec<&str> = ROWS.iter().map(|r| r.pat).filter(|p| !SRC.iter().any(|s| s.contains(p))).collect();
        assert!(bad.is_empty(), "kir_lower*.rs に無い理由の文 (表を数え直す): {:?}", bad);
    }

    #[test]
    fn rows_are_unique_and_rewrites_only_on_error_classes() {
        let mut seen = std::collections::HashSet::new();
        for r in ROWS {
            assert!(seen.insert(r.pat), "同じ文が 2 行: {}", r.pat);
            assert_eq!(r.to.is_empty(), r.class == Class::Lower, "{}", r.row);
        }
        assert_eq!(ROWS.iter().filter(|r| r.class != Class::Lower).count(), 11);
    }

    #[test]
    fn classify_picks_the_most_specific_row() {
        let r = classify("引数の型 X は段階 1 の対象外 (Y)").unwrap();
        assert_eq!((r.row, r.class), (3, Class::Lower));
        let r = classify("所有物を持つ Option / Result の unwrap_or は段階 1 の対象外 (捨てる側の解放が要る)").unwrap();
        assert_eq!((r.row, r.class), (147, Class::Fix));
        assert!(classify("まったく別の理由").is_none());
        // `HashMap<u32, String>` の `get(..).unwrap()` が出す理由 (表の外で見つかった行 229。行 198 と同じ書き換え先)。
        let r = classify("Option<&T> の unwrap の結果が集成体への参照でない").unwrap();
        assert_eq!((r.row, r.class), (229, Class::Canon));
    }
}
