//! The cycle collection of ADR 0209, written once for every backend.
//!
//! A cell of a recursive binding is a *candidate*: its count is `0x8000_0000 + n`, and it stays
//! on the candidate list from its creation to its death. A collection starts right after a new
//! candidate is made. It counts the edges between the cells that the candidates reach, keeps
//! the cells whose count is larger than the edges and all they reach, and frees the others.
//!
//! The routines are small programs over 64-bit variables ([`RtFunc`]). Each backend turns them
//! into its own code, and the tests of this module run them on a simulated heap.

use crate::mssa::{
    TAG_BIGINT, TAG_BOXED_F64, TAG_BOXED_I64, TAG_BYTEARRAY, TAG_HOST_OPAQUE, TAG_MUTARRAY,
    TAG_THUNK, TAG_TRAMP_DONE, TAG_TRAMP_MORE, THUNK_STATE_EVALUATED, THUNK_STATE_UNFORCED,
};

/// The tags that each backend also defines for itself.
pub const TAG_STRING: u32 = 0x5354_5200; // "STR\0"
pub const TAG_CLOSURE: u32 = 0x434C_4F53; // "CLOS"

/// A 64-bit variable of a routine. Variable 0 holds the argument at entry.
pub type Var = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opnd {
    V(Var),
    I(i64),
}

impl From<Var> for Opnd {
    fn from(v: Var) -> Self {
        Self::V(v)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RtBin {
    Add,
    Sub,
    And,
    Or,
    Shl,
    /// Logical shift.
    Shr,
}

/// Comparisons of unsigned 64-bit values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RtCmp {
    Eq,
    Ne,
    Lt,
    Ge,
}

/// The words of the collection's state. They are all zero before the first use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum CycleWord {
    /// Address of the candidate list, and its length and capacity in entries.
    List,
    ListLen,
    ListCap,
    /// Address of the records, and their capacity.
    Records,
    RecordsCap,
    /// Candidates made since the last collection.
    Made,
    /// How far the two limits lie above their minimum.
    MadeLimitExtra,
    UsedLimitExtra,
    /// Number of collections, and of the fields they read.
    Collections,
    FieldsRead,
}

/// Bytes of the collection's state.
pub const CYCLE_STATE_BYTES: usize = 10 * 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RtOp {
    Set(Var, Opnd),
    Bin(RtBin, Var, Var, Opnd),
    /// `dst = 32 - clz32(src)`.
    BitLen32(Var, Var),
    /// `(dst, base, offset)`; `Load32` clears the upper half.
    Load64(Var, Var, i32),
    Load32(Var, Var, i32),
    /// `(base, offset, src)`.
    Store64(Var, i32, Var),
    Store32(Var, i32, Var),
    LoadState(Var, CycleWord),
    StoreState(CycleWord, Var),
    /// Bytes of the heap in use.
    HeapUsed(Var),
    If(RtCmp, Var, Opnd, Vec<RtOp>, Vec<RtOp>),
    Loop(Vec<RtOp>),
    /// Leaves, or starts again, the loop that lies `n` loops outside the innermost one.
    Break(usize),
    Continue(usize),
    Return,
    /// `dst` = address of zeroed pages of `bytes` bytes, or 0.
    PagesNew(Var, Var),
    /// `(address, bytes)`.
    PagesFree(Var, Var),
    /// Returns the memory of a cell, without looking at its fields.
    FreeCell(Var),
    /// `__mimoid_drop`.
    Drop(Var),
    /// Runs [`collect_routine`].
    Collect,
    /// Stops the program: an invariant of the collection is broken.
    Trap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RtFunc {
    pub num_vars: usize,
    pub body: Vec<RtOp>,
}

impl RtFunc {
    /// Variables from the most to the least used, counting a use in a loop ten times as much
    /// as one outside it.
    #[must_use]
    pub fn vars_by_use(&self) -> Vec<Var> {
        let mut weight = vec![0u64; self.num_vars];
        weigh(&self.body, 1, &mut weight);
        let mut vars: Vec<Var> = (0..self.num_vars).collect();
        vars.sort_by_key(|&v| std::cmp::Reverse(weight[v]));
        vars
    }
}

fn weigh(ops: &[RtOp], w: u64, out: &mut [u64]) {
    for op in ops {
        let mut hit = |v: Var| out[v] += w;
        let opnd = |o: &Opnd, hit: &mut dyn FnMut(Var)| {
            if let Opnd::V(v) = o {
                hit(*v);
            }
        };
        match op {
            RtOp::Set(d, s) => {
                hit(*d);
                opnd(s, &mut hit);
            }
            RtOp::Bin(_, d, a, b) => {
                hit(*d);
                hit(*a);
                opnd(b, &mut hit);
            }
            RtOp::BitLen32(a, b)
            | RtOp::Load64(a, b, _)
            | RtOp::Load32(a, b, _)
            | RtOp::Store64(a, _, b)
            | RtOp::Store32(a, _, b)
            | RtOp::PagesNew(a, b)
            | RtOp::PagesFree(a, b) => {
                hit(*a);
                hit(*b);
            }
            RtOp::LoadState(v, _)
            | RtOp::StoreState(_, v)
            | RtOp::HeapUsed(v)
            | RtOp::FreeCell(v)
            | RtOp::Drop(v) => hit(*v),
            RtOp::If(_, a, b, yes, no) => {
                hit(*a);
                opnd(b, &mut hit);
                weigh(yes, w, out);
                weigh(no, w, out);
            }
            RtOp::Loop(body) => weigh(body, w.saturating_mul(10), out),
            RtOp::Break(_) | RtOp::Continue(_) | RtOp::Return | RtOp::Collect | RtOp::Trap => {}
        }
    }
}

/// When a collection starts, and what it checks. The defaults are the decision of ADR 0209;
/// tests change them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CycleSettings {
    /// Smallest number of new candidates that starts a collection.
    pub min_made: u32,
    /// Smallest number of heap bytes that starts a collection.
    pub min_used: u64,
    /// Collects after every new candidate.
    pub every_time: bool,
    /// Stops the program when a count is smaller than the edges of its cell (I2).
    pub check: bool,
    /// Counts mutable cells and arrays as candidates, too (stage 3). Off to compare with.
    pub refs: bool,
    /// Keeps the cells of recursive bindings immortal, as before ADR 0209, to compare with.
    pub off: bool,
}

