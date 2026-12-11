//! KIR の参照実行器 (設計_KIR.md 5 章 段階 1 の「素朴なインタプリタ」)。
//!
//! 目的は、木走査インタプリタ (`interp.rs`) と出力・終了コード・panic の文言が一致することを確かめる基準を作ること。
//! 速さは求めない。呼び出しは明示的なフレーム列で持ち、Rust の再帰を使わない。深さの上限は木走査と同じ `MAX_DEPTH` (終了コード 102)。
//! 浮動小数と 128 ビット整数の規則は `kir_scalar.rs` にある。

use std::collections::{BTreeMap, HashMap};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

use crate::natives::{py_float, py_float32};
use crate::natives::io_kind_name;
use crate::kir::{opt_slot_bits, FsK, NetK, payload_bits, payload_of, size_of, AggDef, AggKind, Aop, BoolOp, Field, Func, Mode, Module, Op, Pay, Term, Ty, PAY_MASK, TAG_BIT, VId};
use crate::kir_scalar;

mod co;

// Option / Result の値の語 (設計_KIR.md 11.1)。タグは bit 64、ペイロードの語は下位 64 ビット。
// 語の意味はペイロードの型で決まる: スカラーは値そのもの、集成体は置き場の添字、入れ子の Option / Result は
// 全体の値 (i128) を入れた 16 バイトの項目の添字 (置き場の項目として持つ)。

/// 型 `t` の値が置き場の項目を参照するか (集成体、または入れ子の Option / Result を含む)。
pub(crate) fn has_heap(t: Ty) -> bool {
    match t {
        Ty::Agg(_) => true,
        Ty::Opt(p) => pay_has_heap(p),
        Ty::Res(a, e) => pay_has_heap(a) || pay_has_heap(e),
        _ => false,
    }
}

/// ペイロードの語が置き場の項目の添字になるか (集成体、または入れ子の Option / Result は項目を持つ)。
fn pay_has_heap(p: Pay) -> bool {
    matches!(p.ty(), Ty::Agg(_) | Ty::Opt(_) | Ty::Res(..))
}

/// ペイロードの語を作る。`v` は型 `p` の値 (`Some(a)` などの被演算子)。入れ子の値は置き場に項目を積む。
pub(crate) fn pay_word(p: Pay, v: i128, heap: &mut Vec<Vec<u8>>) -> i128 {
    match p.ty() {
        Ty::Agg(_) => v,
        Ty::Opt(_) | Ty::Res(..) => {
            heap.push(v.to_le_bytes().to_vec());
            (heap.len() - 1) as i128
        }
        _ => payload_bits(v),
    }
}

/// ペイロードの語 `w` (型 `t` の値) を読み直す。入れ子の項目が無い (タグが別の腕の値を読んだ) ときは 0。
pub(crate) fn pay_read(t: Ty, w: i128, heap: &[Vec<u8>]) -> i128 {
    match t {
        Ty::Agg(_) => w,
        Ty::Opt(_) | Ty::Res(..) => match heap.get(w as usize) {
            Some(b) if b.len() == 16 => i128::from_le_bytes(b[..].try_into().expect("16 バイト")),
            _ => 0,
        },
        _ => payload_of(t, w),
    }
}

/// ホストのソケット (記述子表の値)。
enum NetSock {
    Listener(TcpListener),
    Stream(TcpStream),
    Udp(UdpSocket),
}

/// R5: `key` が port なら listen 中の TCP、65536 + port なら bind した UDP のソケットが、その口で 127.0.0.1 から届くか
/// (`NetK::OwnPort`。VM も同じ判定)。TCP と UDP の口は別の空間で、127.0.0.1 か全アドレス以外に bind した口へは
/// 127.0.0.1 の接続が届かず同じ番号を別のプロセスが持てるので、プロトコルと bind 先も見る。
pub(crate) fn own_port_of(listener: Option<&TcpListener>, udp: Option<&UdpSocket>, key: i128) -> bool {
    let a = if key > 65535 { udp.map(|u| u.local_addr()) } else { listener.map(|l| l.local_addr()) };
    let port = if key > 65535 { key - 65536 } else { key };
    let reach = |ip: std::net::IpAddr| match ip {
        std::net::IpAddr::V4(v) => v == std::net::Ipv4Addr::LOCALHOST || v.is_unspecified(),
        std::net::IpAddr::V6(v) => v.is_unspecified() || v.to_ipv4_mapped() == Some(std::net::Ipv4Addr::LOCALHOST),
    };
    port > 0 && matches!(a, Some(Ok(x)) if x.port() as i128 == port && reach(x.ip()))
}

fn own_port(s: &NetSock, port: i128) -> bool {
    match s {
        NetSock::Listener(l) => own_port_of(Some(l), None, port),
        NetSock::Udp(u) => own_port_of(None, Some(u), port),
        NetSock::Stream(_) => false,
    }
}

/// fat (`{ptr, len}`) の置き場の添字 `h` から ptr と len を取る (項目が無い・短いのは壊れた KIR なので `Err`)。
fn fat_parts(heap: &[Vec<u8>], h: usize) -> Result<(i128, usize), String> {
    match heap.get(h) {
        Some(b) if b.len() >= 16 => Ok((i64::from_le_bytes(b[0..8].try_into().map_err(|_| "fat の ptr")?) as i128, u64::from_le_bytes(b[8..16].try_into().map_err(|_| "fat の len")?) as usize)),
        _ => Err(format!("fat の項目 {} がない・短い", h)),
    }
}

/// fat (`&str`) の置き場の添字 `h` が指す文字列を読む (UTF-8 でなければ空)。
fn fat_text(bm: &ByteMem, heap: &[Vec<u8>], h: usize) -> Result<String, String> {
    let (ptr, len) = fat_parts(heap, h)?;
    let bytes = if len == 0 { vec![] } else { bm.read_bytes(ptr, len)? };
    Ok(String::from_utf8(bytes).unwrap_or_default())
}

/// `std.net` の記述子を割り当てる (ソケット表と共に、呼び出しの間だけ生きる)。
fn alloc_next_fd(next: &mut i128) -> i128 {
    let fd = *next;
    *next += 1;
    fd
}

/// ディレクトリのエントリのファイル名をバイト列にする。Unix は生バイト、
/// Windows は UTF-8 のみ扱え、非 UTF-8 なら呼び出し側で `InvalidInput` にするため `None` を返す。
pub(crate) fn dir_entry_name(ent: &std::fs::DirEntry) -> Option<Vec<u8>> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Some(ent.file_name().as_bytes().to_vec())
    }
    #[cfg(windows)]
    {
        ent.file_name().to_str().map(|s| s.as_bytes().to_vec())
    }
}

/// 呼び出し先が作った置き場の項目 (添字 `base` 以上) を、呼び出し元に残す形へ写す。`base` より前は呼び出し元のものなので、そのまま使う。
/// `blobs` は添字 `base` から始まる項目、`out` は戻った後の置き場に積む項目。戻り値は新しい添字。
pub(crate) fn relocate(t: Ty, v: i128, blobs: &[Vec<u8>], base: usize, out: &mut Vec<Vec<u8>>) -> i128 {
    match t {
        Ty::Agg(_) => place(v as usize, blobs, base, out),
        Ty::Opt(p) => {
            if v & TAG_BIT == 0 {
                v
            } else {
                TAG_BIT | relocate_word(p.ty(), v & PAY_MASK, blobs, base, out)
            }
        }
        Ty::Res(a, e) => {
            let pt = if v & TAG_BIT != 0 { e.ty() } else { a.ty() };
            (v & TAG_BIT) | relocate_word(pt, v & PAY_MASK, blobs, base, out)
        }
        _ => v,
    }
}

fn relocate_word(t: Ty, w: i128, blobs: &[Vec<u8>], base: usize, out: &mut Vec<Vec<u8>>) -> i128 {
    match t {
        Ty::Agg(_) => place(w as usize, blobs, base, out),
        Ty::Opt(_) | Ty::Res(..) => {
            if (w as usize) < base {
                return w;
            }
            // 項目が無い・16 バイトでない (壊れた KIR) ときは語をそのまま残す (後の読みが `Err` にする)。
            let Some(inner) = blobs.get(w as usize - base).and_then(|b| <[u8; 16]>::try_from(&b[..]).ok()).map(i128::from_le_bytes) else {
                return w;
            };
            let moved = relocate(t, inner, blobs, base, out);
            out.push(moved.to_le_bytes().to_vec());
            (base + out.len() - 1) as i128
        }
        _ => w,
    }
}

fn place(idx: usize, blobs: &[Vec<u8>], base: usize, out: &mut Vec<Vec<u8>>) -> i128 {
    if idx < base {
        return idx as i128;
    }
    let Some(b) = blobs.get(idx - base) else {
        return idx as i128;
    };
    out.push(b.clone());
    (base + out.len() - 1) as i128
}

/// 呼び出し深さの上限 (4 つの実行系すべての唯一の定義: 木走査 `interp.rs`・VM `vm/run.rs`・この参照実行器・LLVM `kir_llvm.rs`)。
/// 値の根拠: ネイティブの 1 回の呼び出しの枠は、`selfhost/` の再帰下降 (`k.parse.expr.unary` 3.4 KiB、`k.types.infer.expr` 3.5〜4.4 KiB、
/// `k.resolve.parse_file` 4.3〜4.7 KiB が最大) でも 5 KiB 未満。枠の上限を 8 KiB と見て 100000 × 8 KiB = 約 800 MiB を
/// ネイティブのスレッドのスタック (`NATIVE_STACK_BYTES` = 1 GiB) に収める。
pub const MAX_DEPTH: usize = 100_000;
/// モジュールの深さの上限 (`Module::depth`。0 は既定の `MAX_DEPTH`)。
pub fn depth_limit(module_depth: u64) -> usize {
    if module_depth == 0 {
        MAX_DEPTH
    } else {
        module_depth as usize
    }
}
/// 入口の `depth M` に書ける最大値 (E4015)。
pub const MAX_DEPTH_LIMIT: usize = 10_000_000;

#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// 正常終了。値は型に応じた符号化 (整数はその値、`u128` はビットパターン、浮動小数はビット列、bool は 0 / 1、unit は 0、Option / Result はタグ bit とペイロード。`show_value` で読む)。
    Value(i128),
    /// 実行時 panic (文言は木走査と同じ)。
    Panic(String),
    /// 文言を `eprint` で書き終えた panic の終わり (終了コード 101。文言は出さない)。
    Abort,
    /// `std.process.exit` で終わる (終了コードは引数の値)。
    Exit(i32),
    /// 呼び出し深さの超過 (木走査と同じく終了コード 102)。
    StackOverflow,
}

struct Frame {
    f: usize,
    blk: usize,
    /// 次に実行する命令の番号。
    ip: usize,
    vals: Vec<i128>,
    /// 値が定義済みか (ブロック引数・命令の結果が書かれたら立つ)。定義が使用を支配しない KIR を、未定義の読みとして捕まえる (設計_KIR.md 17.9)。
    defd: Vec<bool>,
    /// 呼び出し元で結果を受ける値番号。
    dst: Option<VId>,
    /// この呼び出しが始まったときの集成体の置き場の長さ (戻るときにここまで切り詰める)。
    hbase: usize,
    /// この関数の `frame.bytes` で確保した領域の先頭。関数が戻るときに解放する。
    allocs: Vec<i128>,
    /// この呼び出しが始まったときのバイト記憶の大きさ。これ以降に確保された領域が、この呼び出しの確保 (漏れの検査の対象)。
    mem_base: usize,
}

/// 未初期化の領域のバイト (読むと内部エラー。`check_leaks` の語の走査がアドレスと取り違えない値)。
const POISON: u8 = 0xA5;

/// アドレスの基準値 (0 は null として空けておく)。
const BASE: i128 = 0x1000;

/// 仮想のバイト記憶: `ptr` が指す領域 (ヒープ・フレームの領域・静的な領域)。
/// `clif` と同じく {ptr, len, cap} の実メモリを、バイト列の上で表す。集成体の置き場 (`heap`) とは別。
/// 解放済みの領域は再利用しない (誤用の検出を優先する)。生存する領域は `live` で、静的な領域は `pinned` で区別する。
struct ByteMem {
    mem: Vec<u8>,
    /// `mem` の各バイトが書かれたか。`heap.alloc` / `heap.realloc` の新しい領域は未初期化 (毒の値 `POISON` を入れ、読むと内部エラー)。
    /// `frame.bytes` / `alloca` は機械語が 0 で埋めるので、書かれた扱い (0)。
    init: Vec<bool>,
    /// 先頭アドレス → 領域。
    blocks: BTreeMap<i128, Blk>,
    /// `Option` / `Result` の枠の幅 (`size_of`) を決めるための集成体表。
    aggs: Vec<crate::kir::AggDef>,
    /// 入口の `heap M` (0 は上限なし) と、`HeapAllocL` / `HeapReallocL` が数えた生きた要求バイトの合計。
    heap_max: u64,
    heap_used: u64,
    /// const の評価の確保量の上限 (累計の要求バイト。0 は上限なし)・累計・超えたか。超えたら実行ループが `ALLOC_LIMIT_ERR` で止める。
    alloc_cap: u64,
    alloc_total: u64,
    over: bool,
}

struct Blk {
    off: usize,
    size: usize,
    live: bool,
    pinned: bool,
    /// `heap M` に数えた要求バイト (数えていない領域は 0)。解放で `heap_used` から引く。
    counted: u64,
}

impl ByteMem {
    fn new() -> ByteMem {
        ByteMem { mem: vec![], init: vec![], blocks: BTreeMap::new(), aggs: vec![], heap_max: 0, heap_used: 0, alloc_cap: 0, alloc_total: 0, over: false }
    }

    /// 新しい領域 (`malloc` と同じく未初期化。読むまでに書かれていなければ内部エラー)。
    fn alloc(&mut self, size: usize, pinned: bool) -> i128 {
        self.alloc_total = self.alloc_total.saturating_add(size as u64);
        if self.alloc_cap > 0 && self.alloc_total > self.alloc_cap {
            self.over = true;
        }
        // 上限を超えたら実メモリを増やさない (次の手で実行ループが止める)。
        let size = if self.over { 1 } else { size };
        let off = self.mem.len();
        self.mem.resize(off + size.max(1), POISON);
        self.init.resize(off + size.max(1), false);
        let addr = BASE + off as i128;
        self.blocks.insert(addr, Blk { off, size, live: true, pinned, counted: 0 });
        addr
    }

    /// 0 で埋めた新しい領域 (`frame.bytes` / `alloca`。機械語は先頭で 0 埋めする)。
    fn alloc_zeroed(&mut self, size: usize) -> i128 {
        let a = self.alloc(size, false);
        let at = self.locate(a, 0).expect("確保したばかり");
        for k in at..at + size.max(1) {
            self.mem[k] = 0;
            self.init[k] = true;
        }
        a
    }

    /// `addr` から `n` バイトが生存する領域の内側にあるとき、`mem` 上の位置を返す。
    fn locate(&self, addr: i128, n: usize) -> Result<usize, String> {
        // 文言は VM (`vm/run.rs` の `addr` / `bad_addr`) と同じ (実行の入口が `MEM_FAULT_PREFIXES` で始まる `Err` を panic (101) にする)。
        let bad = || {
            if addr < BASE {
                format!("不正なメモリアクセス {:#x} ({} バイト): 解放済みの値の可能性 (use after free)", addr, n)
            } else {
                format!("不正なメモリアクセス {:#x} ({} バイト)", addr, n)
            }
        };
        let (&start, b) = self.blocks.range(..=addr).next_back().ok_or_else(bad)?;
        if addr + n as i128 > start + b.size as i128 {
            return Err(bad());
        }
        if !b.live {
            return Err(format!("use after free: 解放済みの領域を読み書きした {:#x} ({} バイト)", addr, n));
        }
        Ok(b.off + (addr - start) as usize)
    }

