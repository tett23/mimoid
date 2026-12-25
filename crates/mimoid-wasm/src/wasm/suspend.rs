//! Deep evaluation with frames on the heap (root ADR 0301, `WasmStackMode::Heap`).
//!
//! This pass rewrites a finished module, so the output of `WasmStackMode::Host` does not depend
//! on it. A function that may take part in deep evaluation counts the calls that wait for a
//! result. At the limit it writes its parameters to a frame on the heap and returns. Each
//! caller then writes its live locals to a frame and returns too, until the exported function
//! is reached. That function runs the frames one after another, the innermost first.
//!
//! To continue in the middle of a function, the pass splits the body after every call that may
//! suspend, and gives the parts numbers for a `br_table`. Control flow without such a call
//! keeps its form.

use super::{TAG_BYTEARRAY, write_i32_leb, write_u32_leb};
use mimoid_ir::WasmSuspendSettings;
use std::collections::BTreeMap;

const I32: u8 = 0x7F;
const I64: u8 = 0x7E;
const F32: u8 = 0x7D;
const F64: u8 = 0x7C;
const V128: u8 = 0x7B;
const EMPTY: u8 = 0x40;

/// `$state`: a call returned because the evaluation suspends.
const SUSPENDING: i32 = 1;
/// `$state`: the next function reads its frame from `$cur`.
const RESUMING: i32 = 2;

// The frame has the header of a byte array: `+0` reference count, `+4` tag, and `0` at `+12`,
// so that `__mimoid_drop` finds no references in it.
const FRAME_NEXT: u32 = 8;
const FRAME_NO_REFS: u32 = 12;
const FRAME_FUNC: u32 = 16;
const FRAME_PC: u32 = 20;
const FRAME_LOCALS: u32 = 24;

/// What the pass needs to know of the module.
#[derive(Debug, Clone)]
pub(super) struct SuspendEnv {
    /// `alloc(size: i32) -> i32`.
    pub(super) alloc: u32,
    /// `drop(cell: i64)`.
    pub(super) drop: u32,
    /// The global with the remaining fuel. Frames do not use fuel (ADR 0018).
    pub(super) fuel_global: Option<u32>,
    /// The functions of the cycle collection, which must run to their end (ADR 0209).
    pub(super) collection: Vec<u32>,
    pub(super) settings: WasmSuspendSettings,
}

// ---- the module -------------------------------------------------------------------------

type R<T> = Result<T, String>;

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn done(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn u8(&mut self) -> R<u8> {
        let v = *self
            .bytes
            .get(self.pos)
            .ok_or("unexpected end of the Wasm module")?;
        self.pos += 1;
        Ok(v)
    }

    fn u32(&mut self) -> R<u32> {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let x = self.u8()?;
            v |= u64::from(x & 0x7F) << shift;
            if x & 0x80 == 0 {
                return u32::try_from(v).map_err(|e| e.to_string());
            }
            shift += 7;
            if shift > 35 {
                return Err("a number in the Wasm module is too long".to_owned());
            }
        }
    }

    fn skip_leb(&mut self) -> R<()> {
        while self.u8()? & 0x80 != 0 {}
        Ok(())
    }

    fn i32(&mut self) -> R<i32> {
        let mut v = 0i64;
        let mut shift = 0;
        loop {
            let x = self.u8()?;
            v |= i64::from(x & 0x7F) << shift;
            shift += 7;
            if x & 0x80 == 0 {
                if x & 0x40 != 0 {
                    v |= -1i64 << shift;
                }
                return i32::try_from(v).map_err(|e| e.to_string());
            }
        }
    }

    fn take(&mut self, n: usize) -> R<&'a [u8]> {
        let s = self
            .bytes
            .get(self.pos..self.pos + n)
            .ok_or("unexpected end of the Wasm module")?;
        self.pos += n;
        Ok(s)
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Sig {
    params: Vec<u8>,
    results: Vec<u8>,
}

struct Func {
    ty: u32,
    locals: Vec<u8>,
    code: Vec<u8>,
}

/// The parts of the module that the pass reads or changes. The other sections are copied.
struct Module {
    types: Vec<Sig>,
    imported: Vec<u32>,
    funcs: Vec<Func>,
    global_types: Vec<u8>,
    sections: Vec<(u8, Vec<u8>)>,
}

impl Module {
    fn parse(bytes: &[u8]) -> R<Self> {
        let mut r = Reader::new(bytes);
        r.take(8)?;
        let mut m = Self {
            types: Vec::new(),
            imported: Vec::new(),
            funcs: Vec::new(),
            global_types: Vec::new(),
            sections: Vec::new(),
        };
        let mut func_types = Vec::new();
        while !r.done() {
            let id = r.u8()?;
            let len = r.u32()? as usize;
            let body = r.take(len)?;
            let mut s = Reader::new(body);
            match id {
                1 => {
                    for _ in 0..s.u32()? {
                        if s.u8()? != 0x60 {
                            return Err("unknown Wasm type".to_owned());
                        }
                        let n = s.u32()? as usize;
                        let params = s.take(n)?.to_vec();
                        let n = s.u32()? as usize;
                        let results = s.take(n)?.to_vec();
                        if results.len() > 1 {
                            return Err("a function with several results".to_owned());
                        }
                        m.types.push(Sig { params, results });
                    }
                }
                2 => {
                    for _ in 0..s.u32()? {
                        for _ in 0..2 {
                            let n = s.u32()? as usize;
                            s.take(n)?;
                        }
                        match s.u8()? {
                            0 => m.imported.push(s.u32()?),
                            2 => {
                                let flags = s.u8()?;
                                s.u32()?;
                                if flags & 1 != 0 {
                                    s.u32()?;
                                }
                            }
                            k => return Err(format!("import of kind {k}")),
                        }
                    }
                }
                3 => {
                    for _ in 0..s.u32()? {
                        func_types.push(s.u32()?);
                    }
                }
                6 => {
                    for _ in 0..s.u32()? {
                        m.global_types.push(s.u8()?);
                        s.u8()?;
                        s.u8()?;
                        s.skip_leb()?;
                        if s.u8()? != 0x0B {
                            return Err("unknown initial value of a global".to_owned());
                        }
                    }
                }
                10 => {
                    for i in 0..s.u32()? as usize {
                        let n = s.u32()? as usize;
                        let mut f = Reader::new(s.take(n)?);
                        let mut locals = Vec::new();
                        for _ in 0..f.u32()? {
                            let n = f.u32()? as usize;
                            let ty = f.u8()?;
                            locals.resize(locals.len() + n, ty);
                        }
                        let ty = *func_types.get(i).ok_or("a body without a type")?;
                        m.funcs.push(Func {
                            ty,
                            locals,
                            code: f.bytes[f.pos..].to_vec(),
                        });
                    }
                }
                _ => {}
            }
            m.sections.push((id, body.to_vec()));
        }
        Ok(m)
    }

    fn type_of(&self, func: u32) -> u32 {
        let n = self.imported.len() as u32;
        if func < n {
            self.imported[func as usize]
        } else {
            self.funcs[(func - n) as usize].ty
        }
    }

    fn sig(&self, ty: u32) -> &Sig {
        &self.types[ty as usize]
    }

    fn intern(&mut self, params: &[u8], results: &[u8]) -> u32 {
        let sig = Sig {
            params: params.to_vec(),
            results: results.to_vec(),
        };
        if let Some(i) = self.types.iter().position(|t| *t == sig) {
            return i as u32;
        }
        self.types.push(sig);
        self.types.len() as u32 - 1
    }
}

// ---- instructions -----------------------------------------------------------------------

/// One instruction: its bytes, and the first numbers after the opcode.
#[derive(Clone, Copy)]
struct Ins {
    start: u32,
    end: u32,
    op: u8,
    /// The index, the label, the block type, or the second byte of a prefixed opcode.
    imm: u32,
    /// `block`, `loop`, `if`: the position of `else` (`0` without one) and of `end`.
    els: u32,
    close: u32,
    /// A call that may suspend is inside, so the construct is split.
    split: bool,
}