impl CycleSettings {
    pub const DEFAULT: Self = Self {
        min_made: 256,
        min_used: 1 << 20,
        every_time: false,
        check: false,
        refs: true,
        off: false,
    };
}

/// The addresses that a counted cell can have. Smaller words are integers or static cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRange {
    pub first: i64,
    /// The end of the address space, when a word can lie above it.
    pub end: Option<i64>,
}

impl CellRange {
    pub const NATIVE: Self = Self {
        first: 0x1000,
        end: None,
    };
}

impl Default for CycleSettings {
    /// [`Self::DEFAULT`]. Builds with debug assertions collect after every candidate and check
    /// the counts when `MIMOID_TEST_COLLECT_ALWAYS` is set, to run any test that way (A4).
    fn default() -> Self {
        if cfg!(debug_assertions) && std::env::var_os("MIMOID_TEST_COLLECT_ALWAYS").is_some() {
            return Self {
                every_time: true,
                check: true,
                ..Self::DEFAULT
            };
        }
        Self::DEFAULT
    }
}

const CANDIDATE: i64 = 0x8000_0000;
const COUNT_MASK: i64 = 0x7FFF_FFFF;
const IMMORTAL: i64 = 0x7FFF_FFFF;

/// Where a mutable cell or array that is a candidate keeps its place in the list.
const PLACE: i32 = 12;

// A record: the cell, its count word, and the edges that reach it. The last word of a live cell
// holds `LIVE` instead, with a link while the cell waits on the stack of step 2 (`NO_LINK` at
// the end), and the colour of the search for a cycle after that.
const REC_CELL: i32 = 0;
const REC_RC: i32 = 8;
const REC_IN: i32 = 12;
const REC_SHIFT: i64 = 4;
const LIVE: i64 = 0x8000_0000;
const NO_LINK: i64 = 0x7FFF_FFFF;
const COLOUR_OPEN: i64 = 1;
const COLOUR_DONE: i64 = 2;
/// The cell reaches a cycle without a candidate, or a thunk under evaluation.
const COLOUR_CYCLE: i64 = 4;
const COLOURS: i64 = COLOUR_OPEN | COLOUR_DONE | COLOUR_CYCLE;
const FIRST_LIST_BYTES: i64 = 16 * 1024;
const FIRST_RECORD_BYTES: i64 = 64 * 1024;
/// Records above this many bytes go back to the system after a collection.
const KEPT_RECORD_BYTES: i64 = 1 << 20;

struct B {
    num_vars: usize,
    blocks: Vec<Vec<RtOp>>,
    cells: CellRange,
}

/// Where the fields of a cell lie.
#[derive(Clone, Copy)]
struct Shape {
    base: Var,
    n: Var,
    mask: Var,
    busy: Var,
}

impl B {
    fn var(&mut self) -> Var {
        self.num_vars += 1;
        self.num_vars - 1
    }

    fn push(&mut self, op: RtOp) {
        self.blocks.last_mut().expect("open block").push(op);
    }

    fn block(&mut self, f: impl FnOnce(&mut Self)) -> Vec<RtOp> {
        self.blocks.push(Vec::new());
        f(self);
        self.blocks.pop().expect("open block")
    }

    fn set(&mut self, d: Var, s: impl Into<Opnd>) {
        self.push(RtOp::Set(d, s.into()));
    }

    fn imm(&mut self, d: Var, i: i64) {
        self.push(RtOp::Set(d, Opnd::I(i)));
    }

    fn bin(&mut self, op: RtBin, d: Var, a: Var, b: Opnd) {
        self.push(RtOp::Bin(op, d, a, b));
    }

    fn if_(&mut self, c: RtCmp, a: Var, b: Opnd, yes: impl FnOnce(&mut Self)) {
        let yes = self.block(yes);
        self.push(RtOp::If(c, a, b, yes, Vec::new()));
    }

    fn if_else(
        &mut self,
        c: RtCmp,
        a: Var,
        b: Opnd,
        yes: impl FnOnce(&mut Self),
        no: impl FnOnce(&mut Self),
    ) {
        let yes = self.block(yes);
        let no = self.block(no);
        self.push(RtOp::If(c, a, b, yes, no));
    }

    fn loop_(&mut self, body: impl FnOnce(&mut Self)) {
        let body = self.block(body);
        self.push(RtOp::Loop(body));
    }

    /// `for i in 0..n`, where `n` is read again in every round. `Continue` would skip the
    /// step, so the body must not use it for this loop.
    fn for_(&mut self, i: Var, n: Var, body: impl FnOnce(&mut Self)) {
        self.imm(i, 0);
        self.loop_(|b| {
            b.if_(RtCmp::Ge, i, n.into(), |b| b.push(RtOp::Break(0)));
            body(b);
            b.bin(RtBin::Add, i, i, Opnd::I(1));
        });
    }

    /// Sets `rec` to the address of record `i`.
    fn record(&mut self, rec: Var, records: Var, i: Var) {
        self.bin(RtBin::Shl, rec, i, Opnd::I(REC_SHIFT));
        self.bin(RtBin::Add, rec, rec, records.into());
    }

    fn shape(&mut self) -> Shape {
        Shape {
            base: self.var(),
            n: self.var(),
            mask: self.var(),
            busy: self.var(),
        }
    }