    fn read(&self, addr: i128, ty: Ty) -> Result<i128, String> {
        let n = width(&self.aggs, ty);
        if n > 16 {
            return Err(format!("{} バイト幅の値は集成体として読む", n));
        }
        let at = self.locate(addr, n)?;
        if self.init[at..at + n].iter().any(|b| !b) {
            return Err(format!("未初期化の領域を読んだ {:#x} ({} バイト)", addr, n));
        }
        let mut buf = [0u8; 16];
        buf[..n].copy_from_slice(&self.mem[at..at + n]);
        let u = u128::from_le_bytes(buf) as i128;
        Ok(match ty {
            Ty::Bool => (u != 0) as i128,
            Ty::Ptr(_) | Ty::FnPtr(_) => u,
            // `Option` / `Result` はタグのビットが 64 ビット目以降にもありうるので `wrap` しない。
            Ty::Opt(_) | Ty::Res(..) => u,
            _ => ty.wrap(u),
        })
    }

    fn write(&mut self, addr: i128, ty: Ty, v: i128) -> Result<(), String> {
        let n = width(&self.aggs, ty);
        if n > 16 {
            return Err(format!("{} バイト幅の値は集成体として書く", n));
        }
        let at = self.locate(addr, n)?;
        let bytes = (v as u128).to_le_bytes();
        self.mem[at..at + n].copy_from_slice(&bytes[..n]);
        self.init[at..at + n].iter_mut().for_each(|b| *b = true);
        Ok(())
    }

    /// `addr` から `n` バイトをそのまま読む (集成体の読み出し用)。
    fn read_bytes(&self, addr: i128, n: usize) -> Result<Vec<u8>, String> {
        let at = self.locate(addr, n)?;
        Ok(self.mem[at..at + n].to_vec())
    }

    fn write_bytes(&mut self, addr: i128, bytes: &[u8]) -> Result<(), String> {
        let at = self.locate(addr, bytes.len())?;
        self.mem[at..at + bytes.len()].copy_from_slice(bytes);
        self.init[at..at + bytes.len()].iter_mut().for_each(|b| *b = true);
        Ok(())
    }

    /// 解放 (`null` は何もしない)。二重解放や静的領域の解放は誤用として `Err` にする。
    fn free(&mut self, addr: i128) -> Result<(), String> {
        if addr == 0 {
            return Ok(());
        }
        match self.blocks.get_mut(&addr) {
            Some(b) if b.live && !b.pinned => {
                b.live = false;
                self.heap_used = self.heap_used.saturating_sub(std::mem::take(&mut b.counted));
                Ok(())
            }
            _ => Err(format!("不正な解放 {:#x}", addr)),
        }
    }

    /// `old` の内容を先頭から複写した、新しい大きさ `size` の領域を作って旧い領域を解放する (`old` が 0 なら確保だけ)。
    fn realloc(&mut self, old: i128, size: usize) -> Result<i128, String> {
        if old == 0 {
            return Ok(self.alloc(size, false));
        }
        let old_size = match self.blocks.get(&old) {
            Some(b) if b.live && !b.pinned => b.size,
            _ => return Err(format!("不正な再確保 {:#x}", old)),
        };
        let n = old_size.min(size);
        let src = self.locate(old, n)?;
        let bytes: Vec<u8> = self.mem[src..src + n].to_vec();
        let flags: Vec<bool> = self.init[src..src + n].to_vec();
        let new = self.alloc(size, false);
        // 旧い領域の書かれたバイトだけを引き継ぐ (増えた部分は未初期化のまま)。
        let dst = self.locate(new, n)?;
        self.mem[dst..dst + n].copy_from_slice(&bytes);
        self.init[dst..dst + n].copy_from_slice(&flags);
        self.free(old)?;
        Ok(new)
    }

    /// `heap M` に数える確保。合計が上限を超えるなら確保せず 0 (null)。
    fn alloc_lim(&mut self, size: usize) -> i128 {
        let n = size.max(1) as u64;
        if self.heap_max == 0 {
            return self.alloc(size, false);
        }
        if self.heap_used.checked_add(n).map_or(true, |t| t > self.heap_max) {
            return 0;
        }
        let a = self.alloc(size, false);
        self.heap_used += n;
        self.blocks.get_mut(&a).expect("確保したばかり").counted = n;
        a
    }

    /// `heap M` に数える再確保。超えるなら 0 を返し、旧い領域はそのまま生きる。
    fn realloc_lim(&mut self, old: i128, size: usize) -> Result<i128, String> {
        if old == 0 {
            return Ok(self.alloc_lim(size));
        }
        if self.heap_max == 0 {
            return self.realloc(old, size);
        }
        let n = size.max(1) as u64;
        let c = self.blocks.get(&old).filter(|b| b.live && !b.pinned).map_or(0, |b| b.counted);
        if self.heap_used.saturating_sub(c).checked_add(n).map_or(true, |t| t > self.heap_max) {
            return Ok(0);
        }
        let new = self.realloc(old, size)?;
        self.heap_used += n;
        self.blocks.get_mut(&new).expect("確保したばかり").counted = n;
        Ok(new)
    }

    /// フレームの終わりの解放 (誤用の検査は行わない: 戻り値に含まれない領域だけが対象)。
    fn release(&mut self, addr: i128) {
        if let Some(b) = self.blocks.get_mut(&addr) {
            b.live = false;
        }
    }

    /// 関数の終わりの漏れの検査: この呼び出し (`base` 以降の確保) が作った領域のうち、まだ生きていて、
    /// 戻り値・呼び出し前から生きている領域のどちらからも指されていないものがあれば `Err`。
    /// 指しているかは、8 バイト境界の語が領域の先頭アドレスと等しいかで見る (戻り値は `roots` の語と `blobs` の中身)。
    fn check_leaks(&self, base: usize, roots: &[i128], blobs: &[Vec<u8>]) -> Result<(), String> {
        let cand: std::collections::BTreeSet<i128> =
            self.blocks.range(BASE + base as i128..).filter(|(_, b)| b.live && !b.pinned && b.off >= base).map(|(a, _)| *a).collect();
        if cand.is_empty() {
            return Ok(());
        }
        let mut reached: std::collections::BTreeSet<i128> = std::collections::BTreeSet::new();
        let mut work: Vec<i128> = vec![];
        let see = |w: i128, reached: &mut std::collections::BTreeSet<i128>, work: &mut Vec<i128>| {
            if cand.contains(&w) && reached.insert(w) {
                work.push(w);
            }
        };
        for r in roots {
            see(*r, &mut reached, &mut work);
        }
        for blob in blobs {
            for ch in blob.chunks_exact(8) {
                see(u64::from_le_bytes(ch.try_into().expect("8 バイト")) as i128, &mut reached, &mut work);
            }
        }
        // 呼び出し前から生きている領域 (呼び出し元のヘッダ・バッファ) の中の語。
        // 大域領域 (`global.bytes`、pinned) は、いつ作られていても根に数える (スレッドの結果の置き場など。設計_KIR.md 22 章)。
        for b in self.blocks.values().filter(|b| b.live && (b.pinned || b.off < base)) {
            for ch in self.mem[b.off..b.off + b.size].chunks_exact(8) {
                see(u64::from_le_bytes(ch.try_into().expect("8 バイト")) as i128, &mut reached, &mut work);
            }
        }
        while let Some(a) = work.pop() {
            let b = &self.blocks[&a];
            for ch in self.mem[b.off..b.off + b.size].chunks_exact(8) {
                see(u64::from_le_bytes(ch.try_into().expect("8 バイト")) as i128, &mut reached, &mut work);
            }
        }
        let leaked = cand.len() - reached.len();
        if leaked > 0 {
            return Err(format!("{} 個の領域が解放されず、戻り値からも指されていない", leaked));
        }
        Ok(())
    }

    /// 生存する (解放されていない、静的でない) 領域の数。
    /// 大域領域 (`static` の Mutex の値など、プログラムの間ずっと生きる) から辿れる領域は漏れに数えない (ネイティブでも同じく終了まで持つ)。
    fn leaks(&self) -> usize {
        let mut reached: std::collections::BTreeSet<i128> = std::collections::BTreeSet::new();
        let mut work: Vec<i128> = vec![];
        let mut see = |w: i128, reached: &mut std::collections::BTreeSet<i128>, work: &mut Vec<i128>| {
            if self.blocks.get(&w).is_some_and(|b| b.live && !b.pinned) && reached.insert(w) {
                work.push(w);
            }
        };
        for b in self.blocks.values().filter(|b| b.live && b.pinned) {
            for ch in self.mem[b.off..b.off + b.size].chunks_exact(8) {
                see(u64::from_le_bytes(ch.try_into().expect("8 バイト")) as i128, &mut reached, &mut work);
            }
        }
        while let Some(a) = work.pop() {
            let b = &self.blocks[&a];
            for ch in self.mem[b.off..b.off + b.size].chunks_exact(8) {
                see(u64::from_le_bytes(ch.try_into().expect("8 バイト")) as i128, &mut reached, &mut work);
            }
        }
        self.blocks.values().filter(|b| b.live && !b.pinned).count() - reached.len()
    }
}

/// バイト記憶の 1 語の幅 (バイト)。`unit` は持たない (verify が拒む)。
fn width(aggs: &[crate::kir::AggDef], ty: Ty) -> usize {
    match ty {
        Ty::Bool => 1,
        Ty::Ptr(_) | Ty::FnPtr(_) => 8,
        // `Option` / `Result` は枠の幅 (`size_of`: 8 の倍数に広げたもの)。タグのビットを含む。
        Ty::Opt(_) | Ty::Res(..) => crate::kir::size_of(aggs, ty) as usize,
        t => (t.bits() / 8) as usize,
    }
}

/// 集成体の値の読み出し: `t` の値を、バイト列 `buf` の `off` から取る (集成体は置き場に複製して、その添字を返す)。
pub(crate) fn read_scalar(buf: &[u8], off: usize, t: Ty) -> i128 {
    match t {
        Ty::Bool => (buf[off] != 0) as i128,
        Ty::Unit => 0,
        _ => {
            let n = size_of(&[], t) as usize;
            let mut raw = [0u8; 16];
            raw[..n].copy_from_slice(&buf[off..off + n]);
            t.wrap(u128::from_le_bytes(raw) as i128)
        }
    }
}

pub(crate) const DIV_ZERO: &str = "attempt to divide by zero";
pub(crate) const REM_ZERO: &str = "attempt to calculate the remainder with a divisor of zero";

/// `u128` の算術 (値はビットパターン)。
fn arith_u128(op: Aop, mode: Mode, x: u128, y: u128) -> Result<u128, String> {
    match mode {
        Mode::Wrap => Ok(match op {
            Aop::Add => x.wrapping_add(y),
            Aop::Sub => x.wrapping_sub(y),
            _ => x.wrapping_mul(y),
        }),
        Mode::Sat => Ok(match op {
            Aop::Add => x.saturating_add(y),
            Aop::Sub => x.saturating_sub(y),
            _ => x.saturating_mul(y),
        }),
        Mode::Trap => {
            if matches!(op, Aop::Div | Aop::Rem) && y == 0 {
                return Err(if op == Aop::Div { DIV_ZERO.to_string() } else { REM_ZERO.to_string() });
            }
            let r = match op {
                Aop::Add => x.checked_add(y),
                Aop::Sub => x.checked_sub(y),
                Aop::Mul => x.checked_mul(y),
                Aop::Div => x.checked_div(y),
                Aop::Rem => x.checked_rem(y),
            };
            r.ok_or_else(|| overflow_msg(op))
        }
    }
}

/// 値 `v` (型 `t`) を `size_of(t)` バイトのバイト列にする (VM・ネイティブと同じ配置)。
/// `Option` / `Result` は「枠 (`opt_slot_bits` ビット。ペイロードのビット列) + その上の 1 ビットのタグ (Some / Err = 1)」の整数を
/// 下位から並べたもの (LLVM の整数の並びと同じ)。集成体は置き場の項目の中身、入れ子の `Option` / `Result` はその整数のまま。
/// 置き場の添字が範囲外 (壊れた KIR) なら `Err`。
fn encode_val(aggs: &[AggDef], heap: &[Vec<u8>], t: Ty, v: i128) -> Result<Vec<u8>, String> {
    let n = size_of(aggs, t) as usize;
    let (tag, pay) = match t {
        Ty::Agg(_) => return heap.get(v as usize).cloned().ok_or_else(|| format!("集成体の項目 {} がない", v)),
        Ty::Opt(p) => (v & TAG_BIT != 0, p),
        Ty::Res(a, e) => {
            let err = v & TAG_BIT != 0;
            (err, if err { e } else { a })
        }
        _ => return Ok((v as u128).to_le_bytes()[..n.min(16)].to_vec()),
    };
    let mut out = vec![0u8; n];
    if matches!(t, Ty::Opt(_)) && !tag {
        return Ok(out);
    }
    let pb = encode_val(aggs, heap, pay.ty(), pay_read(pay.ty(), v & PAY_MASK, heap))?;
    let k = pb.len().min(n);
    out[..k].copy_from_slice(&pb[..k]);
    if tag {
        let bit = opt_slot_bits(aggs, t) as usize;
        *out.get_mut(bit / 8).ok_or("Option / Result のタグの位置が幅の外")? |= 1 << (bit % 8);
    }
    Ok(out)
}

/// `encode_val` の逆。`Option` の `None` は 0、集成体・入れ子のペイロードは新しい置き場の項目にして、その添字を語にする。
fn decode_val(aggs: &[AggDef], heap: &mut Vec<Vec<u8>>, t: Ty, b: &[u8]) -> Result<i128, String> {
    let n = size_of(aggs, t) as usize;
    if b.len() < n {
        return Err(format!("読むバイト列が短い ({} < {})", b.len(), n));
    }
    let b = &b[..n];
    let (tagged, ok_pay, err_pay) = match t {
        Ty::Agg(_) => {
            heap.push(b.to_vec());
            return Ok((heap.len() - 1) as i128);
        }
        Ty::Bool => return Ok((b[0] != 0) as i128),
        Ty::Unit => return Ok(0),
        Ty::Opt(p) => (false, p, p),
        Ty::Res(a, e) => (true, a, e),
        _ => {
            let mut raw = [0u8; 16];
            raw[..n.min(16)].copy_from_slice(&b[..n.min(16)]);
            return Ok(t.wrap(u128::from_le_bytes(raw) as i128));
        }
    };
    let bit = opt_slot_bits(aggs, t) as usize;
    let tag = b.get(bit / 8).ok_or("Option / Result のタグの位置が幅の外")? >> (bit % 8) & 1 != 0;
    if !tagged && !tag {
        return Ok(0);
    }
    let pay = if tagged && tag { err_pay } else { ok_pay };
    // ペイロードの語はタグより下のビットだけ (タグと同じバイトにある上のビットは落とす)。
    let mut pb = b[..(bit.div_ceil(8)).min(n)].to_vec();
    if bit % 8 != 0 {
        if let Some(l) = pb.last_mut() {
            *l &= (1u8 << (bit % 8)) - 1;
        }
    }
    pb.resize(size_of(aggs, pay.ty()) as usize, 0);
    let pv = decode_val(aggs, heap, pay.ty(), &pb)?;
    Ok((if tag { TAG_BIT } else { 0 }) | pay_word(pay, pv, heap))
}

/// 値 `v` (スカラー、または置き場の添字の集成体・`Option` / `Result`) を、バイト列 `buf` の `off` に書く。
pub(crate) fn write_val(buf: &mut [u8], off: usize, aggs: &[AggDef], t: Ty, v: i128, heap: &[Vec<u8>]) -> Result<(), String> {
    let bytes = encode_val(aggs, heap, t, v)?;
    buf.get_mut(off..off + bytes.len()).ok_or("書き先が幅の外")?.copy_from_slice(&bytes);
    Ok(())
}

/// `write_val` の逆: バイト列 `buf` の `off` から型 `t` の値を読む。
pub(crate) fn read_val(buf: &[u8], off: usize, aggs: &[AggDef], t: Ty, heap: &mut Vec<Vec<u8>>) -> Result<i128, String> {
    decode_val(aggs, heap, t, buf.get(off..).ok_or("読み元が幅の外")?)
}