fn decode(code: &[u8]) -> R<Vec<Ins>> {
    let mut r = Reader::new(code);
    let mut out: Vec<Ins> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    while !r.done() {
        let start = r.pos as u32;
        let op = r.u8()?;
        let mut imm = 0;
        match op {
            0x02..=0x04 => {
                imm = u32::from(r.u8()?);
                if imm != u32::from(EMPTY) && !(0x7B..=0x7F).contains(&imm) {
                    return Err("a block with parameters".to_owned());
                }
                open.push(out.len());
            }
            0x05 => {
                let o = *open.last().ok_or("`else` without `if`")?;
                out[o].els = out.len() as u32;
            }
            0x0B => {
                if let Some(o) = open.pop() {
                    out[o].close = out.len() as u32;
                }
            }
            0x0C | 0x0D | 0x10 | 0x12 | 0x20..=0x24 => imm = r.u32()?,
            0x11 | 0x13 => {
                imm = r.u32()?;
                r.u32()?;
            }
            0x0E => {
                for _ in 0..=r.u32()? {
                    r.u32()?;
                }
            }
            0x28..=0x3E => {
                r.u32()?;
                r.u32()?;
            }
            0x3F | 0x40 => {
                r.u8()?;
            }
            0x41 | 0x42 => r.skip_leb()?,
            0x43 => {
                r.take(4)?;
            }
            0x44 => {
                r.take(8)?;
            }
            0x00 | 0x01 | 0x0F | 0x1A | 0x1B | 0x45..=0xC4 => {}
            0xFC => {
                imm = r.u32()?;
                match imm {
                    0..=7 => {}
                    10 => {
                        r.take(2)?;
                    }
                    11 => {
                        r.take(1)?;
                    }
                    _ => return Err(format!("unknown Wasm opcode 0xFC {imm}")),
                }
            }
            0xFD => {
                imm = r.u32()?;
                match imm {
                    0..=11 => {
                        r.u32()?;
                        r.u32()?;
                    }
                    12 | 13 => {
                        r.take(16)?;
                    }
                    21..=34 => {
                        r.take(1)?;
                    }
                    84..=91 => {
                        r.u32()?;
                        r.u32()?;
                        r.take(1)?;
                    }
                    92 | 93 => {
                        r.u32()?;
                        r.u32()?;
                    }
                    _ => {}
                }
            }
            _ => return Err(format!("unknown Wasm opcode {op:#x}")),
        }
        out.push(Ins {
            start,
            end: r.pos as u32,
            op,
            imm,
            els: 0,
            close: 0,
            split: false,
        });
    }
    Ok(out)
}

/// The operands an instruction takes, and its result. `None` for the instructions that
/// `Splitter` handles itself.
fn effect(op: u8, imm: u32) -> R<(usize, Option<u8>)> {
    Ok(match op {
        0x01 => (0, None),
        0x1A => (1, None),
        0x28 | 0x2C..=0x2F => (1, Some(I32)),
        0x29 | 0x30..=0x35 => (1, Some(I64)),
        0x2A => (1, Some(F32)),
        0x2B => (1, Some(F64)),
        0x36..=0x3E => (2, None),
        0x3F => (0, Some(I32)),
        0x40 => (1, Some(I32)),
        0x41 => (0, Some(I32)),
        0x42 => (0, Some(I64)),
        0x43 => (0, Some(F32)),
        0x44 => (0, Some(F64)),
        0x45 | 0x50 => (1, Some(I32)),
        0x46..=0x4F | 0x51..=0x66 => (2, Some(I32)),
        0x67..=0x69 => (1, Some(I32)),
        0x6A..=0x78 => (2, Some(I32)),
        0x79..=0x7B => (1, Some(I64)),
        0x7C..=0x8A => (2, Some(I64)),
        0x8B..=0x91 => (1, Some(F32)),
        0x92..=0x98 => (2, Some(F32)),
        0x99..=0x9F => (1, Some(F64)),
        0xA0..=0xA6 => (2, Some(F64)),
        0xA7..=0xAB | 0xBC | 0xC0 | 0xC1 => (1, Some(I32)),
        0xAC..=0xB1 | 0xBD | 0xC2..=0xC4 => (1, Some(I64)),
        0xB2..=0xB6 | 0xBE => (1, Some(F32)),
        0xB7..=0xBB | 0xBF => (1, Some(F64)),
        0xFC => match imm {
            0..=3 => (1, Some(I32)),
            4..=7 => (1, Some(I64)),
            _ => (3, None),
        },
        0xFD => match imm {
            0..=10 | 92 | 93 => (1, Some(V128)),
            11 => (2, None),
            12 => (0, Some(V128)),
            15..=20 => (1, Some(V128)),
            21 | 22 | 24 | 25 | 27 => (1, Some(I32)),
            29 => (1, Some(I64)),
            31 => (1, Some(F32)),
            33 => (1, Some(F64)),
            23 | 26 | 28 | 30 | 32 | 34 => (2, Some(V128)),
            // Comparisons, bitwise and arithmetic instructions of two vectors.
            13 | 14 | 35..=76 | 78..=81 => (2, Some(V128)),
            // i32x4 and i64x2: add, sub, mul, min, max; f64x2: add, sub, mul, div, min, max.
            174 | 177 | 181..=185 | 206 | 209 | 213 | 240..=245 => (2, Some(V128)),
            _ => return Err(format!("unknown Wasm vector opcode {imm}")),
        },
        _ => return Err(format!("unexpected Wasm opcode {op:#x}")),
    })
}

// ---- splitting --------------------------------------------------------------------------

enum Target {
    /// A construct that stays as it is.
    Inner(u32),
    Part(usize),
}

enum Item {
    /// Bytes `buf[start..end]` without jumps and locals.
    Bytes(usize, usize),
    I32Const(i32),
    Get(u32),
    Set(u32),
    Tee(u32),
    /// The start of a construct that stays as it is, whose opcode is in the bytes before.
    Open,
    Else,
    Close,
    Goto(usize),
    /// Jumps when the operand is not zero.
    GotoIf(usize),
    Table(Vec<Target>),
    /// After a call: suspends when the call did, to continue at part `resume`.
    Check {
        resume: usize,
    },
    /// The start of a part that reads its frame, then takes `result` from its global.
    Resume {
        next: usize,
        result: Option<(u32, u8)>,
    },
}

struct Label {
    /// The part where a jump to the label goes.
    part: usize,
    /// The part after the construct (differs from `part` for a loop).
    after: usize,
    /// The part of `else`, until it starts.
    els: Option<usize>,
    result: Option<u8>,
    height: usize,
    is_loop: bool,
}

/// Splits a body into parts at the calls that may suspend.
struct Splitter<'a> {
    code: &'a [u8],
    ins: Vec<Ins>,
    module: &'a Module,
    suspends: &'a [bool],
    globals: Globals,
    parts: Vec<Vec<Item>>,
    /// The parts in the order of the output.
    order: Vec<usize>,
    cur: usize,
    buf: Vec<u8>,
    stack: Vec<u8>,
    labels: Vec<Label>,
    locals: Vec<u8>,
    slots: BTreeMap<(usize, u8), u32>,
    /// Parts that only jump by the value of a local: the local, and the targets.
    dispatch: BTreeMap<usize, (u32, Vec<usize>)>,
    result: Option<u8>,
}

