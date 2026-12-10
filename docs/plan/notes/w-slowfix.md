# w/slowfix

- `unsound/spawn_err_loses_linear` を外した: 段 5 M4 で `std.thread.spawn` が `Result<JoinHandle, SpawnError<F>>` でなく `JoinHandle` を直接返す (panics may) 形になり、「spawn 失敗で線形の閉包が失われる」状況自体が無くなった。今の形では閉包は spawn に必ず渡り、E3003 になる経路が無い (残る E4001 は join の効果 `state` 不足で意図と無関係)。同等の意図の入力は作れない。
- `rephrase_known_fp.txt`: `ok_spawn_{send_captures,static_const,static_fn_result,static_literal}#0` の誤検出は、Result の match を iflet に直す `match2iflet` から、JoinHandle を `t.rp_id(...)` に通す `id` に移った (既存の `ok_spawn_move_linear` の id と同じ種類)。`static_str_merge_ok#1` の match2iflet は塞がった。REPHRASE_UPDATE=1 で再生成。検査器は緩めていない。