    /// Reads where the fields of `cell` lie, as the release of a cell does (ADR 0165). A thunk
    /// under evaluation has no fields here, because they do not agree with the counts.
    fn read_shape(&mut self, cell: Var, s: Shape, tag: Var) {
        self.push(RtOp::Load32(tag, cell, 4));
        self.push(RtOp::Load32(s.n, cell, 8));
        self.imm(s.mask, 0xFFFF_FFFF);
        self.imm(s.busy, 0);
        let eq = |b: &mut Self, t: u32, yes: &mut dyn FnMut(&mut Self)| {
            b.if_(RtCmp::Eq, tag, Opnd::I(i64::from(t)), |b| yes(b));
        };
        self.loop_(|b| {
            eq(b, TAG_THUNK, &mut |b| {
                b.imm(s.base, 24);
                b.if_(RtCmp::Eq, s.n, state(THUNK_STATE_UNFORCED), |b| {
                    b.push(RtOp::Load32(s.n, cell, 12));
                    b.bin(RtBin::And, s.n, s.n, Opnd::I(0x7FFF_FFFF));
                    b.push(RtOp::Break(0));
                });
                b.if_(RtCmp::Eq, s.n, state(THUNK_STATE_EVALUATED), |b| {
                    b.push(RtOp::Load32(s.n, cell, 12));
                    b.bin(RtBin::Shr, s.n, s.n, Opnd::I(31));
                    b.push(RtOp::Break(0));
                });
                b.imm(s.n, 0);
                b.imm(s.busy, 1);
                b.push(RtOp::Break(0));
            });
            eq(b, TAG_CLOSURE, &mut |b| {
                b.imm(s.base, 32);
                b.push(RtOp::Break(0));
            });
            eq(b, TAG_TRAMP_MORE, &mut |b| {
                b.imm(s.base, 24);
                b.push(RtOp::Load32(s.base, cell, 12));
                b.bin(RtBin::Sub, s.mask, s.mask, s.base.into());
                b.imm(s.base, 24);
                b.push(RtOp::Break(0));
            });
            b.imm(s.base, 16);
            eq(b, TAG_MUTARRAY, &mut |b| b.push(RtOp::Break(0)));
            b.push(RtOp::Load32(s.mask, cell, 12));
            // Constructors with more than 32 fields trace every field from index 32 on. The
            // other cells keep a length in the same word.
            b.if_(RtCmp::Ge, s.n, Opnd::I(33), |b| {
                for t in [
                    TAG_BYTEARRAY,
                    TAG_STRING,
                    TAG_BIGINT,
                    TAG_BOXED_I64,
                    TAG_BOXED_F64,
                    TAG_HOST_OPAQUE,
                    TAG_TRAMP_DONE,
                ] {
                    eq(b, t, &mut |b| b.imm(s.n, 0));
                }
                b.if_(RtCmp::Ne, s.n, Opnd::I(0), |b| b.push(RtOp::Break(0)));
            });
            b.push(RtOp::BitLen32(s.n, s.mask));
            b.push(RtOp::Break(0));
        });
    }

    /// Runs `body` for the fields of `cell` that point to counted cells, with the address in
    /// `v`. `next` is the index after the field. The body is inside one more loop than the
    /// code around it, and `Continue(0)` goes to the next field.
    fn each_child(
        &mut self,
        cell: Var,
        s: Shape,
        next: Var,
        v: Var,
        t: Var,
        body: impl FnOnce(&mut Self),
    ) {
        self.loop_(|b| {
            b.if_(RtCmp::Ge, next, s.n.into(), |b| b.push(RtOp::Break(0)));
            b.set(t, next);
            b.bin(RtBin::Add, next, next, Opnd::I(1));
            b.if_(RtCmp::Lt, t, Opnd::I(32), |b| {
                b.bin(RtBin::Shr, v, s.mask, t.into());
                b.bin(RtBin::And, v, v, Opnd::I(1));
                b.if_(RtCmp::Eq, v, Opnd::I(0), |b| b.push(RtOp::Continue(0)));
            });
            b.bin(RtBin::Shl, t, t, Opnd::I(3));
            b.bin(RtBin::Add, t, t, s.base.into());
            b.bin(RtBin::Add, t, t, cell.into());
            b.push(RtOp::Load64(v, t, 0));
            let cells = b.cells;
            b.if_(RtCmp::Lt, v, Opnd::I(cells.first), |b| {
                b.push(RtOp::Continue(0));
            });
            if let Some(end) = cells.end {
                b.if_(RtCmp::Ge, v, Opnd::I(end), |b| b.push(RtOp::Continue(0)));
            }
            b.bin(RtBin::And, t, v, Opnd::I(7));
            b.if_(RtCmp::Ne, t, Opnd::I(0), |b| b.push(RtOp::Continue(0)));
            b.push(RtOp::Load32(t, v, 0));
            b.if_(RtCmp::Eq, t, Opnd::I(IMMORTAL), |b| {
                b.push(RtOp::Continue(0));
            });
            b.if_(RtCmp::Eq, t, Opnd::I(0), |b| b.push(RtOp::Continue(0)));
            body(b);
        });
    }

    /// Sets `rec` to the address of the record of `cell`, or to 0. `t` is the count word of
    /// the cell, and is overwritten.
    fn find(&mut self, cell: Var, records: Var, len: Var, rec: Var, t: Var) {
        self.imm(rec, 0);
        self.bin(RtBin::And, t, t, Opnd::I(COUNT_MASK));
        self.if_(RtCmp::Lt, t, len.into(), |b| {
            b.record(rec, records, t);
            b.push(RtOp::Load64(t, rec, REC_CELL));
            b.if_(RtCmp::Ne, t, cell.into(), |b| b.imm(rec, 0));
        });
    }

