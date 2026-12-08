//! G10 の証明書とバイナリの結び。信頼のビルドのバイナリに証明書の hash を埋め、横に出どころの記録 (in-toto) を置き、
//! `ksn verify-bin` が両方を照らす。証明書・バイナリの 1 字の改変で落ち、信頼しない組は記録を出さず、2 回のビルドでバイト一致する。

mod common;
use common::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SRC: &str = "fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may\n    std.io.print_line(\"hi\")?\n    Ok(())\nend t.main\n";

fn build(dir: &Path, cache: &Path, extra: &[&str]) -> std::process::Output {
    let mut c = Command::new(exe());
    c.arg("build").args(extra).current_dir(dir).env("KSN_CACHE_DIR", cache);
    for n in ["KSN_CLANG", "KSN_CLANG_ARGS", "KSN_CODEGEN", "KSN_LINKER", "KSN_SYSROOT", "KSN_WASM_LD", "KSN_THREAD_MAIN"] {
        c.env_remove(n);
    }
    c.output().expect("spawn ksn")
}

/// ビルドして (標準出力の `native executable:` の行から) バイナリの絶対パスを返す。
fn release(dir: &Path, cache: &str, extra: &[&str]) -> PathBuf {
    let mut a = vec!["--release"];
    a.extend_from_slice(extra);
    let o = build(dir, &dir.join(cache), &a);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let out = text(&o.stdout);
    let p = out.lines().find_map(|l| l.strip_prefix("native executable: ")).unwrap_or_else(|| panic!("{}", out));
    dir.join(p.trim())
}

fn att(bin: &Path) -> PathBuf {
    let mut s = bin.as_os_str().to_os_string();
    s.push(".intoto.json");
    s.into()
}

fn verify(dir: &Path, bin: &Path, extra: &[&str]) -> std::process::Output {
    Command::new(exe()).arg("verify-bin").arg(bin).args(extra).current_dir(dir).output().expect("spawn ksn")
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

#[test]
fn embedded_note_and_attestation_verify() {
    let t = Tmp::new("vb_ok", SRC);
    let bin = release(&t.0, "cache", &[]);
    let b = fs::read(&bin).unwrap();
    // ELF: 節の名前と、証明書の hash を持つ本文 (証明書の本文は無い)。
    if b.starts_with(b"\x7fELF") {
        assert!(find(&b, b".note.kasane").is_some(), "節 .note.kasane");
    }
    let cert = fs::read_to_string(t.0.join("kasane.cert")).unwrap();
    let hash = {
        use sha2::{Digest, Sha256};
        format!("sha256:{}", Sha256::digest(cert.as_bytes()).iter().map(|x| format!("{:02x}", x)).collect::<String>())
    };
    assert!(find(&b, format!("cert={}\n", hash).as_bytes()).is_some(), "埋めた hash");
    assert!(find(&b, b"[[property]]").is_none(), "証明書の本文は埋めない");
    // 出どころの記録: in-toto Statement + SLSA provenance、バイナリの SHA-256 を持つ。
    let a: serde_json::Value = serde_json::from_str(&fs::read_to_string(att(&bin)).unwrap()).unwrap();
    assert_eq!(a["_type"], "https://in-toto.io/Statement/v1");
    assert_eq!(a["predicateType"], "https://slsa.dev/provenance/v1");
    assert_eq!(a["subject"][0]["digest"]["sha256"].as_str().map(str::len), Some(64));
    let o = verify(&t.0, &bin, &[]);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    // 既定の証明書はバイナリの位置からさかのぼったパッケージの根のもの: パッケージの外で実行しても通る。
    let o = verify(&std::env::temp_dir(), &bin, &[]);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    // パッケージの外に置いたバイナリは --cert が要る。
    let out = std::env::temp_dir().join(format!("vb_outside_{}", std::process::id()));
    fs::copy(&bin, &out).unwrap();
    let o = verify(&t.0, &out, &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stderr).contains("--cert"), "{}", text(&o.stderr));
    let _ = fs::remove_file(&out);
    // --rebuild は未実装と出して失敗する。
    let o = verify(&t.0, &bin, &["--rebuild"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stderr).contains("not implemented"), "{}", text(&o.stderr));
}

#[test]
fn tampering_is_rejected() {
    let t = Tmp::new("vb_tamper", SRC);
    let bin = release(&t.0, "cache", &[]);
    let cert = fs::read_to_string(t.0.join("kasane.cert")).unwrap();
    // 証明書を 1 字変える。
    fs::write(t.0.join("kasane.cert"), cert.replacen("trusted = true", "trusted = trUe", 1)).unwrap();
    let o = verify(&t.0, &bin, &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stderr).contains("E9069") && text(&o.stderr).contains("certificate hash"), "{}", text(&o.stderr));
    // 別の規則の集合の証明書は、hash の照合より先に E9068 で止まる。
    fs::write(t.0.join("kasane.cert"), cert.replacen("ruleset = \"edition=1;", "ruleset = \"edition=0;", 1)).unwrap();
    let o = verify(&t.0, &bin, &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stderr).contains("E9068") && !text(&o.stderr).contains("E9069"), "{}", text(&o.stderr));
    fs::write(t.0.join("kasane.cert"), &cert).unwrap();
    assert_eq!(verify(&t.0, &bin, &[]).status.code(), Some(0));
    // バイナリを 1 バイト変える (最後の 1 バイト)。
    let mut b = fs::read(&bin).unwrap();
    *b.last_mut().unwrap() ^= 1;
    fs::write(&bin, &b).unwrap();
    let o = verify(&t.0, &bin, &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stderr).contains("E9069") && text(&o.stderr).contains("SHA-256"), "{}", text(&o.stderr));
    // 記録が無い。
    fs::remove_file(att(&bin)).unwrap();
    assert_eq!(verify(&t.0, &bin, &[]).status.code(), Some(1));
}

#[test]
fn two_builds_are_byte_identical() {
    let t = Tmp::new("vb_repro", SRC);
    let bin = release(&t.0, "cache", &[]);
    let (b1, a1) = (fs::read(&bin).unwrap(), fs::read(att(&bin)).unwrap());
    // cache hit。
    release(&t.0, "cache", &[]);
    assert_eq!((fs::read(&bin).unwrap(), fs::read(att(&bin)).unwrap()), (b1.clone(), a1.clone()), "cache hit");
    // 別のキャッシュで作り直し。
    release(&t.0, "cache2", &[]);
    assert_eq!((fs::read(&bin).unwrap(), fs::read(att(&bin)).unwrap()), (b1, a1), "別のキャッシュ");
}

#[test]
fn untrusted_build_has_no_attestation() {
    let t = Tmp::new("vb_untrusted", SRC);
    let bin = release(&t.0, "cache", &[]);
    assert!(att(&bin).is_file());
    let bin = release(&t.0, "cache", &["--untrusted-toolchain"]);
    assert!(!att(&bin).exists(), "信頼しない組は記録を出さず、古いものを消す");
    assert!(fs::read(&bin).unwrap().windows(7).all(|w| w != b"KSNPROV"), "埋め込みも無い");
    let o = build(&t.0, &t.0.join("cache"), &[]);
    assert_eq!(o.status.code(), Some(0));
    assert!(!att(&bin).exists());
}
