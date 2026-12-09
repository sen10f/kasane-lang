写し済み (w/docs6)

# w-fixca: check_all の 4 件落ちの修正

- prim.sig: 1 行目の注釈を削除 (impl_line に lead コメントは付けられず、100 字超でもあった)。`fmtsig.py` で整形 (impl を UTF-8 バイト順へ)。
- prim.sig の `for str`: grammar の impl_line に `"str"` を許す形を足した (`&str` 以外で str が出るのは prim.sig の表だけ)。
- xref: 基本型の組み込みの impl の表 (core/prim.sig、設計_改修計画 C3・決定 30) はメソッドを持たないので、`core/prim.sig` の impl でメソッドが無いときは「methods != required」を出さない。本体は処理系の組み込みで、.sig に fn を書く形にすると 284 impl 行ぶんの宣言が要り、num.sig の生成物と二重になる。表に書く形 (決定 30) を保つ側を選んだ。他のファイルの規則は変えない。
- collections.sig: HashMap.with_seed を削除 (本体のある .ksn 側にだけ置く。len など他の pub 関数と同じ)。collections.ksn: with_seed を HashMapIter の impl 行の前へ移動 ([order])。
- .ksnr: `tests/ksnr_roundtrip.py --write` で合わせた。lock は触らない。取り込み側で `ksn lock --upgrade`。