    /// Moves `len` bytes from `from` to `to` (a multiple of 8).
    fn copy(&mut self, to: Var, from: Var, len: Var, i: Var, t: Var) {
        self.imm(i, 0);
        self.loop_(|b| {
            b.if_(RtCmp::Ge, i, len.into(), |b| b.push(RtOp::Break(0)));
            let a = b.var();
            b.bin(RtBin::Add, a, from, i.into());
            b.push(RtOp::Load64(t, a, 0));
            b.bin(RtBin::Add, a, to, i.into());
            b.push(RtOp::Store64(a, 0, t));
            b.bin(RtBin::Add, i, i, Opnd::I(8));
        });
    }

    /// Notes in a mutable cell or array that it is number `at` of the list. The word is unused
    /// otherwise. `t` is overwritten.
    fn keep_place(&mut self, cell: Var, at: Var, t: Var) {
        self.push(RtOp::Load32(t, cell, 4));
        self.if_(RtCmp::Eq, t, Opnd::I(i64::from(TAG_MUTARRAY)), |b| {
            b.push(RtOp::Store32(cell, PLACE, at));
        });
    }

    /// Appends `cell` to the candidate list. Sets `ok` to 0 when no memory is left.
    fn append_candidate(&mut self, cell: Var, ok: Var) {
        let (list, len, cap, t, i, new, bytes) = (
            self.var(),
            self.var(),
            self.var(),
            self.var(),
            self.var(),
            self.var(),
            self.var(),
        );
        self.imm(ok, 1);
        self.push(RtOp::LoadState(list, CycleWord::List));
        self.push(RtOp::LoadState(len, CycleWord::ListLen));
        self.push(RtOp::LoadState(cap, CycleWord::ListCap));
        self.if_(RtCmp::Eq, len, cap.into(), |b| {
            b.bin(RtBin::Shl, bytes, cap, Opnd::I(4));
            b.if_(RtCmp::Eq, cap, Opnd::I(0), |b| {
                b.imm(bytes, FIRST_LIST_BYTES)
            });
            b.push(RtOp::PagesNew(new, bytes));
            b.if_else(
                RtCmp::Eq,
                new,
                Opnd::I(0),
                |b| b.imm(ok, 0),
                |b| {
                    b.if_(RtCmp::Ne, cap, Opnd::I(0), |b| {
                        let old = b.var();
                        b.bin(RtBin::Shl, old, cap, Opnd::I(3));
                        b.copy(new, list, old, i, t);
                        b.push(RtOp::PagesFree(list, old));
                    });
                    b.set(list, new);
                    b.push(RtOp::StoreState(CycleWord::List, list));
                    b.bin(RtBin::Shr, cap, bytes, Opnd::I(3));
                    b.push(RtOp::StoreState(CycleWord::ListCap, cap));
                },
            );
        });
        self.if_(RtCmp::Ne, ok, Opnd::I(0), |b| {
            b.bin(RtBin::Shl, t, len, Opnd::I(3));
            b.bin(RtBin::Add, t, t, list.into());
            b.push(RtOp::Store64(t, 0, cell));
            b.keep_place(cell, len, t);
            b.bin(RtBin::Add, len, len, Opnd::I(1));
            b.push(RtOp::StoreState(CycleWord::ListLen, len));
        });
    }

    fn finish(mut self) -> RtFunc {
        RtFunc {
            num_vars: self.num_vars,
            body: self.blocks.pop().expect("open block"),
        }
    }

    fn new(cells: CellRange) -> Self {
        Self {
            num_vars: 1,
            blocks: vec![Vec::new()],
            cells,
        }
    }
}

fn state(s: u32) -> Opnd {
    Opnd::I(i64::from(s))
}

/// `__mimoid_cyc_new(cell)`: makes a new cell a candidate, and starts a collection when it is
/// due. The cell becomes immortal when the list cannot grow.
#[must_use]
pub fn new_candidate_routine(settings: &CycleSettings) -> RtFunc {
    // Reads no field, so any range does.
    let mut b = B::new(CellRange::NATIVE);
    let cell = 0;
    let (ok, made, t) = (b.var(), b.var(), b.var());
    b.imm(t, CANDIDATE + 1);
    b.push(RtOp::Store32(cell, 0, t));
    b.append_candidate(cell, ok);
    b.if_(RtCmp::Eq, ok, Opnd::I(0), |b| {
        b.imm(t, IMMORTAL);
        b.push(RtOp::Store32(cell, 0, t));
        b.push(RtOp::Return);
    });
    // The fields of a constructor are stored later, always in the uniform representation, so
    // the types of the placeholders say nothing: trace every field.
    b.push(RtOp::Load32(t, cell, 4));
    b.if_(RtCmp::Ne, t, Opnd::I(i64::from(TAG_THUNK)), |b| {
        b.if_(RtCmp::Ne, t, Opnd::I(i64::from(TAG_CLOSURE)), |b| {
            // A mutable cell keeps its place in the list there.
            b.if_(RtCmp::Ne, t, Opnd::I(i64::from(TAG_MUTARRAY)), |b| {
                b.push(RtOp::Load32(made, cell, 8));
                b.imm(t, 0xFFFF_FFFF);
                b.if_(RtCmp::Lt, made, Opnd::I(32), |b| {
                    b.imm(t, 1);
                    b.bin(RtBin::Shl, t, t, made.into());
                    b.bin(RtBin::Sub, t, t, Opnd::I(1));
                });
                b.push(RtOp::Store32(cell, 12, t));
            });
        });
    });
    b.push(RtOp::LoadState(made, CycleWord::Made));
    b.bin(RtBin::Add, made, made, Opnd::I(1));
    b.push(RtOp::StoreState(CycleWord::Made, made));
    if settings.every_time {
        b.push(RtOp::Collect);
        return b.finish();
    }
    b.push(RtOp::LoadState(t, CycleWord::MadeLimitExtra));
    b.bin(RtBin::Add, t, t, Opnd::I(i64::from(settings.min_made)));
    b.if_(RtCmp::Ge, made, t.into(), |b| {
        b.push(RtOp::Collect);
        b.push(RtOp::Return);
    });
    b.push(RtOp::LoadState(t, CycleWord::UsedLimitExtra));
    b.bin(RtBin::Add, t, t, Opnd::I(settings.min_used as i64));
    b.push(RtOp::HeapUsed(made));
    b.if_(RtCmp::Ge, made, t.into(), |b| b.push(RtOp::Collect));
    b.finish()
}

