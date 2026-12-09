写し済み (w/docs6)

# w-lockfix: `ksn update` のあとの `ksn lock --upgrade` が E9071 を承認なしに消す穴

## 原因

`write_lock` (stage0/src/cli.rs) の `--upgrade` (`fill`) の経路は、`same_source` (記録を取ったソースの hash = `recorded_from` か `hash` が今のソースと同じ) かつ
`r == n` (効果の署名 `Api` が同じ) なら、記録 `recs` (`api.kir`・`panic_points`・`props`) を今の値へ丸ごと置き換えた。
`recorded_from` は「記録が今の署名と違う」ときだけ書かれる (`r != n`) ので、本体だけが変わり署名が同じ依存では、`ksn update` が `hash` を進めても `recorded_from` が残らず、
`same_source` が真になる。`--upgrade` が `api.kir` を今の値に書き直し、E9071 が承認なしに消えた。

## 直し

- `lockapi::upgrade_recs(old, now, kir_comparable)` を足し、`--upgrade` が書く `recs` をこれ越しにした。
  - 取り方の版 (`kir_hash`) が同じ lock で記録済みの `api.kir` は旧値を保つ (E9071 が残り、`--accept <依存>@<トークン>` が要る)。
  - `panic_points` は増える向きだけ旧値を保つ。減る・同じ・記録の無い関数は今の値。
  - `props` は `stage3_gate` が止める向き (強さの低下・前提の増加) なら旧値を保つ。強まる向きと記録の無い鍵は今の値。
  - 記録の無い鍵と古い版の `api.kir` (`kir_comparable` が偽) は今の値で埋める (`--upgrade` の本来の目的)。
- E9071 の判定 (`stage3_gate`) 自体は source に頼らず、lock の記録と今の値の比べだけ。変更なし。`ksn update` の hash 記録し直しもそのまま。

## 試験

`stage0/tests/lock_gate3.rs::upgrade_after_update_keeps_e9071_until_accepted` (本体の変化と panic 点の増加の 2 通り: update → E9071 → upgrade しても記録が不変 → accept で通る)。

## 残り

- `recorded_from` が `r != n` のときだけ書かれる点は変えていない (L4 の精密化の判定は従来どおり)。`recs` の差だけが原因の `recorded_from` 無しの状態は、`upgrade_recs` が受け止める。
- CHANGELOG・設計書 (`設計_信頼の変換.md` 3.5) への追記は統合時。