/// 番地 `a` から型 `t` の値を読む (集成体・`Option` / `Result` は置き場に項目を積む)。
fn mem_load(bm: &ByteMem, heap: &mut Vec<Vec<u8>>, t: Ty, a: i128) -> Result<i128, String> {
    match t {
        Ty::Agg(_) | Ty::Opt(_) | Ty::Res(..) => {
            let bytes = bm.read_bytes(a, size_of(&bm.aggs, t) as usize)?;
            decode_val(&bm.aggs, heap, t, &bytes)
        }
        t => bm.read(a, t),
    }
}

/// 番地 `a` へ型 `t` の値 `v` を書く (`mem_load` の逆)。
fn mem_store(bm: &mut ByteMem, heap: &[Vec<u8>], t: Ty, a: i128, v: i128) -> Result<(), String> {
    match t {
        Ty::Agg(_) | Ty::Opt(_) | Ty::Res(..) => {
            let bytes = encode_val(&bm.aggs, heap, t, v)?;
            bm.write_bytes(a, &bytes)
        }
        t => bm.write(a, t, v),
    }
}

/// `write` の実体: プロセスの stdout (1) / stderr (2) へ全バイトを書く。stdout は書くたびに流す (panic や終了の前に順序が崩れない)。
pub(crate) fn write_fd(fd: i128, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    match fd {
        1 => {
            let mut o = std::io::stdout().lock();
            o.write_all(bytes)?;
            o.flush()
        }
        2 => std::io::stderr().lock().write_all(bytes),
        _ => Err(std::io::Error::from_raw_os_error(9)),
    }
}

/// `std.io.Error { kind, code }` の値を置き場に作り、その添字を返す (型表の `std.io.Error` と、その `kind` の列挙型を探す)。
pub(crate) fn io_error_value(aggs: &[AggDef], heap: &mut Vec<Vec<u8>>, kind: &str, code: i32) -> Result<i128, String> {
    let d = aggs.iter().find(|d| d.name == "std.io.Error").ok_or("型表に std.io.Error がない")?;
    let AggKind::Struct(fs) = &d.kind else { return Err("std.io.Error が構造体でない".into()) };
    let (Some(kf), Some(cf)) = (fs.iter().find(|f| f.name == "kind"), fs.iter().find(|f| f.name == "code")) else {
        return Err("std.io.Error に kind と code がない".into());
    };
    let Ty::Agg(ki) = kf.ty else { return Err("std.io.Error.kind が列挙型でない".into()) };
    let kd = &aggs[ki as usize];
    let AggKind::Enum(vs) = &kd.kind else { return Err("std.io.ErrorKind が列挙型でない".into()) };
    let vi = vs.iter().position(|v| v.name == kind).ok_or_else(|| format!("ErrorKind に {} がない", kind))?;
    let mut kb = vec![0u8; kd.size as usize];
    kb[0..4].copy_from_slice(&(vi as i32).to_le_bytes());
    let mut buf = vec![0u8; d.size as usize];
    buf[kf.off as usize..kf.off as usize + kb.len()].copy_from_slice(&kb);
    buf[cf.off as usize..cf.off as usize + 4].copy_from_slice(&code.to_le_bytes());
    heap.push(buf);
    Ok((heap.len() - 1) as i128)
}

/// `{ descriptor: i32 }` のソケット集成体を置き場に作り、その添字を返す。
/// `std.net.Error` (`{ code: i32 }`、4 バイト) の値。`code` は errno (取れなければ -1。木走査の `net_error` と同じ)。
/// 期限切れの OS 番号 (sysrt.c の `ETIMEDOUT` と同じ値。macOS は 60、それ以外の Unix は 110)。
#[cfg(target_os = "macos")]
const ETIMEDOUT_CODE: i32 = 60;
#[cfg(all(unix, not(target_os = "macos")))]
const ETIMEDOUT_CODE: i32 = 110;
#[cfg(not(unix))]
const ETIMEDOUT_CODE: i32 = 10060;

/// 期限つきの読み (`write_side` = false) か書き。`at` が無ければそのまま `f`。期限を過ぎていれば TimedOut。
/// 期限の中では、残りの時間を socket のタイムアウトに入れて待つ (待ちきれなければ TimedOut に直す)。
pub(crate) fn dl_call<T>(
    s: &mut TcpStream,
    at: Option<Instant>,
    write_side: bool,
    f: impl FnOnce(&mut TcpStream) -> std::io::Result<T>,
) -> std::io::Result<T> {
    let Some(at) = at else { return f(s) };
    let now = Instant::now();
    if now >= at {
        return Err(std::io::Error::from_raw_os_error(ETIMEDOUT_CODE));
    }
    if write_side {
        s.set_write_timeout(Some(at - now))?;
    } else {
        s.set_read_timeout(Some(at - now))?;
    }
    f(s).map_err(|e| {
        if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) {
            std::io::Error::from_raw_os_error(ETIMEDOUT_CODE)
        } else {
            e
        }
    })
}

/// 期限つきの受理: 非ブロッキングで待ち、期限までに来なければ ETIMEDOUT。
pub(crate) fn accept_until(l: &TcpListener, ms: u64) -> std::io::Result<TcpStream> {
    let end = Instant::now() + Duration::from_millis(ms);
    l.set_nonblocking(true)?;
    let out = loop {
        match l.accept() {
            Ok((st, _)) => {
                st.set_nonblocking(false)?;
                break Ok(st);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= end {
                    break Err(std::io::Error::from_raw_os_error(ETIMEDOUT_CODE));
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(e) => break Err(e),
        }
    };
    l.set_nonblocking(false)?;
    out
}

/// 期限つきの接続: 候補を順に試し、全体の期限内に繋がらなければ ETIMEDOUT。
pub(crate) fn connect_until(addr: &str, ms: u64) -> std::io::Result<TcpStream> {
    let end = Instant::now() + Duration::from_millis(ms);
    let mut last = std::io::Error::from_raw_os_error(ETIMEDOUT_CODE);
    for a in addr.to_socket_addrs()? {
        let now = Instant::now();
        if now >= end {
            break;
        }
        match TcpStream::connect_timeout(&a, end - now) {
            Ok(s) => return Ok(s),
            Err(e) => last = e,
        }
    }
    Err(last)
}

pub(crate) fn net_error_agg(heap: &mut Vec<Vec<u8>>, code: i32) -> Result<i128, String> {
    heap.push(code.to_le_bytes().to_vec());
    Ok((heap.len() - 1) as i128)
}

fn desc_agg(heap: &mut Vec<Vec<u8>>, fd: i128) -> Result<i128, String> {
    let mut buf = vec![0u8; 4];
    buf[0..4].copy_from_slice(&(fd as i32).to_le_bytes());
    heap.push(buf);
    Ok((heap.len() - 1) as i128)
}

/// 構造体・タプルのオフセット `off` のフィールドの型。
pub(crate) fn field_ty_at(d: &AggDef, off: u32) -> Option<Ty> {
    match &d.kind {
        AggKind::Struct(fs) | AggKind::Tuple(fs) => fs.iter().find(|f: &&Field| f.off == off).map(|f| f.ty),
        AggKind::Enum(_) | AggKind::Array(..) => None,
    }
}

pub(crate) fn overflow_msg(op: Aop) -> String {
    match op {
        Aop::Add => "attempt to add with overflow",
        Aop::Sub => "attempt to subtract with overflow",
        Aop::Mul => "attempt to multiply with overflow",
        Aop::Div => "attempt to divide with overflow",
        Aop::Rem => "attempt to calculate the remainder with overflow",
    }
    .to_string()
}

/// 整数の算術。結果は型の範囲内に収まる値か、panic の文言。
pub(crate) fn arith(op: Aop, mode: Mode, ty: Ty, x: i128, y: i128) -> Result<i128, String> {
    if ty == Ty::U128 {
        return arith_u128(op, mode, x as u128, y as u128).map(|v| v as i128);
    }
    if mode == Mode::Wrap {
        let r = match op {
            Aop::Add => x.wrapping_add(y),
            Aop::Sub => x.wrapping_sub(y),
            _ => x.wrapping_mul(y),
        };
        return Ok(ty.wrap(r));
    }
    if mode == Mode::Sat {
        // 16 ビット以下と i128 の両方を扱う。i128 の溢れは結果の符号で飽和する方向を決める (和と差は x の符号、積は符号の積)。
        let r = match op {
            Aop::Add => x.checked_add(y),
            Aop::Sub => x.checked_sub(y),
            _ => x.checked_mul(y),
        };
        let neg = match op {
            Aop::Add | Aop::Sub => x < 0,
            _ => (x < 0) != (y < 0),
        };
        return Ok(match r {
            Some(v) => v.clamp(ty.min(), ty.max()),
            None => {
                if neg {
                    ty.min()
                } else {
                    ty.max()
                }
            }
        });
    }
    if matches!(op, Aop::Div | Aop::Rem) && y == 0 {
        // 文言は木走査 (interp.rs の `int_arith`) と同じ定数を使う。
        return Err(if op == Aop::Div { DIV_ZERO.to_string() } else { REM_ZERO.to_string() });
    }
    let r = match op {
        Aop::Add => x.checked_add(y),
        Aop::Sub => x.checked_sub(y),
        Aop::Mul => x.checked_mul(y),
        Aop::Div => x.checked_div(y),
        Aop::Rem => checked_rem(ty, x, y),
    };
    match r {
        Some(v) if ty.in_range(v) => Ok(v),
        _ => Err(overflow_msg(op)),
    }
}

/// 整数の `checked_rem` (案 A)。符号付きの `MIN % -1` は割り算が溢れるので余りも `None`。
/// i128 の `checked_rem` はこの組を溢れとして返さないので、型の最小値で別に判定する。
fn checked_rem(ty: Ty, x: i128, y: i128) -> Option<i128> {
    if ty.signed() && y == -1 && x == ty.min() {
        return None;
    }
    x.checked_rem(y)
}

/// `checked_<op>` の結果 (`Option<P>` の符号化)。溢れと 0 除算は `None` (= 0)。
/// 符号付きの `MIN / -1` と `MIN % -1` は溢れで `None` (案 A。木走査 `interp.rs` と同じ)。
pub(crate) fn checked(op: Aop, t: crate::kir::Ty, x: i128, y: i128) -> i128 {
    let crate::kir::Ty::Opt(p) = t else { return 0 };
    let pt = p.ty();
    if matches!(op, Aop::Div | Aop::Rem) && y == 0 {
        return 0;
    }
    let r = match op {
        Aop::Add => x.checked_add(y),
        Aop::Sub => x.checked_sub(y),
        Aop::Mul => x.checked_mul(y),
        Aop::Div => x.checked_div(y),
        Aop::Rem => checked_rem(pt, x, y),
    };
    match r {
        Some(v) if v >= pt.min() && v <= pt.max() => TAG_BIT | payload_bits(v),
        _ => 0,
    }
}

/// `parse_decimal` の形: 任意の `-` (符号つきの型だけ) の後に 1 桁以上の ASCII 数字。
/// 先頭の 0 は "0" 1 文字のときだけ許す。`-0`・`+`・空白・非 ASCII の数字は拒む。
pub(crate) fn plain_decimal(bytes: &[u8], is_signed: bool) -> bool {
    let (neg, digits) = match bytes.first() {
        Some(b'-') if is_signed => (true, &bytes[1..]),
        _ => (false, bytes),
    };
    !digits.is_empty()
        && digits.iter().all(|c| c.is_ascii_digit())
        && (digits.len() == 1 || digits[0] != b'0')
        && !(neg && digits == b"0")
}

/// `core.num.<int>.from_str_radix` の参照実行器側の規則。
/// 戻り値: `(ret, lo, hi)`。`ret` は 0=成功、1=ParseIntError kind 0、2=kind 1。
/// `lo`/`hi` は成功時の 128 ビットの値の下位・上位 64 ビット。
/// 規則は `stage0/src/natives.rs` の `from_str_radix` / `parse` と同一。
pub(crate) fn parse_int(bytes: &[u8], radix: u32, bits: u32, is_signed: bool, strict: bool) -> (u8, u64, u64) {
    if strict && !plain_decimal(bytes, is_signed) {
        return (1, 0, 0);
    }
    if radix < 2 || radix > 36 {
        return (1, 0, 0);
    }
    if bytes.is_empty() {
        return (1, 0, 0);
    }
    let is_minus = bytes[0] == b'-';
    let is_plus = bytes[0] == b'+';
    if !is_signed && is_minus {
        return (1, 0, 0);
    }
    let start: usize = if is_minus || is_plus { 1 } else { 0 };
    if start == bytes.len() {
        return (1, 0, 0);
    }
    let mut v: u128 = 0;
    let lim: u128 = u128::MAX;
    let radix = radix as u128;
    for &c in &bytes[start..] {
        let c = c.to_ascii_lowercase();
        let d = if c >= b'0' && c <= b'9' {
            (c - b'0') as u128
        } else if c >= b'a' && c <= b'z' {
            (c - b'a' + 10) as u128
        } else {
            return (1, 0, 0);
        };
        if d >= radix {
            return (1, 0, 0);
        }
        if v > (lim - d) / radix {
            return (2, 0, 0); // 溢れは型の幅によらず種類 1
        }
        v = v * radix + d;
    }
    if is_signed {
        let half = 1u128 << (bits - 1);
        let bound = if is_minus { half } else { half - 1 };
        if v > bound {
            return (2, 0, 0);
        }
    } else if bits < 128 {
        let bound = (1u128 << bits) - 1;
        if v > bound {
            return (2, 0, 0);
        }
    }
    if is_minus && is_signed {
        v = v.wrapping_neg();
    }
    (0, v as u64, (v >> 64) as u64)
}

/// `extern` 宣言の C 関数をホストの呼び出し規約で呼ぶ (`ffi::call_generic` と同じ仕組み)。
/// 引数・戻り値はスカラー・ポインタに限る。
///
/// ポインタ引数は参照実行器の仮想アドレス (`BASE` 以上の小さな数) なので、そのままでは C が読めず落ちる。`bm` があれば、
/// 生きた領域を指す引数はその領域のホスト側の写しの番地に替えて呼び、戻ったら写しを領域へ書き戻す (C が呼びの後まで持つポインタは扱えない)。
/// 領域の外を指す値 (C が返したホストのポインタなど) はそのまま渡す。関数ポインタの引数 (コールバック) は未対応。
/// `bm` が `None` (VM の FFI) ではどちらも替えず、引数をそのまま C へ渡す (コールバックも VM の trampoline が受ける)。
pub(crate) fn extern_call(func: &Func, argv: &[i128]) -> Result<i128, String> {
    extern_call_in(func, argv, None)
}

fn extern_call_in(func: &Func, argv: &[i128], mut bm: Option<&mut ByteMem>) -> Result<i128, String> {
    use crate::ffi::{self, ArgV, RetTy};
    let mut argv = argv.to_vec();
    // (領域の先頭の仮想アドレス, 写し (8 バイト境界), 呼ぶ前の中身)
    let mut copies: Vec<(i128, Vec<u64>, Vec<u8>)> = vec![];
    for (i, (_, pt)) in func.params().iter().enumerate() {
        match pt {
            Ty::FnPtr(_) if bm.is_some() => return Err(format!("extern {}: 関数ポインタの引数 (コールバック) は参照実行器 (`ksn kir --run`) 未対応", func.fqn)),
            Ty::Ptr(_) | Ty::Ref(..) => {
                let Some(bm) = bm.as_deref() else { continue };
                let v = argv[i];
                let Some((&start, b)) = bm.blocks.range(..=v).next_back() else { continue };
                if !b.live || v > start + b.size as i128 {
                    continue;
                }
                let k = match copies.iter().position(|c| c.0 == start) {
                    Some(k) => k,
                    None => {
                        let orig = bm.mem[b.off..b.off + b.size].to_vec();
                        let mut w = vec![0u64; b.size.div_ceil(8).max(1)];
                        // SAFETY: `w` は `b.size` バイト以上。
                        unsafe { std::ptr::copy_nonoverlapping(orig.as_ptr(), w.as_mut_ptr() as *mut u8, orig.len()) };
                        copies.push((start, w, orig));
                        copies.len() - 1
                    }
                };
                argv[i] = copies[k].1.as_ptr() as i128 + (v - start);
            }
            _ => {}
        }
    }
    let link = func.link.as_ref().ok_or("extern 関数に link がない")?;
    let (lib, sym) = crate::ffi::split_link(link);
    // 記号が見つからない文言は VM・ネイティブ (`kir_rt.c` の `panic: symbol ...`) と同じ (`extern <名>:` を付けない)。
    let fnptr = ffi::lookup(lib, sym)?;
    let mut abi: Vec<ArgV> = vec![];
    for (v, (_, pt)) in argv.iter().zip(func.params().iter()) {
        abi.push(match pt {
            Ty::F32 => ArgV::F32(f32::from_bits(*v as u32)),
            Ty::F64 => ArgV::F64(f64::from_bits(*v as u64)),
            _ => ArgV::Int(*v as u64),
        });
    }
    let rty = match func.ret {
        Ty::F32 => RetTy::F32,
        Ty::F64 => RetTy::F64,
        _ => RetTy::Int,
    };
    let r = ffi::call_generic(fnptr, &abi, &rty).map_err(|e| format!("extern {}: {}", func.fqn, e))?;
    if let Some(bm) = bm.as_deref_mut() {
        for (start, w, orig) in &copies {
            let Some(b) = bm.blocks.get(start) else { continue };
            let (off, size) = (b.off, b.size);
            // SAFETY: `w` は `size` バイト以上。
            let now = unsafe { std::slice::from_raw_parts(w.as_ptr() as *const u8, size) };
            for (j, (n, o)) in now.iter().zip(orig).enumerate() {
                if n != o {
                    bm.mem[off + j] = *n;
                    bm.init[off + j] = true;
                }
            }
        }
    }
    Ok(match r {
        // 戻り値の幅 (C は eax の上位を保証しない) と符号を型に合わせる。
        ffi::RetV::Int(x) if func.ret.is_int() => func.ret.wrap(x as i128),
        ffi::RetV::Int(x) => x as i128,
        ffi::RetV::F32(f) => f.to_bits() as i128,
        ffi::RetV::F64(f) => f.to_bits() as i128,
        ffi::RetV::None => 0,
        ffi::RetV::Agg(_) => return Err(format!("extern {}: 集成体の戻り値は未対応", func.fqn)),
    })
}

/// 鍵 `key` の関数を引数 `args` で実行する。鍵が無い・引数の個数が違う場合は `Err`。
/// `Some` なら panic の文言 (`eprint`・浮動小数の表示) を書かずにためる (`ksn kir --run`。終わりに diag の上限つきで 1 件として書く)。
pub static PANIC_BUF: std::sync::Mutex<Option<Vec<u8>>> = std::sync::Mutex::new(None);

/// 実行するプログラムの引数 (`std.env.arg`)。`Some` なら `run_ref` が渡したもの (`ksn run` の `-- 引数`。VM と同じ)、`None` なら ksn 自身の引数 (プログラム名を除く)。
pub static PROG_ARGS: std::sync::Mutex<Option<Vec<String>>> = std::sync::Mutex::new(None);

fn prog_args() -> Vec<String> {
    match PROG_ARGS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        Some(a) => a.clone(),
        None => std::env::args().skip(1).collect(),
    }
}

fn panic_text(b: &[u8]) {
    match PANIC_BUF.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        Some(v) => v.extend_from_slice(&b[..b.len().min((4 * crate::diag::CAP).saturating_sub(v.len()))]),
        None => {
            // panic の文言は書けなくても終わる (木走査の panic と同じく、書き込みの失敗は捨てる)
            let _ = write_fd(2, b);
        }
    }
}

