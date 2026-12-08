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
    let att_p = att_p.map(PathBuf::from);
    match verify(Path::new(bin_p), cert_p, att_p.clone()).and_then(|()| if rebuild { rebuild_check(Path::new(bin_p), cert_p, att_p) } else { Ok(()) }) {
        Ok(()) => {
            println!("verify-bin: ok ({}): the embedded certificate hash matches the certificate, and the attestation matches the binary", bin_p);
            if rebuild {
                println!("verify-bin: rebuilt from the certificate's inputs with the same ksn and sysroot hash: the binary, the certificate and the attestation are byte-identical");
                println!("verify-bin: not checked: the attestation is unsigned; reproduction holds only for this ksn and this sysroot hash");
            } else {
                println!("verify-bin: not checked: rebuild (--rebuild); the attestation is unsigned");
            }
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

/// `--rebuild`: 証明書のあるパッケージを別の場所に写し、同じ ksn で `build --release` を作り直して、バイナリ・証明書・出どころの記録が
/// バイト一致するかを見る (設計 2.9 の (3))。同じ ksn の識別子と同じ sysroot の hash のときに限る。違えば「別の ksn で作った」「sysroot が違う」
/// と言って止める (一致しなくても偽ではないので、一致の主張をしない)。パッケージの外の path の依存は写せず、作り直しが失敗する。
fn rebuild_check(bin_p: &Path, cert_p: &str, att_p: Option<PathBuf>) -> Result<(), String> {
    let cert = std::fs::read_to_string(cert_p).map_err(|e| format!("cannot read the certificate {}: {}", cert_p, e))?;
    let (ksn, bid) = (ident(&cert, "ksn"), ident(&cert, "build_id"));
    if (ksn.as_str(), bid.as_str()) != (crate::cli::VERSION, env!("KSN_BUILD_ID")) {
        return Err(format!("--rebuild needs the ksn that built the binary ({} {}); this ksn is {} {}", ksn, bid, crate::cli::VERSION, env!("KSN_BUILD_ID")));
    }
    let sys = ident(&cert, "sysroot");
    let target = ident(&cert, "target");
    let tgt = if target == "host" { None } else { Some(crate::kir_llvm::target_of(&target).ok_or(format!("the certificate names an unknown target `{}`", target))?) };
    let now = crate::lld::sysroot_id(tgt);
    if sys != now || sys.starts_with("unpinned") {
        return Err(format!("--rebuild reproduces only with the same sysroot hash (certificate: {}, this machine: {}); the binary is not shown to differ, but nothing is verified", sys, now));
    }
    let root = Path::new(cert_p).parent().filter(|p| p.join("kasane.toml").is_file()).map(Path::to_path_buf).or_else(|| std::fs::canonicalize(bin_p).ok()?.ancestors().skip(1).find(|d| d.join("kasane.toml").is_file()).map(Path::to_path_buf)).ok_or("--rebuild needs the package root (kasane.toml next to the certificate)")?;
    let tmp = std::env::temp_dir().join(format!("ksn-rebuild-{}", std::process::id()));
    let work = tmp.join("pkg");
    let _ = std::fs::remove_dir_all(&tmp);
    crate::cli::copy_tree(&root, &work, &["target"]);
    let r = (|| {
        let mut c = std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        c.arg("build").arg("--release").current_dir(&work).env("KSN_CACHE_DIR", tmp.join("cache"));
        if target != "host" {
            c.args(["--target", &target]);
        }
        for n in crate::toolchain::TOOL_ENV.iter().chain(&["KSN_STDLIB"]) {
            c.env_remove(n);
        }
        let o = c.output().map_err(|e| format!("cannot run the rebuild: {}", e))?;
        let out = String::from_utf8_lossy(&o.stdout).into_owned();
        if !o.status.success() {
            return Err(format!("the rebuild failed: {}{}", out.trim(), String::from_utf8_lossy(&o.stderr).trim()));
        }
        let rel = out.lines().find_map(|l| l.strip_prefix("native executable: ")).ok_or("the rebuild produced no native executable")?;
        let nb = std::fs::read(work.join(rel.trim())).map_err(|e| format!("cannot read the rebuilt binary: {}", e))?;
        let (ob, nc) = (std::fs::read(bin_p).map_err(|e| e.to_string())?, std::fs::read_to_string(work.join(crate::cert::FILE)).unwrap_or_default());
        let file = bin_p.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
        let oa = std::fs::read_to_string(att_p.unwrap_or_else(|| attestation_path(bin_p))).unwrap_or_default();
        let mut bad = vec![];
        if nc != cert {
            bad.push("the rebuilt certificate differs");
        }
        if nb != ob {
            bad.push("the rebuilt binary differs");
        }
        if attestation(&nc, &nb, &file) != oa {
            bad.push("the rebuilt attestation differs");
        }
        if bad.is_empty() { Ok(()) } else { Err(format!("{} byte for byte (sources, kasane.lock or the build is not reproducible)", bad.join(", "))) }
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    r
}
