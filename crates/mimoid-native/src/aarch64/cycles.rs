//! AArch64 code of the cycle collection (ADR 0209), from the routines of
//! [`mimoid_ir::cycle_rt`].

use super::*;
use mimoid_ir::cycle_rt::{CycleWord, Opnd, RtBin, RtCmp, RtFunc, RtOp, Var};

const FIRST_SAVED: u8 = 19;
const NUM_SAVED: usize = 10;

struct Lower<'a> {
    asm: &'a mut ArmAsm,
    os: NativeOsKind,
    /// Offset of the collection's state in the data section.
    state: usize,
    /// Register of each variable that has one, and the stack slot of the others.
    regs: Vec<Option<u8>>,
    /// `(start, end)` labels of the open loops.
    loops: Vec<(usize, usize)>,
    exit: usize,
}

/// Emits `f` as a function whose argument is in `x0`.
pub(super) fn emit_routine(asm: &mut ArmAsm, f: &RtFunc, state: usize, os: NativeOsKind) {
    let mut regs = vec![None; f.num_vars];
    for (k, v) in f.vars_by_use().into_iter().take(NUM_SAVED).enumerate() {
        regs[v] = Some(FIRST_SAVED + k as u8);
    }
    let exit = asm.new_label();
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm((((NUM_SAVED + f.num_vars) * 8 + 15) & !15) as u32);
    for k in 0..NUM_SAVED {
        asm.str_sp_off(FIRST_SAVED + k as u8, k * 8);
    }
    let mut lower = Lower {
        asm: &mut *asm,
        os,
        state,
        regs,
        loops: Vec::new(),
        exit,
    };
    lower.put(0, 0);
    lower.ops(&f.body);
    asm.bind(exit);
    for k in 0..NUM_SAVED {
        asm.ldr_sp_off(FIRST_SAVED + k as u8, k * 8);
    }
    asm.ldp_fp_lr_post();
    asm.ret();
}

