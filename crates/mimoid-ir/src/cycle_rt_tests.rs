//! Runs the routines on a simulated heap (ADR 0209).

use super::*;
use crate::mssa::THUNK_STATE_EVALUATING;
use std::collections::BTreeSet;

const TAG_CON: u32 = 7;

/// A flat memory: address 0x1_0000 and up, in 8-byte words.
struct Machine {
    words: Vec<u64>,
    state: [u64; CYCLE_STATE_BYTES / 8],
    used: u64,
    freed: BTreeSet<u64>,
    pages: usize,
    /// Number of `PagesNew` that succeed; `None` for all.
    page_budget: Option<usize>,
    settings: CycleSettings,
    steps: u64,
}

const BASE: u64 = 0x1_0000;

enum Flow {
    Next,
    Break(usize),
    Continue(usize),
    Return,
}

impl Machine {
    fn new(settings: CycleSettings) -> Self {
        Self {
            words: Vec::new(),
            state: [0; CYCLE_STATE_BYTES / 8],
            used: 0,
            freed: BTreeSet::new(),
            pages: 0,
            page_budget: None,
            settings,
            steps: 0,
        }
    }

    fn alloc_words(&mut self, n: usize) -> u64 {
        let at = BASE + 8 * self.words.len() as u64;
        self.words.resize(self.words.len() + n, 0);
        at
    }

    fn at(&self, addr: u64) -> usize {
        assert!(
            addr >= BASE && addr.is_multiple_of(8),
            "bad address {addr:#x}"
        );
        ((addr - BASE) / 8) as usize
    }

    fn load64(&self, addr: u64) -> u64 {
        self.words[self.at(addr)]
    }

    fn load32(&self, addr: u64) -> u64 {
        let w = self.words[self.at(addr & !7)];
        if addr & 4 == 0 {
            w & 0xFFFF_FFFF
        } else {
            w >> 32
        }
    }

    fn store32(&mut self, addr: u64, v: u64) {
        let i = self.at(addr & !7);
        let v = v & 0xFFFF_FFFF;
        self.words[i] = if addr & 4 == 0 {
            (self.words[i] & !0xFFFF_FFFF) | v
        } else {
            (self.words[i] & 0xFFFF_FFFF) | (v << 32)
        };
    }

    fn call(&mut self, f: &RtFunc, arg: u64) {
        let mut vars = vec![0xDEAD_BEEF_DEAD_BEEF; f.num_vars];
        vars[0] = arg;
        self.run(&f.body, &mut vars);
    }

    fn run(&mut self, ops: &[RtOp], vars: &mut [u64]) -> Flow {
        for op in ops {
            self.steps += 1;
            assert!(self.steps < 50_000_000, "the routine does not end");
            let get = |o: &Opnd, vars: &[u64]| match o {
                Opnd::V(v) => vars[*v],
                Opnd::I(i) => *i as u64,
            };
            match op {
                RtOp::Set(d, s) => vars[*d] = get(s, vars),
                RtOp::Bin(op, d, a, b) => {
                    let (a, b) = (vars[*a], get(b, vars));
                    vars[*d] = match op {
                        RtBin::Add => a.wrapping_add(b),
                        RtBin::Sub => a.wrapping_sub(b),
                        RtBin::And => a & b,
                        RtBin::Or => a | b,
                        RtBin::Shl => a << b,
                        RtBin::Shr => a >> b,
                    };
                }
                RtOp::BitLen32(d, s) => {
                    vars[*d] = u64::from(32 - (vars[*s] as u32).leading_zeros());
                }
                RtOp::Load64(d, b, o) => {
                    vars[*d] = self.load64(vars[*b].wrapping_add_signed(i64::from(*o)));
                }
                RtOp::Load32(d, b, o) => {
                    vars[*d] = self.load32(vars[*b].wrapping_add_signed(i64::from(*o)));
                }
                RtOp::Store64(b, o, s) => {
                    let i = self.at(vars[*b].wrapping_add_signed(i64::from(*o)));
                    self.words[i] = vars[*s];
                }
                RtOp::Store32(b, o, s) => {
                    self.store32(vars[*b].wrapping_add_signed(i64::from(*o)), vars[*s]);
                }
                RtOp::LoadState(d, w) => vars[*d] = self.state[*w as usize],
                RtOp::StoreState(w, s) => self.state[*w as usize] = vars[*s],
                RtOp::HeapUsed(d) => vars[*d] = self.used,
                RtOp::If(c, a, b, yes, no) => {
                    let (a, b) = (vars[*a], get(b, vars));
                    let hit = match c {
                        RtCmp::Eq => a == b,
                        RtCmp::Ne => a != b,
                        RtCmp::Lt => a < b,
                        RtCmp::Ge => a >= b,
                    };
                    match self.run(if hit { yes } else { no }, vars) {
                        Flow::Next => {}
                        other => return other,
                    }
                }
                RtOp::Loop(body) => loop {
                    match self.run(body, vars) {
                        Flow::Next | Flow::Continue(0) => {}
                        Flow::Break(0) => break,
                        Flow::Break(n) => return Flow::Break(n - 1),
                        Flow::Continue(n) => return Flow::Continue(n - 1),
                        Flow::Return => return Flow::Return,
                    }
                },
                RtOp::Break(n) => return Flow::Break(*n),
                RtOp::Continue(n) => return Flow::Continue(*n),
                RtOp::Return => return Flow::Return,
                RtOp::PagesNew(d, bytes) => {
                    vars[*d] = match &mut self.page_budget {
                        Some(0) => 0,
                        budget => {
                            if let Some(n) = budget {
                                *n -= 1;
                            }
                            self.pages += 1;
                            self.alloc_words((vars[*bytes] / 8) as usize)
                        }
                    };
                }
                RtOp::PagesFree(..) => self.pages -= 1,
                RtOp::FreeCell(c) => self.free(vars[*c]),
                RtOp::Drop(v) => self.drop_ref(vars[*v]),
                RtOp::Collect => {
                    let f = collect_routine(&self.settings, CellRange::NATIVE);
                    self.call(&f, 0);
                }
                RtOp::Trap => panic!("a count is smaller than its edges"),
            }
        }
        Flow::Next
    }

