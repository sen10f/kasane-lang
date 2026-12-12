//! 公理の表の初版 (信頼の変換 2.2 の 2・4.3、改修計画 F3、段 1a の F3b)。
//! 下ろしが作る `origin = rt` の補助のうち、本体がプログラムによらないもの (`ksn.ptr.check_*`・`ksn.thr` の固定の補助・
//! `ksn.chan.rt` の固定の補助と `ksn.chan.grow`・`free`・`ksn.atm.*`) を 1 行ずつ、名前・署名・本体の hash・uses・panic で持つ。
//! 下ろしは補助の uses と panics をこの表から付け (`stamp`)、試験 (kir_lower.rs の `axioms_match_the_lowered_helpers`) が
//! 下ろした本体と照らす。プログラムごとに本体の変わる補助 (`ksn.thr.exec`・`run_one`・`join`・`wait`・`site.*`、
//! `ksn.chan.rt.wait`・`waitsend`、`ksn.task.*`) はここに載せない (生成の補助の表は F3c)。KIR の検査 (`kir::verify_module`) は
//! 鍵と `origin = rt` の組で表を引き、行と照らし、panic の前提の印と uses の前提 (`USES_PREMISE`) だけを呼び出し元で免除する (F3d)。
//! uses は OS から見た操作で決める (ネイティブの本体: new は calloc、start は pthread_create)。ロックの待ちの futex は
//! 実行時の基本表 (G2 の (c)) に入るので葉に数えない。解放 (free) は KIR でも効果を要らない。

use crate::kir::{Func, Ty};

/// 補助の panic の扱い。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panics {
    Never,
    /// panic しうるが、G4 の除外として証明書に名前で載せる前提 (呼び出し元の `panics never` は崩さない。決定 S2)。
    Premise(&'static str),
}

pub struct Axiom {
    pub key: &'static str,
    pub params: &'static [Ty],
    pub ret: Ty,
    /// 本体の文面 (`print_func` の見出しの行を除いた残り) の SHA-256。
    pub body: &'static str,
    pub uses: &'static [&'static str],
    pub panics: Panics,
    /// 記憶域の前提 (どこを書き換えうるか)。KIR の文面には出ない申告で、表の hash と証明書の前提に載る。
    pub mem: Mem,
}

/// 公理が書き換えうる記憶域 (申告)。`args` は書き込む引数の添字 (その引数が指す先)、`global` は Kasane の値から届かない実行時の内部の状態
/// (スレッドの表・大域のロック)、`alloc` はヒープの確保・解放。どれも無ければ読むだけか何も触らない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mem {
    pub args: &'static [u8],
    pub global: bool,
    pub alloc: bool,
}

impl Mem {
    pub const NONE: Mem = Mem { args: &[], global: false, alloc: false };
    pub const ARG0: Mem = Mem { args: &[0], global: false, alloc: false };
    pub const ARG0_ALLOC: Mem = Mem { args: &[0], global: false, alloc: true };
    pub const GLOBAL: Mem = Mem { args: &[], global: true, alloc: false };
    pub const GLOBAL_ALLOC: Mem = Mem { args: &[], global: true, alloc: true };
}

/// 標準ライブラリの intrinsic (本体の無い fn) の公理の行。`kir_intrinsics::INTRINSICS` が `spec/stdlib` の fn の行から作った表 (自動生成)。
/// `sig` は署名の文面の SHA-256 の先頭 16 桁、`writes` は `&mut`・`*mut` の引数の添字、`sys` は Linux x86_64 で使いうるシステムコール名 (申告)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Intrinsic {
    pub key: &'static str,
    pub sig: &'static str,
    pub uses: &'static [&'static str],
    pub panics: IPanic,
    pub writes: &'static [u8],
    pub ret_ptr: bool,
    pub sys: &'static [&'static str],
}

/// intrinsic の panic: `Param` は panics の変数 (呼ぶ閉包の panic に従う)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IPanic {
    Never,
    May,
    Param,
}

const TABLE_FULL: Panics = Panics::Premise("スレッドの表の満杯 (KIR の実行器だけ。G4 の除外、決定 S2)");
const LOCK_DEADLOCK: Panics = Panics::Premise("ロックの deadlock (同じスレッドの再ロック。G4 の除外、決定 S2 の join の deadlock と同じ扱い)");
const NULL_CHECK: Panics = Panics::Premise("生ポインタの null の検査 (unsafe の core.ptr.read・write の意味。全権の印の面で G4 の除外)");

const P: Ty = Ty::Ptr(0);
const U: Ty = Ty::Usize;

macro_rules! ax {
    ($key:expr, [$($p:expr),*], $ret:expr, $body:expr, [$($u:expr),*], $pan:expr, $mem:expr) => {
        Axiom { key: $key, params: &[$($p),*], ret: $ret, body: $body, uses: &[$($u),*], panics: $pan, mem: $mem }
    };
}

