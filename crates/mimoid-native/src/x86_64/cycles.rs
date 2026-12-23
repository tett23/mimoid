//! x86_64 code of the cycle collection (ADR 0209), from the routines of
//! [`mimoid_ir::cycle_rt`].

use super::*;
use mimoid_ir::cycle_rt::{CycleWord, Opnd, RtBin, RtCmp, RtFunc, RtOp, Var};

const SAVED: [u8; 5] = [RBX, R12, R13, R14, R15];

struct Lower<'a> {
    asm: &'a mut X64Asm,
    is_win: bool,
    /// Offset of the collection's state in the data section.
    state: usize,
    /// Register of each variable that has one, and the stack slot of the others.
    regs: Vec<Option<u8>>,
    /// `(start, end)` labels of the open loops.
    loops: Vec<(usize, usize)>,
    exit: usize,
}

/// Emits `f` as a function with the calling convention of the runtime helpers.
pub(super) fn emit_routine(asm: &mut X64Asm, f: &RtFunc, state: usize, is_win: bool) {
    let mut regs = vec![None; f.num_vars];
    for (v, r) in f.vars_by_use().into_iter().zip(SAVED) {
        regs[v] = Some(r);
    }
    let exit = asm.new_label();
    asm.rt_enter(is_win);
    asm.rt_prologue((((SAVED.len() + f.num_vars) * 8 + 15) & !15) as u32, is_win);
    for (k, r) in SAVED.into_iter().enumerate() {
        asm.store_m64(RBP, -8 * (k as i32 + 1), r);
    }
    let mut lower = Lower {
        asm: &mut *asm,
        is_win,
        state,
        regs,
        loops: Vec::new(),
        exit,
    };
    lower.put(0, RDI);
    lower.ops(&f.body);
    asm.bind(exit);
    for (k, r) in SAVED.into_iter().enumerate() {
        asm.load_m64(r, RBP, -8 * (k as i32 + 1));
    }
    asm.epilogue();
    asm.rt_ret(is_win);
}

