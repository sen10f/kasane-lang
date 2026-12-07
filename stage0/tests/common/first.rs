//! L8 (決定 24): `ksn update` は初めての依存に記録を作らず、人が `ksn lock --diff` を見てトークンで承認する。
//! 依存を使う試験の雛形で、その人の承認の代わりに「update が記録の無いと言った依存」のトークンだけを承認する
//! (広がりなど、ほかの門に掛かる変化は承認しない)。

use std::process::Output;

/// `ksn update` を打ち、成功して初めての依存があれば `ksn lock --diff` のトークンでそれだけを承認する。update の出力を返す。
#[allow(dead_code)]
pub fn update(run: &dyn Fn(&[&str]) -> Output) -> Output {
    let mut o = run(&["update"]);
    // L5: 手で書いた版 4 の lock (前提の `ksn`・`stdlib`・`effect_table` が無い) は、案内どおり `ksn lock --upgrade` で前提を書いてから update する。
    if o.status.code() != Some(0) && String::from_utf8_lossy(&o.stderr).contains("other premises") {
        if run(&["lock", "--upgrade"]).status.code() == Some(0) {
            o = run(&["update"]);
        }
    }
    if o.status.code() != Some(0) {
        return o;
    }
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    let names: Vec<&str> = out.lines().filter_map(|l| l.strip_prefix("ksn update: ")?.split_once(" has no record yet").map(|(n, _)| n)).collect();
    if names.is_empty() {
        return o;
    }
    let d = run(&["lock", "--diff"]);
    let d = String::from_utf8_lossy(&d.stdout).to_string();
    let toks: Vec<String> = names
        .iter()
        .map(|n| {
            let at = format!("ksn lock --accept {}@", n);
            let i = d.find(&at).unwrap_or_else(|| panic!("no token for {}:\n{}", n, d)) + at.len();
            format!("{}@{}", n, &d[i..i + 8])
        })
        .collect();
    let mut args = vec!["lock", "--accept"];
    args.extend(toks.iter().map(String::as_str));
    let a = run(&args);
    assert_eq!(a.status.code(), Some(0), "accept the first dependencies: {}{}", String::from_utf8_lossy(&a.stdout), String::from_utf8_lossy(&a.stderr));
    o
}