pub const AXIOMS: &[Axiom] = &[
    ax!("ksn.ptr.check_read", [P, U], Ty::Unit, "315481df2db76c1b0186f0a6e0d077a0eb0bd1f27d60d5e8d4379f1144f918d1", [], NULL_CHECK, Mem::NONE),
    ax!("ksn.ptr.check_write", [P, U], Ty::Unit, "0a38932f35c940225eaf0bdd61470b1d2fea27efbe35f1962590c9b2888b03b6", [], NULL_CHECK, Mem::NONE),
    ax!("ksn.ptr.pin", [P, U], Ty::Unit, "3368db37c865dda74f938a7591b9c3c5569f0066bed6d5e2215af0cd15a749f1", [], Panics::Never, Mem::NONE),
    ax!("ksn.thr.new", [], U, "53a0143d0ca0a9ed2ccf399b9d29af8c3f232f850f4484c41ae349c527c13b97", [crate::effects::ALLOC], TABLE_FULL, Mem::GLOBAL_ALLOC),
    ax!("ksn.thr.release", [U], Ty::Unit, "a4993bde878921f377cbd4e1864bea0f680feba7050cca728b26272ce90584e7", [], Panics::Never, Mem::GLOBAL),
    ax!("ksn.thr.ent", [U], P, "9072207719ece27edd84a98efdd7bb3e96bacc9217e570ebb5a168dc0bf13aa4", [], Panics::Never, Mem::NONE),
    ax!("ksn.thr.start", [U], Ty::U8, "7a4d709293afec26fe3a9e72a1837bb13bdf26108fecc29a0b3fc110ce43f5d9", [crate::effects::THREAD], Panics::Never, Mem::GLOBAL),
    ax!("ksn.thr.has_pending", [], Ty::Bool, "311bc8e69f8097b1a31c2291448dcd86a51aed2c65b782ea460d1b8b2286eed0", [], Panics::Never, Mem::NONE),
    ax!("ksn.thr.lock", [], Ty::Unit, "b3def99f8c33835c6505a5692fc00c68d42d76fe3525f0d7e13595aa02bfd0f2", [], Panics::Never, Mem::GLOBAL),
    ax!("ksn.thr.unlock", [], Ty::Unit, "b918b158ad8fd54c830fd63e62157ac478dd7e5ae14a75cfe92b91f7112ac4b4", [], Panics::Never, Mem::GLOBAL),
    ax!("ksn.thr.minit", [P], Ty::Unit, "fd8131af4e98de443f5dcc8f69e0326be6efe426b94ab0628d57474b2205634e", [], Panics::Never, Mem::ARG0),
    ax!("ksn.thr.mlock", [P], Ty::Unit, "81656f036922849541cf3d39d7d418152852aadc4bbddab012715ae2b1eca033", [], LOCK_DEADLOCK, Mem::ARG0),
    ax!("ksn.thr.munlock", [P], Ty::Unit, "453d7b6f15df55142849ef4cfca999896bdcaef9fda64411c3f5927162b78117", [], Panics::Never, Mem::ARG0),
    ax!("ksn.thr.rwrd", [P], Ty::Unit, "affbe5904aa23ee6e3fae685dfa420671c254e1fcdd3335dede6c95db4fbba83", [], LOCK_DEADLOCK, Mem::ARG0),
    ax!("ksn.thr.rwwr", [P], Ty::Unit, "7f50584d18398e1ab96573bd1f99b04095271083eb1c49214092164d4edd26f3", [], LOCK_DEADLOCK, Mem::ARG0),
    ax!("ksn.thr.rwunlock", [P], Ty::Unit, "ed6368ee4e9dc529b7dd38726d842e03ef49117a0431eccfcb059b52141b2e46", [], Panics::Never, Mem::ARG0),
    ax!("ksn.chan.rt.init", [P], Ty::Unit, "d9b615f60687398dc6d761b9ff204cac892da4c566af63b7b22e33959064d6cc", [], Panics::Never, Mem::ARG0),
    ax!("ksn.chan.rt.lock", [P], Ty::Unit, "d443442f2888e8470743f9ab320bc5f9311533d5df631119e1bb489e2f50c91d", [], Panics::Never, Mem::ARG0),
    ax!("ksn.chan.rt.unlock", [P], Ty::Unit, "8dad599b26e7ce622d84902bdea0eba48df6eb5320d0d259084e83994a7fbe8b", [], Panics::Never, Mem::ARG0),
    ax!("ksn.chan.rt.unlock1", [P], Ty::Unit, "a159532e4710433fc930a0b30577ddf2165ee780abd6d81ff98199622283420f", [], Panics::Never, Mem::ARG0),
    ax!("ksn.chan.rt.unlockall", [P], Ty::Unit, "dc8da37cfc4870280e961bf0d3a47aeeac0a4f759d4cf77a2f8d867a07595603", [], Panics::Never, Mem::ARG0),
    ax!("ksn.chan.rt.unlockrecv", [P], Ty::Unit, "4e032d6f829b19c349469cbc5d22e54566a3c678169cbd04181d5f875b5de5a4", [], Panics::Never, Mem::ARG0),
    ax!("ksn.chan.rt.st8", [P, U], Ty::Unit, "c4e1e09de01feb31f501bc7325f31e14ae32b39b433f9c1375bcf36e15c43ece", [], Panics::Never, Mem::ARG0),
    ax!("ksn.chan.rt.st16", [P, U], Ty::Unit, "4b9f30ab64b38ed9002a8262210219627027f215398fcb5f0714111e135dc952", [], Panics::Never, Mem::ARG0),
    ax!("ksn.chan.rt.st32", [P, U], Ty::Unit, "82bb6b1ead25d26f7ee30b89957cf7e251de9a6c3426649b29e4c39fe9f7b613", [], Panics::Never, Mem::ARG0),
    ax!("ksn.chan.rt.st40", [P, U], Ty::Unit, "f685211be9ac1195a350e66aa41be3ea772596f489fbb5070ab79bd0ca4bec88", [], Panics::Never, Mem::ARG0),
    ax!("ksn.chan.grow", [P, U], Ty::Unit, "b26182e90ddc10615d852948461abee87dadbb54d2271b4b5a91131e0e6dee80", [crate::effects::ALLOC], Panics::Never, Mem::ARG0_ALLOC),
    ax!("ksn.chan.free", [P], Ty::Unit, "66d74dcaf04f9c2a020cb5d3d3767f43bfe840f319ef8dc70c914201838bf1d7", [], Panics::Never, Mem::ARG0_ALLOC),
    ax!("ksn.atm.load.u8", [P], Ty::U8, "3b00b554b702ead764b0de78ea90ad436291224542fd2da96f4b53aa5fb1c068", [], Panics::Never, Mem::NONE),
    ax!("ksn.atm.load.u64", [P], Ty::U64, "17315358f6217661cbc05f832304302416cfcf1d39ef4eb491c72c44991fd274", [], Panics::Never, Mem::NONE),
    ax!("ksn.atm.load.usize", [P], U, "5ce0ed9232c9ac5964a3df94d7ffcb7fdfe48007e4599bd7e3f64be050fe38ae", [], Panics::Never, Mem::NONE),
    ax!("ksn.atm.store.u8", [P, Ty::U8], Ty::Unit, "922c2a4bfd983a97811c9c4df7c79c564d0721b1fb44cf0d6e87c694fce17653", [], Panics::Never, Mem::ARG0),
    ax!("ksn.atm.store.u64", [P, Ty::U64], Ty::Unit, "e7e1c32e24fbf2f6258e530c4a6324b2418010d5d7a3068ce8f5b40a1bf7db55", [], Panics::Never, Mem::ARG0),
    ax!("ksn.atm.store.usize", [P, U], Ty::Unit, "839c734098dfcf3a46007f8f8ccea2ee19a59a31af1771d30be53fb2b859e212", [], Panics::Never, Mem::ARG0),
    ax!("ksn.atm.swap.u8", [P, Ty::U8], Ty::U8, "3d7657c2e77efa8e63900b0af15351e85ee194b7e9c5baa58262755fb7742f77", [], Panics::Never, Mem::ARG0),
    ax!("ksn.atm.swap.u64", [P, Ty::U64], Ty::U64, "83e08cef5d605315d8dae3dfad0a604fdca1685a4ac1f2e99bea7f6fafe76aa7", [], Panics::Never, Mem::ARG0),
    ax!("ksn.atm.swap.usize", [P, U], U, "98333909db690f8e94587621bd5fd98e80c1a9f3f695272548013adea06673bb", [], Panics::Never, Mem::ARG0),
    ax!("ksn.atm.add.u8", [P, Ty::U8], Ty::U8, "55f4a9f1bb72bcdd1d17cb00f6856bab1a44d2cb4b0a6c04d7d76f40bb240af0", [], Panics::Never, Mem::ARG0),
    ax!("ksn.atm.add.u64", [P, Ty::U64], Ty::U64, "de109a8176ab803b316496d8634f71954062cb6ab7d8793de713016bb022c034", [], Panics::Never, Mem::ARG0),
    ax!("ksn.atm.add.usize", [P, U], U, "a95b5c9a244049a8ebed510e80799834664b5fa055be93f54a0c00dd93cb6479", [], Panics::Never, Mem::ARG0),
    ax!("ksn.atm.cas.u8", [P, Ty::U8, Ty::U8], Ty::U8, "262892a643a5c6b3ce59e9ada7e9d53ca820e26a380262d7133880abeb090d20", [], Panics::Never, Mem::ARG0),
    ax!("ksn.atm.cas.u64", [P, Ty::U64, Ty::U64], Ty::U64, "d7724d76494af82db07ef7dca46cc59cc891902bc4dbb2e0d7789a7019daa7a1", [], Panics::Never, Mem::ARG0),
    ax!("ksn.atm.cas.usize", [P, U, U], U, "4cbb1a230d8bae7eabb7593213916fe0b3219c28063340c78019e9fab05d725a", [], Panics::Never, Mem::ARG0),
];

