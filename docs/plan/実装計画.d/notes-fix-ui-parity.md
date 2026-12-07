# fix-ui-parity (CHANGELOG へ移す材料)

ui_parity が dev の fast で落ちていた原因は、L10 (.ksnl→.ksn の改名) と w/scope-fix (spec/stdlib/std/display.ksn) で標準ライブラリと ui の path 依存 (ui_layout・ui_tree・ui_event) の hash が変わったのに、stage0/tests/data/ui_parity/drv_{layout,tree,event}/kasane.lock が書き直されていなかったこと (E9048 のあと E9022)。処理系の不具合ではない。各 drv で ksn lock --upgrade と ksn update を実行して lock を書き直した。ui/ の基準画像・処理系・門は変えていない。accept は不要だった。