/// `__mimoid_cyc_unlink(cell)`: takes a mutable cell or array out of the list when its count has
/// reached 0, so that the caller frees it at once. Most of these cells are not on a cycle, and
/// they would wait for the next collection with everything they hold.
#[must_use]
pub fn unlink_candidate_routine() -> RtFunc {
    let mut b = B::new(CellRange::NATIVE);
    let cell = 0;
    let (list, len, at, last, t) = (b.var(), b.var(), b.var(), b.var(), b.var());
    b.push(RtOp::LoadState(list, CycleWord::List));
    b.push(RtOp::LoadState(len, CycleWord::ListLen));
    b.bin(RtBin::Sub, len, len, Opnd::I(1));
    b.push(RtOp::StoreState(CycleWord::ListLen, len));
    b.bin(RtBin::Shl, len, len, Opnd::I(3));
    b.bin(RtBin::Add, len, len, list.into());
    b.push(RtOp::Load64(last, len, 0));
    b.push(RtOp::Load32(at, cell, PLACE));
    b.bin(RtBin::Shl, t, at, Opnd::I(3));
    b.bin(RtBin::Add, t, t, list.into());
    b.push(RtOp::Store64(t, 0, last));
    b.keep_place(last, at, t);
    // Only the candidates that stay count towards the next collection.
    b.push(RtOp::LoadState(t, CycleWord::Made));
    b.if_(RtCmp::Ne, t, Opnd::I(0), |b| {
        b.bin(RtBin::Sub, t, t, Opnd::I(1));
        b.push(RtOp::StoreState(CycleWord::Made, t));
    });
    b.finish()
}

