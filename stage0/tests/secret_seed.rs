//! F9 (段 4): `std.secret.Secret<T>` (Debug・Display を持たない包み) と、種を受ける `HashMap.with_seed` (信頼の変換 2.4、G6)。
//! `Secret` を整形の口へ渡すと型検査 (E2030) で拒まれ、`expose` が貸す `&T` でだけ読める。種つきの HashMap は、
//! 種が違っても挿入順の反復と検索の結果が同じ (種はハッシュの値だけを変える。反復順は挿入順で、種に依らない)。

mod common;
use common::*;

fn check_codes(name: &str, src: &str) -> (Option<i32>, Vec<String>) {
    let t = Tmp::new(name, src);
    let o = run(&["check", "--json"], &t.0);
    (o.status.code(), codes(&text(&o.stdout)))
}

#[test]
fn secret_is_rejected_by_debug() {
    let (code, got) = check_codes(
        "sec_debug",
        r#"fn t.main() -> Result<(), alloc.alloc.AllocError> uses [alloc] panics never
    let s = std.secret.Secret.new(7u32)
    let mut out = alloc.string.String.new(std.alloc.SYSTEM)
    alloc.fmt.debug(&mut out, &s)?
    Ok(())
end t.main
"#,
    );
    assert_eq!(code, Some(1));
    assert!(got.iter().any(|c| c == "E2030"), "want E2030, got {:?}", got);
}

#[test]
fn secret_is_rejected_by_display() {
    let (code, got) = check_codes(
        "sec_display",
        r#"fn t.main() -> Result<(), alloc.alloc.AllocError> uses [alloc] panics never
    let s = std.secret.Secret.new(7u32)
    let mut out = alloc.string.String.new(std.alloc.SYSTEM)
    out.push_display(&s)?
    Ok(())
end t.main
"#,
    );
    assert_eq!(code, Some(1));
    assert!(got.iter().any(|c| c == "E2030"), "want E2030, got {:?}", got);
}

#[test]
fn secret_field_is_private() {
    let (code, got) = check_codes(
        "sec_field",
        r#"fn t.main() -> u32 uses [] panics never
    let s = std.secret.Secret.new(7u32)
    s.value
end t.main
"#,
    );
    assert_eq!(code, Some(1));
    assert!(got.iter().any(|c| c == "E1122"), "want E1122, got {:?}", got);
}

#[test]
fn secret_expose_matches_native() {
    let out = agree_with_interpreter(
        "sec_expose",
        r#"fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    let s = std.secret.Secret.new(41u32)
    let n = *s.expose()
    core.check.eq((core.num.Wrapping.new(n) + core.num.Wrapping.new(1u32)).get(), 42u32)
    core.mem.drop(std.io.print_line("ok"))
    Ok(())
end t.main
"#,
    );
    assert_eq!(out.trim(), "ok");
}

#[test]
fn hashmap_with_seed_behaves_like_default() {
    let out = agree_with_interpreter(
        "seed_map",
        r#"fn t.fill(seed: u64) -> u64 uses [alloc] panics may
    let mut m = alloc.collections.HashMap.with_seed(std.alloc.SYSTEM, seed)
    let mut i = core.num.Wrapping.new(0u32)
    while i.get() < 200u32 {
        core.mem.drop(m.insert(i.get(), (i * core.num.Wrapping.new(3u32)).get()))
        i = i + core.num.Wrapping.new(1u32)
    }
    core.mem.drop(m.remove(&7u32))
    core.check.eq(m.len(), 199usize)
    core.check.eq(m.get(&8u32), Some(&24u32))
    core.check.eq(m.get(&7u32), None)
    let mut acc = 0u64
    for (k, v) in m.iter() {
        let v14 = core.num.Wrapping.new(acc)
        let v14a = v14 * core.num.Wrapping.new(31u64)
        let v14b = v14a + core.num.Wrapping.new(u64.from_u32(*k))
        acc = (v14b + core.num.Wrapping.new(u64.from_u32(*v))).get()
    }
    acc
end t.fill

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let a = t.fill(0u64)
    core.check.eq(t.fill(1u64), a)
    core.check.eq(t.fill(16_045_690_984_503_111_693u64), a)
    core.mem.drop(std.io.print_line("ok"))
    Ok(())
end t.main
"#,
    );
    assert_eq!(out.trim(), "ok");
}