impl Lower<'_> {
    fn slot(v: Var) -> i32 {
        -8 * ((SAVED.len() + v) as i32 + 1)
    }

    /// The register that holds `v`, after loading it into `scratch` when it has none.
    fn get(&mut self, v: Var, scratch: u8) -> u8 {
        self.regs[v].unwrap_or_else(|| {
            self.asm.load_m64(scratch, RBP, Self::slot(v));
            scratch
        })
    }

    /// The register to compute `v` in.
    fn dst(&self, v: Var) -> u8 {
        self.regs[v].unwrap_or(RAX)
    }

    /// Stores `v` from `reg`.
    fn put(&mut self, v: Var, reg: u8) {
        match self.regs[v] {
            Some(r) if r == reg => {}
            Some(r) => self.asm.mov_rr(r, reg),
            None => self.asm.store_m64(RBP, Self::slot(v), reg),
        }
    }

    fn opnd(&mut self, o: Opnd, scratch: u8) -> u8 {
        match o {
            Opnd::V(v) => self.get(v, scratch),
            Opnd::I(i) => {
                self.asm.mov_ri64(scratch, i);
                scratch
            }
        }
    }

    fn state_addr(&mut self, w: CycleWord) {
        let off = self.state + w as usize * 8;
        self.asm.lea_rip(R8, RelocTarget::Data(off));
    }

    fn ops(&mut self, ops: &[RtOp]) {
        for op in ops {
            self.op(op);
        }
    }

    fn op(&mut self, op: &RtOp) {
        match op {
            RtOp::Set(d, s) => {
                let rd = self.dst(*d);
                let rs = self.opnd(*s, rd);
                self.put(*d, rs);
            }
            RtOp::Bin(op, d, a, b) => self.bin(*op, *d, *a, *b),
            RtOp::BitLen32(d, s) => {
                let rs = self.get(*s, RCX);
                // `bsr` leaves its result undefined for 0: shift a one below the value.
                self.asm.mov_rr(RCX, rs);
                self.asm.shl_ri(RCX, 1);
                self.asm.mov_ri64(RAX, 1);
                self.asm.or_rr(RCX, RAX);
                self.asm.bsr_rr(RAX, RCX);
                self.put(*d, RAX);
            }
            RtOp::Load64(d, b, off) => {
                let rb = self.get(*b, RCX);
                let rd = self.dst(*d);
                self.asm.load_m64(rd, rb, *off);
                self.put(*d, rd);
            }
            RtOp::Load32(d, b, off) => {
                let rb = self.get(*b, RCX);
                let rd = self.dst(*d);
                self.asm.load_m32z_to_64(rd, rb, *off);
                self.put(*d, rd);
            }
            RtOp::Store64(b, off, s) => {
                let rb = self.get(*b, RCX);
                let rs = self.get(*s, RAX);
                self.asm.store_m64(rb, *off, rs);
            }
            RtOp::Store32(b, off, s) => {
                let rb = self.get(*b, RCX);
                let rs = self.get(*s, RAX);
                self.asm.store_m32(rb, *off, rs);
            }
            RtOp::LoadState(d, w) => {
                self.state_addr(*w);
                let rd = self.dst(*d);
                self.asm.load_m64(rd, R8, 0);
                self.put(*d, rd);
            }
            RtOp::StoreState(w, s) => {
                self.state_addr(*w);
                let rs = self.get(*s, RAX);
                self.asm.store_m64(R8, 0, rs);
            }
            RtOp::HeapUsed(d) => {
                self.asm.lea_rip(R8, RelocTarget::Data(0));
                let rd = self.dst(*d);
                self.asm.load_m64(rd, R8, DATA_OFF_HEAP_USED as i32);
                self.put(*d, rd);
            }
            RtOp::If(c, a, b, yes, no) => {
                let ra = self.get(*a, RAX);
                match b {
                    Opnd::I(i) if i32::try_from(*i).is_ok() => self.asm.cmp_ri32(ra, *i as i32),
                    _ => {
                        let rb = self.opnd(*b, RCX);
                        self.asm.cmp_rr(ra, rb);
                    }
                }
                let (hit, miss) = match c {
                    RtCmp::Eq => (Cc::E, Cc::Ne),
                    RtCmp::Ne => (Cc::Ne, Cc::E),
                    RtCmp::Lt => (Cc::B, Cc::Ae),
                    RtCmp::Ge => (Cc::Ae, Cc::B),
                };
                // A lone jump becomes one conditional branch.
                if let ([jump], []) = (yes.as_slice(), no.as_slice())
                    && let Some(label) = self.jump_target(jump)
                {
                    self.asm.jcc_label(hit, label);
                    return;
                }
                let other = self.asm.new_label();
                self.asm.jcc_label(miss, other);
                self.ops(yes);
                if no.is_empty() {
                    self.asm.bind(other);
                } else {
                    let end = self.asm.new_label();
                    self.asm.jmp_label(end);
                    self.asm.bind(other);
                    self.ops(no);
                    self.asm.bind(end);
                }
            }
            RtOp::Loop(body) => {
                let (start, end) = (self.asm.new_label(), self.asm.new_label());
                self.asm.bind(start);
                self.loops.push((start, end));
                self.ops(body);
                self.loops.pop();
                self.asm.jmp_label(start);
                self.asm.bind(end);
            }
            RtOp::Break(_) | RtOp::Continue(_) | RtOp::Return => {
                let label = self.jump_target(op).expect("jump");
                self.asm.jmp_label(label);
            }
            RtOp::PagesNew(d, bytes) => {
                if self.is_win {
                    let rs = self.get(*bytes, RDX);
                    if rs != RDX {
                        self.asm.mov_rr(RDX, rs);
                    }
                    self.asm.mov_ri64(RCX, 0);
                    self.asm.mov_ri64(R8, 0x3000); // MEM_COMMIT | MEM_RESERVE
                    self.asm.mov_ri64(R9, 0x04); // PAGE_READWRITE
                    self.asm.call_sym("VirtualAlloc");
                } else {
                    let rs = self.get(*bytes, RSI);
                    if rs != RSI {
                        self.asm.mov_rr(RSI, rs);
                    }
                    self.asm.mov_ri64(RAX, 9); // __NR_mmap
                    self.asm.mov_ri64(RDI, 0);
                    self.asm.mov_ri64(RDX, 3); // PROT_READ | PROT_WRITE
                    self.asm.mov_ri64(R10, 0x22); // MAP_PRIVATE | MAP_ANONYMOUS
                    self.asm.mov_ri64(R8, -1);
                    self.asm.mov_ri64(R9, 0);
                    self.asm.syscall();
                    let ok = self.asm.new_label();
                    self.asm.mov_ri64(RCX, -4095);
                    self.asm.cmp_rr(RAX, RCX);
                    self.asm.jcc_label(Cc::B, ok);
                    self.asm.mov_ri64(RAX, 0);
                    self.asm.bind(ok);
                }
                self.put(*d, RAX);
            }
            RtOp::PagesFree(a, bytes) => {
                if self.is_win {
                    let ra = self.get(*a, RCX);
                    if ra != RCX {
                        self.asm.mov_rr(RCX, ra);
                    }
                    self.asm.mov_ri64(RDX, 0);
                    self.asm.mov_ri64(R8, 0x8000); // MEM_RELEASE
                    self.asm.call_sym("VirtualFree");
                } else {
                    let ra = self.get(*a, RDI);
                    if ra != RDI {
                        self.asm.mov_rr(RDI, ra);
                    }
                    let rb = self.get(*bytes, RSI);
                    if rb != RSI {
                        self.asm.mov_rr(RSI, rb);
                    }
                    self.asm.mov_ri64(RAX, 11); // __NR_munmap
                    self.asm.syscall();
                }
            }
            RtOp::FreeCell(v) => self.call("__mimoid_free_cell", Some(*v)),
            RtOp::Drop(v) => self.call("__mimoid_drop", Some(*v)),
            RtOp::Collect => self.call(CYCLE_COLLECT_SYM, None),
            RtOp::Trap => self.asm.ud2(),
        }
    }

    fn call(&mut self, sym: &str, arg: Option<Var>) {
        if let Some(v) = arg {
            let r = self.get(v, RDI);
            if r != RDI {
                self.asm.mov_rr(RDI, r);
            }
        }
        self.asm.rt_call_sym(sym, self.is_win);
    }

    fn jump_target(&self, op: &RtOp) -> Option<usize> {
        let open = |n: usize| self.loops[self.loops.len() - 1 - n];
        match op {
            RtOp::Break(n) => Some(open(*n).1),
            RtOp::Continue(n) => Some(open(*n).0),
            RtOp::Return => Some(self.exit),
            _ => None,
        }
    }

    fn bin(&mut self, op: RtBin, d: Var, a: Var, b: Opnd) {
        // `d` may also be the right operand, so compute in RAX unless `d` is `a`.
        let in_place = self.regs[d].filter(|_| d == a && b != Opnd::V(d));
        let rd = in_place.unwrap_or(RAX);
        if in_place.is_none() {
            let ra = self.get(a, RAX);
            if ra != RAX {
                self.asm.mov_rr(RAX, ra);
            }
        }
        match (op, b) {
            (RtBin::Add, Opnd::I(i)) if i32::try_from(i).is_ok() => {
                self.asm.add_ri32(rd, i as i32);
            }
            (RtBin::Sub, Opnd::I(i)) if i32::try_from(i).is_ok() => {
                self.asm.sub_ri32(rd, i as i32);
            }
            (RtBin::Shl, Opnd::I(i)) => self.asm.shl_ri(rd, i as u8),
            (RtBin::Shr, Opnd::I(i)) => self.asm.shr_ri(rd, i as u8),
            (RtBin::Shl | RtBin::Shr, Opnd::V(v)) => {
                let rb = self.get(v, RCX);
                if rb != RCX {
                    self.asm.mov_rr(RCX, rb);
                }
                if op == RtBin::Shl {
                    self.asm.shl_cl(rd);
                } else {
                    self.asm.shr_cl(rd);
                }
            }
            _ => {
                let rb = self.opnd(b, RCX);
                match op {
                    RtBin::Add => self.asm.add_rr(rd, rb),
                    RtBin::Sub => self.asm.sub_rr(rd, rb),
                    RtBin::And => self.asm.and_rr(rd, rb),
                    RtBin::Or => self.asm.or_rr(rd, rb),
                    RtBin::Shl | RtBin::Shr => unreachable!("handled above"),
                }
            }
        }
        self.put(d, rd);
    }
}
