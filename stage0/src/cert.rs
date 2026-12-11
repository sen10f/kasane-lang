//! 証明書 `kasane.cert` の初版 (信頼の変換 3.2、段 3)。`ksn build --release` の信頼のビルドだけが作る。
//! 事実は検算器 `kverify` が KIR の文面を読み戻した `Module` だけから出す (SOUND-9。ここは前段の木・型を見ない)。
//! 保証ごとの強さ・範囲・状態は台帳 `spec/guarantees.toml` の `stage3` から作り、段より強くは書かない。
//! 出力は deterministic (時刻・絶対パス・環境を入れない)。確かめていないことは「未」「強制なし」と書く。

use std::collections::BTreeSet;
use std::fmt::Write;

use crate::kir::{Module, Op, Origin};
use crate::kverify::trust::Standing;
use crate::kverify::{depth, lowered, term};

pub const FILE: &str = "kasane.cert";
const MAGIC: &str = "# kasane.cert";
const LEDGER: &str = include_str!("../../spec/guarantees.toml");

/// 台帳の保証 `ids` の、段 3 の確かめ方の強さ (lock の `props` が使う。台帳より強くは書かない)。
pub fn stage3_strengths(ids: &[&str]) -> Vec<(String, String)> {
    let ledger: toml::Value = toml::from_str(LEDGER).expect("spec/guarantees.toml");
    ledger["guarantee"].as_array().into_iter().flatten().filter_map(|r| {
        let id = r.get("id")?.as_str()?;
        ids.contains(&id).then(|| (id.to_string(), r["strength"].get("stage3").and_then(|v| v.as_str()).unwrap_or("未").to_string()))
    }).collect()
}

/// 規則の一覧 `spec/rules/` の正規の文面 (名前順。配布物に spec/ は無いのでビルドに埋める)。信頼の変換 3.4。
const RULE_FILES: &[(&str, &str)] = &[
    ("axioms.toml", include_str!("../../spec/rules/axioms.toml")),
    ("canon.toml", include_str!("../../spec/rules/canon.toml")),
    ("effects.toml", include_str!("../../spec/rules/effects.toml")),
    ("kverify.toml", include_str!("../../spec/rules/kverify.toml")),
    ("proof.toml", include_str!("../../spec/rules/proof.toml")),
    ("ruleset.toml", include_str!("../../spec/rules/ruleset.toml")),
];

/// 規則の一覧の正規の文面の hash (ファイル名と長さで区切って 1 本にする。1 字でも変われば変わる)。
pub fn rules_hash(files: &[(&str, &str)]) -> String {
    sha(&files.iter().map(|(n, t)| format!("{}\0{}\0{}\0", n, t.len(), t)).collect::<String>())
}

/// `ruleset` の文面: edition・規則の版の番号 (`ruleset.toml`)・葉の表の版 (実装)・規則の一覧の hash。
fn ruleset_of(files: &[(&str, &str)]) -> String {
    let idx: toml::Value = files.iter().find(|(n, _)| *n == "ruleset.toml").and_then(|(_, t)| toml::from_str(t).ok()).expect("spec/rules/ruleset.toml");
    let n = |k: &str| idx.get(k).and_then(|v| v.as_integer()).unwrap_or(-1);
    format!("edition={};rules={};effect_table={};rules_hash={}", n("edition"), n("rules_version"), crate::effects::EFFECT_TABLE_VERSION, rules_hash(files))
}

/// この ksn の規則の集合の識別子 (証明書の `ident.ruleset`)。
pub fn ruleset_id() -> String {
    ruleset_of(RULE_FILES)
}

/// 証明書を読む側の最初の照合: `ident.ruleset` がこの ksn のものと同じか。違えば別の規則の集合のもので、検算に進まず止める。
pub fn check_ruleset(cert: &str) -> Result<(), String> {
    let v: toml::Value = toml::from_str(cert).map_err(|e| format!("E9068: kasane.cert cannot be read: {}", e))?;
    let theirs = v.get("ident").and_then(|i| i.get("ruleset")).and_then(|r| r.as_str()).unwrap_or("");
    let ours = ruleset_id();
    if theirs == ours {
        return Ok(());
    }
    Err(format!("E9068: kasane.cert was made under a different ruleset (certificate: {}, this ksn: {}); rebuild it with `ksn build --release`", if theirs.is_empty() { "none" } else { theirs }, ours))
}