/// 呼び出し元に uses の包含を求めない行と、その前提 (証明書に名前で載せる。F3d)。表に無い鍵は普通に照らす。
pub const USES_PREMISE: &[(&str, &str)] = &[(
    "ksn.chan.grow",
    "通路の伸長は std.sync.channel (uses [alloc]) で受けた割り当て器を使う。std.sync.Sender.send の宣言 (uses [thread]) は alloc を申告しない",
)];

/// 版 2 で `state` を求める行 (段 2a の EF3。細分化 5.4: Atomic の操作・ロック・通路の送受が共有の可変状態の操作)。名前の前置きでなく行の列挙で決める。
/// 解放・初期化・通路の中の書き込みと伸長・free は、ロックの中で行うか後始末なので葉を足さない。
const STATE_V2: &[&str] = &[
    "ksn.thr.mlock",
    "ksn.thr.rwrd",
    "ksn.thr.rwwr",
    "ksn.chan.rt.lock",
    "ksn.atm.load.u8",
    "ksn.atm.load.u64",
    "ksn.atm.load.usize",
    "ksn.atm.store.u8",
    "ksn.atm.store.u64",
    "ksn.atm.store.usize",
    "ksn.atm.swap.u8",
    "ksn.atm.swap.u64",
    "ksn.atm.swap.usize",
    "ksn.atm.add.u8",
    "ksn.atm.add.u64",
    "ksn.atm.add.usize",
    "ksn.atm.cas.u8",
    "ksn.atm.cas.u64",
    "ksn.atm.cas.usize",
];