impl Splitter<'_> {
    fn new_part(&mut self) -> usize {
        self.parts.push(Vec::new());
        self.parts.len() - 1
    }

    fn start(&mut self, part: usize) {
        self.order.push(part);
        self.cur = part;
    }

    fn push(&mut self, item: Item) {
        self.parts[self.cur].push(item);
    }

    fn bytes(&mut self, f: impl FnOnce(&mut Vec<u8>)) {
        let start = self.buf.len();
        f(&mut self.buf);
        let end = self.buf.len();
        if let Some(Item::Bytes(_, e)) = self.parts[self.cur].last_mut()
            && *e == start
        {
            *e = end;
        } else {
            self.push(Item::Bytes(start, end));
        }
    }

    fn copy(&mut self, i: usize) {
        let code = self.code;
        let Ins { start, end, .. } = self.ins[i];
        self.bytes(|b| b.extend_from_slice(&code[start as usize..end as usize]));
    }

    /// The local that holds the operand at height `at` between two parts.
    fn slot(&mut self, at: usize, ty: u8) -> u32 {
        let locals = &mut self.locals;
        *self.slots.entry((at, ty)).or_insert_with(|| {
            locals.push(ty);
            locals.len() as u32 - 1
        })
    }

    /// Moves the operands from height `from` on to their slots.
    fn spill(&mut self, from: usize) {
        for at in (from..self.stack.len()).rev() {
            let l = self.slot(at, self.stack[at]);
            self.push(Item::Set(l));
        }
    }

    fn reload(&mut self) {
        for at in 0..self.stack.len() {
            let l = self.slot(at, self.stack[at]);
            self.push(Item::Get(l));
        }
    }

    /// Moves the value of a jump to the slot that its target reads.
    fn pass_value(&mut self, height: usize, ty: Option<u8>) {
        if let Some(ty) = ty {
            let l = self.slot(height, ty);
            self.push(Item::Set(l));
        }
    }

    fn table_targets(&self, i: usize) -> R<Vec<u32>> {
        let mut r = Reader::new(&self.code[self.ins[i].start as usize + 1..]);
        (0..=r.u32()?).map(|_| r.u32()).collect()
    }

    /// The dispatch of the code generator: a loop around one block for each target, which
    /// starts with a `br_table`. Returns the local that is read, and the number of blocks.
    fn dispatch_at(&self, i: usize) -> Option<(u32, usize)> {
        let mut k = i + 1;
        while self.ins.get(k)?.op == 0x02 {
            k += 1;
        }
        (k > i + 1 && self.ins[k].op == 0x20 && self.ins.get(k + 1)?.op == 0x0E)
            .then(|| (self.ins[k].imm, k - i - 1))
    }

    fn mark(&mut self) {
        let mut open: Vec<usize> = Vec::new();
        for i in 0..self.ins.len() {
            match self.ins[i].op {
                0x02..=0x04 => open.push(i),
                0x0B => {
                    if let Some(o) = open.pop()
                        && self.ins[o].split
                        && let Some(&p) = open.last()
                    {
                        self.ins[p].split = true;
                    }
                }
                0x10 | 0x11 if self.may_suspend(i) => {
                    if let Some(&o) = open.last() {
                        self.ins[o].split = true;
                    }
                }
                _ => {}
            }
        }
        for i in 0..self.ins.len() {
            if self.ins[i].op == 0x03
                && self.ins[i].split
                && let Some((_, n)) = self.dispatch_at(i)
            {
                for block in &mut self.ins[i + 1..=i + n] {
                    block.split = true;
                }
            }
        }
    }

    fn may_suspend(&self, i: usize) -> bool {
        match self.ins[i].op {
            0x10 => self.suspends[self.ins[i].imm as usize],
            0x11 => true,
            _ => false,
        }
    }

    fn sig_of_call(&self, i: usize) -> &Sig {
        let Ins { op, imm, .. } = self.ins[i];
        self.module.sig(match op {
            0x10 | 0x12 => self.module.type_of(imm),
            _ => imm,
        })
    }

    fn result_type(imm: u32) -> Option<u8> {
        (imm != u32::from(EMPTY)).then_some(imm as u8)
    }

    fn run(&mut self) -> R<()> {
        self.mark();
        let end = self.new_part();
        self.labels.push(Label {
            part: end,
            after: end,
            els: None,
            result: self.result,
            height: 0,
            is_loop: false,
        });
        let first = self.new_part();
        self.start(first);
        let mut i = 0;
        while i < self.ins.len() {
            i = self.step(i)?;
        }
        Ok(())
    }

    /// Ends the current part without a next one, and goes to the `else` or `end` of the
    /// construct, because the code until there is dead.
    fn dead_until_close(&self, mut i: usize) -> usize {
        loop {
            match self.ins[i].op {
                0x02..=0x04 => i = self.ins[i].close as usize + 1,
                0x05 | 0x0B => return i,
                _ => i += 1,
            }
        }
    }

    fn pop(&mut self, n: usize) -> R<()> {
        let left = self
            .stack
            .len()
            .checked_sub(n)
            .ok_or("operands are missing in the Wasm code")?;
        self.stack.truncate(left);
        Ok(())
    }

    fn step(&mut self, i: usize) -> R<usize> {
        let Ins { op, imm, close, .. } = self.ins[i];
        match op {
            0x02..=0x04 if !self.ins[i].split => {
                if op == 0x04 {
                    self.pop(1)?;
                }
                self.copy_construct(i)?;
                self.stack.extend(Self::result_type(imm));
                return Ok(close as usize + 1);
            }
            0x02 => {
                // A jump out of the block finds the operands below it in their slots.
                if !self.stack.is_empty() {
                    self.spill(0);
                    self.reload();
                }
                let part = self.new_part();
                self.labels.push(Label {
                    part,
                    after: part,
                    els: None,
                    result: Self::result_type(imm),
                    height: self.stack.len(),
                    is_loop: false,
                });
            }
            0x03 => {
                let part = self.new_part();
                let after = self.new_part();
                self.spill(0);
                self.push(Item::Goto(part));
                self.start(part);
                self.labels.push(Label {
                    part,
                    after,
                    els: None,
                    result: Self::result_type(imm),
                    height: self.stack.len(),
                    is_loop: true,
                });
                self.reload();
            }
            0x04 => {
                let (then, els, after) = (self.new_part(), self.new_part(), self.new_part());
                self.pop(1)?;
                if !self.stack.is_empty() {
                    self.stack.push(I32);
                    let cond = self.slot(self.stack.len() - 1, I32);
                    self.spill(0);
                    self.pop(1)?;
                    self.push(Item::Get(cond));
                }
                self.bytes(|b| b.push(0x45)); // i32.eqz
                self.push(Item::GotoIf(els));
                self.push(Item::Goto(then));
                self.start(then);
                self.labels.push(Label {
                    part: after,
                    after,
                    els: Some(els),
                    result: Self::result_type(imm),
                    height: self.stack.len(),
                    is_loop: false,
                });
                self.reload();
            }
            0x05 => {
                self.leave_arm(true);
                let label = self.labels.last_mut().ok_or("`else` without `if`")?;
                let (els, height) = (label.els.take().ok_or("two `else`")?, label.height);
                self.stack.truncate(height);
                self.start(els);
                self.reload();
            }
            0x0B => self.close(true)?,
            0x0C => {
                let k = self.labels.len() - 1 - imm as usize;
                self.jump_value(k);
                self.push(Item::Goto(self.labels[k].part));
                return self.after_dead(i + 1);
            }
            0x0D => {
                let k = self.labels.len() - 1 - imm as usize;
                self.pop(1)?;
                if self.labels[k].result.is_some() && !self.labels[k].is_loop {
                    return Err("a conditional jump with a value".to_owned());
                }
                self.push(Item::GotoIf(self.labels[k].part));
            }
            0x0E => {
                self.pop(1)?;
                let targets: Vec<usize> = self
                    .table_targets(i)?
                    .into_iter()
                    .map(|d| self.labels.len() - 1 - d as usize)
                    .collect();
                if targets
                    .iter()
                    .any(|&k| self.labels[k].result.is_some() && !self.labels[k].is_loop)
                {
                    return Err("a table jump with a value".to_owned());
                }
                let parts: Vec<usize> = targets.iter().map(|&k| self.labels[k].part).collect();
                if let [Item::Get(l)] = self.parts[self.cur][..] {
                    self.dispatch.insert(self.cur, (l, parts.clone()));
                }
                self.push(Item::Table(parts.into_iter().map(Target::Part).collect()));
                return self.after_dead(i + 1);
            }
            0x00 | 0x0F | 0x12 | 0x13 => {
                self.copy(i);
                return self.after_dead(i + 1);
            }
            0x10 | 0x11 => {
                let sig = self.sig_of_call(i).clone();
                let n = sig.params.len() + usize::from(op == 0x11);
                if self.may_suspend(i) {
                    self.suspending_call(i, n, sig.results.first().copied())?;
                } else {
                    self.copy(i);
                    self.pop(n)?;
                    self.stack.extend(sig.results);
                }
            }
            0x1B => {
                self.copy(i);
                self.pop(2)?;
            }
            0x20..=0x22 => {
                match op {
                    0x20 => {
                        self.push(Item::Get(imm));
                        self.stack.push(self.locals[imm as usize]);
                    }
                    0x21 => {
                        self.push(Item::Set(imm));
                        self.pop(1)?;
                    }
                    _ => self.push(Item::Tee(imm)),
                };
            }
            0x23 => {
                self.copy(i);
                self.stack.push(self.module.global_types[imm as usize]);
            }
            0x24 => {
                self.copy(i);
                self.pop(1)?;
            }
            0x41 => {
                self.copy_const(i)?;
                self.stack.push(I32);
            }
            _ => {
                let (n, result) = effect(op, imm)?;
                self.copy(i);
                self.pop(n)?;
                self.stack.extend(result);
            }
        }
        Ok(i + 1)
    }

    fn copy_const(&mut self, i: usize) -> R<()> {
        let v = Reader::new(&self.code[self.ins[i].start as usize + 1..]).i32()?;
        self.push(Item::I32Const(v));
        Ok(())
    }

    fn jump_value(&mut self, k: usize) {
        let Label {
            result,
            height,
            is_loop,
            ..
        } = self.labels[k];
        if !is_loop {
            self.pass_value(height, result);
        }
    }

    /// The end of an arm that may run to its end.
    fn leave_arm(&mut self, reachable: bool) {
        let Some(l) = self.labels.last() else { return };
        let (after, height) = (l.after, l.height);
        if reachable {
            // No part ends with operands on the stack.
            self.spill(height);
            self.spill_below(height);
            self.push(Item::Goto(after));
        }
    }

    /// Moves the operands below a construct to their slots.
    fn spill_below(&mut self, height: usize) {
        let above = self.stack.split_off(height);
        self.spill(0);
        self.stack.extend(above);
    }

    fn close(&mut self, reachable: bool) -> R<()> {
        self.leave_arm(reachable);
        let l = self.labels.pop().ok_or("too many `end`")?;
        self.stack.truncate(l.height);
        if let Some(els) = l.els {
            // An `if` without `else` has no result.
            self.start(els);
            self.push(Item::Goto(l.after));
        }
        self.start(l.after);
        self.stack.extend(l.result);
        self.reload();
        if self.labels.is_empty() {
            self.bytes(|b| b.push(0x0F));
        }
        Ok(())
    }

    /// Goes on after an instruction that does not come back.
    fn after_dead(&mut self, i: usize) -> R<usize> {
        let at = self.dead_until_close(i);
        if self.ins[at].op == 0x05 {
            let label = self.labels.last_mut().ok_or("`else` without `if`")?;
            let (els, height) = (label.els.take().ok_or("two `else`")?, label.height);
            self.stack.truncate(height);
            self.start(els);
            self.reload();
        } else {
            self.close(false)?;
        }
        Ok(at + 1)
    }

    fn suspending_call(&mut self, i: usize, args: usize, result: Option<u8>) -> R<()> {
        let height = self
            .stack
            .len()
            .checked_sub(args)
            .ok_or("arguments are missing in the Wasm code")?;
        if height > 0 {
            self.spill(0);
            for at in height..self.stack.len() {
                let l = self.slot(at, self.stack[at]);
                self.push(Item::Get(l));
            }
        }
        self.stack.truncate(height);
        let Globals { depth, .. } = self.globals;
        self.bytes(|b| add_global(b, depth, 1));
        self.copy(i);
        let slot = result.map(|ty| (self.slot(height, ty), ty));
        if let Some((l, _)) = slot {
            self.push(Item::Set(l));
        }
        self.bytes(|b| add_global(b, depth, -1));
        let (resume, next) = (self.new_part(), self.new_part());
        self.push(Item::Check { resume });
        self.push(Item::Goto(next));
        self.start(resume);
        self.push(Item::Resume { next, result: slot });
        self.push(Item::Goto(next));
        self.start(next);
        self.stack.extend(result);
        self.reload();
        Ok(())
    }

    /// Copies a construct without a call that may suspend. Only the jumps to split constructs
    /// around it change.
    fn copy_construct(&mut self, i: usize) -> R<()> {
        let mut inner = 0u32;
        let close = self.ins[i].close as usize;
        for k in i..=close {
            let Ins { op, imm, .. } = self.ins[k];
            // The constructs around `i` that a label leaves, counted from the innermost.
            let outer = |s: &Self, d: u32| s.labels.len() - 1 - (d - inner) as usize;
            match op {
                0x02..=0x04 => {
                    self.copy(k);
                    self.push(Item::Open);
                    inner += 1;
                }
                0x05 => {
                    self.copy(k);
                    self.push(Item::Else);
                }
                0x0B => {
                    self.copy(k);
                    self.push(Item::Close);
                    inner -= 1;
                }
                0x0C if imm >= inner => {
                    let l = outer(self, imm);
                    self.jump_value(l);
                    self.push(Item::Goto(self.labels[l].part));
                }
                0x0D if imm >= inner => {
                    let l = outer(self, imm);
                    if self.labels[l].result.is_some() && !self.labels[l].is_loop {
                        return Err("a conditional jump with a value".to_owned());
                    }
                    self.push(Item::GotoIf(self.labels[l].part));
                }
                0x0E => {
                    let targets = self.table_targets(k)?;
                    if targets.iter().all(|&d| d < inner) {
                        self.copy(k);
                    } else {
                        let targets = targets
                            .into_iter()
                            .map(|d| {
                                if d < inner {
                                    Target::Inner(d)
                                } else {
                                    Target::Part(self.labels[outer(self, d)].part)
                                }
                            })
                            .collect();
                        self.push(Item::Table(targets));
                    }
                }
                0x20 => self.push(Item::Get(imm)),
                0x21 => self.push(Item::Set(imm)),
                0x22 => self.push(Item::Tee(imm)),
                0x41 => self.copy_const(k)?,
                _ => self.copy(k),
            }
        }
        Ok(())
    }

    /// Replaces "set the number, then go to the dispatch" by a jump to the target.
    fn skip_dispatch(&mut self) {
        for part in &mut self.parts {
            let mut k = 2;
            while k < part.len() {
                if let (Item::I32Const(n), Item::Set(l), Item::Goto(t)) =
                    (&part[k - 2], &part[k - 1], &part[k])
                    && let Some((local, targets)) = self.dispatch.get(t)
                    && local == l
                {
                    let to = usize::try_from(*n)
                        .ok()
                        .and_then(|n| targets.get(n))
                        .or(targets.last())
                        .copied()
                        .unwrap_or(*t);
                    part.splice(k - 2..=k, [Item::Goto(to)]);
                    k = k.saturating_sub(2).max(2);
                } else {
                    k += 1;
                }
            }
        }
    }
}

