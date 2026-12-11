#!/usr/bin/env python3
"""ksn (Rust 版) のテスト。使い方: python tests/run_tests.py

Python 参照実装との比較テストは凍結済みで tests/legacy/ にある (拡張子統一前の仕様向け)。
"""
import atexit
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.stdout.reconfigure(encoding='utf-8')
failures = []
NLC = chr(10)
TOML = NLC.join(['[package]', 'name = "t"', 'version = "0.1.0"', 'edition = 1', 'entry = "t.main"', '', '[dependencies]', ''])


def step(name, ok, detail=''):
    print(f'{"ok  " if ok else "FAIL"} {name}')
    if not ok:
        failures.append(name)
        if detail:
            print('     ' + detail.strip().replace(NLC, NLC + '     '))


# 0. Rust 版のビルド (後の段の bench/verify_reference.py などが ksn を使うので最初に。まっさらな checkout・CI でも通るように)
r = subprocess.run(['cargo', 'build', '--release'], cwd=os.path.join(ROOT, 'stage0'), capture_output=True, text=True,
                   encoding='utf-8', errors='replace')
step('stage0: cargo build', r.returncode == 0, r.stderr[-500:])
# 0a. 組み込みの LLVM を外したビルド (`--no-default-features`) も通ること。担当の作業中のビルドで使い、
#     2026-11-20 に実行時の C の最適化の変更で壊れていた。`cargo check` なので target を別にして速く済ませる。
r = subprocess.run(['cargo', 'check', '--release', '--no-default-features', '--bins'], cwd=os.path.join(ROOT, 'stage0'),
                   capture_output=True, text=True, encoding='utf-8', errors='replace',
                   env=dict(os.environ, CARGO_TARGET_DIR=os.path.join(ROOT, 'stage0', 'target', 'nodef')))
step('stage0: cargo check --no-default-features', r.returncode == 0, r.stderr[-800:])

# 0b. 参照実行器 kir_exec の入口 (隠しの KSN_REF_ENGINE=kir_exec は feature `test-hooks` の ksn だけで効く)。信頼の変換 5.6 の基準
#     (適合試験の脚・engine_compare・fuzz3 が `--ref-ksn` で使う)。target は 2a と同じ `target/hooks`。
r = subprocess.run(['cargo', 'build', '--release', '--features', 'test-hooks'], cwd=os.path.join(ROOT, 'stage0'), capture_output=True, text=True,
                   encoding='utf-8', errors='replace', env=dict(os.environ, CARGO_TARGET_DIR=os.path.join(ROOT, 'stage0', 'target', 'hooks')))
step('stage0: cargo build --features test-hooks (kir_exec の入口)', r.returncode == 0, r.stderr[-500:])
_ksn_ref = os.path.join(ROOT, 'stage0', 'target', 'hooks', 'release', 'ksn' + ('.exe' if os.name == 'nt' else ''))
# 0c. 検算器 (別クレート ksn-verify) が ksn と切り離して単独でビルドでき、行数が決定 39 の上限に収まること (段 5)
r = subprocess.run(['cargo', 'check', '--release', '-p', 'ksn-verify'], cwd=os.path.join(ROOT, 'stage0'),
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('stage0: cargo check -p ksn-verify (依存なしの別クレート)', r.returncode == 0, r.stderr[-800:])
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'kverify_lines.py')],
                   capture_output=True, text=True, encoding='utf-8')
step('tests/kverify_lines.py (検算器の行数の報告。上限なし)', r.returncode == 0, r.stdout[-800:])

# 1. 仕様の機械検証
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'spec', 'tools', 'check_all.py')],
                   capture_output=True, text=True, encoding='utf-8')
step('spec/tools/check_all.py', r.returncode == 0, r.stdout[-800:])

# 3. LLM ベンチの参照解 (bench/tasks/*/reference.ksn) が今の検査器で通ること
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'bench', 'verify_reference.py')],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('bench/verify_reference.py', r.returncode == 0, (r.stdout + r.stderr)[-800:])

# 3a. E1 の Rust の基準線の参照解 (bench/tasks/*/rust/reference.rs) が rustc で通ること (信頼の変換 段 0)
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'bench', 'verify_rust_reference.py')],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('bench/verify_rust_reference.py', r.returncode == 0, (r.stdout + r.stderr)[-800:])

