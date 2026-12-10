//! 参照実行器の協調ワーカー (`std.task.block_on_threads` の意味。VM の `vm/run/cosched.rs` と `rtsys.rs` の `ksn.mt.*` と同じ規則。設計_VM一本化.md 7.4)。
//! ワーカーは OS スレッドではなく、それぞれが自分のフレーム列・集成体の置き場・スレッドごとの大域 (`ksn.task.*`・`ksn.wrap.pend`) を持つ
//! コルーチンで、切り替えは切り替え点 (呼び出しの名前で決まる。`SchedK`) だけ。全員が待つと deadlock (呼び出しを本来どおり実行して panic、101)。
//! I/O の待ち (epoll) は持たない (kir_exec の `ksn.io.*` は従来どおり KIR の本体)。

use super::{ByteMem, Frame};
use crate::vm::bc::{Rt, SchedK};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// `ksn.mt.*` の取っ手の印 (`sysrt.c` の `KSN_MT_MARK`)。下位は項目の番号 + 1。
const MARK: i128 = 1 << 62;
/// スレッド表 `ksn.thr` の 1 項目の大きさ (`kir_lower_thread.rs` の `ESZ`)。
const ESZ: i128 = 24 + 64 + 64;

/// ワーカー入口の鍵 `ksn.task.worker` の FNV-1a (`kir_lower_thread::tag_of`)。
fn worker_tag() -> u64 {
    "ksn.task.worker".bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// スレッドごとの大域か (VM の `prog.tls` と同じ名前の決め方)。
pub(super) fn is_tls(name: &str) -> bool {
    name.starts_with("ksn.task.") || name == "ksn.wrap.pend"
}

struct MtItem {
    fp: i128,
    tag: u32,
    /// 0 = 待ち (注入列)、1 = 走行中、2 = 終わり、3 = 取り消し
    state: u32,
    cancel: u32,
}

#[derive(Default)]
struct MtCore {
    items: Vec<MtItem>,
    q: VecDeque<usize>,
    unfinished: i64,
    epoch: i128,
    stop: bool,
    on: bool,
    n: i64,
    idle: i64,
    idle_ep: i128,
    sess: i128,
    thr: Vec<usize>,
}

#[derive(Clone, Copy)]
pub(super) enum CoSt {
    Run,
    Sleep(Instant),
    /// 状態が変わる (`progress` が進む) まで待つ。
    Poll(u64),
    /// 実行器の眠り (`ksn.mt.sleep(seen)`)。世代が進むか止めの旗まで。
    MtIdle(i128),
    /// スレッド項目 `idx` のワーカーの終わりまで。
    Join(usize),
    Done,
}

/// 切り替えのあとの再開位置。
pub(super) enum Res {
    /// 呼び出しを実行し直す (条件を見直す)。
    Rewind,
    /// 呼び出しをそのまま実行する (切り替え点を見直さない)。
    Here,
    /// 呼び出しを飛ばす。
    After,
}

/// 呼び出しの前の処理の結果。
pub(super) enum Step {
    /// 本来の呼び出しを実行する。
    Normal,
    /// 呼び出しの結果 (実行せずに置く)。
    Value(i128),
    /// 新しいワーカー (スレッド項目 `idx`) を作り、呼び出しは飛ばす。
    Spawn(usize),
    Switch(CoSt, Res),
}

pub(super) struct Co {
    stack: Vec<Frame>,
    heap: Vec<Vec<u8>>,
    tls: HashMap<String, i128>,
    st: CoSt,
    idx: usize,
    idle_seen: i128,
    /// 切り替えから戻ったら、最初の呼び出しの切り替え点を見ない (`Res::Here`)。
    resume_here: bool,
}

#[derive(Default)]
pub(super) struct Sched {
    mt: MtCore,
    cos: Vec<Co>,
    cur: usize,
    progress: u64,
    pre: u64,
    giveup: bool,
    next_sess: i128,
    /// 協調ワーカーを作ったことがある (終わった後も立ったまま)。
    used: bool,
}

impl Sched {
    /// 協調ワーカーを作ったことがあるか (あれば、漏れの検査 (他のワーカーの確保を漏れと見る) は外す)。
    pub(super) fn multi(&self) -> bool {
        self.used
    }

    pub(super) fn is_main(&self) -> bool {
        self.cur == 0
    }

    fn coop(&self) -> bool {
        self.mt.on && self.cos.len() > 1
    }

    fn co_done(&self, idx: usize) -> Option<bool> {
        // 項目の番号は join・release の後に使い回すので、同じ番号の一番新しいワーカーを見る。
        self.cos.iter().rfind(|c| c.idx == idx && c.idx != usize::MAX).map(|c| matches!(c.st, CoSt::Done))
    }

    fn ready(&self, c: &Co, now: Instant) -> bool {
        match c.st {
            CoSt::Run => true,
            CoSt::Sleep(t) => t <= now,
            CoSt::Poll(s) => s != self.progress,
            CoSt::MtIdle(s) => self.mt.epoch + 1 != s || self.mt.stop,
            CoSt::Join(j) => self.co_done(j) == Some(true),
            CoSt::Done => false,
        }
    }

    fn init(&mut self) {
        if self.cos.is_empty() {
            self.cos.push(Co { stack: vec![], heap: vec![], tls: HashMap::new(), st: CoSt::Run, idx: usize::MAX, idle_seen: 0, resume_here: false });
        }
    }

    /// 新しいワーカー (スレッド項目 `idx`、最初のフレーム `fr`) を足す。
    pub(super) fn add_worker(&mut self, idx: usize, fr: Frame) {
        self.init();
        self.used = true;
        self.cos.push(Co { stack: vec![fr], heap: vec![], tls: HashMap::new(), st: CoSt::Run, idx, idle_seen: 0, resume_here: false });
    }

    /// 今のワーカーを `st` で止めて次のワーカーへ切り替える (`stack`・`heap`・`tls` が今のワーカーの状態)。
    pub(super) fn switch(&mut self, st: CoSt, stack: &mut Vec<Frame>, heap: &mut Vec<Vec<u8>>, tls: &mut HashMap<String, i128>) -> Result<(), String> {
        let me = self.cur;
        let n = self.cos.len();
        self.cos[me].st = st;
        let next = loop {
            let now = Instant::now();
            if let Some(i) = (1..=n).map(|k| (me + k) % n).find(|&i| self.ready(&self.cos[i], now)) {
                if matches!(self.cos[i].st, CoSt::Sleep(_)) {
                    self.progress += 1;
                }
                break i;
            }
            // 走れる者がいない: 眠りの期限まで待つ。
            let sl = self.cos.iter().filter_map(|c| if let CoSt::Sleep(t) = c.st { Some(t) } else { None }).min();
            if let Some(t) = sl {
                std::thread::sleep(t.saturating_duration_since(now));
                continue;
            }
            // 全員が待つ: deadlock。実行器の眠りがあればそれに全員待ちを知らせ、なければ待っている者に本来の呼び出し (panic する) を実行させる。
            let order = || (1..=n).map(|k| (me + k) % n);
            let i = order().find(|&i| matches!(self.cos[i].st, CoSt::MtIdle(_))).or_else(|| order().find(|&i| matches!(self.cos[i].st, CoSt::Poll(_) | CoSt::Join(_))));
            let Some(i) = i else { return Err("協調ワーカー: 走れる者がいない".into()) };
            self.giveup = true;
            break i;
        };
        if next == me {
            self.cos[me].st = CoSt::Run;
            return Ok(());
        }
        for i in [me, next] {
            let c = &mut self.cos[i];
            std::mem::swap(&mut c.stack, stack);
            std::mem::swap(&mut c.heap, heap);
            std::mem::swap(&mut c.tls, tls);
        }
        self.cos[next].st = CoSt::Run;
        self.cur = next;
        Ok(())
    }

    /// 今のワーカーの入口が戻った: 終わりを印して次へ切り替える。
    pub(super) fn finish(&mut self, stack: &mut Vec<Frame>, heap: &mut Vec<Vec<u8>>, tls: &mut HashMap<String, i128>) -> Result<(), String> {
        self.progress += 1;
        self.switch(CoSt::Done, stack, heap, tls)
    }

    pub(super) fn set_resume_here(&mut self) {
        self.cos[self.cur].resume_here = true;
    }

    /// 実行器の眠りの協調版。0 = 起きた、2 = 止め、3 = 全員待ち、`None` = 眠る (命令を実行し直す)。
    fn mt_sleep(&mut self, seen: i128) -> Option<i128> {
        let m = &mut self.mt;
        if m.epoch + 1 != seen || m.stop {
            return Some(if m.stop { 2 } else { 0 });
        }
        if std::mem::take(&mut self.giveup) {
            return Some(3);
        }
        let me = self.cur;
        let m = &mut self.mt;
        if self.cos.len() > 1 {
            if self.cos[me].idle_seen != seen {
                self.cos[me].idle_seen = seen;
                if m.idle_ep != seen {
                    m.idle = 0;
                    m.idle_ep = seen;
                }
                m.idle += 1;
            }
            return if m.idle >= m.n { Some(3) } else { None };
        }
        if m.idle_ep != seen {
            m.idle = 0;
            m.idle_ep = seen;
        }
        m.idle += 1;
        Some(3)
    }

    fn ent_tag(bm: &ByteMem, globals: &HashMap<String, i128>, idx: usize) -> Option<u64> {
        let g = *globals.get("ksn.thr")?;
        let b = bm.read_bytes(g + 8 + idx as i128 * ESZ + 8, 8).ok()?;
        Some(u64::from_le_bytes(b.try_into().ok()?))
    }

    /// `ksn.*` の呼び出しの前の処理: 実行器の核 (`ksn.mt.*`・`ksn.task.session`) は本体を使わずここで答え、切り替え点では切り替えるかを決める。
    pub(super) fn pre_call(&mut self, callee: &str, a: &[i128], bm: &ByteMem, globals: &HashMap<String, i128>) -> Result<Step, String> {
        if let Some((op, n)) = Rt::of(callee) {
            if n == a.len() {
                return self.rt(op, a);
            }
        }
        let Some(k) = SchedK::of(callee) else { return Ok(Step::Normal) };
        if self.cos.get(self.cur).is_some_and(|c| c.resume_here) {
            self.cos[self.cur].resume_here = false;
            return Ok(Step::Normal);
        }
        let sw = |st, res| Ok(Step::Switch(st, res));
        match k {
            SchedK::Prog => {
                self.progress += 1;
                Ok(Step::Normal)
            }
            SchedK::Pre => {
                if self.coop() {
                    self.pre += 1;
                    if self.pre & 63 == 0 {
                        return sw(CoSt::Run, Res::Here);
                    }
                }
                Ok(Step::Normal)
            }
            SchedK::Start => {
                if self.mt.on {
                    self.init();
                    let idx = a[0] as usize;
                    if Self::ent_tag(bm, globals, idx) == Some(worker_tag()) {
                        return Ok(Step::Spawn(idx));
                    }
                }
                Ok(Step::Normal)
            }
            SchedK::Join => match self.co_done(a[0] as usize) {
                None => Ok(Step::Normal),
                Some(true) => Ok(Step::Value(0)),
                Some(false) => {
                    if std::mem::take(&mut self.giveup) {
                        return Ok(Step::Normal);
                    }
                    sw(CoSt::Join(a[0] as usize), Res::Rewind)
                }
            },
            SchedK::Sleep => {
                if !self.coop() {
                    return Ok(Step::Normal);
                }
                let ms = a[0] as u64;
                if ms == 0 {
                    sw(CoSt::Run, Res::After)
                } else {
                    sw(CoSt::Sleep(Instant::now() + Duration::from_millis(ms)), Res::After)
                }
            }
            SchedK::Wait => {
                if !self.coop() || std::mem::take(&mut self.giveup) {
                    return Ok(Step::Normal);
                }
                sw(CoSt::Poll(self.progress), Res::After)
            }
            SchedK::MLock | SchedK::RwRd | SchedK::RwWr => {
                if !self.coop() {
                    return Ok(Step::Normal);
                }
                let w = u32::from_le_bytes(bm.read_bytes(a[0], 4)?.try_into().map_err(|_| "ロック語の読みに失敗")?);
                let held = match k {
                    SchedK::RwRd => w == 0x8000_0000,
                    _ => w != 0,
                };
                if !held {
                    self.pre += 1;
                    if self.pre & 15 == 0 {
                        return sw(CoSt::Run, Res::Here);
                    }
                    return Ok(Step::Normal);
                }
                if std::mem::take(&mut self.giveup) {
                    return Ok(Step::Normal);
                }
                sw(CoSt::Poll(self.progress), Res::Rewind)
            }
        }
    }

    /// 実行器の核の操作 (`vm/run/rtsys.rs` の `rt` の `Mt*` と同じ意味)。
    fn rt(&mut self, op: Rt, a: &[i128]) -> Result<Step, String> {
        let item = |m: &MtCore, id: i128| -> Result<usize, String> {
            let i = (id & !MARK) as usize;
            if i == 0 || i > m.items.len() {
                return Err(format!("ksn.mt: 不正な取っ手 {:#x}", id));
            }
            Ok(i - 1)
        };
        let arg = |i: usize| a.get(i).copied().unwrap_or(0);
        let m = &mut self.mt;
        let v = |x: i128| Ok(Step::Value(x));
        match op {
            Rt::MtMarked => v((arg(0) >= MARK) as i128),
            Rt::MtBegin => {
                let n = (arg(0) as i64).min(64);
                m.items.clear();
                m.q.clear();
                m.unfinished = 0;
                m.stop = false;
                m.idle = 0;
                m.idle_ep = 0;
                self.next_sess += 1;
                m.sess = self.next_sess;
                m.thr.clear();
                m.n = n.max(1);
                m.on = n > 1;
                v(if m.on { n as i128 } else { 0 })
            }
            Rt::MtOn => v(m.on as i128),
            Rt::MtPush => {
                m.items.push(MtItem { fp: arg(1), tag: arg(0) as u32, state: 0, cancel: 0 });
                m.q.push_back(m.items.len() - 1);
                m.unfinished += 1;
                m.epoch += 1;
                v(m.items.len() as i128 | MARK)
            }
            Rt::MtTake => {
                let mut got = 0;
                while let Some(i) = m.q.pop_front() {
                    if m.items[i].state == 0 {
                        m.items[i].state = 1;
                        got = (i + 1) as i128 | MARK;
                        break;
                    }
                }
                v(got)
            }
            Rt::MtFinish => {
                let i = item(m, arg(0))?;
                m.items[i].state = if arg(1) as u32 != 0 { 3 } else { 2 };
                m.unfinished -= 1;
                m.epoch += 1;
                v(0)
            }
            Rt::MtState => v(m.items[item(m, arg(0))?].state as i128),
            Rt::MtFp => v(m.items[item(m, arg(0))?].fp),
            Rt::MtTag => v(m.items[item(m, arg(0))?].tag as i128),
            Rt::MtCancelled => v(m.items[item(m, arg(0))?].cancel as i128),
            Rt::MtCancel => {
                let i = item(m, arg(0))?;
                let mut r = 0;
                match m.items[i].state {
                    0 => {
                        m.items[i].state = 3;
                        m.unfinished -= 1;
                        r = 1;
                        m.epoch += 1;
                    }
                    1 => {
                        m.items[i].cancel = 1;
                        m.epoch += 1;
                    }
                    _ => {}
                }
                v(r)
            }
            Rt::MtClearFp => {
                let i = item(m, arg(0))?;
                m.items[i].fp = 0;
                v(0)
            }
            Rt::MtEpoch => v(m.epoch + 1),
            Rt::MtSleep => match self.mt_sleep(arg(0)) {
                Some(r) => v(r),
                None => Ok(Step::Switch(CoSt::MtIdle(arg(0)), Res::Rewind)),
            },
            Rt::MtStop => {
                m.stop = true;
                m.epoch += 1;
                v(0)
            }
            Rt::MtStopped => v(m.stop as i128),
            Rt::MtUnfinished => v(m.unfinished as i128),
            Rt::MtReg => {
                m.thr.push(arg(0) as usize);
                v(0)
            }
            Rt::MtNthr => v(m.thr.len() as i128),
            Rt::MtThr => v(m.thr.get(arg(0) as usize).copied().unwrap_or(0) as i128),
            Rt::MtEnd => {
                m.items.clear();
                m.q.clear();
                m.on = false;
                if self.cur == 0 {
                    self.cos.truncate(1);
                }
                v(0)
            }
            // 非 mt のときは KIR の本体 (実行器の状態の世代に 1 足す) に任せる。
            Rt::Session if m.on => v(m.sess),
            // I/O の待ち (epoll) は参照実行器にない。KIR の本体 (同期の待ち) を使う。
            _ => Ok(Step::Normal),
        }
    }
}
