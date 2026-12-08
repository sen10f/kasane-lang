//! 証明書とバイナリの結び (G10、設計_信頼の変換.md 2.9 の SOUND-7)。証明書はバイナリの hash を持たない (循環を避ける)。
//! バイナリには証明書の hash・ksn の識別子・sysroot の識別子だけを埋め (ELF は `.note.kasane`、PE は `.ksnprov`、Mach-O は
//! `__DATA,__ksn_prov`。証明書の本文は埋めない)、出どころの記録 (in-toto Statement v1 + SLSA provenance v1 の述語) をバイナリの
//! 横 `<バイナリ>.intoto.json` に、バイナリができた後で書く。署名はしない (ksn は鍵を持たない。署名は配布の側)。
//! 時刻・絶対パス・環境を入れないので、同じ入力の 2 回のビルドでバイト一致する。`ksn verify-bin` が両方を照らす。

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const STMT: &str = "https://in-toto.io/Statement/v1";
const PRED: &str = "https://slsa.dev/provenance/v1";
const BUILD_TYPE: &str = "kasane:ksn-build/v1";

/// 埋め込みの先頭の印。ksn 自身にこの文字が一続きで残らないよう、2 つに分けて作る。
fn magic() -> String {
    format!("{}{}", "KSNPR", "OV1\n")
}

fn hex_of(b: &[u8]) -> String {
    crate::parser::hex(&Sha256::digest(b))
}

pub fn cert_hash(cert: &str) -> String {
    format!("sha256:{}", hex_of(cert.as_bytes()))
}

fn ident(cert: &str, k: &str) -> String {
    toml::from_str::<toml::Value>(cert).ok().and_then(|v| v["ident"][k].as_str().map(str::to_string)).unwrap_or_default()
}

/// バイナリに埋める本文 (証明書の hash・ksn・sysroot の識別子。証明書の本文は含めない)。
fn payload(cert: &str) -> String {
    format!("{}cert={}\nksn={} {}\nsysroot={}\nend\n", magic(), cert_hash(cert), ident(cert, "ksn"), ident(cert, "build_id"), ident(cert, "sysroot"))
}

/// 埋め込みの LLVM IR (末尾に足す)。wasm は信頼のビルドの対象外なので呼ばれない。
pub fn embed_ir(cert: &str, windows: bool, macos: bool) -> String {
    let p = payload(cert);
    let esc = |b: &[u8]| b.iter().map(|b| format!("\\{:02X}", b)).collect::<String>();
    let used = "@llvm.used = appending global [1 x ptr] [ptr @ksn_provenance], section \"llvm.metadata\"";
    if windows || macos {
        let sec = if windows { ".ksnprov" } else { "__DATA,__ksn_prov" };
        return format!("\n@ksn_provenance = dso_local constant [{} x i8] c\"{}\", section \"{}\", align 1\n{}\n", p.len(), esc(p.as_bytes()), sec, used);
    }
    // ELF の note: namesz, descsz, type, 名前 "KASANE\0" (8 に詰める)、本文 (4 に詰める)。
    let mut desc = p.into_bytes();
    let n = desc.len();
    desc.resize(n.div_ceil(4) * 4, 0);
    format!(
        "\n@ksn_provenance = dso_local constant <{{ i32, i32, i32, [8 x i8], [{len} x i8] }}> <{{ i32 7, i32 {n}, i32 1, [8 x i8] c\"KASANE\\00\\00\", [{len} x i8] c\"{body}\" }}>, section \".note.kasane\", align 4\n{used}\n",
        len = desc.len(),
        body = esc(&desc)
    )
}

pub fn attestation_path(exe: &Path) -> PathBuf {
    let mut s = exe.as_os_str().to_os_string();
    s.push(".intoto.json");
    PathBuf::from(s)
}

/// 出どころの記録の文面。`bin` はできあがったバイナリ。
pub fn attestation(cert: &str, bin: &[u8], file: &str) -> String {
    let doc = json!({
        "_type": STMT,
        "subject": [{ "name": file, "digest": { "sha256": hex_of(bin) } }],
        "predicateType": PRED,
        "predicate": {
            "buildDefinition": {
                "buildType": BUILD_TYPE,
                "externalParameters": { "target": ident(cert, "target"), "profile": "release", "trusted": true },
                "internalParameters": { "ksn": ident(cert, "ksn"), "build_id": ident(cert, "build_id"), "sysroot": ident(cert, "sysroot") },
                "resolvedDependencies": [{ "name": "kasane.cert", "digest": { "sha256": hex_of(cert.as_bytes()) } }],
            },
            "runDetails": { "builder": { "id": format!("ksn:{}", ident(cert, "ksn")) }, "metadata": { "unsigned": true } },
        },
    });
    serde_json::to_string_pretty(&doc).unwrap() + "\n"
}