# 3b. LLM ベンチのハーネス (モック API でリトライ・採点・invalid 判定を検査。外部には接続しない)
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'bench', 'test_harness.py')],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('bench/test_harness.py', r.returncode == 0, (r.stdout + r.stderr)[-800:])
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'bench', 'e1_ci.py'), 'selftest'],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('bench/e1_ci.py selftest', r.returncode == 0, (r.stdout + r.stderr)[-800:])

# 3c. ドキュメント内の ksn ブロックが ksn check / fmt --check を通ること (docs/m4-examples)。
#     ステージ0 でビルドした ksn を使う。キャッシュは一時ディレクトリ。
_ksn = os.path.join(ROOT, 'stage0', 'target', 'release', 'ksn' + ('.exe' if os.name == 'nt' else ''))
_cache3c = tempfile.mkdtemp(prefix='doc_examples_cache_')
try:
    r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'doc_examples.py')],
                       capture_output=True, text=True, encoding='utf-8', errors='replace',
                       env=dict(os.environ, KSN=_ksn, KSN_CACHE_DIR=_cache3c))
finally:
    shutil.rmtree(_cache3c, ignore_errors=True)
step('docs: ksn check on doc examples', r.returncode == 0, (r.stdout + r.stderr)[-1500:])

# 9b. D5 の決まらない件数が理由ごとに tests/uncertain_floor.json を超えない (信頼の変換 段 0、改修計画 A2)
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'uncertain_floor.py')],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('uncertain floor: D5 の決まらない件数が tests/uncertain_floor.json を超えない', r.returncode == 0, r.stdout + r.stderr)

# 9c. 段 2a の EF12: pub の関数のヘッダの効果と KIR の効果の表がコーパス全体で食い違わない (E9065 が 0)。インスタンスの無い宣言の件数を出す。
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'effect_link.py')],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('effect link: ヘッダと KIR の効果が食い違わない (E9065 が 0)', r.returncode == 0, r.stdout + r.stderr)

# 9c. G13 の total の割合が tests/term_baseline.json を下回らない (段 2b の L7。支配の検査に替えた後に取り直した基準線)。
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'term_stats.py'), '--check'],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('term stats: G13 の total の割合が tests/term_baseline.json を下回らない', r.returncode == 0, r.stdout + r.stderr)

# 9c. 段 5 の終わりの条件: TAST の判定 (arith_proof) と KIR の区間の検算 (kverify::arith) の食い違いが 0 件 (全パッケージ・bench の参照解)。fuzz は --fuzz N で別に回す。
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'ivl_stats.py'), '--check'],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('ivl stats: TAST の判定と KIR の区間の食い違いが 0 件', r.returncode == 0, r.stdout + r.stderr)

# 9c. const の初期化式の評価 (kir_exec): コーパス全体で extern・unsafe・std.process に届く初期化式が 0。
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'const_stats.py')],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('const stats: const の初期化式が extern・unsafe・std.process に届かない (拒んだ件数が 0)', r.returncode == 0, r.stdout + r.stderr)

# 10. ネイティブになった割合 (速い段。cargo test より先に回す、2026-11-23)。
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'native_ratio.py')],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
summary = next((ln for ln in r.stdout.splitlines() if ln.startswith('native ratio:')), 'native ratio: (集計が出力されなかった)')
step(summary, r.returncode == 0, r.stdout + r.stderr)
if r.returncode == 0:
    for ln in r.stdout.splitlines():
        if ln.startswith('note: '):
            print('     ' + ln)

# 9b. 適合試験 (spec/conformance): 意味の基準の規則ごとの期待値を VM とネイティブ (release) と参照実行器 kir_exec で照らす (段 1c の CT・信頼の変換 5.6)。
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'conformance.py'), '--ksn', _ksn, '--ref-ksn', _ksn_ref, '--jobs', '8'],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('tests/conformance.py (spec/conformance, kir_exec + vm + native)', r.returncode == 0, r.stdout[-1500:] + r.stderr[-500:])

# 10a. 参照実行器 kir_exec と VM・ネイティブ (build・release・属性なし) の一致と、VM から木走査への退避の上限 (tests/vm_fallback_floor.json)。退避が増えたら・新しい理由で
#      退避したら失敗 (意味の一本化。黙って退避が増えるのを止める)。
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'engine_compare.py'), '--ksn', _ksn, '--ref-ksn', _ksn_ref, '--jobs', '8',
                    '--legs', 'build,release,noattr', '--floor', os.path.join(ROOT, 'tests', 'vm_fallback_floor.json')],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('tests/engine_compare.py --floor (kir_exec == vm == build/release/noattr, fallback floor)', r.returncode == 0, r.stdout[-1500:] + r.stderr[-500:])