// ---- live locals ------------------------------------------------------------------------

#[derive(Clone)]
struct Bits(Vec<u64>);

impl Bits {
    fn new(n: usize) -> Self {
        Self(vec![0; n.div_ceil(64)])
    }

    fn has(&self, i: usize) -> bool {
        self.0[i / 64] >> (i % 64) & 1 != 0
    }

    fn set(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }

    fn unset(&mut self, i: usize) {
        self.0[i / 64] &= !(1 << (i % 64));
    }
}

/// For each part, the locals that it or a later part reads before it writes them.
fn live_locals(parts: &[Vec<Item>], order: &[usize], locals: usize) -> Vec<Bits> {
    /// The jumps of a part, with the locals written before each.
    struct Flow {
        read: Bits,
        exits: Vec<(usize, Bits)>,
    }
    let mut flows: BTreeMap<usize, Flow> = BTreeMap::new();
    for &p in order {
        let mut read = Bits::new(locals);
        let mut written = Bits::new(locals);
        let mut exits: Vec<(usize, Bits)> = Vec::new();
        // The writes inside a construct count only until its end.
        let mut log: Vec<u32> = Vec::new();
        let mut scopes: Vec<usize> = Vec::new();
        for item in &parts[p] {
            match item {
                Item::Get(l) => {
                    if !written.has(*l as usize) {
                        read.set(*l as usize);
                    }
                }
                Item::Set(l) | Item::Tee(l) => {
                    if !written.has(*l as usize) {
                        written.set(*l as usize);
                        log.push(*l);
                    }
                }
                Item::Open => scopes.push(log.len()),
                Item::Else | Item::Close => {
                    let from = if matches!(item, Item::Close) {
                        scopes.pop()
                    } else {
                        scopes.last().copied()
                    };
                    for l in log.drain(from.unwrap_or(0)..) {
                        written.unset(l as usize);
                    }
                }
                Item::Goto(t) | Item::GotoIf(t) => exits.push((*t, written.clone())),
                Item::Table(ts) => {
                    for t in ts {
                        if let Target::Part(t) = t
                            && !exits.iter().any(|(e, w)| e == t && w.0 == written.0)
                        {
                            exits.push((*t, written.clone()));
                        }
                    }
                }
                // The part reads every local it needs from the frame.
                Item::Resume { .. } => break,
                Item::Bytes(..) | Item::I32Const(_) | Item::Check { .. } => {}
            }
        }
        flows.insert(p, Flow { read, exits });
    }
    let mut live: Vec<Bits> = vec![Bits::new(0); parts.len()];
    for &p in order {
        live[p] = flows[&p].read.clone();
    }
    loop {
        let mut changed = false;
        for &p in order.iter().rev() {
            let mut now = std::mem::replace(&mut live[p], Bits::new(0));
            for (t, written) in &flows[&p].exits {
                // A part that jumps to itself adds nothing new.
                if *t == p {
                    continue;
                }
                for (k, w) in now.0.iter_mut().enumerate() {
                    let add = live[*t].0[k] & !written.0[k];
                    if add & !*w != 0 {
                        *w |= add;
                        changed = true;
                    }
                }
            }
            live[p] = now;
        }
        if !changed {
            return live;
        }
    }
}