/// 埋めた本文を読む (キー → 値)。ちょうど 1 つあるときだけ。
fn embedded(bin: &[u8]) -> Result<Vec<(String, String)>, String> {
    let m = magic();
    let m = m.as_bytes();
    let at: Vec<usize> = bin.windows(m.len()).enumerate().filter(|(_, w)| *w == m).map(|(i, _)| i).collect();
    let [i] = &at[..] else {
        return Err(format!("embedded provenance found {} times (expected exactly 1): the binary has no (or an ambiguous) kasane note", at.len()));
    };
    let tail = String::from_utf8_lossy(&bin[*i + m.len()..bin.len().min(*i + m.len() + 4096)]).into_owned();
    let mut v = vec![];
    for l in tail.lines() {
        if l == "end" {
            return Ok(v);
        }
        let (k, x) = l.split_once('=').ok_or("embedded provenance is malformed")?;
        v.push((k.to_string(), x.to_string()));
    }
    Err("embedded provenance is not terminated".into())
}

/// `ksn verify-bin <bin> [--cert <path>] [--attestation <path>] [--rebuild]`。
pub fn cmd(args: &[String]) -> i32 {
    let mut pos = vec![];
    let (mut cert_p, mut att_p, mut rebuild) = (None, None, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--rebuild" => rebuild = true,
            "--cert" => cert_p = it.next().cloned(),
            "--attestation" => att_p = it.next().cloned(),
            _ => pos.push(a.clone()),
        }
    }
    let [bin_p] = &pos[..] else {
        eprintln!("usage: ksn verify-bin <binary> [--cert <kasane.cert>] [--attestation <file>] [--rebuild]");
        return 2;
    };
    if rebuild {
        eprintln!("ksn: verify-bin --rebuild is not implemented yet (rebuilding and comparing byte for byte is not available; nothing was verified)");
        return 1;
    }
    // 既定の証明書は、バイナリの位置からさかのぼって最初に kasane.toml があるパッケージの根の kasane.cert (今いるディレクトリに依らない)。
    let cert_p = match cert_p {
        Some(p) => p,
        None => {
            let abs = std::fs::canonicalize(bin_p).unwrap_or_else(|_| PathBuf::from(bin_p));
            match abs.ancestors().skip(1).find(|d| d.join("kasane.toml").is_file()) {
                Some(d) => d.join("kasane.cert").to_string_lossy().into_owned(),
                None => {
                    eprintln!("ksn: E9069: verify-bin failed: no kasane.toml above {}; pass the certificate with --cert <kasane.cert>", bin_p);
                    return 1;
                }
            }
        }
    };
    let cert_p = cert_p.as_str();
    // 設計 3.4: 別の規則の集合の証明書は、照合の前に E9068 で止める (読めない・TOML でない証明書は verify が hash の不一致の E9069 で報告する)。
    if let Some(c) = std::fs::read_to_string(cert_p).ok().filter(|c| c.parse::<toml::Value>().is_ok()) {
        if let Err(e) = crate::cert::check_ruleset(&c) {
            eprintln!("ksn: {}", e);
            return 1;
        }
    }
    match verify(Path::new(bin_p), cert_p, att_p.map(PathBuf::from)) {
        Ok(()) => {
            println!("verify-bin: ok ({}): the embedded certificate hash matches the certificate, and the attestation matches the binary", bin_p);
            println!("verify-bin: not checked: rebuild (--rebuild); the sysroot is not pinned; the attestation is unsigned");
            0
        }
        Err(e) => {
            eprintln!("ksn: E9069: verify-bin failed: {}", e);
            1
        }
    }
}

fn verify(bin_p: &Path, cert_p: &str, att_p: Option<PathBuf>) -> Result<(), String> {
    let bin = std::fs::read(bin_p).map_err(|e| format!("cannot read {}: {}", bin_p.display(), e))?;
    let cert = std::fs::read_to_string(cert_p).map_err(|e| format!("cannot read the certificate {}: {}", cert_p, e))?;
    let emb = embedded(&bin)?;
    let get = |k: &str| emb.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone()).unwrap_or_default();
    let want = cert_hash(&cert);
    if get("cert") != want {
        return Err(format!("the certificate hash embedded in the binary ({}) differs from {} ({})", get("cert"), cert_p, want));
    }
    if get("sysroot") != ident(&cert, "sysroot") || get("ksn") != format!("{} {}", ident(&cert, "ksn"), ident(&cert, "build_id")) {
        return Err("the embedded ksn / sysroot identifiers differ from the certificate".into());
    }
    let att_p = att_p.unwrap_or_else(|| attestation_path(bin_p));
    let a: Value = serde_json::from_str(&std::fs::read_to_string(&att_p).map_err(|e| format!("cannot read the attestation {}: {}", att_p.display(), e))?).map_err(|e| format!("the attestation is not JSON: {}", e))?;
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    if s(&a["_type"]) != STMT || s(&a["predicateType"]) != PRED {
        return Err("the attestation is not an in-toto Statement v1 with a SLSA provenance v1 predicate".into());
    }
    let got = s(&a["subject"][0]["digest"]["sha256"]);
    if got != hex_of(&bin) {
        return Err(format!("the binary SHA-256 ({}) differs from the attestation ({}): the binary was changed after the build", hex_of(&bin), got));
    }
    let bd = &a["predicate"]["buildDefinition"];
    if s(&bd["resolvedDependencies"][0]["digest"]["sha256"]) != hex_of(cert.as_bytes()) {
        return Err("the certificate hash in the attestation differs from the certificate".into());
    }
    if s(&bd["internalParameters"]["sysroot"]) != get("sysroot") {
        return Err("the sysroot identifier in the attestation differs from the binary".into());
    }
    Ok(())
}