for ln in r.stdout.splitlines():
    if ln.startswith('note: '):
        print('     ' + ln)

# 10a'. 参照実行器 kir_exec・VM・ネイティブ (build・release・属性なし) の差分ファジング (tools/fuzz/fuzz3.py) を種を固定して 80 本。食い違いがあれば失敗。
#      shortcut: rawptr の領域は外す (総称の `*mut T` で木走査が落ちる・ネイティブがピンの幅を検査しない、の既知の差がある)。
#      その 2 つを直すか仕様で決めたら足す。
_fz = tempfile.mkdtemp(prefix='fuzz3_smoke_')
try:
    r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tools', 'fuzz', 'fuzz3.py'), '--ksn', _ksn, '--ref-ksn', _ksn_ref, '--legs', 'build,noattr', '--seed', '7', '--count', '80',
                        '--jobs', '8', '--keep-going', '--min-tries', '40', '--out', _fz,
                        '--areas', 'arrays,closures,droporder,generics,payloads,refs,statics'],
                       capture_output=True, text=True, encoding='utf-8', errors='replace')
finally:
    shutil.rmtree(_fz, ignore_errors=True)
step('tools/fuzz/fuzz3.py (kir_exec == vm == native == build == noattr, 80 programs)', r.returncode == 0, r.stdout[-1500:] + r.stderr[-500:])

# 10a''. 同じ fuzz3 を --never で 100 本 (段 1b の FZ)。main を panics never にして check を通ったものが 101 で終われば失敗。
#       3 つの実行系まで走った本数が 5 本を下回っても失敗 (検査の退行で網に何も掛からなくなったのを見落とさない。今は 8 本)。
_fz = tempfile.mkdtemp(prefix='fuzz3_never_')
try:
    r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tools', 'fuzz', 'fuzz3.py'), '--ksn', _ksn, '--ref-ksn', _ksn_ref, '--seed', '7', '--count', '100',
                        '--jobs', '8', '--keep-going', '--min-tries', '40', '--out', _fz, '--never', '--min-ran', '5',
                        '--areas', 'arrays,closures,droporder,generics,payloads,refs,statics'],
                       capture_output=True, text=True, encoding='utf-8', errors='replace')
finally:
    shutil.rmtree(_fz, ignore_errors=True)
step('tools/fuzz/fuzz3.py --never (panics never の main が 101 で終わらない, 100 programs)', r.returncode == 0,
     r.stdout[-1500:] + r.stderr[-500:])

# 10b. 属性の差分試験 (最適化の約束を全部外した版と出力が同じか。数百本、3 分以内)。
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'attr_diff.py'), '--fast'],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('tests/attr_diff.py --fast', r.returncode == 0, r.stdout + r.stderr)

# 10b2. .ksnr の写し直しの一致 (設計 9.2。段 3 の終わりの条件)。全コーパスの .ksn を .ksnr に逆変換し、写し直して fix・fmt をかけた結果が
#       元とバイト一致すること (検査器が受け入れる fix・fmt の不動点の .ksn が分母)・全パッケージの .ksnr が今の .ksn と合っていること。
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'ksnr_roundtrip.py'), '--strict', '--jobs', str(os.cpu_count() or 4)],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('tests/ksnr_roundtrip.py --strict', r.returncode == 0, r.stdout[-1500:] + r.stderr[-500:])

# 10c. fmt と fix が判定を変えないことの差分試験 (段 1b の B5a。既知の差は tests/fmt_fix_diff_known.json)。
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'fmt_fix_diff.py')],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('tests/fmt_fix_diff.py (fmt と fix の前後で判定・KIR・実行が同じ)', r.returncode == 0, r.stdout[-3000:] + r.stderr[-500:])

# 10d. fmt が畳めずに見送った件数 (W0020) が tests/fold_floor.json より増えない (段 1b の B2-3)。
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'fold_floor.py')],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('tests/fold_floor.py (W0020 の件数が増えない)', r.returncode == 0, r.stdout[-1500:] + r.stderr[-500:])