pub fn run(m: &Module, key: &str, args: &[i128]) -> Result<Outcome, String> {
    run_limited(m, key, args, None)
}

/// `run_limited` が手数の上限を超えたときの `Err` の文言 (const の評価の照合が見分ける)。
pub const STEP_LIMIT_ERR: &str = "kir_exec: 手数の上限を超えた";

/// `run` に手数の上限をつけたもの。`limit` は実行する命令と終端の数で、超えたら `Err(STEP_LIMIT_ERR)`。
pub fn run_limited(m: &Module, key: &str, args: &[i128], limit: Option<u64>) -> Result<Outcome, String> {
    run_bounded(m, key, args, limit, None, false, false)
}

/// `run_limited` が確保量の上限を超えたときの `Err` の文言。
pub const ALLOC_LIMIT_ERR: &str = "kir_exec: 確保量の上限を超えた";

/// const・static の初期化式の評価 (信頼の変換 5.5 の 2): 手数 `limit` と確保量 `alloc` (累計の要求バイト) の上限つきで `key` を呼ぶ。
/// 戻り値が集成体でもよい (値は捨てる。集成体の `Outcome::Value` は置き場の添字で意味が無い)。
thread_local! {
    /// 直前の `run_const` が集成体を返したときの (型, 配置のバイト列)。
    static LAST_AGG: std::cell::RefCell<Option<(Ty, Vec<u8>)>> = const { std::cell::RefCell::new(None) };
}

/// 直前の `run_const` の集成体の評価結果 (取り出すと空になる)。
pub fn take_last_agg() -> Option<(Ty, Vec<u8>)> {
    LAST_AGG.with(|l| l.borrow_mut().take())
}

pub fn run_const(m: &Module, key: &str, limit: u64, alloc: u64) -> Result<Outcome, String> {
    LAST_AGG.with(|l| *l.borrow_mut() = None);
    run_bounded(m, key, &[], Some(limit), Some(alloc), true, false)
}

/// `ksn run` の入口 (`t.main`) と同じ扱いで走らせる: 戻り値が `Result<_, E>` で `Err(e)` なら、
/// `ksn.entry.debug` (モジュールにあれば) で `e` を表示し、stderr に `Error: <e の Debug 表示>` を出して `Outcome::Exit(1)`。
/// 参照の基準 (信頼の変換 5.6。VM・LLVM と比べる) の入口。
pub fn run_main(m: &Module, key: &str) -> Result<Outcome, String> {
    run_bounded(m, key, &[], None, None, false, true)
}

/// 領域の外・解放済みの領域を読み書きした `Err` の文言の頭 (VM の `Outcome::Panic` にする文言と同じ)。
const MEM_FAULT_PREFIXES: [&str; 2] = ["不正なメモリアクセス", "use after free"];

/// 死んだ値の読み (借用検査を外した入力・検査の抜け) は、内部エラーではなく panic (終了コード 101) で止める (VM と同じ意味。設計_信頼の変換.md 5.6)。
fn run_bounded(m: &Module, key: &str, args: &[i128], limit: Option<u64>, alloc: Option<u64>, agg_ret: bool, main: bool) -> Result<Outcome, String> {
    // 入力 (KIR) が原因の Rust の panic (添字・unwrap) でプロセスを落とさず、決まった内部エラーの `Err` にする (const の評価が `ksn check` を落とさない)。
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_bounded_inner(m, key, args, limit, alloc, agg_ret, main)));
    match r {
        Ok(Err(e)) if MEM_FAULT_PREFIXES.iter().any(|p| e.starts_with(p)) => Ok(Outcome::Panic(e)),
        Ok(r) => r,
        Err(p) => {
            let why = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            Err(format!("{}: {}", INTERNAL_ERR, why))
        }
    }
}

/// 実行中に Rust の panic が起きた (参照実行器の穴か壊れた KIR) ときの `Err` の文言の頭。
pub const INTERNAL_ERR: &str = "kir_exec: 内部エラー (Rust の panic)";

