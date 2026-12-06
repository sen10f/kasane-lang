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
}

const TABLE_FULL: Panics = Panics::Premise("スレッドの表の満杯 (KIR の実行器だけ。G4 の除外、決定 S2)");
const LOCK_DEADLOCK: Panics = Panics::Premise("ロックの deadlock (同じスレッドの再ロック。G4 の除外、決定 S2 の join の deadlock と同じ扱い)");
const NULL_CHECK: Panics = Panics::Premise("生ポインタの null の検査 (unsafe の core.ptr.read・write の意味。全権の印の面で G4 の除外)");

const P: Ty = Ty::Ptr;
const U: Ty = Ty::Usize;

macro_rules! ax {
    ($key:expr, [$($p:expr),*], $ret:expr, $body:expr, [$($u:expr),*], $pan:expr) => {
        Axiom { key: $key, params: &[$($p),*], ret: $ret, body: $body, uses: &[$($u),*], panics: $pan }
    };
}

pub const AXIOMS: &[Axiom] = &[
    ax!("ksn.ptr.check_read", [P, U], Ty::Unit, "315481df2db76c1b0186f0a6e0d077a0eb0bd1f27d60d5e8d4379f1144f918d1", [], NULL_CHECK),
    ax!("ksn.ptr.check_write", [P, U], Ty::Unit, "0a38932f35c940225eaf0bdd61470b1d2fea27efbe35f1962590c9b2888b03b6", [], NULL_CHECK),
    ax!("ksn.ptr.pin", [P, U], Ty::Unit, "3368db37c865dda74f938a7591b9c3c5569f0066bed6d5e2215af0cd15a749f1", [], Panics::Never),
    ax!("ksn.thr.new", [], U, "f11d98c6779bbbf9566e718ccdbddbe50ffbdcf61888fee73165a12789f85772", [crate::effects::ALLOC], TABLE_FULL),
    ax!("ksn.thr.release", [U], Ty::Unit, "9388f2d9927a282bf77c30bd166bad61030ab6aa881a19c2d027bcd0a3461229", [], Panics::Never),
    ax!("ksn.thr.ent", [U], P, "d507b8f55872a173e12ebc340ef3d79172408a3350a4bdd17661ff1db273be8d", [], Panics::Never),
    ax!("ksn.thr.start", [U], Ty::U8, "7a4d709293afec26fe3a9e72a1837bb13bdf26108fecc29a0b3fc110ce43f5d9", [crate::effects::THREAD], Panics::Never),
    ax!("ksn.thr.has_pending", [], Ty::Bool, "1545241ab1abeefa976fd90a905872e336c189013ce38648718106f095d5fd7e", [], Panics::Never),
    ax!("ksn.thr.lock", [], Ty::Unit, "b3def99f8c33835c6505a5692fc00c68d42d76fe3525f0d7e13595aa02bfd0f2", [], Panics::Never),
    ax!("ksn.thr.unlock", [], Ty::Unit, "b918b158ad8fd54c830fd63e62157ac478dd7e5ae14a75cfe92b91f7112ac4b4", [], Panics::Never),
    ax!("ksn.thr.minit", [P], Ty::Unit, "fd8131af4e98de443f5dcc8f69e0326be6efe426b94ab0628d57474b2205634e", [], Panics::Never),
    ax!("ksn.thr.mlock", [P], Ty::Unit, "81656f036922849541cf3d39d7d418152852aadc4bbddab012715ae2b1eca033", [], LOCK_DEADLOCK),
    ax!("ksn.thr.munlock", [P], Ty::Unit, "453d7b6f15df55142849ef4cfca999896bdcaef9fda64411c3f5927162b78117", [], Panics::Never),
    ax!("ksn.thr.rwrd", [P], Ty::Unit, "affbe5904aa23ee6e3fae685dfa420671c254e1fcdd3335dede6c95db4fbba83", [], LOCK_DEADLOCK),
    ax!("ksn.thr.rwwr", [P], Ty::Unit, "7f50584d18398e1ab96573bd1f99b04095271083eb1c49214092164d4edd26f3", [], LOCK_DEADLOCK),
    ax!("ksn.thr.rwunlock", [P], Ty::Unit, "ed6368ee4e9dc529b7dd38726d842e03ef49117a0431eccfcb059b52141b2e46", [], Panics::Never),
    ax!("ksn.chan.rt.init", [P], Ty::Unit, "d9b615f60687398dc6d761b9ff204cac892da4c566af63b7b22e33959064d6cc", [], Panics::Never),
    ax!("ksn.chan.rt.lock", [P], Ty::Unit, "d443442f2888e8470743f9ab320bc5f9311533d5df631119e1bb489e2f50c91d", [], Panics::Never),
    ax!("ksn.chan.rt.unlock", [P], Ty::Unit, "8dad599b26e7ce622d84902bdea0eba48df6eb5320d0d259084e83994a7fbe8b", [], Panics::Never),
    ax!("ksn.chan.rt.unlock1", [P], Ty::Unit, "a159532e4710433fc930a0b30577ddf2165ee780abd6d81ff98199622283420f", [], Panics::Never),
    ax!("ksn.chan.rt.unlockall", [P], Ty::Unit, "dc8da37cfc4870280e961bf0d3a47aeeac0a4f759d4cf77a2f8d867a07595603", [], Panics::Never),
    ax!("ksn.chan.rt.unlockrecv", [P], Ty::Unit, "4e032d6f829b19c349469cbc5d22e54566a3c678169cbd04181d5f875b5de5a4", [], Panics::Never),
    ax!("ksn.chan.rt.st8", [P, U], Ty::Unit, "c4e1e09de01feb31f501bc7325f31e14ae32b39b433f9c1375bcf36e15c43ece", [], Panics::Never),
    ax!("ksn.chan.rt.st16", [P, U], Ty::Unit, "4b9f30ab64b38ed9002a8262210219627027f215398fcb5f0714111e135dc952", [], Panics::Never),
    ax!("ksn.chan.rt.st32", [P, U], Ty::Unit, "82bb6b1ead25d26f7ee30b89957cf7e251de9a6c3426649b29e4c39fe9f7b613", [], Panics::Never),
    ax!("ksn.chan.rt.st40", [P, U], Ty::Unit, "f685211be9ac1195a350e66aa41be3ea772596f489fbb5070ab79bd0ca4bec88", [], Panics::Never),
    ax!("ksn.chan.grow", [P, U], Ty::Unit, "b26182e90ddc10615d852948461abee87dadbb54d2271b4b5a91131e0e6dee80", [crate::effects::ALLOC], Panics::Never),
    ax!("ksn.chan.free", [P], Ty::Unit, "66d74dcaf04f9c2a020cb5d3d3767f43bfe840f319ef8dc70c914201838bf1d7", [], Panics::Never),
    ax!("ksn.atm.load.u8", [P], Ty::U8, "3b00b554b702ead764b0de78ea90ad436291224542fd2da96f4b53aa5fb1c068", [], Panics::Never),
    ax!("ksn.atm.load.u64", [P], Ty::U64, "17315358f6217661cbc05f832304302416cfcf1d39ef4eb491c72c44991fd274", [], Panics::Never),
    ax!("ksn.atm.load.usize", [P], U, "5ce0ed9232c9ac5964a3df94d7ffcb7fdfe48007e4599bd7e3f64be050fe38ae", [], Panics::Never),
    ax!("ksn.atm.store.u8", [P, Ty::U8], Ty::Unit, "922c2a4bfd983a97811c9c4df7c79c564d0721b1fb44cf0d6e87c694fce17653", [], Panics::Never),
    ax!("ksn.atm.store.u64", [P, Ty::U64], Ty::Unit, "e7e1c32e24fbf2f6258e530c4a6324b2418010d5d7a3068ce8f5b40a1bf7db55", [], Panics::Never),
    ax!("ksn.atm.store.usize", [P, U], Ty::Unit, "839c734098dfcf3a46007f8f8ccea2ee19a59a31af1771d30be53fb2b859e212", [], Panics::Never),
    ax!("ksn.atm.swap.u8", [P, Ty::U8], Ty::U8, "3d7657c2e77efa8e63900b0af15351e85ee194b7e9c5baa58262755fb7742f77", [], Panics::Never),
    ax!("ksn.atm.swap.u64", [P, Ty::U64], Ty::U64, "83e08cef5d605315d8dae3dfad0a604fdca1685a4ac1f2e99bea7f6fafe76aa7", [], Panics::Never),
    ax!("ksn.atm.swap.usize", [P, U], U, "98333909db690f8e94587621bd5fd98e80c1a9f3f695272548013adea06673bb", [], Panics::Never),
    ax!("ksn.atm.add.u8", [P, Ty::U8], Ty::U8, "55f4a9f1bb72bcdd1d17cb00f6856bab1a44d2cb4b0a6c04d7d76f40bb240af0", [], Panics::Never),
    ax!("ksn.atm.add.u64", [P, Ty::U64], Ty::U64, "de109a8176ab803b316496d8634f71954062cb6ab7d8793de713016bb022c034", [], Panics::Never),
    ax!("ksn.atm.add.usize", [P, U], U, "a95b5c9a244049a8ebed510e80799834664b5fa055be93f54a0c00dd93cb6479", [], Panics::Never),
    ax!("ksn.atm.cas.u8", [P, Ty::U8, Ty::U8], Ty::U8, "262892a643a5c6b3ce59e9ada7e9d53ca820e26a380262d7133880abeb090d20", [], Panics::Never),
    ax!("ksn.atm.cas.u64", [P, Ty::U64, Ty::U64], Ty::U64, "d7724d76494af82db07ef7dca46cc59cc891902bc4dbb2e0d7789a7019daa7a1", [], Panics::Never),
    ax!("ksn.atm.cas.usize", [P, U, U], U, "4cbb1a230d8bae7eabb7593213916fe0b3219c28063340c78019e9fab05d725a", [], Panics::Never),
];