# 10d2. 1 本化の台帳 (B3): 同じ意味の複数の書き方の件数が tests/oneway_ledger.json より増えない。
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'oneway_ledger.py')],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('tests/oneway_ledger.py (書き方の揺れの件数が台帳より増えない)', r.returncode == 0, r.stdout[-1500:] + r.stderr[-500:])

# 10e. 下ろせない形の理由がどれも D3 の表にある (段 1b の D3-3)。
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'd3_tally.py'), '--jobs', '8'],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
step('tests/d3_tally.py (下ろせない形の理由が表にある)', r.returncode == 0, r.stdout[-1500:] + r.stderr[-500:])

# 2. Rust 版の cargo test (試験のバイナリを並列に回す。ビルドは 0 で先に済ませる)
# 2026-11-23: まず速いバイナリ (`--tier fast`) を回し、ここまでの段 (仕様・参照解・ハーネス・ネイティブ率・速い試験) が
# 1 つでも落ちたら、遅いバイナリと後の段に入らずに止める (落ちる束を 10〜15 分で知らせる)。最後まで回すなら KSN_FULL_ANYWAY=1。
# KSN_TEST_TIER=fast なら遅いバイナリは回さない。
_tier = os.environ.get('KSN_TEST_TIER', 'full')
def _cargo_tier(tier, label):
    r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'par_test.py'), '--tier', tier],
                       capture_output=True, text=True, encoding='utf-8', errors='replace')
    # 落ちたときは、失敗したテストの名前と panic の行を先に出す (末尾は警告で埋まることがある)。
    ct = r.stdout + r.stderr
    fails = '\n'.join(l for l in ct.splitlines() if ' FAILED' in l or 'panicked at' in l or l.startswith('error: test failed'))[:3000]
    step(label, r.returncode == 0, (fails + '\n---\n' + ct[-1500:]) if fails else ct[-1500:])
_cargo_tier('fast', 'stage0: cargo test (fast)')
if failures and os.environ.get('KSN_FULL_ANYWAY') != '1':
    print(f'\n{len(failures)} FAILED (速い段で止めた。遅い試験と後の段は回していない。最後まで回すなら KSN_FULL_ANYWAY=1): {failures}')
    sys.exit(1)
if _tier == 'full':
    _cargo_tier('slow', 'stage0: cargo test (slow)')
# 2a. feature `test-hooks` が要る試験 (隠しの環境変数で借用の診断を捨てる `KSN_SKIP_BORROW_DIAGS` は、配布の
#     バイナリでは効かない。2026-11-21 の脆弱性の直し E1)。target を別にする。
r = subprocess.run(['cargo', 'test', '--release', '--features', 'test-hooks', '--test', 'interp_parity', '--test', 'kir_check_roots', '--test', 'vm_shared_fail', '--test', 'trust_policy', '--test', 'ir_check_inject', '--test', 'kir_effect_link', '--test', 'vm_reload'], cwd=os.path.join(ROOT, 'stage0'),
                   capture_output=True, text=True, encoding='utf-8', errors='replace',
                   env=dict(os.environ, CARGO_TARGET_DIR=os.path.join(ROOT, 'stage0', 'target', 'hooks')))