/// 公理の行の uses の、効果の表の版 `ver` の列。版 1 は表の `uses` そのもの。版 2 は `ksn.atm.*` とロック・通路の
/// 取得の行が `state`、ほかは版 1 の名前をそのまま (alloc・thread は版 2 でも葉)。既定にするのは EF4。
pub fn uses_at(a: &Axiom, ver: u32) -> Vec<&'static str> {
    if ver >= 2 && STATE_V2.contains(&a.key) {
        let mut u: Vec<&'static str> = a.uses.to_vec();
        u.push(crate::effects::STATE);
        return u;
    }
    a.uses.to_vec()
}

pub fn uses_premise(key: &str) -> bool {
    USES_PREMISE.iter().any(|(k, _)| *k == key)
}

pub fn lookup(key: &str) -> Option<&'static Axiom> {
    AXIOMS.iter().find(|a| a.key == key)
}

/// 下ろしが作った固定の補助に、表の uses と panics を付ける。表に無い鍵は下ろしの誤り。
pub fn stamp(mut f: Func) -> Func {
    let a = lookup(&f.key).unwrap_or_else(|| panic!("公理の表に {} が無い (kir_axioms.rs)", f.key));
    f.uses = a.uses.iter().map(|s| s.to_string()).collect();
    f.may_panic = a.panics != Panics::Never;
    f
}

/// 本体の hash: `print_func` の見出しの行 (uses・panics・origin を書く) を除いた文面の SHA-256。
pub fn body_hash(f: &Func) -> String {
    let text = crate::kir::print_func(f);
    let body = text.split_once('\n').map(|(_, b)| b).unwrap_or("");
    crate::sha256::hex(body.as_bytes())
}

/// 関数が表の行と合うか (署名・本体の hash・uses・panic)。合わなければ食い違いを返す。
pub fn check(f: &Func) -> Result<(), String> {
    let a = lookup(&f.key).ok_or_else(|| format!("{} は公理の表に無い", f.key))?;
    let params: Vec<Ty> = f.params().iter().map(|(_, t)| *t).collect();
    if params != a.params || f.ret != a.ret {
        return Err(format!("{} の署名が表と違う ({:?} -> {:?})", f.key, params, f.ret));
    }
    let h = body_hash(f);
    if h != a.body {
        return Err(format!("{} の本体の hash が表と違う ({})", f.key, h));
    }
    if f.uses.iter().map(String::as_str).ne(a.uses.iter().copied()) || f.may_panic != (a.panics != Panics::Never) {
        return Err(format!("{} の uses・panics が表と違う", f.key));
    }
    Ok(())
}

/// 標準ライブラリの intrinsic の行を鍵で引く (表は鍵で整列済み)。
pub fn intrinsic(key: &str) -> Option<&'static Intrinsic> {
    let t = crate::kir_intrinsics::INTRINSICS;
    t.binary_search_by(|r| r.key.cmp(key)).ok().map(|i| &t[i])
}