/// 呼び出し元に uses の包含を求めない行と、その前提 (証明書に名前で載せる。F3d)。表に無い鍵は普通に照らす。
pub const USES_PREMISE: &[(&str, &str)] = &[(
    "ksn.chan.grow",
    "通路の伸長は std.sync.channel (uses [alloc]) で受けた割り当て器を使う。std.sync.Sender.send の宣言 (uses [thread]) は alloc を申告しない",
)];

/// 版 2 で `state` を求める行 (段 2a の EF3。細分化 5.4: Atomic の操作・ロック・通路の送受が共有の可変状態の操作)。
/// 解放・初期化・通路の中の書き込みと伸長・free は、ロックの中で行うか後始末なので葉を足さない。
const STATE_V2: &[&str] = &["ksn.thr.mlock", "ksn.thr.rwrd", "ksn.thr.rwwr", "ksn.chan.rt.lock"];

/// 公理の行の uses の、効果の表の版 `ver` の列。版 1 は表の `uses` そのもの。版 2 は `ksn.atm.*` とロック・通路の
/// 取得の行が `state`、ほかは版 1 の名前をそのまま (alloc・thread は版 2 でも葉)。既定にするのは EF4。
pub fn uses_at(a: &Axiom, ver: u32) -> Vec<&'static str> {
    if ver >= 2 && (a.key.starts_with("ksn.atm.") || STATE_V2.contains(&a.key)) {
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
pub(crate) fn stamp(mut f: Func) -> Func {
    let a = lookup(&f.key).unwrap_or_else(|| panic!("公理の表に {} が無い (kir_axioms.rs)", f.key));
    f.uses = a.uses.iter().map(|s| s.to_string()).collect();
    f.may_panic = a.panics != Panics::Never;
    f
}

/// 本体の hash: `print_func` の見出しの行 (uses・panics・origin を書く) を除いた文面の SHA-256。
pub fn body_hash(f: &Func) -> String {
    use sha2::{Digest, Sha256};
    let text = crate::kir::print_func(f);
    let body = text.split_once('\n').map(|(_, b)| b).unwrap_or("");
    Sha256::digest(body.as_bytes()).iter().map(|b| format!("{:02x}", b)).collect()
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
}