step('stage0: cargo test --features test-hooks (interp_parity)', r.returncode == 0, r.stdout[-1500:] + r.stderr[-500:])
# 2b. 標準ライブラリに残したコンビネータ・アダプタ自身の検査・下ろしの試験 (隠しの `KSN_ALLOW_B4=1` は配布の実行体では効かない
#     ので、`#[cfg(feature = "test-hooks")]` を付けた試験だけをここで回す)。target は 2a と同じ。
B4_HOOK_TESTS = ['a_wrong_closure_result_in_the_native_build_fails_the_check', 'a_wrong_iterator_result_in_the_native_build_fails_the_check', 'a_wrong_slice_result_in_the_native_build_fails_the_check', 'b2_folded_arm_body_counts_as_a_use_of_the_binding', 'closure_effects_flow_through_method_calls', 'd5_determines_fn_items_dyn_args_bound_receivers_and_explicit_targs', 'fix_does_not_narrow_may_over_an_undetermined_call', 'for_enumerate_destructuring', 'kir_iter_adapters_are_typed_through_the_impl', 'kir_method_fn_bound_is_unified_with_the_argument', 'kir_closure_capture_by_mut_ref_writes_through', 'kir_closure_captures_and_iter_pipes_match_tree_walker', 'kir_closure_environment_is_passed_as_leading_arguments', 'kir_closure_reports_unsupported_captures_with_a_reason', 'kir_chan_aggregate_elements_match_tree_walker', 'kir_sync_empty_recv_with_live_sender_deadlocks_like_the_tree_walker', 'kir_sync_values_match_tree_walker', 'owned_ok_or_frees_the_receiver_when_the_argument_returns_early', 'the_llvm_backend_compiles_slices_and_for_loops', 'the_llvm_backend_inlines_closures_and_fuses_iterator_pipelines', 'the_llvm_backend_runs_user_defined_iterators', 'native_big_chain', 'native_custom_iter_filter_fold', 'native_custom_iter_fold', 'native_empty_custom_iter', 'native_filter_take_count', 'native_g5_iter_forms', 'native_g5_result_map', 'native_long_chain', 'native_map_capture', 'native_range_local_fold_count_and_option_combinators', 'native_take_boundaries', 'native_take_count', 'native_two_instances', 'option_ok_or', 'pure_closures_and_methods_stay_silent', 'root_undetermined_call_does_not_skip_const_init_checks', 'undetermined_calls_are_e4035_in_dependencies_and_a_warning_in_the_root', 'unwrap_on_none_panics_with_exit_code_101_in_the_native_build']
r = subprocess.run(['cargo', 'test', '--release', '--features', 'test-hooks', '--test', 'check_diag', '--test', 'fmt_fix', '--test', 'kir_m4_lowering', '--test', 'kir_native_gaps3', '--test', 'kir_native_gaps4', '--test', 'kir_native_gaps5', '--test', 'threads', '--test', 'kir_lower', '--test', 'kir_lower2', '--test', 'kir_lower3', '--test', 'kir_native', '--', *B4_HOOK_TESTS], cwd=os.path.join(ROOT, 'stage0'),
                   capture_output=True, text=True, encoding='utf-8', errors='replace',
                   env=dict(os.environ, CARGO_TARGET_DIR=os.path.join(ROOT, 'stage0', 'target', 'hooks')))
step('stage0: cargo test --features test-hooks (B4 のコンビネータ)', r.returncode == 0, r.stdout[-1500:] + r.stderr[-500:])

HR = """fn hr.main() -> Result<(), std.io.Error> uses [io.console.out, time.mono] panics never
    for _ in core.iter.range(0u8, 80u8) {
        let r = hr.msg()
        core.mem.drop(r)
        std.thread.sleep(100u64)
    }
    Ok(())
end hr.main

fn hr.msg() -> Result<(), std.io.Error> uses [io.console.out] panics never
    std.io.print_line("v1")
end hr.msg
"""
# 9. Rust 版 ksn のホットリロード / ビルド / テスト --both
RSEXE = os.path.join(ROOT, 'stage0', 'target', 'release', 'ksn' + ('.exe' if os.name == 'nt' else ''))
with tempfile.TemporaryDirectory() as td:
    os.makedirs(os.path.join(td, 'src'))
    open(os.path.join(td, 'kasane.toml'), 'w', newline=NLC).write(TOML.replace('"t"', '"hr"').replace('t.main', 'hr.main'))
    open(os.path.join(td, 'kasane.lock'), 'w', newline=NLC).write('version = 1' + NLC)
    src = os.path.join(td, 'src', 'hr.ksn')
    open(src, 'w', newline=NLC).write(HR)

    proc = subprocess.Popen([RSEXE, 'run', '--watch'], cwd=td,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            text=True, encoding='utf-8')
    assert proc.stdout is not None and proc.stderr is not None
    out_parts = []
    err_parts = []

    def drain(stream, parts):
        for line in stream:
            parts.append(line)

    tout = threading.Thread(target=drain, args=(proc.stdout, out_parts))
    terr = threading.Thread(target=drain, args=(proc.stderr, err_parts))
    tout.start()
    terr.start()
    # ksn が "hot reload: watching" を stderr に出すまで待つ（検査後、実行直前）。
    # この信号を待ってから書き換えれば、旧版（v1）が最初に実行され、ウォッチャの
    # 最初の poll（200 ms 毎）より前に v1 が出る。固定の壁時計待ちに依存しない。
    deadline = time.time() + 60.0
    watching = False
    while time.time() < deadline:
        if any('hot reload: watching' in line for line in err_parts):
            watching = True
            break
        time.sleep(0.02)
    assert watching, 'hot reload: watching が stderr に現れなかった'
    open(src, 'w', newline=NLC).write(HR.replace('v1', 'v2'))
    try:
        rc = proc.wait(timeout=60)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait()
        rc = -1
    tout.join()
    terr.join()
    out = ''.join(out_parts)
    err = ''.join(err_parts)
    step('rust ksn: hot reload applies a body change while running',
         rc == 0 and 'v1' in out and 'v2' in out and 'bodies updated' in err, out + err)