    fn free(&mut self, cell: u64) {
        assert!(self.freed.insert(cell), "freed twice: {cell:#x}");
        self.used -= 16 + 8 * self.load32(cell + 8);
        // The free list overwrites the count word.
        let i = self.at(cell);
        self.words[i] = 0xFFFF_FFF8_FFFF_FFF8;
    }

    fn is_thunk(&self, c: u64) -> bool {
        self.load32(c + 4) == u64::from(TAG_THUNK)
    }

    fn fields(&self, c: u64) -> Vec<u64> {
        let (base, n) = if self.is_thunk(c) {
            match self.load32(c + 8) as u32 {
                THUNK_STATE_UNFORCED => (24, self.load32(c + 12)),
                THUNK_STATE_EVALUATED => (24, self.load32(c + 12) >> 31),
                _ => (24, 0),
            }
        } else {
            (16, self.load32(c + 8))
        };
        (0..n)
            .map(|i| self.load64(c + base + 8 * i))
            .filter(|&v| v >= 0x1000 && v & 7 == 0)
            .collect()
    }

    fn drop_ref(&mut self, v: u64) {
        assert!(
            !self.freed.contains(&v),
            "dropped after its release: {v:#x}"
        );
        let w = self.load32(v);
        if w == 0x7FFF_FFFF {
            return;
        }
        self.store32(v, w - 1);
        if w == 1 {
            let children = self.fields(v);
            self.free(v);
            for c in children {
                self.drop_ref(c);
            }
        }
    }

    fn con(&mut self, fields: &[u64]) -> u64 {
        let c = self.alloc_words(2 + fields.len());
        self.used += 16 + 8 * fields.len() as u64;
        self.store32(c, 1);
        self.store32(c + 4, u64::from(TAG_CON));
        self.store32(c + 8, fields.len() as u64);
        self.store32(c + 12, (1u64 << fields.len().min(32)) - 1);
        for (i, &f) in fields.iter().enumerate() {
            let at = self.at(c + 16) + i;
            self.words[at] = f;
        }
        c
    }