fn run_bounded_inner(m: &Module, key: &str, args: &[i128], limit: Option<u64>, alloc: Option<u64>, agg_ret: bool, main: bool) -> Result<Outcome, String> {
    let mut steps: u64 = 0;
    let index: HashMap<&str, usize> = m.funcs.iter().enumerate().map(|(i, f)| (f.key.as_str(), i)).collect();
    let Some(&entry) = index.get(key) else {
        return Err(format!("関数 {} がない", key));
    };
    if args.len() != m.funcs[entry].params().len() {
        return Err(format!("関数 {} の引数の個数が違う", key));
    }
    // エントリ自体が `extern` なら、ホストの C 関数を直接呼ぶ。
    if m.funcs[entry].link.is_some() {
        return Ok(match extern_call(&m.funcs[entry], args) {
            Ok(result) => Outcome::Value(result),
            Err(msg) => Outcome::Panic(msg),
        });
    }
    let max_depth = depth_limit(m.depth);
    let counts: Vec<usize> = m.funcs.iter().map(|f| f.value_count()).collect();
    // 関数ごとの値番号 → 型 (`store` が書く値の型を知るため)。
    let vtys: Vec<Vec<Ty>> = m
        .funcs
        .iter()
        .zip(&counts)
        .map(|(f, n)| {
            let mut t = vec![Ty::Unit; *n];
            for b in &f.blocks {
                for (v, ty) in &b.params {
                    t[*v as usize] = *ty;
                }
                for i in &b.insts {
                    t[i.dst as usize] = i.ty;
                }
            }
            t
        })
        .collect();
    // 集成体の置き場: 集成体の値は、ここにバイト列として置き、値 (i128) はその添字で表す。値は不変。
    let mut heap: Vec<Vec<u8>> = vec![];
    let main_res = main && matches!(m.funcs[entry].ret, Ty::Res(..));
    if (!agg_ret && !main_res && has_heap(m.funcs[entry].ret)) || m.funcs[entry].params().iter().any(|(_, t)| has_heap(*t)) {
        return Err(format!("関数 {} は集成体を引数・戻り値に持つ (この入口では扱えない)", key));
    }
    let enter = |f: usize, args: &[i128], dst: Option<VId>, hbase: usize, mem_base: usize| -> Frame {
        let mut vals = vec![0i128; counts[f]];
        let mut defd = vec![false; counts[f]];
        for ((v, _), a) in m.funcs[f].params().iter().zip(args.iter()) {
            vals[*v as usize] = *a;
            defd[*v as usize] = true;
        }
        Frame { f, blk: 0, ip: 0, vals, defd, dst, hbase, allocs: vec![], mem_base }
    };
    // バイト記憶 (`ptr` の領域)。静的な領域 (`static.bytes`) は、命令の位置ごとに 1 回だけ確保する。
    let mut bm = ByteMem::new();
    bm.aggs = m.aggs.clone();
    bm.heap_max = m.heap;
    bm.alloc_cap = alloc.unwrap_or(0);
    let mut statics: HashMap<(usize, usize, usize), i128> = HashMap::new();
    let mut globals: HashMap<String, i128> = HashMap::new();
    // ソケット表 (記述子 -> ホストのソケット)。リスナとストリームは同じ番号空間を使う。
    let mut sockets: HashMap<i128, NetSock> = HashMap::new();
    // 期限 (`set_read_deadline` / `set_write_deadline`) の絶対時刻。fd ごとに読みと書き。
    let mut deadlines: HashMap<i128, (Option<Instant>, Option<Instant>)> = HashMap::new();
    let mut files: HashMap<i128, File> = HashMap::new();
    let mut next_fd: i128 = 3;
    let mut stack = vec![enter(entry, args, None, 0, 0)];
    let mut in_debug = false;
    // 協調ワーカー (`block_on_threads`。co.rs) と、今のワーカーのスレッドごとの大域。
    let mut co = co::Sched::default();
    let mut tls: HashMap<String, i128> = HashMap::new();
    let exec_idx = index.get("ksn.thr.exec").copied();
    // 実行器の核・切り替え点の関数 (呼び出しのたびに名前を引かないよう、先に印を付ける)。
    let special: Vec<bool> = m.funcs.iter().map(|f| crate::vm::bc::Rt::of(&f.key).is_some() || crate::vm::bc::SchedK::of(&f.key).is_some()).collect();
    loop {
        steps += 1;
        if limit.is_some_and(|l| steps > l) {
            return Err(STEP_LIMIT_ERR.to_string());
        }
        if bm.over {
            return Err(ALLOC_LIMIT_ERR.to_string());
        }
        let top = stack.len() - 1;
        let (fi, bi, ip) = (stack[top].f, stack[top].blk, stack[top].ip);
        let func = &m.funcs[fi];
        let blk = &func.blocks[bi];
        if ip < blk.insts.len() {
            stack[top].ip += 1;
            let inst = &blk.insts[ip];
            if let Some(v) = crate::kir::operands(&inst.op).into_iter().find(|v| !stack[top].defd[*v as usize]) {
                return Err(format!("内部エラー: 関数 {} の %{} が定義される前に読まれた (定義が使用を支配しない)", func.key, v));
            }
            let get = |fr: &Frame, v: &VId| fr.vals[*v as usize];
            let result: i128 = match &inst.op {
                Op::Const(v) => *v,
                Op::FrameBytes { size } => {
                    let a = bm.alloc_zeroed(*size as usize);
                    stack[top].allocs.push(a);
                    a
                }
                Op::GlobalBytes { name, size } => {
                    let tbl = if co::is_tls(name) { &mut tls } else { &mut globals };
                    match tbl.get(name) {
                        Some(a) => *a,
                        None => {
                            let a = bm.alloc(*size as usize, true);
                            bm.write_bytes(a, &vec![0u8; *size as usize])?;
                            tbl.insert(name.clone(), a);
                            a
                        }
                    }
                }
                Op::StaticBytes(bytes) => match statics.get(&(fi, bi, ip)) {
                    Some(a) => *a,
                    None => {
                        let a = bm.alloc(bytes.len(), true);
                        bm.write_bytes(a, bytes)?;
                        statics.insert((fi, bi, ip), a);
                        a
                    }
                },
                Op::PtrAdd { p, off } => get(&stack[top], p) + get(&stack[top], off),
                Op::Utf8Valid { p, len } => {
                    let n = get(&stack[top], len) as usize;
                    let bytes = if n == 0 { vec![] } else { bm.read_bytes(get(&stack[top], p), n)? };
                    match std::str::from_utf8(&bytes) {
                        Ok(_) => n as i128,
                        Err(e) => e.valid_up_to() as i128,
                    }
                }
                Op::FloatText { bits, a, dst } => {
                    let x = get(&stack[top], a);
                    let s = if *bits == 32 { py_float32(f32::from_bits(x as u32)) } else { py_float(f64::from_bits(x as u64)) };
                    bm.write_bytes(get(&stack[top], dst), s.as_bytes())?;
                    s.len() as i128
                }
                Op::MemLoad { p, off } => {
                    let a = get(&stack[top], p) + *off as i128;
                    mem_load(&bm, &mut heap, inst.ty, a)?
                }
                Op::MemStore { ty, p, off, v } => {
                    let (a, x) = (get(&stack[top], p) + *off as i128, get(&stack[top], v));
                    mem_store(&mut bm, &heap, *ty, a, x)?;
                    0
                }
                Op::HeapAlloc(n) => bm.alloc(get(&stack[top], n) as usize, false),
                Op::HeapRealloc { p, size } => bm.realloc(get(&stack[top], p), get(&stack[top], size) as usize)?,
                Op::HeapAllocL(n) => bm.alloc_lim(get(&stack[top], n) as usize),
                Op::HeapReallocL { p, size } => bm.realloc_lim(get(&stack[top], p), get(&stack[top], size) as usize)?,
                Op::HeapFree(p) => {
                    bm.free(get(&stack[top], p))?;
                    0
                }
                Op::Write { fd, data, nl } => {
                    let h = get(&stack[top], data) as usize;
                    let (ptr, len) = fat_parts(&heap, h)?;
                    let mut bytes = if len == 0 { vec![] } else { bm.read_bytes(ptr, len)? };
                    if *nl {
                        bytes.push(b'\n');
                    }
                    match write_fd(get(&stack[top], fd), &bytes) {
                        Ok(()) => 0,
                        Err(e) => {
                            let w = io_error_value(&m.aggs, &mut heap, crate::natives::io_kind_name(&e), e.raw_os_error().unwrap_or(0))?;
                            TAG_BIT | w
                        }
                    }
                }
                Op::NetListen { addr } | Op::NetConnect { addr } => {
                    let h = get(&stack[top], addr) as usize;
                    let (ptr, len) = fat_parts(&heap, h)?;
                    let bytes = if len == 0 { vec![] } else { bm.read_bytes(ptr, len)? };
                    let s = std::str::from_utf8(&bytes).unwrap_or("");
                    let is_listen = matches!(inst.op, Op::NetListen { .. });
                    let res: i128 = match if is_listen {
                        TcpListener::bind(s).map(NetSock::Listener)
                    } else {
                        TcpStream::connect(s).map(NetSock::Stream)
                    } {
                        Ok(sock) => {
                            let fd = alloc_next_fd(&mut next_fd);
                            sockets.insert(fd, sock);
                            desc_agg(&mut heap, fd)?
                        }
                        Err(e) => TAG_BIT | net_error_agg(&mut heap, e.raw_os_error().unwrap_or(-1))?,
                    };
                    res
                }
                Op::NetAccept { sock } => {
                    let fd = get(&stack[top], sock);
                    let Some(NetSock::Listener(l)) = sockets.get_mut(&fd) else {
                        return Err(format!("無効なソケット記述子 {}", fd));
                    };
                    let res: i128 = match l.accept() {
                        Ok((st, _)) => {
                            let nfd = alloc_next_fd(&mut next_fd);
                            sockets.insert(nfd, NetSock::Stream(st));
                            desc_agg(&mut heap, nfd)?
                        }
                        Err(e) => TAG_BIT | net_error_agg(&mut heap, e.raw_os_error().unwrap_or(-1))?,
                    };
                    res
                }
                Op::NetRead { sock, buf, len } => {
                    let (fd, p, n) = (
                        get(&stack[top], sock),
                        get(&stack[top], buf),
                        get(&stack[top], len),
                    );
                    let at = deadlines.get(&fd).and_then(|d| d.0);
                    let Some(NetSock::Stream(s)) = sockets.get_mut(&fd) else {
                        return Err(format!("読み出しできるのはストリームソケットだけ: {}", fd));
                    };
                    let mut vec = vec![0u8; n as usize];
                    match dl_call(s, at, false, |s| s.read(&mut vec)) {
                        Ok(nr) => {
                            bm.write_bytes(p, &vec[..nr])?;
                            nr as i128
                        }
                        Err(e) => TAG_BIT | io_error_value(&m.aggs, &mut heap, io_kind_name(&e), e.raw_os_error().unwrap_or(0))?,
                    }
                }
                Op::NetWrite { sock, buf, len } => {
                    let (fd, p, n) = (
                        get(&stack[top], sock),
                        get(&stack[top], buf),
                        get(&stack[top], len),
                    );
                    let at = deadlines.get(&fd).and_then(|d| d.1);
                    let Some(NetSock::Stream(s)) = sockets.get_mut(&fd) else {
                        return Err(format!("書き込みできるのはストリームソケットだけ: {}", fd));
                    };
                    let bytes = bm.read_bytes(p, n as usize)?;
                    match dl_call(s, at, true, |s| s.write_all(&bytes)) {
                        Ok(()) => n,
                        Err(e) => TAG_BIT | io_error_value(&m.aggs, &mut heap, io_kind_name(&e), e.raw_os_error().unwrap_or(0))?,
                    }
                }
                Op::NetFlush { sock } => {
                    let fd = get(&stack[top], sock);
                    let Some(NetSock::Stream(s)) = sockets.get_mut(&fd) else {
                        return Err(format!("flush できるのはストリームソケットだけ: {}", fd));
                    };
                    s.flush().map_err(|e| format!("flush: {e}"))?;
                    0
                }
                Op::NetClose { sock } => {
                    let fd = get(&stack[top], sock);
                    sockets.remove(&fd);
                    deadlines.remove(&fd);
                    0
                }
                Op::NetLocalPort { sock } => {
                    let fd = get(&stack[top], sock);
                    let addr = match sockets.get(&fd) {
                        Some(NetSock::Listener(l)) => l.local_addr(),
                        Some(NetSock::Udp(u)) => u.local_addr(),
                        _ => return Err(format!("local_port できるのはリスナーソケットか UDP ソケットだけ: {}", fd)),
                    };
                    addr.map(|a| a.port() as i128).map_err(|e| format!("local_port: {e}"))?
                }
                Op::NetSys { kind, args } => {
                    let a = |k: usize| get(&stack[top], &args[k]);
                    // 失敗は `std.io.Error` (`UdpBind` だけ `std.net.Error`)。戻り値は成功の値か、`TAG_BIT | 置き場の添字`。
                    match kind {
                        NetK::ReadTimeout | NetK::WriteTimeout => {
                            let ms = a(1) as u64;
                            // 0 = タイムアウトなし。
                            let dur = if ms == 0 { None } else { Some(std::time::Duration::from_millis(ms)) };
                            let r = match sockets.get(&a(0)) {
                                Some(NetSock::Stream(s)) => {
                                    if matches!(kind, NetK::ReadTimeout) {
                                        s.set_read_timeout(dur)
                                    } else {
                                        s.set_write_timeout(dur)
                                    }
                                }
                                _ => Err(std::io::Error::from(std::io::ErrorKind::InvalidInput)),
                            };
                            match r {
                                Ok(()) => 0,
                                Err(e) => TAG_BIT | io_error_value(&m.aggs, &mut heap, io_kind_name(&e), e.raw_os_error().unwrap_or(0))?,
                            }
                        }
                        NetK::ReadDeadline | NetK::WriteDeadline => {
                            let ms = a(1) as u64;
                            let at = Instant::now() + Duration::from_millis(ms);
                            if !sockets.contains_key(&a(0)) {
                                TAG_BIT | io_error_value(&m.aggs, &mut heap, "InvalidInput", 0)?
                            } else {
                                let d = deadlines.entry(a(0)).or_insert((None, None));
                                if matches!(kind, NetK::ReadDeadline) {
                                    d.0 = Some(at);
                                } else {
                                    d.1 = Some(at);
                                }
                                0
                            }
                        }
                        NetK::ClearDeadlines => {
                            deadlines.remove(&a(0));
                            0
                        }
                        NetK::SetNoDelay => {
                            let r = match sockets.get(&a(0)) {
                                Some(NetSock::Stream(s)) => s.set_nodelay(a(1) != 0),
                                _ => Err(std::io::Error::from(std::io::ErrorKind::InvalidInput)),
                            };
                            match r {
                                Ok(()) => 0,
                                Err(e) => TAG_BIT | io_error_value(&m.aggs, &mut heap, io_kind_name(&e), e.raw_os_error().unwrap_or(0))?,
                            }
                        }
                        NetK::AcceptTimeout => {
                            let ms = a(1) as u64;
                            let r = match sockets.get(&a(0)) {
                                Some(NetSock::Listener(l)) => accept_until(l, ms),
                                _ => Err(std::io::Error::from(std::io::ErrorKind::InvalidInput)),
                            };
                            match r {
                                Ok(st) => {
                                    let nfd = alloc_next_fd(&mut next_fd);
                                    sockets.insert(nfd, NetSock::Stream(st));
                                    desc_agg(&mut heap, nfd)?
                                }
                                Err(e) => TAG_BIT | net_error_agg(&mut heap, e.raw_os_error().unwrap_or(-1))?,
                            }
                        }
                        NetK::ConnectTimeout => {
                            let h = a(0) as usize;
                            let (ptr, len) = fat_parts(&heap, h)?;
                            let bytes = if len == 0 { vec![] } else { bm.read_bytes(ptr, len)? };
                            let s = std::str::from_utf8(&bytes).unwrap_or("");
                            match connect_until(s, a(1) as u64) {
                                Ok(sock) => {
                                    let fd = alloc_next_fd(&mut next_fd);
                                    sockets.insert(fd, NetSock::Stream(sock));
                                    desc_agg(&mut heap, fd)?
                                }
                                Err(e) => TAG_BIT | net_error_agg(&mut heap, e.raw_os_error().unwrap_or(-1))?,
                            }
                        }
                        NetK::Shutdown => {
                            let how = match a(1) {
                                0 => Shutdown::Read,
                                1 => Shutdown::Write,
                                _ => Shutdown::Both,
                            };
                            let r = match sockets.get(&a(0)) {
                                Some(NetSock::Stream(s)) => s.shutdown(how),
                                _ => Err(std::io::Error::from(std::io::ErrorKind::InvalidInput)),
                            };
                            match r {
                                Ok(()) => 0,
                                Err(e) => TAG_BIT | io_error_value(&m.aggs, &mut heap, io_kind_name(&e), e.raw_os_error().unwrap_or(0))?,
                            }
                        }
                        NetK::PeerAddr | NetK::LocalAddr => {
                            let (p, cap) = (a(1), a(2));
                            let r = match sockets.get(&a(0)) {
                                Some(NetSock::Stream(s)) => {
                                    let addr = if matches!(kind, NetK::PeerAddr) { s.peer_addr() } else { s.local_addr() };
                                    addr.map(|x| x.to_string().into_bytes())
                                }
                                _ => Err(std::io::Error::from(std::io::ErrorKind::InvalidInput)),
                            };
                            match r {
                                Ok(bytes) if bytes.len() as i128 <= cap => {
                                    bm.write_bytes(p, &bytes)?;
                                    bytes.len() as i128
                                }
                                Ok(_) => TAG_BIT | io_error_value(&m.aggs, &mut heap, "InvalidInput", 0)?,
                                Err(e) => TAG_BIT | io_error_value(&m.aggs, &mut heap, io_kind_name(&e), e.raw_os_error().unwrap_or(0))?,
                            }
                        }
                        NetK::Resolve => {
                            let host = fat_text(&bm, &heap, a(0) as usize)?;
                            let (port, p, cap) = (a(1) as u16, a(2), a(3));
                            // 解決の失敗は Other (番号 0)。木走査の `resolve_raw` と同じ。
                            let r = (host.as_str(), port).to_socket_addrs().map(|it| {
                                let mut t: Vec<u8> = Vec::new();
                                for x in it {
                                    t.extend_from_slice(x.to_string().as_bytes());
                                    t.push(0);
                                }
                                t
                            });
                            match r {
                                Ok(t) if t.len() as i128 <= cap => {
                                    bm.write_bytes(p, &t)?;
                                    t.len() as i128
                                }
                                Ok(_) => TAG_BIT | io_error_value(&m.aggs, &mut heap, "InvalidInput", 0)?,
                                Err(_) => TAG_BIT | io_error_value(&m.aggs, &mut heap, "Other", 0)?,
                            }
                        }
                        NetK::UdpBind => {
                            let addr = fat_text(&bm, &heap, a(0) as usize)?;
                            match UdpSocket::bind(addr.as_str()) {
                                Ok(s) => {
                                    let fd = alloc_next_fd(&mut next_fd);
                                    sockets.insert(fd, NetSock::Udp(s));
                                    desc_agg(&mut heap, fd)?
                                }
                                Err(e) => TAG_BIT | net_error_agg(&mut heap, e.raw_os_error().unwrap_or(-1))?,
                            }
                        }
                        NetK::ReadTry | NetK::WriteTry => {
                            let (p, n) = (a(1), a(2));
                            let write = matches!(kind, NetK::WriteTry);
                            let r = match sockets.get_mut(&a(0)) {
                                Some(NetSock::Stream(s)) => {
                                    let _ = s.set_nonblocking(true);
                                    let r = if write {
                                        let data = if n == 0 { vec![] } else { bm.read_bytes(p, n as usize)? };
                                        s.write(&data)
                                    } else {
                                        let mut vec = vec![0u8; n as usize];
                                        s.read(&mut vec).map(|k| {
                                            let _ = bm.write_bytes(p, &vec[..k]);
                                            k
                                        })
                                    };
                                    let _ = s.set_nonblocking(false);
                                    r
                                }
                                _ => Err(std::io::Error::from(std::io::ErrorKind::InvalidInput)),
                            };
                            match r {
                                Ok(k) => k as i128,
                                Err(e) => TAG_BIT | io_error_value(&m.aggs, &mut heap, io_kind_name(&e), e.raw_os_error().unwrap_or(0))?,
                            }
                        }
                        NetK::UdpSendTo => {
                            let (p, n) = (a(1), a(2));
                            let data = if n == 0 { vec![] } else { bm.read_bytes(p, n as usize)? };
                            let addr = fat_text(&bm, &heap, a(3) as usize)?;
                            let r = match sockets.get(&a(0)) {
                                Some(NetSock::Udp(s)) => s.send_to(&data, addr.as_str()),
                                _ => Err(std::io::Error::from(std::io::ErrorKind::InvalidInput)),
                            };
                            match r {
                                Ok(k) => k as i128,
                                Err(e) => TAG_BIT | io_error_value(&m.aggs, &mut heap, io_kind_name(&e), e.raw_os_error().unwrap_or(0))?,
                            }
                        }
                        NetK::UdpRecvFrom => {
                            let (p, n, fp, fc) = (a(1), a(2), a(3), a(4));
                            let mut vec = vec![0u8; n as usize];
                            let r = match sockets.get(&a(0)) {
                                Some(NetSock::Udp(s)) => s.recv_from(&mut vec),
                                _ => Err(std::io::Error::from(std::io::ErrorKind::InvalidInput)),
                            };
                            match r {
                                Ok((nr, src)) => {
                                    let mut text = src.to_string().into_bytes();
                                    text.push(0);
                                    if text.len() as i128 > fc {
                                        TAG_BIT | io_error_value(&m.aggs, &mut heap, "InvalidInput", 0)?
                                    } else {
                                        if nr > 0 {
                                            bm.write_bytes(p, &vec[..nr])?;
                                        }
                                        bm.write_bytes(fp, &text)?;
                                        nr as i128
                                    }
                                }
                                Err(e) => TAG_BIT | io_error_value(&m.aggs, &mut heap, io_kind_name(&e), e.raw_os_error().unwrap_or(0))?,
                            }
                        }
                        NetK::OwnPort => sockets.values().any(|s| own_port(s, a(0))) as i128,
                    }
                }
                Op::Proc { .. } => return Err("std.process は参照実行器 (`ksn kir --run`) 未対応 (木走査 `ksn run` と LLVM ネイティブが対応)".into()),
                Op::FsCreate { path } | Op::FsOpen { path } => {
                    let h = get(&stack[top], path) as usize;
                    let (ptr, len) = fat_parts(&heap, h)?;
                    let bytes = if len == 0 { vec![] } else { bm.read_bytes(ptr, len)? };
                    let s = std::str::from_utf8(&bytes).unwrap_or("");
                    let is_create = matches!(inst.op, Op::FsCreate { .. });
                    let opened = if is_create {
                        OpenOptions::new().write(true).create(true).truncate(true).open(std::path::Path::new(s))
                    } else {
                        OpenOptions::new().read(true).open(std::path::Path::new(s))
                    };
                    let res: i128 = match opened {
                        Ok(f) => {
                            let fd = alloc_next_fd(&mut next_fd);
                            files.insert(fd, f);
                            desc_agg(&mut heap, fd)?
                        }
                        Err(e) => TAG_BIT | io_error_value(&m.aggs, &mut heap, io_kind_name(&e), e.raw_os_error().unwrap_or(0))?,
                    };
                    res
                }
                Op::FsExists { path } => {
                    let h = get(&stack[top], path) as usize;
                    let (ptr, len) = fat_parts(&heap, h)?;
                    let bytes = if len == 0 { vec![] } else { bm.read_bytes(ptr, len)? };
                    if std::path::Path::new(std::str::from_utf8(&bytes).unwrap_or("")).exists() { 1 } else { 0 }
                }
                Op::FsRemove { path } => {
                    let h = get(&stack[top], path) as usize;
                    let (ptr, len) = fat_parts(&heap, h)?;
                    let bytes = if len == 0 { vec![] } else { bm.read_bytes(ptr, len)? };
                    match std::fs::remove_file(std::path::Path::new(std::str::from_utf8(&bytes).unwrap_or(""))) {
                        Ok(()) => 0,
                        Err(e) => TAG_BIT | io_error_value(&m.aggs, &mut heap, io_kind_name(&e), e.raw_os_error().unwrap_or(0))?,
                    }
                }
                Op::FsSys { kind, args } => {
                    // fat (`&str`) のパスを読む。
                    let mut paths: Vec<String> = Vec::new();
                    for &ix in kind.path_slots() {
                        let a = &args[ix];
                        let h = get(&stack[top], a) as usize;
                        let (ptr, len) = fat_parts(&heap, h)?;
                        let bytes = if len == 0 { vec![] } else { bm.read_bytes(ptr, len)? };
                        paths.push(String::from_utf8(bytes).unwrap_or_default());
                    }
                    let mut dir_out: Vec<u8> = Vec::new();
                    let mut tmpl_out: Vec<u8> = Vec::new();
                    let nul = paths.iter().any(|p| p.contains('\0'));
                    let r: std::io::Result<i128> = if nul {
                        Err(std::io::Error::from(std::io::ErrorKind::InvalidInput))
                    } else {
                        match kind {
                            FsK::Rename => std::fs::rename(&paths[0], &paths[1]).map(|_| 0),
                            FsK::CreateDir => std::fs::create_dir(&paths[0]).map(|_| 0),
                            FsK::RemoveDir => std::fs::remove_dir(&paths[0]).map(|_| 0),
                            FsK::OpenAppend => OpenOptions::new().append(true).create(true).open(&paths[0]).map(|f| {
                                let fd = alloc_next_fd(&mut next_fd);
                                files.insert(fd, f);
                                fd
                            }),
                            FsK::CreateTemp => {
                                let mut tm = paths[0].clone().into_bytes();
                                let r = crate::fs_beneath::create_temp(&mut tm);
                                tmpl_out = tm;
                                r.map(|f| {
                                    let fd = alloc_next_fd(&mut next_fd);
                                    files.insert(fd, f);
                                    fd
                                })
                            }
                            FsK::OpenDir | FsK::OpenWriteDir => crate::fs_beneath::open_dir(&paths[0]).map(|f| {
                                let fd = alloc_next_fd(&mut next_fd);
                                files.insert(fd, f);
                                fd
                            }),
                            FsK::OpenBeneath | FsK::CreateBeneath | FsK::AppendBeneath => {
                                let dirfd = get(&stack[top], &args[0]);
                                match files.get(&dirfd) {
                                    Some(d) => match kind {
                                        FsK::OpenBeneath => crate::fs_beneath::open_beneath(d, &paths[0]),
                                        _ => crate::fs_beneath::write_beneath(d, &paths[0], matches!(kind, FsK::AppendBeneath)),
                                    }
                                    .map(|f| {
                                        let fd = alloc_next_fd(&mut next_fd);
                                        files.insert(fd, f);
                                        fd
                                    }),
                                    None => Err(std::io::Error::from(std::io::ErrorKind::InvalidInput)),
                                }
                            }
                            // R1: 範囲の照合の後の beneath の操作。
                            FsK::OpenDirBeneath | FsK::AtBeneath | FsK::RenameBeneath | FsK::ReadDirAt | FsK::TempBeneath => {
                                let dirfd = get(&stack[top], &args[0]);
                                let c = if matches!(kind, FsK::OpenDirBeneath | FsK::AtBeneath) { get(&stack[top], &args[2]) } else { 0 };
                                let opened = match files.get(&dirfd) {
                                    None => Err(std::io::Error::from(std::io::ErrorKind::InvalidInput)),
                                    Some(d) => match kind {
                                        FsK::OpenDirBeneath => crate::fs_beneath::open_dir_beneath(d, &paths[0], c as u64).map(Some),
                                        FsK::AtBeneath => crate::fs_beneath::at_beneath(d, &paths[0], c as u64).map(|_| None),
                                        FsK::RenameBeneath => crate::fs_beneath::rename_beneath(d, &paths[0], &paths[1]).map(|_| None),
                                        FsK::TempBeneath => {
                                            let mut tm = paths[0].clone().into_bytes();
                                            let r = crate::fs_beneath::temp_beneath(d, &mut tm);
                                            tmpl_out = tm;
                                            r.map(Some)
                                        }
                                        _ => crate::fs_beneath::list_dir(&crate::fs_beneath::fd_path(d)).map(|out| {
                                            dir_out = out;
                                            None
                                        }),
                                    },
                                };
                                opened.map(|f| match f {
                                    Some(f) => {
                                        let fd = alloc_next_fd(&mut next_fd);
                                        files.insert(fd, f);
                                        fd
                                    }
                                    None => if matches!(kind, FsK::ReadDirAt) { dir_out.len() as i128 } else { 0 },
                                })
                            }
                            FsK::Cwd => crate::fs_beneath::cwd_bytes().map(|out| {
                                dir_out = out;
                                dir_out.len() as i128
                            }),
                            FsK::FStat => {
                                let fd = get(&stack[top], &args[0]);
                                let field = get(&stack[top], &args[1]);
                                match files.get(&fd) {
                                    Some(f) => crate::fs_beneath::stat_field(f, field as u64).map(|v| v as i128),
                                    None => Err(std::io::Error::from(std::io::ErrorKind::InvalidInput)),
                                }
                            }
                            FsK::Stat => {
                                let field = get(&stack[top], &args[1]);
                                std::fs::metadata(&paths[0]).map(|md| match field {
                                    0 => md.len() as i128,
                                    1 => {
                                        if md.is_file() {
                                            0
                                        } else if md.is_dir() {
                                            1
                                        } else {
                                            2
                                        }
                                    }
                                    _ => md
                                        .modified()
                                        .ok()
                                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                        .map(|d| d.as_nanos().min(u64::MAX as u128) as i128)
                                        .unwrap_or(0),
                                })
                            }
                            FsK::ReadDir => std::fs::read_dir(&paths[0]).and_then(|rd| {
                                let mut ents: Vec<(Vec<u8>, u8)> = Vec::new();
                                for ent in rd {
                                    let ent = ent?;
                                    let name = match dir_entry_name(&ent) {
                                        Some(n) => n,
                                        None => return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput)),
                                    };
                                    let kd = match std::fs::metadata(ent.path()) {
                                        Ok(md) if md.is_file() => 0u8,
                                        Ok(md) if md.is_dir() => 1u8,
                                        _ => 2u8,
                                    };
                                    ents.push((name, kd));
                                }
                                ents.sort();
                                let mut out = Vec::new();
                                for (n, kd) in &ents {
                                    out.push(*kd);
                                    out.extend_from_slice(n);
                                    out.push(0);
                                }
                                let n = out.len() as i128;
                                dir_out = out;
                                Ok(n)
                            }),
                        }
                    };
                    // read_dir・read_dir_at は args[1..3]、cwd は args[0..2] が (書き先, 容量)。
                    let dst = match kind {
                        FsK::ReadDir | FsK::ReadDirAt => Some(1),
                        FsK::Cwd => Some(0),
                        _ => None,
                    };
                    if let Some(i) = dst {
                        if !dir_out.is_empty() && dir_out.len() <= get(&stack[top], &args[i + 1]) as usize {
                            bm.write_bytes(get(&stack[top], &args[i]), &dir_out)?;
                        }
                    }
                    // create_temp: 埋めた名前を template へ書き戻す。
                    if matches!(kind, FsK::CreateTemp | FsK::TempBeneath) && !tmpl_out.is_empty() {
                        let h = get(&stack[top], &args[if matches!(kind, FsK::TempBeneath) { 1 } else { 0 }]) as usize;
                        let (ptr, _) = fat_parts(&heap, h)?;
                        bm.write_bytes(ptr, &tmpl_out)?;
                    }
                    match r {
                        Ok(v) => {
                            if kind.returns_handle() {
                                desc_agg(&mut heap, v)?
                            } else {
                                v
                            }
                        }
                        Err(e) => TAG_BIT | io_error_value(&m.aggs, &mut heap, io_kind_name(&e), e.raw_os_error().unwrap_or(0))?,
                    }
                }
                Op::FsClose { fd } => {
                    let fd = get(&stack[top], fd);
                    files.remove(&fd);
                    0
                }
                Op::FsFlush { fd } | Op::FsSync { fd } => {
                    let fd = get(&stack[top], fd);
                    let Some(f) = files.get_mut(&fd) else {
                        return Err(format!("flush/sync できるのはファイル記述子だけ: {}", fd));
                    };
                    match f.sync_all() {
                        Ok(()) => 0,
                        Err(e) => TAG_BIT | io_error_value(&m.aggs, &mut heap, io_kind_name(&e), e.raw_os_error().unwrap_or(0))?,
                    }
                }
                Op::FsRead { fd, buf, len } => {
                    let (fd, p, n) = (
                        get(&stack[top], fd),
                        get(&stack[top], buf),
                        get(&stack[top], len),
                    );
                    let Some(f) = files.get_mut(&fd) else {
                        return Err(format!("読み出しできるのはファイル記述子だけ: {}", fd));
                    };
                    // 読みの失敗は `Err(std.io.Error)` の値にする (LLVM の `errno` の経路と同じ)。中断 (EINTR) は読み直す。
                    let mut vec = vec![0u8; n as usize];
                    let res = loop {
                        match f.read(&mut vec) {
                            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                            r => break r,
                        }
                    };
                    match res {
                        Ok(nr) => {
                            bm.write_bytes(p, &vec[..nr])?;
                            nr as i128
                        }
                        Err(e) => TAG_BIT | io_error_value(&m.aggs, &mut heap, io_kind_name(&e), e.raw_os_error().unwrap_or(0))?,
                    }
                }
                Op::FsWrite { fd, buf, len } => {
                    let (fd, p, n) = (
                        get(&stack[top], fd),
                        get(&stack[top], buf),
                        get(&stack[top], len),
                    );
                    let bytes = bm.read_bytes(p, n as usize)?;
                    // 記述子 2 は標準エラー (`std.io.write_stderr`)。それ以外は開いているファイルだけ。
                    if fd == 2 {
                        std::io::stderr().write_all(&bytes).map_err(|e| format!("write: {e}"))?;
                    } else {
                        let Some(f) = files.get_mut(&fd) else {
                            return Err(format!("書き込みできるのはファイル記述子だけ: {}", fd));
                        };
                        f.write_all(&bytes).map_err(|e| format!("write: {e}"))?;
                    }
                    n
                }
                Op::RandFill { buf, len, fatal } => {
                    let (p, n) = (get(&stack[top], buf), get(&stack[top], len));
                    let mut bytes = vec![0u8; n as usize];
                    match (crate::natives::os_random(&mut bytes), *fatal) {
                        (Ok(()), _) => {
                            if n > 0 {
                                bm.write_bytes(p, &bytes)?;
                            }
                            0
                        }
                        // 致命的な形 (`Rng.from_entropy`): 文言を出して終わる (LLVM のランタイムと同じ)。
                        (Err(_), true) => {
                            eprint!("{}", crate::natives::ENTROPY_FAILED);
                            return Ok(Outcome::Abort);
                        }
                        (Err(e), false) => TAG_BIT | io_error_value(&m.aggs, &mut heap, io_kind_name(&e), e.raw_os_error().unwrap_or(0))?,
                    }
                }
                Op::EnvArgCount => prog_args().len() as i128,
                Op::EnvArg { index } => {
                    let i = get(&stack[top], index) as usize;
                    let args = prog_args();
                    if i >= args.len() {
                        0
                    } else {
                        let s = &args[i];
                        let bytes = s.as_bytes();
                        let ptr = bm.alloc(bytes.len(), true);
                        bm.write_bytes(ptr, bytes)?;
                        let mut fat_buf = vec![0u8; 16];
                        fat_buf[0..8].copy_from_slice(&(ptr as u64).to_le_bytes());
                        fat_buf[8..16].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
                        heap.push(fat_buf);
                        TAG_BIT | (heap.len() - 1) as i128
                    }
                }
                // 単調時計の起点は実行体ごとの最初の読み (VM と同じ)。
                Op::TimeNowNs { mono: true } => {
                    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
                    T0.get_or_init(std::time::Instant::now).elapsed().as_nanos() as i64 as i128
                }
                Op::TimeNowNs { mono: false } => std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as i128)
                    .unwrap_or(0),
                Op::EnvVar { name } => {
                    let h = get(&stack[top], name) as usize;
                    let (ptr, len) = fat_parts(&heap, h)?;
                    let bytes = bm.read_bytes(ptr, len)?;
                    let name = std::str::from_utf8(&bytes).unwrap_or("");
                    match std::env::var(name) {
                        Ok(v) => {
                            let vbytes = v.as_bytes();
                            let vptr = bm.alloc(vbytes.len(), true);
                            bm.write_bytes(vptr, vbytes)?;
                            let mut fat_buf = vec![0u8; 16];
                            fat_buf[0..8].copy_from_slice(&(vptr as u64).to_le_bytes());
                            fat_buf[8..16].copy_from_slice(&(vbytes.len() as u64).to_le_bytes());
                            heap.push(fat_buf);
                            TAG_BIT | (heap.len() - 1) as i128
                        }
                        Err(_) => 0,
                    }
                }
                Op::IndexCheck { i, len } => {
                    let (ix, n) = (get(&stack[top], i), get(&stack[top], len));
                    if ix >= n {
                        return Ok(Outcome::Panic(format!("index out of bounds: the len is {} but the index is {}", n, ix)));
                    }
                    0
                }
                Op::Eprint { data } => {
                    let h = get(&stack[top], data) as usize;
                    let (ptr, len) = fat_parts(&heap, h)?;
                    let bytes = if len == 0 { vec![] } else { bm.read_bytes(ptr, len)? };
                    panic_text(&bytes);
                    0
                }
                Op::FmtFloat { bits, a } => {
                    let x = get(&stack[top], a);
                    let s = if *bits == 32 {
                        py_float32(f32::from_bits(x as u32))
                    } else {
                        py_float(f64::from_bits(x as u64))
                    };
                    panic_text(s.as_bytes());
                    0
                }
                Op::ParseInt { ty, s, radix, strict } => {
                    let fi = get(&stack[top], s) as usize;
                    let fblob = match heap.get(fi) {
                        Some(b) if b.len() >= 16 => b,
                        _ => return Ok(Outcome::Panic("parseint: fat が不正".to_string())),
                    };
                    let ptr = i64::from_le_bytes(fblob[0..8].try_into().expect("8 バイト")) as i128;
                    let len = u64::from_le_bytes(fblob[8..16].try_into().expect("8 バイト")) as usize;
                    let bytes = match bm.read_bytes(ptr, len) {
                        Ok(b) => b,
                        Err(e) => return Ok(Outcome::Panic(e)),
                    };
                    let radix = get(&stack[top], radix) as u32;
                    let (ret, lo, hi) = parse_int(&bytes, radix, ty.bits(), ty.signed(), *strict);
                    if ret == 0 {
                        let v = ((hi as u128) << 64) | (lo as u128);
                        // ペイロードを型のビット幅で切り下ろし、タグビット(64ビット目)を立てない。
                        // 符号付きの負値は 128 ビットの 2 の補数なので、そのまま `as i128` するとタグビットが立つ。
                        let bits = ty.bits();
                        let mask = if bits == 128 { u128::MAX } else { (1u128 << bits) - 1 };
                        (v & mask) as u64 as i128
                    } else {
                        let kind = (ret - 1) as u8;
                        heap.push(vec![kind]);
                        TAG_BIT | (heap.len() - 1) as i128
                    }
                }
                Op::Abort => return Ok(Outcome::Abort),
                Op::Exit { code } => return Ok(Outcome::Exit(get(&stack[top], code) as i32)),
                Op::Panic { msg, arg } => {
                    let m = match arg {
                        Some(v) => format!("{}: {}", msg, get(&stack[top], v)),
                        None => msg.clone(),
                    };
                    return Ok(Outcome::Panic(m));
                }
                Op::Arith { op, mode, a, b } => {
                    let (x, y) = (get(&stack[top], a), get(&stack[top], b));
                    match arith(*op, *mode, inst.ty, x, y) {
                        Ok(v) => v,
                        Err(msg) => return Ok(Outcome::Panic(msg)),
                    }
                }
                Op::FArith { op, a, b } => kir_scalar::farith(*op, inst.ty, get(&stack[top], a), get(&stack[top], b)),
                Op::Cmp { cc, ty, a, b } => kir_scalar::cmp(*cc, *ty, get(&stack[top], a), get(&stack[top], b)) as i128,
                Op::Shift { left, a, n } => kir_scalar::shift(*left, inst.ty, get(&stack[top], a), get(&stack[top], n)),
                Op::MinMax { max, a, b } => kir_scalar::minmax(*max, inst.ty, get(&stack[top], a), get(&stack[top], b)),
                Op::FUn { f, src, a } => kir_scalar::funary(*f, *src, inst.ty, get(&stack[top], a)),
                Op::FBin { f, a, b } => kir_scalar::fbin(*f, inst.ty, get(&stack[top], a), get(&stack[top], b)),
                Op::Conv { src, a } => kir_scalar::conv(*src, inst.ty, get(&stack[top], a)),
                Op::Bitcast { src, a } => kir_scalar::canon_bits(*src, get(&stack[top], a)),
                Op::BitCount { k, src, a } => kir_scalar::bitcount(*k, *src, get(&stack[top], a)),
                Op::Neg { a, mode } => {
                    let x = get(&stack[top], a);
                    match mode {
                        Mode::Wrap => kir_scalar::wrap_neg(inst.ty, x),
                        _ => {
                            if x == inst.ty.min() {
                                return Ok(Outcome::Panic("attempt to negate with overflow".to_string()));
                            }
                            -x
                        }
                    }
                }
                Op::Not(a) => {
                    let x = get(&stack[top], a);
                    if inst.ty == Ty::Bool {
                        (x == 0) as i128
                    } else {
                        kir_scalar::not_int(inst.ty, x)
                    }
                }
                Op::Bool(bop, a, b) => {
                    // bool は 0 / 1 なので、ビット演算がそのまま論理演算になる。整数は符号拡張した 1 語なので、型の範囲の値を保つ。
                    let (x, y) = (get(&stack[top], a), get(&stack[top], b));
                    match bop {
                        BoolOp::And => x & y,
                        BoolOp::Or => x | y,
                        BoolOp::Xor => x ^ y,
                    }
                }
                Op::Some(a) => {
                    let Ty::Opt(p) = inst.ty else {
                        return Err("some の結果は Option のはず".to_string());
                    };
                    TAG_BIT | pay_word(p, get(&stack[top], a), &mut heap)
                }
                Op::Ok(a) => {
                    let Ty::Res(t0, _) = inst.ty else {
                        return Err("ok の結果は Result のはず".to_string());
                    };
                    pay_word(t0, get(&stack[top], a), &mut heap)
                }
                Op::Err(a) => {
                    let Ty::Res(_, e0) = inst.ty else {
                        return Err("err の結果は Result のはず".to_string());
                    };
                    TAG_BIT | pay_word(e0, get(&stack[top], a), &mut heap)
                }
                Op::Payload(a) => pay_read(inst.ty, get(&stack[top], a) & PAY_MASK, &heap),
                Op::Checked { op, a, b } => checked(*op, inst.ty, get(&stack[top], a), get(&stack[top], b)),
                Op::Call { callee, args } => {
                    if stack.len() >= max_depth {
                        return Ok(Outcome::StackOverflow);
                    }
                    let Some(&ci) = index.get(callee.as_str()) else {
                        return Err(format!("呼び先 {} がない", callee));
                    };
                    let func = &m.funcs[ci];
                    if special[ci] {
                        let argv: Vec<i128> = args.iter().map(|a| get(&stack[top], a)).collect();
                        let put = |stack: &mut Vec<Frame>, v: i128| {
                            stack[top].vals[inst.dst as usize] = v;
                            stack[top].defd[inst.dst as usize] = true;
                        };
                        match co.pre_call(callee, &argv, &bm, &globals)? {
                            co::Step::Normal => {}
                            co::Step::Value(v) => {
                                put(&mut stack, v);
                                continue;
                            }
                            co::Step::Spawn(idx) => {
                                let Some(ex) = exec_idx else { return Err("ksn.thr.exec がない".into()) };
                                co.add_worker(idx, enter(ex, &[idx as i128], None, 0, bm.mem.len()));
                                put(&mut stack, 0);
                                continue;
                            }
                            co::Step::Switch(st, res) => {
                                match res {
                                    co::Res::After => put(&mut stack, 0),
                                    co::Res::Rewind => stack[top].ip -= 1,
                                    co::Res::Here => {
                                        stack[top].ip -= 1;
                                        co.set_resume_here();
                                    }
                                }
                                co.switch(st, &mut stack, &mut heap, &mut tls)?;
                                continue;
                            }
                        }
                    }
                    if func.link.is_some() {
                        let argv: Vec<i128> = args.iter().map(|a| get(&stack[top], a)).collect();
                        // 外部の関数の解決・呼び出しの失敗は panic (終了コード 101。VM と同じ)。
                        let result = match extern_call_in(func, &argv, Some(&mut bm)) {
                            Ok(r) => r,
                            // 「未対応」の止めは panic (101) ではなく `Err` (rc 3。engine_compare が基準なしに数える)。
                            Err(msg) if msg.contains("未対応") => return Err(msg),
                            Err(msg) => return Ok(Outcome::Panic(msg)),
                        };
                        stack[top].vals[inst.dst as usize] = result;
                        stack[top].defd[inst.dst as usize] = true;
                        continue;
                    }
                    let argv: Vec<i128> = args.iter().map(|a| get(&stack[top], a)).collect();
                    stack.push(enter(ci, &argv, Some(inst.dst), heap.len(), bm.mem.len()));
                    continue;
                }
                Op::CallIndirect { f, args, .. } => {
                    if stack.len() >= max_depth {
                        return Ok(Outcome::StackOverflow);
                    }
                    let fv = get(&stack[top], f);
                    if fv < 1 || fv as usize > m.funcs.len() {
                        return Err(format!("間接呼び出しの関数値 {} が不正", fv));
                    }
                    let ci = fv as usize - 1;
                    if m.funcs[ci].link.is_some() {
                        return Err("間接呼び出しは extern 関数を呼べない".to_string());
                    }
                    let argv: Vec<i128> = args.iter().map(|a| get(&stack[top], a)).collect();
                    stack.push(enter(ci, &argv, Some(inst.dst), heap.len(), bm.mem.len()));
                    continue;
                }
                Op::FnAddr { callee } => match index.get(callee.as_str()) {
                    Some(&ci) => ci as i128 + 1,
                    None => return Err(format!("fnaddr の呼び先 {} がない", callee)),
                },
                Op::Make { variant, fields } => {
                    let Ty::Agg(ai) = inst.ty else {
                        return Err("make の結果が集成体でない".to_string());
                    };
                    let d = &m.aggs[ai as usize];
                    let mut buf = vec![0u8; d.size as usize];
                    let fdefs: &[Field] = match (&d.kind, variant) {
                        (AggKind::Enum(vs), Some(k)) => {
                            buf[0..4].copy_from_slice(&(*k as i32).to_le_bytes());
                            &vs[*k as usize].fields
                        }
                        (AggKind::Struct(fs) | AggKind::Tuple(fs), None) => fs,
                        _ => return Err("make の変種が集成体の種類と合わない".to_string()),
                    };
                    for (fd, a) in fdefs.iter().zip(fields) {
                        let v = get(&stack[top], a);
                        write_val(&mut buf, fd.off as usize, &m.aggs, fd.ty, v, &heap)?;
                    }
                    heap.push(buf);
                    (heap.len() - 1) as i128
                }
                Op::Field { a, off } => {
                    let h = get(&stack[top], a) as usize;
                    let o = *off as usize;
                    // タグが別の腕の値を、判定の前に読むことがある (`Option<Vec>` の `None` のペイロード)。
                    // 項目が無い・短いときは 0 のバイト列として読む (判定の後で使われることはない)。
                    let zero = vec![0u8; 16];
                    let blob: &Vec<u8> = match heap.get(h) {
                        Some(b) if b.len() >= o + size_of(&m.aggs, inst.ty) as usize => b,
                        _ => &zero,
                    };
                    let missing = std::ptr::eq(blob, &zero);
                    let o = if missing { 0 } else { o };
                    match inst.ty {
                        Ty::Agg(ai) => {
                            let n = m.aggs[ai as usize].size as usize;
                            let sub = if missing { vec![0u8; n] } else { blob[o..o + n].to_vec() };
                            heap.push(sub);
                            (heap.len() - 1) as i128
                        }
                        // 項目が無いときは `None` (タグが別の腕の値を読むことがある)。
                        Ty::Opt(_) | Ty::Res(..) if missing => 0,
                        t @ (Ty::Opt(_) | Ty::Res(..)) => {
                            let raw = blob[o..o + size_of(&m.aggs, t) as usize].to_vec();
                            read_val(&raw, 0, &m.aggs, t, &mut heap)?
                        }
                        t => read_scalar(blob, o, t),
                    }
                }
                Op::SetField { a, off, v } => {
                    let h = get(&stack[top], a) as usize;
                    let Ty::Agg(ai) = inst.ty else {
                        return Err("setfield の結果が集成体でない".to_string());
                    };
                    let d = &m.aggs[ai as usize];
                    let Some(fty) = field_ty_at(d, *off) else {
                        return Err("setfield のフィールドがない".to_string());
                    };
                    let mut buf = heap.get(h).cloned().ok_or_else(|| format!("setfield の項目 {} がない", h))?;
                    let vv = get(&stack[top], v);
                    write_val(&mut buf, *off as usize, &m.aggs, fty, vv, &heap)?;
                    heap.push(buf);
                    (heap.len() - 1) as i128
                }
                Op::Tag(a) => {
                    // 結果の型で区別する: i32 なら集成体の列挙型 (置き場の添字)、bool なら Option / Result (タグのビット)。
                    let v = get(&stack[top], a);
                    if inst.ty == Ty::I32 {
                        let h = v as usize;
                        match heap.get(h).and_then(|b| b.get(0..4)) {
                            Some(t) => i32::from_le_bytes([t[0], t[1], t[2], t[3]]) as i128,
                            None => return Err(format!("列挙型の項目 {} がない・短い", h)),
                        }
                    } else {
                        (v & TAG_BIT != 0) as i128
                    }
                }
                Op::Alloca => {
                    // スタックスロットはバイト記憶の領域 (関数が戻るときに解放する)。大きさは指す先の型の幅。
                    let Ty::Ref(_, p) = inst.ty else {
                        return Err("alloca の結果が参照でない".to_string());
                    };
                    let a = bm.alloc_zeroed(size_of(&m.aggs, p.ty()) as usize);
                    stack[top].allocs.push(a);
                    a
                }
                Op::Load(p) => {
                    let a = get(&stack[top], p);
                    mem_load(&bm, &mut heap, inst.ty, a)?
                }
                Op::Store { ptr, val } => {
                    let (a, v) = (get(&stack[top], ptr), get(&stack[top], val));
                    mem_store(&mut bm, &heap, vtys[fi][*val as usize], a, v)?;
                    0
                }
                Op::FieldAddr { a, off } => get(&stack[top], a) + *off as i128,
                Op::AsShared(p) | Op::Reborrow(p) | Op::Borrow { a: p, .. } => get(&stack[top], p),
                Op::ScopeEnd(_) | Op::Carry { .. } | Op::Own { .. } | Op::EffNote { .. } => 0,
                Op::FnPtr { .. } => 0,
            };
            stack[top].vals[inst.dst as usize] = result;
            stack[top].defd[inst.dst as usize] = true;
            continue;
        }
        // 終端命令
        match &blk.term {
            Term::Br((t, targs)) => {
                undefined(&stack[top], &func.key, targs)?;
                jump(&mut stack[top], m, fi, *t, targs);
            }
            Term::BrIf(c, (t1, a1), (t2, a2)) => {
                undefined(&stack[top], &func.key, &[*c])?;
                undefined(&stack[top], &func.key, a1)?;
                undefined(&stack[top], &func.key, a2)?;
                if stack[top].vals[*c as usize] != 0 {
                    jump(&mut stack[top], m, fi, *t1, a1);
                } else {
                    jump(&mut stack[top], m, fi, *t2, a2);
                }
            }
            Term::Ret(v) => {
                undefined(&stack[top], &func.key, &[*v])?;
                let mut val = stack[top].vals[*v as usize];
                let done = stack.pop().expect("フレーム");
                for a in &done.allocs {
                    bm.release(*a);
                }
                // 戻る関数が作った置き場の項目は捨てる。戻り値が参照する項目だけは、呼び出し元の置き場へ複製して残す。
                if has_heap(func.ret) {
                    let blobs = heap.split_off(done.hbase);
                    let mut out: Vec<Vec<u8>> = vec![];
                    val = relocate(func.ret, val, &blobs, done.hbase, &mut out);
                    heap.extend(out);
                } else {
                    heap.truncate(done.hbase);
                }
                // 関数の終わりで、この呼び出しが作った領域が漏れていないかを検査する (所有の下ろしの誤りをその関数で捕まえる)。
                let roots: Vec<i128> = if func.ret == Ty::Ptr(0) { vec![val] } else { vec![] };
                let blobs: &[Vec<u8>] = if has_heap(func.ret) { &heap[done.hbase.min(heap.len())..] } else { &[] };
                // 協調ワーカーがいるあいだは、ほかのワーカーの確保を漏れと見てしまうので検査しない (VM にこの検査はない)。
                if let Err(why) = bm.check_leaks(done.mem_base, &roots, blobs).or_else(|e| if co.multi() { Ok(()) } else { Err(e) }) {
                    return Err(format!("関数 {} の終わりで{}", func.key, why));
                }
                if stack.is_empty() && !co.is_main() {
                    // 協調ワーカーの入口が戻った: 終わりを印して別のワーカーへ。
                    co.finish(&mut stack, &mut heap, &mut tls)?;
                    continue;
                }
                match stack.last_mut() {
                    None => {
                        if in_debug {
                            // 入口の Err の表示が終わった: 表示を `Error: ` の 1 行にして終了コード 1 (VM の `run_entry` と同じ)。
                            let shown = PANIC_BUF.lock().unwrap_or_else(|e| e.into_inner()).replace(vec![]).unwrap_or_default();
                            crate::diag::report("Error", &shown);
                            return Ok(Outcome::Exit(1));
                        }
                        if let (true, Ty::Res(_, e)) = (main, func.ret) {
                            if val & TAG_BIT != 0 {
                                let Some(&dk) = index.get(crate::kir_lower::debug::ENTRY_DEBUG) else {
                                    return Err("入口の Err の表示の関数 (ksn.entry.debug) がない".to_string());
                                };
                                let ev = pay_read(e.ty(), val & PAY_MASK, &heap);
                                // 表示の出力は PANIC_BUF に溜める (診断の上限つきの 1 行にするため)。
                                *PANIC_BUF.lock().unwrap_or_else(|e| e.into_inner()) = Some(vec![]);
                                stack.push(enter(dk, &[ev], None, heap.len(), bm.mem.len()));
                                in_debug = true;
                                continue;
                            }
                        }
                        // 正常終了では、解放されていない領域があってはならない (所有の下ろしの誤り)。
                        let n = bm.leaks();
                        if n > 0 && !co.multi() {
                            return Err(format!("解放されていない領域が {} 個ある", n));
                        }
                        // const の評価 (`run_const`): 集成体の評価結果のバイト列を残す (const_eval が畳む値を読む)。
                        if agg_ret && matches!(func.ret, Ty::Agg(_)) {
                            let bytes = encode_val(&m.aggs, &heap, func.ret, val)?;
                            LAST_AGG.with(|l| *l.borrow_mut() = Some((func.ret, bytes)));
                        }
                        return Ok(Outcome::Value(val));
                    }
                    Some(caller) => {
                        if let Some(d) = done.dst {
                            caller.vals[d as usize] = val;
                            caller.defd[d as usize] = true;
                        }
                    }
                }
            }
            Term::Unreachable => return Err("到達しないブロックに入った".to_string()),
        }
    }
}