/// intrinsic の表の行を 1 行の文面にする (`spec/tools/gen_intrinsics.py` の `canon` と同じ形。panics の変数は `P` に畳む)。
fn intrinsic_line(r: &Intrinsic) -> String {
    let panics = match r.panics {
        IPanic::Never => "never",
        IPanic::May => "may",
        IPanic::Param => "P",
    };
    let writes: Vec<String> = r.writes.iter().map(|w| w.to_string()).collect();
    format!("{}|{}|{}|{}|{}|{}|{}", r.key, r.sig, r.uses.join(","), panics, writes.join(","), if r.ret_ptr { "p" } else { "-" }, r.sys.join(","))
}

/// intrinsic の表全体の hash。生成物が持つ `TABLE_HASH` と照らして、表が書き換えられていないことを見る (試験・証明書の前提)。
pub fn intrinsics_hash() -> String {
    let mut text = String::new();
    for r in crate::kir_intrinsics::INTRINSICS {
        text.push_str(&intrinsic_line(r));
        text.push('\n');
    }
    crate::sha256::hex(text.as_bytes())
}

/// 公理の表 (`ksn.*` の固定の補助) の全体の hash: 行ごとの鍵・署名・本体の hash・uses・panic・記憶域の前提を畳んだもの。証明書が前提として名指す。
pub fn axioms_hash() -> String {
    let mut text = String::new();
    for a in AXIOMS {
        let params: Vec<String> = a.params.iter().map(|t| format!("{:?}", t)).collect();
        text.push_str(&format!("{}|{}|{:?}|{}|{}|{:?}|{:?}\n", a.key, params.join(","), a.ret, a.body, a.uses.join(","), a.panics, a.mem));
    }
    crate::sha256::hex(text.as_bytes())
}

/// 標準ライブラリの intrinsic として来た KIR の関数 (`origin = stdlib` の extern) が表の行と合うか。表に無い鍵は呼び出し側が普通の規則で扱う。
/// 合わせるのは効果と panic だけ: 関数の uses は行の uses に含まれ (行が効果の変数 `E` を持てば何でも)、行が `panics never` なら関数も never。
pub fn check_intrinsic(f: &Func) -> Result<(), String> {
    let Some(r) = intrinsic(&f.key) else { return Ok(()) };
    let var = r.uses.contains(&"E");
    if let Some(u) = f.uses.iter().find(|u| !var && !r.uses.contains(&u.as_str())) {
        return Err(format!("{} の uses {} が intrinsic の表の行に無い", f.key, u));
    }
    if f.may_panic && r.panics == IPanic::Never {
        return Err(format!("{} は panics never の intrinsic だが panics may で来た", f.key));
    }
    Ok(())
}