    fn list(&self) -> Vec<u64> {
        let at = self.state[CycleWord::List as usize];
        (0..self.state[CycleWord::ListLen as usize])
            .map(|i| self.load64(at + 8 * i))
            .collect()
    }
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

fn reach(m: &Machine, from: &[u64]) -> BTreeSet<u64> {
    let mut seen: BTreeSet<u64> = from.iter().copied().collect();
    let mut work = from.to_vec();
    while let Some(c) = work.pop() {
        for f in m.fields(c) {
            if seen.insert(f) {
                work.push(f);
            }
        }
    }
    seen
}

/// A random heap: `cells`, how many references the program holds on each, and the candidates.
fn random_heap(m: &mut Machine, rng: &mut Rng) -> (Vec<u64>, Vec<u64>) {
    let n = 2 + rng.below(9) as usize;
    let wide = rng.below(8) == 0;
    let mut cells = Vec::new();
    for _ in 0..n {
        let arity = if wide {
            30 + rng.below(8)
        } else {
            rng.below(4)
        } as usize;
        // Thunks need two words after the header: the code and the first field.
        cells.push(m.con(&vec![1; arity.max(2)]));
    }
    let mut held = vec![0u64; n];
    let mut busy = vec![false; n];
    for i in 0..n {
        let c = cells[i];
        let arity = m.load32(c + 8);
        let kind = rng.below(6);
        for k in 0..arity {
            let to = match rng.below(10) {
                0..=5 => cells[rng.below(n as u64) as usize],
                6 => 8 * rng.below(100),
                _ => 2 * rng.below(1000) + 1,
            };
            // The first field of a thunk is at +24.
            if kind >= 3 && k == 0 {
                continue;
            }
            let at = m.at(c + 16) + k as usize;
            m.words[at] = to;
        }
        if kind >= 3 {
            m.store32(c + 4, u64::from(TAG_THUNK));
            // The simulated release reads the size from +8, so remember it elsewhere.
            m.used -= 16 + 8 * arity;
            let (state, meta) = match kind {
                3 => (THUNK_STATE_UNFORCED, arity - 1),
                4 => (THUNK_STATE_EVALUATED, 1 << 31),
                _ => (THUNK_STATE_EVALUATING, arity - 1),
            };
            m.used += 16 + 8 * u64::from(state);
            m.store32(c + 8, u64::from(state));
            m.store32(c + 12, meta);
            busy[i] = kind == 5;
        }
    }
    // The captures of a thunk under evaluation are counted, but its fields are not read.
    let mut count = vec![0u64; n];
    for i in 0..n {
        for f in m.fields(cells[i]) {
            if let Some(j) = cells.iter().position(|&c| c == f) {
                count[j] += 1;
            }
        }
    }
    for i in 0..n {
        held[i] = if rng.below(4) == 0 {
            1 + rng.below(2)
        } else {
            0
        };
        if busy[i] {
            held[i] += 1;
        }
    }
    let mut candidates = Vec::new();
    let push = new_candidate_routine(&CycleSettings {
        min_made: 1000,
        ..CycleSettings::DEFAULT
    });
    for i in 0..n {
        let c = cells[i];
        let total = count[i] + held[i];
        if rng.below(3) == 0 {
            m.call(&push, c);
            m.store32(c, 0x8000_0000 + total);
            candidates.push(c);
        } else {
            m.store32(c, total);
        }
    }
    let roots = (0..n).filter(|&i| held[i] > 0).map(|i| cells[i]).collect();
    (cells, roots)
}

/// Whether some cycle of ordinary cells is not reachable from `candidates`.
fn uncovered_cycle(m: &Machine, cells: &[u64], candidates: &[u64]) -> bool {
    let covered = reach(m, candidates);
    let mut rest: BTreeSet<u64> = cells
        .iter()
        .copied()
        .filter(|c| !m.freed.contains(c) && !covered.contains(c))
        .collect();
    loop {
        let ends: Vec<u64> = rest
            .iter()
            .copied()
            .filter(|&c| m.fields(c).iter().all(|f| !rest.contains(f)))
            .collect();
        if ends.is_empty() {
            return !rest.is_empty();
        }
        for c in ends {
            rest.remove(&c);
        }
    }
}

#[test]
fn adr0209_i2_random_heaps_keep_what_is_held_and_free_the_rest() {
    let mut rng = Rng(0x1234_5678_9ABC_DEF1);
    let settings = CycleSettings {
        check: true,
        ..CycleSettings::DEFAULT
    };
    let collect = collect_routine(&settings, CellRange::NATIVE);
    let (mut runs, mut freed, mut promoted) = (0, 0, 0);
    while runs < 20_000 {
        let mut m = Machine::new(settings);
        let (cells, roots) = random_heap(&mut m, &mut rng);
        let before = m.list();
        // Skip heaps that a program cannot make: an ordinary cell without a reference, and a
        // cycle that no candidate reaches.
        if cells.iter().any(|&c| m.load32(c) == 0) || uncovered_cycle(&m, &cells, &before) {
            continue;
        }
        runs += 1;
        let live = reach(&m, &roots);
        let counts: Vec<u64> = cells.iter().map(|&c| m.load32(c)).collect();
        m.call(&collect, 0);
        for (i, &c) in cells.iter().enumerate() {
            assert_eq!(
                m.freed.contains(&c),
                !live.contains(&c),
                "run {runs} cell {i}"
            );
        }
        let after = m.list();
        for (i, &c) in cells.iter().enumerate() {
            if !live.contains(&c) {
                continue;
            }
            let from_dead = 0x7FFF_FFFF & counts[i];
            let word = m.load32(c);
            assert!(word & 0x7FFF_FFFF <= from_dead, "a count grew");
            assert_eq!(word >> 31 == 1, after.contains(&c), "candidate bit");
            let edges = cells
                .iter()
                .filter(|&&x| live.contains(&x))
                .flat_map(|&x| m.fields(x))
                .filter(|&f| f == c)
                .count() as u64;
            assert!(word & 0x7FFF_FFFF >= edges, "a count fell too far");
        }
        assert!(after.iter().all(|c| live.contains(c)));
        assert!(!uncovered_cycle(&m, &cells, &after), "I10, run {runs}");
        freed += m.freed.len();
        promoted += after.iter().filter(|c| !before.contains(c)).count();
        assert!(m.pages <= 2);
    }
    assert!(
        freed > 1000 && promoted > 50,
        "freed {freed}, promoted {promoted}"
    );
}

#[test]
fn adr0209_i2_running_out_of_memory_frees_nothing() {
    let mut rng = Rng(77);
    let collect = collect_routine(&CycleSettings::DEFAULT, CellRange::NATIVE);
    let mut m = Machine::new(CycleSettings::DEFAULT);
    let push = new_candidate_routine(&CycleSettings {
        min_made: 1_000_000,
        ..CycleSettings::DEFAULT
    });
    let cells: Vec<u64> = (0..5000).map(|_| m.con(&[1, 1])).collect();
    for &c in &cells {
        let to = cells[rng.below(5000) as usize];
        let at = m.at(c + 16);
        m.words[at] = to;
    }
    for &c in &cells {
        m.call(&push, c);
        let count = cells.iter().filter(|&&x| m.load64(x + 16) == c).count() as u64;
        m.store32(c, 0x8000_0000 + count);
    }
    let words: Vec<u64> = cells.iter().map(|&c| m.load32(c)).collect();
    m.page_budget = Some(1);
    m.call(&collect, 0);
    assert!(m.freed.is_empty());
    assert_eq!(
        words,
        cells.iter().map(|&c| m.load32(c)).collect::<Vec<_>>()
    );
    assert_eq!(m.list(), cells);
    m.page_budget = None;
    m.call(&collect, 0);
    assert_eq!(m.freed.len(), cells.len());
    assert_eq!(m.used, 0);
    assert!(m.list().is_empty());
}

#[test]
fn adr0209_i6_limits_follow_the_fields_that_stay() {
    let settings = CycleSettings {
        min_made: 4,
        ..CycleSettings::DEFAULT
    };
    let push = new_candidate_routine(&settings);
    let collections = |m: &Machine| m.state[CycleWord::Collections as usize];
    let mut m = Machine::new(settings);
    // One large value that stays, held by the program and by every candidate.
    let big = m.con(&vec![1; 32]);
    let mut made = Vec::new();
    for _ in 0..32 {
        let c = m.con(&[big, 1]);
        let word = m.load32(big);
        m.store32(big, word + 1);
        m.call(&push, c);
        made.push(collections(&m));
    }
    // 4 new candidates start the first one. The cells are still held, so 4 * 3 + 33 = 45
    // fields and cells stay, and the next one waits for 11 more; then (15 * 3 + 33) / 4 = 19.
    let first = made.iter().position(|&n| n == 1).expect("first");
    let second = made.iter().position(|&n| n == 2).expect("second");
    assert_eq!((first, second), (3, 14));
    assert!(m.freed.is_empty());
}

#[test]
fn adr0209_i6_use_of_the_heap_starts_a_collection() {
    let settings = CycleSettings {
        min_used: 1000,
        ..CycleSettings::DEFAULT
    };
    let push = new_candidate_routine(&settings);
    let mut m = Machine::new(settings);
    let collections = |m: &Machine| m.state[CycleWord::Collections as usize];
    let c = m.con(&[1, 1]);
    m.call(&push, c);
    assert_eq!(collections(&m), 0);
    m.con(&vec![1; 200]);
    let c = m.con(&[1, 1]);
    m.call(&push, c);
    assert_eq!(collections(&m), 1);
    let c = m.con(&[1, 1]);
    m.call(&push, c);
    assert_eq!(collections(&m), 1, "waits until the use has doubled");
}

#[test]
fn adr0209_i6_a_missing_list_makes_the_cell_immortal() {
    let push = new_candidate_routine(&CycleSettings::DEFAULT);
    let mut m = Machine::new(CycleSettings::DEFAULT);
    m.page_budget = Some(0);
    let c = m.con(&[1, 1]);
    m.call(&push, c);
    assert_eq!(m.load32(c), 0x7FFF_FFFF);
}
