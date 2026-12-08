// 環境を持つ閉包を、型を消した関数値 (`fn(..) -> R`) にする (環境はヒープに置く。確保の失敗は `AllocError`)。
// 戻り値の `Result` の中の型は `F` と同じ引数・戻り値・効果の `fn(..) -> R` (検査器が決める)。
fn alloc.closure.pack[F](f: F) -> Result<F, alloc.alloc.AllocError> uses [alloc] panics never pub
