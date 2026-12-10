//! `HashMap` / `BtreeMap` の Kasane 版 (`spec/stdlib/alloc/collections.ksn`、修正プラン 3-4 段 2) のネイティブ生成。
//! 型ごとの下ろし (`kir_lower_map.rs`) をやめて、利用者の集成体と同じ経路で下ろす。確かめるのは次の形:
//! 値が構造体・`String` のマップを、構造体のフィールド越しに `self.map.insert` / `get` / `get_mut` で使う (記号表の必須形)、
//! `for (k, v) in m.iter()` の挿入順、`get_mut` で書いた値が残ること。木走査 (`ksn run --engine=tree`) と
//! `ksn build --release` (退避なし) の出力が一致することを見る。

#[path = "common/scratch.rs"]
mod scratch;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn exe() -> &'static str {
    env!("CARGO_BIN_EXE_ksn")
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).replace("\r\n", "\n")
}

struct Tmp(PathBuf);
impl Tmp {
    fn new(name: &str, src: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("ksn_mapk2_{}_{}", std::process::id(), name));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("src")).unwrap();
        let toml = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"t.main\"\n\n[dependencies]\n";
        fs::write(d.join("kasane.toml"), toml).unwrap();
        fs::write(d.join("kasane.lock"), "version = 1\n").unwrap();
        fs::write(d.join("src").join("t.ksn"), src).unwrap();
        // 書き方は 1 通り (E0020): 試験の入力は `ksn fmt` の出力にそろえる。
        let _ = std::process::Command::new(env!("CARGO_BIN_EXE_ksn")).arg("fmt").current_dir(&d).output();
        // 効果の宣言は本体の効果と完全に一致させる (D5・D13): 固定の見出し (`main_wrap`) などを直す。
        let _ = std::process::Command::new(env!("CARGO_BIN_EXE_ksn")).arg("fix").env("KSN_FIX_ONLY", "E4020,E4025,E2055,E2057,E2058,E2059,E2060,E2061,E2062,E2063,E2064,E2065,E2066,E2067,E2068,E2069,E2070,E2071,E2072,E2073,E2076,E2078").current_dir(&d).output();
        Tmp(d)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        scratch::remove(&self.0);
    }
}

fn run(args: &[&str], cwd: &Path) -> Output {
    Command::new(exe()).args(args).current_dir(cwd).output().expect("spawn ksn")
}

/// 木走査の出力と、ネイティブ (退避なし) の出力が同じことを確かめて、その出力を返す。
fn same(name: &str, src: &str) -> String {
    let t = Tmp::new(name, src);
    let chk = run(&["check"], &t.0);
    assert!(chk.status.success() && text(&chk.stdout).trim().is_empty(), "check: {}{}", text(&chk.stdout), text(&chk.stderr));
    let tree = run(&["run", "--engine=tree"], &t.0);
    assert_eq!(tree.status.code(), Some(0), "tree: {}{}", text(&tree.stdout), text(&tree.stderr));
    let cache = scratch::Scratch::at(format!("ksn_mapk2_cache_{}_{}", std::process::id(), name));
    let b = Command::new(exe()).args(["build", "--release"]).current_dir(&t.0).env("KSN_CACHE_DIR", &cache).output().unwrap();
    let _ = fs::remove_dir_all(&cache);
    assert!(b.status.success(), "ネイティブにならない (退避なし): {}{}", text(&b.stdout), text(&b.stderr));
    let p = t.0.join("target/release").join("t");
    let o = Command::new(&p).output().unwrap();
    assert_eq!(o.status.code(), tree.status.code(), "終了コード: {}", text(&o.stderr));
    assert_eq!(text(&o.stdout), text(&tree.stdout), "ネイティブの出力が木走査と違う");
    text(&tree.stdout)
}