/// C ランタイム (`stage0/src/kir_rt.c`・`sysrt.c`) の公開関数の表 (設計_信頼の変換.md 5.7・設計_改修計画.md 段 5 の F7)。
/// kir_llvm が `declare` して呼ぶ C の関数の名前・戻り値・引数の型 (LLVM 側の型。`sz` はポインタ幅の整数 = C の `size_t` / `ptrdiff_t`)。
/// 公理の表 (`kir_axioms::AXIOMS`・`kir_intrinsics::INTRINSICS`) と同じく定数の表で、`stage0/tests/rt_abi.rs` が C の定義と kir_llvm の
/// `declare`・`call` の両方と照合する (食い違いは試験が落ちる)。行を足すときは C の定義と kir_llvm の宣言も足す。
pub const RT_ABI: &[(&str, &str, &[&str])] = &[
    ("ksn_ext_resolve", "ptr", &["ptr", "ptr", "ptr"]),
    ("ksn_fmt_f32", "ptr", &["float"]),
    ("ksn_fmt_f64", "ptr", &["double"]),
    ("ksn_parse_int", "i32", &["ptr", "sz", "i32", "i32", "i32", "i32", "ptr", "ptr"]),
    ("ksn_rt_diag_abort", "void", &[]),
    ("ksn_rt_diag_end", "void", &["ptr"]),
    ("ksn_rt_diag_panic", "void", &["ptr"]),
    ("ksn_rt_diag_panic2", "void", &["ptr", "ptr"]),
    ("ksn_rt_diag_panic_index", "void", &["i64", "i64"]),
    ("ksn_rt_diag_panic_n", "void", &["ptr", "sz"]),
    ("ksn_rt_diag_panic_num", "void", &["ptr", "sz", "i64", "i32"]),
    ("ksn_rt_diag_put", "void", &["ptr", "sz"]),
    ("ksn_rt_sys_accept_timeout", "i64", &["i32", "i64", "ptr"]),
    ("ksn_rt_sys_arg", "i64", &["i64", "ptr"]),
    ("ksn_rt_sys_arg_count", "i64", &[]),
    ("ksn_rt_sys_atbeneath", "i64", &["i32", "ptr", "i64", "i32", "ptr"]),
    ("ksn_rt_sys_close", "i64", &["i32"]),
    ("ksn_rt_sys_connect_timeout", "i64", &["ptr", "i64", "i64", "ptr"]),
    ("ksn_rt_sys_cwd", "i64", &["ptr", "i64", "ptr"]),
    ("ksn_rt_sys_exists", "i64", &["ptr", "i64"]),
    ("ksn_rt_sys_fstat", "i64", &["i32", "i32", "ptr"]),
    ("ksn_rt_sys_futex_wait", "i32", &["ptr", "i32", "i64"]),
    ("ksn_rt_sys_futex_wake", "void", &["ptr"]),
    ("ksn_rt_sys_io_bind", "void", &["i32", "i64"]),
    ("ksn_rt_sys_io_forget", "void", &["i32"]),
    ("ksn_rt_sys_io_next", "i64", &[]),
    ("ksn_rt_sys_io_nfired", "i32", &[]),
    ("ksn_rt_sys_io_park", "i32", &["i32", "i32"]),
    ("ksn_rt_sys_io_pending", "i32", &[]),
    ("ksn_rt_sys_io_poll", "i32", &["i32"]),
    ("ksn_rt_sys_io_ready", "i32", &["i32"]),
    ("ksn_rt_sys_io_take", "i32", &["i32"]),
    ("ksn_rt_sys_mkdir", "i64", &["ptr", "i64", "ptr"]),
    ("ksn_rt_sys_mt_begin", "i64", &["i64"]),
    ("ksn_rt_sys_mt_cancel", "i32", &["i64"]),
    ("ksn_rt_sys_mt_cancelled", "i32", &["i64"]),
    ("ksn_rt_sys_mt_clear_fp", "void", &["i64"]),
    ("ksn_rt_sys_mt_end", "void", &[]),
    ("ksn_rt_sys_mt_epoch", "i64", &[]),
    ("ksn_rt_sys_mt_finish", "void", &["i64", "i32"]),
    ("ksn_rt_sys_mt_fp", "ptr", &["i64"]),
    ("ksn_rt_sys_mt_nthr", "i64", &[]),
    ("ksn_rt_sys_mt_on", "i32", &[]),
    ("ksn_rt_sys_mt_push", "i64", &["i32", "ptr"]),
    ("ksn_rt_sys_mt_reg", "void", &["i64"]),
    ("ksn_rt_sys_mt_sleep", "i32", &["i64"]),
    ("ksn_rt_sys_mt_state", "i32", &["i64"]),
    ("ksn_rt_sys_mt_stop", "void", &[]),
    ("ksn_rt_sys_mt_stopped", "i32", &[]),
    ("ksn_rt_sys_mt_tag", "i32", &["i64"]),
    ("ksn_rt_sys_mt_take", "i64", &[]),
    ("ksn_rt_sys_mt_thr", "i64", &["i64"]),
    ("ksn_rt_sys_mt_unfinished", "i64", &[]),
    ("ksn_rt_sys_net_addr", "i64", &["i32", "i32", "ptr", "i64", "ptr"]),
    ("ksn_rt_sys_net_clear_deadlines", "i64", &["i32", "ptr"]),
    ("ksn_rt_sys_net_deadline", "i64", &["i32", "i32", "i64", "ptr"]),
    ("ksn_rt_sys_net_nodelay", "i64", &["i32", "i32", "ptr"]),
    ("ksn_rt_sys_net_own_port", "i32", &["i64"]),
    ("ksn_rt_sys_net_recvfrom", "i64", &["i32", "ptr", "i64", "ptr", "i64", "ptr"]),
    ("ksn_rt_sys_net_resolve", "i64", &["ptr", "i64", "i32", "ptr", "i64", "ptr"]),
    ("ksn_rt_sys_net_rw", "i64", &["i32", "i32", "ptr", "i64", "ptr"]),
    ("ksn_rt_sys_net_sendto", "i64", &["i32", "ptr", "i64", "ptr", "i64", "ptr"]),
    ("ksn_rt_sys_net_shutdown", "i64", &["i32", "i32", "ptr"]),
    ("ksn_rt_sys_net_timeout", "i64", &["i32", "i32", "i64", "ptr"]),
    ("ksn_rt_sys_net_try", "i64", &["i32", "i32", "ptr", "i64", "ptr"]),
    ("ksn_rt_sys_net_udp_bind", "i64", &["ptr", "i64", "ptr"]),
    ("ksn_rt_sys_now_ns", "i64", &[]),
    ("ksn_rt_sys_open", "i64", &["ptr", "i64", "i32", "ptr"]),
    ("ksn_rt_sys_openbeneath", "i64", &["i32", "ptr", "i64", "ptr"]),
    ("ksn_rt_sys_opendir", "i64", &["ptr", "i64", "ptr"]),
    ("ksn_rt_sys_opendirbeneath", "i64", &["i32", "ptr", "i64", "i32", "ptr"]),
    ("ksn_rt_sys_proc_cmd", "void", &["i32", "i32", "ptr", "i64", "ptr", "i64"]),
    ("ksn_rt_sys_proc_kill", "i64", &["i32", "ptr"]),
    ("ksn_rt_sys_proc_new", "i32", &["ptr", "i64"]),
    ("ksn_rt_sys_proc_spawn", "i64", &["i32", "i32", "ptr", "ptr"]),
    ("ksn_rt_sys_proc_wait", "i64", &["i32", "ptr", "ptr"]),
    ("ksn_rt_sys_random", "i64", &["ptr", "i64", "ptr"]),
    ("ksn_rt_sys_read", "i64", &["i32", "ptr", "i64", "ptr"]),
    ("ksn_rt_sys_readdir", "i64", &["ptr", "i64", "ptr", "i64", "ptr"]),
    ("ksn_rt_sys_readdirat", "i64", &["i32", "ptr", "i64", "ptr"]),
    ("ksn_rt_sys_remove", "i64", &["ptr", "i64", "ptr"]),
    ("ksn_rt_sys_rename", "i64", &["ptr", "i64", "ptr", "i64", "ptr"]),
    ("ksn_rt_sys_renamebeneath", "i64", &["i32", "ptr", "i64", "ptr", "i64", "ptr"]),
    ("ksn_rt_sys_rmdir", "i64", &["ptr", "i64", "ptr"]),
    ("ksn_rt_sys_scope_env", "void", &["ptr"]),
    ("ksn_rt_sys_sleep_ms", "void", &["i64"]),
    ("ksn_rt_sys_stat", "i64", &["ptr", "i64", "i32", "ptr"]),
    ("ksn_rt_sys_sync", "i64", &["i32", "ptr"]),
    ("ksn_rt_sys_task_session", "i64", &[]),
    ("ksn_rt_sys_tempbeneath", "i64", &["i32", "ptr", "i64", "ptr"]),
    ("ksn_rt_sys_var", "i64", &["ptr", "i64", "ptr"]),
    ("ksn_rt_sys_wall_ns", "i64", &[]),
    ("ksn_rt_sys_write", "i64", &["i32", "ptr", "i64", "ptr"]),
    ("ksn_rt_sys_writebeneath", "i64", &["i32", "ptr", "i64", "i32", "ptr"]),
    ("ksn_utf8_valid", "i64", &["ptr", "i64"]),
];