/// `__mimoid_collect_cycles()`.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn collect_routine(settings: &CycleSettings, cells: CellRange) -> RtFunc {
    let mut b = B::new(cells);
    let list = b.var();
    let roots = b.var();
    b.push(RtOp::LoadState(roots, CycleWord::ListLen));
    b.if_(RtCmp::Eq, roots, Opnd::I(0), |b| {
        // Nothing to look at, but the limits follow the heap.
        set_limits(b, roots, settings);
        b.push(RtOp::Return);
    });
    b.push(RtOp::LoadState(list, CycleWord::List));
    let (records, cap, len) = (b.var(), b.var(), b.var());
    b.push(RtOp::LoadState(records, CycleWord::Records));
    b.push(RtOp::LoadState(cap, CycleWord::RecordsCap));
    b.imm(len, 0);
    let (i, k, rec, cell, v, t, u, next, tag) = (
        b.var(),
        b.var(),
        b.var(),
        b.var(),
        b.var(),
        b.var(),
        b.var(),
        b.var(),
        b.var(),
    );
    let s = b.shape();
    let s2 = b.shape();
    let (failed, fields, to_free, live) = (b.var(), b.var(), b.var(), b.var());
    let (path, path_bytes) = (b.var(), b.var());
    b.imm(failed, 0);
    b.imm(fields, 0);
    b.imm(live, 0);
    b.imm(to_free, 0);

    // Appends a record for `cell` (its count word in `rc`) and points `rec` to it.
    let (new, bytes, old, x, y) = (b.var(), b.var(), b.var(), b.var(), b.var());
    let add_record = |b: &mut B, cell: Var, rc: Var| {
        b.if_(RtCmp::Eq, len, cap.into(), |b| {
            b.bin(RtBin::Shl, old, cap, Opnd::I(REC_SHIFT));
            b.bin(RtBin::Shl, bytes, old, Opnd::I(1));
            b.if_(RtCmp::Eq, cap, Opnd::I(0), |b| {
                b.imm(bytes, FIRST_RECORD_BYTES);
            });
            b.push(RtOp::PagesNew(new, bytes));
            b.if_else(
                RtCmp::Eq,
                new,
                Opnd::I(0),
                |b| b.imm(failed, 1),
                |b| {
                    b.if_(RtCmp::Ne, cap, Opnd::I(0), |b| {
                        b.copy(new, records, old, x, y);
                        b.push(RtOp::PagesFree(records, old));
                    });
                    b.set(records, new);
                    b.push(RtOp::StoreState(CycleWord::Records, records));
                    b.bin(RtBin::Shr, cap, bytes, Opnd::I(REC_SHIFT));
                    b.push(RtOp::StoreState(CycleWord::RecordsCap, cap));
                },
            );
        });
        b.if_(RtCmp::Eq, failed, Opnd::I(0), |b| {
            b.record(rec, records, len);
            b.push(RtOp::Store64(rec, REC_CELL, cell));
            b.push(RtOp::Store32(rec, REC_RC, rc));
            b.imm(x, 0);
            b.push(RtOp::Store32(rec, REC_IN, x));
            b.bin(RtBin::Or, x, len, Opnd::I(CANDIDATE));
            b.push(RtOp::Store32(cell, 0, x));
            b.bin(RtBin::Add, len, len, Opnd::I(1));
        });
    };

    // Step 1: record the cells that the candidates reach, and count the edges.
    b.for_(k, roots, |b| {
        b.bin(RtBin::Shl, t, k, Opnd::I(3));
        b.bin(RtBin::Add, t, t, list.into());
        b.push(RtOp::Load64(cell, t, 0));
        b.push(RtOp::Load32(t, cell, 0));
        add_record(b, cell, t);
        b.if_(RtCmp::Ne, failed, Opnd::I(0), |b| b.push(RtOp::Break(0)));
    });
    b.imm(i, 0);
    b.loop_(|b| {
        b.if_(RtCmp::Ge, i, len.into(), |b| b.push(RtOp::Break(0)));
        b.if_(RtCmp::Ne, failed, Opnd::I(0), |b| b.push(RtOp::Break(0)));
        b.record(rec, records, i);
        b.bin(RtBin::Add, i, i, Opnd::I(1));
        b.push(RtOp::Load64(cell, rec, REC_CELL));
        b.read_shape(cell, s, tag);
        b.bin(RtBin::Add, fields, fields, s.n.into());
        b.imm(next, 0);
        b.each_child(cell, s, next, v, t, |b| {
            b.set(u, t);
            b.find(v, records, len, rec, t);
            b.if_(RtCmp::Eq, rec, Opnd::I(0), |b| {
                // A cell without fields cannot be on a cycle.
                b.read_shape(v, s2, tag);
                b.bin(RtBin::Or, t, s2.n, s2.busy.into());
                b.if_(RtCmp::Eq, t, Opnd::I(0), |b| b.push(RtOp::Continue(0)));
                add_record(b, v, u);
                b.if_(RtCmp::Ne, failed, Opnd::I(0), |b| b.push(RtOp::Break(0)));
            });
            b.push(RtOp::Load32(t, rec, REC_IN));
            b.bin(RtBin::Add, t, t, Opnd::I(1));
            b.push(RtOp::Store32(rec, REC_IN, t));
        });
    });

    b.if_(RtCmp::Eq, failed, Opnd::I(0), |b| {
        // Step 2: a cell is live when something besides the counted edges holds it.
        let stack = k;
        b.imm(stack, NO_LINK);
        b.for_(i, len, |b| {
            b.record(rec, records, i);
            b.push(RtOp::Load32(t, rec, REC_RC));
            b.bin(RtBin::And, t, t, Opnd::I(COUNT_MASK));
            b.push(RtOp::Load32(u, rec, REC_IN));
            b.imm(x, 1);
            b.if_(RtCmp::Eq, t, u.into(), |b| {
                b.imm(x, 0);
                b.push(RtOp::Load64(cell, rec, REC_CELL));
                b.push(RtOp::Load32(tag, cell, 4));
                b.if_(RtCmp::Eq, tag, Opnd::I(i64::from(TAG_THUNK)), |b| {
                    b.push(RtOp::Load32(tag, cell, 8));
                    b.if_(RtCmp::Ne, tag, state(THUNK_STATE_UNFORCED), |b| {
                        b.if_(RtCmp::Ne, tag, state(THUNK_STATE_EVALUATED), |b| {
                            b.imm(x, 1)
                        });
                    });
                });
            });
            if settings.check {
                b.if_(RtCmp::Lt, t, u.into(), |b| b.push(RtOp::Trap));
            }
            b.if_(RtCmp::Ne, x, Opnd::I(0), |b| {
                b.bin(RtBin::Or, t, stack, Opnd::I(LIVE));
                b.push(RtOp::Store32(rec, REC_IN, t));
                b.set(stack, i);
            });
        });
        b.loop_(|b| {
            b.if_(RtCmp::Eq, stack, Opnd::I(NO_LINK), |b| {
                b.push(RtOp::Break(0));
            });
            b.record(rec, records, stack);
            b.push(RtOp::Load32(stack, rec, REC_IN));
            b.bin(RtBin::And, stack, stack, Opnd::I(NO_LINK));
            b.imm(t, LIVE);
            b.push(RtOp::Store32(rec, REC_IN, t));
            b.push(RtOp::Load64(cell, rec, REC_CELL));
            b.read_shape(cell, s, tag);
            b.bin(RtBin::Add, live, live, s.n.into());
            b.bin(RtBin::Add, live, live, Opnd::I(1));
            b.bin(RtBin::Add, to_free, to_free, Opnd::I(1));
            b.imm(next, 0);
            b.each_child(cell, s, next, v, t, |b| {
                b.bin(RtBin::And, u, t, Opnd::I(COUNT_MASK));
                b.find(v, records, len, rec, t);
                b.if_(RtCmp::Eq, rec, Opnd::I(0), |b| b.push(RtOp::Continue(0)));
                b.push(RtOp::Load32(t, rec, REC_IN));
                b.if_(RtCmp::Ge, t, Opnd::I(LIVE), |b| b.push(RtOp::Continue(0)));
                b.bin(RtBin::Or, t, stack, Opnd::I(LIVE));
                b.push(RtOp::Store32(rec, REC_IN, t));
                b.set(stack, u);
            });
        });
        // The stack of the search in step 4: an index and the next field, for each live cell.
        b.bin(RtBin::Shl, path_bytes, to_free, Opnd::I(3));
        b.bin(RtBin::Sub, to_free, len, to_free.into());

        // Step 4: a cycle of ordinary cells can hang from a candidate that dies. The live cell
        // where the path leaves the dead cells takes over as a candidate.
        b.if_(RtCmp::Eq, to_free, Opnd::I(0), |b| b.imm(path_bytes, 0));
        b.if_(RtCmp::Ne, path_bytes, Opnd::I(0), |b| {
            b.push(RtOp::PagesNew(path, path_bytes));
            b.if_(RtCmp::Eq, path, Opnd::I(0), |b| {
                b.imm(path_bytes, 0);
                b.imm(failed, 1);
            });
        });
        b.if_(RtCmp::Ne, path_bytes, Opnd::I(0), |b| {
            b.for_(i, len, |b| {
                b.record(rec, records, i);
                b.push(RtOp::Load32(t, rec, REC_IN));
                b.if_(RtCmp::Lt, t, Opnd::I(LIVE), |b| {
                    b.push(RtOp::Load64(cell, rec, REC_CELL));
                    b.read_shape(cell, s, tag);
                    b.imm(next, 0);
                    b.each_child(cell, s, next, v, t, |b| {
                        b.bin(RtBin::And, u, t, Opnd::I(COUNT_MASK));
                        b.find(v, records, len, rec, t);
                        b.if_(RtCmp::Eq, rec, Opnd::I(0), |b| b.push(RtOp::Continue(0)));
                        b.push(RtOp::Load32(t, rec, REC_IN));
                        b.if_(RtCmp::Lt, t, Opnd::I(LIVE), |b| b.push(RtOp::Continue(0)));
                        b.push(RtOp::Load32(t, rec, REC_RC));
                        b.if_(RtCmp::Ge, t, Opnd::I(CANDIDATE), |b| {
                            b.push(RtOp::Continue(0));
                        });
                        b.push(RtOp::Load32(t, rec, REC_IN));
                        b.if_(RtCmp::Eq, t, Opnd::I(LIVE), |b| {
                            search_cycle(b, u, path, records, len, s2, tag);
                            b.record(rec, records, u);
                            b.push(RtOp::Load32(t, rec, REC_IN));
                        });
                        b.bin(RtBin::And, t, t, Opnd::I(COLOUR_CYCLE));
                        b.if_(RtCmp::Eq, t, Opnd::I(0), |b| b.push(RtOp::Continue(0)));
                        b.append_candidate(v, x);
                        b.if_(RtCmp::Eq, x, Opnd::I(0), |b| {
                            b.imm(failed, 1);
                            b.push(RtOp::Break(0));
                        });
                        b.push(RtOp::Load32(t, rec, REC_RC));
                        b.bin(RtBin::Or, t, t, Opnd::I(CANDIDATE));
                        b.push(RtOp::Store32(rec, REC_RC, t));
                    });
                    b.if_(RtCmp::Ne, failed, Opnd::I(0), |b| b.push(RtOp::Break(0)));
                });
            });
            b.push(RtOp::PagesFree(path, path_bytes));
        });
    });

    // Nothing has been freed so far. Put the counts back: of every cell when the memory ran
    // out, and of the live cells otherwise. The dead cells keep the index of their record.
    b.for_(i, len, |b| {
        b.record(rec, records, i);
        b.if_(RtCmp::Eq, failed, Opnd::I(0), |b| {
            b.push(RtOp::Load32(t, rec, REC_IN));
            b.if_(RtCmp::Lt, t, Opnd::I(LIVE), |b| {
                b.bin(RtBin::Add, i, i, Opnd::I(1));
                b.push(RtOp::Continue(0));
            });
        });
        b.push(RtOp::Load64(cell, rec, REC_CELL));
        b.push(RtOp::Load32(t, rec, REC_RC));
        b.push(RtOp::Store32(cell, 0, t));
    });
    b.if_else(
        RtCmp::Ne,
        failed,
        Opnd::I(0),
        |b| {
            // Do not try again before the program has grown.
            b.bin(RtBin::Add, live, fields, Opnd::I(0));
        },
        |b| {
            // Step 6: the candidates that stay, and the new ones after them.
            let (from, to, all) = (b.var(), b.var(), b.var());
            b.push(RtOp::LoadState(list, CycleWord::List));
            b.push(RtOp::LoadState(all, CycleWord::ListLen));
            b.set(to, list);
            b.set(from, list);
            b.for_(i, all, |b| {
                b.push(RtOp::Load64(cell, from, 0));
                b.bin(RtBin::Add, from, from, Opnd::I(8));
                b.imm(t, LIVE);
                b.if_(RtCmp::Lt, i, roots.into(), |b| {
                    b.record(rec, records, i);
                    b.push(RtOp::Load32(t, rec, REC_IN));
                });
                b.if_(RtCmp::Ge, t, Opnd::I(LIVE), |b| {
                    b.push(RtOp::Store64(to, 0, cell));
                    b.bin(RtBin::Sub, t, to, list.into());
                    b.bin(RtBin::Shr, t, t, Opnd::I(3));
                    b.keep_place(cell, t, tag);
                    b.bin(RtBin::Add, to, to, Opnd::I(8));
                });
            });
            b.bin(RtBin::Sub, to, to, list.into());
            b.bin(RtBin::Shr, to, to, Opnd::I(3));
            b.push(RtOp::StoreState(CycleWord::ListLen, to));

            // Step 5: take back the references that the dead cells hold, then free them.
            b.if_(RtCmp::Ne, to_free, Opnd::I(0), |b| {
                b.for_(i, len, |b| {
                    b.record(rec, records, i);
                    b.push(RtOp::Load32(t, rec, REC_IN));
                    b.if_(RtCmp::Lt, t, Opnd::I(LIVE), |b| {
                        b.push(RtOp::Load64(cell, rec, REC_CELL));
                        b.read_shape(cell, s, tag);
                        b.imm(next, 0);
                        b.each_child(cell, s, next, v, t, |b| {
                            b.find(v, records, len, rec, t);
                            b.if_(RtCmp::Ne, rec, Opnd::I(0), |b| {
                                b.push(RtOp::Load32(t, rec, REC_IN));
                                b.if_(RtCmp::Lt, t, Opnd::I(LIVE), |b| {
                                    b.push(RtOp::Continue(0));
                                });
                            });
                            b.push(RtOp::Drop(v));
                        });
                    });
                });
                b.for_(i, len, |b| {
                    b.record(rec, records, i);
                    b.push(RtOp::Load32(t, rec, REC_IN));
                    b.if_(RtCmp::Lt, t, Opnd::I(LIVE), |b| {
                        b.push(RtOp::Load64(cell, rec, REC_CELL));
                        b.push(RtOp::FreeCell(cell));
                    });
                });
            });
        },
    );

    b.bin(RtBin::Shl, t, cap, Opnd::I(REC_SHIFT));
    b.if_(RtCmp::Ge, t, Opnd::I(KEPT_RECORD_BYTES + 1), |b| {
        b.push(RtOp::PagesFree(records, t));
        b.imm(t, 0);
        b.push(RtOp::StoreState(CycleWord::Records, t));
        b.push(RtOp::StoreState(CycleWord::RecordsCap, t));
    });
    b.push(RtOp::LoadState(t, CycleWord::FieldsRead));
    b.bin(RtBin::Add, t, t, fields.into());
    b.push(RtOp::StoreState(CycleWord::FieldsRead, t));
    set_limits(&mut b, live, settings);
    b.finish()
}