cache2 = tempfile.mkdtemp(prefix='ksn_runtests_cache_')
# 後始末: 正常終了でも例外でも消す (KSN_KEEP_TMP=1 のときは残す)。
atexit.register(lambda: None if os.environ.get('KSN_KEEP_TMP') == '1' else shutil.rmtree(cache2, ignore_errors=True))
envc = dict(os.environ, KSN_CACHE_DIR=cache2)
d = os.path.join(ROOT, 'examples', 'native')
r = subprocess.run([RSEXE, 'build', '--release'], cwd=d, capture_output=True, text=True, encoding='utf-8', env=envc)
exe2 = os.path.join(d, 'target', 'release', 'native.exe' if os.name == 'nt' else 'native')
step('rust ksn: build produces a native executable', r.returncode == 0 and os.path.exists(exe2), r.stdout + r.stderr)
if os.path.exists(exe2):
    r = subprocess.run([exe2], capture_output=True, text=True)
    step('rust ksn: native executable output', r.stdout.strip() == 'native ok', r.stdout + r.stderr)
r = subprocess.run([RSEXE, 'build', '--release'], cwd=d, capture_output=True, text=True, encoding='utf-8', env=envc)
step('rust ksn: second build hits the cache', 'cache hit' in r.stdout, r.stdout + r.stderr)
shutil.rmtree(os.path.join(d, 'target'), ignore_errors=True)
d = os.path.join(ROOT, 'examples', 'demo')
r = subprocess.run([RSEXE, 'test', '--both'], cwd=d, capture_output=True, text=True, encoding='utf-8', env=envc)
# clang が無ければ LLVM の比較は退避して バンドルで比べる (`stage0/tests/common/mod.rs` の `clang_available` と同じ条件)。
want_label = '(both: llvm)' if shutil.which('clang') else '(both: bundle'
step('rust ksn: test --both (interpreter and native agree)', r.returncode == 0 and want_label in r.stdout and 'disagree' not in r.stdout, r.stdout + r.stderr)
shutil.rmtree(os.path.join(d, 'target'), ignore_errors=True)

# 11. selfhost/* の全パッケージ (selfhost/probes/*・selfhost/lower/probes/* を含む) で Rust 版 `ksn check` の診断が
# 期待どおりであること。既定は 0 件。期待で診断を出すパッケージだけを下の表に書く (コード → 件数)。
# target/・broken/・tests/ は対象外 (`selfhost/driver/compare.py` の packages() と同じ)。
# 表にない診断・表の件数の違い・表にあるのに無いパッケージ (書き間違い) は失敗にする。
SELFHOST_EXPECT = {
    # 再帰する型 boxtree.Expr に Drop の明示実装が無い (効果の段 E4013 の確かめ用の probe)。
    'selfhost/probes/boxtree': {'E4013': 1},
}
DIAG_RE = re.compile(r'^\S+?:\d+:\d+: (E\d{4})\b')
t0 = time.monotonic()
sh_pkgs = []
for dp, dns, fns in os.walk(os.path.join(ROOT, 'selfhost')):
    dns[:] = sorted(x for x in dns if x not in ('target', 'broken', 'tests'))
    if 'kasane.toml' in fns:
        sh_pkgs.append(os.path.relpath(dp, ROOT).replace(os.sep, '/'))
sh_pkgs.sort()
for k in SELFHOST_EXPECT:
    if k not in sh_pkgs:
        step(f'selfhost: expected package exists: {k}', False, 'SELFHOST_EXPECT に書いたパッケージが無い')
for rel in sh_pkgs:
    r = subprocess.run([RSEXE, 'check'], cwd=os.path.join(ROOT, rel), capture_output=True, text=True,
                       encoding='utf-8', errors='replace')
    got = {}
    for ln in (r.stdout + r.stderr).splitlines():
        m = DIAG_RE.match(ln)
        if m:
            got[m.group(1)] = got.get(m.group(1), 0) + 1
    want = SELFHOST_EXPECT.get(rel, {})
    step(f'selfhost: ksn check {rel}', got == want and (r.returncode == 0) == (not want),
         f'got={got} want={want} rc={r.returncode}\n' + (r.stdout + r.stderr)[-800:])