#[cfg(test)]
mod tests {
    use super::*;

    /// 版 2 の列: 名前は版 2 の葉だけで、Atomic とロック・通路の取得は state、版 1 の列は表のまま。
    #[test]
    fn version_2_column_of_the_axioms() {
        for a in AXIOMS {
            assert_eq!(uses_at(a, 1), a.uses.to_vec());
            for u in uses_at(a, 2) {
                assert_eq!(crate::effects::check_name(u, 2), crate::effects::NameCheck::Ok, "{} の {}", a.key, u);
            }
        }
        for k in ["ksn.atm.load.u64", "ksn.atm.cas.usize", "ksn.thr.mlock", "ksn.chan.rt.lock"] {
            assert!(uses_at(lookup(k).unwrap(), 2).contains(&"state"), "{}", k);
        }
        for k in ["ksn.thr.munlock", "ksn.chan.free", "ksn.ptr.check_read"] {
            assert!(!uses_at(lookup(k).unwrap(), 2).contains(&"state"), "{}", k);
        }
        assert_eq!(uses_at(lookup("ksn.thr.start").unwrap(), 2), ["thread"]);
    }

    /// `spec/stdlib/**/*.sig` の fn の行 (鍵・署名の文面・uses・panics) を、生成の側 (Python) とは別に読み直す。
    fn sig_rows() -> Vec<(String, String, Vec<String>, String)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/stdlib");
        let mut files = Vec::new();
        for d in std::fs::read_dir(&root).unwrap() {
            for f in std::fs::read_dir(d.unwrap().path()).unwrap() {
                let p = f.unwrap().path();
                if p.extension().is_some_and(|e| e == "sig") {
                    files.push(p);
                }
            }
        }
        files.sort();
        let mut out = Vec::new();
        for p in files {
            for l in std::fs::read_to_string(&p).unwrap().lines() {
                let t = l.trim();
                let Some(rest) = t.strip_prefix("fn ") else { continue };
                let (head, tail) = t.rsplit_once(" uses [").unwrap_or_else(|| panic!("uses が無い: {}", t));
                let (u, after) = tail.split_once(']').unwrap();
                let key: String = rest.chars().take_while(|c| *c != '(' && *c != '[').collect();
                let panics = after.trim_start().strip_prefix("panics ").unwrap().split_whitespace().next().unwrap().to_string();
                let uses: Vec<String> = u.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
                out.push((key, head.to_string(), uses, panics));
            }
        }
        out
    }

    /// intrinsic の表は `.sig` の fn の行と 1 対 1 で、署名の hash・uses・panics が合い、表の hash は生成物の `TABLE_HASH` と一致する。
    /// 手書きの `.sig` を `.sigx` の印から作り直さずに変えると、ここで落ちる (`spec/tools/gen_intrinsics.py`)。
    #[test]
    fn intrinsic_table_matches_the_sig_declarations() {
        let rows = sig_rows();
        let t = crate::kir_intrinsics::INTRINSICS;
        assert_eq!(rows.len(), t.len(), "表の行数と .sig の fn の行数が違う");
        for w in t.windows(2) {
            assert!(w[0].key < w[1].key, "表が鍵で整列していない/鍵が重複: {} {}", w[0].key, w[1].key);
        }
        for (key, head, uses, panics) in &rows {
            let r = intrinsic(key).unwrap_or_else(|| panic!("{} が表に無い", key));
            assert_eq!(r.sig, &crate::sha256::hex(head.as_bytes())[..16], "{} の署名の hash", key);
            let mut u = uses.clone();
            u.sort();
            assert_eq!(r.uses.to_vec(), u, "{} の uses", key);
            let want = match panics.as_str() {
                "never" => IPanic::Never,
                "may" => IPanic::May,
                _ => IPanic::Param,
            };
            assert_eq!(r.panics, want, "{} の panics", key);
        }
        assert_eq!(intrinsics_hash(), crate::kir_intrinsics::TABLE_HASH, "表の hash が生成物の TABLE_HASH と違う");
    }

    /// 表の効果の列は版 2 の葉だけを書く (`E` は効果の変数)。OS の葉を持つ行はシステムコールの印を持つか `sys=none` で、
    /// 葉の無い行 (純粋) と OS の葉を持たない行はシステムコールを持たない。
    #[test]
    fn intrinsic_rows_use_version_2_leaves() {
        for r in crate::kir_intrinsics::INTRINSICS {
            for u in r.uses {
                assert!(*u == "E" || crate::effects::check_name(u, 2) == crate::effects::NameCheck::Ok, "{} の葉 {}", r.key, u);
            }
            if r.uses.is_empty() {
                assert!(r.sys.is_empty(), "{}: 葉が無いのにシステムコールの印がある", r.key);
            }
        }
        let n = crate::kir_intrinsics::INTRINSICS.iter().filter(|r| !r.sys.is_empty()).count();
        assert!(n >= 60, "システムコールの印つきの行が少なすぎる: {}", n);
    }

    /// 公理の表 (`ksn.*`) の記憶域の前提: ロックや Atomic は引数の指す先を書く、確保のある行は alloc を立てる、検査だけの行は何も書かない。
    #[test]
    fn axiom_rows_carry_memory_premises() {
        for a in AXIOMS {
            if a.key.starts_with("ksn.ptr.") || a.key == "ksn.thr.has_pending" || a.key == "ksn.thr.ent" {
                assert_eq!(a.mem, Mem::NONE, "{}", a.key);
            }
            if a.uses.contains(&crate::effects::ALLOC) {
                assert!(a.mem.alloc, "{}: uses alloc の行は記憶域の前提にも alloc を持つ", a.key);
            }
        }
        assert_eq!(lookup("ksn.atm.store.u64").unwrap().mem, Mem::ARG0);
        assert_eq!(lookup("ksn.atm.load.u64").unwrap().mem, Mem::NONE);
        assert!(lookup("ksn.chan.free").unwrap().mem.alloc);
        assert_eq!(axioms_hash().len(), 64);
    }

    /// 名前による免除は無い (信頼の変換 2.2 の 2、改修計画 CONS-1。効果の免除は段 5 の c、static の初期化の panic の免除は段 5 の d で撤廃)。検算器の効果・panic の照合の本体 (`verify.rs`・`kir.rs`・
    /// `kir_axioms.rs`) の試験より前の部分に、`starts_with` で関数の鍵の前置きを見る箇所が、許す前置きの外に無いこと。`term.rs` の `ksn.atm.`・`ksn.thr.` は停止の解析 (G13) が待つ補助かを見る読みで、効果・panic の免除ではない。
    #[test]
    fn no_name_exemptions() {
        const ALLOWED: &[&str] = &[];
        for (file, text) in [("verify.rs", include_str!("verify.rs")), ("kir.rs", include_str!("kir.rs")), ("kir_axioms.rs", include_str!("kir_axioms.rs"))] {
            let live = text.split("#[cfg(test)]").next().unwrap();
            for (n, l) in live.lines().enumerate() {
                let t = l.trim();
                if t.starts_with("//") {
                    continue;
                }
                for part in t.split("starts_with(").skip(1) {
                    let arg = part.split(')').next().unwrap_or("");
                    let by_name = arg.contains("\"ksn.") || arg.contains("\"std.") || arg.contains("\"core.") || arg.contains("\"alloc.") || arg.contains("_FN") || arg.contains("exempt");
                    assert!(!by_name || ALLOWED.contains(&arg), "{}:{}: 名前の前置きによる免除 `{}`", file, n + 1, arg);
                }
            }
        }
    }
}
