//! G12 の (d) (設計_信頼の変換.md 2.12): 隠しの計測 `KSN_DEPTH_STATS=1` が根ごとに出す深さの上界 D(r) と上界の無い理由。
//! 再帰の無いプログラムでは、入口の `depth` を D(r) にしても VM とネイティブで 102 にならない (実測の最大の深さ ≤ D(r))。
//! VM では D(r) - 1 で 102 になる (数え方が実行時の `ksn.depth` と同じで、上界がきつい)。
//! 再帰・関数値の間接呼び出しを通る根は上界なしと理由つきで出る。試験と spawn の本体も根になる。

mod common;
use common::*;

/// `ksn check` の `DEPTH` の行: 根 → (種類, 値)。
fn stats(t: &Tmp) -> Vec<(String, String, String)> {
    let o = run_with_env(&["check"], &t.0, &[("KSN_DEPTH_STATS", "1"), ("KSN_CHECK_CACHE", "0")]);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    text(&o.stderr)
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f.len() == 5 && f[0] == "DEPTH").then(|| (f[2].to_string(), f[3].to_string(), f[4].to_string()))
        })
        .collect()
}

fn get<'a>(s: &'a [(String, String, String)], root: &str) -> (&'a str, &'a str) {
    let r = s.iter().find(|r| r.0 == root).unwrap_or_else(|| panic!("{} の DEPTH の行が無い: {:?}", root, s));
    (r.1.as_str(), r.2.as_str())
}

fn chain(depth: &str) -> String {
    format!(
        "fn t.a(x: u64) -> u64 uses [] panics never\n    (core.num.Wrapping.new(t.b(x)) + core.num.Wrapping.new(t.c(x))).get()\nend t.a\n\nfn t.b(x: u64) -> u64 uses [] panics never\n    (core.num.Wrapping.new(t.c(x)) * core.num.Wrapping.new(2u64)).get()\nend t.b\n\nfn t.c(x: u64) -> u64 uses [] panics never\n    (core.num.Wrapping.new(x) + core.num.Wrapping.new(1u64)).get()\nend t.c\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never {}\n    let r = t.a(1u64)\n    core.mem.drop(r)\n    Ok(())\nend t.main\n\ntest t.a.test_one\n    core.check.eq(t.a(1u64), 6u64)\nend t.a.test_one\n",
        depth
    )
}

#[test]
fn an_acyclic_entry_does_not_overflow_at_its_bound() {
    let t = Tmp::new("kvd_chain", &chain(""));
    let s = stats(&t);
    let (kind, v) = get(&s, "t.main");
    assert_eq!(kind, "entry");
    let d: u64 = v.parse().unwrap_or_else(|_| panic!("t.main に上界があるはず: {}", v));
    assert!(d >= 4, "t.main → t.a → t.b → t.c の 4 段以上のはず: {}", d);
    assert_eq!(get(&s, "t.a.test_one").0, "test");
    assert!(get(&s, "t.a.test_one").1.parse::<u64>().is_ok(), "{:?}", s);

    let ok = Tmp::new("kvd_chain_ok", &chain(&format!(" depth {}", d)));
    let r = run(&["run", "--engine=vm"], &ok.0);
    assert_eq!(r.status.code(), Some(0), "vm (depth {}): {}", d, text(&r.stderr));
    let over = Tmp::new("kvd_chain_over", &chain(&format!(" depth {}", d - 1)));
    let r = run(&["run", "--engine=vm"], &over.0);
    assert_eq!((r.status.code(), text(&r.stderr)), (Some(102), "stack overflow\n".to_string()), "vm (depth {})", d - 1);
    if clang_available() && !cfg!(windows) {
        for release in [false, true] {
            let (_t, p, log) = build_native_strict(&format!("kvd_chain_native_{}", release), &chain(&format!(" depth {}", d)), release);
            let p = p.unwrap_or_else(|| panic!("ネイティブにならなかった (release={}): {}", release, log));
            let r = std::process::Command::new(&p).output().unwrap();
            assert_eq!(r.status.code(), Some(0), "native (release={}, depth {}): {}", release, d, text(&r.stderr));
        }
    }
}

#[test]
fn recursion_and_indirect_calls_have_no_bound() {
    let rec = "fn t.down(n: u64) -> u64 uses [] panics never stack 4096\n    if n == 0u64 {\n        return 0u64\n    }\n    let w20 = (core.num.Wrapping.new(n) - core.num.Wrapping.new(1u64)).get()\n    (core.num.Wrapping.new(t.down(w20)) + core.num.Wrapping.new(1u64)).get()\nend t.down\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.down(3u64))\n    Ok(())\nend t.main\n";
    let s = stats(&Tmp::new("kvd_rec", rec));
    let v = get(&s, "t.main").1;
    assert!(v.starts_with("unbounded:") && v.contains("recursion:t.down"), "{}", v);

    let ind = "type t.Op pub\n    f: fn(i32) -> i32 uses [] panics never\nend t.Op\n\nfn t.add(x: i32) -> i32 uses [] panics never\n    (core.num.Wrapping.new(x) + core.num.Wrapping.new(7i32)).get()\nend t.add\n\nfn t.apply(o: t.Op, x: i32) -> i32 uses [] panics never\n    let f = o.f\n    f(x)\nend t.apply\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    let o = t.Op {\n        f: t.add\n    }\n    core.mem.drop(t.apply(o, 3i32))\n    Ok(())\nend t.main\n";
    let s = stats(&Tmp::new("kvd_ind", ind));
    let v = get(&s, "t.main").1;
    assert!(v.starts_with("unbounded:") && v.contains("indirect:"), "{}", v);
}

#[test]
fn spawned_bodies_are_roots() {
    let src = "fn t.main() -> Result<(), std.io.Error> uses [alloc, thread] panics may\n    let spawned = std.thread.spawn(\n        std.alloc.SYSTEM,\n        fn() -> u64 capture [] {\n            3u64\n        },\n    )\n    let h = match spawned {\n        Ok(handle) => handle\n        Err(_e) => core.panic.panic(\"spawn failed\")\n    }\n    core.mem.drop(h.join())\n    Ok(())\nend t.main\n";
    let s = stats(&Tmp::new("kvd_spawn", src));
    let sp: Vec<_> = s.iter().filter(|r| r.1 == "spawn").collect();
    assert!(!sp.is_empty() && sp.iter().all(|r| r.0.starts_with("ksn.thr.site.")), "{:?}", s);
    assert_eq!(get(&s, "t.main").0, "entry");
}
