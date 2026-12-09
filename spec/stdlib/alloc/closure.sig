// 環境を持つ閉包を、所有の関数値にする型。`F` は `fn(..) -> R` で、検査器は `Closure<fn(..) -> R>` を呼べる所有の値
// (普通の `fn(..)` と同じ `f(x)` で呼ぶ。Copy でも Clone でもなく、最後の持ち主が環境を解放する。複製は `try_clone`) として扱う。
type alloc.closure.Closure[F] pub
    pointer: *mut F
end alloc.closure.Closure

// 環境を持つ閉包を `Closure<fn(..) -> R>` にする (環境はヒープに置く。確保の失敗は `AllocError`)。
// 戻り値の `Closure` の中の型は `F` と同じ引数・戻り値・効果の `fn(..) -> R` (検査器が決める)。
fn alloc.closure.pack[F](f: F) -> Result<alloc.closure.Closure<F>, alloc.alloc.AllocError> uses [alloc] panics never pub

// `Closure` の複製。環境を新しく確保して取り込みの値も複製する (確保の失敗は `AllocError`)。`Closure` は Copy でも Clone でもないので、複製はこの関数だけ。
fn alloc.closure.try_clone[F](f: &F) -> Result<F, alloc.alloc.AllocError> uses [alloc] panics never pub