/// `vs` のどれかが未定義 (定義される前の読み) なら内部エラー。
fn undefined(fr: &Frame, key: &str, vs: &[VId]) -> Result<(), String> {
    match vs.iter().find(|v| !fr.defd[**v as usize]) {
        Some(v) => Err(format!("内部エラー: 関数 {} の %{} が定義される前に読まれた (定義が使用を支配しない)", key, v)),
        None => Ok(()),
    }
}

/// 移動先のブロックへ入る。引数は移動の前の値で受け取る (並列代入)。
fn jump(fr: &mut Frame, m: &Module, fi: usize, t: usize, args: &[VId]) {
    let vals: Vec<i128> = args.iter().map(|a| fr.vals[*a as usize]).collect();
    let params = &m.funcs[fi].blocks[t].params;
    for ((p, _), v) in params.iter().zip(vals) {
        fr.vals[*p as usize] = v;
        fr.defd[*p as usize] = true;
    }
    fr.blk = t;
    fr.ip = 0;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kir::{Block, Func, Inst, Pay, Ty};

    #[test]
    fn arith_matches_interpreter_messages() {
        assert_eq!(arith(Aop::Add, Mode::Trap, Ty::U8, 200, 100), Err("attempt to add with overflow".into()));
        assert_eq!(arith(Aop::Sub, Mode::Trap, Ty::U32, 0, 1), Err("attempt to subtract with overflow".into()));
        assert_eq!(arith(Aop::Div, Mode::Trap, Ty::I8, 1, 0), Err("attempt to divide by zero".into()));
        assert_eq!(arith(Aop::Div, Mode::Trap, Ty::I8, -128, -1), Err("attempt to divide with overflow".into()));
        assert_eq!(arith(Aop::Rem, Mode::Trap, Ty::I8, 1, 0), Err("attempt to calculate the remainder with a divisor of zero".into()));
        assert_eq!(arith(Aop::Mul, Mode::Wrap, Ty::U8, 16, 17), Ok(16));
    }

    #[test]
    fn min_rem_minus_one_overflows_for_every_signed_width() {
        // 案 A: 符号付きの `MIN % -1` は割り算が溢れるので余りも溢れ (`checked_rem` は None)。
        let rem = "attempt to calculate the remainder with overflow";
        assert_eq!(arith(Aop::Rem, Mode::Trap, Ty::I8, -128, -1), Err(rem.into()));
        assert_eq!(arith(Aop::Rem, Mode::Trap, Ty::I16, i16::MIN as i128, -1), Err(rem.into()));
        assert_eq!(arith(Aop::Rem, Mode::Trap, Ty::I32, i32::MIN as i128, -1), Err(rem.into()));
        assert_eq!(arith(Aop::Rem, Mode::Trap, Ty::I64, i64::MIN as i128, -1), Err(rem.into()));
        assert_eq!(arith(Aop::Rem, Mode::Trap, Ty::I128, i128::MIN, -1), Err(rem.into()));
        assert_eq!(arith(Aop::Rem, Mode::Trap, Ty::I8, -7, 2), Ok(-1));
        assert_eq!(checked(Aop::Rem, Ty::Opt(Pay::I8), -128, -1), 0);
    }

    #[test]
    fn arith_saturates_and_handles_128_bits() {
        assert_eq!(arith(Aop::Add, Mode::Sat, Ty::U8, 250, 10), Ok(255));
        assert_eq!(arith(Aop::Sub, Mode::Sat, Ty::U8, 3, 10), Ok(0));
        assert_eq!(arith(Aop::Add, Mode::Sat, Ty::I128, i128::MIN, i128::MIN), Ok(i128::MIN));
        assert_eq!(arith(Aop::Add, Mode::Sat, Ty::I128, i128::MAX, 1), Ok(i128::MAX));
        assert_eq!(arith(Aop::Mul, Mode::Sat, Ty::I128, i128::MIN, 2), Ok(i128::MIN));
        // u128 の最大値 (-1 のビットパターン) に 1 を足すと panic、wrap は 0
        assert_eq!(arith(Aop::Add, Mode::Trap, Ty::U128, -1, 1), Err("attempt to add with overflow".into()));
        assert_eq!(arith(Aop::Add, Mode::Wrap, Ty::U128, -1, 1), Ok(0));
    }

    /// `fn f(n: u64) -> u64`: 引数を 1 つ減らして呼ぶ再帰 (深さの検査用)。
    fn deep() -> Module {
        let f = Func {
            fqn: "t.deep".into(),
            key: "t.deep".into(),
            uses: vec![],
            may_panic: false,
            stack: None,
            ret: Ty::U64,
            link: None,
            origin: crate::kir::Origin::User, full_power: false,
            blocks: vec![Block {
                params: vec![(0, Ty::U64)],
                insts: vec![
                    Inst { dst: 1, ty: Ty::U64, op: Op::Const(1) },
                    Inst { dst: 2, ty: Ty::U64, op: Op::Call { callee: "t.deep".into(), args: vec![0] } },
                ],
                term: Term::Ret(2),
            }],
        };
        Module { funcs: vec![f], ..Default::default() }
    }

    /// テキストの 1 関数のモジュールを実行する (鍵は関数名)。
    fn exec(text: &str, key: &str) -> Result<Outcome, String> {
        let m = crate::kir::parse_module(text).expect("parse");
        run(&m, key, &[])
    }

    #[test]
    fn nested_field_addresses_read_and_write_in_the_byte_memory() {
        // 集成体を alloca に置き、入れ子のフィールドのアドレス (`fieldaddr`) を通して書き換える。他のフィールドは変わらない。
        let text = "kir 2

agg#0 struct pt size=8 align=4 {x:i32@0 y:i32@4}
agg#1 struct line size=20 align=4 {a:agg#0@0 b:agg#0@8 n:u32@16}

fn t.nested key=t.nested uses=[] panics=never stack=- ret=i32
  b0():
    %0: mutref<agg#1> = alloca
    %1: i32 = const.i32 1
    %2: i32 = const.i32 2
    %3: agg#0 = make(%1, %2)
    %4: agg#0 = make(%2, %1)
    %5: u32 = const.u32 9
    %6: agg#1 = make(%3, %4, %5)
    %7: unit = store %0, %6
    %8: mutref<agg#0> = fieldaddr %0, +8
    %9: mutref<i32> = fieldaddr %8, +4
    %10: i32 = const.i32 40
    %11: unit = store %9, %10
    %12: agg#1 = load %0
    %13: agg#0 = field %12, +8
    %14: i32 = field %13, +4
    %15: agg#0 = field %12, +0
    %16: i32 = field %15, +0
    %17: i32 = add.i32.wrap %14, %16
    ret %17
end t.nested
";
        assert_eq!(exec(text, "t.nested"), Ok(Outcome::Value(41)));
        // 共有参照 ref<T> への store は検査が拒む。
        let bad = text.replace("%9: mutref<i32> = fieldaddr %8, +4", "%9: ref<i32> = fieldaddr %8, +4");
        let m = crate::kir::parse_module(&bad).expect("parse");
        assert!(!crate::kir::verify_module(&m).is_empty());
    }

    #[test]
    fn heap_round_trip_and_realloc_keep_contents() {
        let t = crate::kir::MEM_TEXT;
        assert_eq!(exec(t, "t.mem"), Ok(Outcome::Value(77)));
    }

    #[test]
    fn leaks_and_bad_frees_are_reported() {
        let leak = "kir 2

fn t.leak key=t.leak uses=[alloc] panics=never stack=- ret=unit
  b0():
    %0: usize = const.usize 8
    %1: ptr = heap.alloc %0
    %2: unit = const.unit ()
    ret %2
end t.leak
";
        assert_eq!(exec(leak, "t.leak"), Err("関数 t.leak の終わりで1 個の領域が解放されず、戻り値からも指されていない".to_string()));
        let twice = leak.replace("    %2: unit = const.unit ()\n    ret %2", "    %2: unit = heap.free %1\n    %3: unit = heap.free %1\n    ret %2")
            .replace("t.leak", "t.twice");
        assert!(exec(&twice, "t.twice").unwrap_err().contains("不正な解放"));
    }

    #[test]
    fn reading_uninitialized_heap_bytes_is_an_internal_error() {
        // `heap.alloc` の領域は未初期化 (malloc と同じ)。書く前に読むと内部エラー。`frame.bytes` は 0 で埋めてあるので読める。
        let src = "kir 2

fn t.raw key=t.raw uses=[alloc] panics=never stack=- ret=u8
  b0():
    %0: usize = const.usize 4
    %1: ptr = heap.alloc %0
    %2: u8 = mem.load.u8 %1 +0
    %3: unit = heap.free %1
    ret %2
end t.raw

fn t.frame key=t.frame uses=[] panics=never stack=- ret=u8
  b0():
    %0: ptr = frame.bytes 4
    %1: u8 = mem.load.u8 %0 +3
    ret %1
end t.frame
";
        assert!(exec(src, "t.raw").unwrap_err().contains("未初期化"));
        assert_eq!(exec(src, "t.frame"), Ok(Outcome::Value(0)));
        // `heap.realloc` で増えた部分は未初期化、引き継いだ部分は書かれたまま。
        let grow = "kir 2

fn t.grow key=t.grow uses=[alloc] panics=never stack=- ret=u8
  b0():
    %0: usize = const.usize 2
    %1: ptr = heap.alloc %0
    %2: u8 = const.u8 9
    %3: unit = mem.store.u8 %1 +1, %2
    %4: usize = const.usize 8
    %5: ptr = heap.realloc %1, %4
    %6: u8 = mem.load.u8 %5 +1
    %7: unit = heap.free %5
    ret %6
end t.grow
";
        assert_eq!(exec(grow, "t.grow"), Ok(Outcome::Value(9)));
        let tail = grow.replace("mem.load.u8 %5 +1", "mem.load.u8 %5 +5");
        assert!(exec(&tail, "t.grow").unwrap_err().contains("未初期化"));
    }

    #[test]
    fn reading_a_value_before_its_definition_is_an_internal_error() {
        // %2 は b1 でだけ定義されるのに、b2 (b1 を通らない経路もある) で読む。定義が使用を支配しないので、通らなかった経路で内部エラー。
        let src = "kir 2

fn t.dom key=t.dom uses=[] panics=never stack=- ret=u8
  b0(%0: bool):
    br_if %0, b1(), b2()
  b1():
    %2: u8 = const.u8 7
    br b2()
  b2():
    ret %2
end t.dom
";
        let m = crate::kir::parse_module(src).expect("parse");
        assert_eq!(run(&m, "t.dom", &[1]), Ok(Outcome::Value(7)));
        assert!(run(&m, "t.dom", &[0]).unwrap_err().contains("定義される前に読まれた"));
    }

    #[test]
    fn option_and_result_bytes_round_trip() {
        use crate::kir::Pay;
        // 入れ子の Option<Option<u64>>・Result<u64, bool>・集成体 (24 バイト) を持つ Option の、バイト列への往復 (幅は size_of、タグは枠の上の 1 ビット)。
        static INNER: Pay = Pay::Opt(&Pay::U64);
        let aggs = vec![AggDef { name: "tri".into(), size: 24, align: 8, kind: AggKind::Struct(vec![]), range: None }];
        let mut heap: Vec<Vec<u8>> = vec![vec![7u8; 24]];
        let nested = Ty::Opt(INNER);
        let inner_v = TAG_BIT | 5;
        let w = pay_word(INNER, inner_v, &mut heap);
        for (t, v) in [
            (nested, TAG_BIT | w),
            (Ty::Opt(Pay::U64), 0),
            (Ty::Res(Pay::U64, Pay::Bool), TAG_BIT | 1),
            (Ty::Res(Pay::U64, Pay::Bool), 9),
            (Ty::Opt(Pay::Agg(0)), TAG_BIT),
        ] {
            let bytes = encode_val(&aggs, &heap, t, v).unwrap();
            assert_eq!(bytes.len(), size_of(&aggs, t) as usize);
            let mut h2 = heap.clone();
            let back = decode_val(&aggs, &mut h2, t, &bytes).unwrap();
            assert_eq!(encode_val(&aggs, &h2, t, back).unwrap(), bytes, "{:?}", t);
        }
        assert_eq!(size_of(&aggs, Ty::Opt(Pay::Agg(0))), 32);
        assert!(encode_val(&aggs, &[], Ty::Agg(0), 3).is_err());
    }

    #[test]
    fn out_of_bounds_access_is_a_panic_like_the_vm() {
        let src = "kir 2

fn t.oob key=t.oob uses=[alloc] panics=never stack=- ret=u8
  b0():
    %0: usize = const.usize 2
    %1: ptr = heap.alloc %0
    %2: usize = const.usize 2
    %3: ptr = ptr.add %1, %2
    %4: u8 = mem.load.u8 %3 +0
    %5: unit = heap.free %1
    ret %4
end t.oob
";
        // VM と同じ意味 (panic、終了コード 101)。内部エラー (Err) ではない。
        assert!(matches!(exec(src, "t.oob"), Ok(Outcome::Panic(m)) if m.starts_with("不正なメモリアクセス")));
    }

    #[test]
    fn a_leak_is_reported_at_the_end_of_the_function_that_made_it() {
        // 呼び先が確保して解放せずに戻る: 呼び出し元の終わりを待たず、呼び先の終わりで報告する。
        let src = "kir 2

fn t.mk key=t.mk uses=[alloc] panics=never stack=- ret=unit
  b0():
    %0: usize = const.usize 8
    %1: ptr = heap.alloc %0
    %2: unit = const.unit ()
    ret %2
end t.mk

fn t.outer key=t.outer uses=[alloc] panics=never stack=- ret=unit
  b0():
    %0: unit = call t.mk()
    ret %0
end t.outer
";
        let e = exec(src, "t.outer").unwrap_err();
        assert!(e.contains("関数 t.mk の終わり"), "{}", e);
    }

    #[test]
    fn a_region_returned_to_the_caller_or_stored_in_its_header_is_not_a_leak() {
        // 確保した領域を戻り値で返し (呼び出し元が解放)、または呼び出し元のヘッダに書いて渡す形は漏れではない。
        let src = "kir 2

fn t.give key=t.give uses=[alloc] panics=never stack=- ret=ptr
  b0():
    %0: usize = const.usize 8
    %1: ptr = heap.alloc %0
    ret %1
end t.give

fn t.fill key=t.fill uses=[alloc] panics=never stack=- ret=unit
  b0(%0: ptr):
    %1: usize = const.usize 8
    %2: ptr = heap.alloc %1
    %3: unit = mem.store.ptr %0 +0, %2
    %4: unit = const.unit ()
    ret %4
end t.fill

fn t.outer key=t.outer uses=[alloc] panics=never stack=- ret=unit
  b0():
    %0: ptr = frame.bytes 8
    %1: unit = call t.fill(%0)
    %2: ptr = mem.load.ptr %0 +0
    %3: unit = heap.free %2
    %4: ptr = call t.give()
    %5: unit = heap.free %4
    ret %1
end t.outer
";
        assert_eq!(exec(src, "t.outer"), Ok(Outcome::Value(0)));
    }

    #[test]
    fn frame_allocas_are_released_on_return() {
        let src = "kir 2

fn t.inner key=t.inner uses=[] panics=never stack=- ret=u8
  b0():
    %0: ptr = frame.bytes 4
    %1: u8 = const.u8 9
    %2: unit = mem.store.u8 %0 +3, %1
    %3: u8 = mem.load.u8 %0 +3
    ret %3
end t.inner

fn t.outer key=t.outer uses=[] panics=never stack=- ret=u8
  b0():
    %0: u8 = call t.inner()
    ret %0
end t.outer
";
        assert_eq!(exec(src, "t.outer"), Ok(Outcome::Value(9)));
    }

    #[test]
    fn bounds_check_reports_the_interpreter_message() {
        let src = "kir 2

fn t.bc key=t.bc uses=[] panics=may stack=- ret=unit
  b0():
    %0: usize = const.usize 2
    %1: usize = const.usize 5
    %2: unit = index.check %1, %0
    ret %2
end t.bc
";
        assert_eq!(
            exec(src, "t.bc"),
            Ok(Outcome::Panic("index out of bounds: the len is 2 but the index is 5".to_string()))
        );
    }

    #[test]
    fn data_is_static_and_not_a_leak() {
        let src = "kir 2

fn t.d key=t.d uses=[] panics=never stack=- ret=u8
  b0():
    %0: ptr = static.bytes 0102
    %1: usize = const.usize 1
    %2: ptr = ptr.add %0, %1
    %3: u8 = mem.load.u8 %2 +0
    ret %3
end t.d
";
        assert_eq!(exec(src, "t.d"), Ok(Outcome::Value(2)));
    }

    #[test]
    fn deep_recursion_reports_stack_overflow() {
        assert_eq!(run(&deep(), "t.deep", &[1]), Ok(Outcome::StackOverflow));
    }
}