/// 証明書に載せる、ビルドの外の入力 (cli が集める)。
pub struct Ctx {
    pub entry: String,
    pub target: String,
    /// (名前, 版, package_hash)。根が先頭、依存が名前順。
    pub packages: Vec<(String, String, String)>,
    /// (パッケージ, モジュール)。`[unsafe] modules`。
    pub unsafe_modules: Vec<(String, String)>,
    /// (依存, 項目, 差分を見た元の面の hash)。根の `[trusted]` と枠の承認。
    pub trusted: Vec<(String, String, Option<String>)>,
    pub native_libs: Vec<String>,
    /// G14 の表の hash (Linux のネイティブだけ。`None` は強制なし)。
    pub confine: Option<String>,
    pub stdlib: String,
    /// G10: sysroot の識別子 (リンクが読む crt・libgcc・libc の中身の hash。下ろしの直前に cli が入れる)。
    pub sysroot: String,
    /// G7: D5 の uncertain (E4035) を持つ根の関数の数。証明書は止めず、G7 の欄に数で載せる (3.2)。
    pub uncertain: usize,
    /// G7: 根の `.ksn` (テストを除く) の数。受理の条件 `fmt(s) == s` は cli が確かめ済み (違えば証明書は出ない)。
    pub root_sources: usize,
    /// G7: 依存の `.ksn` の数と、利用者の規則で写し直すと文面が変わるものの数 (写し直しの不動点でなければ cli が止める)。
    pub dep_sources: (usize, usize),
    /// G7: 検査のときの const の評価の照合の外 (集成体・下ろせない・extern/unsafe/process に届く) の数。
    pub const_unchecked: usize,
    /// G12 の (s): LLVM の関数ごとの枠の表 (`(名前, バイト)`。Linux x86_64 のネイティブで、組み込みの LLVM が出せたときだけ。`None` は表なし = 「未」)。
    pub frames: Option<Vec<(String, u64)>>,
    /// G9: lock の照合の結果 (cli が kasane.lock を照らした結果の 1 行)。
    pub lock: String,
}