// ---- output -----------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Globals {
    state: u32,
    depth: u32,
    /// The frames that are left, the innermost first.
    chain: u32,
    /// The frames written since the last return to an exported function.
    new_head: u32,
    new_tail: u32,
    /// The frame that the function called next reads.
    cur: u32,
    /// The result of the last function that ended, for each type.
    results: [(u8, u32); 5],
}

impl Globals {
    fn result(&self, ty: u8) -> u32 {
        self.results
            .iter()
            .find(|(t, _)| *t == ty)
            .map_or(0, |(_, g)| *g)
    }
}

fn op(b: &mut Vec<u8>, op: u8, n: u32) {
    b.push(op);
    write_u32_leb(b, n);
}

fn i32c(b: &mut Vec<u8>, v: i32) {
    b.push(0x41);
    write_i32_leb(b, v);
}

fn add_global(b: &mut Vec<u8>, g: u32, by: i32) {
    op(b, 0x23, g);
    i32c(b, by);
    b.push(0x6A);
    op(b, 0x24, g);
}

fn set_global(b: &mut Vec<u8>, g: u32, v: i32) {
    i32c(b, v);
    op(b, 0x24, g);
}

fn zero(b: &mut Vec<u8>, ty: u8) {
    match ty {
        I32 => b.extend([0x41, 0]),
        I64 => b.extend([0x42, 0]),
        F32 => b.extend([0x43, 0, 0, 0, 0]),
        F64 => b.extend([0x44, 0, 0, 0, 0, 0, 0, 0, 0]),
        _ => {
            b.extend([0xFD, 12]);
            b.extend([0; 16]);
        }
    }
}

const fn size_of(ty: u8) -> u32 {
    match ty {
        I32 | F32 => 4,
        V128 => 16,
        _ => 8,
    }
}

fn memory(b: &mut Vec<u8>, ty: u8, store: bool, offset: u32) {
    let (load, save, align): (&[u8], &[u8], u32) = match ty {
        I32 => (&[0x28], &[0x36], 2),
        F32 => (&[0x2A], &[0x38], 2),
        I64 => (&[0x29], &[0x37], 3),
        F64 => (&[0x2B], &[0x39], 3),
        _ => (&[0xFD, 0], &[0xFD, 11], 3),
    };
    b.extend_from_slice(if store { save } else { load });
    write_u32_leb(b, align);
    write_u32_leb(b, offset);
}

/// The places of locals in a frame: the wide ones first, so that no space is lost.
fn layout(saved: &[u32], locals: &[u8]) -> (Vec<(u32, u8, u32)>, u32) {
    let mut at = FRAME_LOCALS;
    let mut out = Vec::with_capacity(saved.len());
    for size in [16, 8, 4] {
        for &l in saved {
            let ty = locals[l as usize];
            if size_of(ty) == size {
                out.push((l, ty, at));
                at += size;
            }
        }
    }
    (out, at)
}

struct FrameFns {
    new_frame: u32,
    drop: u32,
}

/// Writes a frame with the locals of `saved` and leaves the function.
#[allow(clippy::too_many_arguments)]
fn emit_suspend(
    b: &mut Vec<u8>,
    saved: &[u32],
    locals: &[u8],
    entry: u32,
    pc: u32,
    frame_local: u32,
    fns: &FrameFns,
    result: Option<u8>,
) {
    let (places, size) = layout(saved, locals);
    i32c(b, size as i32);
    i32c(b, entry as i32);
    i32c(b, pc as i32);
    op(b, 0x10, fns.new_frame);
    if places.is_empty() {
        b.push(0x1A);
    } else {
        op(b, 0x21, frame_local);
    }
    for (l, ty, at) in places {
        op(b, 0x20, frame_local);
        op(b, 0x20, l);
        memory(b, ty, true, at);
    }
    if let Some(ty) = result {
        zero(b, ty);
    }
    b.push(0x0F);
}