/// Sets when the next collection starts: after `max(min_made, live / 4)` new candidates, or at
/// `max(min_used, 2 * used)` bytes.
fn set_limits(b: &mut B, live: Var, settings: &CycleSettings) {
    let (t, u) = (b.var(), b.var());
    b.imm(t, 0);
    b.push(RtOp::StoreState(CycleWord::Made, t));
    let above = |b: &mut B, x: Var, min: i64, word: CycleWord| {
        b.if_else(
            RtCmp::Lt,
            x,
            Opnd::I(min),
            |b| b.imm(x, 0),
            |b| b.bin(RtBin::Sub, x, x, Opnd::I(min)),
        );
        b.push(RtOp::StoreState(word, x));
    };
    b.bin(RtBin::Shr, u, live, Opnd::I(2));
    above(
        b,
        u,
        i64::from(settings.min_made),
        CycleWord::MadeLimitExtra,
    );
    b.push(RtOp::HeapUsed(u));
    b.bin(RtBin::Shl, u, u, Opnd::I(1));
    above(b, u, settings.min_used as i64, CycleWord::UsedLimitExtra);
    b.push(RtOp::LoadState(t, CycleWord::Collections));
    b.bin(RtBin::Add, t, t, Opnd::I(1));
    b.push(RtOp::StoreState(CycleWord::Collections, t));
}