print(f'     selfhost の ksn check: {len(sh_pkgs)} パッケージ, {time.monotonic() - t0:.1f} 秒')

# selfhost の本体のパッケージは整形済み (試しの probes/ は除く)。
for rel in sh_pkgs:
    if '/probes' in rel:
        continue
    r = subprocess.run([RSEXE, 'fmt', '--check'], cwd=os.path.join(ROOT, rel), capture_output=True, text=True,
                       encoding='utf-8', errors='replace')
    step(f'selfhost: ksn fmt --check {rel}', r.returncode == 0, (r.stdout + r.stderr)[-800:])

# apps/ の各パッケージは診断 0 件で、整形済み (回帰の基準。AGENTS.md)。
t0 = time.monotonic()
app_pkgs = sorted(d for d in os.listdir(os.path.join(ROOT, 'apps'))
                  if os.path.isfile(os.path.join(ROOT, 'apps', d, 'kasane.toml')))
for name in app_pkgs:
    cwd = os.path.join(ROOT, 'apps', name)
    for args in (['check'], ['fmt', '--check']):
        r = subprocess.run([RSEXE] + args, cwd=cwd, capture_output=True, text=True, encoding='utf-8', errors='replace')
        step(f'apps: ksn {" ".join(args)} apps/{name}', r.returncode == 0, (r.stdout + r.stderr)[-800:])
print(f'     apps の ksn check / fmt --check: {len(app_pkgs)} パッケージ, {time.monotonic() - t0:.1f} 秒')

# 12. ui/kasane/ の全パッケージ (ui_layout / ui_tree など) で診断 0 件・整形済み・テスト一致
t0 = time.monotonic()
ui_pkgs = []
for dp, dns, fns in os.walk(os.path.join(ROOT, 'ui')):
    # ビルドの成果 (target/ の中のパッケージの写し) と、取ってきた C の部品は対象外。
    dns[:] = sorted(d for d in dns if d not in ('target', 'third_party'))
    if 'kasane.toml' in fns:
        ui_pkgs.append(os.path.relpath(dp, ROOT).replace(os.sep, '/'))
ui_pkgs.sort()
for rel in ui_pkgs:
    cwd = os.path.join(ROOT, rel)
    for args in (['check'], ['fmt', '--check'], ['test', '--both']):
        r = subprocess.run([RSEXE] + args, cwd=cwd, capture_output=True, text=True,
                           encoding='utf-8', errors='replace')
        step(f'ui: ksn {" ".join(args)} {rel}', r.returncode == 0, (r.stdout + r.stderr)[-800:])
print(f'     ui の ksn check / fmt --check / test --both: {len(ui_pkgs)} パッケージ, {time.monotonic() - t0:.1f} 秒')

# 13. 再現の確かめ (段 5・F8): 同じ入力を 2 つの別の作業ツリーで作ってバイト一致。
#     pkg: examples/demo (ネイティブを作れない環境は returncode 2 で skip)。
#     ksn: ksn 自身を 2 つの作業ツリー・2 つの環境で作る (cargo build --release 2 回。約 7 GB・長いので KSN_REPRO_KSN=1 のときだけ。CI の repro ジョブが回す)。
r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'repro_check.py'), 'pkg', os.path.join(ROOT, 'examples', 'demo'), '--ksn', RSEXE],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
if r.returncode == 2:
    print('skip repro_check pkg (ネイティブのビルドが出来ない環境)')
else:
    step('tests/repro_check.py pkg (2 つの作業ツリーで同じ成果物)', r.returncode == 0, r.stdout[-1500:] + r.stderr[-500:])
if os.environ.get('KSN_REPRO_KSN') == '1':
    r = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests', 'repro_check.py'), 'ksn', '--repo', ROOT],
                       capture_output=True, text=True, encoding='utf-8', errors='replace')
    step('tests/repro_check.py ksn (2 つの作業ツリー・環境で同じ ksn)', r.returncode == 0, r.stdout[-1500:] + r.stderr[-500:])

print()
print('ALL TESTS PASSED' if not failures else f'{len(failures)} FAILED: {failures}')
sys.exit(1 if failures else 0)