/// Rewrites one function that may suspend. `entry` is the index in the table of its function
/// that resumes it.
fn rewrite(
    module: &Module,
    f: &Func,
    suspends: &[bool],
    env: &SuspendEnv,
    globals: Globals,
    entry: u32,
    fns: &FrameFns,
) -> R<Vec<u8>> {
    let sig = module.sig(f.ty).clone();
    let params = sig.params.len();
    let result = sig.results.first().copied();
    let mut locals = sig.params.clone();
    locals.extend_from_slice(&f.locals);
    let mut s = Splitter {
        code: &f.code,
        ins: decode(&f.code)?,
        module,
        suspends,
        globals,
        parts: Vec::new(),
        order: Vec::new(),
        cur: 0,
        buf: Vec::new(),
        stack: Vec::new(),
        labels: Vec::new(),
        locals,
        slots: BTreeMap::new(),
        dispatch: BTreeMap::new(),
        result,
    };
    s.run()?;
    s.skip_dispatch();
    let Splitter {
        mut parts,
        mut order,
        buf,
        mut locals,
        ..
    } = s;
    let first = order[0];
    // The part that continues a function that was suspended at its start.
    let restart = parts.len();
    parts.push(vec![
        Item::Resume {
            next: first,
            result: None,
        },
        Item::Goto(first),
    ]);
    order.insert(0, restart);

    // Only the parts that run.
    let mut seen = vec![false; parts.len()];
    let mut todo = vec![restart];
    while let Some(p) = todo.pop() {
        if std::mem::replace(&mut seen[p], true) {
            continue;
        }
        for item in &parts[p] {
            match item {
                Item::Goto(t) | Item::GotoIf(t) | Item::Check { resume: t } => todo.push(*t),
                Item::Table(ts) => todo.extend(ts.iter().filter_map(|t| match t {
                    Target::Part(t) => Some(*t),
                    Target::Inner(_) => None,
                })),
                _ => {}
            }
        }
    }
    order.retain(|&p| seen[p]);
    let mut place = vec![usize::MAX; parts.len()];
    for (k, &p) in order.iter().enumerate() {
        place[p] = k;
    }
    let live = live_locals(&parts, &order, locals.len());

    // The numbers of the parts that `br_table` can reach: the start, the parts that resume, and
    // the targets of jumps back.
    let mut numbers: Vec<Option<u32>> = vec![None; parts.len()];
    let mut numbered: Vec<usize> = Vec::new();
    let mut number = |p: usize, numbers: &mut Vec<Option<u32>>| {
        if numbers[p].is_none() {
            numbers[p] = Some(numbered.len() as u32);
            numbered.push(p);
        }
    };
    number(first, &mut numbers);
    number(restart, &mut numbers);
    for (k, &p) in order.iter().enumerate() {
        for item in &parts[p] {
            match item {
                Item::Check { resume } => number(*resume, &mut numbers),
                Item::Goto(t) | Item::GotoIf(t) if place[*t] <= k => number(*t, &mut numbers),
                Item::Table(ts) => {
                    for t in ts {
                        if let Target::Part(t) = t
                            && place[*t] <= k
                        {
                            number(*t, &mut numbers);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let saved_at = |p: usize| -> Vec<u32> {
        let Some(Item::Resume { next, result }) = parts[p].first() else {
            return Vec::new();
        };
        let slot = result.map(|(l, _)| l);
        let n = if p == restart { params } else { locals.len() };
        (0..n)
            .filter(|&l| live[*next].has(l) && Some(l as u32) != slot)
            .map(|l| l as u32)
            .collect()
    };
    let pc_local = locals.len() as u32;
    let frame_local = pc_local + 1;
    let index_local = pc_local + 2;

    let mut b = Vec::new();
    // The state is not zero only when the function is resumed.
    op(&mut b, 0x23, globals.state);
    b.extend([0x04, EMPTY]);
    op(&mut b, 0x23, globals.cur);
    memory(&mut b, I32, false, FRAME_PC);
    op(&mut b, 0x21, pc_local);
    set_global(&mut b, globals.state, 0);
    b.push(0x05);
    op(&mut b, 0x23, globals.depth);
    i32c(&mut b, env.settings.limit as i32);
    b.push(0x4E); // i32.ge_s
    b.extend([0x04, EMPTY]);
    set_global(&mut b, globals.state, SUSPENDING);
    emit_suspend(
        &mut b,
        &saved_at(restart),
        &locals,
        entry,
        numbers[restart].unwrap_or(0),
        frame_local,
        fns,
        result,
    );
    b.extend([0x0B, 0x0B]);

    let n = order.len();
    b.extend([0x03, EMPTY]);
    for _ in 0..n {
        b.extend([0x02, EMPTY]);
    }
    op(&mut b, 0x20, pc_local);
    b.push(0x0E);
    write_u32_leb(&mut b, numbered.len() as u32 - 1);
    for &p in &numbered[1..] {
        // Entry 0 is the first part, which is also the default.
        if p == numbered[1] {
            write_u32_leb(&mut b, place[first] as u32);
        }
        write_u32_leb(&mut b, place[p] as u32);
    }
    for (k, &p) in order.iter().enumerate() {
        b.push(0x0B);
        let mut depth = 0u32;
        // Jumps to a part from the current place, `extra` constructs further in.
        let jump = |b: &mut Vec<u8>, t: usize, depth: u32| {
            if place[t] > k {
                op(b, 0x0C, (place[t] - k - 1) as u32 + depth);
            } else {
                i32c(b, numbers[t].unwrap_or(0) as i32);
                op(b, 0x21, pc_local);
                op(b, 0x0C, (n - 1 - k) as u32 + depth);
            }
        };
        let items = &parts[p];
        for (at, item) in items.iter().enumerate() {
            match item {
                Item::Bytes(from, to) => b.extend_from_slice(&buf[*from..*to]),
                Item::I32Const(v) => i32c(&mut b, *v),
                Item::Get(l) => op(&mut b, 0x20, *l),
                Item::Set(l) => op(&mut b, 0x21, *l),
                Item::Tee(l) => op(&mut b, 0x22, *l),
                Item::Open => depth += 1,
                Item::Else => {}
                Item::Close => depth -= 1,
                Item::Goto(t) => {
                    if !(depth == 0 && at + 1 == items.len() && place[*t] == k + 1) {
                        jump(&mut b, *t, depth);
                    }
                }
                Item::GotoIf(t) => {
                    if place[*t] > k {
                        op(&mut b, 0x0D, (place[*t] - k - 1) as u32 + depth);
                    } else {
                        b.extend([0x04, EMPTY]);
                        jump(&mut b, *t, depth + 1);
                        b.push(0x0B);
                    }
                }
                Item::Table(ts) => {
                    // A jump back needs code of its own for each target.
                    let mut back: Vec<usize> = ts
                        .iter()
                        .filter_map(|t| match t {
                            Target::Part(t) if place[*t] <= k => Some(*t),
                            _ => None,
                        })
                        .collect();
                    back.sort_unstable();
                    back.dedup();
                    let m = back.len() as u32;
                    if m > 0 {
                        op(&mut b, 0x21, index_local);
                        for _ in 0..m {
                            b.extend([0x02, EMPTY]);
                        }
                        op(&mut b, 0x20, index_local);
                    }
                    b.push(0x0E);
                    write_u32_leb(&mut b, ts.len() as u32 - 1);
                    for t in ts {
                        let d = match t {
                            Target::Inner(d) => d + m,
                            Target::Part(t) => match back.binary_search(t) {
                                Ok(i) => i as u32,
                                Err(_) => (place[*t] - k - 1) as u32 + depth + m,
                            },
                        };
                        write_u32_leb(&mut b, d);
                    }
                    for (i, &t) in back.iter().enumerate() {
                        b.push(0x0B);
                        jump(&mut b, t, depth + m - 1 - i as u32);
                    }
                }
                Item::Check { resume } => {
                    op(&mut b, 0x23, globals.state);
                    b.extend([0x04, EMPTY]);
                    emit_suspend(
                        &mut b,
                        &saved_at(*resume),
                        &locals,
                        entry,
                        numbers[*resume].unwrap_or(0),
                        frame_local,
                        fns,
                        result,
                    );
                    b.push(0x0B);
                }
                Item::Resume { result, .. } => {
                    op(&mut b, 0x23, globals.cur);
                    op(&mut b, 0x21, frame_local);
                    for (l, ty, at) in layout(&saved_at(p), &locals).0 {
                        op(&mut b, 0x20, frame_local);
                        memory(&mut b, ty, false, at);
                        op(&mut b, 0x21, l);
                    }
                    op(&mut b, 0x20, frame_local);
                    b.push(0xAD); // i64.extend_i32_u
                    op(&mut b, 0x10, fns.drop);
                    if let Some((l, ty)) = result {
                        op(&mut b, 0x23, globals.result(*ty));
                        op(&mut b, 0x21, *l);
                    }
                }
            }
        }
    }
    b.push(0x0B); // end of the loop
    b.extend([0x00, 0x0B]);
    locals.extend([I32; 3]);
    Ok(with_locals(&locals[params..], &b))
}

/// A body: the declarations of the locals, then the code.
fn with_locals(locals: &[u8], code: &[u8]) -> Vec<u8> {
    let mut runs: Vec<(u32, u8)> = Vec::new();
    for &ty in locals {
        match runs.last_mut() {
            Some((n, t)) if *t == ty => *n += 1,
            _ => runs.push((1, ty)),
        }
    }
    let mut out = Vec::with_capacity(code.len() + 8);
    write_u32_leb(&mut out, runs.len() as u32);
    for (n, ty) in runs {
        write_u32_leb(&mut out, n);
        out.push(ty);
    }
    out.extend_from_slice(code);
    out
}

/// `new_frame(size, entry, pc) -> i32`: a frame at the outer end of the new ones.
fn build_new_frame(env: &SuspendEnv, g: Globals, stats: Option<(u32, u32)>) -> Vec<u8> {
    let mut b = Vec::new();
    // Local 3 is the frame, local 4 the fuel.
    if let Some(fuel) = env.fuel_global {
        op(&mut b, 0x23, fuel);
        op(&mut b, 0x21, 4);
        b.push(0x42);
        b.extend([0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00]);
        op(&mut b, 0x24, fuel);
    }
    op(&mut b, 0x20, 0);
    op(&mut b, 0x10, env.alloc);
    op(&mut b, 0x21, 3);
    if let Some(fuel) = env.fuel_global {
        op(&mut b, 0x20, 4);
        op(&mut b, 0x24, fuel);
    }
    let store = |b: &mut Vec<u8>, at: u32, value: &dyn Fn(&mut Vec<u8>)| {
        op(b, 0x20, 3);
        value(b);
        memory(b, I32, true, at);
    };
    store(&mut b, 0, &|b| i32c(b, 1));
    store(&mut b, 4, &|b| i32c(b, TAG_BYTEARRAY));
    store(&mut b, FRAME_NEXT, &|b| i32c(b, 0));
    store(&mut b, FRAME_NO_REFS, &|b| i32c(b, 0));
    store(&mut b, FRAME_FUNC, &|b| op(b, 0x20, 1));
    store(&mut b, FRAME_PC, &|b| op(b, 0x20, 2));
    op(&mut b, 0x23, g.new_tail);
    b.extend([0x04, EMPTY]);
    op(&mut b, 0x23, g.new_tail);
    op(&mut b, 0x20, 3);
    memory(&mut b, I32, true, FRAME_NEXT);
    b.push(0x05);
    op(&mut b, 0x20, 3);
    op(&mut b, 0x24, g.new_head);
    b.push(0x0B);
    op(&mut b, 0x20, 3);
    op(&mut b, 0x24, g.new_tail);
    if let Some((frames, bytes)) = stats {
        add_global(&mut b, frames, 1);
        op(&mut b, 0x23, bytes);
        op(&mut b, 0x20, 0);
        b.push(0x6A);
        op(&mut b, 0x24, bytes);
    }
    op(&mut b, 0x20, 3);
    b.push(0x0B);
    with_locals(&[I32, I64], &b)
}

/// `drive(depth)`: runs the frames of one call of an exported function until none is left.
fn build_drive(g: Globals, ty_void: u32) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend([0x03, EMPTY]);
    // Puts the new frames in front of the others.
    op(&mut b, 0x23, g.state);
    b.extend([0x04, EMPTY]);
    op(&mut b, 0x23, g.new_tail);
    op(&mut b, 0x23, g.chain);
    memory(&mut b, I32, true, FRAME_NEXT);
    op(&mut b, 0x23, g.new_head);
    op(&mut b, 0x24, g.chain);
    set_global(&mut b, g.new_head, 0);
    set_global(&mut b, g.new_tail, 0);
    set_global(&mut b, g.state, 0);
    b.push(0x0B);
    op(&mut b, 0x23, g.chain);
    b.extend([0x04, EMPTY]);
    op(&mut b, 0x23, g.chain);
    op(&mut b, 0x24, g.cur);
    op(&mut b, 0x23, g.cur);
    memory(&mut b, I32, false, FRAME_NEXT);
    op(&mut b, 0x24, g.chain);
    op(&mut b, 0x20, 0);
    op(&mut b, 0x24, g.depth);
    set_global(&mut b, g.state, RESUMING);
    op(&mut b, 0x23, g.cur);
    memory(&mut b, I32, false, FRAME_FUNC);
    op(&mut b, 0x11, ty_void);
    b.push(0);
    op(&mut b, 0x0C, 1);
    b.extend([0x0B, 0x0B, 0x0B]);
    with_locals(&[], &b)
}

/// `() -> ()`: calls `func`, which reads its frame, and keeps the result.
fn build_resume(func: u32, sig: &Sig, g: Globals) -> Vec<u8> {
    let mut b = Vec::new();
    for &ty in &sig.params {
        zero(&mut b, ty);
    }
    op(&mut b, 0x10, func);
    if let Some(&ty) = sig.results.first() {
        op(&mut b, 0x24, g.result(ty));
    }
    b.push(0x0B);
    with_locals(&[], &b)
}

/// The exported form of `func`: runs the frames that its evaluation leaves.
fn build_export(func: u32, sig: &Sig, g: Globals, drive: u32) -> Vec<u8> {
    let n = sig.params.len() as u32;
    let (depth, chain) = (n, n + 1);
    let mut b = Vec::new();
    op(&mut b, 0x23, g.depth);
    op(&mut b, 0x21, depth);
    op(&mut b, 0x23, g.chain);
    op(&mut b, 0x21, chain);
    set_global(&mut b, g.chain, 0);
    for p in 0..n {
        op(&mut b, 0x20, p);
    }
    op(&mut b, 0x10, func);
    let mut locals = vec![I32, I32];
    if let Some(&ty) = sig.results.first() {
        locals.push(ty);
        op(&mut b, 0x21, n + 2);
    }
    op(&mut b, 0x23, g.state);
    b.extend([0x04, EMPTY]);
    op(&mut b, 0x20, depth);
    op(&mut b, 0x10, drive);
    if let Some(&ty) = sig.results.first() {
        op(&mut b, 0x23, g.result(ty));
        op(&mut b, 0x21, n + 2);
    }
    b.push(0x0B);
    op(&mut b, 0x20, chain);
    op(&mut b, 0x24, g.chain);
    op(&mut b, 0x20, depth);
    op(&mut b, 0x24, g.depth);
    if !sig.results.is_empty() {
        op(&mut b, 0x20, n + 2);
    }
    b.push(0x0B);
    with_locals(&locals, &b)
}

/// `__mimoid_reset_heap`: forgets the frames, then resets the heap.
fn build_reset(func: u32, g: Globals) -> Vec<u8> {
    let mut b = Vec::new();
    for x in [g.state, g.depth, g.chain, g.new_head, g.new_tail, g.cur] {
        set_global(&mut b, x, 0);
    }
    op(&mut b, 0x10, func);
    b.push(0x0B);
    with_locals(&[], &b)
}

// ---- which functions --------------------------------------------------------------------

/// The functions that may take part in deep evaluation: those that call through the table,
/// those on a cycle of calls, and their callers.
fn suspending(module: &Module) -> R<Vec<bool>> {
    let imports = module.imported.len();
    let n = imports + module.funcs.len();
    let mut callers: Vec<Vec<u32>> = vec![Vec::new(); n];
    let mut callees: Vec<Vec<u32>> = vec![Vec::new(); n];
    let mut out = vec![false; n];
    for (k, f) in module.funcs.iter().enumerate() {
        let me = imports + k;
        for i in decode(&f.code)? {
            match i.op {
                0x10 | 0x12 => {
                    callees[me].push(i.imm);
                    callers[i.imm as usize].push(me as u32);
                }
                0x11 | 0x13 => out[me] = true,
                _ => {}
            }
        }
    }
    // Tarjan's algorithm without recursion.
    let mut index = vec![u32::MAX; n];
    let mut low = vec![0u32; n];
    let mut on = vec![false; n];
    let (mut stack, mut next) = (Vec::new(), 0u32);
    for root in imports..n {
        if index[root] != u32::MAX {
            continue;
        }
        let mut work = vec![(root, 0usize)];
        while let Some(&mut (v, ref mut at)) = work.last_mut() {
            if *at == 0 {
                index[v] = next;
                low[v] = next;
                next += 1;
                stack.push(v);
                on[v] = true;
            }
            if let Some(&w) = callees[v].get(*at) {
                *at += 1;
                let w = w as usize;
                if index[w] == u32::MAX {
                    work.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
                if w == v {
                    out[v] = true;
                }
                // The first visit is over even when the callee was known.
                continue;
            }
            work.pop();
            if let Some(&(p, _)) = work.last() {
                low[p] = low[p].min(low[v]);
            }
            if low[v] == index[v] {
                let from = stack.iter().rposition(|&w| w == v).unwrap_or(0);
                let group = stack.split_off(from);
                for &w in &group {
                    on[w] = false;
                    if group.len() > 1 {
                        out[w] = true;
                    }
                }
            }
        }
    }
    let mut todo: Vec<u32> = (0..n as u32).filter(|&v| out[v as usize]).collect();
    while let Some(v) = todo.pop() {
        for &c in &callers[v as usize] {
            if !std::mem::replace(&mut out[c as usize], true) {
                todo.push(c);
            }
        }
    }
    for x in &mut out[..imports] {
        *x = false;
    }
    Ok(out)
}

// ---- the pass ---------------------------------------------------------------------------

/// The module with deep evaluation on the heap.
pub(super) fn suspend_on_heap(bytes: &[u8], env: &SuspendEnv) -> Result<Vec<u8>, String> {
    let mut m = Module::parse(bytes)?;
    let suspends = suspending(&m)?;
    let imports = m.imported.len() as u32;
    let old_funcs = imports + m.funcs.len() as u32;
    let chosen: Vec<u32> = (0..old_funcs).filter(|&f| suspends[f as usize]).collect();
    if [env.alloc, env.drop]
        .iter()
        .chain(&env.collection)
        .any(|&f| suspends[f as usize])
    {
        return Err(
            "the allocator or the cycle collection would need frames of its own".to_owned(),
        );
    }
    if chosen.is_empty() {
        return Ok(bytes.to_vec());
    }
    let ty_void = m.intern(&[], &[]);
    let ty_new_frame = m.intern(&[I32, I32, I32], &[I32]);
    let ty_drive = m.intern(&[I32], &[]);
    let ty_count = m.intern(&[], &[I32]);

    let g0 = m.global_types.len() as u32;
    let globals = Globals {
        state: g0,
        depth: g0 + 1,
        chain: g0 + 2,
        new_head: g0 + 3,
        new_tail: g0 + 4,
        cur: g0 + 5,
        results: [
            (I32, g0 + 6),
            (I64, g0 + 7),
            (F32, g0 + 8),
            (F64, g0 + 9),
            (V128, g0 + 10),
        ],
    };
    let mut new_globals = vec![I32, I32, I32, I32, I32, I32, I32, I64, F32, F64, V128];
    let stats = env.settings.count_frames.then(|| {
        new_globals.extend([I32, I32]);
        (g0 + 11, g0 + 12)
    });

    // The table: the functions of today, then one entry for each function that may suspend.
    let table_len = match m.sections.iter().find(|(id, _)| *id == 4) {
        None => 0,
        Some((_, s)) => {
            let mut r = Reader::new(s);
            if r.u32()? != 1 {
                return Err("several Wasm tables".to_owned());
            }
            r.take(2)?;
            r.u32()?
        }
    };

    let new_frame = old_funcs;
    let drive = old_funcs + 1;
    let resume_base = old_funcs + 2;
    let mut new_types = vec![ty_new_frame, ty_drive];
    let mut new_bodies = vec![
        build_new_frame(env, globals, stats),
        build_drive(globals, ty_void),
    ];
    for &f in &chosen {
        new_types.push(ty_void);
        new_bodies.push(build_resume(f, m.sig(m.type_of(f)), globals));
    }
    let fns = FrameFns {
        new_frame,
        drop: env.drop,
    };
    let mut bodies: Vec<Vec<u8>> = Vec::with_capacity(m.funcs.len());
    for (k, f) in m.funcs.iter().enumerate() {
        let me = imports + k as u32;
        bodies.push(match chosen.binary_search(&me) {
            Err(_) => with_locals(&f.locals, &f.code),
            Ok(at) => rewrite(&m, f, &suspends, env, globals, table_len + at as u32, &fns)
                .map_err(|e| format!("function {me}: {e}"))?,
        });
    }

    // Exports: the host must see functions that run all frames.
    let mut sec_export = Vec::new();
    let mut start = None;
    for (id, s) in &m.sections {
        let mut r = Reader::new(s);
        match id {
            7 => {
                let n = r.u32()?;
                write_u32_leb(&mut sec_export, n + if stats.is_some() { 2 } else { 0 });
                for _ in 0..n {
                    let len = r.u32()? as usize;
                    let name = r.take(len)?;
                    let kind = r.u8()?;
                    let mut index = r.u32()?;
                    let body = if kind != 0 {
                        None
                    } else if suspends[index as usize] {
                        let sig = m.sig(m.type_of(index));
                        Some(build_export(index, sig, globals, drive))
                    } else if name == b"__mimoid_reset_heap" {
                        Some(build_reset(index, globals))
                    } else {
                        None
                    };
                    if let Some(body) = body {
                        new_types.push(m.type_of(index));
                        new_bodies.push(body);
                        index = old_funcs + new_bodies.len() as u32 - 1;
                    }
                    write_u32_leb(&mut sec_export, len as u32);
                    sec_export.extend_from_slice(name);
                    sec_export.push(kind);
                    write_u32_leb(&mut sec_export, index);
                }
            }
            8 => {
                let index = r.u32()?;
                if suspends[index as usize] {
                    new_types.push(ty_void);
                    new_bodies.push(build_export(index, m.sig(m.type_of(index)), globals, drive));
                    start = Some(old_funcs + new_bodies.len() as u32 - 1);
                } else {
                    start = Some(index);
                }
            }
            _ => {}
        }
    }
    if let Some((frames, sizes)) = stats {
        for (name, g) in [
            ("__mimoid_suspended_frames", frames),
            ("__mimoid_suspended_bytes", sizes),
        ] {
            let mut b = Vec::new();
            op(&mut b, 0x23, g);
            b.push(0x0B);
            new_types.push(ty_count);
            new_bodies.push(with_locals(&[], &b));
            super::write_str(&mut sec_export, name);
            sec_export.push(0);
            write_u32_leb(&mut sec_export, old_funcs + new_bodies.len() as u32 - 1);
        }
    }

    let chosen_len = chosen.len() as u32;
    let mut sections: Vec<(u8, Vec<u8>)> = Vec::new();
    let mut have = [false; 13];
    for (id, _) in &m.sections {
        have[usize::from(*id)] = true;
    }
    // The order that the format wants, for the sections that may be missing.
    let mut pending: Vec<u8> = [4u8, 6, 9]
        .into_iter()
        .filter(|&id| !have[usize::from(id)])
        .collect();
    let build = |id: u8, old: &[u8]| -> R<Vec<u8>> {
        let mut out = Vec::new();
        let mut r = Reader::new(old);
        let count = if old.is_empty() { 0 } else { r.u32()? };
        match id {
            1 => {
                write_u32_leb(&mut out, m.types.len() as u32);
                for t in &m.types {
                    out.push(0x60);
                    for part in [&t.params, &t.results] {
                        write_u32_leb(&mut out, part.len() as u32);
                        out.extend_from_slice(part);
                    }
                }
            }
            3 => {
                write_u32_leb(&mut out, count + new_types.len() as u32);
                out.extend_from_slice(&old[r.pos..]);
                for &t in &new_types {
                    write_u32_leb(&mut out, t);
                }
            }
            4 => {
                out.extend([1, 0x70, 0]);
                write_u32_leb(&mut out, table_len + chosen_len);
            }
            6 => {
                write_u32_leb(&mut out, count + new_globals.len() as u32);
                out.extend_from_slice(&old[r.pos..]);
                for &ty in &new_globals {
                    out.extend([ty, 1]);
                    zero(&mut out, ty);
                    out.push(0x0B);
                }
            }
            9 => {
                write_u32_leb(&mut out, count + 1);
                out.extend_from_slice(&old[r.pos..]);
                out.push(0);
                i32c(&mut out, table_len as i32);
                out.push(0x0B);
                write_u32_leb(&mut out, chosen_len);
                for k in 0..chosen_len {
                    write_u32_leb(&mut out, resume_base + k);
                }
            }
            10 => {
                write_u32_leb(&mut out, (bodies.len() + new_bodies.len()) as u32);
                for f in bodies.iter().chain(&new_bodies) {
                    write_u32_leb(&mut out, f.len() as u32);
                    out.extend_from_slice(f);
                }
            }
            _ => out.extend_from_slice(old),
        }
        Ok(out)
    };
    for (id, s) in &m.sections {
        while let Some(&p) = pending.first() {
            if *id == 0 || p > *id {
                break;
            }
            sections.push((p, build(p, &[])?));
            pending.remove(0);
        }
        sections.push((
            *id,
            match id {
                7 => std::mem::take(&mut sec_export),
                8 => {
                    let mut b = Vec::new();
                    write_u32_leb(&mut b, start.unwrap_or(0));
                    b
                }
                _ => build(*id, s)?,
            },
        ));
    }
    let mut out = bytes[..8].to_vec();
    for (id, s) in sections {
        super::emit_section(&mut out, id, &s);
    }
    Ok(out)
}
