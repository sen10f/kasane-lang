//! 段 5 の `[trusted]` の依存の帰属の照合 (信頼の変換 2.2 の 2): 信頼のビルドが依存だけを下ろした KIR から信頼の表を作って全体に付け、
//! 検算器が総称でない関数を hash の一覧と照らし、証明書の G2 の欄と前提に載せる。二つのパッケージを一時の場所に作って確かめる。

#[path = "common/first.rs"]
mod first;
#[path = "common/lock_token.rs"]
mod lock_token;
#[path = "common/scratch.rs"]
mod scratch;

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

struct Work {
    dir: PathBuf,
}
impl Work {
    fn new(name: &str) -> Work {
        let dir = std::env::temp_dir().join(format!("ksn_trustattr_{}_{}", std::process::id(), name));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Work { dir }
    }
    fn put(&self, rel: &str, text: &str) {
        let p = self.dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    fn ksn(&self, args: &[&str], rel: &str) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_ksn"));
        c.args(args).current_dir(self.dir.join(rel)).env("KSN_CACHE_DIR", self.dir.join("cache"));
        for n in ["KSN_CLANG", "KSN_CLANG_ARGS", "KSN_CODEGEN", "KSN_LINKER", "KSN_SYSROOT", "KSN_WASM_LD", "KSN_THREAD_MAIN"] {
            c.env_remove(n);
        }
        c.output().expect("spawn ksn")
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        scratch::remove(&self.dir);
    }
}

fn all(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

const ROOT_TOML: &str = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"a.main\"\n\n[dependencies]\ndep = { path = \"../dep\" }\n";
const ROOT_LOCK: &str = "version = 4\n\n[[package]]\nname = \"dep\"\nsource = \"path+../dep\"\ndeps = []\n";
const DEP_TOML: &str = "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nedition = 1\n\n[unsafe]\nmodules = [\"dep.raw\"]\n\n[dependencies]\n";
const DEP_RAW: &str = "extern dep.raw.getpid() -> i32 uses [] panics never link \"c:getpid\"\n\n\
fn dep.raw.pid() -> i32 uses [] panics never pub\n    unsafe \"pid\" \"call libc\" {\n        dep.raw.getpid()\n    }\nend dep.raw.pid\n";
const DEP_SRC: &str = "fn dep.one() -> u32 uses [] panics never pub\n    1u32\nend dep.one\n\n\
fn dep.twice(x: u32) -> u32 uses [] panics never pub\n    (core.num.Wrapping.new(dep.one()) + core.num.Wrapping.new(x)).get()\nend dep.twice\n";
const MAIN: &str = "fn a.main() -> () uses [] panics never\n    core.mem.drop(dep.raw.pid())\n    core.mem.drop(dep.twice(1u32))\nend a.main\n";

/// 依存の unsafe の面を根の `[trusted]` で承認した 2 パッケージ。`ksn check` が示す承認の行をそのまま書く (人が承認する操作の代わり)。
fn setup(name: &str) -> Work {
    let w = Work::new(name);
    w.put("a/kasane.toml", ROOT_TOML);
    w.put("a/kasane.lock", ROOT_LOCK);
    w.put("a/src/a.ksn", MAIN);
    w.put("dep/kasane.toml", DEP_TOML);
    w.put("dep/kasane.lock", "version = 1\n");
    w.put("dep/src/dep.ksn", DEP_SRC);
    w.put("dep/src/dep/raw.ksn", DEP_RAW);
    let _ = first::update(&|a: &[&str]| w.ksn(a, "a"));
    let toml = w.dir.join("a/kasane.toml");
    let keep = fs::read_to_string(&toml).unwrap();
    let d = w.ksn(&["lock", "--diff"], "a");
    let ts = lock_token::tokens(&String::from_utf8_lossy(&d.stdout));
    if !ts.is_empty() {
        let mut args = vec!["lock", "--accept"];
        args.extend(ts.iter().map(String::as_str));
        let _ = w.ksn(&args, "a");
        fs::write(&toml, keep).unwrap();
    }
    let out = all(&w.ksn(&["check"], "a"));
    let at = out.find("`dep = {").unwrap_or_else(|| panic!("no line:\n{}", out)) + "`dep = ".len();
    let end = at + out[at..].find("}`").unwrap() + 1;
    w.put("a/kasane.toml", &ROOT_TOML.replacen("\n[dependencies]", &format!("\n[trusted]\ndep = {}\n\n[dependencies]", &out[at..end]), 1));
    let o = w.ksn(&["check"], "a");
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    w
}

fn cert(w: &Work) -> toml::Value {
    let o = w.ksn(&["build", "--release"], "a");
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    let t = fs::read_to_string(w.dir.join("a/kasane.cert")).expect("信頼のビルドは kasane.cert を作る");
    toml::from_str(&t).unwrap_or_else(|e| panic!("{e}\n{t}"))
}

fn prop<'a>(v: &'a toml::Value, id: &str) -> &'a toml::Value {
    v["property"].as_array().unwrap().iter().find(|p| p["id"].as_str() == Some(id)).unwrap()
}

/// `[trusted]` の依存の総称でない関数は、依存だけを下ろした KIR の hash の一覧と全部一致し (格下げ 0)、G2・G6 が段 5 の列になる。
#[test]
fn trusted_dependency_functions_are_matched_against_the_table() {
    let w = setup("matched");
    let v = cert(&w);
    let fact = prop(&v, "G2")["facts"].as_array().unwrap().iter().filter_map(|f| f.as_str()).find(|f| f.starts_with("user の関数の帰属")).unwrap().to_string();
    assert!(fact.contains("信頼の表 1 行") && fact.contains("格下げ 0"), "{}", fact);
    assert!(!fact.contains("一致 0"), "依存の関数が 1 本は一覧と一致する: {}", fact);
    let kinds: Vec<(&str, &str)> = v["assumption"].as_array().unwrap().iter().map(|a| (a["kind"].as_str().unwrap(), a["name"].as_str().unwrap())).collect();
    assert!(kinds.contains(&("user_generic_instance_origin", "0 本")), "{:?}", kinds);
    assert!(!kinds.contains(&("exemption", "user のパッケージの帰属")), "{:?}", kinds);
    let g = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../spec/guarantees.toml")).unwrap();
    let g: toml::Value = toml::from_str(&g).unwrap();
    let want = g["guarantee"].as_array().unwrap().iter().find(|x| x["id"].as_str() == Some("G2")).unwrap()["strength"]["stage5"].clone();
    assert_eq!(prop(&v, "G2")["strength"], want, "帰属が照合済みの G2 は段 5 の列");
}