impl Lower<'_> {
    fn slot(v: Var) -> usize {
        (NUM_SAVED + v) * 8
    }

    /// The register that holds `v`, after loading it into `scratch` when it has none.
    fn get(&mut self, v: Var, scratch: u8) -> u8 {
        self.regs[v].unwrap_or_else(|| {
            self.asm.ldr_sp_off(scratch, Self::slot(v));
            scratch
        })
    }

    /// The register to compute `v` in.
    fn dst(&self, v: Var) -> u8 {
        self.regs[v].unwrap_or(T0)
    }

    /// Stores `v` from `reg`.
    fn put(&mut self, v: Var, reg: u8) {
        match self.regs[v] {
            Some(r) if r == reg => {}
            Some(r) => self.asm.mov_reg(r, reg),
            None => self.asm.str_sp_off(reg, Self::slot(v)),
        }
    }

    fn opnd(&mut self, o: Opnd, scratch: u8) -> u8 {
        match o {
            Opnd::V(v) => self.get(v, scratch),
            Opnd::I(i) => {
                self.asm.mov_imm64(scratch, i as u64);
                scratch
            }
        }
    }

    fn state_addr(&mut self, w: CycleWord) {
        let off = self.state + w as usize * 8;
        self.asm.adrp_add(T1, RelocTarget::Data(off));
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
                let rs = self.get(*s, T1);
                let rd = self.dst(*d);
                self.asm.clz_reg(T1, rs);
                self.asm.mov_imm64(T2, 64);
                self.asm.sub_reg(rd, T2, T1);
                self.put(*d, rd);
            }
            RtOp::Load64(d, b, off) => {
                let rb = self.get(*b, T1);
                let rd = self.dst(*d);
                self.asm.ldr_base(rd, rb, *off as usize);
                self.put(*d, rd);
            }
            RtOp::Load32(d, b, off) => {
                let rb = self.get(*b, T1);
                let rd = self.dst(*d);
                self.asm.ldrw_base(rd, rb, *off as usize);
                self.put(*d, rd);
            }
            RtOp::Store64(b, off, s) => {
                let rb = self.get(*b, T1);
                let rs = self.get(*s, T0);
                self.asm.str_base(rs, rb, *off as usize);
            }
            RtOp::Store32(b, off, s) => {
                let rb = self.get(*b, T1);
                let rs = self.get(*s, T0);
                self.asm.strw_base(rs, rb, *off as usize);
            }
            RtOp::LoadState(d, w) => {
                self.state_addr(*w);
                let rd = self.dst(*d);
                self.asm.ldr_base(rd, T1, 0);
                self.put(*d, rd);
            }
            RtOp::StoreState(w, s) => {
                self.state_addr(*w);
                let rs = self.get(*s, T0);
                self.asm.str_base(rs, T1, 0);
            }
            RtOp::HeapUsed(d) => {
                self.asm.adrp_add(T1, RelocTarget::Data(0));
                let rd = self.dst(*d);
                self.asm.ldr_base(rd, T1, DATA_OFF_HEAP_USED);
                self.put(*d, rd);
            }
            RtOp::If(c, a, b, yes, no) => {
                let ra = self.get(*a, T0);
                match b {
                    Opnd::I(i) if (0..4096).contains(i) => self.asm.cmp_imm12(ra, *i as u32),
                    _ => {
                        let rb = self.opnd(*b, T1);
                        self.asm.cmp_reg(ra, rb);
                    }
                }
                let (hit, miss) = match c {
                    RtCmp::Eq => (Cond::Eq, Cond::Ne),
                    RtCmp::Ne => (Cond::Ne, Cond::Eq),
                    RtCmp::Lt => (Cond::Cc, Cond::Cs),
                    RtCmp::Ge => (Cond::Cs, Cond::Cc),
                };
                // A lone jump becomes one conditional branch.
                if let ([jump], []) = (yes.as_slice(), no.as_slice())
                    && let Some(label) = self.jump_target(jump)
                {
                    self.asm.b_cond_label(hit, label);
                    return;
                }
                let other = self.asm.new_label();
                self.asm.b_cond_label(miss, other);
                self.ops(yes);
                if no.is_empty() {
                    self.asm.bind(other);
                } else {
                    let end = self.asm.new_label();
                    self.asm.b_label(end);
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
                self.asm.b_label(start);
                self.asm.bind(end);
            }
            RtOp::Break(_) | RtOp::Continue(_) | RtOp::Return => {
                let label = self.jump_target(op).expect("jump");
                self.asm.b_label(label);
            }
            RtOp::PagesNew(d, bytes) => {
                let rs = self.get(*bytes, 1);
                if rs != 1 {
                    self.asm.mov_reg(1, rs);
                }
                self.asm.mov_imm64(0, 0);
                self.asm.mov_imm64(2, 3); // PROT_READ | PROT_WRITE
                let (fail, done) = (self.asm.new_label(), self.asm.new_label());
                emit_run_stack_mmap(self.asm, self.os, false, fail);
                self.asm.b_label(done);
                self.asm.bind(fail);
                self.asm.mov_imm64(0, 0);
                self.asm.bind(done);
                self.put(*d, 0);
            }
            RtOp::PagesFree(a, bytes) => {
                let ra = self.get(*a, 0);
                if ra != 0 {
                    self.asm.mov_reg(0, ra);
                }
                let rb = self.get(*bytes, 1);
                if rb != 1 {
                    self.asm.mov_reg(1, rb);
                }
                emit_run_stack_munmap(self.asm, self.os);
            }
            RtOp::FreeCell(v) => self.call("__mimoid_free_cell", Some(*v)),
            RtOp::Drop(v) => self.call("__mimoid_drop", Some(*v)),
            RtOp::Collect => self.call(CYCLE_COLLECT_SYM, None),
            RtOp::Trap => self.asm.brk(),
        }
    }

    fn call(&mut self, sym: &str, arg: Option<Var>) {
        if let Some(v) = arg {
            let r = self.get(v, 0);
            if r != 0 {
                self.asm.mov_reg(0, r);
            }
        }
        self.asm.bl_sym(sym);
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
        let ra = self.get(a, T0);
        let rd = self.dst(d);
        match (op, b) {
            (RtBin::Add, Opnd::I(i)) if (0..4096).contains(&i) => {
                self.asm.add_imm12(rd, ra, i as u32);
            }
            (RtBin::Sub, Opnd::I(i)) if (0..4096).contains(&i) => {
                self.asm.sub_imm12(rd, ra, i as u32);
            }
            (RtBin::Shl, Opnd::I(i)) => self.asm.lsl_imm(rd, ra, i as u32),
            (RtBin::Shr, Opnd::I(i)) => self.asm.lsr_imm(rd, ra, i as u32),
            _ => {
                let rb = self.opnd(b, T1);
                match op {
                    RtBin::Add => self.asm.add_reg(rd, ra, rb),
                    RtBin::Sub => self.asm.sub_reg(rd, ra, rb),
                    RtBin::And => self.asm.and_reg(rd, ra, rb),
                    RtBin::Or => self.asm.orr_reg(rd, ra, rb),
                    RtBin::Shl => self.asm.lslv_reg(rd, ra, rb),
                    RtBin::Shr => self.asm.lsrv_reg(rd, ra, rb),
                }
            }
        }
        self.put(d, rd);
    }
}