fn q(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

fn qs<S: AsRef<str>>(v: impl IntoIterator<Item = S>) -> String {
    format!("[{}]", v.into_iter().map(|s| q(s.as_ref())).collect::<Vec<_>>().join(", "))
}

pub fn sha(s: &str) -> String {
    use sha2::{Digest, Sha256};
    crate::parser::hex(&Sha256::digest(s.as_bytes()))
}

/// 検算器の入力から外した「実行系が枠を積まずに処理する呼び先」(`kir_term`・この出力で同じ表を使う)。
pub fn builtin(c: &str) -> bool {
    use crate::kir_lower::{PTR_CHECK_READ, PTR_CHECK_WRITE, PTR_PIN};
    crate::vm::bc::Rt::of(c).is_some() || [PTR_CHECK_READ, PTR_CHECK_WRITE, PTR_PIN].contains(&c)
}

/// 証明書の文面を作る。`text` は検算した KIR の文面 (呼び出し側が印字して読み戻した `m` の元)。
/// 検算器が拒む・下ろしきりでない・根の深さが出せない形は fail-closed で `Err` (理由の一覧)。
pub fn make(m: &Module, text: &str, c: &Ctx) -> Result<String, Vec<String>> {
    let mut bad: Vec<String> = crate::kverify::verify::verify_module(m).into_iter().map(|(f, e)| format!("verify {}: {}", f, e)).collect();
    bad.extend(crate::kverify::borrow::require_notes(m).into_iter().map(|(f, e)| format!("verify {}: {}", f, e)));
    bad.extend(lowered::mismatches(m, &builtin));
    let site: Vec<&str> = m.funcs.iter().filter(|f| f.key.starts_with("ksn.thr.site.")).map(|f| f.key.as_str()).collect();
    let roots: Vec<&str> = std::iter::once(c.entry.as_str()).chain(site.iter().copied()).collect();
    for (r, k) in lowered::roots(m, &roots, &builtin).into_iter().zip(&roots) {
        if let Err(w) = r {
            bad.extend(w.into_iter().map(|w| format!("lowered {}: {}", k, w)));
        }
    }
    if !bad.is_empty() {
        return Err(bad);
    }
    let ledger: toml::Value = toml::from_str(LEDGER).map_err(|e| vec![format!("ledger: {}", e)])?;
    let rows = ledger["guarantee"].as_array().cloned().unwrap_or_default();
    let get = |r: &toml::Value, k: &str| r.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();

    let judged = term::judge(m);
    let by_origin = |o: Origin| m.funcs.iter().filter(move |f| f.origin == o);
    let user = by_origin(Origin::User).count();
    let user_total = by_origin(Origin::User).filter(|f| judged.get(&f.key).is_some_and(|w| w.is_empty())).count();
    let all_total = m.funcs.iter().filter(|f| judged.get(&f.key).is_some_and(|w| w.is_empty())).count();
    let user_never = by_origin(Origin::User).filter(|f| !f.may_panic).count();
    let verified: BTreeSet<&str> = m.funcs.iter().filter(|f| f.link.is_none()).flat_map(|f| f.uses.iter().map(|s| s.as_str())).collect();
    let declared: BTreeSet<&str> = m.funcs.iter().filter(|f| f.link.is_some()).flat_map(|f| f.uses.iter().map(|s| s.as_str())).collect();
    let externs: Vec<(&str, &str)> = m.funcs.iter().filter_map(|f| f.link.as_deref().map(|l| (f.key.as_str(), l))).collect();
    let mem_funcs = |o: Origin| by_origin(o).filter(|f| f.blocks.iter().flat_map(|b| &b.insts).any(|i| matches!(i.op, Op::MemLoad { .. } | Op::MemStore { .. }))).count();
    let may_points: usize = by_origin(Origin::User)
        .filter(|f| f.may_panic)
        .map(crate::kir::panic_points)
        .sum();
    let pure_user = by_origin(Origin::User).filter(|f| f.uses.iter().all(|u| u == "alloc")).count();
    let inst = by_origin(Origin::Stdlib).filter(|f| f.key.contains('<')).count();
    let dbound = depth::bounds(m, &roots, &builtin);
    let dstr = |b: &Result<usize, Vec<String>>| match b {
        Ok(d) => format!("depth {}", d),
        Err(w) => format!("unbounded {}", w.join(",")),
    };
    let entry_depth = dstr(&dbound[0]);
    // G12 の (s) と、G4 の 102 の除外 (G5): 入口で深さ・バイト数の両方が示せたとき、そこだけから届く関数は 102 が起きない。
    // spawn の根は深さの上限が実行時の値 (`spawn_deep`) なので示せず、そこから届く関数は除外のまま。
    let entry_fit = depth::entry_fits(m, &c.entry, &builtin, c.frames.as_deref());
    let fits: Vec<bool> = roots.iter().enumerate().map(|(i, _)| i == 0 && entry_fit.is_ok()).collect();
    let free = depth::overflow_free(m, &roots, &fits);
    let never = |(_, f): &(usize, &crate::kir::Func)| f.origin == Origin::User && !f.may_panic;
    let (n_never, n_free) = (m.funcs.iter().enumerate().filter(never).count(), m.funcs.iter().enumerate().filter(never).filter(|(i, _)| free[*i]).count());
    let bytes_str = match &entry_fit {
        Ok(s) => format!("bytes {}", s),
        Err(w) if w[0] == "frames:none" => "未 (枠の表なし)".to_string(),
        Err(w) => format!("unbounded {}", w.join(",")),
    };
    let frames_hash = c.frames.as_ref().map(|t| {
        let mut rows: Vec<String> = t.iter().map(|(n, b)| format!("{}\t{}", n, b)).collect();
        rows.sort();
        rows.dedup();
        (rows.len(), sha(&rows.join("\n")))
    });
    let bounded = dbound.iter().filter(|b| b.is_ok()).count();
    // 帰属の照合 (信頼の変換 2.2 の 2): `[trusted]` の項目を持つ依存がすべて信頼の表に行を持つとき、その依存の総称でない関数は hash の一覧と
    // 照らされ、一覧に無いものは trust = none に格下げされている。総称のインスタンスだけが前段の帰属を信じる前提に残る。
    let standing = crate::kverify::trust::standing(m);
    let attributed = c.trusted.iter().all(|t| m.trust.iter().any(|r| r.0 == t.0));
    let count = |s: Standing| standing.values().filter(|x| **x == s).count();
    let (n_listed, n_inst, n_demoted) = (count(Standing::Trusted), count(Standing::Instance), count(Standing::Demoted));
    // 段 5 の列の強さで書けるのは、帰属が照合済みで、static の初期化の関数が添字・算術の証明の免除 (const 評価に頼る形) を使わないモジュールだけ (G2・G6)。
    // 効果・panic の照合の名前による免除は無い。
    let static_k12 = m.funcs.iter().any(|f| f.key.starts_with(crate::kir::STATIC_FN) && !f.may_panic && !crate::kverify::arith::unproven(m, f).is_empty());
    let stage5 = attributed && !static_k12;
    let full: BTreeSet<&str> =c.trusted.iter().map(|t| t.0.as_str()).chain(c.unsafe_modules.iter().map(|u| u.0.as_str())).collect();

    // 保証ごとの、検算器の事実 (文字列の行)。台帳に無い事実は書かない。
    let fact = |id: &str| -> Vec<String> {
        match id {
            "G1" => vec![
                format!("検算器 (kverify::verify) の型・SSA・支配の検査を通過 (関数 {})。借用の時間の安全・データ競合・メモリの型と範囲は前段 (検算なし)", m.funcs.len()),
                format!("生のメモリ命令 (mem.load・mem.store) を含む関数: 利用者 {}・標準ライブラリ {}・ランタイム {} (型つきの Ptr での型と範囲の検算は段 5 まで未)", mem_funcs(Origin::User), mem_funcs(Origin::Stdlib), mem_funcs(Origin::Rt)),
                format!("全権の印のパッケージ {} 本 (これらの中身は G1 の範囲外)", full.len()),
                {
                    let (_, b) = crate::kverify::borrow::check_stats(m);
                    format!(
                        "借用の検算 (所有の注記): 検算 {} 本 (注記の無い・合わない利用者の関数は誤りで 0 本)。うち署名の照合なし (弱い注記) {} (普通の鍵 {})・戻り値の照合なし {}・型引数を持つ引数の領域の照合を見送り (未検算) {}。frozen の印: 由来が示せて有効 {}・示せず事実を使わない (未) {}",
                        b.checked, b.weak, b.weak_plain, b.ret_lost, b.generic_sig_skipped, b.frozen_proven, b.frozen_demoted
                    )
                },
                "出どころ (origin) と鍵の頭の照合を通過 (標準ライブラリの関数の KIR の hash の照合は段 5 まで未。user の帰属の照合は G2 の欄)".to_string(),
            ],
            "G2" => vec![
                format!("検証した葉の和 (検算器が命令から集計) = {}", qs(verified.iter())),
                format!("申告の葉の和 (extern {} 本。検算なし) = {}", externs.len(), qs(declared.iter())),
                format!("[scope] の行 {} 本 (実行系ごとの強制の有無は G14)", m.scope.len()),
                if attributed {
                    format!("user の関数の帰属: 信頼の表 {} 行。総称でない関数のうち一覧と一致 {}・一覧に無く trust = none に格下げ {}。総称のインスタンス {} 本は照らせない (前提)", m.trust.len(), n_listed, n_demoted, n_inst)
                } else {
                    "user の関数の帰属: [trusted] の依存に信頼の表の行が無い (照合なし。前段の帰属を信じる前提)".to_string()
                },
            ],
            "G4" => vec![
                format!("利用者の関数 {} のうち panics never は {} (範囲は宣言した関数だけ)", user, user_never),
                format!("panics may の利用者の関数に残る panic の点 (panic・index.check・abort・溢れで止まる算術の命令): {}", may_points),
                format!("深さの上限の 102 (G5) の除外: panics never の利用者の関数 {} のうち、深さとバイト数の上界が示せた根 (入口) だけから届く {} は 102 が起きないので除外から外れる。残り {} は除外のまま (再帰・間接呼び出し・extern・spawn の根から届くもの、枠の表なし、どの根からも届かないもの)", n_never, n_free, n_never - n_free),
                "確かめた段: 構文 (台帳の G4 の強さ。証明ではない)。参考: panics never の関数の `+` / `-` は検算器が確かめた分だけ通り、確かめられない形は受理しないので、panics never の関数に示せない点は残らない。上の panic の点の数は panics may の関数のもので、示せない点の数ではない。添字・`*`・`/`・`%`・単項 `-` は構文で、示せない形は拒む".to_string(),
            ],
            "G6" => vec![format!("利用者の関数 {} のうち uses が alloc だけ以下のもの {}", user, pure_user)],
            "G7" => vec![
                format!("根の .ksn {} 本が fmt(s) == s を満たす (受理の条件。満たさなければ証明書は出ない)", c.root_sources),
                format!("依存の .ksn {} 本のうち、利用者の規則で写し直すと文面が変わるもの {} (写し直しが不動点でなければ証明書は出ない)", c.dep_sources.0, c.dep_sources.1),
                format!("D5 の uncertain (効果の決まらない呼び出し E4035) を持つ根の関数: {} (証明書は止めない。G7 の欄の数。下限の表で減らす)", c.uncertain),
            ],
            "G9" => vec![
                c.lock.clone(),
                format!("パッケージ {} 本の package_hash を [[package]] に記録 (path・git・registry とも同じ扱い)", c.packages.len()),
            ],
            "G8" => vec![format!("下ろしきり: 根 {} 本から届く未下ろし 0・印と本体の食い違い 0 (全体の未下ろしの印 {})", roots.len(), m.unlowered.len())],
            "G12" => vec![
                format!("深さ (d): 上界のある根 {}/{}。入口 {}", bounded, roots.len(), entry_depth),
                format!("バイト数 (s) の入口: {} (示せた = 深さ + 2 が上限以内で、S(r) + 余白 {} が主スレッドのスタックの下限 {} 以内)。spawn の根は深さの上限が実行時の値なので示せない", bytes_str, depth::STACK_MARGIN, depth::ENTRY_STACK_MIN),
                match &frames_hash {
                    Some((n, h)) => format!("枠の表 (LLVM の診断から集めた関数ごとの枠。申告の前提): {} 行、hash sha256:{}", n, h),
                    None => "枠の表なし (Linux x86_64 のネイティブで組み込みの LLVM を使うときだけ出る)".to_string(),
                },
            ],
            "G13" => vec![format!("total と判定した関数: 利用者 {}/{}、全体 {}/{}", user_total, user, all_total, m.funcs.len())],
            "G14" => vec![match &c.confine {
                Some(h) => format!("強制の表: hash sha256:{}、confine_abi {}、confine_version {} (`.ksn-trust` の confine の行と同じ値)", h, crate::confine::CONFINE_ABI, crate::confine::CONFINE_VERSION),
                None => "強制なし (対象が Linux のネイティブでない)".into(),
            }],
            _ => vec![],
        }
    };

    let mut o = String::new();
    let w = &mut o;
    let _ = writeln!(w, "{}: 機械が書く生成物。手で書き換えない (`ksn build --release` が作り直す)。", MAGIC);
    let _ = writeln!(w, "format = 1\ntrusted = true\n");
    let _ = writeln!(w, "[ident]");
    let _ = writeln!(w, "ksn = {}\nbuild_id = {}", q(crate::cli::VERSION), q(env!("KSN_BUILD_ID")));
    let _ = writeln!(w, "ruleset = {}", q(&ruleset_id()));
    let _ = writeln!(w, "stdlib = {}\ntarget = {}\nsysroot = {}\n", q(&c.stdlib), q(&c.target), q(&c.sysroot));

    // 1a: 確かめていない性質と前提の要約を識別子の直後に置く。
    let unverified: Vec<String> = rows.iter().filter(|r| get(r, "strength").contains("未") || get(r, "status") != "済").map(|r| format!("{} {}", get(r, "id"), get(r, "status"))).collect();
    let _ = writeln!(w, "[summary]\nnot_done = {}", qs(unverified));
    let _ = writeln!(w, "full_power_packages = {}", qs(full.iter()));
    let _ = writeln!(w, "assumptions = {{ unsafe_module = {}, trusted_item = {}, extern = {}, native_lib = {}, generated_helper = {}, std_instance = {} }}\n", c.unsafe_modules.len(), c.trusted.len(), externs.len(), c.native_libs.len(), m.gen.len(), inst);

    let _ = writeln!(w, "[source]\nkir_hash = {}", q(&sha(text)));
    let _ = writeln!(w, "funcs = {{ user = {}, stdlib = {}, rt = {} }}", user, by_origin(Origin::Stdlib).count(), by_origin(Origin::Rt).count());
    for (n, v, h) in &c.packages {
        let _ = writeln!(w, "\n[[package]]\nname = {}\nversion = {}\nhash = {}", q(n), q(v), q(h));
    }

    for r in &rows {
        let id = get(r, "id");
        let col = if stage5 && matches!(id.as_str(), "G2" | "G6") { "stage5" } else { "stage3" };
        let mut strength = r["strength"].get(col).and_then(|v| v.as_str()).unwrap_or("未").to_string();
        if id == "G14" && c.confine.is_none() {
            strength = "未 (強制なし)".into();
        }
        let _ = writeln!(w, "\n[[property]]\nid = {}\nname = {}\nscope = {}\nstrength = {}\nstatus = {}", q(&id), q(&get(r, "name")), q(&get(r, "scope")), q(&strength), q(&get(r, "status")));
        let reason = get(r, "reason");
        if !reason.is_empty() {
            let _ = writeln!(w, "reason = {}", q(&reason));
        }
        if id == "G14" {
            if let Some(h) = &c.confine {
                let _ = writeln!(w, "confine = {}\nconfine_abi = {}\nconfine_version = {}", q(&format!("sha256:{}", h)), crate::confine::CONFINE_ABI, crate::confine::CONFINE_VERSION);
            }
        }
        let _ = writeln!(w, "facts = {}", qs(fact(&id)));
        let _ = writeln!(w, "not_guaranteed = {}", q(&get(r, "not_guaranteed")));
    }

    let mut asm = |kind: &str, name: String, detail: String| {
        let _ = writeln!(w, "\n[[assumption]]\nkind = {}\nname = {}\ndetail = {}", q(kind), q(&name), q(&detail));
    };
    for (p, md) in &c.unsafe_modules {
        asm("unsafe_module", format!("{} {}", p, md), "封じ込めの前提 (unsafe のモジュールの外の safe なコードは pub の API を通してだけ触れる)".into());
    }
    for (d, item, from) in &c.trusted {
        asm("trusted", format!("{} {}", d, item), from.as_ref().map_or("差分の記録なし".into(), |h| format!("差分を見た承認 (元の面の hash {})", h)));
    }
    for (k, l) in &externs {
        asm("extern", (*k).to_string(), format!("link {} (申告の葉。強制の範囲は G14)", l));
    }
    for l in &c.native_libs {
        asm("native_lib", l.clone(), "ホストのライブラリ (hash 未記録)".into());
    }
    asm("generated_helper", format!("{} 本", m.gen.len()), "下ろしが作る生成の補助の効果の注釈 (前段)".into());
    asm("std_instance_origin", format!("{} 本", inst), "総称の std のインスタンスの origin は照らせない".into());
    asm("const_unchecked", format!("{} 本", c.const_unchecked), "検査のときの const の評価を KIR の参照実行と照らせなかった初期化式 (集成体・下ろせない・extern/unsafe/process に届く)".into());
    if static_k12 {
        asm("exemption", "STATIC_FN".into(), "static の初期化の関数の添字・算術の証明の免除 (初期化式は検査のとき const として評価済み。効果・panic の照合は免除しない)".into());
    }
    if attributed {
        asm("user_generic_instance_origin", format!("{} 本", n_inst), "[trusted] の依存の総称のインスタンスの帰属は hash で照らせず前段の単相化を信じる (総称でない関数は信頼の表の hash の一覧と照合済み)".into());
    } else {
        asm("exemption", "user のパッケージの帰属".into(), "KIR の user の関数のパッケージは前段の下ろしが決める (信頼の表の行が無い依存があり未照合)".into());
    }
    // 公理の表: `ksn.*` の固定の補助 (本体の hash つき) と標準ライブラリの intrinsic 全体 (申告)。名前でなく表と hash で信頼する (4.3)。
    asm(
        "stdlib_axiom",
        format!("ksn.* {} 行・intrinsic {} 行", crate::kir_axioms::AXIOMS.len(), ksn_verify::kir_intrinsics::INTRINSICS.len()),
        format!(
            "公理の表 {} と intrinsic の表 {} (申告。システムコールは Linux のネイティブで記録して照らす試験と G14 の表との照合に掛けるが、Windows・macOS は前提のまま)",
            crate::kir_axioms::axioms_hash(),
            crate::kir_axioms::intrinsics_hash()
        ),
    );
    asm("stdlib_certificate", "未整備".into(), "標準ライブラリの関数ごとの KIR の hash を持つ証明書 (origin = stdlib の照合) は段 5 の残り (4.3)".into());
    if let Some((n, h)) = &frames_hash {
        asm("frame_table", format!("{} 行", n), format!("関数ごとの枠の大きさの表 sha256:{} (LLVM の診断から集めた申告。表に無い関数は枠 0、C のランタイム・libc が余白 {} の外で使う分は含まない。最終のビルドでもう 1 度集めて同じであることを確かめ済み)", h, depth::STACK_MARGIN));
    }
    asm("toolchain", "C ランタイム・LLVM・lld・glibc".into(), "版の記録は build_id に含まれるだけ。個別の版は未記録".into());

    for ((k, b), kind) in roots.iter().zip(&dbound).zip(std::iter::once("entry").chain(site.iter().map(|_| "spawn"))) {
        let _ = writeln!(w, "\n[[root]]\nkey = {}\nkind = {}\nlowered = \"ok\"\ndepth = {}\nstack_bytes = {}", q(k), q(kind), q(&dstr(b)), q(&if kind == "entry" { bytes_str.clone() } else { "未 (spawn の深さの上限は実行時の値)".to_string() }));
    }

    let _ = writeln!(w, "\n[not_verified]\nfixed = {}", qs([
        "停止のうち G13 の外 (may_diverge の停止・時間の上界)",
        "可用性 (101・102 の fail-stop は DoS を防がない)",
        "ヒープの量の静的な上界と G12 の外のスタックの上界",
        "検査のときに走る const の評価の上限 (打ち切られた初期化式は E4024 で止まる。照合の外の初期化式の数は G7 の欄ではなく前提 const_unchecked)",
        "下ろしの正しさ (適合試験と差分の網で担保。検算器は確かめない)",
        "再現の保証の範囲 (sysroot の hash を固定し `ksn verify-bin --rebuild` で同じ ksn・同じ sysroot の hash のときに限りバイト一致を確かめる。musl の静的リンクと記録の署名は未。G10 は前段)",
    ]));
    Ok(o)
}

/// 手書きの `kasane.cert` を消さないための印 (先頭の行)。
pub fn is_generated(s: &str) -> bool {
    s.starts_with(MAGIC)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(name: &str, f: impl Fn(&str) -> String) -> Vec<(&'static str, String)> {
        RULE_FILES.iter().map(|(n, t)| (*n, if *n == name { f(t) } else { t.to_string() })).collect()
    }

    fn id_of(v: &[(&'static str, String)]) -> String {
        ruleset_of(&v.iter().map(|(n, t)| (*n, t.as_str())).collect::<Vec<_>>())
    }

    #[test]
    fn ruleset_has_four_elements() {
        let r = ruleset_id();
        let k: Vec<&str> = r.split(';').map(|p| p.split('=').next().unwrap()).collect();
        assert_eq!(k, ["edition", "rules", "effect_table", "rules_hash"], "{}", r);
        assert!(r.contains(&format!("effect_table={}", crate::effects::EFFECT_TABLE_VERSION)), "{}", r);
        assert!(r.ends_with(&rules_hash(RULE_FILES)) && rules_hash(RULE_FILES).len() == 64, "{}", r);
    }

    #[test]
    fn effects_table_file_agrees_with_the_implementation() {
        let t = RULE_FILES.iter().find(|(n, _)| *n == "effects.toml").unwrap().1;
        let v: toml::Value = toml::from_str(t).unwrap();
        assert_eq!(v["version"].as_integer(), Some(crate::effects::EFFECT_TABLE_VERSION as i64));
    }

    #[test]
    fn changing_one_char_of_any_rule_file_changes_the_ruleset() {
        let base = ruleset_id();
        for (n, _) in RULE_FILES {
            assert_ne!(id_of(&with(n, |t| format!("{} ", t))), base, "{}", n);
            assert_ne!(id_of(&with(n, |t| t.replacen('e', "f", 1))), base, "{}", n);
        }
    }

    #[test]
    fn a_certificate_of_another_ruleset_is_refused_first() {
        let ok = format!("[ident]\nruleset = {}\n", q(&ruleset_id()));
        assert!(check_ruleset(&ok).is_ok());
        let other = format!("[ident]\nruleset = {}\n", q(&id_of(&with("proof.toml", |t| format!("{}#\n", t)))));
        let e = check_ruleset(&other).unwrap_err();
        assert!(e.starts_with("E9068") && e.contains("different ruleset"), "{}", e);
        assert!(check_ruleset("[ident]\nksn = \"x\"\n").unwrap_err().contains("none"));
        assert!(check_ruleset("not toml [").unwrap_err().starts_with("E9068"));
    }
}