#[test]
fn struct_field_hashmap_of_structs_with_string_keys_runs_natively() {
    let out = same(
        "field_map",
        r#"type t.Item pub
    count: u32
    name: std.string.String
end t.Item

type t.Store pub
    map: std.collections.HashMap<std.string.String, t.Item>
    hits: u32
end t.Store

fn t.Store.bump(self: &mut t.Store, key: &str) -> Result<(), alloc.alloc.AllocError> uses [alloc] panics never pub
    let k = std.string.String.from_str(key)?
    match self.map.get_mut_str(k.as_str()) {
        Some(item) => {
            item.count = (core.num.Wrapping.new(item.count) + core.num.Wrapping.new(1u32)).get()
        }
        None => {
            let name = std.string.String.from_str(key)?
            match self.map.insert(k, t.Item {
                count: 1u32
                name: name
            }) {
                Ok(_old) => {
                }
                Err(error) => return Err(error)
            }
        }
    }
    self.hits = (core.num.Wrapping.new(self.hits) + core.num.Wrapping.new(1u32)).get()
    Ok(())
end t.Store.bump

fn t.Store.count(self: &t.Store, key: &str) -> u32 uses [alloc] panics never pub
    match std.string.String.from_str(key) {
        Ok(kk) => match self.map.get_str(kk.as_str()) {
            Some(item) => item.count
            None => 0u32
        }
        Err(_) => 0u32
    }
end t.Store.count

fn t.Store.new() -> t.Store uses [] panics never pub
    let m = std.collections.HashMap.new()
    t.Store {
        map: m
        hits: 0u32
    }
end t.Store.new

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut s = t.Store.new()
    let words = ["a", "b", "a", "c", "a"]
    let mut i = 0usize
    while i < 5usize {
        match s.bump(words[i]) {
            Ok(_d) => {
            }
            Err(_) => core.panic.panic("alloc")
        }
        i = i + 1usize
    }
    core.check.eq(s.count("a"), 3u32)
    core.check.eq(s.count("b"), 1u32)
    core.check.eq(s.count("z"), 0u32)
    core.check.eq(s.hits, 5u32)
    core.mem.drop(std.io.print_line("field map ok"))
    Ok(())
end t.main
"#,
    );
    assert_eq!(out, "field map ok\n");
}

#[test]
fn get_mut_writes_back_and_iteration_keeps_insertion_order() {
    let out = same(
        "order",
        r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut m = std.collections.HashMap.new()
    let mut k = 0u32
    while k < 12u32 {
        match m.insert((core.num.Wrapping.new(k) * core.num.Wrapping.new(5u32)).get() % 13u32, k) {
            Ok(_o) => {
            }
            Err(_) => core.panic.panic("alloc")
        }
        k = (core.num.Wrapping.new(k) + core.num.Wrapping.new(1u32)).get()
    }
    k = 0u32
    while k < 12u32 {
        core.mem.drop(m.remove(&k))
        k = (core.num.Wrapping.new(k) + core.num.Wrapping.new(2u32)).get()
    }
    match m.get_mut(&1u32) {
        Some(v) => {
            *v = 100u32
        }
        None => core.check.eq(true, false)
    }
    core.check.eq(m.len(), 7usize)
    core.check.eq(m.get(&1u32), Some(&100u32))
    let want = [5u32, 7u32, 12u32, 9u32, 1u32, 11u32, 3u32]
    let vals = [1u32, 4u32, 5u32, 7u32, 100u32, 10u32, 11u32]
    let mut idx = core.num.Wrapping.new(0usize)
    for (key, val) in m.iter() {
        core.check.eq(*key, want[idx.get()])
        core.check.eq(*val, vals[idx.get()])
        idx = idx + core.num.Wrapping.new(1usize)
    }
    core.check.eq(idx.get(), 7usize)
    core.mem.drop(std.io.print_line("order ok"))
    Ok(())
end t.main
"#,
    );
    assert_eq!(out, "order ok\n");
}

#[test]
fn btreemap_of_integers_insert_get_remove_runs_natively() {
    let out = same(
        "btree",
        r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut b = std.collections.BtreeMap.new()
    let mut k = core.num.Wrapping.new(0u32)
    while k.get() < 20u32 {
        match b.insert((k * core.num.Wrapping.new(7u32)).get() % 23u32, k.get()) {
            Ok(_o) => {
            }
            Err(_) => core.panic.panic("alloc")
        }
        k = k + core.num.Wrapping.new(1u32)
    }
    core.check.eq(b.len(), 20usize)
    core.check.eq(b.get(&0u32), Some(&0u32))
    core.check.eq(b.contains_key(&23u32), false)
    core.check.eq(b.remove(&0u32), Some(0u32))
    core.check.eq(b.len(), 19usize)
    core.mem.drop(std.io.print_line("btree ok"))
    Ok(())
end t.main
"#,
    );
    assert_eq!(out, "btree ok\n");
}