/// Finds whether record `start` reaches a cycle of ordinary cells, or a thunk under evaluation,
/// whose fields are not read here, and colours the records on the way. A depth first walk over
/// the ordinary cells, which `start` reaches and are therefore live; `path` has room for them.
fn search_cycle(b: &mut B, start: Var, path: Var, records: Var, len: Var, s: Shape, tag: Var) {
    let (top, rec, cell, next, v, t, child, index) = (
        b.var(),
        b.var(),
        b.var(),
        b.var(),
        b.var(),
        b.var(),
        b.var(),
        b.var(),
    );
    let colour = |b: &mut B, bits: i64| {
        b.push(RtOp::Load32(t, rec, REC_IN));
        b.bin(RtBin::Or, t, t, Opnd::I(bits));
        b.push(RtOp::Store32(rec, REC_IN, t));
    };
    b.set(top, path);
    b.push(RtOp::Store32(top, 0, start));
    b.imm(t, 0);
    b.push(RtOp::Store32(top, 4, t));
    b.record(rec, records, start);
    colour(b, COLOUR_OPEN);
    b.loop_(|b| {
        b.push(RtOp::Load32(index, top, 0));
        b.record(rec, records, index);
        b.push(RtOp::Load64(cell, rec, REC_CELL));
        b.push(RtOp::Load32(next, top, 4));
        b.read_shape(cell, s, tag);
        b.if_(RtCmp::Ne, s.busy, Opnd::I(0), |b| colour(b, COLOUR_CYCLE));
        b.imm(child, 0);
        b.each_child(cell, s, next, v, t, |b| {
            b.bin(RtBin::And, index, t, Opnd::I(COUNT_MASK));
            b.find(v, records, len, child, t);
            b.if_(RtCmp::Eq, child, Opnd::I(0), |b| b.push(RtOp::Continue(0)));
            b.push(RtOp::Load32(t, child, REC_RC));
            b.if_(RtCmp::Ge, t, Opnd::I(CANDIDATE), |b| {
                b.imm(child, 0);
                b.push(RtOp::Continue(0));
            });
            b.push(RtOp::Load32(t, child, REC_IN));
            b.bin(RtBin::And, t, t, Opnd::I(COLOURS));
            b.if_(RtCmp::Eq, t, Opnd::I(0), |b| b.push(RtOp::Break(0)));
            b.imm(child, 0);
            b.bin(RtBin::And, t, t, Opnd::I(COLOUR_OPEN | COLOUR_CYCLE));
            b.if_(RtCmp::Ne, t, Opnd::I(0), |b| colour(b, COLOUR_CYCLE));
        });
        b.if_(RtCmp::Ne, child, Opnd::I(0), |b| {
            b.push(RtOp::Store32(top, 4, next));
            b.bin(RtBin::Add, top, top, Opnd::I(8));
            b.push(RtOp::Store32(top, 0, index));
            b.imm(t, 0);
            b.push(RtOp::Store32(top, 4, t));
            b.set(rec, child);
            colour(b, COLOUR_OPEN);
            b.push(RtOp::Continue(0));
        });
        // All the fields are done: close the cell, and tell the one before it.
        b.push(RtOp::Load32(t, rec, REC_IN));
        b.bin(RtBin::Add, t, t, Opnd::I(COLOUR_DONE - COLOUR_OPEN));
        b.push(RtOp::Store32(rec, REC_IN, t));
        b.if_(RtCmp::Eq, top, path.into(), |b| b.push(RtOp::Break(0)));
        b.bin(RtBin::Sub, top, top, Opnd::I(8));
        b.bin(RtBin::And, t, t, Opnd::I(COLOUR_CYCLE));
        b.if_(RtCmp::Ne, t, Opnd::I(0), |b| {
            b.push(RtOp::Load32(index, top, 0));
            b.record(rec, records, index);
            colour(b, COLOUR_CYCLE);
        });
    });
}

#[cfg(test)]
#[path = "cycle_rt_tests.rs"]
mod tests;
