use super::{CONCURRENT_CALL_MESSAGE, DATA_OFF_CALL_OWNER};
use super::{
    CYCLE_COLLECT_SYM, CYCLE_NEW_SYM, CYCLE_RESET_WORDS, CYCLE_STATE_SYM, CopyOp,
    CyclicReportTables, DATA_OFF_ARENA_HEAD, DATA_OFF_DEPTH, DATA_OFF_ERR, DATA_OFF_ERR_ORIGIN,
    DATA_OFF_EXC_ACTIVE, DATA_OFF_EXC_VAL, DATA_OFF_FORCE_CONT_HEAD, DATA_OFF_FORCE_CONT_LEN,
    DATA_OFF_FORCE_YIELD_CHILD, DATA_OFF_FORCE_YIELD_CONT, DATA_OFF_FREELIST_BINS, DATA_OFF_FUEL,
    DATA_OFF_HEAP_BASE, DATA_OFF_HEAP_CUR, DATA_OFF_HEAP_END, DATA_OFF_HEAP_LIMIT,
    DATA_OFF_HEAP_LOCK, DATA_OFF_HEAP_MAX, DATA_OFF_HEAP_MIN, DATA_OFF_HEAP_USED,
    DATA_OFF_HOST_CTX, DATA_OFF_HOST_FN, DATA_OFF_INITED, ListHelpers, MIMOID_EXIT_RUNTIME_ERROR,
    NATIVE_ALLOC_COOKIE, NATIVE_ALLOC_COOKIE_MMAP, NATIVE_ARENA_BYTES, NATIVE_ERR_CYCLIC_THUNK,
    NATIVE_ERR_DEPTH_LIMIT, NATIVE_ERR_HEAP_LIMIT, NATIVE_ERR_HOST_EFFECT,
    NATIVE_ERR_NUMERIC_OVERFLOW, NATIVE_ERR_STEP_LIMIT, NATIVE_FREELIST_BIN_SIZES,
    NativeFuncLookup, NativeObject, NativeOsKind, NativeReloc, NativeSymbol, RegAllocConfig,
    RegAllocPlan, RegLoc, RelocKind, RelocTarget, RodataPool, TAG_CLOSURE, TAG_STRING,
    allocate_linear_scan_excluding, collect_host_indices, exact_overflow_continues,
    host_opaque_type_id, native_runtime_fail_code, pack_local_alloc_slots, plan_parallel_copies,
    program_has_exact_ops, program_has_exceptions, program_has_mut_ops, program_has_str_ext_prims,
    small_int_imm_native,
};
use super::{
    DATA_OFF_BIG_HEAD, DATA_OFF_FORCE_CONT_SPARE, DATA_OFF_SPAN_ALL, DATA_OFF_SPAN_CACHE,
    DATA_OFF_SPAN_COUNT, DATA_OFF_SPAN_HEADS, NATIVE_ALLOC_COOKIE_SPAN, SP_ALL_NEXT, SP_ALL_PREV,
    SP_BUMP, SP_BYTES, SP_CLASS, SP_DIRTY, SP_END, SP_FREE, SP_LIVE, SP_NEXT, SP_PREV,
    SPAN_CACHE_MAX, SPAN_HDR, SPAN_LARGE_BYTES, SPAN_MAX_BLOCK, SPAN_SMALL_BYTES,
};
use super::{DATA_OFF_LIB_CALL_DEPTH, NATIVE_ERR_UNCAUGHT_EXCEPTION, UNCAUGHT_EXCEPTION_MESSAGE};
use super::{
    DATA_OFF_RUN_STACK_BASE, DATA_OFF_RUN_STACK_KEY, DATA_OFF_RUN_STACK_KEY_STATE,
    RUN_STACK_BODY_SUFFIX, RUN_STACK_ENTRY_SYM, RUN_STACK_MT_IMPORTS, RunStackPlan,
};
use mimoid_ir::RUN_STACK_GUARD_BYTES;
use mimoid_ir::builtins::ValType;
use mimoid_ir::cycle_rt::{CycleSettings, collect_routine, new_candidate_routine};
use mimoid_ir::mcore::{LowerError, PrimOp};
use mimoid_ir::mssa::{
    BlockId, CAF_CELL_BYTES, ConcurrencyMode, RuntimeFailure, SimdBinOpKind, SimdElem,
    SimdReduceKind, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm, TAG_BIGINT, TAG_BOXED_F64,
    TAG_BOXED_I64, TAG_BYTEARRAY, TAG_HOST_OPAQUE, TAG_MUTARRAY, TAG_MUTREF, TAG_THUNK,
    TAG_TRAMP_DONE, TAG_TRAMP_MORE, THUNK_STATE_BLACKHOLE, THUNK_STATE_EVALUATED,
    THUNK_STATE_EVALUATING, THUNK_STATE_UNFORCED, VReg, caf_entry_name, const_int_regs,
    results_of_unwound_calls,
};
use mimoid_ir::sym::SymTable;
use mimoid_ir::{CompileOptions, HostDispatchMode, MeteringMode, TrapMode};
use std::collections::BTreeMap;

mod cycles;

const REG_FRAME: u8 = 29;
const REG_SP: u8 = 31;

// Scratch caller-saved registers (never conflict with x0..x7 args or x29/x30).
const T0: u8 = 9;
const T1: u8 = 10;
const T2: u8 = 11;
const T3: u8 = 12;
const T4: u8 = 13;
const T5: u8 = 14;
const T6: u8 = 15;

#[derive(Debug, Clone, Copy)]
enum Cond {
    Eq = 0x0,
    Ne = 0x1,
    Cs = 0x2,
    Cc = 0x3,
    Mi = 0x4,
    Vs = 0x6,
    Hi = 0x8,
    Ls = 0x9,
    Ge = 0xA,
    Lt = 0xB,
    Gt = 0xC,
    Le = 0xD,
}

#[derive(Default)]
struct ArmAsm {
    code: Vec<u8>,
    relocs: Vec<NativeReloc>,
    labels: BTreeMap<usize, usize>,
    fixups: Vec<(usize, usize, BranchPatch)>,
    next_label: usize,
}

#[derive(Clone, Copy)]
enum BranchPatch {
    B26,
    BCond19,
    Cbz19,
    Tbnz14,
    Adr21,
}

impl ArmAsm {
    fn pos(&self) -> usize {
        self.code.len()
    }

    fn new_label(&mut self) -> usize {
        let id = self.next_label;
        self.next_label += 1;
        id
    }

    fn bind(&mut self, label: usize) {
        self.labels.insert(label, self.code.len());
    }

    fn emit(&mut self, insn: u32) {
        self.code.extend_from_slice(&insn.to_le_bytes());
    }

    fn resolve_fixups(&mut self) -> Result<(), LowerError> {
        for (off, label, kind) in &self.fixups {
            let target = *self
                .labels
                .get(label)
                .ok_or_else(|| LowerError::new("unresolved AArch64 internal label"))?;
            let diff_words = (target as isize - *off as isize) >> 2;
            let mut insn = u32::from_le_bytes([
                self.code[*off],
                self.code[*off + 1],
                self.code[*off + 2],
                self.code[*off + 3],
            ]);
            match kind {
                BranchPatch::B26 => {
                    insn = (insn & 0xFC00_0000) | ((diff_words as u32) & 0x03FF_FFFF);
                }
                BranchPatch::BCond19 | BranchPatch::Cbz19 => {
                    insn = (insn & 0xFF00_001F) | (((diff_words as u32) & 0x7_FFFF) << 5);
                }
                BranchPatch::Tbnz14 => {
                    insn = (insn & 0xFFF8_001F) | (((diff_words as u32) & 0x3FFF) << 5);
                }
                BranchPatch::Adr21 => {
                    let diff = (target as isize - *off as isize) as i32;
                    let immlo = ((diff as u32) & 0x3) << 29;
                    let immhi = (((diff as u32) >> 2) & 0x7_FFFF) << 5;
                    insn = (insn & 0x9F00_001F) | immlo | immhi;
                }
            }
            self.code[*off..*off + 4].copy_from_slice(&insn.to_le_bytes());
        }
        self.fixups.clear();
        Ok(())
    }

    fn stp_fp_lr_pre(&mut self) {
        self.emit(0xA9BF_7BFD); // stp x29, x30, [sp, #-16]!
        self.emit(0x9100_03FD); // mov x29, sp
    }

    fn ldp_fp_lr_post(&mut self) {
        self.emit(0x9100_03BF); // mov sp, x29
        self.emit(0xA8C1_7BFD); // ldp x29, x30, [sp], #16
    }

    fn ret(&mut self) {
        self.emit(0xD65F_03C0);
    }

    fn brk(&mut self) {
        self.emit(0xD420_0000);
    }

    fn svc(&mut self, imm16: u16) {
        self.emit(0xD400_0001 | (u32::from(imm16) << 5));
    }

    fn ldaxrw(&mut self, rt: u8, rn: u8) {
        self.emit(0x885F_FC00 | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn stlxrw(&mut self, rs: u8, rt: u8, rn: u8) {
        self.emit(0x8800_FC00 | (u32::from(rs) << 16) | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn ldaxr(&mut self, rt: u8, rn: u8) {
        self.emit(0xC85F_FC00 | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn stlxr(&mut self, rs: u8, rt: u8, rn: u8) {
        self.emit(0xC800_FC00 | (u32::from(rs) << 16) | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn ldarw(&mut self, rt: u8, rn: u8) {
        self.emit(0x88DF_FC00 | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn stlrw(&mut self, rt: u8, rn: u8) {
        self.emit(0x889F_FC00 | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn ldar(&mut self, rt: u8, rn: u8) {
        self.emit(0xC8DF_FC00 | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn stlr(&mut self, rt: u8, rn: u8) {
        self.emit(0xC89F_FC00 | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn clrex(&mut self) {
        self.emit(0xD503_3F5F);
    }

    fn yield_insn(&mut self) {
        self.emit(0xD503_203F);
    }

    fn emit_read_thread_id(&mut self, rt: u8, os: NativeOsKind) {
        match os {
            NativeOsKind::Darwin => self.emit(0xD53B_D060 | u32::from(rt)), // mrs rt, tpidrro_el0
            NativeOsKind::LinuxGnu
            | NativeOsKind::LinuxMusl
            | NativeOsKind::WindowsGnu
            | NativeOsKind::WindowsMsvc => {
                self.emit(0xD53B_D040 | u32::from(rt)); // mrs rt, tpidr_el0
            }
        }
        let non_zero = self.new_label();
        self.cbnz_label(rt, non_zero);
        self.mov_imm64(rt, 1);
        self.bind(non_zero);
    }

    fn mov_reg(&mut self, rd: u8, rn: u8) {
        if rd == REG_SP || rn == REG_SP {
            self.add_imm12(rd, rn, 0);
        } else {
            self.emit(0xAA00_03E0 | (u32::from(rn) << 16) | u32::from(rd));
        }
    }

    fn mov_imm64(&mut self, rd: u8, val: u64) {
        if let Ok(sv) = i64::try_from(val)
            && (-65536..0).contains(&sv)
        {
            let inv = (!val) & 0xFFFF;
            self.emit(0x9280_0000 | (inv as u32) << 5 | u32::from(rd)); // movn
            return;
        }
        let p0 = (val & 0xFFFF) as u32;
        self.emit(0xD280_0000 | (p0 << 5) | u32::from(rd)); // movz
        for hw in 1..4u32 {
            let chunk = ((val >> (hw * 16)) & 0xFFFF) as u32;
            if chunk != 0 {
                self.emit(0xF280_0000 | (hw << 21) | (chunk << 5) | u32::from(rd)); // movk
            }
        }
    }

    fn add_imm12(&mut self, rd: u8, rn: u8, imm: u32) {
        if imm <= 0xFFF {
            self.emit(0x9100_0000 | (imm << 10) | (u32::from(rn) << 5) | u32::from(rd));
        } else {
            self.mov_imm64(T6, u64::from(imm));
            self.add_reg(rd, rn, T6);
        }
    }

    fn sub_imm12(&mut self, rd: u8, rn: u8, imm: u32) {
        if imm <= 0xFFF {
            self.emit(0xD100_0000 | (imm << 10) | (u32::from(rn) << 5) | u32::from(rd));
        } else {
            self.mov_imm64(T6, u64::from(imm));
            self.sub_reg(rd, rn, T6);
        }
    }

    fn add_reg_lsl(&mut self, rd: u8, rn: u8, rm: u8, shift: u32) {
        self.emit(
            0x8B00_0000
                | (u32::from(rm) << 16)
                | ((shift & 63) << 10)
                | (u32::from(rn) << 5)
                | u32::from(rd),
        );
    }

    fn sub_sp_imm(&mut self, bytes: u32) {
        if bytes == 0 {
            return;
        }
        if bytes <= 0xFFF {
            self.emit(0xD100_03FF | (bytes << 10));
        } else {
            self.mov_imm64(T6, u64::from(bytes));
            // sub sp, sp, x15 (extended reg)
            self.emit(0xCB20_63FF | (u32::from(T6) << 16));
        }
    }

    fn add_sp_imm(&mut self, bytes: u32) {
        if bytes == 0 {
            return;
        }
        if bytes <= 0xFFF {
            self.emit(0x9100_03FF | (bytes << 10));
        } else {
            self.mov_imm64(T6, u64::from(bytes));
            self.emit(0x8B20_63FF | (u32::from(T6) << 16));
        }
    }

    fn add_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        if rn == REG_SP {
            self.emit(0x8B20_63E0 | (u32::from(rm) << 16) | u32::from(rd));
        } else {
            self.emit(0x8B00_0000 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
        }
    }

    fn sub_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0xCB00_0000 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
    }

    fn mul_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0x9B00_7C00 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
    }

    fn umulh_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0x9BC0_7C00 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
    }

    fn sdiv_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0x9AC0_0C00 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
    }

    fn udiv_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0x9AC0_0800 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
    }

    fn mvn_reg(&mut self, rd: u8, rm: u8) {
        self.emit(0xAA20_03E0 | (u32::from(rm) << 16) | u32::from(rd));
    }

    fn lslv_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0x9AC0_2000 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
    }

    /// `CLZ Xd, Xn`.
    fn clz_reg(&mut self, rd: u8, rn: u8) {
        self.emit(0xDAC0_1000 | (u32::from(rn) << 5) | u32::from(rd));
    }

    fn lsrv_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0x9AC0_2400 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
    }

    fn asrv_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0x9AC0_2800 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
    }

    fn fmov_d_x(&mut self, dd: u8, xn: u8) {
        self.emit(0x9E67_0000 | (u32::from(xn) << 5) | u32::from(dd));
    }

    fn fmov_x_d(&mut self, xd: u8, dn: u8) {
        self.emit(0x9E66_0000 | (u32::from(dn) << 5) | u32::from(xd));
    }

    fn fadd_d(&mut self, dd: u8, dn: u8, dm: u8) {
        self.emit(0x1E60_2800 | (u32::from(dm) << 16) | (u32::from(dn) << 5) | u32::from(dd));
    }

    fn fsub_d(&mut self, dd: u8, dn: u8, dm: u8) {
        self.emit(0x1E60_3800 | (u32::from(dm) << 16) | (u32::from(dn) << 5) | u32::from(dd));
    }

    fn fmul_d(&mut self, dd: u8, dn: u8, dm: u8) {
        self.emit(0x1E60_0800 | (u32::from(dm) << 16) | (u32::from(dn) << 5) | u32::from(dd));
    }

    fn fdiv_d(&mut self, dd: u8, dn: u8, dm: u8) {
        self.emit(0x1E60_1800 | (u32::from(dm) << 16) | (u32::from(dn) << 5) | u32::from(dd));
    }

    fn fneg_d(&mut self, dd: u8, dn: u8) {
        self.emit(0x1E61_4000 | (u32::from(dn) << 5) | u32::from(dd));
    }

    fn fabs_d(&mut self, dd: u8, dn: u8) {
        self.emit(0x1E60_C000 | (u32::from(dn) << 5) | u32::from(dd));
    }

    fn fsqrt_d(&mut self, dd: u8, dn: u8) {
        self.emit(0x1E61_C000 | (u32::from(dn) << 5) | u32::from(dd));
    }

    fn fcvt_s_d(&mut self, sd: u8, dn: u8) {
        self.emit(0x1E62_4000 | (u32::from(dn) << 5) | u32::from(sd));
    }

    fn fcvt_d_s(&mut self, dd: u8, sn: u8) {
        self.emit(0x1E22_C000 | (u32::from(sn) << 5) | u32::from(dd));
    }

    fn scvtf_d_x(&mut self, dd: u8, xn: u8) {
        self.emit(0x9E62_0000 | (u32::from(xn) << 5) | u32::from(dd));
    }

    fn fcvtzs_x_d(&mut self, xd: u8, dn: u8) {
        self.emit(0x9E78_0000 | (u32::from(dn) << 5) | u32::from(xd));
    }

    fn fcmp_d(&mut self, dn: u8, dm: u8) {
        self.emit(0x1E60_2000 | (u32::from(dm) << 16) | (u32::from(dn) << 5));
    }

    fn msub_reg(&mut self, rd: u8, rn: u8, rm: u8, ra: u8) {
        self.emit(
            0x9B00_8000
                | (u32::from(rm) << 16)
                | (u32::from(ra) << 10)
                | (u32::from(rn) << 5)
                | u32::from(rd),
        );
    }

    // AArch64 NEON (128-bit) encoders (ADR 0098)
    fn dup_2d(&mut self, vd: u8, xn: u8) {
        self.emit(0x4E08_0C00 | (u32::from(xn) << 5) | u32::from(vd));
    }

    fn dup_4s(&mut self, vd: u8, wn: u8) {
        self.emit(0x4E04_0C00 | (u32::from(wn) << 5) | u32::from(vd));
    }

    fn dup_16b(&mut self, vd: u8, wn: u8) {
        self.emit(0x4E01_0C00 | (u32::from(wn) << 5) | u32::from(vd));
    }

    fn dup_2d_f(&mut self, vd: u8, dn: u8) {
        self.emit(0x4E08_0400 | (u32::from(dn) << 5) | u32::from(vd));
    }

    fn ldr_q(&mut self, vt: u8, xn: u8) {
        self.emit(0x3DC0_0000 | (u32::from(xn) << 5) | u32::from(vt));
    }

    fn str_q(&mut self, vt: u8, xn: u8) {
        self.emit(0x3D80_0000 | (u32::from(xn) << 5) | u32::from(vt));
    }

    fn add_2d(&mut self, vd: u8, vn: u8, vm: u8) {
        self.emit(0x4EE0_8400 | (u32::from(vm) << 16) | (u32::from(vn) << 5) | u32::from(vd));
    }

    fn sub_2d(&mut self, vd: u8, vn: u8, vm: u8) {
        self.emit(0x6EE0_8400 | (u32::from(vm) << 16) | (u32::from(vn) << 5) | u32::from(vd));
    }

    fn add_4s(&mut self, vd: u8, vn: u8, vm: u8) {
        self.emit(0x4EA0_8400 | (u32::from(vm) << 16) | (u32::from(vn) << 5) | u32::from(vd));
    }

    fn sub_4s(&mut self, vd: u8, vn: u8, vm: u8) {
        self.emit(0x6EA0_8400 | (u32::from(vm) << 16) | (u32::from(vn) << 5) | u32::from(vd));
    }

    fn mul_4s(&mut self, vd: u8, vn: u8, vm: u8) {
        self.emit(0x4EA0_9C00 | (u32::from(vm) << 16) | (u32::from(vn) << 5) | u32::from(vd));
    }

    fn add_16b(&mut self, vd: u8, vn: u8, vm: u8) {
        self.emit(0x4E20_8400 | (u32::from(vm) << 16) | (u32::from(vn) << 5) | u32::from(vd));
    }

    fn sub_16b(&mut self, vd: u8, vn: u8, vm: u8) {
        self.emit(0x6E20_8400 | (u32::from(vm) << 16) | (u32::from(vn) << 5) | u32::from(vd));
    }

    fn and_16b(&mut self, vd: u8, vn: u8, vm: u8) {
        self.emit(0x4E20_1C00 | (u32::from(vm) << 16) | (u32::from(vn) << 5) | u32::from(vd));
    }

    fn orr_16b(&mut self, vd: u8, vn: u8, vm: u8) {
        self.emit(0x4EA0_1C00 | (u32::from(vm) << 16) | (u32::from(vn) << 5) | u32::from(vd));
    }

    fn eor_16b(&mut self, vd: u8, vn: u8, vm: u8) {
        self.emit(0x6E20_1C00 | (u32::from(vm) << 16) | (u32::from(vn) << 5) | u32::from(vd));
    }

    fn fadd_2d(&mut self, vd: u8, vn: u8, vm: u8) {
        self.emit(0x4E60_D400 | (u32::from(vm) << 16) | (u32::from(vn) << 5) | u32::from(vd));
    }

    fn fsub_2d(&mut self, vd: u8, vn: u8, vm: u8) {
        self.emit(0x4EE0_D400 | (u32::from(vm) << 16) | (u32::from(vn) << 5) | u32::from(vd));
    }

    fn fmul_2d(&mut self, vd: u8, vn: u8, vm: u8) {
        self.emit(0x6E60_DC00 | (u32::from(vm) << 16) | (u32::from(vn) << 5) | u32::from(vd));
    }

    fn sshr_2d(&mut self, vd: u8, vn: u8, shift: u8) {
        let imm = u32::from(128 - shift);
        self.emit(0x4F00_0400 | (imm << 16) | (u32::from(vn) << 5) | u32::from(vd));
    }

    fn shl_2d(&mut self, vd: u8, vn: u8, shift: u8) {
        let imm = u32::from(64 + shift);
        self.emit(0x4F00_5400 | (imm << 16) | (u32::from(vn) << 5) | u32::from(vd));
    }

    fn umov_x_d(&mut self, xd: u8, vn: u8, lane: u8) {
        self.emit(0x4E08_3C00 | (u32::from(lane) << 20) | (u32::from(vn) << 5) | u32::from(xd));
    }

    fn umov_w_s(&mut self, wd: u8, vn: u8, lane: u8) {
        self.emit(0x0E04_3C00 | (u32::from(lane) << 19) | (u32::from(vn) << 5) | u32::from(wd));
    }

    fn umov_w_b(&mut self, wd: u8, vn: u8, lane: u8) {
        self.emit(0x0E01_3C00 | (u32::from(lane) << 17) | (u32::from(vn) << 5) | u32::from(wd));
    }

    fn ins_d_x(&mut self, vd: u8, lane: u8, xn: u8) {
        self.emit(0x4E08_1C00 | (u32::from(lane) << 20) | (u32::from(xn) << 5) | u32::from(vd));
    }

    fn and_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0x8A00_0000 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
    }

    fn orr_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0xAA00_0000 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
    }

    fn eor_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0xCA00_0000 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
    }

    fn asr_imm(&mut self, rd: u8, rn: u8, shift: u32) {
        self.emit(0x9340_FC00 | ((shift & 63) << 16) | (u32::from(rn) << 5) | u32::from(rd));
    }

    fn lsl_imm(&mut self, rd: u8, rn: u8, shift: u32) {
        let immr = (64 - shift) & 63;
        let imms = 63 - shift;
        self.emit(
            0xD340_0000
                | (1 << 22)
                | (immr << 16)
                | (imms << 10)
                | (u32::from(rn) << 5)
                | u32::from(rd),
        );
    }

    fn lsr_imm(&mut self, rd: u8, rn: u8, shift: u32) {
        self.emit(
            0xD340_FC00 | (1 << 22) | ((shift & 63) << 16) | (u32::from(rn) << 5) | u32::from(rd),
        );
    }

    fn cmp_reg(&mut self, rn: u8, rm: u8) {
        self.emit(0xEB00_001F | (u32::from(rm) << 16) | (u32::from(rn) << 5));
    }

    fn cmp_imm12(&mut self, rn: u8, imm12: u32) {
        if imm12 <= 0xFFF {
            self.emit(0xF100_001F | (imm12 << 10) | (u32::from(rn) << 5));
        } else {
            self.mov_imm64(T6, u64::from(imm12));
            self.cmp_reg(rn, T6);
        }
    }

    fn cset(&mut self, rd: u8, cond: Cond) {
        let inv = (cond as u32) ^ 1;
        self.emit(0x9A9F_07E0 | (inv << 12) | u32::from(rd));
    }

    fn csel(&mut self, rd: u8, rn: u8, rm: u8, cond: Cond) {
        self.emit(
            0x9A80_0000
                | (u32::from(rm) << 16)
                | ((cond as u32) << 12)
                | (u32::from(rn) << 5)
                | u32::from(rd),
        );
    }

    fn ldr_sp_off(&mut self, rt: u8, byte_off: usize) {
        if byte_off <= 32760 && byte_off.is_multiple_of(8) {
            let imm12 = (byte_off / 8) as u32;
            self.emit(0xF940_03E0 | (imm12 << 10) | u32::from(rt));
        } else {
            self.mov_imm64(T6, byte_off as u64);
            self.emit(0x8B20_63EF | (u32::from(T6) << 16)); // add x15, sp, x15
            self.ldr_base(rt, T6, 0);
        }
    }

    fn str_sp_off(&mut self, rt: u8, byte_off: usize) {
        if byte_off <= 32760 && byte_off.is_multiple_of(8) {
            let imm12 = (byte_off / 8) as u32;
            self.emit(0xF900_03E0 | (imm12 << 10) | u32::from(rt));
        } else {
            self.mov_imm64(T6, byte_off as u64);
            self.emit(0x8B20_63EF | (u32::from(T6) << 16));
            self.str_base(rt, T6, 0);
        }
    }

    fn ldr_base(&mut self, rt: u8, rn: u8, byte_off: usize) {
        let imm12 = ((byte_off / 8) as u32) & 0xFFF;
        self.emit(0xF940_0000 | (imm12 << 10) | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn str_base(&mut self, rt: u8, rn: u8, byte_off: usize) {
        let imm12 = ((byte_off / 8) as u32) & 0xFFF;
        self.emit(0xF900_0000 | (imm12 << 10) | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn ldrw_base(&mut self, rt: u8, rn: u8, byte_off: usize) {
        let imm12 = ((byte_off / 4) as u32) & 0xFFF;
        self.emit(0xB940_0000 | (imm12 << 10) | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn ldrh_base(&mut self, rt: u8, rn: u8, byte_off: usize) {
        let imm12 = ((byte_off / 2) as u32) & 0xFFF;
        self.emit(0x7940_0000 | (imm12 << 10) | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn ldrsw_base(&mut self, rt: u8, rn: u8, byte_off: usize) {
        let imm12 = ((byte_off / 4) as u32) & 0xFFF;
        self.emit(0xB980_0000 | (imm12 << 10) | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn strw_base(&mut self, rt: u8, rn: u8, byte_off: usize) {
        let imm12 = ((byte_off / 4) as u32) & 0xFFF;
        self.emit(0xB900_0000 | (imm12 << 10) | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn ldrb_reg(&mut self, rt: u8, rn: u8, rm: u8) {
        self.emit(0x3860_6800 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn strb_reg(&mut self, rt: u8, rn: u8, rm: u8) {
        self.emit(0x3820_6800 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn strb_imm(&mut self, rt: u8, rn: u8, byte_off: u32) {
        self.emit(0x3900_0000 | ((byte_off & 0xFFF) << 10) | (u32::from(rn) << 5) | u32::from(rt));
    }

    fn b_label(&mut self, label: usize) {
        let off = self.pos();
        self.emit(0x1400_0000);
        self.fixups.push((off, label, BranchPatch::B26));
    }

    fn b_cond_label(&mut self, cond: Cond, label: usize) {
        let off = self.pos();
        self.emit(0x5400_0000 | (cond as u32));
        self.fixups.push((off, label, BranchPatch::BCond19));
    }

    fn cbz_label(&mut self, rt: u8, label: usize) {
        let off = self.pos();
        self.emit(0xB400_0000 | u32::from(rt));
        self.fixups.push((off, label, BranchPatch::Cbz19));
    }

    fn cbnz_label(&mut self, rt: u8, label: usize) {
        let off = self.pos();
        self.emit(0xB500_0000 | u32::from(rt));
        self.fixups.push((off, label, BranchPatch::Cbz19));
    }

    /// `ADDS WZR, Wn, #1` — sets `V=1` if and only if `Wn == i32::MAX`.
    fn cmn_w_imm1_overflow(&mut self, rn: u8) {
        self.emit(0x3100_041F | (u32::from(rn) << 5));
    }

    fn tbnz_bit0_label(&mut self, rt: u8, label: usize) {
        let off = self.pos();
        self.emit(0x3700_0000 | u32::from(rt));
        self.fixups.push((off, label, BranchPatch::Tbnz14));
    }

    fn bl_sym(&mut self, sym: &str) {
        let off = self.pos();
        self.emit(0x9400_0000);
        self.relocs.push(NativeReloc {
            offset: off,
            kind: RelocKind::Aarch64Call26,
            target: RelocTarget::Func(sym.to_owned()),
        });
    }

    fn adr(&mut self, rd: u8, label: usize) {
        let off = self.pos();
        self.emit(0x1000_0000 | u32::from(rd));
        self.fixups.push((off, label, BranchPatch::Adr21));
    }

    fn br_reg(&mut self, rn: u8) {
        self.emit(0xD61F_0000 | (u32::from(rn) << 5));
    }

    fn blr_reg(&mut self, rn: u8) {
        self.emit(0xD63F_0000 | (u32::from(rn) << 5));
    }

    fn b_sym(&mut self, sym: &str) {
        let off = self.pos();
        self.emit(0x1400_0000);
        self.relocs.push(NativeReloc {
            offset: off,
            kind: RelocKind::Aarch64Jump26,
            target: RelocTarget::Func(sym.to_owned()),
        });
    }

    fn adrp_add(&mut self, rd: u8, target: RelocTarget) {
        let off = self.pos();
        self.emit(0x9000_0000 | u32::from(rd)); // adrp rd, 0
        self.emit(0x9100_0000 | (u32::from(rd) << 5) | u32::from(rd)); // add rd, rd, #0
        self.relocs.push(NativeReloc {
            offset: off,
            kind: RelocKind::Aarch64AdrpAddPage21,
            target,
        });
    }
}

pub fn emit_aarch64_program(
    program: &SsaProgram,
    os: NativeOsKind,
    as_exe: bool,
) -> Result<NativeObject, LowerError> {
    emit_aarch64_program_with_options(program, os, &CompileOptions::default(), as_exe)
}

pub fn emit_aarch64_program_with_options(
    program: &SsaProgram,
    os: NativeOsKind,
    opts: &CompileOptions,
    as_exe: bool,
) -> Result<NativeObject, LowerError> {
    let fn_lookup = NativeFuncLookup::from_program(program);
    let mut rodata = RodataPool::collect(program, &fn_lookup);
    let mut asm = ArmAsm::default();
    let mut symbols = Vec::new();
    let is_library = opts.emit.is_library();
    let emit_entry = as_exe && !is_library;
    let metering_active = opts.limits.metering != MeteringMode::Disabled;
    let has_exact_ops = program_has_exact_ops(program);
    let has_str_ext_prims = program_has_str_ext_prims(program);
    let list_helpers = ListHelpers::of(program);
    let has_mut_ops = program_has_mut_ops(program);
    let has_exceptions = program_has_exceptions(program);
    let uncaught_msg =
        (emit_entry && has_exceptions).then(|| rodata.push_message(UNCAUGHT_EXCEPTION_MESSAGE));
    let has_thunks = program.funcs.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.insts.iter().any(|i| {
                matches!(
                    i,
                    SsaInst::AllocThunk { .. } | SsaInst::Force { .. } | SsaInst::ThunkYield { .. }
                )
            })
        })
    });
    let has_thunk_yield = program.funcs.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.insts
                .iter()
                .any(|i| matches!(i, SsaInst::ThunkYield { .. }))
        })
    });
    let host_indices = collect_host_indices(program);

    let sym_name = |name: &str| -> String {
        match os {
            NativeOsKind::Darwin => format!("_{name}"),
            NativeOsKind::LinuxGnu
            | NativeOsKind::LinuxMusl
            | NativeOsKind::WindowsGnu
            | NativeOsKind::WindowsMsvc => name.to_owned(),
        }
    };
    let prefix = opts.symbol_prefix.as_deref().unwrap_or("");
    let pub_sym = |name: &str| -> String {
        if emit_entry && name == "main" {
            sym_name("__emet_main")
        } else {
            sym_name(&format!("{prefix}{name}"))
        }
    };
    let run_stack = RunStackPlan::new(program, opts, emit_entry);
    let concurrent_msg = run_stack
        .owner_guard
        .then(|| rodata.push_message(CONCURRENT_CALL_MESSAGE));
    // A wrapped exported function keeps its body under an internal name, and calls inside
    // the program go to the body (ADR 0182).
    let user_sym = |name: &str| -> String {
        if run_stack.wraps(name) {
            format!("{}{RUN_STACK_BODY_SUFFIX}", pub_sym(name))
        } else {
            pub_sym(name)
        }
    };

    if rodata.cycle_state.is_some() && !opts.reclaims_cycles() {
        return Err(LowerError::new("this output has no cycle collection"));
    }
    let cycle = rodata.cycle_state.map(|at| (at, opts.cycle_settings));

    // Emit runtime helpers.
    emit_rt_helpers(
        &mut asm,
        &mut symbols,
        &rodata,
        os,
        as_exe,
        opts,
        is_library,
        metering_active,
        has_exact_ops,
        has_str_ext_prims,
        list_helpers,
        has_mut_ops,
        has_exceptions,
        has_thunks,
        has_thunk_yield,
        !host_indices.is_empty(),
        cycle,
        &fn_lookup.adapter_funcs,
        !fn_lookup.bounce_adapter_funcs.is_empty(),
        &user_sym,
    )?;

    if emit_entry && !rodata.runtime_fail_msgs.is_empty() {
        symbols.push(NativeSymbol {
            name: "__mimoid_runtime_fail".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        emit_runtime_fail_report_arm(&mut asm, &rodata.runtime_fail_msgs, os);
    }

    if run_stack.bytes != 0 || run_stack.lib {
        emit_run_stack_runtime(&mut asm, &mut symbols, os, &run_stack);
    }
    if run_stack.exc_exit {
        symbols.push(NativeSymbol {
            name: LIB_EXC_EXIT_SYM.to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        emit_lib_exc_exit(&mut asm);
    }
    if let Some(msg) = concurrent_msg {
        symbols.push(NativeSymbol {
            name: CALL_OWNER_ENTER_SYM.to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        emit_call_owner_enter(&mut asm, os, msg);
    }

    // Emit user SSA functions.
    let emit_env = ArmEmitEnv {
        rodata: &rodata,
        emit_exe: emit_entry,
        fn_lookup: &fn_lookup,
        host_indices: &host_indices,
        os,
        opts,
        metering_active,
        user_sym: &user_sym,
    };
    for func in &program.funcs {
        let sname = user_sym(&func.name);
        let wrapped = run_stack.wraps(&func.name);
        symbols.push(NativeSymbol {
            name: sname.clone(),
            offset: asm.pos(),
            is_global: !wrapped && (func.is_pub || func.name == "main"),
        });
        emit_ssa_func(&mut asm, func, &emit_env)?;
        if wrapped {
            symbols.push(NativeSymbol {
                name: pub_sym(&func.name),
                offset: asm.pos(),
                is_global: true,
            });
            let exit = run_stack.exc_exit.then_some(run_stack.atomic_depth);
            let guard = run_stack.owner_guard;
            if run_stack.switches() {
                emit_run_stack_switch(&mut asm, func.params.len(), &sname, exit, guard)?;
            } else {
                emit_lib_exit_wrapper(&mut asm, func.params.len(), &sname, exit, guard)?;
            }
        }
    }

    // Emit closure and bounce adapters (direct call, no __mimoid_dispatch).
    for (idx, func) in fn_lookup.adapter_funcs.iter().enumerate() {
        symbols.push(NativeSymbol {
            name: format!("__mimoid_adapter_{idx}"),
            offset: asm.pos(),
            is_global: false,
        });
        emit_closure_adapter(
            &mut asm,
            func,
            &user_sym(&func.name),
            opts.concurrency == ConcurrencyMode::MultiThread,
        );
    }
    if !fn_lookup.bounce_adapter_funcs.is_empty() {
        for (idx, func) in fn_lookup.bounce_adapter_funcs.iter().enumerate() {
            symbols.push(NativeSymbol {
                name: format!("__mimoid_bounce_adapter_{idx}"),
                offset: asm.pos(),
                is_global: false,
            });
            emit_bounce_adapter(&mut asm, func, &user_sym(&func.name));
        }
        symbols.push(NativeSymbol {
            name: "__mimoid_apply_bounce".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        emit_bounce_dispatch(&mut asm, fn_lookup.bounce_adapter_funcs.len());
    }

    let emit_standalone_host = emit_entry
        && !host_indices.is_empty()
        && opts.host_dispatch == HostDispatchMode::ContextTable;
    let standalone_darwin_imports = if emit_standalone_host {
        symbols.push(NativeSymbol {
            name: "__mimoid_standalone_host_dispatch".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        emit_standalone_host_dispatch(&mut asm, &host_indices, os)
    } else {
        Vec::new()
    };

    // Emit standalone executable entrypoint if requested.
    let mut extern_imports = Vec::new();
    let mut extern_set = SymTable::new();
    let mut push_import = |name: String| {
        if extern_set.get(&name).is_none() {
            extern_set.intern(&name);
            extern_imports.push(name);
        }
    };
    let entry_offset = if emit_entry {
        let entry_name = match os {
            NativeOsKind::Darwin => "_main".to_owned(),
            NativeOsKind::LinuxGnu
            | NativeOsKind::LinuxMusl
            | NativeOsKind::WindowsGnu
            | NativeOsKind::WindowsMsvc => "_start".to_owned(),
        };
        let mimoid_entry_zero = program
            .funcs
            .iter()
            .find(|f| f.name == "mimoid_entry" && f.params.is_empty())
            .map(|f| user_sym(&f.name));
        let main_zero = program
            .funcs
            .iter()
            .find(|f| f.name == "main" && f.params.is_empty())
            .map(|f| user_sym(&f.name));
        let (entry_sym, print_ret) = match (mimoid_entry_zero, main_zero) {
            (Some(sym), _) => (Some(sym), false),
            (None, main) => (main, true),
        };
        // The entry calls the user's entry function on the reserved stack (ADR 0182).
        let entry_call = match &entry_sym {
            Some(body) if run_stack.bytes != 0 => {
                symbols.push(NativeSymbol {
                    name: RUN_STACK_ENTRY_SYM.to_owned(),
                    offset: asm.pos(),
                    is_global: false,
                });
                emit_run_stack_switch(&mut asm, 0, body, None, false)?;
                Some(RUN_STACK_ENTRY_SYM.to_owned())
            }
            _ => entry_sym,
        };
        let entry_off = asm.pos();
        symbols.push(NativeSymbol {
            name: entry_name,
            offset: entry_off,
            is_global: true,
        });
        emit_exe_entry(
            &mut asm,
            entry_call.as_deref(),
            print_ret,
            os,
            uncaught_msg,
            emit_standalone_host,
        );
        if os == NativeOsKind::Darwin {
            push_import("_exit".to_owned());
            push_import("_mmap".to_owned());
            if is_library
                || metering_active
                || (has_thunk_yield && opts.concurrency != ConcurrencyMode::MultiThread)
            {
                push_import("_munmap".to_owned());
            }
            push_import("_write".to_owned());
            for imp in standalone_darwin_imports {
                push_import(imp);
            }
        }
        Some(entry_off)
    } else if as_exe {
        if os == NativeOsKind::Darwin {
            push_import("_mmap".to_owned());
            if is_library
                || metering_active
                || (has_thunk_yield && opts.concurrency != ConcurrencyMode::MultiThread)
            {
                push_import("_munmap".to_owned());
            }
        }
        None
    } else {
        if os == NativeOsKind::Darwin {
            push_import("_mmap".to_owned());
            push_import("_munmap".to_owned());
        }
        None
    };

    if run_stack.mt && run_stack.bytes != 0 {
        for name in RUN_STACK_MT_IMPORTS {
            push_import(sym_name(name));
        }
    }
    if run_stack.owner_guard {
        for name in CALL_OWNER_IMPORTS {
            push_import(sym_name(name));
        }
        if os == NativeOsKind::Darwin {
            push_import("_write".to_owned());
        }
    }

    if opts.host_dispatch == HostDispatchMode::DirectExtern {
        for func in &program.funcs {
            for bb in &func.blocks {
                for inst in &bb.insts {
                    if let SsaInst::HostCall { op, .. } = inst {
                        push_import(sym_name(&format!("__mimoid_host_{op}")));
                    }
                }
            }
        }
    }

    asm.resolve_fixups()?;

    Ok(NativeObject {
        text: asm.code,
        data_size: rodata.data_size(),
        rodata: rodata.bytes,
        symbols,
        relocs: asm.relocs,
        extern_imports,
        entry_offset,
    })
}

#[allow(clippy::too_many_arguments)]
fn emit_rt_helpers<F>(
    asm: &mut ArmAsm,
    symbols: &mut Vec<NativeSymbol>,
    rodata: &RodataPool,
    os: NativeOsKind,
    as_exe: bool,
    opts: &CompileOptions,
    is_library: bool,
    metering_active: bool,
    has_exact_ops: bool,
    has_str_ext_prims: bool,
    list_helpers: ListHelpers,
    has_mut_ops: bool,
    has_exceptions: bool,
    has_thunks: bool,
    has_thunk_yield: bool,
    has_host_calls: bool,
    cycle: Option<(usize, CycleSettings)>,
    adapter_funcs: &[&SsaFunc],
    _has_bounces: bool,
    user_sym: &F,
) -> Result<(), LowerError>
where
    F: Fn(&str) -> String,
{
    let is_mt = opts.concurrency == ConcurrencyMode::MultiThread;
    let is_linux_lib = !as_exe && matches!(os, NativeOsKind::LinuxGnu | NativeOsKind::LinuxMusl);
    let is_darwin_lib = !as_exe && os == NativeOsKind::Darwin;
    let is_freelist_lib = is_linux_lib || is_darwin_lib;
    let prefix = opts.symbol_prefix.as_deref().unwrap_or("");
    let sym_name = |name: &str| -> String {
        match os {
            NativeOsKind::Darwin => format!("_{name}"),
            NativeOsKind::LinuxGnu
            | NativeOsKind::LinuxMusl
            | NativeOsKind::WindowsGnu
            | NativeOsKind::WindowsMsvc => name.to_owned(),
        }
    };
    let push_rt = |symbols: &mut Vec<NativeSymbol>, internal_name: &str, offset: usize| {
        if is_library {
            let ext_name = sym_name(&format!("{prefix}{internal_name}"));
            if ext_name == internal_name {
                symbols.push(NativeSymbol {
                    name: internal_name.to_owned(),
                    offset,
                    is_global: true,
                });
            } else {
                symbols.push(NativeSymbol {
                    name: internal_name.to_owned(),
                    offset,
                    is_global: false,
                });
                symbols.push(NativeSymbol {
                    name: ext_name,
                    offset,
                    is_global: true,
                });
            }
        } else {
            symbols.push(NativeSymbol {
                name: internal_name.to_owned(),
                offset,
                is_global: false,
            });
        }
    };

    // 1. __mimoid_alloc(size: x0) -> ptr: x0, and __mimoid_alloc_uninit(size: x0) -> ptr: x0
    if is_freelist_lib {
        // Both share the code for blocks above 256 bytes, which clears the requested bytes. The
        // second one asks it to clear 0 bytes.
        let above_256 = asm.new_label();
        for (sym_name, zero_on_freelist) in
            [("__mimoid_alloc", true), ("__mimoid_alloc_uninit", false)]
        {
            push_rt(symbols, sym_name, asm.pos());
            let too_big = asm.new_label();
            asm.add_imm12(T1, 0, 7);
            asm.lsr_imm(0, T1, 3);
            asm.lsl_imm(0, 0, 3);
            asm.cmp_imm12(0, 16);
            let size_ge_16 = asm.new_label();
            asm.b_cond_label(Cond::Cs, size_ge_16);
            asm.cmp_imm12(T1, 7);
            asm.b_cond_label(Cond::Cc, too_big); // size + 7 wrapped around
            asm.mov_imm64(0, 16);
            asm.bind(size_ge_16);

            // Compute T5 = charge_bytes (block_size or mapped_bytes), T4 = bin_idx (0..8, 8 = mmap)
            let bin_done = asm.new_label();
            let large_calc = asm.new_label();
            asm.cmp_imm12(0, 256);
            asm.b_cond_label(Cond::Hi, large_calc);
            for (idx, &bsz) in NATIVE_FREELIST_BIN_SIZES.iter().enumerate() {
                if idx == NATIVE_FREELIST_BIN_SIZES.len() - 1 {
                    asm.mov_imm64(T5, bsz as u64);
                    asm.mov_imm64(T4, idx as u64);
                    asm.b_label(bin_done);
                } else {
                    let next_bin = asm.new_label();
                    asm.cmp_imm12(0, bsz as u32);
                    asm.b_cond_label(Cond::Hi, next_bin);
                    asm.mov_imm64(T5, bsz as u64);
                    asm.mov_imm64(T4, idx as u64);
                    asm.b_label(bin_done);
                    asm.bind(next_bin);
                }
            }
            asm.bind(large_calc);
            let big_calc = asm.new_label();
            asm.mov_imm64(T3, SPAN_MAX_BLOCK);
            asm.cmp_reg(0, T3);
            asm.b_cond_label(Cond::Hi, big_calc);
            // class = (e - 8) * 4 + sub, size = (sub + 5) << (e - 2), e = floor(log2(size - 1))
            asm.sub_imm12(T1, 0, 1);
            asm.clz_reg(T2, T1);
            asm.mov_imm64(T3, 61);
            asm.sub_reg(T2, T3, T2); // e - 2
            asm.lsrv_reg(T1, T1, T2); // 4 + sub
            asm.add_imm12(T5, T1, 1);
            asm.lslv_reg(T5, T5, T2);
            asm.lsl_imm(T4, T2, 2);
            asm.add_reg(T4, T4, T1);
            asm.sub_imm12(T4, T4, 12); // 16 + class
            asm.b_label(bin_done);
            asm.bind(big_calc);
            asm.add_imm12(T5, 0, 32);
            asm.add_imm12(T5, T5, 4095);
            asm.lsr_imm(T5, T5, 12);
            asm.lsl_imm(T5, T5, 12);
            // The mapped size wraps around for a size near 2^64. Ask for a size that cannot be
            // mapped, which fails like any other block that does not fit.
            let fits = asm.new_label();
            asm.cmp_reg(T5, 0);
            asm.b_cond_label(Cond::Cs, fits);
            asm.bind(too_big);
            asm.mov_imm64(T5, 1 << 63);
            asm.bind(fits);
            asm.mov_imm64(T4, 8);
            asm.bind(bin_done);

            if metering_active {
                emit_ensure_limits_arm(asm, opts);
                asm.ldr_base(T1, T0, DATA_OFF_ERR);
                let alloc_fail = asm.new_label();
                asm.cbnz_label(T1, alloc_fail);
                asm.ldr_base(T1, T0, DATA_OFF_HEAP_LIMIT);
                let no_limit = asm.new_label();
                asm.cbz_label(T1, no_limit);
                asm.ldr_base(T2, T0, DATA_OFF_HEAP_USED);
                asm.add_reg(T3, T2, T5);
                asm.cmp_reg(T3, T1);
                let within_limit = asm.new_label();
                asm.b_cond_label(Cond::Ls, within_limit);
                asm.mov_imm64(T1, NATIVE_ERR_HEAP_LIMIT);
                asm.str_base(T1, T0, DATA_OFF_ERR);
                asm.bind(alloc_fail);
                if opts.limits.trap_mode == TrapMode::WasmTrap {
                    asm.brk();
                } else {
                    asm.mov_imm64(0, 0);
                    asm.ret();
                }
                asm.bind(within_limit);
                asm.bind(no_limit);
            }

            asm.stp_fp_lr_pre();
            asm.sub_sp_imm(32);
            asm.str_sp_off(T5, 0); // save charge_bytes
            asm.str_sp_off(T4, 8); // save bin_idx

            let try_bump = asm.new_label();
            let alloc_arena = asm.new_label();
            let finish_alloc = asm.new_label();
            let mmap_fail = asm.new_label();

            asm.cmp_imm12(T4, 8);
            let above_256_here = if zero_on_freelist {
                above_256
            } else {
                asm.new_label()
            };
            asm.b_cond_label(Cond::Cs, above_256_here);
            if is_mt {
                emit_heap_lock_arm(asm, T0, T6, T1, T2);
            }

            // Small/medium block (aligned <= 256): check freelist bin
            asm.adrp_add(T0, RelocTarget::Data(0));
            asm.lsl_imm(T1, T4, 3);
            asm.add_reg(T1, T0, T1);
            asm.ldr_base(0, T1, DATA_OFF_FREELIST_BINS);
            asm.cbz_label(0, try_bump);
            // Freelist hit: pop (and zero payload only when zero_on_freelist)
            asm.ldr_base(T2, 0, 0);
            asm.str_base(T2, T1, DATA_OFF_FREELIST_BINS);
            if zero_on_freelist {
                asm.mov_imm64(T2, 0);
                asm.mov_imm64(T3, 0);
                let zero_loop = asm.new_label();
                asm.bind(zero_loop);
                asm.add_reg(T6, 0, T2);
                asm.str_base(T3, T6, 0);
                asm.add_imm12(T2, T2, 8);
                asm.cmp_reg(T2, T5);
                asm.b_cond_label(Cond::Cc, zero_loop);
            }
            asm.b_label(finish_alloc);

            // Bump from current arena
            asm.bind(try_bump);
            asm.ldr_base(T1, T0, DATA_OFF_HEAP_CUR);
            asm.cbz_label(T1, alloc_arena);
            asm.add_imm12(T2, T5, 16); // total = 16 + block_size
            asm.add_reg(T3, T1, T2);
            asm.ldr_base(T6, T0, DATA_OFF_HEAP_END);
            asm.cmp_reg(T3, T6);
            asm.b_cond_label(Cond::Hi, alloc_arena);
            asm.str_base(T3, T0, DATA_OFF_HEAP_CUR);
            asm.str_base(T5, T1, 0);
            asm.mov_imm64(T2, NATIVE_ALLOC_COOKIE);
            asm.str_base(T2, T1, 8);
            asm.add_imm12(0, T1, 16);
            asm.b_label(finish_alloc);

            // Allocate new 16 MiB arena via mmap
            asm.bind(alloc_arena);
            asm.mov_imm64(0, 0);
            asm.mov_imm64(1, NATIVE_ARENA_BYTES);
            asm.mov_imm64(2, 3); // PROT_READ | PROT_WRITE
            if is_darwin_lib {
                asm.mov_imm64(3, 0x1002); // MAP_PRIVATE | MAP_ANON
                asm.mov_imm64(4, u64::MAX);
                asm.mov_imm64(5, 0);
                asm.bl_sym("_mmap");
                asm.mov_imm64(T1, u64::MAX);
                asm.cmp_reg(0, T1);
                asm.b_cond_label(Cond::Eq, mmap_fail);
            } else {
                asm.mov_imm64(3, 0x22); // MAP_PRIVATE | MAP_ANONYMOUS
                asm.mov_imm64(4, u64::MAX);
                asm.mov_imm64(5, 0);
                asm.mov_imm64(8, 222); // __NR_mmap
                asm.svc(0);
                asm.mov_imm64(T1, (-4095i64) as u64);
                asm.cmp_reg(0, T1);
                asm.b_cond_label(Cond::Cs, mmap_fail);
            }

            asm.adrp_add(T0, RelocTarget::Data(0));
            asm.ldr_base(T1, T0, DATA_OFF_ARENA_HEAD);
            asm.str_base(T1, 0, 0); // prev_arena
            asm.mov_imm64(T1, NATIVE_ARENA_BYTES);
            asm.str_base(T1, 0, 8); // arena_bytes
            asm.str_base(0, T0, DATA_OFF_ARENA_HEAD);
            asm.ldr_base(T2, T0, DATA_OFF_HEAP_BASE);
            let skip_set_base = asm.new_label();
            asm.cbnz_label(T2, skip_set_base);
            asm.str_base(0, T0, DATA_OFF_HEAP_BASE);
            asm.bind(skip_set_base);
            asm.add_reg(T3, 0, T1);
            asm.str_base(T3, T0, DATA_OFF_HEAP_END);
            asm.ldr_sp_off(T5, 0); // block_size
            asm.add_imm12(T1, 0, 16); // block_base = arena + 16
            asm.add_imm12(T2, T5, 16); // total = 16 + block_size
            asm.add_reg(T3, T1, T2);
            asm.str_base(T3, T0, DATA_OFF_HEAP_CUR);
            asm.str_base(T5, T1, 0);
            asm.mov_imm64(T2, NATIVE_ALLOC_COOKIE);
            asm.str_base(T2, T1, 8);
            asm.add_imm12(0, T1, 16);
            asm.b_label(finish_alloc);

            let span_alloc = asm.new_label();
            let large_fail = asm.new_label();
            if zero_on_freelist {
                // Block above SPAN_MAX_BLOCK: a mapping of its own, linked for `__mimoid_reset_heap`
                asm.bind(above_256);
                asm.b_cond_label(Cond::Ne, span_alloc);
                asm.mov_imm64(0, 0);
                asm.mov_reg(1, T5);
                asm.mov_imm64(2, 3); // PROT_READ | PROT_WRITE
                if is_darwin_lib {
                    asm.mov_imm64(3, 0x1002); // MAP_PRIVATE | MAP_ANON
                    asm.mov_imm64(4, u64::MAX);
                    asm.mov_imm64(5, 0);
                    asm.bl_sym("_mmap");
                    asm.mov_imm64(T1, u64::MAX);
                    asm.cmp_reg(0, T1);
                    asm.b_cond_label(Cond::Eq, large_fail);
                } else {
                    asm.mov_imm64(3, 0x22); // MAP_PRIVATE | MAP_ANONYMOUS
                    asm.mov_imm64(4, u64::MAX);
                    asm.mov_imm64(5, 0);
                    asm.mov_imm64(8, 222); // __NR_mmap
                    asm.svc(0);
                    asm.mov_imm64(T1, (-4095i64) as u64);
                    asm.cmp_reg(0, T1);
                    asm.b_cond_label(Cond::Cs, large_fail);
                }
                asm.ldr_sp_off(T5, 0); // mapped_bytes
                asm.str_base(T5, 0, 16);
                asm.mov_imm64(T1, NATIVE_ALLOC_COOKIE_MMAP);
                asm.str_base(T1, 0, 24);
                if is_mt {
                    emit_heap_lock_arm(asm, T0, T6, T1, T2);
                } else {
                    asm.adrp_add(T0, RelocTarget::Data(0));
                }
                asm.ldr_base(T1, T0, DATA_OFF_BIG_HEAD);
                asm.str_base(T1, 0, 0); // next
                asm.mov_imm64(T2, 0);
                asm.str_base(T2, 0, 8); // prev
                let big_first = asm.new_label();
                asm.cbz_label(T1, big_first);
                asm.str_base(0, T1, 8);
                asm.bind(big_first);
                asm.str_base(0, T0, DATA_OFF_BIG_HEAD);
                asm.add_imm12(0, 0, 32);
            }

            asm.bind(finish_alloc);
            asm.ldr_base(T1, T0, DATA_OFF_HEAP_USED);
            asm.add_reg(T1, T1, T5);
            asm.str_base(T1, T0, DATA_OFF_HEAP_USED);
            if has_thunks || has_mut_ops {
                emit_update_heap_bounds_arm(asm);
            }
            if is_mt {
                emit_heap_unlock_arm(asm, T0, T6, T1);
            }
            asm.ldp_fp_lr_post();
            asm.ret();

            if zero_on_freelist {
                asm.bind(span_alloc);
                if is_mt {
                    emit_heap_lock_arm(asm, T0, T6, T1, T2);
                }
                emit_span_alloc_arm(
                    asm,
                    is_mt,
                    is_darwin_lib,
                    has_thunks || has_mut_ops,
                    mmap_fail,
                );

                asm.bind(large_fail);
                if is_mt {
                    emit_heap_lock_arm(asm, T0, T6, T1, T2);
                }
            }
            asm.bind(mmap_fail);
            asm.adrp_add(T0, RelocTarget::Data(0));
            asm.mov_imm64(T1, NATIVE_ERR_HEAP_LIMIT);
            asm.str_base(T1, T0, DATA_OFF_ERR);
            if is_mt {
                emit_heap_unlock_arm(asm, T0, T6, T1);
            }
            if opts.limits.trap_mode == TrapMode::WasmTrap {
                asm.brk();
            }
            asm.mov_imm64(0, 0);
            asm.ldp_fp_lr_post();
            asm.ret();
            if !zero_on_freelist {
                asm.bind(above_256_here);
                asm.mov_imm64(0, 0); // keeps the flags
                asm.b_label(above_256);
            }
        }
    } else {
        let alloc_pos = asm.pos();
        push_rt(symbols, "__mimoid_alloc", alloc_pos);
        push_rt(symbols, "__mimoid_alloc_uninit", alloc_pos);
        if is_library {
            // The sums below wrap around for a size near 2^64.
            let fits = asm.new_label();
            asm.cmp_imm12(0, 0);
            asm.b_cond_label(Cond::Ge, fits);
            asm.mov_imm64(0, 1 << 63);
            asm.bind(fits);
        }
        asm.add_imm12(0, 0, 7);
        asm.lsr_imm(0, 0, 3);
        asm.lsl_imm(0, 0, 3);
        if metering_active {
            emit_ensure_limits_arm(asm, opts);
            asm.ldr_base(T1, T0, DATA_OFF_ERR);
            let alloc_fail = asm.new_label();
            asm.cbnz_label(T1, alloc_fail);
            asm.ldr_base(T1, T0, DATA_OFF_HEAP_LIMIT);
            let no_limit = asm.new_label();
            asm.cbz_label(T1, no_limit);
            asm.ldr_base(T2, T0, DATA_OFF_HEAP_USED);
            asm.add_reg(T3, T2, 0);
            asm.cmp_reg(T3, T1);
            let within_limit = asm.new_label();
            asm.b_cond_label(Cond::Ls, within_limit);
            asm.mov_imm64(T1, NATIVE_ERR_HEAP_LIMIT);
            asm.str_base(T1, T0, DATA_OFF_ERR);
            asm.bind(alloc_fail);
            if opts.limits.trap_mode == TrapMode::WasmTrap {
                asm.brk();
            } else {
                asm.mov_imm64(0, 0);
                asm.ret();
            }
            asm.bind(within_limit);
            if !is_library {
                asm.str_base(T3, T0, DATA_OFF_HEAP_USED);
            }
            asm.bind(no_limit);
        }
        if !as_exe {
            let calloc_sym = match os {
                NativeOsKind::Darwin => "_calloc",
                NativeOsKind::LinuxGnu
                | NativeOsKind::LinuxMusl
                | NativeOsKind::WindowsGnu
                | NativeOsKind::WindowsMsvc => "calloc",
            };
            if is_library {
                // Library mode tracks live allocated bytes in a 16-byte prefix [size, cookie] before ptr.
                asm.stp_fp_lr_pre();
                asm.sub_sp_imm(16);
                asm.str_sp_off(19, 0);
                asm.mov_reg(19, 0);
                asm.add_imm12(1, 19, 16);
                asm.mov_imm64(0, 1);
                asm.bl_sym(calloc_sym);
                let alloc_null = asm.new_label();
                asm.cbz_label(0, alloc_null);
                asm.str_base(19, 0, 0);
                asm.mov_imm64(T0, NATIVE_ALLOC_COOKIE);
                asm.str_base(T0, 0, 8);
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.ldr_base(T1, T0, DATA_OFF_HEAP_USED);
                asm.add_reg(T1, T1, 19);
                asm.str_base(T1, T0, DATA_OFF_HEAP_USED);
                asm.add_imm12(0, 0, 16);
                if has_thunks || has_mut_ops {
                    emit_update_heap_bounds_arm(asm);
                }
                asm.bind(alloc_null);
                asm.ldr_sp_off(19, 0);
                asm.ldp_fp_lr_post();
                asm.ret();
            } else if has_thunks || has_mut_ops {
                // Object mode with thunks/mut: calloc(1, size) and record [HEAP_MIN, HEAP_MAX]
                asm.stp_fp_lr_pre();
                asm.mov_reg(1, 0);
                asm.mov_imm64(0, 1);
                asm.bl_sym(calloc_sym);
                emit_update_heap_bounds_arm(asm);
                asm.ldp_fp_lr_post();
                asm.ret();
            } else {
                asm.mov_reg(1, 0);
                asm.mov_imm64(0, 1);
                asm.b_sym(calloc_sym);
            }
        } else {
            asm.stp_fp_lr_pre();
            asm.sub_sp_imm(32);
            asm.str_sp_off(0, 0); // save size at [sp, #0]
            asm.adrp_add(T0, RelocTarget::Data(0)); // &heap_state
            asm.ldr_base(T1, T0, 8); // heap_cur
            asm.ldr_base(T2, T0, 16); // heap_end
            let slow = asm.new_label();
            asm.cbz_label(T1, slow);
            asm.add_reg(T3, T1, 0); // new_cur = heap_cur + size
            asm.cmp_reg(T3, T2);
            asm.b_cond_label(Cond::Hi, slow);
            // Fast path: bump and return heap_cur
            asm.str_base(T3, T0, 8);
            if is_library {
                asm.ldr_base(T4, T0, DATA_OFF_HEAP_USED);
                asm.add_reg(T4, T4, 0);
                asm.str_base(T4, T0, DATA_OFF_HEAP_USED);
            }
            asm.mov_reg(0, T1);
            if has_thunks || has_mut_ops {
                emit_update_heap_bounds_arm(asm);
            }
            asm.ldp_fp_lr_post();
            asm.ret();

            asm.bind(slow);
            // total = size + 32 (unsigned overflow guard); chunk = max(total, 16MB)
            let overflow = asm.new_label();
            asm.add_imm12(T2, 0, 32);
            asm.cmp_reg(T2, 0);
            asm.b_cond_label(Cond::Cc, overflow);
            asm.mov_imm64(T3, 16 * 1024 * 1024);
            asm.cmp_reg(T2, T3);
            asm.csel(1, T2, T3, Cond::Hi); // x1 = len
            asm.str_sp_off(1, 8); // save chunk at [sp, #8]
            asm.mov_imm64(0, 0); // addr = NULL
            asm.mov_imm64(2, 3); // PROT_READ | PROT_WRITE
            match os {
                NativeOsKind::Darwin => {
                    asm.mov_imm64(3, 0x1002); // MAP_PRIVATE | MAP_ANON
                    asm.mov_imm64(4, u64::MAX); // fd = -1
                    asm.mov_imm64(5, 0);
                    asm.bl_sym("_mmap");
                }
                NativeOsKind::LinuxGnu
                | NativeOsKind::LinuxMusl
                | NativeOsKind::WindowsGnu
                | NativeOsKind::WindowsMsvc => {
                    asm.mov_imm64(3, 0x22); // MAP_PRIVATE | MAP_ANONYMOUS
                    asm.mov_imm64(4, u64::MAX);
                    asm.mov_imm64(5, 0);
                    asm.mov_imm64(8, 222); // __NR_mmap
                    asm.svc(0);
                }
            }
            asm.adrp_add(T0, RelocTarget::Data(0));
            asm.ldr_base(T1, T0, DATA_OFF_ARENA_HEAD); // old_head
            let no_old_head = asm.new_label();
            asm.cbz_label(T1, no_old_head);
            asm.ldr_base(T4, T0, DATA_OFF_HEAP_CUR);
            asm.str_base(T4, T1, 16); // [old_head + 16] = used_end
            asm.bind(no_old_head);

            asm.ldr_sp_off(T2, 0); // size
            asm.ldr_sp_off(T3, 8); // chunk
            asm.str_base(T1, 0, 0); // [new_arena + 0] = prev_arena
            asm.str_base(T3, 0, 8); // [new_arena + 8] = arena_bytes
            asm.mov_imm64(T4, 0);
            asm.str_base(T4, 0, 16); // [new_arena + 16] = used_end
            asm.str_base(T4, 0, 24); // [new_arena + 24] = reserved

            asm.str_base(0, T0, DATA_OFF_ARENA_HEAD);
            asm.ldr_base(T1, T0, DATA_OFF_HEAP_BASE);
            let has_base = asm.new_label();
            asm.cbnz_label(T1, has_base);
            asm.str_base(0, T0, DATA_OFF_HEAP_BASE);
            asm.bind(has_base);

            asm.add_reg(T5, 0, T3); // new_arena + chunk
            asm.str_base(T5, T0, DATA_OFF_HEAP_END);
            asm.add_imm12(0, 0, 32); // returned ptr = new_arena + 32
            asm.add_reg(T4, 0, T2); // new_arena + 32 + size
            asm.str_base(T4, T0, DATA_OFF_HEAP_CUR);
            if is_library {
                asm.ldr_base(T4, T0, DATA_OFF_HEAP_USED);
                asm.add_reg(T4, T4, T2);
                asm.str_base(T4, T0, DATA_OFF_HEAP_USED);
            }
            if has_thunks || has_mut_ops {
                emit_update_heap_bounds_arm(asm);
            }
            asm.ldp_fp_lr_post();
            asm.ret();

            asm.bind(overflow);
            asm.mov_imm64(0, 0);
            asm.ldp_fp_lr_post();
            asm.ret();
        }
    }

    // 2. __mimoid_is_string(val: x0) -> x0 (1 or 0)
    symbols.push(NativeSymbol {
        name: "__mimoid_is_string".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let not_str = asm.new_label();
    asm.cbz_label(0, not_str);
    asm.mov_imm64(T0, 7);
    asm.and_reg(T1, 0, T0);
    asm.cbnz_label(T1, not_str);

    let check_tag = asm.new_label();
    if !rodata.bytes.is_empty() {
        asm.adrp_add(T0, RelocTarget::Rodata(0));
        asm.mov_imm64(T1, rodata.bytes.len().saturating_sub(12) as u64);
        asm.add_reg(T1, T0, T1);
        asm.cmp_reg(0, T0);
        let try_heap = asm.new_label();
        asm.b_cond_label(Cond::Lt, try_heap);
        asm.cmp_reg(0, T1);
        asm.b_cond_label(Cond::Ls, check_tag);
        asm.bind(try_heap);
    }
    if as_exe {
        asm.adrp_add(T0, RelocTarget::Data(0));
        asm.ldr_base(T1, T0, DATA_OFF_ARENA_HEAD); // head
        asm.mov_reg(T2, T1); // cur = head
        let arena_loop = asm.new_label();
        let arena_next = asm.new_label();
        let use_used_end = asm.new_label();
        let have_end = asm.new_label();
        asm.bind(arena_loop);
        asm.cbz_label(T2, not_str);
        // start = cur + 32
        asm.add_imm12(T3, T2, 32);
        // end = (cur == head) ? DATA_OFF_HEAP_CUR : [cur + 16]
        asm.cmp_reg(T2, T1);
        asm.b_cond_label(Cond::Ne, use_used_end);
        asm.ldr_base(T4, T0, DATA_OFF_HEAP_CUR);
        asm.b_label(have_end);
        asm.bind(use_used_end);
        asm.ldr_base(T4, T2, 16);
        asm.bind(have_end);
        // end >= start && (end - start) >= 16 && val >= start && (val - start) <= (end - start - 16)
        asm.cmp_reg(T4, T3);
        asm.b_cond_label(Cond::Cc, arena_next);
        asm.sub_reg(T4, T4, T3);
        asm.mov_imm64(T5, 16);
        asm.cmp_reg(T4, T5);
        asm.b_cond_label(Cond::Cc, arena_next);
        asm.cmp_reg(0, T3);
        asm.b_cond_label(Cond::Cc, arena_next);
        asm.sub_reg(T4, T4, T5);
        asm.sub_reg(T6, 0, T3);
        asm.cmp_reg(T6, T4);
        asm.b_cond_label(Cond::Ls, check_tag);
        asm.bind(arena_next);
        asm.ldr_base(T2, T2, 0); // cur = [cur + 0]
        asm.b_label(arena_loop);
    } else {
        // In Obj mode external heap pointers came from calloc; avoid guessing unknown arbitrary ints.
        asm.mov_imm64(T0, 0x10000);
        asm.cmp_reg(0, T0);
        asm.b_cond_label(Cond::Lt, not_str);
    }
    asm.bind(check_tag);
    asm.ldrw_base(T0, 0, 4);
    asm.mov_imm64(T1, u64::from(TAG_STRING));
    asm.cmp_reg(T0, T1);
    asm.cset(0, Cond::Eq);
    asm.ret();
    asm.bind(not_str);
    asm.mov_imm64(0, 0);
    asm.ret();

    if let Some((state, settings)) = cycle {
        symbols.push(NativeSymbol {
            name: CYCLE_NEW_SYM.to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        cycles::emit_routine(asm, &new_candidate_routine(&settings), state, os);
        push_rt(symbols, CYCLE_COLLECT_SYM, asm.pos());
        cycles::emit_routine(asm, &collect_routine(&settings), state, os);
        if settings.check {
            push_rt(symbols, CYCLE_STATE_SYM, asm.pos());
            asm.adrp_add(0, RelocTarget::Data(state));
            asm.ret();
        }
    } else if is_library && opts.reclaims_cycles() {
        // No candidate, no cycle: the public function has nothing to do.
        push_rt(symbols, CYCLE_COLLECT_SYM, asm.pos());
        asm.ret();
    }

    // 3. __mimoid_drop_reuse(src: x0) -> x0
    symbols.push(NativeSymbol {
        name: "__mimoid_drop_reuse".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let ret_zero = asm.new_label();
    asm.cbz_label(0, ret_zero);
    if is_mt {
        let reuse_cas = asm.new_label();
        asm.bind(reuse_cas);
        asm.ldaxrw(T0, 0);
        asm.cmp_imm12(T0, 1);
        let not_one = asm.new_label();
        asm.b_cond_label(Cond::Ne, not_one);
        asm.ret();
        asm.bind(not_one);
        asm.cmp_imm12(T0, 0);
        asm.b_cond_label(Cond::Le, ret_zero);
        asm.mov_imm64(T1, i32::MAX as u64);
        asm.cmp_reg(T0, T1);
        asm.b_cond_label(Cond::Eq, ret_zero);
        asm.mov_imm64(T2, 1);
        asm.sub_reg(T1, T0, T2);
        asm.stlxrw(T2, T1, 0);
        asm.cbnz_label(T2, reuse_cas);
        asm.bind(ret_zero);
        asm.mov_imm64(0, 0);
        asm.ret();
    } else {
        asm.ldrw_base(T0, 0, 0); // rc
        asm.cmp_imm12(T0, 1);
        let not_one = asm.new_label();
        asm.b_cond_label(Cond::Ne, not_one);
        asm.ret();
        asm.bind(not_one);
        asm.mov_imm64(T1, i32::MAX as u64);
        asm.cmp_reg(T0, T1);
        asm.b_cond_label(Cond::Eq, ret_zero);
        asm.mov_imm64(T2, 1);
        asm.sub_reg(T0, T0, T2);
        asm.strw_base(T0, 0, 0);
        asm.bind(ret_zero);
        asm.mov_imm64(0, 0);
        asm.ret();
    }

    // 3b. __mimoid_dup(src: x0)
    push_rt(symbols, "__mimoid_dup", asm.pos());
    let dup_done = asm.new_label();
    asm.cmp_imm12(0, 0xFFF);
    asm.b_cond_label(Cond::Le, dup_done);
    asm.mov_imm64(T0, 7);
    asm.and_reg(T1, 0, T0);
    asm.cbnz_label(T1, dup_done);
    if is_mt {
        let dup_cas = asm.new_label();
        asm.bind(dup_cas);
        asm.ldaxrw(T0, 0);
        asm.cmp_imm12(T0, 0);
        asm.b_cond_label(Cond::Le, dup_done);
        asm.mov_imm64(T1, i32::MAX as u64);
        asm.cmp_reg(T0, T1);
        asm.b_cond_label(Cond::Eq, dup_done);
        asm.add_imm12(T1, T0, 1);
        asm.stlxrw(T2, T1, 0);
        asm.cbnz_label(T2, dup_cas);
        asm.bind(dup_done);
        asm.ret();
    } else {
        asm.ldrsw_base(T0, 0, 0);
        if cycle.is_some() {
            // The count of a candidate is negative (ADR 0209).
            asm.cbz_label(T0, dup_done);
        } else {
            asm.cmp_imm12(T0, 0);
            asm.b_cond_label(Cond::Le, dup_done);
        }
        asm.mov_imm64(T1, i32::MAX as u64);
        asm.cmp_reg(T0, T1);
        asm.b_cond_label(Cond::Eq, dup_done);
        asm.add_imm12(T0, T0, 1);
        asm.strw_base(T0, 0, 0);
        asm.bind(dup_done);
        asm.ret();
    }

    // Prototype D: gives the captures of the closure x0 to the caller and releases x0.
    if closures_consume() && !adapter_funcs.is_empty() {
        symbols.push(NativeSymbol {
            name: "__mimoid_closure_open".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        let shared = asm.new_label();
        let next = asm.new_label();
        let done = asm.new_label();
        if is_mt {
            asm.ldarw(T0, 0);
        } else {
            asm.ldrw_base(T0, 0, 0);
        }
        asm.cmp_imm12(T0, 1);
        asm.b_cond_label(Cond::Ne, shared);
        if as_exe {
            // A direct executable never reclaims cells, and has no `__mimoid_free_cell`.
            asm.ret();
        } else {
            asm.b_sym("__mimoid_free_cell");
        }
        asm.bind(shared);
        asm.stp_fp_lr_pre();
        asm.sub_sp_imm(32);
        asm.str_sp_off(0, 16);
        asm.str_sp_off(19, 0);
        asm.str_sp_off(20, 8);
        asm.ldrw_base(20, 0, 8);
        asm.add_imm12(19, 0, 32);
        asm.bind(next);
        asm.cbz_label(20, done);
        asm.ldr_base(0, 19, 0);
        asm.add_imm12(19, 19, 8);
        asm.sub_imm12(20, 20, 1);
        asm.bl_sym("__mimoid_dup");
        asm.b_label(next);
        asm.bind(done);
        // Not a decrement: the closure may be a candidate of the cycle collector (ADR 0209), or
        // another thread may have let go of it since the load of the count.
        asm.ldr_sp_off(0, 16);
        asm.bl_sym("__mimoid_drop");
        asm.ldr_sp_off(19, 0);
        asm.ldr_sp_off(20, 8);
        asm.ldp_fp_lr_post();
        asm.ret();
    }

    // Prototype C: drops the captures of the thunk x0 and clears their slots.
    if has_thunks {
        symbols.push(NativeSymbol {
            name: "__mimoid_thunk_take".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.stp_fp_lr_pre();
        asm.sub_sp_imm(32);
        asm.str_sp_off(19, 0);
        asm.str_sp_off(20, 8);
        asm.ldrw_base(20, 0, 12);
        // Bit 30 of the metadata: the captures are gone, so an exception has to be kept.
        asm.mov_imm64(T0, 0x8000_0000);
        asm.and_reg(T0, 20, T0);
        asm.mov_imm64(T1, 0x4000_0000);
        asm.add_reg(T0, T0, T1);
        asm.strw_base(T0, 0, 12);
        asm.mov_imm64(T0, 0x7FFF_FFFF);
        asm.and_reg(20, 20, T0);
        asm.add_imm12(19, 0, 24);
        let next = asm.new_label();
        let done = asm.new_label();
        asm.bind(next);
        asm.cbz_label(20, done);
        asm.ldr_base(0, 19, 0);
        asm.mov_imm64(T0, 0);
        asm.str_base(T0, 19, 0);
        asm.add_imm12(19, 19, 8);
        asm.sub_imm12(20, 20, 1);
        asm.bl_sym("__mimoid_drop");
        asm.b_label(next);
        asm.bind(done);
        asm.ldr_sp_off(19, 0);
        asm.ldr_sp_off(20, 8);
        asm.ldp_fp_lr_post();
        asm.ret();
    }

    // 3c. __mimoid_drop(src: x0)
    push_rt(symbols, "__mimoid_drop", asm.pos());
    let drop_done = asm.new_label();
    let candidate = cycle.map(|(_, settings)| (asm.new_label(), settings));
    asm.cmp_imm12(0, 0xFFF);
    asm.b_cond_label(Cond::Le, drop_done);
    asm.mov_imm64(T0, 7);
    asm.and_reg(T1, 0, T0);
    asm.cbnz_label(T1, drop_done);
    if is_mt {
        let drop_cas = asm.new_label();
        asm.bind(drop_cas);
        asm.ldaxrw(T0, 0);
        asm.cmp_imm12(T0, 0);
        asm.b_cond_label(Cond::Le, drop_done);
        asm.mov_imm64(T1, i32::MAX as u64);
        asm.cmp_reg(T0, T1);
        asm.b_cond_label(Cond::Eq, drop_done);
        asm.mov_imm64(T2, 1);
        asm.sub_reg(T1, T0, T2);
        asm.stlxrw(T2, T1, 0);
        asm.cbnz_label(T2, drop_cas);
        // Only the unique thread that decremented rc from 1 to 0 proceeds to free.
        asm.cbnz_label(T1, drop_done);
    } else {
        asm.ldrsw_base(T0, 0, 0);
        asm.cmp_imm12(T0, 0);
        asm.b_cond_label(Cond::Le, candidate.map_or(drop_done, |(l, _)| l));
        asm.mov_imm64(T1, i32::MAX as u64);
        asm.cmp_reg(T0, T1);
        asm.b_cond_label(Cond::Eq, drop_done);
        asm.mov_imm64(T1, 1);
        asm.sub_reg(T0, T0, T1);
        asm.strw_base(T0, 0, 0);
        asm.cbnz_label(T0, drop_done);
    }

    if !as_exe {
        emit_drop_reclaim_arm(asm, is_mt, has_mut_ops, cycle.map(|(_, settings)| settings));
        symbols.push(NativeSymbol {
            name: "__mimoid_free_cell".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        if is_freelist_lib {
            asm.sub_imm12(T0, 0, 16);
            asm.ldr_base(T1, T0, 8);
            asm.ldr_base(T3, T0, 0);
            asm.mov_imm64(T2, NATIVE_ALLOC_COOKIE);
            asm.cmp_reg(T1, T2);
            let check_mmap_cookie = asm.new_label();
            asm.b_cond_label(Cond::Ne, check_mmap_cookie);

            // Freelist block: saturate-sub DATA_OFF_HEAP_USED and push onto bin
            if is_mt {
                emit_heap_lock_arm(asm, T2, T6, T4, T5);
            }
            asm.adrp_add(T2, RelocTarget::Data(0));
            asm.ldr_base(T4, T2, DATA_OFF_HEAP_USED);
            asm.cmp_reg(T4, T3);
            let zero_used_fl = asm.new_label();
            let store_used_fl = asm.new_label();
            asm.b_cond_label(Cond::Cc, zero_used_fl);
            asm.sub_reg(T4, T4, T3);
            asm.b_label(store_used_fl);
            asm.bind(zero_used_fl);
            asm.mov_imm64(T4, 0);
            asm.bind(store_used_fl);
            asm.str_base(T4, T2, DATA_OFF_HEAP_USED);

            let drop_bin_done = asm.new_label();
            for (idx, &bsz) in NATIVE_FREELIST_BIN_SIZES.iter().enumerate() {
                if idx == NATIVE_FREELIST_BIN_SIZES.len() - 1 {
                    asm.mov_imm64(T4, idx as u64);
                    asm.b_label(drop_bin_done);
                } else {
                    let next_bin = asm.new_label();
                    asm.cmp_imm12(T3, bsz as u32);
                    asm.b_cond_label(Cond::Hi, next_bin);
                    asm.mov_imm64(T4, idx as u64);
                    asm.b_label(drop_bin_done);
                    asm.bind(next_bin);
                }
            }
            asm.bind(drop_bin_done);
            asm.lsl_imm(T4, T4, 3);
            asm.add_reg(T4, T2, T4);
            asm.ldr_base(T5, T4, DATA_OFF_FREELIST_BINS);
            asm.str_base(T5, 0, 0);
            asm.str_base(0, T4, DATA_OFF_FREELIST_BINS);
            if is_mt {
                emit_heap_unlock_arm(asm, T2, T6, T4);
            }
            asm.ret();

            // Dedicated mmap block: saturate-sub DATA_OFF_HEAP_USED and __NR_munmap(raw_ptr, mapped_bytes)
            asm.bind(check_mmap_cookie);
            let not_span = asm.new_label();
            asm.mov_imm64(T2, NATIVE_ALLOC_COOKIE_SPAN);
            asm.cmp_reg(T1, T2);
            asm.b_cond_label(Cond::Ne, not_span);
            emit_span_free_arm(asm, is_mt, is_darwin_lib);
            asm.bind(not_span);
            asm.mov_imm64(T2, NATIVE_ALLOC_COOKIE_MMAP);
            asm.cmp_reg(T1, T2);
            asm.b_cond_label(Cond::Ne, drop_done);
            if is_mt {
                emit_heap_lock_arm(asm, T2, T6, T4, T5);
            }
            asm.adrp_add(T2, RelocTarget::Data(0));
            asm.ldr_base(T4, T2, DATA_OFF_HEAP_USED);
            asm.cmp_reg(T4, T3);
            let zero_used_mm = asm.new_label();
            let store_used_mm = asm.new_label();
            asm.b_cond_label(Cond::Cc, zero_used_mm);
            asm.sub_reg(T4, T4, T3);
            asm.b_label(store_used_mm);
            asm.bind(zero_used_mm);
            asm.mov_imm64(T4, 0);
            asm.bind(store_used_mm);
            asm.str_base(T4, T2, DATA_OFF_HEAP_USED);
            asm.sub_imm12(T0, T0, 16);
            emit_unlink_arm(asm, T0, 0, 8, DATA_OFF_BIG_HEAD);
            if is_mt {
                emit_heap_unlock_arm(asm, T2, T6, T4);
            }
            asm.mov_reg(0, T0);
            asm.mov_reg(1, T3);
            if is_darwin_lib {
                asm.b_sym("_munmap");
            } else {
                asm.mov_imm64(8, 215); // __NR_munmap
                asm.svc(0);
                asm.ret();
            }
        } else {
            let free_sym = match os {
                NativeOsKind::Darwin => "_free",
                NativeOsKind::LinuxGnu
                | NativeOsKind::LinuxMusl
                | NativeOsKind::WindowsGnu
                | NativeOsKind::WindowsMsvc => "free",
            };
            if is_library {
                asm.sub_imm12(T0, 0, 16);
                asm.ldr_base(T1, T0, 8);
                asm.mov_imm64(T2, NATIVE_ALLOC_COOKIE);
                asm.cmp_reg(T1, T2);
                let plain_free = asm.new_label();
                asm.b_cond_label(Cond::Ne, plain_free);
                asm.ldr_base(T1, T0, 0);
                asm.adrp_add(T2, RelocTarget::Data(0));
                asm.ldr_base(T3, T2, DATA_OFF_HEAP_USED);
                asm.cmp_reg(T3, T1);
                let zero_used = asm.new_label();
                let store_used = asm.new_label();
                asm.b_cond_label(Cond::Cc, zero_used);
                asm.sub_reg(T3, T3, T1);
                asm.b_label(store_used);
                asm.bind(zero_used);
                asm.mov_imm64(T3, 0);
                asm.bind(store_used);
                asm.str_base(T3, T2, DATA_OFF_HEAP_USED);
                asm.mov_reg(0, T0);
                asm.bind(plain_free);
            }
            asm.b_sym(free_sym);
        }
    }
    asm.bind(drop_done);
    asm.ret();
    if let Some((candidate, settings)) = candidate {
        // Apart from the path of ordinary cells (ADR 0209 I5).
        asm.bind(candidate);
        emit_candidate_dec_arm(asm, settings, drop_done);
        asm.b_label(drop_done);
    }

    // 4. __mimoid_str_eq(lhs: x0, rhs: x1) -> x0
    symbols.push(NativeSymbol {
        name: "__mimoid_str_eq".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.cmp_reg(0, 1);
    let eq_true = asm.new_label();
    let eq_false = asm.new_label();
    asm.b_cond_label(Cond::Eq, eq_true);
    asm.cbz_label(0, eq_false);
    asm.cbz_label(1, eq_false);
    asm.ldrw_base(T0, 0, 8); // len1
    asm.ldrw_base(T1, 1, 8); // len2
    asm.cmp_reg(T0, T1);
    asm.b_cond_label(Cond::Ne, eq_false);
    asm.add_imm12(T2, 0, 16);
    asm.add_imm12(T3, 1, 16);
    asm.mov_imm64(T4, 0); // i
    let eq_loop = asm.new_label();
    asm.bind(eq_loop);
    asm.cmp_reg(T4, T0);
    asm.b_cond_label(Cond::Ge, eq_true);
    asm.ldrb_reg(T5, T2, T4);
    asm.ldrb_reg(T6, T3, T4);
    asm.cmp_reg(T5, T6);
    asm.b_cond_label(Cond::Ne, eq_false);
    asm.add_imm12(T4, T4, 1);
    asm.b_label(eq_loop);
    asm.bind(eq_true);
    asm.mov_imm64(0, 1);
    asm.ret();
    asm.bind(eq_false);
    asm.mov_imm64(0, 0);
    asm.ret();

    // 5. __mimoid_append(lhs: x0, rhs: x1) -> x0
    if list_helpers.append {
        symbols.push(NativeSymbol {
            name: "__mimoid_append".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.stp_fp_lr_pre();
        asm.sub_sp_imm(48);
        let lp_non_zero = asm.new_label();
        asm.cbnz_label(0, lp_non_zero);
        // The result is rhs itself: count its reference (ADR 0195).
        asm.mov_reg(0, 1);
        asm.bl_sym("__mimoid_dup");
        asm.ldp_fp_lr_post();
        asm.ret();
        asm.bind(lp_non_zero);
        asm.str_sp_off(0, 0); // lhs
        asm.str_sp_off(1, 8); // rhs
        asm.ldrw_base(T0, 0, 4); // tag
        asm.mov_imm64(T1, u64::from(TAG_STRING));
        asm.cmp_reg(T0, T1);
        let list_append = asm.new_label();
        asm.b_cond_label(Cond::Ne, list_append);
        // String append
        asm.ldrw_base(T0, 0, 8); // len1
        asm.str_sp_off(T0, 16);
        let r_non_zero = asm.new_label();
        let r_len_done = asm.new_label();
        asm.cbnz_label(1, r_non_zero);
        asm.mov_imm64(T1, 0);
        asm.b_label(r_len_done);
        asm.bind(r_non_zero);
        asm.ldrw_base(T1, 1, 8);
        asm.bind(r_len_done);
        asm.str_sp_off(T1, 24); // len2
        asm.add_reg(0, T0, T1);
        asm.add_imm12(0, 0, 16);
        asm.bl_sym("__mimoid_alloc");
        asm.mov_imm64(T0, 1);
        asm.strw_base(T0, 0, 0);
        asm.mov_imm64(T0, u64::from(TAG_STRING));
        asm.strw_base(T0, 0, 4);
        asm.ldr_sp_off(T1, 16); // len1
        asm.ldr_sp_off(T2, 24); // len2
        asm.add_reg(T3, T1, T2);
        asm.strw_base(T3, 0, 8);
        // Copy lhs bytes
        asm.ldr_sp_off(T3, 0);
        asm.add_imm12(T3, T3, 16);
        asm.add_imm12(T4, 0, 16);
        asm.mov_imm64(T5, 0);
        let cp1 = asm.new_label();
        let cp1_done = asm.new_label();
        asm.bind(cp1);
        asm.cmp_reg(T5, T1);
        asm.b_cond_label(Cond::Ge, cp1_done);
        asm.ldrb_reg(T6, T3, T5);
        asm.strb_reg(T6, T4, T5);
        asm.add_imm12(T5, T5, 1);
        asm.b_label(cp1);
        asm.bind(cp1_done);
        // Copy rhs bytes
        asm.ldr_sp_off(T3, 8);
        let cp2_done = asm.new_label();
        asm.cbz_label(T3, cp2_done);
        asm.add_imm12(T3, T3, 16);
        asm.add_reg(T4, T4, T1);
        asm.mov_imm64(T5, 0);
        let cp2 = asm.new_label();
        asm.bind(cp2);
        asm.cmp_reg(T5, T2);
        asm.b_cond_label(Cond::Ge, cp2_done);
        asm.ldrb_reg(T6, T3, T5);
        asm.strb_reg(T6, T4, T5);
        asm.add_imm12(T5, T5, 1);
        asm.b_label(cp2);
        asm.bind(cp2_done);
        asm.ldp_fp_lr_post();
        asm.ret();

        // List append
        asm.bind(list_append);
        let is_nil = asm.new_label();
        asm.cbz_label(T0, is_nil);
        asm.mov_imm64(0, 32);
        asm.bl_sym("__mimoid_alloc");
        asm.str_sp_off(0, 32); // out node
        asm.mov_imm64(T0, 1);
        asm.strw_base(T0, 0, 0);
        asm.strw_base(T0, 0, 4); // tag = 1
        asm.mov_imm64(T0, 2);
        asm.strw_base(T0, 0, 8); // arity = 2
        asm.ldr_sp_off(T1, 0); // lhs
        // ptr_mask = lhs ptr_mask | 2: the head keeps the lhs bit, the tail is traced (ADR 0195).
        asm.ldrw_base(T3, T1, 12);
        asm.mov_imm64(T4, 2);
        asm.orr_reg(T4, T3, T4);
        asm.strw_base(T4, 0, 12);
        asm.ldr_base(T2, T1, 16); // hd
        asm.str_base(T2, 0, 16);
        // The copied head gains a reference when the lhs ptr_mask traces slot 0 (ADR 0195).
        let hd_raw = asm.new_label();
        asm.mov_imm64(T4, 1);
        asm.and_reg(T4, T3, T4);
        asm.cbz_label(T4, hd_raw);
        asm.mov_reg(0, T2);
        asm.bl_sym("__mimoid_dup");
        asm.bind(hd_raw);
        asm.ldr_sp_off(T1, 0); // lhs
        asm.ldr_base(0, T1, 24); // tl
        asm.ldr_sp_off(1, 8); // rhs
        asm.bl_sym("__mimoid_append");
        asm.ldr_sp_off(T1, 32);
        asm.str_base(0, T1, 24);
        asm.mov_reg(0, T1);
        asm.ldp_fp_lr_post();
        asm.ret();
        asm.bind(is_nil);
        // The result is rhs itself: count its reference (ADR 0195).
        asm.ldr_sp_off(0, 8);
        asm.bl_sym("__mimoid_dup");
        asm.ldr_sp_off(0, 8);
        asm.ldp_fp_lr_post();
        asm.ret();
    }

    // 6. __mimoid_apply1(clo: x0, arg: x1) -> x0
    symbols.push(NativeSymbol {
        name: "__mimoid_apply1".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(48);
    let clo_ok = asm.new_label();
    asm.cbnz_label(0, clo_ok);
    asm.mov_imm64(0, 0);
    asm.ldp_fp_lr_post();
    asm.ret();
    asm.bind(clo_ok);
    if has_thunks {
        asm.mov_imm64(T0, 0);
        asm.str_sp_off(T0, 40);
        asm.ldrw_base(T0, 0, 4);
        asm.mov_imm64(T1, u64::from(TAG_THUNK));
        asm.cmp_reg(T0, T1);
        let not_thunk = asm.new_label();
        asm.b_cond_label(Cond::Ne, not_thunk);
        asm.str_sp_off(1, 8);
        if closures_consume() {
            asm.str_sp_off(0, 0);
            asm.bl_sym("__mimoid_force");
            asm.str_sp_off(0, 16);
            asm.ldr_sp_off(0, 0);
            asm.bl_sym("__mimoid_drop");
            asm.ldr_sp_off(0, 16);
        } else {
            asm.bl_sym("__mimoid_force");
            asm.str_sp_off(0, 40);
        }
        asm.ldr_sp_off(1, 8);
        asm.cbnz_label(0, not_thunk);
        asm.mov_imm64(0, 0);
        asm.ldp_fp_lr_post();
        asm.ret();
        asm.bind(not_thunk);
    }
    asm.ldrw_base(T0, 0, 8); // cap_count
    asm.ldrw_base(T1, 0, 12); // total_arity | (is_tramp_k << 31)
    asm.mov_imm64(T3, 0x7FFF_FFFF);
    asm.and_reg(T1, T1, T3);
    asm.add_imm12(T2, T0, 1);
    asm.cmp_reg(T2, T1);
    let partial = asm.new_label();
    asm.b_cond_label(Cond::Lt, partial);
    // Direct call to adapter_ptr(clo: x0, arg: x1) from [clo + 16]
    if has_thunks {
        let tail_dispatch = asm.new_label();
        asm.ldr_sp_off(T0, 40);
        asm.cbz_label(T0, tail_dispatch);
        asm.ldr_base(T1, 0, 16);
        asm.blr_reg(T1);
        asm.str_sp_off(0, 24);
        asm.ldr_sp_off(0, 40);
        asm.bl_sym("__mimoid_drop");
        asm.ldr_sp_off(0, 24);
        asm.ldp_fp_lr_post();
        asm.ret();
        asm.bind(tail_dispatch);
    }
    asm.ldr_base(T1, 0, 16);
    asm.ldp_fp_lr_post();
    asm.br_reg(T1);
    asm.bind(partial);
    asm.str_sp_off(0, 0);
    asm.str_sp_off(1, 8);
    asm.str_sp_off(T0, 16); // cap_count
    asm.lsl_imm(0, T2, 3);
    asm.add_imm12(0, 0, 32);
    asm.bl_sym("__mimoid_alloc_uninit");
    asm.str_sp_off(0, 24); // new_clo
    asm.mov_imm64(T0, 1);
    asm.strw_base(T0, 0, 0);
    asm.mov_imm64(T0, u64::from(TAG_CLOSURE));
    asm.strw_base(T0, 0, 4);
    asm.ldr_sp_off(T1, 16); // old cap_count
    asm.add_imm12(T2, T1, 1);
    asm.strw_base(T2, 0, 8);
    asm.ldr_sp_off(T3, 0); // old clo
    asm.ldrw_base(T4, T3, 12);
    asm.strw_base(T4, 0, 12);
    asm.ldr_base(T4, T3, 16);
    asm.str_base(T4, 0, 16);
    asm.ldr_base(T4, T3, 24);
    asm.str_base(T4, 0, 24);
    // copy caps and dup each
    asm.mov_imm64(T4, 0);
    asm.str_sp_off(T4, 32); // idx
    let cpy = asm.new_label();
    let cpy_done = asm.new_label();
    asm.bind(cpy);
    asm.ldr_sp_off(T4, 32);
    asm.ldr_sp_off(T1, 16);
    asm.cmp_reg(T4, T1);
    asm.b_cond_label(Cond::Ge, cpy_done);
    asm.ldr_sp_off(T3, 0); // old clo
    asm.ldr_sp_off(T0, 24); // new_clo
    asm.lsl_imm(T5, T4, 3);
    asm.add_imm12(T5, T5, 32);
    asm.add_reg(T6, T3, T5);
    asm.ldr_base(T6, T6, 0); // load cap
    asm.add_reg(T5, T0, T5);
    asm.str_base(T6, T5, 0);
    asm.mov_reg(0, T6);
    asm.bl_sym("__mimoid_dup");
    asm.ldr_sp_off(T4, 32);
    asm.add_imm12(T4, T4, 1);
    asm.str_sp_off(T4, 32);
    asm.b_label(cpy);
    asm.bind(cpy_done);
    asm.ldr_sp_off(T0, 24); // new_clo
    asm.ldr_sp_off(T1, 16); // cap_count
    asm.lsl_imm(T5, T1, 3);
    asm.add_imm12(T5, T5, 32);
    asm.add_reg(T5, T0, T5);
    asm.ldr_sp_off(T6, 8); // arg
    asm.str_base(T6, T5, 0);
    if closures_consume() {
        asm.ldr_sp_off(0, 0);
        asm.bl_sym("__mimoid_drop");
    } else {
        asm.mov_reg(0, T6);
        asm.bl_sym("__mimoid_dup");
    }
    if has_thunks {
        let no_forced_partial = asm.new_label();
        asm.ldr_sp_off(0, 40);
        asm.cbz_label(0, no_forced_partial);
        asm.bl_sym("__mimoid_drop");
        asm.bind(no_forced_partial);
    }
    asm.ldr_sp_off(0, 24); // return new_clo
    asm.ldp_fp_lr_post();
    asm.ret();

    if has_thunks {
        // 6a9. __mimoid_cyclic_report(cell: x0): records ERR_CYCLIC_THUNK and its origin (ADR 0161).
        symbols.push(NativeSymbol {
            name: "__mimoid_cyclic_report".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        emit_cyclic_report_arm(asm, &rodata.cyclic, os, as_exe && !is_library, user_sym);

        // 6b0. __mimoid_thunk_id(thunk_ptr: x0) -> x0 (used when rolling back pending chains on error)
        symbols.push(NativeSymbol {
            name: "__mimoid_thunk_id".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.stp_fp_lr_pre();
        asm.sub_sp_imm(16);
        asm.ldr_base(0, 0, 24);
        asm.str_sp_off(0, 0);
        asm.bl_sym("__mimoid_dup");
        asm.ldr_sp_off(0, 0);
        asm.add_sp_imm(16);
        asm.ldp_fp_lr_post();
        asm.ret();

        // Prototype C: throws the exception that the thunk x0 keeps.
        symbols.push(NativeSymbol {
            name: "__mimoid_thunk_rethrow".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.ldr_base(T1, 0, 24);
        asm.mov_imm64(T2, 0);
        asm.str_base(T2, 0, 24);
        asm.mov_imm64(T2, 0xC000_0000);
        asm.strw_base(T2, 0, 12);
        asm.adrp_add(T0, RelocTarget::Data(0));
        asm.str_base(T1, T0, DATA_OFF_EXC_VAL);
        asm.mov_imm64(T1, 1);
        asm.str_base(T1, T0, DATA_OFF_EXC_ACTIVE);
        asm.mov_imm64(0, 0);
        asm.ret();

        // 6b. __mimoid_force(val: x0) -> x0
        symbols.push(NativeSymbol {
            name: "__mimoid_force".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        let force_ret_orig = asm.new_label();
        let force_ret_dup = asm.new_label();
        asm.cmp_imm12(0, 0xFFF);
        asm.b_cond_label(Cond::Le, force_ret_orig);
        asm.mov_imm64(T0, 7);
        asm.and_reg(T1, 0, T0);
        asm.cbnz_label(T1, force_ret_orig);
        asm.ldrw_base(T1, 0, 4);
        asm.mov_imm64(T2, u64::from(TAG_THUNK));
        asm.cmp_reg(T1, T2);
        asm.b_cond_label(Cond::Ne, force_ret_dup);

        let force_loop = asm.new_label();
        let do_eval = asm.new_label();
        if is_mt {
            asm.bind(force_loop);
            asm.add_imm12(T4, 0, 8);
            asm.ldarw(T1, T4); // state (Acquire)
            asm.cmp_imm12(T1, THUNK_STATE_EVALUATED);
            let check_bh = asm.new_label();
            asm.b_cond_label(Cond::Ne, check_bh);
            asm.ldrw_base(T2, 0, 12); // meta
            asm.ldr_base(0, 0, 24); // cached_val
            asm.mov_imm64(T0, 0x8000_0000);
            asm.and_reg(T2, T2, T0); // result_traced bit
            asm.cbz_label(T2, force_ret_orig);
            asm.stp_fp_lr_pre();
            asm.sub_sp_imm(16);
            asm.str_sp_off(0, 0);
            asm.bl_sym("__mimoid_dup");
            asm.ldr_sp_off(0, 0);
            asm.ldp_fp_lr_post();
            asm.ret();

            asm.bind(check_bh);
            asm.cmp_imm12(T1, THUNK_STATE_EVALUATING);
            asm.b_cond_label(Cond::Ne, do_eval);
            asm.emit_read_thread_id(T3, os);
            asm.add_imm12(T4, 0, 16);
            asm.ldar(T5, T4); // owner_tid (Acquire)
            asm.cmp_reg(T5, T3);
            let cyclic_hit = asm.new_label();
            asm.b_cond_label(Cond::Eq, cyclic_hit);
            asm.yield_insn();
            asm.b_label(force_loop);
            asm.bind(cyclic_hit);
            emit_cyclic_report_call_arm(asm, 0);
            if opts.limits.trap_mode == TrapMode::WasmTrap {
                asm.brk();
            } else {
                asm.mov_imm64(0, 0);
                asm.ret();
            }

            asm.bind(do_eval);
            asm.add_imm12(T4, 0, 8);
            asm.ldaxrw(T1, T4);
            asm.cmp_imm12(T1, THUNK_STATE_UNFORCED);
            asm.b_cond_label(Cond::Ne, force_loop);
            asm.mov_imm64(T5, u64::from(THUNK_STATE_EVALUATING));
            asm.stlxrw(T6, T5, T4);
            asm.cbnz_label(T6, force_loop);
            asm.stp_fp_lr_pre();
            asm.sub_sp_imm(64);
            asm.str_sp_off(19, 0);
            asm.str_sp_off(20, 8);
            asm.str_sp_off(21, 16);
            asm.str_sp_off(22, 24);
            asm.mov_reg(19, 0); // x19 = thunk_ptr
            asm.ldr_base(20, 19, 16); // x20 = saved_code_ptr
            asm.ldrw_base(21, 19, 12); // x21 = saved_meta
            asm.emit_read_thread_id(T3, os);
            asm.add_imm12(T4, 19, 16);
            asm.stlr(T3, T4); // owner_tid (Release)
            asm.mov_reg(0, 19);
            asm.blr_reg(20); // direct call thunk_fn(thunk_ptr)
            asm.mov_reg(22, 0); // x22 = res
            let rollback_mt = asm.new_label();
            let have_res_mt = asm.new_label();
            if has_exceptions {
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.ldr_base(T1, T0, DATA_OFF_EXC_ACTIVE);
                asm.cbnz_label(T1, rollback_mt);
            }
            if opts.limits.trap_mode == TrapMode::StructuredError {
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.ldr_base(T1, T0, DATA_OFF_ERR);
                asm.cbnz_label(T1, rollback_mt);
            }
            // If evaluation returned another thunk (only possible when result_traced), force it to WHNF before caching.
            let cache_res = asm.new_label();
            asm.mov_imm64(T0, 0x8000_0000);
            asm.and_reg(T1, 21, T0);
            asm.cbz_label(T1, cache_res);
            asm.cmp_imm12(22, 0xFFF);
            asm.b_cond_label(Cond::Le, cache_res);
            asm.mov_imm64(T0, 7);
            asm.and_reg(T1, 22, T0);
            asm.cbnz_label(T1, cache_res);
            asm.ldrw_base(T1, 22, 4);
            asm.mov_imm64(T2, u64::from(TAG_THUNK));
            asm.cmp_reg(T1, T2);
            asm.b_cond_label(Cond::Ne, cache_res);
            asm.str_sp_off(22, 32);
            asm.mov_reg(0, 22);
            asm.bl_sym("__mimoid_force");
            asm.mov_reg(22, 0);
            asm.ldr_sp_off(0, 32);
            asm.bl_sym("__mimoid_drop");
            if has_exceptions {
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.ldr_base(T1, T0, DATA_OFF_EXC_ACTIVE);
                asm.cbnz_label(T1, rollback_mt);
            }
            if opts.limits.trap_mode == TrapMode::StructuredError {
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.ldr_base(T1, T0, DATA_OFF_ERR);
                asm.cbnz_label(T1, rollback_mt);
            }
            asm.b_label(cache_res);

            asm.bind(rollback_mt);
            asm.str_base(20, 19, 16); // restore saved_code_ptr
            asm.mov_imm64(T0, u64::from(THUNK_STATE_UNFORCED));
            asm.add_imm12(T4, 19, 8);
            asm.stlrw(T0, T4); // state = UNFORCED (Release)
            asm.mov_imm64(0, 0);
            asm.ldr_sp_off(19, 0);
            asm.ldr_sp_off(20, 8);
            asm.ldr_sp_off(21, 16);
            asm.ldr_sp_off(22, 24);
            asm.ldp_fp_lr_post();
            asm.ret();

            asm.bind(cache_res);
            // Drop all captures [19 + 24 + i*8] for i in 0..(saved_meta & 0x7FFF_FFFF).
            asm.str_sp_off(22, 32);
            asm.str_sp_off(21, 40);
            asm.mov_imm64(T0, 0x7FFF_FFFF);
            asm.and_reg(21, 21, T0); // cap_count
            asm.cbz_label(21, have_res_mt);
            asm.mov_imm64(20, 0); // i = 0
            let mt_cap_loop = asm.new_label();
            let mt_cap_next = asm.new_label();
            asm.bind(mt_cap_loop);
            asm.lsl_imm(T0, 20, 3);
            asm.add_imm12(T0, T0, 24);
            asm.add_reg(T0, 19, T0);
            asm.ldr_base(0, T0, 0);
            asm.cmp_imm12(0, 0xFFF);
            asm.b_cond_label(Cond::Le, mt_cap_next);
            asm.mov_imm64(T1, 7);
            asm.and_reg(T2, 0, T1);
            asm.cbnz_label(T2, mt_cap_next);
            asm.bl_sym("__mimoid_drop");
            asm.bind(mt_cap_next);
            asm.add_imm12(20, 20, 1);
            asm.cmp_reg(20, 21);
            asm.b_cond_label(Cond::Cc, mt_cap_loop);
            asm.bind(have_res_mt);
            asm.ldr_sp_off(22, 32);
            asm.ldr_sp_off(21, 40);
            asm.mov_imm64(T0, 0x8000_0000);
            asm.and_reg(21, 21, T0); // result_traced bit only (cap_count = 0)
            asm.str_base(22, 19, 24); // [ptr+24] = res
            asm.strw_base(21, 19, 12); // [ptr+12] = result_traced_bit
            asm.mov_imm64(T1, 0);
            asm.str_base(T1, 19, 16);
            asm.mov_imm64(T0, u64::from(THUNK_STATE_EVALUATED));
            asm.add_imm12(T4, 19, 8);
            asm.stlrw(T0, T4); // state = EVALUATED (Release)
            let skip_dup_res = asm.new_label();
            asm.cbz_label(21, skip_dup_res);
            asm.mov_reg(0, 22);
            asm.bl_sym("__mimoid_dup");
            asm.bind(skip_dup_res);
            asm.mov_reg(0, 22);
            asm.ldr_sp_off(19, 0);
            asm.ldr_sp_off(20, 8);
            asm.ldr_sp_off(21, 16);
            asm.ldr_sp_off(22, 24);
            asm.ldp_fp_lr_post();
            asm.ret();
        } else {
            // Fast path when root thunk is already evaluated or blackholed.
            asm.ldrw_base(T1, 0, 8); // state
            asm.cmp_imm12(T1, THUNK_STATE_EVALUATED);
            let root_not_eval = asm.new_label();
            asm.b_cond_label(Cond::Ne, root_not_eval);
            asm.ldrw_base(T2, 0, 12); // meta
            asm.ldr_base(0, 0, 24); // cached_val
            asm.mov_imm64(T0, 0x8000_0000);
            asm.and_reg(T2, T2, T0); // result_traced bit
            asm.cbz_label(T2, force_ret_orig);
            asm.stp_fp_lr_pre();
            asm.sub_sp_imm(16);
            asm.str_sp_off(0, 0);
            asm.bl_sym("__mimoid_dup");
            asm.ldr_sp_off(0, 0);
            asm.ldp_fp_lr_post();
            asm.ret();

            asm.bind(root_not_eval);
            asm.cmp_imm12(T1, THUNK_STATE_BLACKHOLE);
            asm.b_cond_label(Cond::Ne, do_eval);
            emit_cyclic_report_call_arm(asm, 0);
            if opts.limits.trap_mode == TrapMode::WasmTrap {
                asm.brk();
            } else {
                asm.mov_imm64(0, 0);
                asm.ret();
            }

            // Iterative pending_head + explicit ForceContFrame stack loop (root ADR 0160):
            // x19 = cur, x20 = res, x21 = cur_meta, x22 = pending_head, x23 = scratch
            // x24 = base_cont_len, x25 = cont_fn
            const FORCE_CONT_CHUNK_BYTES: u64 = 4096;
            const FORCE_CONT_CHUNK_CAP: u64 = 168;
            const FORCE_CONT_FRAME_BYTES: u64 = 24;

            asm.bind(do_eval);
            asm.stp_fp_lr_pre();
            asm.sub_sp_imm(96);
            asm.str_sp_off(19, 0);
            asm.str_sp_off(20, 8);
            asm.str_sp_off(21, 16);
            asm.str_sp_off(22, 24);
            asm.str_sp_off(23, 32);
            asm.str_sp_off(24, 40);
            asm.str_sp_off(25, 48);
            asm.mov_reg(19, 0); // cur = val
            asm.mov_imm64(22, 0); // pending_head = 0
            if has_thunk_yield {
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.ldr_base(24, T0, DATA_OFF_FORCE_CONT_LEN); // base_cont_len
            } else {
                asm.mov_imm64(24, 0);
            }

            let check_bh = asm.new_label();
            let eval_cur = asm.new_label();
            let after_thunk_returned = asm.new_label();
            let caps_dropped = asm.new_label();
            let unwind_cache = asm.new_label();
            let after_cur_evaluated = asm.new_label();
            let dispatch_after_value = asm.new_label();
            let resume_cont = asm.new_label();
            let unwind_error_cur = asm.new_label();
            let unwind_error_pending = asm.new_label();
            let err_ret_zero = asm.new_label();

            // Helper: emit push of ForceContFrame { thunk_ptr: x19, cont_fn: x25, saved_pending_head: x22 }.
            let emit_push_cont_arm = |asm: &mut ArmAsm| {
                // T1 = cont_len, T2 = 168, T3 = idx = cont_len % 168
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.ldr_base(T1, T0, DATA_OFF_FORCE_CONT_LEN);
                asm.mov_imm64(T2, FORCE_CONT_CHUNK_CAP);
                asm.udiv_reg(T3, T1, T2);
                asm.msub_reg(T3, T3, T2, T1);
                let have_chunk = asm.new_label();
                asm.cbnz_label(T3, have_chunk);
                // Allocate a 4096-byte ForceContChunk outside HEAP_USED.
                asm.str_sp_off(T3, 56);
                let have_raw = asm.new_label();
                asm.ldr_base(0, T0, DATA_OFF_FORCE_CONT_SPARE);
                asm.mov_imm64(T1, 0);
                asm.str_base(T1, T0, DATA_OFF_FORCE_CONT_SPARE);
                asm.cbnz_label(0, have_raw);
                if os == NativeOsKind::Darwin {
                    asm.mov_imm64(0, 0);
                    asm.mov_imm64(1, FORCE_CONT_CHUNK_BYTES);
                    asm.mov_imm64(2, 3); // PROT_READ | PROT_WRITE
                    asm.mov_imm64(3, 0x1002); // MAP_PRIVATE | MAP_ANON
                    asm.mov_imm64(4, u64::MAX);
                    asm.mov_imm64(5, 0);
                    asm.bl_sym("_mmap");
                    asm.mov_imm64(T0, u64::MAX);
                    asm.cmp_reg(0, T0);
                    let mmap_ok = asm.new_label();
                    asm.b_cond_label(Cond::Ne, mmap_ok);
                    asm.brk();
                    asm.bind(mmap_ok);
                } else {
                    asm.mov_imm64(0, 0);
                    asm.mov_imm64(1, FORCE_CONT_CHUNK_BYTES);
                    asm.mov_imm64(2, 3); // PROT_READ | PROT_WRITE
                    asm.mov_imm64(3, 0x22); // MAP_PRIVATE | MAP_ANONYMOUS
                    asm.mov_imm64(4, u64::MAX);
                    asm.mov_imm64(5, 0);
                    asm.mov_imm64(8, 222); // __NR_mmap
                    asm.svc(0);
                    asm.mov_imm64(T0, (-4095i64) as u64);
                    asm.cmp_reg(0, T0);
                    let mmap_ok = asm.new_label();
                    asm.b_cond_label(Cond::Cc, mmap_ok);
                    asm.brk();
                    asm.bind(mmap_ok);
                }
                asm.bind(have_raw);
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.ldr_base(T1, T0, DATA_OFF_FORCE_CONT_HEAD);
                asm.str_base(T1, 0, 0); // chunk.prev_chunk = head
                asm.mov_imm64(T2, FORCE_CONT_CHUNK_CAP);
                asm.str_base(T2, 0, 8); // chunk.capacity = 168
                asm.str_base(0, T0, DATA_OFF_FORCE_CONT_HEAD);
                asm.ldr_sp_off(T3, 56);
                asm.bind(have_chunk);
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.ldr_base(T1, T0, DATA_OFF_FORCE_CONT_HEAD);
                asm.mov_imm64(T2, FORCE_CONT_FRAME_BYTES);
                asm.mul_reg(T3, T3, T2);
                asm.add_imm12(T3, T3, 16);
                asm.add_reg(T1, T1, T3); // frame_addr
                asm.str_base(19, T1, 0); // thunk_ptr
                asm.str_base(25, T1, 8); // cont_fn
                asm.str_base(22, T1, 16); // saved_pending_head
                asm.ldr_base(T2, T0, DATA_OFF_FORCE_CONT_LEN);
                asm.add_imm12(T2, T2, 1);
                asm.str_base(T2, T0, DATA_OFF_FORCE_CONT_LEN);
            };

            // Helper: emit pop of ForceContFrame into x19 = thunk_ptr, x25 = cont_fn, x22 = saved_pending_head.
            let emit_pop_cont_arm = |asm: &mut ArmAsm| {
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.ldr_base(T1, T0, DATA_OFF_FORCE_CONT_LEN);
                asm.sub_imm12(T1, T1, 1);
                asm.str_base(T1, T0, DATA_OFF_FORCE_CONT_LEN);
                asm.mov_imm64(T2, FORCE_CONT_CHUNK_CAP);
                asm.udiv_reg(T3, T1, T2);
                asm.msub_reg(T3, T3, T2, T1); // idx = new_len % 168
                asm.ldr_base(T1, T0, DATA_OFF_FORCE_CONT_HEAD);
                asm.mov_imm64(T2, FORCE_CONT_FRAME_BYTES);
                asm.mul_reg(T2, T3, T2);
                asm.add_imm12(T2, T2, 16);
                asm.add_reg(T2, T1, T2); // frame_addr
                asm.ldr_base(19, T2, 0); // thunk_ptr
                asm.ldr_base(25, T2, 8); // cont_fn
                asm.ldr_base(22, T2, 16); // saved_pending_head
                let pop_done = asm.new_label();
                asm.cbnz_label(T3, pop_done);
                // Unlink the empty ForceContChunk. One empty chunk stays for the next push (ADR 0222).
                asm.ldr_base(T2, T1, 0); // prev_chunk
                asm.str_base(T2, T0, DATA_OFF_FORCE_CONT_HEAD);
                let keep_spare = asm.new_label();
                let give_back = asm.new_label();
                asm.ldr_base(T2, T0, DATA_OFF_FORCE_CONT_SPARE);
                asm.cbz_label(T2, keep_spare);
                asm.b_label(give_back);
                asm.bind(keep_spare);
                asm.str_base(T1, T0, DATA_OFF_FORCE_CONT_SPARE);
                asm.b_label(pop_done);
                asm.bind(give_back);
                asm.mov_reg(0, T1);
                asm.mov_imm64(1, FORCE_CONT_CHUNK_BYTES);
                if os == NativeOsKind::Darwin {
                    asm.bl_sym("_munmap");
                } else {
                    asm.mov_imm64(8, 215); // __NR_munmap
                    asm.svc(0);
                }
                asm.bind(pop_done);
            };

            let emit_check_yield_arm = |asm: &mut ArmAsm, on_yield_label: usize| {
                if has_thunk_yield {
                    let no_yield = asm.new_label();
                    asm.adrp_add(T0, RelocTarget::Data(0));
                    asm.ldr_base(25, T0, DATA_OFF_FORCE_YIELD_CONT);
                    asm.cbz_label(25, no_yield);
                    asm.ldr_base(23, T0, DATA_OFF_FORCE_YIELD_CHILD);
                    asm.mov_imm64(T1, 0);
                    asm.str_base(T1, T0, DATA_OFF_FORCE_YIELD_CHILD);
                    asm.str_base(T1, T0, DATA_OFF_FORCE_YIELD_CONT);
                    emit_push_cont_arm(asm);
                    asm.mov_imm64(22, 0); // pending_head = 0
                    asm.mov_reg(19, 23); // cur = child
                    asm.b_label(on_yield_label);
                    asm.bind(no_yield);
                }
            };

            asm.bind(force_loop);
            if has_thunk_yield {
                // Yielded child may be an immediate or already-evaluated heap value.
                let not_thunk_imm = asm.new_label();
                let not_thunk_heap = asm.new_label();
                let is_thunk_cur = asm.new_label();
                asm.cmp_imm12(19, 0xFFF);
                asm.b_cond_label(Cond::Le, not_thunk_imm);
                asm.mov_imm64(T0, 7);
                asm.and_reg(T1, 19, T0);
                asm.cbnz_label(T1, not_thunk_imm);
                asm.ldrw_base(T1, 19, 4);
                asm.mov_imm64(T2, u64::from(TAG_THUNK));
                asm.cmp_reg(T1, T2);
                asm.b_cond_label(Cond::Eq, is_thunk_cur);
                asm.bind(not_thunk_heap);
                asm.mov_reg(0, 19);
                asm.bl_sym("__mimoid_dup");
                asm.bind(not_thunk_imm);
                asm.mov_reg(20, 19);
                asm.b_label(dispatch_after_value);
                asm.bind(is_thunk_cur);
            }
            asm.ldrw_base(T1, 19, 8); // state
            asm.cmp_imm12(T1, THUNK_STATE_EVALUATED);
            asm.b_cond_label(Cond::Ne, check_bh);
            asm.ldrw_base(21, 19, 12); // cur_meta (already has cap_count=0)
            asm.ldr_base(20, 19, 24); // res = cached_val
            asm.b_label(after_cur_evaluated);

            asm.bind(check_bh);
            asm.cmp_imm12(T1, THUNK_STATE_BLACKHOLE);
            asm.b_cond_label(Cond::Ne, eval_cur);
            emit_cyclic_report_call_arm(asm, 19);
            if opts.limits.trap_mode == TrapMode::WasmTrap {
                asm.brk();
            } else {
                asm.b_label(unwind_error_pending);
            }

            asm.bind(eval_cur);
            asm.ldrw_base(21, 19, 12); // cur_meta
            asm.ldr_base(T3, 19, 16); // direct_code_ptr (kept in [x19+16])
            asm.mov_imm64(T0, u64::from(THUNK_STATE_BLACKHOLE));
            asm.strw_base(T0, 19, 8);
            asm.mov_reg(0, 19);
            asm.blr_reg(T3); // direct call thunk_fn(cur)
            asm.mov_reg(20, 0); // res

            if has_exceptions {
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.ldr_base(T1, T0, DATA_OFF_EXC_ACTIVE);
                asm.cbnz_label(T1, unwind_error_cur);
            }
            if opts.limits.trap_mode == TrapMode::StructuredError {
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.ldr_base(T1, T0, DATA_OFF_ERR);
                asm.cbnz_label(T1, unwind_error_cur);
            }
            emit_check_yield_arm(asm, force_loop);
            asm.b_label(after_thunk_returned);

            if has_thunk_yield {
                asm.bind(resume_cont);
                emit_pop_cont_arm(asm);
                asm.ldrw_base(21, 19, 12); // meta
                asm.mov_reg(0, 19); // cur
                asm.mov_reg(1, 20); // forced_child
                asm.blr_reg(25); // cont_fn(cur, forced_child)
                asm.mov_reg(20, 0);
                if has_exceptions {
                    asm.adrp_add(T0, RelocTarget::Data(0));
                    asm.ldr_base(T1, T0, DATA_OFF_EXC_ACTIVE);
                    asm.cbnz_label(T1, unwind_error_cur);
                }
                if metering_active && opts.limits.trap_mode == TrapMode::StructuredError {
                    asm.adrp_add(T0, RelocTarget::Data(0));
                    asm.ldr_base(T1, T0, DATA_OFF_ERR);
                    asm.cbnz_label(T1, unwind_error_cur);
                }
                emit_check_yield_arm(asm, force_loop);
            }

            asm.bind(after_thunk_returned);
            // Drop cur's captures [x19 + 24 + i*8] now that thunk_fn/cont_fn has returned.
            asm.mov_imm64(T0, 0x7FFF_FFFF);
            asm.and_reg(T1, 21, T0); // cap_count
            asm.cbz_label(T1, caps_dropped);
            asm.str_sp_off(T1, 64);
            asm.mov_imm64(23, 0);
            let st_cap_loop = asm.new_label();
            let st_cap_next = asm.new_label();
            asm.bind(st_cap_loop);
            asm.lsl_imm(T0, 23, 3);
            asm.add_imm12(T0, T0, 24);
            asm.add_reg(T0, 19, T0);
            asm.ldr_base(0, T0, 0);
            asm.cmp_imm12(0, 0xFFF);
            asm.b_cond_label(Cond::Le, st_cap_next);
            asm.mov_imm64(T1, 7);
            asm.and_reg(T2, 0, T1);
            asm.cbnz_label(T2, st_cap_next);
            asm.bl_sym("__mimoid_drop");
            asm.bind(st_cap_next);
            asm.add_imm12(23, 23, 1);
            asm.ldr_sp_off(T1, 64);
            asm.cmp_reg(23, T1);
            asm.b_cond_label(Cond::Cc, st_cap_loop);
            asm.bind(caps_dropped);
            asm.mov_imm64(T0, 0x8000_0000);
            asm.and_reg(21, 21, T0); // clear cap_count, preserve result_traced bit
            asm.strw_base(21, 19, 12);

            // If res is a TAG_THUNK (only possible when result_traced), push cur onto pending_head and loop with cur = res.
            asm.cbz_label(21, unwind_cache);
            asm.cmp_imm12(20, 0xFFF);
            asm.b_cond_label(Cond::Le, unwind_cache);
            asm.mov_imm64(T0, 7);
            asm.and_reg(T1, 20, T0);
            asm.cbnz_label(T1, unwind_cache);
            asm.ldrw_base(T1, 20, 4);
            asm.mov_imm64(T2, u64::from(TAG_THUNK));
            asm.cmp_reg(T1, T2);
            asm.b_cond_label(Cond::Ne, unwind_cache);

            asm.str_base(22, 19, 24); // [cur+24] = pending_head
            asm.mov_reg(22, 19); // pending_head = cur
            asm.mov_reg(19, 20); // cur = res
            asm.b_label(force_loop);

            asm.bind(unwind_cache);
            asm.str_base(20, 19, 24); // [cur+24] = res
            asm.strw_base(21, 19, 12); // [cur+12] = result_traced bit (cap_count=0)
            asm.mov_imm64(T0, 0);
            asm.str_base(T0, 19, 16);
            asm.mov_imm64(T0, u64::from(THUNK_STATE_EVALUATED));
            asm.strw_base(T0, 19, 8);

            asm.bind(after_cur_evaluated);
            let skip_dup_res = asm.new_label();
            asm.cbz_label(21, skip_dup_res);
            asm.mov_reg(0, 20);
            asm.bl_sym("__mimoid_dup");
            asm.bind(skip_dup_res);
            asm.cbz_label(22, dispatch_after_value);
            asm.mov_reg(0, 19); // drop intermediate returned thunk cur
            asm.bl_sym("__mimoid_drop");
            asm.mov_reg(19, 22);
            asm.ldr_base(22, 19, 24); // next pending_head
            asm.ldrw_base(21, 19, 12); // result_traced bit
            asm.b_label(unwind_cache);

            asm.bind(dispatch_after_value);
            if has_thunk_yield {
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.ldr_base(T1, T0, DATA_OFF_FORCE_CONT_LEN);
                asm.cmp_reg(T1, 24);
                asm.b_cond_label(Cond::Hi, resume_cont);
            }
            asm.mov_reg(0, 20);
            asm.ldr_sp_off(19, 0);
            asm.ldr_sp_off(20, 8);
            asm.ldr_sp_off(21, 16);
            asm.ldr_sp_off(22, 24);
            asm.ldr_sp_off(23, 32);
            asm.ldr_sp_off(24, 40);
            asm.ldr_sp_off(25, 48);
            asm.ldp_fp_lr_post();
            asm.ret();

            asm.bind(unwind_error_cur);
            if has_exceptions {
                let kept = asm.new_label();
                asm.ldrw_base(T1, 19, 12);
                asm.mov_imm64(T0, 0x4000_0000);
                asm.and_reg(T1, T1, T0);
                asm.cbz_label(T1, kept);
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.ldr_base(0, T0, DATA_OFF_EXC_VAL);
                asm.str_base(0, 19, 24);
                asm.bl_sym("__mimoid_dup");
                asm.mov_imm64(T0, 0x8000_0001);
                asm.strw_base(T0, 19, 12);
                asm.adrp_add(T0, RelocTarget::Func("__mimoid_thunk_rethrow".to_owned()));
                asm.str_base(T0, 19, 16);
                asm.bind(kept);
            }
            asm.mov_imm64(T0, u64::from(THUNK_STATE_UNFORCED));
            asm.strw_base(T0, 19, 8); // captures, meta, and code_ptr untouched
            asm.bind(unwind_error_pending);
            let check_err_cont = asm.new_label();
            asm.cbz_label(22, check_err_cont);
            asm.mov_reg(23, 19); // child thunk
            asm.mov_reg(19, 22); // parent pending thunk
            asm.ldr_base(22, 19, 24); // next pending_head
            asm.str_base(23, 19, 24); // parent adopts child thunk in slot 0
            asm.adrp_add(T0, RelocTarget::Func("__mimoid_thunk_id".to_owned()));
            asm.str_base(T0, 19, 16);
            asm.mov_imm64(T0, 0x8000_0001); // result_traced=1, cap_count=1
            asm.strw_base(T0, 19, 12);
            asm.mov_imm64(T0, u64::from(THUNK_STATE_UNFORCED));
            asm.strw_base(T0, 19, 8);
            asm.b_label(unwind_error_pending);
            asm.bind(check_err_cont);
            if has_thunk_yield {
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.ldr_base(T1, T0, DATA_OFF_FORCE_CONT_LEN);
                asm.cmp_reg(T1, 24);
                asm.b_cond_label(Cond::Ls, err_ret_zero);
                emit_pop_cont_arm(asm);
                asm.mov_imm64(T0, u64::from(THUNK_STATE_UNFORCED));
                asm.strw_base(T0, 19, 8); // captures, meta, code_ptr untouched
                asm.b_label(unwind_error_pending);
            }

            asm.bind(err_ret_zero);
            asm.mov_imm64(0, 0);
            asm.ldr_sp_off(19, 0);
            asm.ldr_sp_off(20, 8);
            asm.ldr_sp_off(21, 16);
            asm.ldr_sp_off(22, 24);
            asm.ldr_sp_off(23, 32);
            asm.ldr_sp_off(24, 40);
            asm.ldr_sp_off(25, 48);
            asm.ldp_fp_lr_post();
            asm.ret();
        }

        asm.bind(force_ret_orig);
        asm.ret();

        asm.bind(force_ret_dup);
        asm.stp_fp_lr_pre();
        asm.sub_sp_imm(16);
        asm.str_sp_off(0, 0);
        asm.bl_sym("__mimoid_dup");
        asm.ldr_sp_off(0, 0);
        asm.add_sp_imm(16);
        asm.ldp_fp_lr_post();
        asm.ret();
    }

    // 6c. __mimoid_wrap_tramp_done(val: x0) -> x0
    symbols.push(NativeSymbol {
        name: "__mimoid_wrap_tramp_done".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(16);
    asm.str_sp_off(0, 0);
    asm.mov_imm64(0, 24);
    asm.bl_sym("__mimoid_alloc");
    asm.mov_imm64(T0, 1);
    asm.strw_base(T0, 0, 0);
    asm.mov_imm64(T0, u64::from(TAG_TRAMP_DONE));
    asm.strw_base(T0, 0, 4);
    asm.mov_imm64(T0, 1);
    asm.strw_base(T0, 0, 8);
    asm.mov_imm64(T0, 0);
    asm.strw_base(T0, 0, 12);
    asm.ldr_sp_off(T0, 0);
    asm.str_base(T0, 0, 16);
    asm.ldp_fp_lr_post();
    asm.ret();

    // 6c. __mimoid_apply1_step(clo: x0, arg: x1) -> x0 (returns Bounce)
    symbols.push(NativeSymbol {
        name: "__mimoid_apply1_step".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(16);
    let step_clo_ok = asm.new_label();
    asm.cbnz_label(0, step_clo_ok);
    asm.mov_imm64(0, 0);
    asm.ldp_fp_lr_post();
    asm.b_sym("__mimoid_wrap_tramp_done");
    asm.bind(step_clo_ok);
    asm.ldrw_base(T0, 0, 8); // cap_count
    asm.ldrw_base(T1, 0, 12); // total_arity | (is_tramp_k << 31)
    asm.mov_imm64(T3, 0x7FFF_FFFF);
    asm.and_reg(T1, T1, T3);
    asm.add_imm12(T2, T0, 1);
    asm.cmp_reg(T2, T1);
    let step_partial = asm.new_label();
    asm.b_cond_label(Cond::Lt, step_partial);
    asm.ldr_base(T3, 0, 24); // step_adapter_ptr (u64, 0 if none)
    let step_val_call = asm.new_label();
    asm.cbz_label(T3, step_val_call);
    asm.ldp_fp_lr_post();
    asm.br_reg(T3);
    asm.bind(step_val_call);
    let dup_both = |asm: &mut ArmAsm| {
        if closures_consume() {
            asm.str_sp_off(0, 0);
            asm.str_sp_off(1, 8);
            asm.bl_sym("__mimoid_dup");
            asm.ldr_sp_off(0, 8);
            asm.bl_sym("__mimoid_dup");
            asm.ldr_sp_off(0, 0);
            asm.ldr_sp_off(1, 8);
        }
    };
    dup_both(asm);
    asm.ldr_base(T3, 0, 16); // adapter_ptr
    asm.blr_reg(T3);
    asm.ldp_fp_lr_post();
    asm.b_sym("__mimoid_wrap_tramp_done");
    asm.bind(step_partial);
    dup_both(asm);
    asm.bl_sym("__mimoid_apply1");
    asm.ldp_fp_lr_post();
    asm.b_sym("__mimoid_wrap_tramp_done");

    // 7. __mimoid_list_length(xs: x0) -> x0
    if list_helpers.length {
        symbols.push(NativeSymbol {
            name: "__mimoid_list_length".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.mov_imm64(T0, 0); // len
        let ll_loop = asm.new_label();
        let ll_done = asm.new_label();
        asm.bind(ll_loop);
        asm.cbz_label(0, ll_done);
        asm.ldrw_base(T1, 0, 4);
        asm.cbz_label(T1, ll_done);
        asm.add_imm12(T0, T0, 1);
        asm.ldr_base(0, 0, 24);
        asm.b_label(ll_loop);
        asm.bind(ll_done);
        asm.mov_reg(0, T0);
        asm.ret();
    }

    // 8. __mimoid_list_reverse(xs: x0) -> x0
    if list_helpers.reverse {
        symbols.push(NativeSymbol {
            name: "__mimoid_list_reverse".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.stp_fp_lr_pre();
        asm.sub_sp_imm(48);
        asm.str_sp_off(0, 0);
        asm.mov_imm64(0, 16);
        asm.bl_sym("__mimoid_alloc");
        asm.mov_imm64(T0, 1);
        asm.strw_base(T0, 0, 0);
        asm.str_sp_off(0, 8); // acc = Nil
        let lr_loop = asm.new_label();
        let lr_done = asm.new_label();
        asm.bind(lr_loop);
        asm.ldr_sp_off(T0, 0);
        asm.cbz_label(T0, lr_done);
        asm.ldrw_base(T1, T0, 4);
        asm.cbz_label(T1, lr_done);
        asm.mov_imm64(0, 32);
        asm.bl_sym("__mimoid_alloc");
        asm.mov_imm64(T0, 1);
        asm.strw_base(T0, 0, 0);
        asm.strw_base(T0, 0, 4);
        asm.mov_imm64(T0, 2);
        asm.strw_base(T0, 0, 8);
        asm.ldr_sp_off(T1, 0);
        asm.ldr_base(T2, T1, 16);
        asm.str_base(T2, 0, 16);
        asm.ldr_sp_off(T2, 8);
        asm.str_base(T2, 0, 24);
        asm.str_sp_off(0, 8);
        asm.ldr_base(T2, T1, 24);
        asm.str_sp_off(T2, 0);
        asm.b_label(lr_loop);
        asm.bind(lr_done);
        asm.ldr_sp_off(0, 8);
        asm.ldp_fp_lr_post();
        asm.ret();
    }

    // 9. __mimoid_list_range(a: x0, b: x1) -> x0
    if list_helpers.range {
        symbols.push(NativeSymbol {
            name: "__mimoid_list_range".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.stp_fp_lr_pre();
        asm.sub_sp_imm(48);
        asm.str_sp_off(0, 0); // a
        asm.str_sp_off(1, 8); // cur = b
        let rg_alloc_fail = asm.new_label();
        if metering_active {
            // Pre-charge 1 fuel per element when b >= a before allocating list nodes.
            asm.cmp_reg(1, 0);
            let rg_empty = asm.new_label();
            asm.b_cond_label(Cond::Lt, rg_empty);
            asm.sub_reg(0, 1, 0);
            asm.add_imm12(0, 0, 1);
            asm.bl_sym("__mimoid_consume_fuel");
            asm.cbnz_label(0, rg_alloc_fail);
            asm.bind(rg_empty);
        }
        asm.mov_imm64(0, 16);
        asm.bl_sym("__mimoid_alloc");
        asm.cbz_label(0, rg_alloc_fail);
        asm.mov_imm64(T0, 1);
        asm.strw_base(T0, 0, 0);
        asm.str_sp_off(0, 16); // acc
        let rg_loop = asm.new_label();
        let rg_done = asm.new_label();
        asm.bind(rg_loop);
        asm.ldr_sp_off(T0, 8); // cur
        asm.ldr_sp_off(T1, 0); // a
        asm.cmp_reg(T0, T1);
        asm.b_cond_label(Cond::Lt, rg_done);
        // Box cur into [sp + 24]: if ((cur << 1) >> 1) == cur -> (cur << 1) | 1 else alloc TAG_BOXED_I64
        asm.lsl_imm(T1, T0, 1);
        asm.asr_imm(T2, T1, 1);
        asm.cmp_reg(T2, T0);
        let rg_box_alloc = asm.new_label();
        let rg_box_ready = asm.new_label();
        asm.b_cond_label(Cond::Ne, rg_box_alloc);
        asm.mov_imm64(T2, 1);
        asm.orr_reg(T1, T1, T2);
        asm.str_sp_off(T1, 24);
        asm.b_label(rg_box_ready);
        asm.bind(rg_box_alloc);
        asm.mov_imm64(0, 24);
        asm.bl_sym("__mimoid_alloc");
        asm.cbz_label(0, rg_alloc_fail);
        asm.mov_imm64(T0, 1);
        asm.strw_base(T0, 0, 0);
        asm.mov_imm64(T0, u64::from(TAG_BOXED_I64));
        asm.strw_base(T0, 0, 4);
        asm.mov_imm64(T0, 1);
        asm.strw_base(T0, 0, 8);
        asm.mov_imm64(T0, 0);
        asm.strw_base(T0, 0, 12);
        asm.ldr_sp_off(T1, 8);
        asm.str_base(T1, 0, 16);
        asm.str_sp_off(0, 24);
        asm.bind(rg_box_ready);
        asm.mov_imm64(0, 32);
        asm.bl_sym("__mimoid_alloc");
        asm.cbz_label(0, rg_alloc_fail);
        asm.mov_imm64(T0, 1);
        asm.strw_base(T0, 0, 0);
        asm.strw_base(T0, 0, 4);
        asm.mov_imm64(T0, 2);
        asm.strw_base(T0, 0, 8);
        asm.ldr_sp_off(T1, 24);
        asm.str_base(T1, 0, 16);
        asm.ldr_sp_off(T2, 16);
        asm.str_base(T2, 0, 24);
        asm.str_sp_off(0, 16);
        asm.ldr_sp_off(T1, 8);
        asm.mov_imm64(T3, 1);
        asm.sub_reg(T1, T1, T3);
        asm.str_sp_off(T1, 8);
        asm.b_label(rg_loop);
        asm.bind(rg_done);
        asm.ldr_sp_off(0, 16);
        asm.ldp_fp_lr_post();
        asm.ret();
        asm.bind(rg_alloc_fail);
        asm.mov_imm64(0, 0);
        asm.ldp_fp_lr_post();
        asm.ret();
    }

    // 10. Host & metering ABI control helpers (only emitted when needed to keep pure builds zero-overhead).
    if is_library || has_host_calls {
        push_rt(symbols, "__mimoid_set_host_ctx", asm.pos());
        asm.adrp_add(T0, RelocTarget::Data(0));
        asm.str_base(0, T0, DATA_OFF_HOST_CTX);
        asm.str_base(1, T0, DATA_OFF_HOST_FN);
        asm.ret();
    }

    if is_library || metering_active {
        push_rt(symbols, "__mimoid_reset_heap", asm.pos());
        if is_freelist_lib || as_exe {
            asm.stp_fp_lr_pre();
            asm.sub_sp_imm(16);
            asm.adrp_add(T0, RelocTarget::Data(0));
            asm.ldr_base(T1, T0, DATA_OFF_ARENA_HEAD);
            let arena_loop = asm.new_label();
            let arena_done = asm.new_label();
            asm.bind(arena_loop);
            asm.cbz_label(T1, arena_done);
            asm.ldr_base(T2, T1, 0); // next_arena
            asm.ldr_base(1, T1, 8); // arena_bytes
            asm.str_sp_off(T2, 0);
            asm.mov_reg(0, T1);
            if os == NativeOsKind::Darwin {
                asm.bl_sym("_munmap");
            } else {
                asm.mov_imm64(8, 215); // __NR_munmap
                asm.svc(0);
            }
            asm.ldr_sp_off(T1, 0);
            asm.b_label(arena_loop);
            asm.bind(arena_done);
            asm.adrp_add(T0, RelocTarget::Data(0));
            asm.mov_imm64(T1, 0);
            asm.str_base(T1, T0, DATA_OFF_HEAP_BASE);
            asm.str_base(T1, T0, DATA_OFF_HEAP_CUR);
            asm.str_base(T1, T0, DATA_OFF_HEAP_END);
            asm.str_base(T1, T0, DATA_OFF_ARENA_HEAD);
            asm.str_base(T1, T0, DATA_OFF_HEAP_USED);
            asm.str_base(T1, T0, DATA_OFF_ERR);
            if has_exceptions {
                // The last guard against an exception flag left behind (ADR 0193).
                asm.str_base(T1, T0, DATA_OFF_EXC_ACTIVE);
                asm.str_base(T1, T0, DATA_OFF_EXC_VAL);
            }
            if is_freelist_lib {
                for i in 0..NATIVE_FREELIST_BIN_SIZES.len() {
                    asm.str_base(T1, T0, DATA_OFF_FREELIST_BINS + i * 8);
                }
                emit_reset_list_arm(asm, os, DATA_OFF_SPAN_ALL, SP_ALL_NEXT, SP_BYTES);
                emit_reset_list_arm(asm, os, DATA_OFF_BIG_HEAD, 0, 16);
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.mov_imm64(T1, 0);
                for off in (DATA_OFF_SPAN_HEADS..DATA_OFF_FORCE_CONT_SPARE).step_by(8) {
                    asm.str_base(T1, T0, off);
                }
            }
            if has_thunk_yield && !is_mt {
                asm.ldr_base(T1, T0, DATA_OFF_FORCE_CONT_SPARE);
                let no_spare = asm.new_label();
                asm.cbz_label(T1, no_spare);
                asm.ldr_base(T2, T0, DATA_OFF_FORCE_CONT_HEAD);
                asm.str_base(T2, T1, 0);
                asm.str_base(T1, T0, DATA_OFF_FORCE_CONT_HEAD);
                asm.mov_imm64(T1, 0);
                asm.str_base(T1, T0, DATA_OFF_FORCE_CONT_SPARE);
                asm.bind(no_spare);
                asm.ldr_base(T1, T0, DATA_OFF_FORCE_CONT_HEAD);
                let cont_loop = asm.new_label();
                let cont_done = asm.new_label();
                asm.bind(cont_loop);
                asm.cbz_label(T1, cont_done);
                asm.ldr_base(T2, T1, 0); // prev_chunk
                asm.str_sp_off(T2, 0);
                asm.mov_reg(0, T1);
                asm.mov_imm64(1, 4096);
                if os == NativeOsKind::Darwin {
                    asm.bl_sym("_munmap");
                } else {
                    asm.mov_imm64(8, 215); // __NR_munmap
                    asm.svc(0);
                }
                asm.ldr_sp_off(T1, 0);
                asm.b_label(cont_loop);
                asm.bind(cont_done);
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.mov_imm64(T1, 0);
                asm.str_base(T1, T0, DATA_OFF_FORCE_YIELD_CHILD);
                asm.str_base(T1, T0, DATA_OFF_FORCE_YIELD_CONT);
                asm.str_base(T1, T0, DATA_OFF_FORCE_CONT_HEAD);
                asm.str_base(T1, T0, DATA_OFF_FORCE_CONT_LEN);
            }
            if let Some((state, _)) = cycle {
                // The candidates went with the heap; the pages of the list stay (ADR 0209).
                asm.mov_imm64(T1, 0);
                for w in CYCLE_RESET_WORDS {
                    asm.adrp_add(T0, RelocTarget::Data(state + w as usize * 8));
                    asm.str_base(T1, T0, 0);
                }
            }
            emit_reset_cyclic_state_arm(asm, &rodata.cyclic);
            asm.ldp_fp_lr_post();
            asm.ret();
        } else {
            asm.adrp_add(T0, RelocTarget::Data(0));
            asm.ldr_base(T1, T0, DATA_OFF_HEAP_BASE);
            asm.str_base(T1, T0, DATA_OFF_HEAP_CUR);
            asm.mov_imm64(T1, 0);
            asm.str_base(T1, T0, DATA_OFF_HEAP_USED);
            asm.str_base(T1, T0, DATA_OFF_ERR);
            if has_exceptions {
                // The last guard against an exception flag left behind (ADR 0193).
                asm.str_base(T1, T0, DATA_OFF_EXC_ACTIVE);
                asm.str_base(T1, T0, DATA_OFF_EXC_VAL);
            }
            emit_reset_cyclic_state_arm(asm, &rodata.cyclic);
            asm.ret();
        }

        push_rt(symbols, "__mimoid_set_limits", asm.pos());
        asm.adrp_add(T0, RelocTarget::Data(0));
        asm.mov_imm64(T1, 1);
        asm.str_base(T1, T0, DATA_OFF_INITED);
        asm.str_base(0, T0, DATA_OFF_FUEL);
        let set_depth_ok = asm.new_label();
        asm.cbnz_label(1, set_depth_ok);
        asm.mov_imm64(1, i64::MAX as u64);
        asm.bind(set_depth_ok);
        asm.str_base(1, T0, DATA_OFF_DEPTH);
        asm.mov_imm64(T1, 0);
        asm.str_base(T1, T0, DATA_OFF_HEAP_USED);
        asm.str_base(2, T0, DATA_OFF_HEAP_LIMIT);
        asm.str_base(T1, T0, DATA_OFF_ERR);
        asm.str_base(T1, T0, DATA_OFF_ERR_ORIGIN);
        asm.ret();

        push_rt(symbols, "__mimoid_remaining_fuel", asm.pos());
        emit_ensure_limits_arm(asm, opts);
        asm.ldr_base(0, T0, DATA_OFF_FUEL);
        asm.ret();

        push_rt(symbols, "__mimoid_last_error", asm.pos());
        asm.adrp_add(T0, RelocTarget::Data(0));
        asm.ldr_base(0, T0, DATA_OFF_ERR);
        asm.ret();

        // __mimoid_last_error_origin() -> origin of the last error, or -1 (ADR 0161).
        push_rt(symbols, "__mimoid_last_error_origin", asm.pos());
        asm.adrp_add(T0, RelocTarget::Data(0));
        asm.ldr_base(0, T0, DATA_OFF_ERR_ORIGIN);
        asm.sub_imm12(0, 0, 1);
        asm.ret();

        push_rt(symbols, "__mimoid_heap_in_use", asm.pos());
        asm.adrp_add(T0, RelocTarget::Data(0));
        asm.ldr_base(0, T0, DATA_OFF_HEAP_USED);
        asm.ret();
    }

    if metering_active {
        // __mimoid_consume_fuel(steps: x0) -> err_flag: x0 (0 ok, 1 error)
        symbols.push(NativeSymbol {
            name: "__mimoid_consume_fuel".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        emit_ensure_limits_arm(asm, opts);
        asm.ldr_base(T1, T0, DATA_OFF_ERR);
        let fuel_err = asm.new_label();
        asm.cbnz_label(T1, fuel_err);
        asm.ldr_base(T1, T0, DATA_OFF_FUEL);
        asm.sub_reg(T1, T1, 0);
        asm.str_base(T1, T0, DATA_OFF_FUEL);
        asm.cmp_imm12(T1, 0);
        let fuel_ok = asm.new_label();
        asm.b_cond_label(Cond::Gt, fuel_ok);
        asm.mov_imm64(T1, NATIVE_ERR_STEP_LIMIT);
        asm.str_base(T1, T0, DATA_OFF_ERR);
        asm.bind(fuel_err);
        if opts.limits.trap_mode == TrapMode::WasmTrap {
            asm.brk();
        } else {
            asm.mov_imm64(0, 1);
            asm.ret();
        }
        asm.bind(fuel_ok);
        asm.mov_imm64(0, 0);
        asm.ret();

        // __mimoid_enter_depth() -> err_flag: x0 (0 ok, 1 error)
        symbols.push(NativeSymbol {
            name: "__mimoid_enter_depth".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        emit_ensure_limits_arm(asm, opts);
        asm.ldr_base(T1, T0, DATA_OFF_ERR);
        let depth_err = asm.new_label();
        asm.cbnz_label(T1, depth_err);
        asm.ldr_base(T1, T0, DATA_OFF_DEPTH);
        asm.cmp_imm12(T1, 0);
        let depth_avail = asm.new_label();
        asm.b_cond_label(Cond::Gt, depth_avail);
        asm.mov_imm64(T1, NATIVE_ERR_DEPTH_LIMIT);
        asm.str_base(T1, T0, DATA_OFF_ERR);
        asm.bind(depth_err);
        if opts.limits.trap_mode == TrapMode::WasmTrap {
            asm.brk();
        } else {
            asm.mov_imm64(0, 1);
            asm.ret();
        }
        asm.bind(depth_avail);
        asm.mov_imm64(T2, 1);
        asm.sub_reg(T1, T1, T2);
        asm.str_base(T1, T0, DATA_OFF_DEPTH);
        asm.mov_imm64(0, 0);
        asm.ret();

        // __mimoid_leave_depth()
        symbols.push(NativeSymbol {
            name: "__mimoid_leave_depth".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.adrp_add(T0, RelocTarget::Data(0));
        asm.ldr_base(T1, T0, DATA_OFF_DEPTH);
        asm.add_imm12(T1, T1, 1);
        asm.str_base(T1, T0, DATA_OFF_DEPTH);
        asm.ret();
    }

    if has_exact_ops {
        emit_exact_int_arm_helpers(asm, symbols, opts, as_exe && !is_library);
    }
    if has_str_ext_prims {
        emit_str_ext_arm_helpers(asm, symbols);
    }
    if has_mut_ops {
        emit_mut_arm_helpers(asm, symbols);
    }

    Ok(())
}

fn emit_mut_arm_helpers(asm: &mut ArmAsm, symbols: &mut Vec<NativeSymbol>) {
    // __mimoid_ref_new(init: x0) -> x0
    symbols.push(NativeSymbol {
        name: "__mimoid_ref_new".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(16);
    asm.str_sp_off(19, 0);
    asm.mov_reg(19, 0);
    asm.bl_sym("__mimoid_dup");
    asm.mov_imm64(0, 24);
    asm.bl_sym("__mimoid_alloc");
    let rn_ret = asm.new_label();
    asm.cbz_label(0, rn_ret);
    asm.mov_imm64(T0, 1);
    asm.strw_base(T0, 0, 0);
    asm.mov_imm64(T0, u64::from(TAG_MUTREF));
    asm.strw_base(T0, 0, 4);
    asm.mov_imm64(T0, 0);
    asm.strw_base(T0, 0, 8);
    asm.mov_imm64(T0, 1);
    asm.strw_base(T0, 0, 12);
    asm.str_base(19, 0, 16);
    asm.bind(rn_ret);
    asm.ldr_sp_off(19, 0);
    asm.ldp_fp_lr_post();
    asm.ret();

    // __mimoid_ref_get(r: x0) -> x0
    symbols.push(NativeSymbol {
        name: "__mimoid_ref_get".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let rg_nz = asm.new_label();
    asm.cbnz_label(0, rg_nz);
    asm.mov_imm64(0, 0);
    asm.ret();
    asm.bind(rg_nz);
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(16);
    asm.str_sp_off(19, 0);
    asm.ldr_base(19, 0, 16);
    asm.mov_reg(0, 19);
    asm.bl_sym("__mimoid_dup");
    asm.mov_reg(0, 19);
    asm.ldr_sp_off(19, 0);
    asm.ldp_fp_lr_post();
    asm.ret();

    // __mimoid_ref_set(r: x0, val: x1) -> 0
    symbols.push(NativeSymbol {
        name: "__mimoid_ref_set".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let rs_nz = asm.new_label();
    asm.cbnz_label(0, rs_nz);
    asm.mov_imm64(0, 0);
    asm.ret();
    asm.bind(rs_nz);
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(16);
    asm.str_sp_off(19, 0);
    asm.str_sp_off(20, 8);
    asm.mov_reg(19, 0);
    asm.mov_reg(20, 1);
    asm.mov_reg(0, 20);
    asm.bl_sym("__mimoid_dup");
    asm.ldr_base(0, 19, 16);
    asm.bl_sym("__mimoid_drop");
    asm.str_base(20, 19, 16);
    asm.mov_imm64(0, 0);
    asm.ldr_sp_off(19, 0);
    asm.ldr_sp_off(20, 8);
    asm.ldp_fp_lr_post();
    asm.ret();

    // __mimoid_array_new(len: x0, init: x1) -> x0
    symbols.push(NativeSymbol {
        name: "__mimoid_array_new".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let an_pos = asm.new_label();
    asm.cmp_imm12(0, 0);
    asm.b_cond_label(Cond::Gt, an_pos);
    asm.mov_imm64(0, 0);
    asm.bind(an_pos);
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(48);
    asm.str_sp_off(19, 0);
    asm.str_sp_off(20, 8);
    asm.str_sp_off(21, 16);
    asm.str_sp_off(22, 24);
    asm.mov_reg(19, 0); // len
    asm.mov_reg(20, 1); // init
    asm.lsl_imm(0, 19, 3);
    asm.add_imm12(0, 0, 16);
    asm.bl_sym("__mimoid_alloc");
    let an_ret = asm.new_label();
    asm.cbz_label(0, an_ret);
    asm.mov_reg(21, 0); // ptr
    asm.mov_imm64(T0, 1);
    asm.strw_base(T0, 21, 0);
    asm.mov_imm64(T0, u64::from(TAG_MUTARRAY));
    asm.strw_base(T0, 21, 4);
    asm.strw_base(19, 21, 8);
    asm.mov_imm64(T0, 0);
    asm.strw_base(T0, 21, 12);
    let an_done = asm.new_label();
    asm.cbz_label(19, an_done);
    asm.mov_imm64(22, 0);
    let an_loop = asm.new_label();
    asm.bind(an_loop);
    asm.mov_reg(0, 20);
    asm.bl_sym("__mimoid_dup");
    asm.add_imm12(T0, 21, 16);
    asm.lsl_imm(T1, 22, 3);
    asm.add_reg(T0, T0, T1);
    asm.str_base(20, T0, 0);
    asm.add_imm12(22, 22, 1);
    asm.cmp_reg(22, 19);
    asm.b_cond_label(Cond::Cc, an_loop);
    asm.bind(an_done);
    asm.mov_reg(0, 21);
    asm.bind(an_ret);
    asm.ldr_sp_off(19, 0);
    asm.ldr_sp_off(20, 8);
    asm.ldr_sp_off(21, 16);
    asm.ldr_sp_off(22, 24);
    asm.ldp_fp_lr_post();
    asm.ret();

    // __mimoid_array_get(arr: x0, idx: x1) -> x0
    symbols.push(NativeSymbol {
        name: "__mimoid_array_get".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let ag_oob = asm.new_label();
    asm.cbz_label(0, ag_oob);
    asm.cmp_imm12(1, 0);
    asm.b_cond_label(Cond::Lt, ag_oob);
    asm.ldrw_base(T0, 0, 8);
    asm.cmp_reg(1, T0);
    asm.b_cond_label(Cond::Ge, ag_oob);
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(16);
    asm.str_sp_off(19, 0);
    asm.add_imm12(T1, 0, 16);
    asm.lsl_imm(T2, 1, 3);
    asm.add_reg(T1, T1, T2);
    asm.ldr_base(19, T1, 0);
    asm.mov_reg(0, 19);
    asm.bl_sym("__mimoid_dup");
    asm.mov_reg(0, 19);
    asm.ldr_sp_off(19, 0);
    asm.ldp_fp_lr_post();
    asm.ret();
    asm.bind(ag_oob);
    asm.mov_imm64(0, 0);
    asm.ret();

    // __mimoid_array_set(arr: x0, idx: x1, val: x2) -> 0
    symbols.push(NativeSymbol {
        name: "__mimoid_array_set".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let as_oob = asm.new_label();
    asm.cbz_label(0, as_oob);
    asm.cmp_imm12(1, 0);
    asm.b_cond_label(Cond::Lt, as_oob);
    asm.ldrw_base(T0, 0, 8);
    asm.cmp_reg(1, T0);
    asm.b_cond_label(Cond::Ge, as_oob);
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(16);
    asm.str_sp_off(19, 0);
    asm.str_sp_off(20, 8);
    asm.add_imm12(19, 0, 16);
    asm.lsl_imm(T1, 1, 3);
    asm.add_reg(19, 19, T1);
    asm.mov_reg(20, 2);
    asm.mov_reg(0, 20);
    asm.bl_sym("__mimoid_dup");
    asm.ldr_base(0, 19, 0);
    asm.bl_sym("__mimoid_drop");
    asm.str_base(20, 19, 0);
    asm.mov_imm64(0, 0);
    asm.ldr_sp_off(19, 0);
    asm.ldr_sp_off(20, 8);
    asm.ldp_fp_lr_post();
    asm.ret();
    asm.bind(as_oob);
    asm.mov_imm64(0, 0);
    asm.ret();

    // __mimoid_bytes_new(len: x0) -> x0
    symbols.push(NativeSymbol {
        name: "__mimoid_bytes_new".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let bn_pos = asm.new_label();
    asm.cmp_imm12(0, 0);
    asm.b_cond_label(Cond::Gt, bn_pos);
    asm.mov_imm64(0, 0);
    asm.bind(bn_pos);
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(16);
    asm.str_sp_off(19, 0);
    asm.str_sp_off(20, 8);
    asm.mov_reg(19, 0);
    asm.add_imm12(T0, 19, 7);
    asm.mov_imm64(T1, !7i64 as u64);
    asm.and_reg(T0, T0, T1);
    asm.add_imm12(20, T0, 16);
    asm.mov_reg(0, 20);
    asm.bl_sym("__mimoid_alloc");
    let bn_ret = asm.new_label();
    asm.cbz_label(0, bn_ret);
    asm.mov_imm64(T0, 1);
    asm.strw_base(T0, 0, 0);
    asm.mov_imm64(T0, u64::from(TAG_BYTEARRAY));
    asm.strw_base(T0, 0, 4);
    asm.strw_base(19, 0, 8);
    asm.mov_imm64(T0, 0);
    asm.strw_base(T0, 0, 12);
    asm.mov_imm64(T1, 16);
    let bn_zloop = asm.new_label();
    asm.bind(bn_zloop);
    asm.cmp_reg(T1, 20);
    asm.b_cond_label(Cond::Ge, bn_ret);
    asm.add_reg(T2, 0, T1);
    asm.str_base(T0, T2, 0);
    asm.add_imm12(T1, T1, 8);
    asm.b_label(bn_zloop);
    asm.bind(bn_ret);
    asm.ldr_sp_off(19, 0);
    asm.ldr_sp_off(20, 8);
    asm.ldp_fp_lr_post();
    asm.ret();

    // __mimoid_bytes_copy(dst: x0, dst_off: x1, src: x2, src_off: x3, len: x4) -> x0
    symbols.push(NativeSymbol {
        name: "__mimoid_bytes_copy".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let bc_ret = asm.new_label();
    let bc_fwd = asm.new_label();
    let bc_fwd8 = asm.new_label();
    let bc_fwd1_prep = asm.new_label();
    let bc_fwd1 = asm.new_label();
    let bc_bwd8 = asm.new_label();
    let bc_bwd1_prep = asm.new_label();
    let bc_bwd1 = asm.new_label();

    asm.cbz_label(0, bc_ret);
    asm.cbz_label(2, bc_ret);
    asm.cmp_imm12(4, 0);
    asm.b_cond_label(Cond::Le, bc_ret);
    asm.cmp_imm12(1, 0);
    asm.b_cond_label(Cond::Lt, bc_ret);
    asm.cmp_imm12(3, 0);
    asm.b_cond_label(Cond::Lt, bc_ret);

    // Bounds check dst
    asm.ldrw_base(T0, 0, 8);
    asm.cmp_reg(1, T0);
    asm.b_cond_label(Cond::Gt, bc_ret);
    asm.sub_reg(T0, T0, 1);
    asm.cmp_reg(4, T0);
    asm.b_cond_label(Cond::Gt, bc_ret);

    // Bounds check src
    asm.ldrw_base(T0, 2, 8);
    asm.cmp_reg(3, T0);
    asm.b_cond_label(Cond::Gt, bc_ret);
    asm.sub_reg(T0, T0, 3);
    asm.cmp_reg(4, T0);
    asm.b_cond_label(Cond::Gt, bc_ret);

    // dst_ptr = dst + 16 + dst_off, src_ptr = src + 16 + src_off
    asm.add_imm12(0, 0, 16);
    asm.add_reg(0, 0, 1);
    asm.add_imm12(2, 2, 16);
    asm.add_reg(2, 2, 3);
    asm.cmp_reg(0, 2);
    asm.b_cond_label(Cond::Eq, bc_ret);

    // Overlap check: backward iff dst_ptr > src_ptr && dst_ptr < src_ptr + len
    asm.b_cond_label(Cond::Cc, bc_fwd);
    asm.add_reg(T0, 2, 4);
    asm.cmp_reg(0, T0);
    asm.b_cond_label(Cond::Cs, bc_fwd);

    // Backward copy
    asm.add_reg(0, 0, 4);
    asm.add_reg(2, 2, 4);
    asm.mov_imm64(T0, 8);
    asm.bind(bc_bwd8);
    asm.cmp_imm12(4, 8);
    asm.b_cond_label(Cond::Lt, bc_bwd1_prep);
    asm.sub_reg(0, 0, T0);
    asm.sub_reg(2, 2, T0);
    asm.ldr_base(T1, 2, 0);
    asm.str_base(T1, 0, 0);
    asm.sub_reg(4, 4, T0);
    asm.b_label(bc_bwd8);

    asm.bind(bc_bwd1_prep);
    asm.mov_imm64(T2, 0);
    asm.mov_imm64(T3, 1);
    asm.bind(bc_bwd1);
    asm.cbz_label(4, bc_ret);
    asm.sub_reg(0, 0, T3);
    asm.sub_reg(2, 2, T3);
    asm.ldrb_reg(T1, 2, T2);
    asm.strb_reg(T1, 0, T2);
    asm.sub_reg(4, 4, T3);
    asm.b_label(bc_bwd1);

    // Forward copy
    asm.bind(bc_fwd);
    asm.mov_imm64(T0, 8);
    asm.bind(bc_fwd8);
    asm.cmp_imm12(4, 8);
    asm.b_cond_label(Cond::Lt, bc_fwd1_prep);
    asm.ldr_base(T1, 2, 0);
    asm.str_base(T1, 0, 0);
    asm.add_imm12(0, 0, 8);
    asm.add_imm12(2, 2, 8);
    asm.sub_reg(4, 4, T0);
    asm.b_label(bc_fwd8);

    asm.bind(bc_fwd1_prep);
    asm.mov_imm64(T2, 0);
    asm.mov_imm64(T3, 1);
    asm.bind(bc_fwd1);
    asm.cbz_label(4, bc_ret);
    asm.ldrb_reg(T1, 2, T2);
    asm.strb_reg(T1, 0, T2);
    asm.add_imm12(0, 0, 1);
    asm.add_imm12(2, 2, 1);
    asm.sub_reg(4, 4, T3);
    asm.b_label(bc_fwd1);

    asm.bind(bc_ret);
    asm.mov_imm64(0, 0);
    asm.ret();

    // __mimoid_bytes_fill(dst: x0, off: x1, len: x2, byte_val: x3) -> x0
    symbols.push(NativeSymbol {
        name: "__mimoid_bytes_fill".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let bf_ret = asm.new_label();
    let bf_loop = asm.new_label();

    asm.cbz_label(0, bf_ret);
    asm.cmp_imm12(2, 0);
    asm.b_cond_label(Cond::Le, bf_ret);
    asm.cmp_imm12(1, 0);
    asm.b_cond_label(Cond::Lt, bf_ret);

    // Bounds check dst
    asm.ldrw_base(T0, 0, 8);
    asm.cmp_reg(1, T0);
    asm.b_cond_label(Cond::Gt, bf_ret);
    asm.sub_reg(T0, T0, 1);
    asm.cmp_reg(2, T0);
    asm.b_cond_label(Cond::Gt, bf_ret);

    // dst_ptr = dst + 16 + off
    asm.add_imm12(0, 0, 16);
    asm.add_reg(0, 0, 1);
    asm.mov_imm64(T2, 0);
    asm.mov_imm64(T3, 1);
    asm.bind(bf_loop);
    asm.cbz_label(2, bf_ret);
    asm.strb_reg(3, 0, T2);
    asm.add_imm12(0, 0, 1);
    asm.sub_reg(2, 2, T3);
    asm.b_label(bf_loop);

    asm.bind(bf_ret);
    asm.mov_imm64(0, 0);
    asm.ret();
}

/// Unlinks `node` from the doubly linked list at `[T2 + head]`. Clobbers T4, T5.
fn emit_unlink_arm(asm: &mut ArmAsm, node: u8, next: usize, prev: usize, head: usize) {
    let is_head = asm.new_label();
    let fix_next = asm.new_label();
    let done = asm.new_label();
    asm.ldr_base(T4, node, next);
    asm.ldr_base(T5, node, prev);
    asm.cbz_label(T5, is_head);
    asm.str_base(T4, T5, next);
    asm.b_label(fix_next);
    asm.bind(is_head);
    asm.str_base(T4, T2, head);
    asm.bind(fix_next);
    asm.cbz_label(T4, done);
    asm.str_base(T5, T4, prev);
    asm.bind(done);
}

/// Unmaps every node of the list at `head`. The size is at `[node + bytes]`. Uses `[SP]`.
fn emit_reset_list_arm(asm: &mut ArmAsm, os: NativeOsKind, head: usize, next: usize, bytes: usize) {
    let top = asm.new_label();
    let done = asm.new_label();
    asm.adrp_add(T0, RelocTarget::Data(0));
    asm.ldr_base(T1, T0, head);
    asm.bind(top);
    asm.cbz_label(T1, done);
    asm.ldr_base(T2, T1, next);
    asm.str_sp_off(T2, 0);
    asm.ldr_base(1, T1, bytes);
    asm.mov_reg(0, T1);
    if os == NativeOsKind::Darwin {
        asm.bl_sym("_munmap");
    } else {
        asm.mov_imm64(8, 215);
        asm.svc(0);
    }
    asm.ldr_sp_off(T1, 0);
    asm.b_label(top);
    asm.bind(done);
}

/// Takes a block from a span (ADR 0222) and returns it from the function.
/// x0 = requested bytes, T4 = 16 + class, T5 = class bytes; frame [charge, T4, x0]; lock held.
fn emit_span_alloc_arm(
    asm: &mut ArmAsm,
    is_mt: bool,
    is_darwin: bool,
    bounds: bool,
    mmap_fail: usize,
) {
    let have_span = asm.new_label();
    let bump = asm.new_label();
    let taken = asm.new_label();
    let not_full = asm.new_label();
    asm.str_sp_off(0, 16);
    asm.adrp_add(T0, RelocTarget::Data(0));
    asm.add_reg_lsl(T1, T0, T4, 3);
    asm.add_imm12(T1, T1, (DATA_OFF_SPAN_HEADS - 128) as u32); // list head of the class
    asm.ldr_base(T2, T1, 0);
    let need_span = asm.new_label();
    asm.cbz_label(T2, need_span);
    asm.bind(have_span);
    // x1 = 1 when the block may hold old bytes
    asm.ldr_base(0, T2, SP_FREE);
    asm.cbz_label(0, bump);
    asm.ldr_base(T3, 0, 8);
    asm.str_base(T3, T2, SP_FREE);
    asm.sub_imm12(2, 0, 16);
    asm.mov_imm64(1, 1);
    asm.b_label(taken);
    asm.bind(bump);
    asm.ldr_base(2, T2, SP_BUMP);
    asm.add_imm12(0, 2, 16);
    asm.add_reg(T3, 0, T5);
    asm.str_base(T3, T2, SP_BUMP);
    asm.ldr_base(T6, T2, SP_DIRTY);
    asm.cmp_reg(2, T6);
    asm.cset(1, Cond::Cc);
    asm.cmp_reg(T3, T6);
    asm.csel(T6, T3, T6, Cond::Hi);
    asm.str_base(T6, T2, SP_DIRTY);
    asm.sub_reg(T3, 0, T2);
    asm.lsl_imm(T3, T3, 32);
    asm.orr_reg(T3, T3, T5);
    asm.str_base(T3, 2, 0);
    asm.bind(taken);
    asm.mov_imm64(T3, NATIVE_ALLOC_COOKIE_SPAN);
    asm.str_base(T3, 2, 8);
    asm.ldr_base(T3, T2, SP_LIVE);
    asm.add_imm12(T3, T3, 1);
    asm.str_base(T3, T2, SP_LIVE);
    // A span without a free block leaves the list. It is always the head here.
    asm.ldr_base(T3, T2, SP_FREE);
    asm.cbnz_label(T3, not_full);
    asm.ldr_base(T3, T2, SP_BUMP);
    asm.ldr_base(T6, T2, SP_END);
    asm.cmp_reg(T3, T6);
    asm.b_cond_label(Cond::Ne, not_full);
    asm.ldr_base(T3, T2, SP_NEXT);
    asm.str_base(T3, T1, 0);
    asm.cbz_label(T3, not_full);
    asm.mov_imm64(T6, 0);
    asm.str_base(T6, T3, SP_PREV);
    asm.bind(not_full);
    asm.ldr_base(T1, T0, DATA_OFF_HEAP_USED);
    asm.add_reg(T1, T1, T5);
    asm.str_base(T1, T0, DATA_OFF_HEAP_USED);
    if bounds {
        emit_update_heap_bounds_arm(asm);
    }
    if is_mt {
        emit_heap_unlock_arm(asm, T0, T6, T1);
    }
    let done = asm.new_label();
    let tail = asm.new_label();
    let wide = asm.new_label();
    let tail_loop = asm.new_label();
    asm.cbz_label(1, done);
    asm.ldr_sp_off(T5, 16);
    asm.add_reg(T5, 0, T5); // end
    asm.mov_reg(T2, 0);
    asm.emit(0x6F00_E400 | 16); // movi v16.2d, #0
    asm.add_imm12(T3, T2, 64);
    asm.bind(wide);
    asm.cmp_reg(T3, T5);
    asm.b_cond_label(Cond::Hi, tail);
    let stp_q = |imm: u32| 0xAD00_0000 | (imm << 15) | (16 << 10) | (u32::from(T2) << 5) | 16;
    asm.emit(stp_q(0));
    asm.emit(stp_q(2));
    asm.mov_reg(T2, T3);
    asm.add_imm12(T3, T3, 64);
    asm.b_label(wide);
    asm.bind(tail);
    asm.mov_imm64(T3, 0);
    asm.bind(tail_loop);
    asm.cmp_reg(T2, T5);
    asm.b_cond_label(Cond::Cs, done);
    asm.str_base(T3, T2, 0);
    asm.add_imm12(T2, T2, 8);
    asm.b_label(tail_loop);
    asm.bind(done);
    asm.ldp_fp_lr_post();
    asm.ret();

    asm.bind(need_span);
    let init = asm.new_label();
    let small = asm.new_label();
    let sized = asm.new_label();
    asm.mov_imm64(1, SPAN_LARGE_BYTES);
    asm.add_imm12(T3, T0, DATA_OFF_SPAN_CACHE as u32);
    asm.cmp_imm12(T4, 32);
    asm.b_cond_label(Cond::Cc, small);
    asm.add_imm12(T3, T3, 8);
    asm.b_label(sized);
    asm.bind(small);
    asm.mov_imm64(1, SPAN_SMALL_BYTES);
    asm.bind(sized);
    asm.ldr_base(T2, T3, 0);
    let map = asm.new_label();
    asm.cbz_label(T2, map);
    asm.ldr_base(T6, T2, SP_NEXT);
    asm.str_base(T6, T3, 0);
    asm.ldr_base(T6, T3, DATA_OFF_SPAN_COUNT - DATA_OFF_SPAN_CACHE);
    asm.sub_imm12(T6, T6, 1);
    asm.str_base(T6, T3, DATA_OFF_SPAN_COUNT - DATA_OFF_SPAN_CACHE);
    asm.b_label(init);
    asm.bind(map);
    asm.str_sp_off(1, 24);
    asm.mov_imm64(0, 0);
    asm.mov_imm64(2, 3);
    asm.mov_imm64(3, if is_darwin { 0x1002 } else { 0x22 });
    asm.mov_imm64(4, u64::MAX);
    asm.mov_imm64(5, 0);
    if is_darwin {
        asm.bl_sym("_mmap");
        asm.mov_imm64(T1, u64::MAX);
        asm.cmp_reg(0, T1);
        asm.b_cond_label(Cond::Eq, mmap_fail);
    } else {
        asm.mov_imm64(8, 222);
        asm.svc(0);
        asm.mov_imm64(T1, (-4095i64) as u64);
        asm.cmp_reg(0, T1);
        asm.b_cond_label(Cond::Cs, mmap_fail);
    }
    asm.mov_reg(T2, 0);
    asm.ldr_sp_off(1, 24);
    asm.ldr_sp_off(T5, 0);
    asm.ldr_sp_off(T4, 8);
    asm.adrp_add(T0, RelocTarget::Data(0));
    asm.str_base(1, T2, SP_BYTES);
    asm.ldr_base(T6, T0, DATA_OFF_SPAN_ALL);
    asm.str_base(T6, T2, SP_ALL_NEXT);
    let first = asm.new_label();
    asm.cbz_label(T6, first);
    asm.str_base(T2, T6, SP_ALL_PREV);
    asm.bind(first);
    asm.str_base(T2, T0, DATA_OFF_SPAN_ALL);
    asm.bind(init);
    asm.add_reg_lsl(T1, T0, T4, 3);
    asm.add_imm12(T1, T1, (DATA_OFF_SPAN_HEADS - 128) as u32);
    asm.mov_imm64(T6, 0);
    asm.str_base(T6, T2, SP_NEXT);
    asm.str_base(T6, T2, SP_PREV);
    asm.str_base(T6, T2, SP_FREE);
    asm.str_base(T2, T1, 0);
    asm.str_base(T1, T2, SP_CLASS); // address of the list head
    asm.add_imm12(T3, T2, SPAN_HDR);
    asm.str_base(T3, T2, SP_BUMP);
    asm.sub_imm12(1, 1, SPAN_HDR);
    asm.add_imm12(T6, T5, 16);
    asm.udiv_reg(1, 1, T6);
    asm.mul_reg(1, 1, T6);
    asm.add_reg(1, 1, T3);
    asm.str_base(1, T2, SP_END);
    asm.b_label(have_span);
}

/// Returns a block to its span (ADR 0222) and returns from the function.
/// x0 = payload, T0 = payload - 16, T3 = `[T0]`.
fn emit_span_free_arm(asm: &mut ArmAsm, is_mt: bool, is_darwin: bool) {
    let out = asm.new_label();
    let not_full = asm.new_label();
    let give_back = asm.new_label();
    if is_mt {
        emit_heap_lock_arm(asm, T2, T6, T4, T5);
    } else {
        asm.adrp_add(T2, RelocTarget::Data(0));
    }
    asm.lsr_imm(T1, T3, 32);
    asm.sub_reg(T1, 0, T1); // span
    asm.lsl_imm(T3, T3, 32);
    asm.lsr_imm(T3, T3, 32); // class bytes
    asm.mov_imm64(T4, 0);
    asm.str_base(T4, T0, 8); // a freed block has no cookie
    asm.str_base(T4, 0, 0); // and a count of 0, so that dropping it again does nothing
    asm.ldr_base(T5, T2, DATA_OFF_HEAP_USED);
    asm.cmp_reg(T5, T3);
    asm.sub_reg(T5, T5, T3);
    asm.csel(T5, T5, T4, Cond::Cs);
    asm.str_base(T5, T2, DATA_OFF_HEAP_USED);
    asm.ldr_base(T4, T1, SP_FREE);
    asm.str_base(T4, 0, 8);
    asm.str_base(0, T1, SP_FREE);
    asm.ldr_base(T3, T1, SP_LIVE);
    asm.sub_imm12(T3, T3, 1);
    asm.str_base(T3, T1, SP_LIVE);
    asm.cbnz_label(T4, not_full);
    asm.ldr_base(T4, T1, SP_BUMP);
    asm.ldr_base(T5, T1, SP_END);
    asm.cmp_reg(T4, T5);
    asm.b_cond_label(Cond::Ne, not_full);
    // Link the span again. A span holds 15 blocks or more, so it is not empty yet.
    asm.ldr_base(T5, T1, SP_CLASS);
    asm.ldr_base(T4, T5, 0);
    asm.str_base(T4, T1, SP_NEXT);
    asm.mov_imm64(T3, 0);
    asm.str_base(T3, T1, SP_PREV);
    let alone = asm.new_label();
    asm.cbz_label(T4, alone);
    asm.str_base(T1, T4, SP_PREV);
    asm.bind(alone);
    asm.str_base(T1, T5, 0);
    asm.b_label(out);
    asm.bind(not_full);
    asm.cbnz_label(T3, out);
    // Empty. The only span of its class with space stays in place.
    asm.ldr_base(T4, T1, SP_NEXT);
    asm.ldr_base(T5, T1, SP_PREV);
    asm.orr_reg(T3, T4, T5);
    asm.cbz_label(T3, out);
    emit_unlink_span_arm(asm);
    let large = asm.new_label();
    asm.ldr_base(T3, T1, SP_BYTES);
    asm.lsr_imm(T3, T3, 20); // 1 for a large span
    asm.mov_imm64(T5, SPAN_CACHE_MAX[1]);
    asm.cbnz_label(T3, large);
    asm.mov_imm64(T5, SPAN_CACHE_MAX[0]);
    asm.bind(large);
    asm.add_reg_lsl(T3, T2, T3, 3);
    asm.ldr_base(T4, T3, DATA_OFF_SPAN_COUNT);
    asm.cmp_reg(T4, T5);
    asm.b_cond_label(Cond::Cs, give_back);
    asm.add_imm12(T4, T4, 1);
    asm.str_base(T4, T3, DATA_OFF_SPAN_COUNT);
    asm.ldr_base(T4, T3, DATA_OFF_SPAN_CACHE);
    asm.str_base(T4, T1, SP_NEXT);
    asm.str_base(T1, T3, DATA_OFF_SPAN_CACHE);
    asm.bind(out);
    if is_mt {
        emit_heap_unlock_arm(asm, T2, T6, T4);
    }
    asm.ret();
    asm.bind(give_back);
    emit_unlink_arm(asm, T1, SP_ALL_NEXT, SP_ALL_PREV, DATA_OFF_SPAN_ALL);
    asm.mov_reg(0, T1);
    asm.ldr_base(1, T1, SP_BYTES);
    if is_mt {
        emit_heap_unlock_arm(asm, T2, T6, T4);
    }
    if is_darwin {
        asm.b_sym("_munmap");
    } else {
        asm.mov_imm64(8, 215);
        asm.svc(0);
        asm.ret();
    }
}

/// Unlinks the span T1 from the list of its class. Clobbers T3..T5.
fn emit_unlink_span_arm(asm: &mut ArmAsm) {
    let is_head = asm.new_label();
    let fix_next = asm.new_label();
    let done = asm.new_label();
    asm.ldr_base(T4, T1, SP_NEXT);
    asm.ldr_base(T5, T1, SP_PREV);
    asm.cbz_label(T5, is_head);
    asm.str_base(T4, T5, SP_NEXT);
    asm.b_label(fix_next);
    asm.bind(is_head);
    asm.ldr_base(T3, T1, SP_CLASS);
    asm.str_base(T4, T3, 0);
    asm.bind(fix_next);
    asm.cbz_label(T4, done);
    asm.str_base(T5, T4, SP_PREV);
    asm.bind(done);
}

fn emit_update_heap_bounds_arm(asm: &mut ArmAsm) {
    let skip = asm.new_label();
    asm.cbz_label(0, skip);
    asm.adrp_add(T0, RelocTarget::Data(0));
    asm.ldr_base(T1, T0, DATA_OFF_HEAP_MIN);
    let set_min = asm.new_label();
    let chk_max = asm.new_label();
    asm.cbz_label(T1, set_min);
    asm.cmp_reg(0, T1);
    asm.b_cond_label(Cond::Cc, set_min);
    asm.b_label(chk_max);
    asm.bind(set_min);
    asm.str_base(0, T0, DATA_OFF_HEAP_MIN);
    asm.bind(chk_max);
    asm.ldr_base(T2, T0, DATA_OFF_HEAP_MAX);
    asm.cmp_reg(0, T2);
    asm.b_cond_label(Cond::Ls, skip);
    asm.str_base(0, T0, DATA_OFF_HEAP_MAX);
    asm.bind(skip);
}

/// Takes one from the count of the candidate in `x0`, whose count word is in `T0`, or jumps to
/// `freed` when the word is 0. The candidate stays until the next collection, even at count 0
/// (ADR 0209). Clobbers `T0`..`T2`.
fn emit_candidate_dec_arm(asm: &mut ArmAsm, settings: CycleSettings, freed: usize) {
    asm.cbz_label(T0, freed);
    if settings.check {
        let counted = asm.new_label();
        asm.mov_imm64(T1, i64::from(i32::MIN) as u64);
        asm.cmp_reg(T0, T1);
        asm.b_cond_label(Cond::Ne, counted);
        asm.brk();
        asm.bind(counted);
    }
    asm.sub_imm12(T0, T0, 1);
    asm.strw_base(T0, 0, 0);
}

/// Root ADR 0165 `dec_to_zero(x0)`: decrements the reference count of the heap cell in `x0`
/// and leaves the cell in `x0` when the count reached zero, and `0` otherwise (not a heap
/// pointer, `rc <= 0`, or immortal). Clobbers `T0`..`T2` and calls no function.
fn emit_dec_to_zero_arm(asm: &mut ArmAsm, is_mt: bool, cycle: Option<CycleSettings>) {
    let zero = asm.new_label();
    let candidate = cycle.map(|settings| (asm.new_label(), settings));
    let done = asm.new_label();
    asm.cmp_imm12(0, 0xFFF);
    asm.b_cond_label(Cond::Le, zero);
    asm.mov_imm64(T0, 7);
    asm.and_reg(T1, 0, T0);
    asm.cbnz_label(T1, zero);
    if is_mt {
        let cas = asm.new_label();
        asm.bind(cas);
        asm.ldaxrw(T0, 0);
        asm.cmp_imm12(T0, 0);
        asm.b_cond_label(Cond::Le, zero);
        asm.mov_imm64(T1, i32::MAX as u64);
        asm.cmp_reg(T0, T1);
        asm.b_cond_label(Cond::Eq, zero);
        asm.mov_imm64(T2, 1);
        asm.sub_reg(T1, T0, T2);
        asm.stlxrw(T2, T1, 0);
        asm.cbnz_label(T2, cas);
        // Only the unique thread that decremented rc from 1 to 0 reclaims the cell.
        asm.cbnz_label(T1, zero);
    } else {
        asm.ldrsw_base(T0, 0, 0);
        asm.cmp_imm12(T0, 0);
        asm.b_cond_label(Cond::Le, candidate.map_or(zero, |(l, _)| l));
        asm.mov_imm64(T1, i32::MAX as u64);
        asm.cmp_reg(T0, T1);
        asm.b_cond_label(Cond::Eq, zero);
        asm.mov_imm64(T1, 1);
        asm.sub_reg(T0, T0, T1);
        asm.strw_base(T0, 0, 0);
        asm.cbnz_label(T0, zero);
    }
    asm.b_label(done);
    if let Some((candidate, settings)) = candidate {
        asm.bind(candidate);
        emit_candidate_dec_arm(asm, settings, zero);
    }
    asm.bind(zero);
    asm.mov_imm64(0, 0);
    asm.bind(done);
}

/// Root ADR 0165 `shape(cell)`: sets `base`, `n`, and `mask` so that slot `i < n` lives at
/// `cell + base + 8 i` and is dropped when `i >= 32 || (mask >> i) & 1 != 0`.
/// Clobbers `T0` and `T1`.
fn emit_drop_shape_arm(asm: &mut ArmAsm, cell: u8, base: u8, n: u8, mask: u8, has_mut_ops: bool) {
    let done = asm.new_label();
    let is_closure = asm.new_label();
    let is_tramp_more = asm.new_label();
    let is_thunk = asm.new_label();
    let is_array = asm.new_label();
    let narrow = asm.new_label();
    asm.ldrw_base(T0, cell, 4); // tag
    asm.mov_imm64(T1, u64::from(TAG_CLOSURE));
    asm.cmp_reg(T0, T1);
    asm.b_cond_label(Cond::Eq, is_closure);
    asm.mov_imm64(T1, u64::from(TAG_TRAMP_MORE));
    asm.cmp_reg(T0, T1);
    asm.b_cond_label(Cond::Eq, is_tramp_more);
    asm.mov_imm64(T1, u64::from(TAG_THUNK));
    asm.cmp_reg(T0, T1);
    asm.b_cond_label(Cond::Eq, is_thunk);
    if has_mut_ops {
        asm.mov_imm64(T1, u64::from(TAG_MUTARRAY));
        asm.cmp_reg(T0, T1);
        asm.b_cond_label(Cond::Eq, is_array);
    }

    // Other tags: fields from +16 under ptr_mask; constructors with arity > 32 trace every
    // field at index 32 and above.
    asm.mov_imm64(base, 16);
    asm.ldrw_base(n, cell, 8); // arity
    asm.ldrw_base(mask, cell, 12); // ptr_mask
    asm.cmp_imm12(n, 32);
    asm.b_cond_label(Cond::Le, narrow);
    for &non_con_tag in &[
        TAG_THUNK,
        TAG_BYTEARRAY,
        TAG_STRING,
        TAG_BIGINT,
        TAG_BOXED_I64,
        TAG_BOXED_F64,
        TAG_HOST_OPAQUE,
        TAG_TRAMP_DONE,
    ] {
        asm.mov_imm64(T1, u64::from(non_con_tag));
        asm.cmp_reg(T0, T1);
        asm.b_cond_label(Cond::Eq, narrow);
    }
    asm.b_label(done);
    asm.bind(narrow);
    // n = 32 - clz32(ptr_mask) = 64 - clz64(zero-extended ptr_mask)
    asm.clz_reg(n, mask);
    asm.mov_imm64(T1, 64);
    asm.sub_reg(n, T1, n);
    asm.b_label(done);

    asm.bind(is_closure);
    asm.mov_imm64(base, 32);
    asm.ldrw_base(n, cell, 8); // cap_count
    asm.mov_imm64(mask, 0xFFFF_FFFF);
    asm.b_label(done);

    asm.bind(is_tramp_more);
    asm.mov_imm64(base, 24);
    asm.ldrw_base(n, cell, 8); // cap_count
    asm.ldrw_base(T1, cell, 12); // non_ptr_mask
    asm.mov_imm64(mask, 0xFFFF_FFFF);
    asm.eor_reg(mask, mask, T1);
    asm.b_label(done);

    if has_mut_ops {
        asm.bind(is_array);
        asm.mov_imm64(base, 16);
        asm.ldrw_base(n, cell, 8); // len
        asm.mov_imm64(mask, 0xFFFF_FFFF);
        asm.b_label(done);
    }

    // TAG_THUNK: captures when unforced, the result when evaluated and result-traced.
    asm.bind(is_thunk);
    let not_unforced = asm.new_label();
    asm.mov_imm64(base, 24);
    asm.mov_imm64(mask, 0xFFFF_FFFF);
    asm.ldrw_base(T1, cell, 8); // state
    asm.cmp_imm12(T1, THUNK_STATE_UNFORCED);
    asm.b_cond_label(Cond::Ne, not_unforced);
    asm.ldrw_base(n, cell, 12); // meta
    asm.mov_imm64(T1, 0x7FFF_FFFF);
    asm.and_reg(n, n, T1); // cap_count
    asm.b_label(done);
    asm.bind(not_unforced);
    asm.mov_imm64(n, 0);
    asm.cmp_imm12(T1, THUNK_STATE_EVALUATED);
    asm.b_cond_label(Cond::Ne, done);
    asm.ldrw_base(n, cell, 12); // meta
    asm.lsr_imm(n, n, 31); // result_traced
    asm.bind(done);
}

/// `T0 = cell + base + (idx << 3)`.
fn emit_drop_slot_addr_arm(asm: &mut ArmAsm, cell: u8, base: u8, idx: u8) {
    asm.add_reg(T0, cell, base);
    asm.add_reg_lsl(T0, T0, idx, 3);
}

/// Root ADR 0165 reclamation for a cell (in `x0`) whose reference count just reached zero:
/// the pointer-reversal walk of the ADR's "アルゴリズム" section. Before descending into a
/// child that is not in the last slot, it writes `0x8000_0000 | i` into the cell's `rc` word
/// and the parent pointer into slot `i`; the call stack depth stays constant.
fn emit_drop_reclaim_arm(
    asm: &mut ArmAsm,
    is_mt: bool,
    has_mut_ops: bool,
    cycle: Option<CycleSettings>,
) {
    const B: u8 = 19;
    const PARENT: u8 = 20;
    const I: u8 = 21;
    const BASE: u8 = 22;
    const N: u8 = 23;
    const MASK: u8 = 24;
    const C: u8 = 25;
    const CBASE: u8 = 26;
    const CN: u8 = 27;
    const CMASK: u8 = 28;
    const SAVED: [u8; 10] = [B, PARENT, I, BASE, N, MASK, C, CBASE, CN, CMASK];

    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(80);
    for (k, &r) in SAVED.iter().enumerate() {
        asm.str_sp_off(r, k * 8);
    }
    asm.mov_reg(B, 0);
    asm.mov_imm64(PARENT, 0);
    asm.mov_imm64(I, 0);

    let reshape = asm.new_label();
    let scan = asm.new_label();
    let next = asm.new_label();
    let cell_done = asm.new_label();
    let descend = asm.new_label();
    let last = asm.new_label();
    let enter = asm.new_label();
    let exit = asm.new_label();

    asm.bind(reshape);
    emit_drop_shape_arm(asm, B, BASE, N, MASK, has_mut_ops);
    // Returning to a parent: I holds its scan word; restore the grandparent from the slot.
    asm.mov_imm64(T1, 0x8000_0000);
    asm.and_reg(T0, I, T1);
    asm.cbz_label(T0, scan);
    asm.eor_reg(I, I, T1);
    emit_drop_slot_addr_arm(asm, B, BASE, I);
    asm.ldr_base(PARENT, T0, 0);
    asm.add_imm12(I, I, 1);

    asm.bind(scan);
    asm.cmp_reg(I, N);
    asm.b_cond_label(Cond::Cs, cell_done);
    // is_ptr(i) = i >= 32 || (mask >> i) & 1
    let is_ptr = asm.new_label();
    asm.cmp_imm12(I, 32);
    asm.b_cond_label(Cond::Cs, is_ptr);
    asm.lsrv_reg(T0, MASK, I);
    asm.mov_imm64(T1, 1);
    asm.and_reg(T0, T0, T1);
    asm.cbz_label(T0, next);
    asm.bind(is_ptr);
    emit_drop_slot_addr_arm(asm, B, BASE, I);
    asm.ldr_base(0, T0, 0);
    emit_dec_to_zero_arm(asm, is_mt, cycle);
    asm.cbz_label(0, next);
    asm.mov_reg(C, 0);
    emit_drop_shape_arm(asm, C, CBASE, CN, CMASK, has_mut_ops);
    asm.cbnz_label(CN, descend);
    // A child without slots is freed without descending.
    asm.mov_reg(0, C);
    asm.bl_sym("__mimoid_free_cell");
    asm.b_label(next);

    asm.bind(descend);
    asm.add_imm12(T0, I, 1);
    asm.cmp_reg(T0, N);
    asm.b_cond_label(Cond::Cs, last);
    // Not the last slot: record the slot index and the parent, then descend.
    asm.mov_imm64(T1, 0x8000_0000);
    asm.orr_reg(T1, T1, I);
    asm.strw_base(T1, B, 0);
    emit_drop_slot_addr_arm(asm, B, BASE, I);
    asm.str_base(PARENT, T0, 0);
    asm.mov_reg(PARENT, B);
    asm.b_label(enter);
    // The last slot: nothing is left to scan in b, so free it before descending.
    asm.bind(last);
    asm.mov_reg(0, B);
    asm.bl_sym("__mimoid_free_cell");
    asm.bind(enter);
    asm.mov_reg(B, C);
    asm.mov_reg(BASE, CBASE);
    asm.mov_reg(N, CN);
    asm.mov_reg(MASK, CMASK);
    asm.mov_imm64(I, 0);
    asm.b_label(scan);

    asm.bind(next);
    asm.add_imm12(I, I, 1);
    asm.b_label(scan);

    asm.bind(cell_done);
    asm.mov_reg(0, B);
    asm.bl_sym("__mimoid_free_cell");
    asm.cbz_label(PARENT, exit);
    asm.mov_reg(B, PARENT);
    asm.ldrw_base(I, B, 0);
    asm.b_label(reshape);

    asm.bind(exit);
    for (k, &r) in SAVED.iter().enumerate() {
        asm.ldr_sp_off(r, k * 8);
    }
    asm.ldp_fp_lr_post();
    asm.ret();
}

fn emit_heap_lock_arm(asm: &mut ArmAsm, tmp_data: u8, tmp_addr: u8, tmp1: u8, tmp2: u8) {
    asm.adrp_add(tmp_data, RelocTarget::Data(0));
    asm.add_imm12(tmp_addr, tmp_data, DATA_OFF_HEAP_LOCK as u32);
    let spin = asm.new_label();
    let retry = asm.new_label();
    asm.bind(spin);
    asm.ldaxrw(tmp1, tmp_addr);
    asm.cbz_label(tmp1, retry);
    asm.yield_insn();
    asm.b_label(spin);
    asm.bind(retry);
    asm.mov_imm64(tmp1, 1);
    asm.stlxrw(tmp2, tmp1, tmp_addr);
    asm.cbnz_label(tmp2, spin);
}

fn emit_heap_unlock_arm(asm: &mut ArmAsm, tmp_data: u8, tmp_addr: u8, tmp1: u8) {
    asm.adrp_add(tmp_data, RelocTarget::Data(0));
    asm.add_imm12(tmp_addr, tmp_data, DATA_OFF_HEAP_LOCK as u32);
    asm.mov_imm64(tmp1, 0);
    asm.stlrw(tmp1, tmp_addr);
}

fn emit_str_ext_arm_helpers(asm: &mut ArmAsm, symbols: &mut Vec<NativeSymbol>) {
    // __mimoid_char_to_str(cp: x0) -> str: x0
    symbols.push(NativeSymbol {
        name: "__mimoid_char_to_str".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let cp_check_hi = asm.new_label();
    let cp_bad = asm.new_label();
    let cp_ok = asm.new_label();
    asm.mov_imm64(T0, 0x10_FFFF);
    asm.cmp_reg(0, T0);
    asm.b_cond_label(Cond::Hi, cp_bad);
    asm.mov_imm64(T0, 0xD800);
    asm.cmp_reg(0, T0);
    asm.b_cond_label(Cond::Cc, cp_ok);
    asm.mov_imm64(T0, 0xDFFF);
    asm.cmp_reg(0, T0);
    asm.b_cond_label(Cond::Hi, cp_ok);
    asm.b_label(cp_bad);
    asm.bind(cp_check_hi);
    asm.bind(cp_bad);
    asm.mov_imm64(0, 0xFFFD);
    asm.bind(cp_ok);

    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(16);
    asm.str_sp_off(19, 0);
    asm.mov_reg(19, 0);
    asm.mov_imm64(0, 24);
    asm.bl_sym("__mimoid_alloc");
    let c2s_done = asm.new_label();
    asm.cbz_label(0, c2s_done);
    asm.mov_imm64(T0, 1);
    asm.strw_base(T0, 0, 0);
    asm.mov_imm64(T0, u64::from(TAG_STRING));
    asm.strw_base(T0, 0, 4);
    asm.mov_imm64(T0, 0);
    asm.strw_base(T0, 0, 12);
    asm.str_base(T0, 0, 16);

    let enc2 = asm.new_label();
    let enc3 = asm.new_label();
    let enc4 = asm.new_label();
    let enc_done = asm.new_label();

    asm.mov_imm64(T0, 0x7F);
    asm.cmp_reg(19, T0);
    asm.b_cond_label(Cond::Hi, enc2);
    asm.mov_imm64(T1, 1);
    asm.strb_imm(19, 0, 16);
    asm.b_label(enc_done);

    asm.bind(enc2);
    asm.mov_imm64(T0, 0x7FF);
    asm.cmp_reg(19, T0);
    asm.b_cond_label(Cond::Hi, enc3);
    asm.mov_imm64(T1, 2);
    asm.lsr_imm(T2, 19, 6);
    asm.mov_imm64(T3, 0xC0);
    asm.orr_reg(T2, T2, T3);
    asm.strb_imm(T2, 0, 16);
    asm.mov_imm64(T3, 0x3F);
    asm.and_reg(T2, 19, T3);
    asm.mov_imm64(T3, 0x80);
    asm.orr_reg(T2, T2, T3);
    asm.strb_imm(T2, 0, 17);
    asm.b_label(enc_done);

    asm.bind(enc3);
    asm.mov_imm64(T0, 0xFFFF);
    asm.cmp_reg(19, T0);
    asm.b_cond_label(Cond::Hi, enc4);
    asm.mov_imm64(T1, 3);
    asm.lsr_imm(T2, 19, 12);
    asm.mov_imm64(T3, 0xE0);
    asm.orr_reg(T2, T2, T3);
    asm.strb_imm(T2, 0, 16);
    asm.lsr_imm(T2, 19, 6);
    asm.mov_imm64(T3, 0x3F);
    asm.and_reg(T2, T2, T3);
    asm.mov_imm64(T3, 0x80);
    asm.orr_reg(T2, T2, T3);
    asm.strb_imm(T2, 0, 17);
    asm.mov_imm64(T3, 0x3F);
    asm.and_reg(T2, 19, T3);
    asm.mov_imm64(T3, 0x80);
    asm.orr_reg(T2, T2, T3);
    asm.strb_imm(T2, 0, 18);
    asm.b_label(enc_done);

    asm.bind(enc4);
    asm.mov_imm64(T1, 4);
    asm.lsr_imm(T2, 19, 18);
    asm.mov_imm64(T3, 0xF0);
    asm.orr_reg(T2, T2, T3);
    asm.strb_imm(T2, 0, 16);
    asm.lsr_imm(T2, 19, 12);
    asm.mov_imm64(T3, 0x3F);
    asm.and_reg(T2, T2, T3);
    asm.mov_imm64(T3, 0x80);
    asm.orr_reg(T2, T2, T3);
    asm.strb_imm(T2, 0, 17);
    asm.lsr_imm(T2, 19, 6);
    asm.mov_imm64(T3, 0x3F);
    asm.and_reg(T2, T2, T3);
    asm.mov_imm64(T3, 0x80);
    asm.orr_reg(T2, T2, T3);
    asm.strb_imm(T2, 0, 18);
    asm.mov_imm64(T3, 0x3F);
    asm.and_reg(T2, 19, T3);
    asm.mov_imm64(T3, 0x80);
    asm.orr_reg(T2, T2, T3);
    asm.strb_imm(T2, 0, 19);

    asm.bind(enc_done);
    asm.strw_base(T1, 0, 8);
    asm.bind(c2s_done);
    asm.ldr_sp_off(19, 0);
    asm.ldp_fp_lr_post();
    asm.ret();

    // __mimoid_int_to_str(n: x0) -> str: x0
    symbols.push(NativeSymbol {
        name: "__mimoid_int_to_str".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(48);
    asm.str_sp_off(19, 0);
    asm.str_sp_off(20, 8);
    asm.str_sp_off(21, 16);
    let i2s_pos = asm.new_label();
    let i2s_count = asm.new_label();
    asm.cmp_imm12(0, 0);
    asm.b_cond_label(Cond::Ge, i2s_pos);
    asm.mov_imm64(20, 1);
    asm.mov_imm64(T0, 0);
    asm.sub_reg(19, T0, 0);
    asm.b_label(i2s_count);
    asm.bind(i2s_pos);
    asm.mov_imm64(20, 0);
    asm.mov_reg(19, 0);
    asm.bind(i2s_count);

    asm.mov_reg(T0, 19);
    asm.mov_imm64(21, 0);
    asm.mov_imm64(T1, 10);
    let cnt_loop = asm.new_label();
    asm.bind(cnt_loop);
    asm.add_imm12(21, 21, 1);
    asm.udiv_reg(T0, T0, T1);
    asm.cbnz_label(T0, cnt_loop);
    asm.add_reg(21, 21, 20);

    asm.mov_imm64(0, 40);
    asm.bl_sym("__mimoid_alloc");
    let i2s_ret = asm.new_label();
    asm.cbz_label(0, i2s_ret);
    asm.mov_imm64(T0, 1);
    asm.strw_base(T0, 0, 0);
    asm.mov_imm64(T0, u64::from(TAG_STRING));
    asm.strw_base(T0, 0, 4);
    asm.strw_base(21, 0, 8);
    asm.mov_imm64(T0, 0);
    asm.strw_base(T0, 0, 12);
    asm.str_base(T0, 0, 16);
    asm.str_base(T0, 0, 24);
    asm.str_base(T0, 0, 32);

    let no_minus = asm.new_label();
    asm.cbz_label(20, no_minus);
    asm.mov_imm64(T0, 45);
    asm.strb_imm(T0, 0, 16);
    asm.bind(no_minus);

    asm.mov_imm64(T6, 1);
    asm.sub_reg(T2, 21, T6); // idx = len - 1
    asm.mov_imm64(T1, 10);
    asm.add_imm12(T5, 0, 16);
    let dig_loop = asm.new_label();
    asm.bind(dig_loop);
    asm.udiv_reg(T3, 19, T1);
    asm.msub_reg(T4, T3, T1, 19);
    asm.add_imm12(T4, T4, 48);
    asm.strb_reg(T4, T5, T2);
    asm.mov_reg(19, T3);
    asm.sub_reg(T2, T2, T6);
    asm.cmp_reg(T2, 20);
    asm.b_cond_label(Cond::Ge, dig_loop);

    asm.bind(i2s_ret);
    asm.ldr_sp_off(19, 0);
    asm.ldr_sp_off(20, 8);
    asm.ldr_sp_off(21, 16);
    asm.ldp_fp_lr_post();
    asm.ret();

    // __mimoid_str_slice(s: x0, start: x1, req_len: x2) -> str: x0
    symbols.push(NativeSymbol {
        name: "__mimoid_str_slice".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(48);
    asm.str_sp_off(19, 0);
    asm.str_sp_off(20, 8);
    asm.str_sp_off(21, 16);
    asm.str_sp_off(22, 24);
    asm.mov_reg(19, 0);
    let s_nz = asm.new_label();
    let s_len_ok = asm.new_label();
    asm.cbnz_label(19, s_nz);
    asm.mov_imm64(T0, 0);
    asm.b_label(s_len_ok);
    asm.bind(s_nz);
    asm.ldrw_base(T0, 19, 8); // slen
    asm.bind(s_len_ok);

    // st in x20
    let st_pos = asm.new_label();
    let st_clamp = asm.new_label();
    let st_done = asm.new_label();
    asm.cmp_imm12(1, 0);
    asm.b_cond_label(Cond::Gt, st_pos);
    asm.mov_imm64(20, 0);
    asm.b_label(st_done);
    asm.bind(st_pos);
    asm.cmp_reg(1, T0);
    asm.b_cond_label(Cond::Lt, st_clamp);
    asm.mov_reg(20, T0);
    asm.b_label(st_done);
    asm.bind(st_clamp);
    asm.mov_reg(20, 1);
    asm.bind(st_done);

    // ln in x21
    asm.sub_reg(21, T0, 20); // max = slen - st
    let ln_pos = asm.new_label();
    let ln_done = asm.new_label();
    asm.cmp_imm12(2, 0);
    asm.b_cond_label(Cond::Gt, ln_pos);
    asm.mov_imm64(21, 0);
    asm.b_label(ln_done);
    asm.bind(ln_pos);
    asm.cmp_reg(2, 21);
    asm.b_cond_label(Cond::Ge, ln_done);
    asm.mov_reg(21, 2);
    asm.bind(ln_done);

    // alloc_sz in x22 = 16 + ((ln + 7) & !7)
    asm.add_imm12(T0, 21, 7);
    asm.mov_imm64(T1, !7i64 as u64);
    asm.and_reg(T0, T0, T1);
    asm.add_imm12(22, T0, 16);
    asm.mov_reg(0, 22);
    asm.bl_sym("__mimoid_alloc");
    let sl_ret = asm.new_label();
    asm.cbz_label(0, sl_ret);
    asm.mov_imm64(T0, 1);
    asm.strw_base(T0, 0, 0);
    asm.mov_imm64(T0, u64::from(TAG_STRING));
    asm.strw_base(T0, 0, 4);
    asm.strw_base(21, 0, 8);
    asm.mov_imm64(T0, 0);
    asm.strw_base(T0, 0, 12);

    // Zero payload 8-byte words
    asm.mov_imm64(T2, 16);
    let sl_zero = asm.new_label();
    let sl_zero_done = asm.new_label();
    asm.bind(sl_zero);
    asm.cmp_reg(T2, 22);
    asm.b_cond_label(Cond::Ge, sl_zero_done);
    asm.add_reg(T3, 0, T2);
    asm.str_base(T0, T3, 0);
    asm.add_imm12(T2, T2, 8);
    asm.b_label(sl_zero);
    asm.bind(sl_zero_done);

    // Copy ln bytes from s + 16 + st to out + 16
    asm.cbz_label(21, sl_ret);
    asm.add_imm12(T0, 19, 16);
    asm.add_reg(T0, T0, 20);
    asm.add_imm12(T1, 0, 16);
    asm.mov_imm64(T2, 0);
    let sl_cp = asm.new_label();
    asm.bind(sl_cp);
    asm.cmp_reg(T2, 21);
    asm.b_cond_label(Cond::Ge, sl_ret);
    asm.ldrb_reg(T3, T0, T2);
    asm.strb_reg(T3, T1, T2);
    asm.add_imm12(T2, T2, 1);
    asm.b_label(sl_cp);

    asm.bind(sl_ret);
    asm.ldr_sp_off(19, 0);
    asm.ldr_sp_off(20, 8);
    asm.ldr_sp_off(21, 16);
    asm.ldr_sp_off(22, 24);
    asm.ldp_fp_lr_post();
    asm.ret();
}

fn emit_ensure_limits_arm(asm: &mut ArmAsm, opts: &CompileOptions) {
    asm.adrp_add(T0, RelocTarget::Data(0));
    asm.ldr_base(T1, T0, DATA_OFF_INITED);
    let already = asm.new_label();
    asm.cbnz_label(T1, already);
    asm.mov_imm64(T1, 1);
    asm.str_base(T1, T0, DATA_OFF_INITED);
    asm.mov_imm64(T1, opts.limits.default_step_limit.max(0) as u64);
    asm.str_base(T1, T0, DATA_OFF_FUEL);
    let depth = if opts.limits.default_depth_limit == 0 {
        i64::MAX as u64
    } else {
        u64::from(opts.limits.default_depth_limit)
    };
    asm.mov_imm64(T1, depth);
    asm.str_base(T1, T0, DATA_OFF_DEPTH);
    asm.mov_imm64(T1, opts.limits.heap_limit_bytes.unwrap_or(0));
    asm.str_base(T1, T0, DATA_OFF_HEAP_LIMIT);
    asm.mov_imm64(T1, 0);
    asm.str_base(T1, T0, DATA_OFF_HEAP_USED);
    asm.str_base(T1, T0, DATA_OFF_ERR);
    asm.bind(already);
}

fn emit_exact_int_arm_helpers(
    asm: &mut ArmAsm,
    symbols: &mut Vec<NativeSymbol>,
    opts: &CompileOptions,
    emit_exe: bool,
) {
    // 1. __mimoid_exact_unpack(x: x0, dst: x1) -> hdr: x0
    symbols.push(NativeSymbol {
        name: "__mimoid_exact_unpack".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.mov_imm64(T0, 1);
    asm.and_reg(T0, 0, T0);
    let unp_heap = asm.new_label();
    let unp_zero = asm.new_label();
    let unp_neg = asm.new_label();
    asm.cbz_label(T0, unp_heap);
    asm.asr_imm(T0, 0, 1);
    asm.cbz_label(T0, unp_zero);
    asm.cmp_imm12(T0, 0);
    asm.b_cond_label(Cond::Lt, unp_neg);
    asm.str_base(T0, 1, 0);
    asm.mov_imm64(0, 1);
    asm.ret();
    asm.bind(unp_neg);
    asm.mov_imm64(T1, 0);
    asm.sub_reg(T0, T1, T0);
    asm.str_base(T0, 1, 0);
    asm.mov_imm64(0, 0x8000_0001);
    asm.ret();
    asm.bind(unp_zero);
    asm.mov_imm64(0, 0);
    asm.ret();
    asm.bind(unp_heap);
    asm.cbz_label(0, unp_zero);
    asm.ldrw_base(T0, 0, 8);
    asm.mov_imm64(T1, 0x7FFF_FFFF);
    asm.and_reg(T1, T0, T1);
    asm.mov_imm64(T2, 0);
    let unp_loop = asm.new_label();
    let unp_done = asm.new_label();
    asm.bind(unp_loop);
    asm.cmp_reg(T2, T1);
    asm.b_cond_label(Cond::Ge, unp_done);
    asm.lsl_imm(T3, T2, 3);
    asm.add_reg(T4, 0, T3);
    asm.ldr_base(T4, T4, 16);
    asm.add_reg(T5, 1, T3);
    asm.str_base(T4, T5, 0);
    asm.add_imm12(T2, T2, 1);
    asm.b_label(unp_loop);
    asm.bind(unp_done);
    asm.mov_reg(0, T0);
    asm.ret();

    // 2. __mimoid_exact_cmp_mag(a: x0, alen: x1, b: x2, blen: x3) -> -1|0|1 in x0
    symbols.push(NativeSymbol {
        name: "__mimoid_exact_cmp_mag".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let cm_pos = asm.new_label();
    let cm_neg = asm.new_label();
    let cm_eq = asm.new_label();
    let cm_loop = asm.new_label();
    asm.cmp_reg(1, 3);
    asm.b_cond_label(Cond::Hi, cm_pos);
    asm.b_cond_label(Cond::Cc, cm_neg);
    asm.cbz_label(1, cm_eq);
    asm.mov_imm64(T0, 1);
    asm.sub_reg(T1, 1, T0);
    asm.bind(cm_loop);
    asm.lsl_imm(T2, T1, 3);
    asm.add_reg(T3, 0, T2);
    asm.ldr_base(T3, T3, 0);
    asm.add_reg(T4, 2, T2);
    asm.ldr_base(T4, T4, 0);
    asm.cmp_reg(T3, T4);
    asm.b_cond_label(Cond::Hi, cm_pos);
    asm.b_cond_label(Cond::Cc, cm_neg);
    asm.cbz_label(T1, cm_eq);
    asm.sub_reg(T1, T1, T0);
    asm.b_label(cm_loop);
    asm.bind(cm_pos);
    asm.mov_imm64(0, 1);
    asm.ret();
    asm.bind(cm_neg);
    asm.mov_imm64(0, u64::MAX);
    asm.ret();
    asm.bind(cm_eq);
    asm.mov_imm64(0, 0);
    asm.ret();

    // 3. __mimoid_exact_pack(src: x0, len: x1, neg: x2) -> val: x0
    symbols.push(NativeSymbol {
        name: "__mimoid_exact_pack".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(48);
    asm.str_sp_off(19, 0);
    asm.str_sp_off(20, 8);
    asm.str_sp_off(21, 16);
    asm.mov_reg(19, 0);
    asm.mov_reg(20, 1);
    asm.mov_reg(21, 2);
    let pk_trim = asm.new_label();
    let pk_trim_done = asm.new_label();
    let pk_zero = asm.new_label();
    let pk_neg = asm.new_label();
    let pk_heap = asm.new_label();
    let pk_done = asm.new_label();
    asm.bind(pk_trim);
    asm.cbz_label(20, pk_zero);
    asm.mov_imm64(T0, 1);
    asm.sub_reg(T0, 20, T0);
    asm.lsl_imm(T1, T0, 3);
    asm.add_reg(T2, 19, T1);
    asm.ldr_base(T3, T2, 0);
    asm.cbnz_label(T3, pk_trim_done);
    asm.mov_reg(20, T0);
    asm.b_label(pk_trim);
    asm.bind(pk_trim_done);
    asm.cmp_imm12(20, 1);
    asm.b_cond_label(Cond::Ne, pk_heap);
    asm.ldr_base(T0, 19, 0);
    asm.cbnz_label(21, pk_neg);
    asm.mov_imm64(T1, 0x3FFF_FFFF_FFFF_FFFF);
    asm.cmp_reg(T0, T1);
    asm.b_cond_label(Cond::Hi, pk_heap);
    asm.lsl_imm(0, T0, 1);
    asm.mov_imm64(T2, 1);
    asm.orr_reg(0, 0, T2);
    asm.b_label(pk_done);
    asm.bind(pk_neg);
    asm.mov_imm64(T1, 0x4000_0000_0000_0000);
    asm.cmp_reg(T0, T1);
    asm.b_cond_label(Cond::Hi, pk_heap);
    asm.mov_imm64(T2, 0);
    asm.sub_reg(0, T2, T0);
    asm.lsl_imm(0, 0, 1);
    asm.mov_imm64(T2, 1);
    asm.orr_reg(0, 0, T2);
    asm.b_label(pk_done);
    asm.bind(pk_zero);
    asm.mov_imm64(0, 1);
    asm.b_label(pk_done);
    asm.bind(pk_heap);
    asm.cmp_imm12(20, 64);
    let pk_alloc_ok = asm.new_label();
    asm.b_cond_label(Cond::Ls, pk_alloc_ok);
    // Stops like `SsaTerm::RuntimeFail`, except that a metered `StructuredError` library goes on
    // with 0 (root ADR 0170).
    if emit_exe {
        asm.mov_imm64(0, NATIVE_ERR_NUMERIC_OVERFLOW);
        asm.bl_sym("__mimoid_runtime_fail");
        asm.brk();
    } else {
        asm.adrp_add(T0, RelocTarget::Data(0));
        asm.mov_imm64(T1, NATIVE_ERR_NUMERIC_OVERFLOW);
        asm.str_base(T1, T0, DATA_OFF_ERR);
        if exact_overflow_continues(&opts.limits) {
            asm.b_label(pk_zero);
        } else {
            asm.brk();
        }
    }
    asm.bind(pk_alloc_ok);
    asm.lsl_imm(0, 20, 3);
    asm.add_imm12(0, 0, 16);
    asm.bl_sym("__mimoid_alloc");
    asm.cbz_label(0, pk_zero);
    asm.mov_imm64(T0, 1);
    asm.strw_base(T0, 0, 0);
    asm.mov_imm64(T0, u64::from(TAG_BIGINT));
    asm.strw_base(T0, 0, 4);
    asm.lsl_imm(T0, 21, 31);
    asm.orr_reg(T0, T0, 20);
    asm.strw_base(T0, 0, 8);
    asm.mov_imm64(T0, 0);
    asm.strw_base(T0, 0, 12);
    let pk_cp = asm.new_label();
    let pk_cp_done = asm.new_label();
    asm.bind(pk_cp);
    asm.cmp_reg(T0, 20);
    asm.b_cond_label(Cond::Ge, pk_cp_done);
    asm.lsl_imm(T1, T0, 3);
    asm.add_reg(T2, 19, T1);
    asm.ldr_base(T3, T2, 0);
    asm.add_reg(T4, 0, T1);
    asm.str_base(T3, T4, 16);
    asm.add_imm12(T0, T0, 1);
    asm.b_label(pk_cp);
    asm.bind(pk_cp_done);
    asm.bind(pk_done);
    asm.ldr_sp_off(19, 0);
    asm.ldr_sp_off(20, 8);
    asm.ldr_sp_off(21, 16);
    asm.ldp_fp_lr_post();
    asm.ret();

    // 4. __mimoid_exact_neg(x: x0) -> val: x0
    symbols.push(NativeSymbol {
        name: "__mimoid_exact_neg".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(528);
    asm.mov_reg(1, REG_SP);
    asm.bl_sym("__mimoid_exact_unpack");
    asm.mov_imm64(T0, 0x7FFF_FFFF);
    asm.and_reg(1, 0, T0);
    asm.lsr_imm(2, 0, 31);
    let ng_skip = asm.new_label();
    asm.cbz_label(1, ng_skip);
    asm.mov_imm64(T0, 1);
    asm.eor_reg(2, 2, T0);
    asm.bind(ng_skip);
    asm.mov_reg(0, REG_SP);
    asm.bl_sym("__mimoid_exact_pack");
    asm.ldp_fp_lr_post();
    asm.ret();

    // 5. __mimoid_exact_cmp(a: x0, b: x1) -> -1|0|1 in x0
    symbols.push(NativeSymbol {
        name: "__mimoid_exact_cmp".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(1056);
    asm.str_sp_off(19, 1024);
    asm.str_sp_off(20, 1032);
    asm.str_sp_off(21, 1040);
    asm.mov_reg(19, 1);
    asm.mov_reg(1, REG_SP);
    asm.bl_sym("__mimoid_exact_unpack");
    asm.mov_reg(20, 0);
    asm.mov_reg(0, 19);
    asm.add_imm12(1, REG_SP, 512);
    asm.bl_sym("__mimoid_exact_unpack");
    asm.mov_reg(21, 0);
    asm.mov_imm64(T0, 0x7FFF_FFFF);
    asm.and_reg(1, 20, T0); // la
    asm.and_reg(3, 21, T0); // lb
    asm.lsr_imm(T1, 20, 31); // na
    asm.lsr_imm(T2, 21, 31); // nb
    let ec_diff_sign = asm.new_label();
    let ec_neg_a = asm.new_label();
    let ec_done = asm.new_label();
    asm.cmp_reg(T1, T2);
    asm.b_cond_label(Cond::Ne, ec_diff_sign);
    asm.mov_reg(0, REG_SP);
    asm.add_imm12(2, REG_SP, 512);
    asm.bl_sym("__mimoid_exact_cmp_mag");
    asm.lsr_imm(T1, 20, 31);
    asm.cbz_label(T1, ec_done);
    asm.mov_imm64(T2, 0);
    asm.sub_reg(0, T2, 0);
    asm.b_label(ec_done);
    asm.bind(ec_diff_sign);
    asm.cbnz_label(T1, ec_neg_a);
    asm.mov_imm64(0, 1);
    asm.b_label(ec_done);
    asm.bind(ec_neg_a);
    asm.mov_imm64(0, u64::MAX);
    asm.bind(ec_done);
    asm.ldr_sp_off(19, 1024);
    asm.ldr_sp_off(20, 1032);
    asm.ldr_sp_off(21, 1040);
    asm.ldp_fp_lr_post();
    asm.ret();

    // 6. __mimoid_exact_arith(a: x0, b: x1, op: x2) -> val: x0
    // Frame: [0..512]=buf_a, [512..1024]=buf_b, [1024..2048]=buf_out, [2048..2104]=x19..x25
    symbols.push(NativeSymbol {
        name: "__mimoid_exact_arith".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(2112);
    for (idx, reg) in [19u8, 20, 21, 22, 23, 24, 25].iter().enumerate() {
        asm.str_sp_off(*reg, 2048 + idx * 8);
    }
    asm.mov_reg(19, 1); // b
    asm.mov_reg(20, 2); // op
    asm.mov_reg(1, REG_SP);
    asm.bl_sym("__mimoid_exact_unpack");
    asm.mov_reg(21, 0); // hdr_a
    asm.mov_reg(0, 19);
    asm.add_imm12(1, REG_SP, 512);
    asm.bl_sym("__mimoid_exact_unpack");
    asm.mov_reg(22, 0); // hdr_b
    asm.mov_imm64(T0, 0x7FFF_FFFF);
    asm.and_reg(T1, 21, T0); // la
    asm.and_reg(T2, 22, T0); // lb
    asm.lsr_imm(22, 22, 31); // nb
    asm.lsr_imm(21, 21, 31); // na
    asm.mov_reg(23, T1); // x23 = la
    asm.mov_reg(24, T2); // x24 = lb
    // Flip nb when op == Sub (1) && lb != 0
    asm.cmp_imm12(20, 1);
    let ea_no_flip = asm.new_label();
    asm.b_cond_label(Cond::Ne, ea_no_flip);
    asm.cbz_label(24, ea_no_flip);
    asm.mov_imm64(T0, 1);
    asm.eor_reg(22, 22, T0);
    asm.bind(ea_no_flip);

    // Register state here: x20=op, x21=na, x22=nb, x23=la, x24=lb
    let ea_mul = asm.new_label();
    let ea_diff = asm.new_label();
    let ea_pack = asm.new_label();
    asm.cmp_imm12(20, 2);
    asm.b_cond_label(Cond::Eq, ea_mul);

    asm.cmp_reg(21, 22);
    asm.b_cond_label(Cond::Ne, ea_diff);

    // Same-sign add magnitudes: out_len = max(la, lb) (+ carry), out_neg = na
    asm.cmp_reg(23, 24);
    asm.csel(19, 23, 24, Cond::Ge); // x19 = max_len
    asm.mov_imm64(20, 0); // i
    asm.mov_imm64(25, 0); // carry
    let add_loop = asm.new_label();
    let add_done = asm.new_label();
    asm.bind(add_loop);
    asm.cmp_reg(20, 19);
    asm.b_cond_label(Cond::Ge, add_done);
    asm.mov_imm64(T0, 0);
    asm.cmp_reg(20, 23);
    let add_skip_a = asm.new_label();
    asm.b_cond_label(Cond::Ge, add_skip_a);
    asm.lsl_imm(T1, 20, 3);
    asm.add_reg(T2, REG_SP, T1);
    asm.ldr_base(T0, T2, 0);
    asm.bind(add_skip_a);
    asm.mov_imm64(T1, 0);
    asm.cmp_reg(20, 24);
    let add_skip_b = asm.new_label();
    asm.b_cond_label(Cond::Ge, add_skip_b);
    asm.lsl_imm(T2, 20, 3);
    asm.add_reg(T3, REG_SP, T2);
    asm.ldr_base(T1, T3, 512);
    asm.bind(add_skip_b);
    asm.add_reg(T2, T0, 25);
    asm.cmp_reg(T2, T0);
    asm.cset(T3, Cond::Cc);
    asm.add_reg(T4, T2, T1);
    asm.cmp_reg(T4, T1);
    asm.cset(T5, Cond::Cc);
    asm.orr_reg(25, T3, T5);
    asm.lsl_imm(T2, 20, 3);
    asm.add_reg(T3, REG_SP, T2);
    asm.str_base(T4, T3, 1024);
    asm.add_imm12(20, 20, 1);
    asm.b_label(add_loop);
    asm.bind(add_done);
    asm.mov_reg(1, 19); // out_len
    let add_no_carry = asm.new_label();
    asm.cbz_label(25, add_no_carry);
    asm.lsl_imm(T0, 19, 3);
    asm.add_reg(T1, REG_SP, T0);
    asm.str_base(25, T1, 1024);
    asm.add_imm12(1, 1, 1);
    asm.bind(add_no_carry);
    asm.mov_reg(2, 21); // out_neg = na
    asm.b_label(ea_pack);

    // Different signs: compare magnitudes
    asm.bind(ea_diff);
    asm.mov_reg(0, REG_SP);
    asm.mov_reg(1, 23);
    asm.add_imm12(2, REG_SP, 512);
    asm.mov_reg(3, 24);
    asm.bl_sym("__mimoid_exact_cmp_mag");
    let diff_zero = asm.new_label();
    let diff_b_gt = asm.new_label();
    let diff_sub = asm.new_label();
    asm.cbz_label(0, diff_zero);
    asm.cmp_imm12(0, 0);
    asm.b_cond_label(Cond::Lt, diff_b_gt);
    // |a| > |b|: big = buf_a (sp), blen = la, small = buf_b (sp+512), slen = lb, out_neg = na
    asm.mov_reg(19, REG_SP);
    asm.mov_reg(20, 23);
    asm.add_imm12(T6, REG_SP, 512);
    asm.mov_reg(23, 24); // slen in x23
    asm.mov_reg(24, 21); // out_neg in x24
    asm.b_label(diff_sub);
    asm.bind(diff_b_gt);
    asm.add_imm12(19, REG_SP, 512);
    asm.mov_reg(20, 24);
    asm.mov_reg(T6, REG_SP);
    // slen already in x23 (la)
    asm.mov_reg(24, 22); // out_neg = nb
    asm.bind(diff_sub);
    asm.mov_imm64(21, 0); // i
    asm.mov_imm64(25, 0); // borrow
    // Save small pointer in x22 (safe from loop)
    asm.mov_reg(22, T6);
    let sub_loop = asm.new_label();
    let sub_done = asm.new_label();
    asm.bind(sub_loop);
    asm.cmp_reg(21, 20);
    asm.b_cond_label(Cond::Ge, sub_done);
    asm.lsl_imm(T0, 21, 3);
    asm.add_reg(T1, 19, T0);
    asm.ldr_base(T1, T1, 0); // va = big[i]
    asm.mov_imm64(T2, 0);
    asm.cmp_reg(21, 23);
    let sub_skip_s = asm.new_label();
    asm.b_cond_label(Cond::Ge, sub_skip_s);
    asm.add_reg(T3, 22, T0);
    asm.ldr_base(T2, T3, 0); // vb = small[i]
    asm.bind(sub_skip_s);
    asm.sub_reg(T3, T1, 25);
    asm.cmp_reg(T1, 25);
    asm.cset(T4, Cond::Cc);
    asm.sub_reg(T5, T3, T2);
    asm.cmp_reg(T3, T2);
    asm.cset(T6, Cond::Cc);
    asm.orr_reg(25, T4, T6);
    asm.add_reg(T1, REG_SP, T0);
    asm.str_base(T5, T1, 1024);
    asm.add_imm12(21, 21, 1);
    asm.b_label(sub_loop);
    asm.bind(sub_done);
    asm.mov_reg(1, 20);
    asm.mov_reg(2, 24);
    asm.b_label(ea_pack);

    asm.bind(diff_zero);
    asm.mov_imm64(1, 0);
    asm.mov_imm64(2, 0);
    asm.b_label(ea_pack);

    // Mul: x21=na, x22=nb, x23=la, x24=lb
    asm.bind(ea_mul);
    asm.cbz_label(23, diff_zero);
    asm.cbz_label(24, diff_zero);
    asm.add_reg(19, 23, 24); // out_len = la + lb
    // Zero buf_out[0..out_len]
    asm.mov_imm64(T0, 0);
    asm.mov_imm64(T1, 0);
    let mul_zloop = asm.new_label();
    let mul_zdone = asm.new_label();
    asm.bind(mul_zloop);
    asm.cmp_reg(T0, 19);
    asm.b_cond_label(Cond::Ge, mul_zdone);
    asm.lsl_imm(T2, T0, 3);
    asm.add_reg(T3, REG_SP, T2);
    asm.str_base(T1, T3, 1024);
    asm.add_imm12(T0, T0, 1);
    asm.b_label(mul_zloop);
    asm.bind(mul_zdone);

    asm.eor_reg(21, 21, 22); // out_neg = na ^ nb (kept in x21)
    asm.mov_imm64(22, 0); // i = x22
    let mul_i_loop = asm.new_label();
    let mul_i_done = asm.new_label();
    let mul_j_loop = asm.new_label();
    let mul_j_done = asm.new_label();
    asm.bind(mul_i_loop);
    asm.cmp_reg(22, 23);
    asm.b_cond_label(Cond::Ge, mul_i_done);
    asm.lsl_imm(T0, 22, 3);
    asm.add_reg(T1, REG_SP, T0);
    asm.ldr_base(25, T1, 0); // x25 = a[i]
    asm.mov_imm64(20, 0); // j = x20
    asm.mov_imm64(T6, 0); // carry = T6
    asm.bind(mul_j_loop);
    asm.cmp_reg(20, 24);
    asm.b_cond_label(Cond::Ge, mul_j_done);
    asm.lsl_imm(T0, 20, 3);
    asm.add_reg(T1, REG_SP, T0);
    asm.ldr_base(T0, T1, 512); // T0 = b[j]
    asm.mul_reg(T1, 25, T0); // lo
    asm.umulh_reg(T2, 25, T0); // hi
    asm.add_reg(T3, T1, T6); // s1 = lo + carry
    asm.cmp_reg(T3, T1);
    asm.cset(T4, Cond::Cc); // c1
    asm.add_reg(T5, 22, 20); // i + j
    asm.lsl_imm(T5, T5, 3);
    asm.add_reg(T5, REG_SP, T5);
    asm.ldr_base(T0, T5, 1024); // old = out[i+j]
    asm.add_reg(T1, T3, T0); // s2 = s1 + old
    asm.str_base(T1, T5, 1024);
    asm.cmp_reg(T1, T3);
    asm.cset(T5, Cond::Cc); // c2
    asm.add_reg(T6, T2, T4);
    asm.add_reg(T6, T6, T5); // carry = hi + c1 + c2
    asm.add_imm12(20, 20, 1);
    asm.b_label(mul_j_loop);
    asm.bind(mul_j_done);
    asm.add_reg(T0, 22, 24);
    asm.lsl_imm(T0, T0, 3);
    asm.add_reg(T0, REG_SP, T0);
    asm.str_base(T6, T0, 1024); // out[i + lb] = carry
    asm.add_imm12(22, 22, 1);
    asm.b_label(mul_i_loop);
    asm.bind(mul_i_done);
    asm.mov_reg(1, 19);
    asm.mov_reg(2, 21);

    asm.bind(ea_pack);
    asm.add_imm12(0, REG_SP, 1024);
    asm.bl_sym("__mimoid_exact_pack");
    for (idx, reg) in [19u8, 20, 21, 22, 23, 24, 25].iter().enumerate() {
        asm.ldr_sp_off(*reg, 2048 + idx * 8);
    }
    asm.ldp_fp_lr_post();
    asm.ret();
}

/// The captures of a closure of `target` that a second owner has to count.
pub(crate) fn captured_pointers(target: &SsaFunc) -> impl Iterator<Item = usize> + '_ {
    let captures = target.params.len().saturating_sub(1);
    (0..captures).filter(|&i| {
        let ty = target.vreg_types.get(target.params[i]);
        ty.is_none_or(|t| t.may_be_heap_ptr())
    })
}

fn closures_consume() -> bool {
    mimoid_ir::mssa::closures_consume()
}

/// Prototype D. The adapter of a step function borrows the closure and the argument, any other
/// one consumes them; the target gets a reference for each parameter that it owns.
fn emit_owning_adapter(asm: &mut ArmAsm, target: &SsaFunc, target_sym: &str, in_place: bool) {
    let arity = target.params.len();
    let step = target.returns_bounce;
    let all_owned = target.borrowed_params.is_empty();
    let extra = arity.saturating_sub(8);
    let args_at = extra * 8;
    let frame = (args_at + arity * 8 + 24 + 15) & !15;
    let clo_at = args_at + arity * 8;
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(frame as u32);
    asm.str_sp_off(0, clo_at);
    asm.str_sp_off(1, clo_at + 8);
    for i in 0..arity {
        if i + 1 == arity {
            asm.str_sp_off(1, args_at + i * 8);
        } else {
            asm.ldr_base(T0, 0, 32 + i * 8);
            asm.str_sp_off(T0, args_at + i * 8);
        }
    }
    let consume = all_owned && !step;
    if consume && in_place {
        // Only a plain count above 1 is handled here: the closure stays alive for its owner.
        let open = asm.new_label();
        let opened = asm.new_label();
        let kept = asm.new_label();
        asm.ldrsw_base(T0, 0, 0);
        asm.cmp_imm12(T0, 1);
        asm.b_cond_label(Cond::Le, open);
        asm.mov_imm64(T1, i32::MAX as u64);
        asm.cmp_reg(T0, T1);
        asm.b_cond_label(Cond::Eq, kept);
        asm.sub_imm12(T0, T0, 1);
        asm.strw_base(T0, 0, 0);
        asm.bind(kept);
        for i in captured_pointers(target) {
            asm.ldr_sp_off(0, args_at + i * 8);
            asm.bl_sym("__mimoid_dup");
        }
        asm.b_label(opened);
        asm.bind(open);
        asm.bl_sym("__mimoid_closure_open");
        asm.bind(opened);
    } else if consume {
        asm.bl_sym("__mimoid_closure_open");
    } else {
        for i in (0..arity).filter(|i| !target.borrowed_params.contains(i)) {
            asm.ldr_sp_off(0, args_at + i * 8);
            asm.bl_sym("__mimoid_dup");
        }
    }
    for i in 8..arity {
        asm.ldr_sp_off(T0, args_at + i * 8);
        asm.str_sp_off(T0, (i - 8) * 8);
    }
    for i in 0..arity.min(8) {
        asm.ldr_sp_off(i as u8, args_at + i * 8);
    }
    if (consume || step) && extra == 0 {
        asm.ldp_fp_lr_post();
        asm.b_sym(target_sym);
        return;
    }
    asm.bl_sym(target_sym);
    if !consume && !step {
        asm.str_sp_off(0, clo_at + 16);
        asm.ldr_sp_off(0, clo_at);
        asm.bl_sym("__mimoid_drop");
        asm.ldr_sp_off(0, clo_at + 8);
        asm.bl_sym("__mimoid_drop");
        asm.ldr_sp_off(0, clo_at + 16);
    }
    asm.ldp_fp_lr_post();
    asm.ret();
}

fn emit_closure_adapter(asm: &mut ArmAsm, target: &SsaFunc, target_sym: &str, is_mt: bool) {
    if closures_consume() {
        let in_place = !is_mt && mimoid_ir::mssa::closures_open_in_place();
        emit_owning_adapter(asm, target, target_sym, in_place);
        return;
    }
    // fn(clo: x0, arg: x1) -> i64
    let arity = target.params.len();
    if arity <= 8 {
        asm.mov_reg(T0, 0); // clo
        asm.mov_reg(T1, 1); // new arg
        for i in 0..arity.saturating_sub(1) {
            asm.ldr_base(i as u8, T0, 32 + i * 8);
        }
        if arity >= 1 {
            asm.mov_reg((arity - 1) as u8, T1);
        }
        asm.b_sym(target_sym);
    } else {
        let extra = arity - 8;
        let frame = ((extra * 8) + 15) & !15;
        asm.stp_fp_lr_pre();
        asm.sub_sp_imm(frame as u32);
        asm.mov_reg(T0, 0);
        asm.mov_reg(T1, 1);
        for i in 0..8 {
            asm.ldr_base(i as u8, T0, 32 + i * 8);
        }
        for i in 8..(arity - 1) {
            asm.ldr_base(T2, T0, 32 + i * 8);
            asm.str_sp_off(T2, (i - 8) * 8);
        }
        asm.str_sp_off(T1, (arity - 1 - 8) * 8);
        asm.bl_sym(target_sym);
        asm.ldp_fp_lr_post();
        asm.ret();
    }
}

fn emit_bounce_adapter(asm: &mut ArmAsm, target: &SsaFunc, target_sym: &str) {
    // fn(bounce: x0) -> i64
    let arity = target.params.len();
    if arity == 0 {
        asm.b_sym(target_sym);
    } else if arity <= 8 {
        asm.mov_reg(T0, 0);
        for i in 0..arity {
            asm.ldr_base(i as u8, T0, 24 + i * 8);
        }
        asm.b_sym(target_sym);
    } else {
        let extra = arity - 8;
        let frame = ((extra * 8) + 15) & !15;
        asm.stp_fp_lr_pre();
        asm.sub_sp_imm(frame as u32);
        asm.mov_reg(T0, 0);
        for i in 0..8 {
            asm.ldr_base(i as u8, T0, 24 + i * 8);
        }
        for i in 8..arity {
            asm.ldr_base(T2, T0, 24 + i * 8);
            asm.str_sp_off(T2, (i - 8) * 8);
        }
        asm.bl_sym(target_sym);
        asm.ldp_fp_lr_post();
        asm.ret();
    }
}

fn emit_bounce_dispatch(asm: &mut ArmAsm, count: usize) {
    // fn(bounce: x0) -> i64
    if count == 0 {
        asm.mov_imm64(0, 0);
        asm.ret();
        return;
    }
    let invalid = asm.new_label();
    let table = asm.new_label();
    asm.cbz_label(0, invalid);
    asm.ldrw_base(T0, 0, 16);
    if count <= 4095 {
        asm.cmp_imm12(T0, count as u32);
    } else {
        asm.mov_imm64(T1, count as u64);
        asm.cmp_reg(T0, T1);
    }
    asm.b_cond_label(Cond::Cs, invalid);
    asm.adr(T1, table);
    asm.add_reg_lsl(T1, T1, T0, 2);
    asm.br_reg(T1);
    asm.bind(invalid);
    asm.mov_imm64(0, 0);
    asm.ret();
    asm.bind(table);
    for idx in 0..count {
        asm.b_sym(&format!("__mimoid_bounce_adapter_{idx}"));
    }
}

/// Writes the message at `x1` (`x2` bytes) to fd 2 and exits with `MIMOID_EXIT_RUNTIME_ERROR`,
/// without allocating or forcing (ADR 0161, ADR 0167).
fn emit_runtime_error_exit_arm(asm: &mut ArmAsm, os: NativeOsKind) {
    asm.mov_imm64(0, 2);
    emit_os_write(asm, os);
    asm.mov_imm64(0, MIMOID_EXIT_RUNTIME_ERROR as u64);
    emit_os_exit(asm, os);
}

fn emit_exe_entry(
    asm: &mut ArmAsm,
    main_sym: Option<&str>,
    print_ret: bool,
    os: NativeOsKind,
    uncaught_msg: Option<(usize, usize)>,
    has_standalone_host_dispatch: bool,
) {
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(64);
    if has_standalone_host_dispatch {
        asm.adrp_add(T0, RelocTarget::Data(0));
        asm.mov_imm64(T1, 0);
        asm.str_base(T1, T0, DATA_OFF_HOST_CTX);
        asm.adrp_add(
            T1,
            RelocTarget::Func("__mimoid_standalone_host_dispatch".to_owned()),
        );
        asm.str_base(T1, T0, DATA_OFF_HOST_FN);
    }
    if let Some(m) = main_sym {
        asm.bl_sym(m);
        asm.str_sp_off(0, 0); // save res
        if let Some((off, len)) = uncaught_msg {
            asm.adrp_add(T0, RelocTarget::Data(0));
            asm.ldr_base(T1, T0, DATA_OFF_EXC_ACTIVE);
            let exc_ok = asm.new_label();
            asm.cbz_label(T1, exc_ok);
            asm.mov_imm64(T1, NATIVE_ERR_UNCAUGHT_EXCEPTION);
            asm.str_base(T1, T0, DATA_OFF_ERR);
            asm.adrp_add(1, RelocTarget::Rodata(off));
            asm.mov_imm64(2, len as u64);
            emit_runtime_error_exit_arm(asm, os);
            asm.bind(exc_ok);
            asm.ldr_sp_off(0, 0);
        }
        if !print_ret {
            emit_os_exit(asm, os);
            return;
        }
        asm.bl_sym("__mimoid_is_string");
        let int_branch = asm.new_label();
        let after_print = asm.new_label();
        asm.cbz_label(0, int_branch);

        // String branch: write(1, res+16, [res+8]), then write(1, "\n", 1)
        asm.ldr_sp_off(T0, 0);
        asm.add_imm12(1, T0, 16);
        asm.ldrw_base(2, T0, 8);
        asm.mov_imm64(0, 1);
        emit_os_write(asm, os);
        asm.mov_imm64(T0, 10);
        asm.strb_imm(T0, REG_SP, 48);
        asm.mov_imm64(0, 1);
        asm.add_imm12(1, REG_SP, 48);
        asm.mov_imm64(2, 1);
        emit_os_write(asm, os);
        asm.b_label(after_print);

        // Integer decimal branch
        asm.bind(int_branch);
        asm.ldr_sp_off(T0, 0); // val
        asm.mov_imm64(T1, 10);
        asm.strb_imm(T1, REG_SP, 63); // '\n'
        asm.add_imm12(T2, REG_SP, 63); // pos
        asm.cmp_imm12(T0, 0);
        let non_neg = asm.new_label();
        asm.mov_imm64(T3, 0); // is_neg
        asm.b_cond_label(Cond::Ge, non_neg);
        asm.mov_imm64(T3, 1);
        asm.mov_imm64(T4, 0);
        asm.sub_reg(T0, T4, T0);
        asm.bind(non_neg);

        let loop_lbl = asm.new_label();
        asm.mov_imm64(T4, 10);
        asm.mov_imm64(T5, 1);
        asm.bind(loop_lbl);
        asm.sub_reg(T2, T2, T5);
        asm.udiv_reg(T6, T0, T4); // q = u / 10
        // digit = u - q*10
        asm.mul_reg(0, T6, T4);
        asm.sub_reg(0, T0, 0);
        asm.add_imm12(0, 0, 48);
        asm.strb_imm(0, T2, 0);
        asm.mov_reg(T0, T6);
        asm.cbnz_label(T0, loop_lbl);

        let no_minus = asm.new_label();
        asm.cbz_label(T3, no_minus);
        asm.sub_reg(T2, T2, T5);
        asm.mov_imm64(0, 45);
        asm.strb_imm(0, T2, 0);
        asm.bind(no_minus);

        // write(1, pos, (sp + 64) - pos)
        asm.add_imm12(2, REG_SP, 64);
        asm.sub_reg(2, 2, T2);
        asm.mov_reg(1, T2);
        asm.mov_imm64(0, 1);
        emit_os_write(asm, os);

        asm.bind(after_print);
    }
    asm.mov_imm64(0, 0);
    emit_os_exit(asm, os);
}

/// Places the address of a CAF cell in `T0`, materializing its initial thunk header on first
/// use (ADR 0162). The zeroed cell (tag `0`) is the initial state; the first reference writes
/// `rc = i32::MAX`, `TAG_THUNK`, `UNFORCED`, `result_traced`, and the entry address. In
/// multi-threaded output a CAS on `+0` elects one initializer and the tag is published last.
fn emit_caf_cell_ref_arm(asm: &mut ArmAsm, data_off: usize, entry_sym: &str, is_mt: bool) {
    let done = asm.new_label();
    asm.adrp_add(T0, RelocTarget::Data(data_off));
    asm.add_imm12(T1, T0, 4);
    if is_mt {
        asm.ldarw(T2, T1);
    } else {
        asm.ldrw_base(T2, T0, 4);
    }
    asm.cbnz_label(T2, done);
    if is_mt {
        let claim = asm.new_label();
        let wait = asm.new_label();
        let init = asm.new_label();
        asm.bind(claim);
        asm.ldaxrw(T2, T0);
        asm.cbnz_label(T2, wait);
        asm.mov_imm64(T2, 1);
        asm.stlxrw(T6, T2, T0);
        asm.cbnz_label(T6, claim);
        asm.b_label(init);
        asm.bind(wait);
        asm.ldarw(T2, T1);
        asm.cbnz_label(T2, done);
        asm.yield_insn();
        asm.b_label(wait);
        asm.bind(init);
    }
    asm.mov_imm64(T2, u64::from(THUNK_STATE_UNFORCED));
    asm.strw_base(T2, T0, 8);
    asm.mov_imm64(T2, 0x8000_0000);
    asm.strw_base(T2, T0, 12);
    asm.adrp_add(T2, RelocTarget::Func(entry_sym.to_owned()));
    asm.str_base(T2, T0, 16);
    asm.mov_imm64(T2, 0);
    asm.str_base(T2, T0, 24);
    asm.mov_imm64(T2, i32::MAX as u64);
    asm.strw_base(T2, T0, 0);
    asm.mov_imm64(T2, u64::from(TAG_THUNK));
    if is_mt {
        asm.stlrw(T2, T1);
    } else {
        asm.strw_base(T2, T0, 4);
    }
    asm.bind(done);
}

/// Calls `__mimoid_cyclic_report` with the cyclic cell in `cell_reg` (ADR 0161).
/// Saves the link register so the call is valid before or after the force frame is set up.
fn emit_cyclic_report_call_arm(asm: &mut ArmAsm, cell_reg: u8) {
    asm.stp_fp_lr_pre();
    if cell_reg != 0 {
        asm.mov_reg(0, cell_reg);
    }
    asm.bl_sym("__mimoid_cyclic_report");
    asm.ldp_fp_lr_post();
}

/// Emits the body of `__mimoid_cyclic_report(cell: x0)` (ADR 0161, ADR 0162).
///
/// Writes `ERR_CYCLIC_THUNK` and the origin of `cell` plus one (`0` when none) without
/// allocating or forcing. Executables then write the origin message (or the default) to fd 2
/// and exit with `MIMOID_EXIT_RUNTIME_ERROR`; other outputs return to the caller.
fn emit_cyclic_report_arm<F>(
    asm: &mut ArmAsm,
    tables: &CyclicReportTables,
    os: NativeOsKind,
    emit_exe: bool,
    user_sym: &F,
) where
    F: Fn(&str) -> String,
{
    asm.stp_fp_lr_pre();
    asm.adrp_add(T0, RelocTarget::Data(0));
    asm.mov_imm64(T2, NATIVE_ERR_CYCLIC_THUNK);
    asm.str_base(T2, T0, DATA_OFF_ERR);
    asm.mov_imm64(T1, 0);
    let found = asm.new_label();
    for cell in &tables.caf_cells {
        let next = asm.new_label();
        asm.adrp_add(T3, RelocTarget::Data(cell.data_off));
        asm.cmp_reg(0, T3);
        asm.b_cond_label(Cond::Ne, next);
        asm.mov_imm64(T1, cell.origin.map_or(0, |o| u64::from(o) + 1));
        asm.b_label(found);
        asm.bind(next);
    }
    if !tables.thunk_origins.is_empty() {
        asm.ldr_base(T2, 0, 16);
        for (name, origin) in &tables.thunk_origins {
            let next = asm.new_label();
            asm.adrp_add(T3, RelocTarget::Func(user_sym(name)));
            asm.cmp_reg(T2, T3);
            asm.b_cond_label(Cond::Ne, next);
            asm.mov_imm64(T1, u64::from(*origin) + 1);
            asm.b_label(found);
            asm.bind(next);
        }
    }
    asm.bind(found);
    asm.adrp_add(T0, RelocTarget::Data(0));
    asm.str_base(T1, T0, DATA_OFF_ERR_ORIGIN);
    if !emit_exe {
        asm.ldp_fp_lr_post();
        asm.ret();
        return;
    }
    let write = asm.new_label();
    for (idx, &(off, len)) in tables.origin_msgs.iter().enumerate() {
        let next = asm.new_label();
        asm.mov_imm64(T2, idx as u64 + 1);
        asm.cmp_reg(T1, T2);
        asm.b_cond_label(Cond::Ne, next);
        asm.adrp_add(1, RelocTarget::Rodata(off));
        asm.mov_imm64(2, len as u64);
        asm.b_label(write);
        asm.bind(next);
    }
    asm.adrp_add(1, RelocTarget::Rodata(tables.default_msg.0));
    asm.mov_imm64(2, tables.default_msg.1 as u64);
    asm.bind(write);
    emit_runtime_error_exit_arm(asm, os);
}

/// Resets the cyclic-error origin and every CAF cell to its zero (uninitialized) state
/// (ADR 0161, ADR 0162). Clobbers `T0` and `T1`.
fn emit_reset_cyclic_state_arm(asm: &mut ArmAsm, tables: &CyclicReportTables) {
    asm.adrp_add(T0, RelocTarget::Data(0));
    asm.mov_imm64(T1, 0);
    asm.str_base(T1, T0, DATA_OFF_ERR_ORIGIN);
    for cell in &tables.caf_cells {
        asm.adrp_add(T0, RelocTarget::Data(cell.data_off));
        for word in 0..CAF_CELL_BYTES / 8 {
            asm.str_base(T1, T0, word * 8);
        }
    }
}

/// Emits `__mimoid_runtime_fail(err: x0)` for executables (root ADR 0163).
///
/// Stores `err` in `DATA_OFF_ERR`, writes the matching message to fd 2 without allocating or
/// forcing, and exits with `MIMOID_EXIT_RUNTIME_ERROR`. Never returns.
fn emit_runtime_fail_report_arm(
    asm: &mut ArmAsm,
    msgs: &[(RuntimeFailure, usize, usize)],
    os: NativeOsKind,
) {
    asm.stp_fp_lr_pre();
    asm.adrp_add(T0, RelocTarget::Data(0));
    asm.str_base(0, T0, DATA_OFF_ERR);
    let write = asm.new_label();
    for &(kind, off, len) in msgs {
        let next = asm.new_label();
        asm.mov_imm64(T2, native_runtime_fail_code(kind));
        asm.cmp_reg(0, T2);
        asm.b_cond_label(Cond::Ne, next);
        asm.adrp_add(1, RelocTarget::Rodata(off));
        asm.mov_imm64(2, len as u64);
        asm.b_label(write);
        asm.bind(next);
    }
    asm.brk();
    asm.bind(write);
    emit_runtime_error_exit_arm(asm, os);
    asm.brk();
}

fn emit_os_write(asm: &mut ArmAsm, os: NativeOsKind) {
    match os {
        NativeOsKind::Darwin => asm.bl_sym("_write"),
        NativeOsKind::LinuxGnu
        | NativeOsKind::LinuxMusl
        | NativeOsKind::WindowsGnu
        | NativeOsKind::WindowsMsvc => {
            asm.mov_imm64(8, 64); // __NR_write
            asm.svc(0);
        }
    }
}

fn emit_os_exit(asm: &mut ArmAsm, os: NativeOsKind) {
    match os {
        NativeOsKind::Darwin => asm.bl_sym("_exit"),
        NativeOsKind::LinuxGnu
        | NativeOsKind::LinuxMusl
        | NativeOsKind::WindowsGnu
        | NativeOsKind::WindowsMsvc => {
            asm.mov_imm64(8, 93); // __NR_exit
            asm.svc(0);
        }
    }
}

/// Emits `__mimoid_standalone_host_dispatch` (ADR 0140) without libc startup or `malloc`.
/// Returns any additional Darwin `libSystem.B.dylib` symbols required by emitted arms.
fn emit_standalone_host_dispatch(
    asm: &mut ArmAsm,
    host_indices: &BTreeMap<(Option<String>, String), usize>,
    os: NativeOsKind,
) -> Vec<String> {
    let mut darwin_imports = Vec::new();
    let mut need_import = |sym: &str| {
        if os == NativeOsKind::Darwin && !darwin_imports.iter().any(|s| s == sym) {
            darwin_imports.push(sym.to_owned());
        }
    };
    let is_darwin = os == NativeOsKind::Darwin;
    let enametoolong: u32 = if is_darwin { 63 } else { 36 };
    let stat_mode_off: usize = if is_darwin { 4 } else { 16 };
    let stat_size_off: usize = if is_darwin { 96 } else { 48 };
    const PATH_BUF_OFF: u32 = 256;
    const FRAME_SIZE: u32 = 4352; // 144 stat + 112 pad + 4096 path_buf (16-byte aligned)

    // C ABI: (x0=ctx, x1=op_id, x2=argv, x3=argc, x4=out_cost, x5=out_err)
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(64);
    for (i, reg) in [19u8, 20, 21, 22, 23, 24, 25, 26].into_iter().enumerate() {
        asm.str_base(reg, REG_SP, i * 8);
    }
    asm.sub_sp_imm(FRAME_SIZE);

    asm.mov_reg(19, 1); // op_id
    asm.mov_reg(20, 2); // argv
    asm.mov_reg(21, 3); // argc
    asm.mov_reg(22, 5); // out_err
    asm.mov_imm64(T0, 0);
    let no_cost = asm.new_label();
    asm.cbz_label(4, no_cost);
    asm.str_base(T0, 4, 0);
    asm.bind(no_cost);
    let no_err = asm.new_label();
    asm.cbz_label(5, no_err);
    asm.str_base(T0, 5, 0);
    asm.bind(no_err);

    let epilogue = asm.new_label();

    let emit_get_errno = |asm: &mut ArmAsm, need_imp: &mut dyn FnMut(&str)| {
        if is_darwin {
            need_imp("___error");
            asm.bl_sym("___error");
            asm.ldrw_base(0, 0, 0);
        } else {
            asm.mov_imm64(T0, 0);
            asm.sub_reg(0, T0, 0);
        }
    };

    let emit_map_path_errno = |asm: &mut ArmAsm, epilogue: usize| {
        // Expects positive errno in x0
        let not_perm = asm.new_label();
        let ret_neg2 = asm.new_label();
        let ret_neg1 = asm.new_label();
        asm.cmp_imm12(0, 13); // EACCES
        asm.b_cond_label(Cond::Eq, ret_neg2);
        asm.cmp_imm12(0, 1); // EPERM
        asm.b_cond_label(Cond::Eq, ret_neg2);
        asm.b_label(not_perm);
        asm.bind(ret_neg2);
        asm.mov_imm64(0, (-2i64) as u64);
        asm.b_label(epilogue);
        asm.bind(not_perm);
        asm.cmp_imm12(0, 2); // ENOENT
        asm.b_cond_label(Cond::Eq, ret_neg1);
        asm.cmp_imm12(0, 20); // ENOTDIR
        asm.b_cond_label(Cond::Eq, ret_neg1);
        asm.cmp_imm12(0, enametoolong); // ENAMETOOLONG
        asm.b_cond_label(Cond::Eq, ret_neg1);
        asm.mov_imm64(0, (-3i64) as u64);
        asm.b_label(epilogue);
        asm.bind(ret_neg1);
        asm.mov_imm64(0, (-1i64) as u64);
        asm.b_label(epilogue);
    };

    let emit_map_fd_errno = |asm: &mut ArmAsm, epilogue: usize| {
        // Expects positive errno in x0
        let ret_neg1 = asm.new_label();
        let ret_neg2 = asm.new_label();
        asm.cmp_imm12(0, 9); // EBADF
        asm.b_cond_label(Cond::Eq, ret_neg1);
        asm.cmp_imm12(0, 13); // EACCES
        asm.b_cond_label(Cond::Eq, ret_neg2);
        asm.cmp_imm12(0, 1); // EPERM
        asm.b_cond_label(Cond::Eq, ret_neg2);
        asm.mov_imm64(0, (-3i64) as u64);
        asm.b_label(epilogue);
        asm.bind(ret_neg1);
        asm.mov_imm64(0, (-1i64) as u64);
        asm.b_label(epilogue);
        asm.bind(ret_neg2);
        asm.mov_imm64(0, (-2i64) as u64);
        asm.b_label(epilogue);
    };

    let emit_copy_path = |asm: &mut ArmAsm, empty_or_nul: usize, too_long: usize| {
        // Input: path HeapPtr in T0. Output: NUL-terminated path at [sp + PATH_BUF_OFF].
        asm.cbz_label(T0, empty_or_nul);
        asm.ldrw_base(T1, T0, 8);
        asm.cbz_label(T1, empty_or_nul);
        asm.cmp_imm12(T1, 4096);
        asm.b_cond_label(Cond::Cs, too_long);
        asm.add_imm12(T2, T0, 16);
        asm.add_imm12(T3, REG_SP, PATH_BUF_OFF);
        asm.mov_imm64(T4, 0);
        let loop_lbl = asm.new_label();
        let done_lbl = asm.new_label();
        asm.bind(loop_lbl);
        asm.cmp_reg(T4, T1);
        asm.b_cond_label(Cond::Eq, done_lbl);
        asm.ldrb_reg(T5, T2, T4);
        asm.cbz_label(T5, empty_or_nul);
        asm.strb_reg(T5, T3, T4);
        asm.add_imm12(T4, T4, 1);
        asm.b_label(loop_lbl);
        asm.bind(done_lbl);
        asm.mov_imm64(T5, 0);
        asm.strb_reg(T5, T3, T1);
    };

    let emit_read_call = |asm: &mut ArmAsm, need_imp: &mut dyn FnMut(&str)| {
        if is_darwin {
            need_imp("_read");
            asm.bl_sym("_read");
        } else {
            asm.mov_imm64(8, 63); // __NR_read
            asm.svc(0);
        }
    };
    let emit_write_call = |asm: &mut ArmAsm| {
        emit_os_write(asm, os);
    };
    let emit_close_call = |asm: &mut ArmAsm, need_imp: &mut dyn FnMut(&str)| {
        if is_darwin {
            need_imp("_close");
            asm.bl_sym("_close");
        } else {
            asm.mov_imm64(8, 57); // __NR_close
            asm.svc(0);
        }
    };
    let emit_open_rdonly = |asm: &mut ArmAsm, need_imp: &mut dyn FnMut(&str)| {
        if is_darwin {
            need_imp("_open");
            asm.add_imm12(0, REG_SP, PATH_BUF_OFF);
            asm.mov_imm64(1, 0); // O_RDONLY
            asm.bl_sym("_open");
        } else {
            asm.mov_imm64(0, (-100i64) as u64); // AT_FDCWD
            asm.add_imm12(1, REG_SP, PATH_BUF_OFF);
            asm.mov_imm64(2, 0); // O_RDONLY
            asm.mov_imm64(3, 0);
            asm.mov_imm64(8, 56); // __NR_openat
            asm.svc(0);
        }
    };
    let emit_stat_call = |asm: &mut ArmAsm, nofollow: bool, need_imp: &mut dyn FnMut(&str)| {
        if is_darwin {
            let sym = if nofollow { "_lstat" } else { "_stat" };
            need_imp(sym);
            asm.add_imm12(0, REG_SP, PATH_BUF_OFF);
            asm.add_imm12(1, REG_SP, 0);
            asm.bl_sym(sym);
        } else {
            asm.mov_imm64(0, (-100i64) as u64); // AT_FDCWD
            asm.add_imm12(1, REG_SP, PATH_BUF_OFF);
            asm.add_imm12(2, REG_SP, 0);
            asm.mov_imm64(3, if nofollow { 0x100 } else { 0 }); // AT_SYMLINK_NOFOLLOW
            asm.mov_imm64(8, 79); // __NR_newfstatat
            asm.svc(0);
        }
    };

    for ((eff, op), &op_id) in host_indices {
        if eff.is_some() {
            continue;
        }
        let is_known = matches!(
            op.as_str(),
            "rt_putstr"
                | "rt_does_file_exist"
                | "rt_path_is_symlink"
                | "rt_file_size"
                | "rt_read_file_into"
                | "rt_hget_some_into"
                | "rt_hput_bytes"
        );
        if !is_known {
            continue;
        }
        let next_arm = asm.new_label();
        asm.mov_imm64(T0, op_id as u64);
        asm.cmp_reg(19, T0);
        asm.b_cond_label(Cond::Ne, next_arm);

        match op.as_str() {
            "rt_putstr" => {
                let ret0 = asm.new_label();
                asm.cmp_imm12(21, 1);
                asm.b_cond_label(Cond::Lt, ret0);
                asm.ldr_base(T0, 20, 0);
                asm.cbz_label(T0, ret0);
                asm.mov_imm64(23, 1); // fd = stdout
                asm.add_imm12(24, T0, 16); // cur
                asm.ldrw_base(25, T0, 8); // remaining
                let wloop = asm.new_label();
                asm.bind(wloop);
                asm.cbz_label(25, ret0);
                asm.mov_reg(0, 23);
                asm.mov_reg(1, 24);
                asm.mov_reg(2, 25);
                emit_write_call(asm);
                asm.cmp_imm12(0, 0);
                let w_pos = asm.new_label();
                asm.b_cond_label(Cond::Gt, w_pos);
                asm.b_cond_label(Cond::Eq, ret0);
                emit_get_errno(asm, &mut need_import);
                asm.cmp_imm12(0, 4); // EINTR
                asm.b_cond_label(Cond::Eq, wloop);
                asm.b_label(ret0);
                asm.bind(w_pos);
                asm.add_reg(24, 24, 0);
                asm.sub_reg(25, 25, 0);
                asm.b_label(wloop);
                asm.bind(ret0);
                asm.mov_imm64(0, 0);
                asm.b_label(epilogue);
            }
            "rt_does_file_exist" => {
                let ret0 = asm.new_label();
                asm.cmp_imm12(21, 1);
                asm.b_cond_label(Cond::Lt, ret0);
                asm.ldr_base(T0, 20, 0);
                emit_copy_path(asm, ret0, ret0);
                emit_stat_call(asm, false, &mut need_import);
                asm.cbnz_label(0, ret0);
                if is_darwin {
                    asm.ldrh_base(T0, REG_SP, stat_mode_off);
                } else {
                    asm.ldrw_base(T0, REG_SP, stat_mode_off);
                }
                asm.mov_imm64(T1, 0xF000);
                asm.and_reg(T0, T0, T1);
                asm.mov_imm64(T1, 0x8000); // S_IFREG
                asm.cmp_reg(T0, T1);
                asm.b_cond_label(Cond::Ne, ret0);
                asm.mov_imm64(0, 1);
                asm.b_label(epilogue);
                asm.bind(ret0);
                asm.mov_imm64(0, 0);
                asm.b_label(epilogue);
            }
            "rt_path_is_symlink" => {
                let ret_neg1 = asm.new_label();
                let ret_neg3 = asm.new_label();
                let stat_ok = asm.new_label();
                let ret_zero = asm.new_label();
                asm.cmp_imm12(21, 1);
                asm.b_cond_label(Cond::Lt, ret_neg1);
                asm.ldr_base(T0, 20, 0);
                emit_copy_path(asm, ret_neg1, ret_neg3);
                emit_stat_call(asm, true, &mut need_import);
                asm.cbz_label(0, stat_ok);
                emit_get_errno(asm, &mut need_import);
                emit_map_path_errno(asm, epilogue);
                asm.bind(stat_ok);
                if is_darwin {
                    asm.ldrh_base(T0, REG_SP, stat_mode_off);
                } else {
                    asm.ldrw_base(T0, REG_SP, stat_mode_off);
                }
                asm.mov_imm64(T1, 0xF000);
                asm.and_reg(T0, T0, T1);
                asm.mov_imm64(T1, 0xA000); // S_IFLNK
                asm.cmp_reg(T0, T1);
                asm.b_cond_label(Cond::Ne, ret_zero);
                asm.mov_imm64(0, 1);
                asm.b_label(epilogue);
                asm.bind(ret_zero);
                asm.mov_imm64(0, 0);
                asm.b_label(epilogue);
                asm.bind(ret_neg1);
                asm.mov_imm64(0, (-1i64) as u64);
                asm.b_label(epilogue);
                asm.bind(ret_neg3);
                asm.mov_imm64(0, (-3i64) as u64);
                asm.b_label(epilogue);
            }
            "rt_file_size" => {
                let ret_neg1 = asm.new_label();
                let ret_neg3 = asm.new_label();
                let stat_ok = asm.new_label();
                asm.cmp_imm12(21, 1);
                asm.b_cond_label(Cond::Lt, ret_neg1);
                asm.ldr_base(T0, 20, 0);
                emit_copy_path(asm, ret_neg1, ret_neg3);
                emit_stat_call(asm, false, &mut need_import);
                asm.cbz_label(0, stat_ok);
                emit_get_errno(asm, &mut need_import);
                emit_map_path_errno(asm, epilogue);
                asm.bind(stat_ok);
                asm.ldr_base(0, REG_SP, stat_size_off);
                asm.cmp_imm12(0, 0);
                asm.b_cond_label(Cond::Lt, ret_neg3);
                asm.b_label(epilogue);
                asm.bind(ret_neg1);
                asm.mov_imm64(0, (-1i64) as u64);
                asm.b_label(epilogue);
                asm.bind(ret_neg3);
                asm.mov_imm64(0, (-3i64) as u64);
                asm.b_label(epilogue);
            }
            "rt_read_file_into" => {
                let ret_neg1 = asm.new_label();
                let ret_neg3 = asm.new_label();
                let ret_zero = asm.new_label();
                let open_ok = asm.new_label();
                asm.cmp_imm12(21, 3);
                asm.b_cond_label(Cond::Lt, ret_neg1);
                asm.ldr_base(T0, 20, 0); // path
                emit_copy_path(asm, ret_neg1, ret_neg3);
                asm.ldr_base(24, 20, 8); // buf_ptr
                asm.cbz_label(24, ret_neg1);
                asm.ldr_base(25, 20, 16); // max_len
                asm.cmp_imm12(25, 0);
                asm.b_cond_label(Cond::Le, ret_zero);
                asm.ldrw_base(T1, 24, 8); // buf_len
                asm.cmp_reg(25, T1);
                let len_ok = asm.new_label();
                asm.b_cond_label(Cond::Le, len_ok);
                asm.mov_reg(25, T1);
                asm.bind(len_ok);
                asm.cbz_label(25, ret_zero);
                asm.add_imm12(24, 24, 16); // cur = buf_ptr + 16
                emit_open_rdonly(asm, &mut need_import);
                asm.cmp_imm12(0, 0);
                asm.b_cond_label(Cond::Ge, open_ok);
                emit_get_errno(asm, &mut need_import);
                emit_map_path_errno(asm, epilogue);
                asm.bind(open_ok);
                asm.mov_reg(23, 0); // fd
                asm.mov_imm64(26, 0); // total
                let rloop = asm.new_label();
                let close_ok = asm.new_label();
                let r_pos = asm.new_label();
                let close_err = asm.new_label();
                asm.bind(rloop);
                asm.cbz_label(25, close_ok);
                asm.mov_reg(0, 23);
                asm.mov_reg(1, 24);
                asm.mov_reg(2, 25);
                emit_read_call(asm, &mut need_import);
                asm.cmp_imm12(0, 0);
                asm.b_cond_label(Cond::Gt, r_pos);
                asm.b_cond_label(Cond::Eq, close_ok);
                emit_get_errno(asm, &mut need_import);
                asm.cmp_imm12(0, 4); // EINTR
                asm.b_cond_label(Cond::Eq, rloop);
                // map fd errno into x26, close fd, return x26
                asm.mov_imm64(26, (-1i64) as u64);
                asm.cmp_imm12(0, 9); // EBADF
                asm.b_cond_label(Cond::Eq, close_err);
                asm.mov_imm64(26, (-2i64) as u64);
                asm.cmp_imm12(0, 13); // EACCES
                asm.b_cond_label(Cond::Eq, close_err);
                asm.cmp_imm12(0, 1); // EPERM
                asm.b_cond_label(Cond::Eq, close_err);
                asm.mov_imm64(26, (-3i64) as u64);
                asm.bind(close_err);
                asm.mov_reg(0, 23);
                emit_close_call(asm, &mut need_import);
                asm.mov_reg(0, 26);
                asm.b_label(epilogue);
                asm.bind(r_pos);
                asm.add_reg(24, 24, 0);
                asm.add_reg(26, 26, 0);
                asm.sub_reg(25, 25, 0);
                asm.b_label(rloop);
                asm.bind(close_ok);
                asm.mov_reg(0, 23);
                emit_close_call(asm, &mut need_import);
                asm.mov_reg(0, 26);
                asm.b_label(epilogue);
                asm.bind(ret_zero);
                asm.mov_imm64(0, 0);
                asm.b_label(epilogue);
                asm.bind(ret_neg1);
                asm.mov_imm64(0, (-1i64) as u64);
                asm.b_label(epilogue);
                asm.bind(ret_neg3);
                asm.mov_imm64(0, (-3i64) as u64);
                asm.b_label(epilogue);
            }
            "rt_hget_some_into" => {
                let ret_neg1 = asm.new_label();
                let ret_zero = asm.new_label();
                asm.cmp_imm12(21, 3);
                asm.b_cond_label(Cond::Lt, ret_neg1);
                asm.ldr_base(23, 20, 0); // fd
                asm.cmp_imm12(23, 0);
                asm.b_cond_label(Cond::Lt, ret_neg1);
                asm.ldr_base(24, 20, 8); // buf_ptr
                asm.cbz_label(24, ret_neg1);
                asm.ldr_base(25, 20, 16); // max_len
                asm.cmp_imm12(25, 0);
                asm.b_cond_label(Cond::Le, ret_zero);
                asm.ldrw_base(T1, 24, 8);
                asm.cmp_reg(25, T1);
                let len_ok = asm.new_label();
                asm.b_cond_label(Cond::Le, len_ok);
                asm.mov_reg(25, T1);
                asm.bind(len_ok);
                asm.cbz_label(25, ret_zero);
                asm.add_imm12(24, 24, 16);
                let rloop = asm.new_label();
                asm.bind(rloop);
                asm.mov_reg(0, 23);
                asm.mov_reg(1, 24);
                asm.mov_reg(2, 25);
                emit_read_call(asm, &mut need_import);
                asm.cmp_imm12(0, 0);
                asm.b_cond_label(Cond::Ge, epilogue);
                emit_get_errno(asm, &mut need_import);
                asm.cmp_imm12(0, 4); // EINTR
                asm.b_cond_label(Cond::Eq, rloop);
                emit_map_fd_errno(asm, epilogue);
                asm.bind(ret_zero);
                asm.mov_imm64(0, 0);
                asm.b_label(epilogue);
                asm.bind(ret_neg1);
                asm.mov_imm64(0, (-1i64) as u64);
                asm.b_label(epilogue);
            }
            "rt_hput_bytes" => {
                let ret_neg1 = asm.new_label();
                let ret_neg3 = asm.new_label();
                let ret_zero = asm.new_label();
                asm.cmp_imm12(21, 3);
                asm.b_cond_label(Cond::Lt, ret_neg1);
                asm.ldr_base(23, 20, 0); // fd
                asm.cmp_imm12(23, 0);
                asm.b_cond_label(Cond::Lt, ret_neg1);
                asm.ldr_base(24, 20, 8); // buf_ptr
                asm.cbz_label(24, ret_neg1);
                asm.ldr_base(25, 20, 16); // len
                asm.cmp_imm12(25, 0);
                asm.b_cond_label(Cond::Le, ret_zero);
                asm.ldrw_base(T1, 24, 8);
                asm.cmp_reg(25, T1);
                let len_ok = asm.new_label();
                asm.b_cond_label(Cond::Le, len_ok);
                asm.mov_reg(25, T1);
                asm.bind(len_ok);
                asm.cbz_label(25, ret_zero);
                asm.add_imm12(24, 24, 16);
                let wloop = asm.new_label();
                let w_pos = asm.new_label();
                asm.bind(wloop);
                asm.cbz_label(25, ret_zero);
                asm.mov_reg(0, 23);
                asm.mov_reg(1, 24);
                asm.mov_reg(2, 25);
                emit_write_call(asm);
                asm.cmp_imm12(0, 0);
                asm.b_cond_label(Cond::Gt, w_pos);
                asm.b_cond_label(Cond::Eq, ret_neg3);
                emit_get_errno(asm, &mut need_import);
                asm.cmp_imm12(0, 4); // EINTR
                asm.b_cond_label(Cond::Eq, wloop);
                emit_map_fd_errno(asm, epilogue);
                asm.bind(w_pos);
                asm.add_reg(24, 24, 0);
                asm.sub_reg(25, 25, 0);
                asm.b_label(wloop);
                asm.bind(ret_zero);
                asm.mov_imm64(0, 0);
                asm.b_label(epilogue);
                asm.bind(ret_neg1);
                asm.mov_imm64(0, (-1i64) as u64);
                asm.b_label(epilogue);
                asm.bind(ret_neg3);
                asm.mov_imm64(0, (-3i64) as u64);
                asm.b_label(epilogue);
            }
            _ => unreachable!(),
        }
        asm.bind(next_arm);
    }

    // Unknown op_id: set *out_err = 1 and return 0 so caller traps with NATIVE_ERR_HOST_EFFECT.
    let skip_err = asm.new_label();
    asm.cbz_label(22, skip_err);
    asm.mov_imm64(T0, 1);
    asm.str_base(T0, 22, 0);
    asm.bind(skip_err);
    asm.mov_imm64(0, 0);

    asm.bind(epilogue);
    asm.add_sp_imm(FRAME_SIZE);
    for (i, reg) in [19u8, 20, 21, 22, 23, 24, 25, 26].into_iter().enumerate() {
        asm.ldr_base(reg, REG_SP, i * 8);
    }
    asm.add_sp_imm(64);
    asm.ldp_fp_lr_post();
    asm.ret();

    darwin_imports
}

struct ArmEmitEnv<'a, F> {
    rodata: &'a RodataPool,
    /// Standalone executable: runtime failures report and exit (root ADR 0163).
    emit_exe: bool,
    fn_lookup: &'a NativeFuncLookup<'a>,
    host_indices: &'a BTreeMap<(Option<String>, String), usize>,
    os: NativeOsKind,
    opts: &'a CompileOptions,
    metering_active: bool,
    user_sym: &'a F,
}

const AARCH64_REGALLOC_CFG: RegAllocConfig<'static> = RegAllocConfig {
    caller_saved: &[T4, T5], // x13, x14 (T0..T2 and T6=x15 reserved as scratch)
    callee_saved: &[19, 20, 21, 22, 23, 24, 25, 26, 27, 28],
    direct_tail_arg_limit: 8,
};

fn load_loc(asm: &mut ArmAsm, loc: RegLoc, scratch: u8, slot_off: &impl Fn(usize) -> usize) -> u8 {
    match loc {
        RegLoc::Reg(r) => r,
        RegLoc::Stack(slot) => {
            asm.ldr_sp_off(scratch, slot_off(slot));
            scratch
        }
    }
}

fn dst_loc_reg(loc: RegLoc, scratch: u8) -> u8 {
    match loc {
        RegLoc::Reg(r) => r,
        RegLoc::Stack(_) => scratch,
    }
}

fn store_loc(asm: &mut ArmAsm, loc: RegLoc, reg: u8, slot_off: &impl Fn(usize) -> usize) {
    match loc {
        RegLoc::Reg(r) => {
            if r != reg {
                asm.mov_reg(r, reg);
            }
        }
        RegLoc::Stack(slot) => asm.str_sp_off(reg, slot_off(slot)),
    }
}

fn emit_restore_callee(asm: &mut ArmAsm, plan: &RegAllocPlan, save_base: usize) {
    for (idx, &r) in plan.used_callee.iter().enumerate() {
        asm.ldr_sp_off(r, save_base + idx * 8);
    }
}

fn emit_parallel_copies(
    asm: &mut ArmAsm,
    pairs: &[(RegLoc, RegLoc)],
    slot_off: &impl Fn(usize) -> usize,
    tmp_slot: &impl Fn(usize) -> usize,
) {
    for op in plan_parallel_copies(pairs, T0) {
        match op {
            CopyOp::SaveToTemp { src, tmp_idx } => {
                let r = load_loc(asm, src, T0, slot_off);
                asm.str_sp_off(r, tmp_slot(tmp_idx));
            }
            CopyOp::RegMove { dst, src } => asm.mov_reg(dst, src),
            CopyOp::LoadStack { dst, slot } => asm.ldr_sp_off(dst, slot_off(slot)),
            CopyOp::StoreTempToStack { slot, tmp_idx } => {
                asm.ldr_sp_off(T0, tmp_slot(tmp_idx));
                asm.str_sp_off(T0, slot_off(slot));
            }
        }
    }
}

fn emit_call_args<L>(
    asm: &mut ArmAsm,
    args: &[VReg],
    loc_of: &L,
    slot_off: &impl Fn(usize) -> usize,
    tmp_slot: &impl Fn(usize) -> usize,
) where
    L: Fn(VReg) -> RegLoc,
{
    for (idx, a) in args.iter().enumerate().skip(8) {
        let ra = load_loc(asm, loc_of(*a), T0, slot_off);
        asm.str_sp_off(ra, (idx - 8) * 8);
    }
    let pairs: Vec<(RegLoc, RegLoc)> = args
        .iter()
        .take(8)
        .enumerate()
        .map(|(idx, a)| (RegLoc::Reg(idx as u8), loc_of(*a)))
        .collect();
    emit_parallel_copies(asm, &pairs, slot_off, tmp_slot);
}

fn detect_fused_cmp(
    func: &SsaFunc,
    bb: &SsaBlock,
    use_counts: &[usize],
) -> Option<(PrimOp, VReg, VReg)> {
    match (&bb.term, bb.insts.last()) {
        (SsaTerm::CondBr { cond, .. }, Some(SsaInst::BinOp { dst, op, lhs, rhs }))
            if *dst == *cond
                && use_counts.get(*dst).copied() == Some(1)
                && !super::is_exact_binop(&func.vreg_types, *op, *lhs, *rhs, *dst)
                && int_cmp_cond(*op).is_some() =>
        {
            Some((*op, *lhs, *rhs))
        }
        _ => None,
    }
}

fn count_cmp_reg_uses(
    op: PrimOp,
    lhs: VReg,
    rhs: VReg,
    const_ints: &[Option<i64>],
    is_fused: bool,
    reg_uses: &mut [usize],
) {
    let mut bump = |v: VReg| {
        if v < reg_uses.len() {
            reg_uses[v] += 1;
        }
    };
    if is_fused && matches!(op, PrimOp::Eq | PrimOp::Ne) {
        if const_ints.get(rhs).copied().flatten() == Some(0) {
            bump(lhs);
            return;
        }
        if const_ints.get(lhs).copied().flatten() == Some(0) {
            bump(rhs);
            return;
        }
    }
    if small_imm12(const_ints, rhs).is_some() {
        bump(lhs);
    } else if small_imm12(const_ints, lhs).is_some() {
        bump(rhs);
    } else {
        bump(lhs);
        bump(rhs);
    }
}

fn collect_const_ints_and_uses(func: &SsaFunc) -> (Vec<Option<i64>>, Vec<usize>, Vec<bool>) {
    let const_ints = const_int_regs(func);
    let mut uses = vec![0usize; func.num_vregs];
    for bb in &func.blocks {
        for inst in &bb.insts {
            let (_, pre_uses, post_uses, _) = super::inst_defs_uses(inst, &func.vreg_types);
            for u in pre_uses.into_iter().chain(post_uses) {
                if u < uses.len() {
                    uses[u] += 1;
                }
            }
        }
        let (tuses, tpost, _, _) = super::term_uses_succs(&bb.term, 8);
        for u in tuses.into_iter().chain(tpost) {
            if u < uses.len() {
                uses[u] += 1;
            }
        }
    }

    let mut reg_uses = vec![0usize; func.num_vregs];
    let bump_reg = |reg_uses: &mut Vec<usize>, v: VReg| {
        if v < reg_uses.len() {
            reg_uses[v] += 1;
        }
    };
    for bb in &func.blocks {
        let fused_cmp = detect_fused_cmp(func, bb, &uses);
        let emit_len = if fused_cmp.is_some() {
            bb.insts.len() - 1
        } else {
            bb.insts.len()
        };
        for inst in &bb.insts[..emit_len] {
            match inst {
                SsaInst::BinOp { dst, op, lhs, rhs }
                    if !super::is_exact_binop(&func.vreg_types, *op, *lhs, *rhs, *dst)
                        && !matches!(
                            op,
                            PrimOp::Append
                                | PrimOp::StrEq
                                | PrimOp::RefSet
                                | PrimOp::ArrayNew
                                | PrimOp::ArrayGet
                        ) =>
                {
                    if *op == PrimOp::Add {
                        if small_imm12(&const_ints, *rhs).is_some() {
                            bump_reg(&mut reg_uses, *lhs);
                        } else if small_imm12(&const_ints, *lhs).is_some() {
                            bump_reg(&mut reg_uses, *rhs);
                        } else {
                            bump_reg(&mut reg_uses, *lhs);
                            bump_reg(&mut reg_uses, *rhs);
                        }
                    } else if *op == PrimOp::Sub && small_imm12(&const_ints, *rhs).is_some() {
                        bump_reg(&mut reg_uses, *lhs);
                    } else if int_cmp_cond(*op).is_some() {
                        count_cmp_reg_uses(*op, *lhs, *rhs, &const_ints, false, &mut reg_uses);
                    } else {
                        bump_reg(&mut reg_uses, *lhs);
                        bump_reg(&mut reg_uses, *rhs);
                    }
                }
                _ => {
                    let (_, pre_uses, post_uses, _) = super::inst_defs_uses(inst, &func.vreg_types);
                    for u in pre_uses.into_iter().chain(post_uses) {
                        bump_reg(&mut reg_uses, u);
                    }
                }
            }
        }
        if let Some((op, lhs, rhs)) = fused_cmp {
            count_cmp_reg_uses(op, lhs, rhs, &const_ints, true, &mut reg_uses);
            if let SsaTerm::CondBr {
                then_args,
                else_args,
                ..
            } = &bb.term
            {
                for &u in then_args.iter().chain(else_args.iter()) {
                    bump_reg(&mut reg_uses, u);
                }
            }
        } else {
            let (tuses, tpost, _, _) = super::term_uses_succs(&bb.term, 8);
            for u in tuses.into_iter().chain(tpost) {
                bump_reg(&mut reg_uses, u);
            }
        }
    }

    let absorbed_consts = (0..func.num_vregs)
        .map(|v| const_ints[v].is_some() && reg_uses[v] == 0)
        .collect();
    (const_ints, uses, absorbed_consts)
}

#[inline]
fn small_imm12(const_ints: &[Option<i64>], v: VReg) -> Option<u32> {
    const_ints
        .get(v)
        .copied()
        .flatten()
        .and_then(|c| u32::try_from(c).ok())
        .filter(|&u| u <= 4095)
}

fn int_cmp_cond(op: PrimOp) -> Option<Cond> {
    match op {
        PrimOp::Eq => Some(Cond::Eq),
        PrimOp::Ne => Some(Cond::Ne),
        PrimOp::Lt => Some(Cond::Lt),
        PrimOp::Le => Some(Cond::Le),
        PrimOp::Gt => Some(Cond::Gt),
        PrimOp::Ge => Some(Cond::Ge),
        PrimOp::ULt => Some(Cond::Cc),
        PrimOp::ULe => Some(Cond::Ls),
        PrimOp::UGt => Some(Cond::Hi),
        PrimOp::UGe => Some(Cond::Cs),
        _ => None,
    }
}

fn invert_cond(c: Cond) -> Cond {
    match c {
        Cond::Eq => Cond::Ne,
        Cond::Ne => Cond::Eq,
        Cond::Cs => Cond::Cc,
        Cond::Cc => Cond::Cs,
        Cond::Hi => Cond::Ls,
        Cond::Ls => Cond::Hi,
        Cond::Ge => Cond::Lt,
        Cond::Lt => Cond::Ge,
        Cond::Gt => Cond::Le,
        Cond::Le => Cond::Gt,
        Cond::Mi => unreachable!("float Mi is not fused"),
        Cond::Vs => unreachable!("overflow Vs is not fused"),
    }
}

fn swap_cmp_cond(c: Cond) -> Cond {
    match c {
        Cond::Eq => Cond::Eq,
        Cond::Ne => Cond::Ne,
        Cond::Lt => Cond::Gt,
        Cond::Le => Cond::Ge,
        Cond::Gt => Cond::Lt,
        Cond::Ge => Cond::Le,
        Cond::Cc => Cond::Hi,
        Cond::Ls => Cond::Cs,
        Cond::Hi => Cond::Cc,
        Cond::Cs => Cond::Ls,
        Cond::Mi => unreachable!("float Mi is not swapped"),
        Cond::Vs => unreachable!("overflow Vs is not swapped"),
    }
}

fn emit_int_cmp<L: Fn(VReg) -> RegLoc>(
    asm: &mut ArmAsm,
    cond: Cond,
    lhs: VReg,
    rhs: VReg,
    const_ints: &[Option<i64>],
    loc_of: &L,
    slot_off: &impl Fn(usize) -> usize,
) -> Cond {
    if let Some(imm) = small_imm12(const_ints, rhs) {
        let rl = load_loc(asm, loc_of(lhs), T0, slot_off);
        asm.cmp_imm12(rl, imm);
        cond
    } else if let Some(imm) = small_imm12(const_ints, lhs) {
        let rr = load_loc(asm, loc_of(rhs), T0, slot_off);
        asm.cmp_imm12(rr, imm);
        swap_cmp_cond(cond)
    } else {
        let rl = load_loc(asm, loc_of(lhs), T0, slot_off);
        let rr = load_loc(asm, loc_of(rhs), T1, slot_off);
        asm.cmp_reg(rl, rr);
        cond
    }
}

fn emit_ssa_func<F>(
    asm: &mut ArmAsm,
    func: &SsaFunc,
    env: &ArmEmitEnv<'_, F>,
) -> Result<(), LowerError>
where
    F: Fn(&str) -> String,
{
    let outgoing_extra = max_call_extra_args(func);
    let outgoing_bytes = outgoing_extra * 8;
    let max_bargs = max_block_arg_count(func);
    let max_host = max_host_call_slots(func);
    let (const_ints, use_counts, absorbed_consts) = collect_const_ints_and_uses(func);
    let plan = allocate_linear_scan_excluding(func, &AARCH64_REGALLOC_CFG, &absorbed_consts);
    let spill_base = outgoing_bytes;
    let save_base = spill_base + plan.spill_count * 8;
    let tmp_base = save_base + plan.used_callee.len() * 8;
    let local_base = tmp_base + max_bargs.max(max_host).max(4) * 8;
    let (rel_local_offs, local_bytes) = pack_local_alloc_slots(func, &plan);
    let local_alloc_offs: BTreeMap<_, _> = rel_local_offs
        .into_iter()
        .map(|(dst, off)| (dst, local_base + off))
        .collect();
    let raw_frame = local_base + local_bytes;
    let frame_size = (raw_frame + 15) & !15;

    let loc_of = |v: VReg| -> RegLoc { plan.locs[v] };
    let slot_off = |slot: usize| -> usize { spill_base + slot * 8 };
    let tmp_slot = |idx: usize| -> usize { tmp_base + idx * 8 };
    let bail_label =
        if env.metering_active && env.opts.limits.trap_mode == TrapMode::StructuredError {
            Some(asm.new_label())
        } else {
            None
        };

    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(frame_size as u32);

    for (idx, &r) in plan.used_callee.iter().enumerate() {
        asm.str_sp_off(r, save_base + idx * 8);
    }

    for (idx, &v) in func.params.iter().enumerate() {
        let dst_loc = loc_of(v);
        if idx < 8 {
            store_loc(asm, dst_loc, idx as u8, &slot_off);
        } else {
            let rd = dst_loc_reg(dst_loc, T0);
            asm.ldr_base(rd, REG_FRAME, 16 + (idx - 8) * 8);
            store_loc(asm, dst_loc, rd, &slot_off);
        }
    }

    if env.metering_active {
        asm.mov_imm64(0, 1);
        asm.bl_sym("__mimoid_consume_fuel");
        if let Some(bail) = bail_label {
            asm.cbnz_label(0, bail);
        }
    }

    let mut block_labels = Vec::with_capacity(func.blocks.len());
    for _ in &func.blocks {
        block_labels.push(asm.new_label());
    }

    let unwound = results_of_unwound_calls(func);
    for (bb_idx, bb) in func.blocks.iter().enumerate() {
        asm.bind(block_labels[bb_idx]);
        let fused_cmp = detect_fused_cmp(func, bb, &use_counts);
        let emit_len = if fused_cmp.is_some() {
            bb.insts.len() - 1
        } else {
            bb.insts.len()
        };
        for inst in &bb.insts[..emit_len] {
            if let SsaInst::Drop { src } = inst
                && unwound.get(&bb.id).is_some_and(|regs| regs.contains(src))
            {
                // `__mimoid_drop` checks the tag; the inline form for `HeapPtr` does not.
                let rs = load_loc(asm, loc_of(*src), 0, &slot_off);
                if rs != 0 {
                    asm.mov_reg(0, rs);
                }
                asm.bl_sym("__mimoid_drop");
                continue;
            }
            if let SsaInst::ThunkYield {
                dst,
                thunk_self,
                child,
                cont_func,
            } = inst
            {
                // `dst` becomes the thunk function's return value; the instructions after it
                // (the drop of `child`, the return) still run (root ADR 0160).
                if env.opts.concurrency == ConcurrencyMode::MultiThread {
                    let rc = load_loc(asm, loc_of(*child), 0, &slot_off);
                    if rc != 0 {
                        asm.mov_reg(0, rc);
                    }
                    asm.bl_sym("__mimoid_force");
                    let failed = asm.new_label();
                    let done = asm.new_label();
                    if bail_label.is_some() {
                        asm.adrp_add(T0, RelocTarget::Data(0));
                        asm.ldr_base(T1, T0, DATA_OFF_EXC_ACTIVE);
                        asm.cbnz_label(T1, failed);
                        if env.metering_active
                            && env.opts.limits.trap_mode == TrapMode::StructuredError
                        {
                            asm.ldr_base(T1, T0, DATA_OFF_ERR);
                            asm.cbnz_label(T1, failed);
                        }
                    }
                    asm.mov_reg(T2, 0); // forced_child
                    let rs = load_loc(asm, loc_of(*thunk_self), 0, &slot_off);
                    if rs != 0 {
                        asm.mov_reg(0, rs);
                    }
                    asm.mov_reg(1, T2);
                    asm.bl_sym(&(env.user_sym)(cont_func));
                    store_loc(asm, loc_of(*dst), 0, &slot_off);
                    asm.b_label(done);
                    asm.bind(failed);
                    asm.mov_imm64(T0, 1); // tagged 0
                    store_loc(asm, loc_of(*dst), T0, &slot_off);
                    asm.bind(done);
                } else {
                    let rc = load_loc(asm, loc_of(*child), T0, &slot_off);
                    asm.adrp_add(T1, RelocTarget::Data(0));
                    asm.str_base(rc, T1, DATA_OFF_FORCE_YIELD_CHILD);
                    asm.adrp_add(T2, RelocTarget::Func((env.user_sym)(cont_func)));
                    asm.str_base(T2, T1, DATA_OFF_FORCE_YIELD_CONT);
                    asm.mov_imm64(T0, 1); // tagged 0
                    store_loc(asm, loc_of(*dst), T0, &slot_off);
                }
                continue;
            }
            emit_ssa_inst(
                asm,
                func,
                inst,
                &const_ints,
                &absorbed_consts,
                &loc_of,
                &slot_off,
                &tmp_slot,
                &local_alloc_offs,
                env,
                bail_label,
            )?;
        }
        emit_ssa_term(
            asm,
            func,
            bb_idx,
            bb.insts.len(),
            &bb.term,
            fused_cmp,
            &const_ints,
            &block_labels,
            &loc_of,
            &slot_off,
            &tmp_slot,
            &plan,
            save_base,
            env,
            bail_label,
        )?;
    }

    if let Some(bail) = bail_label {
        asm.bind(bail);
        asm.mov_imm64(0, 0);
        emit_restore_callee(asm, &plan, save_base);
        asm.ldp_fp_lr_post();
        asm.ret();
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_ssa_inst<F, L>(
    asm: &mut ArmAsm,
    func: &SsaFunc,
    inst: &SsaInst,
    const_ints: &[Option<i64>],
    absorbed_consts: &[bool],
    loc_of: &L,
    slot_off: &impl Fn(usize) -> usize,
    tmp_slot: &impl Fn(usize) -> usize,
    local_alloc_offs: &BTreeMap<VReg, usize>,
    env: &ArmEmitEnv<'_, F>,
    bail_label: Option<usize>,
) -> Result<(), LowerError>
where
    F: Fn(&str) -> String,
    L: Fn(VReg) -> RegLoc,
{
    let emit_err_check = |asm: &mut ArmAsm| {
        if let Some(bail) = bail_label {
            asm.adrp_add(T0, RelocTarget::Data(0));
            asm.ldr_base(T1, T0, DATA_OFF_ERR);
            asm.cbnz_label(T1, bail);
        }
    };
    match inst {
        SsaInst::ConstInt { dst, val } => {
            if absorbed_consts.get(*dst).copied() == Some(true) {
                return Ok(());
            }
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            asm.mov_imm64(rd, *val as u64);
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::ConstBool { dst, val } => {
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            asm.mov_imm64(rd, u64::from(*val));
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::ConstFloat { dst, bits } => {
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            asm.mov_imm64(rd, *bits);
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::CafRef { dst, caf } => {
            let cell = env
                .rodata
                .cyclic
                .caf_cells
                .iter()
                .find(|c| &c.func == caf)
                .ok_or_else(|| LowerError::new(format!("missing CAF cell for '{caf}'")))?;
            let entry_sym = (env.user_sym)(&caf_entry_name(caf));
            let is_mt = env.opts.concurrency == ConcurrencyMode::MultiThread;
            emit_caf_cell_ref_arm(asm, cell.data_off, &entry_sym, is_mt);
            store_loc(asm, loc_of(*dst), T0, slot_off);
        }
        SsaInst::ConstStr { dst, text } => {
            let off = env
                .rodata
                .offsets
                .get(text)
                .copied()
                .ok_or_else(|| LowerError::new(format!("missing string literal '{text}'")))?;
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            asm.adrp_add(rd, RelocTarget::Rodata(off));
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::HostOpaqueLit {
            dst,
            type_tag,
            handle,
        } => {
            asm.mov_imm64(0, 24);
            asm.bl_sym("__mimoid_alloc");
            if let Some(bail) = bail_label {
                asm.cbz_label(0, bail);
            }
            asm.mov_imm64(T0, 1);
            asm.strw_base(T0, 0, 0);
            asm.mov_imm64(T0, u64::from(TAG_HOST_OPAQUE));
            asm.strw_base(T0, 0, 4);
            asm.mov_imm64(T0, u64::from(host_opaque_type_id(type_tag)));
            asm.strw_base(T0, 0, 8);
            asm.mov_imm64(T0, 0);
            asm.strw_base(T0, 0, 12);
            asm.mov_imm64(T0, *handle);
            asm.str_base(T0, 0, 16);
            store_loc(asm, loc_of(*dst), 0, slot_off);
        }
        SsaInst::BigIntLit { dst, neg, words } => {
            let mut trimmed = words.clone();
            while let Some(&0) = trimmed.last() {
                trimmed.pop();
            }
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            if let Some(imm) = small_int_imm_native(*neg, &trimmed) {
                asm.mov_imm64(rd, imm as u64);
            } else {
                let off = env
                    .rodata
                    .bigint_offsets
                    .get(&(*neg, trimmed))
                    .copied()
                    .ok_or_else(|| LowerError::new("missing BigIntLit rodata entry"))?;
                asm.adrp_add(rd, RelocTarget::Rodata(off));
            }
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::UnOp { dst, op, arg } => {
            if matches!(op, PrimOp::Neg)
                && (func.vreg_types.get(*arg).copied() == Some(ValType::SmallInt)
                    || func.vreg_types.get(*dst).copied() == Some(ValType::SmallInt))
            {
                let ra = load_loc(asm, loc_of(*arg), 0, slot_off);
                if ra != 0 {
                    asm.mov_reg(0, ra);
                }
                asm.bl_sym("__mimoid_exact_neg");
                emit_err_check(asm);
                store_loc(asm, loc_of(*dst), 0, slot_off);
                return Ok(());
            }
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            let ra = load_loc(asm, loc_of(*arg), T0, slot_off);
            match op {
                PrimOp::Neg => {
                    asm.mov_imm64(T1, 0);
                    asm.sub_reg(rd, T1, ra);
                }
                PrimOp::BitNot => asm.mvn_reg(rd, ra),
                PrimOp::FNeg => {
                    asm.fmov_d_x(0, ra);
                    asm.fneg_d(0, 0);
                    asm.fmov_x_d(rd, 0);
                }
                PrimOp::FAbs => {
                    asm.fmov_d_x(0, ra);
                    asm.fabs_d(0, 0);
                    asm.fmov_x_d(rd, 0);
                }
                PrimOp::FSqrt => {
                    asm.fmov_d_x(0, ra);
                    asm.fsqrt_d(0, 0);
                    asm.fmov_x_d(rd, 0);
                }
                PrimOp::FRound32 => {
                    asm.fmov_d_x(0, ra);
                    asm.fcvt_s_d(0, 0);
                    asm.fcvt_d_s(0, 0);
                    asm.fmov_x_d(rd, 0);
                }
                PrimOp::IntToFloat => {
                    asm.scvtf_d_x(0, ra);
                    asm.fmov_x_d(rd, 0);
                }
                PrimOp::FloatToInt => {
                    asm.fmov_d_x(0, ra);
                    asm.fcvtzs_x_d(rd, 0);
                }
                PrimOp::StrLen | PrimOp::ArrayLen | PrimOp::BytesLen => {
                    let nz = asm.new_label();
                    let done = asm.new_label();
                    asm.cbnz_label(ra, nz);
                    asm.mov_imm64(rd, 0);
                    asm.b_label(done);
                    asm.bind(nz);
                    asm.ldrw_base(rd, ra, 8);
                    asm.bind(done);
                }
                PrimOp::CharToStr
                | PrimOp::IntToStr
                | PrimOp::RefNew
                | PrimOp::RefGet
                | PrimOp::BytesNew => {
                    if ra != 0 {
                        asm.mov_reg(0, ra);
                    }
                    let helper = match op {
                        PrimOp::CharToStr => "__mimoid_char_to_str",
                        PrimOp::IntToStr => "__mimoid_int_to_str",
                        PrimOp::RefNew => "__mimoid_ref_new",
                        PrimOp::RefGet => "__mimoid_ref_get",
                        PrimOp::BytesNew => "__mimoid_bytes_new",
                        _ => unreachable!(),
                    };
                    asm.bl_sym(helper);
                    emit_err_check(asm);
                    store_loc(asm, dl, 0, slot_off);
                    return Ok(());
                }
                PrimOp::ExactIsSmall => {
                    asm.mov_imm64(T1, 1);
                    asm.and_reg(rd, ra, T1);
                }
                PrimOp::ExactSmallVal => {
                    asm.asr_imm(rd, ra, 1);
                }
                PrimOp::ExactFromSmall => {
                    asm.lsl_imm(rd, ra, 1);
                    asm.mov_imm64(T1, 1);
                    asm.orr_reg(rd, rd, T1);
                }
                _ => return Err(LowerError::new("invalid unary op")),
            }
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::TriOp {
            dst,
            op,
            arg0,
            arg1,
            arg2,
        } => match op {
            PrimOp::StrSlice | PrimOp::ArraySet => {
                let r0 = load_loc(asm, loc_of(*arg0), T0, slot_off);
                let r1 = load_loc(asm, loc_of(*arg1), T1, slot_off);
                let r2 = load_loc(asm, loc_of(*arg2), T2, slot_off);
                if r0 != 0 {
                    asm.mov_reg(0, r0);
                }
                if r1 != 1 {
                    asm.mov_reg(1, r1);
                }
                if r2 != 2 {
                    asm.mov_reg(2, r2);
                }
                let helper = if *op == PrimOp::StrSlice {
                    "__mimoid_str_slice"
                } else {
                    "__mimoid_array_set"
                };
                asm.bl_sym(helper);
                emit_err_check(asm);
                store_loc(asm, loc_of(*dst), 0, slot_off);
            }
            PrimOp::BytesSet => {
                let r0 = load_loc(asm, loc_of(*arg0), T0, slot_off);
                let r1 = load_loc(asm, loc_of(*arg1), T1, slot_off);
                let r2 = load_loc(asm, loc_of(*arg2), T2, slot_off);
                let done = asm.new_label();
                asm.cbz_label(r0, done);
                asm.cmp_imm12(r1, 0);
                asm.b_cond_label(Cond::Lt, done);
                asm.ldrw_base(T3, r0, 8);
                asm.cmp_reg(r1, T3);
                asm.b_cond_label(Cond::Ge, done);
                asm.add_imm12(T3, r0, 16);
                asm.strb_reg(r2, T3, r1);
                asm.bind(done);
                let dl = loc_of(*dst);
                let rd = dst_loc_reg(dl, T0);
                asm.mov_imm64(rd, 0);
                store_loc(asm, dl, rd, slot_off);
            }
            PrimOp::BytesSetU32 => {
                let r0 = load_loc(asm, loc_of(*arg0), T0, slot_off);
                let r1 = load_loc(asm, loc_of(*arg1), T1, slot_off);
                let r2 = load_loc(asm, loc_of(*arg2), T2, slot_off);
                let done = asm.new_label();
                asm.cbz_label(r0, done);
                asm.cmp_imm12(r1, 0);
                asm.b_cond_label(Cond::Lt, done);
                asm.ldrw_base(T3, r0, 8);
                asm.cmp_imm12(T3, 4);
                asm.b_cond_label(Cond::Cc, done);
                asm.sub_imm12(T3, T3, 4);
                asm.lsr_imm(T3, T3, 2);
                asm.cmp_reg(r1, T3);
                asm.b_cond_label(Cond::Hi, done);
                asm.lsl_imm(T3, r1, 2);
                asm.add_reg(T3, r0, T3);
                asm.strw_base(r2, T3, 16);
                asm.bind(done);
                let dl = loc_of(*dst);
                let rd = dst_loc_reg(dl, T0);
                asm.mov_imm64(rd, 0);
                store_loc(asm, dl, rd, slot_off);
            }
            _ => return Err(LowerError::new("invalid ternary op")),
        },
        SsaInst::BytesCopy {
            dst,
            dst_bytes,
            dst_off,
            src_bytes,
            src_off,
            len,
        } => {
            emit_call_args(
                asm,
                &[*dst_bytes, *dst_off, *src_bytes, *src_off, *len],
                loc_of,
                slot_off,
                tmp_slot,
            );
            asm.bl_sym("__mimoid_bytes_copy");
            store_loc(asm, loc_of(*dst), 0, slot_off);
        }
        SsaInst::BytesFill {
            dst,
            dst_bytes,
            off,
            len,
            byte_val,
        } => {
            emit_call_args(
                asm,
                &[*dst_bytes, *off, *len, *byte_val],
                loc_of,
                slot_off,
                tmp_slot,
            );
            asm.bl_sym("__mimoid_bytes_fill");
            store_loc(asm, loc_of(*dst), 0, slot_off);
        }
        SsaInst::BinOp { dst, op, lhs, rhs } => {
            let dl = loc_of(*dst);
            let is_exact = super::is_exact_binop(&func.vreg_types, *op, *lhs, *rhs, *dst);
            if is_exact {
                let r0 = load_loc(asm, loc_of(*lhs), 0, slot_off);
                if r0 != 0 {
                    asm.mov_reg(0, r0);
                }
                let r1 = load_loc(asm, loc_of(*rhs), 1, slot_off);
                if r1 != 1 {
                    asm.mov_reg(1, r1);
                }
                match op {
                    PrimOp::Add | PrimOp::Sub | PrimOp::Mul => {
                        let op_code = match op {
                            PrimOp::Add => 0,
                            PrimOp::Sub => 1,
                            PrimOp::Mul => 2,
                            _ => unreachable!(),
                        };
                        asm.mov_imm64(2, op_code);
                        asm.bl_sym("__mimoid_exact_arith");
                        emit_err_check(asm);
                        store_loc(asm, dl, 0, slot_off);
                    }
                    PrimOp::Eq | PrimOp::Ne | PrimOp::Lt | PrimOp::Le | PrimOp::Gt | PrimOp::Ge => {
                        asm.bl_sym("__mimoid_exact_cmp");
                        let rd = dst_loc_reg(dl, T0);
                        asm.cmp_imm12(0, 0);
                        let cond = match op {
                            PrimOp::Eq => Cond::Eq,
                            PrimOp::Ne => Cond::Ne,
                            PrimOp::Lt => Cond::Lt,
                            PrimOp::Le => Cond::Le,
                            PrimOp::Gt => Cond::Gt,
                            PrimOp::Ge => Cond::Ge,
                            _ => unreachable!(),
                        };
                        asm.cset(rd, cond);
                        store_loc(asm, dl, rd, slot_off);
                    }
                    _ => unreachable!(),
                }
                return Ok(());
            }
            match op {
                PrimOp::Append | PrimOp::StrEq => {
                    let r0 = load_loc(asm, loc_of(*lhs), 0, slot_off);
                    if r0 != 0 {
                        asm.mov_reg(0, r0);
                    }
                    let r1 = load_loc(asm, loc_of(*rhs), 1, slot_off);
                    if r1 != 1 {
                        asm.mov_reg(1, r1);
                    }
                    let helper = if matches!(op, PrimOp::Append) {
                        "__mimoid_append"
                    } else {
                        "__mimoid_str_eq"
                    };
                    asm.bl_sym(helper);
                    if matches!(op, PrimOp::Append) {
                        emit_err_check(asm);
                    }
                    store_loc(asm, dl, 0, slot_off);
                    return Ok(());
                }
                PrimOp::RefSet | PrimOp::ArrayNew | PrimOp::ArrayGet => {
                    let r0 = load_loc(asm, loc_of(*lhs), 0, slot_off);
                    if r0 != 0 {
                        asm.mov_reg(0, r0);
                    }
                    let r1 = load_loc(asm, loc_of(*rhs), 1, slot_off);
                    if r1 != 1 {
                        asm.mov_reg(1, r1);
                    }
                    let helper = match op {
                        PrimOp::RefSet => "__mimoid_ref_set",
                        PrimOp::ArrayNew => "__mimoid_array_new",
                        PrimOp::ArrayGet => "__mimoid_array_get",
                        _ => unreachable!(),
                    };
                    asm.bl_sym(helper);
                    emit_err_check(asm);
                    store_loc(asm, dl, 0, slot_off);
                    return Ok(());
                }
                _ => {}
            }
            let rd = dst_loc_reg(dl, T0);
            if *op == PrimOp::Add {
                if let Some(imm) = small_imm12(const_ints, *rhs) {
                    let rl = load_loc(asm, loc_of(*lhs), T0, slot_off);
                    asm.add_imm12(rd, rl, imm);
                    store_loc(asm, dl, rd, slot_off);
                    return Ok(());
                } else if let Some(imm) = small_imm12(const_ints, *lhs) {
                    let rr = load_loc(asm, loc_of(*rhs), T0, slot_off);
                    asm.add_imm12(rd, rr, imm);
                    store_loc(asm, dl, rd, slot_off);
                    return Ok(());
                }
            } else if *op == PrimOp::Sub
                && let Some(imm) = small_imm12(const_ints, *rhs)
            {
                let rl = load_loc(asm, loc_of(*lhs), T0, slot_off);
                asm.sub_imm12(rd, rl, imm);
                store_loc(asm, dl, rd, slot_off);
                return Ok(());
            } else if let Some(cond) = int_cmp_cond(*op) {
                let eff_cond = emit_int_cmp(asm, cond, *lhs, *rhs, const_ints, loc_of, slot_off);
                asm.cset(rd, eff_cond);
                store_loc(asm, dl, rd, slot_off);
                return Ok(());
            }
            let rl = load_loc(asm, loc_of(*lhs), T0, slot_off);
            let rr = load_loc(asm, loc_of(*rhs), T1, slot_off);
            match op {
                PrimOp::Add => asm.add_reg(rd, rl, rr),
                PrimOp::Sub => asm.sub_reg(rd, rl, rr),
                PrimOp::Mul => asm.mul_reg(rd, rl, rr),
                PrimOp::Div => asm.sdiv_reg(rd, rl, rr),
                PrimOp::Mod => {
                    asm.sdiv_reg(T2, rl, rr);
                    asm.msub_reg(rd, T2, rr, rl);
                }
                PrimOp::Eq => {
                    asm.cmp_reg(rl, rr);
                    asm.cset(rd, Cond::Eq);
                }
                PrimOp::Ne => {
                    asm.cmp_reg(rl, rr);
                    asm.cset(rd, Cond::Ne);
                }
                PrimOp::Lt => {
                    asm.cmp_reg(rl, rr);
                    asm.cset(rd, Cond::Lt);
                }
                PrimOp::Gt => {
                    asm.cmp_reg(rl, rr);
                    asm.cset(rd, Cond::Gt);
                }
                PrimOp::Le => {
                    asm.cmp_reg(rl, rr);
                    asm.cset(rd, Cond::Le);
                }
                PrimOp::Ge => {
                    asm.cmp_reg(rl, rr);
                    asm.cset(rd, Cond::Ge);
                }
                PrimOp::BitAnd => asm.and_reg(rd, rl, rr),
                PrimOp::BitOr => asm.orr_reg(rd, rl, rr),
                PrimOp::BitXor => asm.eor_reg(rd, rl, rr),
                PrimOp::Shl => asm.lslv_reg(rd, rl, rr),
                PrimOp::LShr => asm.lsrv_reg(rd, rl, rr),
                PrimOp::AShr => asm.asrv_reg(rd, rl, rr),
                PrimOp::UDiv | PrimOp::UMod => {
                    let nz = asm.new_label();
                    let done = asm.new_label();
                    asm.cbnz_label(rr, nz);
                    asm.mov_imm64(rd, 0);
                    asm.b_label(done);
                    asm.bind(nz);
                    if *op == PrimOp::UDiv {
                        asm.udiv_reg(rd, rl, rr);
                    } else {
                        asm.udiv_reg(T2, rl, rr);
                        asm.msub_reg(rd, T2, rr, rl);
                    }
                    asm.bind(done);
                }
                PrimOp::ULt => {
                    asm.cmp_reg(rl, rr);
                    asm.cset(rd, Cond::Cc);
                }
                PrimOp::ULe => {
                    asm.cmp_reg(rl, rr);
                    asm.cset(rd, Cond::Ls);
                }
                PrimOp::UGt => {
                    asm.cmp_reg(rl, rr);
                    asm.cset(rd, Cond::Hi);
                }
                PrimOp::UGe => {
                    asm.cmp_reg(rl, rr);
                    asm.cset(rd, Cond::Cs);
                }
                PrimOp::FAdd | PrimOp::FSub | PrimOp::FMul | PrimOp::FDiv => {
                    asm.fmov_d_x(0, rl);
                    asm.fmov_d_x(1, rr);
                    match op {
                        PrimOp::FAdd => asm.fadd_d(0, 0, 1),
                        PrimOp::FSub => asm.fsub_d(0, 0, 1),
                        PrimOp::FMul => asm.fmul_d(0, 0, 1),
                        PrimOp::FDiv => asm.fdiv_d(0, 0, 1),
                        _ => unreachable!(),
                    }
                    asm.fmov_x_d(rd, 0);
                }
                PrimOp::FEq
                | PrimOp::FNe
                | PrimOp::FLt
                | PrimOp::FLe
                | PrimOp::FGt
                | PrimOp::FGe => {
                    asm.fmov_d_x(0, rl);
                    asm.fmov_d_x(1, rr);
                    asm.fcmp_d(0, 1);
                    let cond = match op {
                        PrimOp::FEq => Cond::Eq,
                        PrimOp::FNe => Cond::Ne,
                        PrimOp::FLt => Cond::Mi,
                        PrimOp::FLe => Cond::Ls,
                        PrimOp::FGt => Cond::Gt,
                        PrimOp::FGe => Cond::Ge,
                        _ => unreachable!(),
                    };
                    asm.cset(rd, cond);
                }
                PrimOp::StrByteAt | PrimOp::BytesGet => {
                    let oob = asm.new_label();
                    let done = asm.new_label();
                    asm.cbz_label(rl, oob);
                    asm.cmp_imm12(rr, 0);
                    asm.b_cond_label(Cond::Lt, oob);
                    asm.ldrw_base(T2, rl, 8);
                    asm.cmp_reg(rr, T2);
                    asm.b_cond_label(Cond::Ge, oob);
                    asm.add_imm12(T2, rl, 16);
                    asm.ldrb_reg(rd, T2, rr);
                    asm.b_label(done);
                    asm.bind(oob);
                    asm.mov_imm64(rd, (-1i64) as u64);
                    asm.bind(done);
                }
                PrimOp::BytesGetU32 => {
                    let oob = asm.new_label();
                    let done = asm.new_label();
                    asm.cbz_label(rl, oob);
                    asm.cmp_imm12(rr, 0);
                    asm.b_cond_label(Cond::Lt, oob);
                    asm.ldrw_base(T2, rl, 8);
                    asm.cmp_imm12(T2, 4);
                    asm.b_cond_label(Cond::Cc, oob);
                    asm.sub_imm12(T2, T2, 4);
                    asm.lsr_imm(T2, T2, 2);
                    asm.cmp_reg(rr, T2);
                    asm.b_cond_label(Cond::Hi, oob);
                    asm.lsl_imm(T2, rr, 2);
                    asm.add_reg(T2, rl, T2);
                    asm.ldrw_base(rd, T2, 16);
                    asm.b_label(done);
                    asm.bind(oob);
                    asm.mov_imm64(rd, 0);
                    asm.bind(done);
                }
                PrimOp::Append | PrimOp::StrEq => unreachable!(),
                _ => return Err(LowerError::new("unary/ternary op in binop")),
            }
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::Select {
            dst,
            cond,
            then_val,
            else_val,
        } => {
            let rc = load_loc(asm, loc_of(*cond), T0, slot_off);
            let rt = load_loc(asm, loc_of(*then_val), T1, slot_off);
            let re = load_loc(asm, loc_of(*else_val), T2, slot_off);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            asm.cmp_imm12(rc, 0);
            asm.csel(rd, rt, re, Cond::Ne);
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::AllocCon {
            dst,
            tag,
            fields,
            is_local,
        } => {
            if *is_local && let Some(&off) = local_alloc_offs.get(dst) {
                asm.add_imm12(0, REG_SP, off as u32);
            } else {
                asm.mov_imm64(0, (16 + fields.len() * 8) as u64);
                asm.bl_sym("__mimoid_alloc_uninit");
                if let Some(bail) = bail_label {
                    asm.cbz_label(0, bail);
                }
            }
            emit_init_con_fields(asm, func, *tag, fields, loc_of, slot_off);
            if *is_local && local_alloc_offs.contains_key(dst) {
                asm.mov_imm64(T0, i32::MAX as u64);
                asm.strw_base(T0, 0, 0);
            }
            store_loc(asm, loc_of(*dst), 0, slot_off);
        }
        SsaInst::DropReuse { dst_token, src, .. } => {
            let rs = load_loc(asm, loc_of(*src), 0, slot_off);
            if rs != 0 {
                asm.mov_reg(0, rs);
            }
            let slow = asm.new_label();
            let done = asm.new_label();
            asm.cbz_label(0, slow);
            if env.opts.concurrency == ConcurrencyMode::MultiThread {
                asm.ldarw(T0, 0);
            } else {
                asm.ldrw_base(T0, 0, 0);
            }
            asm.cmp_imm12(T0, 1);
            asm.b_cond_label(Cond::Eq, done);
            asm.bind(slow);
            asm.bl_sym("__mimoid_drop_reuse");
            asm.bind(done);
            store_loc(asm, loc_of(*dst_token), 0, slot_off);
        }
        SsaInst::AllocReuse {
            dst,
            token,
            tag,
            fields,
            guaranteed_unique,
        } => {
            let rt = load_loc(asm, loc_of(*token), 0, slot_off);
            if rt != 0 {
                asm.mov_reg(0, rt);
            }
            if !*guaranteed_unique {
                let have_tok = asm.new_label();
                asm.cbnz_label(0, have_tok);
                asm.mov_imm64(0, (16 + fields.len() * 8) as u64);
                asm.bl_sym("__mimoid_alloc_uninit");
                if let Some(bail) = bail_label {
                    asm.cbz_label(0, bail);
                }
                asm.bind(have_tok);
            }
            emit_init_con_fields(asm, func, *tag, fields, loc_of, slot_off);
            store_loc(asm, loc_of(*dst), 0, slot_off);
        }
        SsaInst::Dup { src } => {
            let src_ty = func.vreg_types.get(*src).copied();
            if src_ty.is_none_or(ValType::may_be_heap_ptr) {
                if env.opts.concurrency == ConcurrencyMode::MultiThread {
                    let rs = load_loc(asm, loc_of(*src), 0, slot_off);
                    if rs != 0 {
                        asm.mov_reg(0, rs);
                    }
                    asm.bl_sym("__mimoid_dup");
                } else {
                    let rs = load_loc(asm, loc_of(*src), T0, slot_off);
                    let done = asm.new_label();
                    let known_heap_ptr = matches!(
                        src_ty,
                        Some(ValType::HeapPtr | ValType::Bytes | ValType::HostOpaque)
                    );
                    if known_heap_ptr {
                        asm.cbz_label(rs, done);
                    } else {
                        asm.tbnz_bit0_label(rs, done);
                        asm.cmp_imm12(rs, 0xFFF);
                        asm.b_cond_label(Cond::Le, done);
                        asm.mov_imm64(T1, 7);
                        asm.and_reg(T2, rs, T1);
                        asm.cbnz_label(T2, done);
                    }
                    asm.ldrsw_base(T1, rs, 0);
                    if env.rodata.cycle_state.is_some() {
                        asm.cbz_label(T1, done);
                    } else {
                        asm.cmp_imm12(T1, 0);
                        asm.b_cond_label(Cond::Le, done);
                    }
                    asm.cmn_w_imm1_overflow(T1);
                    asm.b_cond_label(Cond::Vs, done);
                    asm.add_imm12(T1, T1, 1);
                    asm.strw_base(T1, rs, 0);
                    asm.bind(done);
                }
            }
        }
        SsaInst::Drop { src } => {
            let src_ty = func.vreg_types.get(*src).copied();
            if src_ty.is_none_or(ValType::may_be_heap_ptr) {
                if env.opts.concurrency == ConcurrencyMode::MultiThread {
                    let rs = load_loc(asm, loc_of(*src), 0, slot_off);
                    if rs != 0 {
                        asm.mov_reg(0, rs);
                    }
                    asm.bl_sym("__mimoid_drop");
                } else {
                    let rs = load_loc(asm, loc_of(*src), T0, slot_off);
                    let do_free = asm.new_label();
                    let done = asm.new_label();
                    let known_heap_ptr = matches!(
                        src_ty,
                        Some(ValType::HeapPtr | ValType::Bytes | ValType::HostOpaque)
                    );
                    if known_heap_ptr {
                        asm.cbz_label(rs, done);
                    } else {
                        asm.tbnz_bit0_label(rs, done);
                        asm.cmp_imm12(rs, 0xFFF);
                        asm.b_cond_label(Cond::Le, done);
                        asm.mov_imm64(T1, 7);
                        asm.and_reg(T2, rs, T1);
                        asm.cbnz_label(T2, done);
                    }
                    asm.ldrsw_base(T1, rs, 0);
                    asm.cmp_imm12(T1, 1);
                    asm.b_cond_label(Cond::Eq, do_free);
                    let candidate = env.rodata.cycle_state.map(|_| asm.new_label());
                    asm.b_cond_label(Cond::Lt, candidate.unwrap_or(done));
                    asm.cmn_w_imm1_overflow(T1);
                    asm.b_cond_label(Cond::Vs, done);
                    asm.sub_imm12(T1, T1, 1);
                    asm.strw_base(T1, rs, 0);
                    asm.b_label(done);
                    if let Some(candidate) = candidate {
                        asm.bind(candidate);
                        if env.opts.cycle_settings.check {
                            // The helper stops at a count of 0.
                            asm.b_label(do_free);
                        }
                        asm.cbz_label(T1, done);
                        asm.sub_imm12(T1, T1, 1);
                        asm.strw_base(T1, rs, 0);
                        asm.b_label(done);
                    }
                    asm.bind(do_free);
                    if rs != 0 {
                        asm.mov_reg(0, rs);
                    }
                    asm.bl_sym("__mimoid_drop");
                    asm.bind(done);
                }
            }
        }
        SsaInst::LoadTag { dst, src } => {
            let rs = load_loc(asm, loc_of(*src), T0, slot_off);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            asm.ldrsw_base(rd, rs, 4);
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::LoadField { dst, src, index } => {
            let rs = load_loc(asm, loc_of(*src), T0, slot_off);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            asm.ldr_base(rd, rs, 16 + index * 8);
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::StoreField {
            obj,
            byte_offset,
            val,
        } => {
            let ro = load_loc(asm, loc_of(*obj), T0, slot_off);
            let rv = load_loc(asm, loc_of(*val), T1, slot_off);
            if *byte_offset <= 32760 && byte_offset.is_multiple_of(8) {
                asm.str_base(rv, ro, *byte_offset);
            } else {
                asm.mov_imm64(T2, *byte_offset as u64);
                asm.add_reg(T2, ro, T2);
                asm.str_base(rv, T2, 0);
            }
        }
        SsaInst::MakeCyclic { obj } => {
            let ro = load_loc(asm, loc_of(*obj), 0, slot_off);
            if ro != 0 {
                asm.mov_reg(0, ro);
            }
            asm.bl_sym(CYCLE_NEW_SYM);
        }
        SsaInst::MakeImmortal { obj } => {
            let ro = load_loc(asm, loc_of(*obj), T0, slot_off);
            asm.mov_imm64(T1, i32::MAX as u64);
            if env.opts.concurrency == ConcurrencyMode::MultiThread {
                asm.stlrw(T1, ro);
            } else {
                asm.strw_base(T1, ro, 0);
            }
        }
        SsaInst::Call { args, func, .. } if func == "__mimoid_thunk_take" => {
            // An error that is not an exception evaluates the thunk again, so it keeps them.
            if env.opts.limits.trap_mode != TrapMode::StructuredError
                && env.opts.concurrency != ConcurrencyMode::MultiThread
            {
                emit_call_args(asm, args, loc_of, slot_off, tmp_slot);
                asm.bl_sym("__mimoid_thunk_take");
            }
        }
        SsaInst::Call { dst, func, args } => {
            if !env.fn_lookup.contains(func) {
                return Err(LowerError::new(format!("unknown function '{func}'")));
            }
            if env.metering_active {
                asm.bl_sym("__mimoid_enter_depth");
                if let Some(bail) = bail_label {
                    asm.cbnz_label(0, bail);
                }
            }
            emit_call_args(asm, args, loc_of, slot_off, tmp_slot);
            asm.bl_sym(&(env.user_sym)(func));
            store_loc(asm, loc_of(*dst), 0, slot_off);
            if env.metering_active {
                asm.bl_sym("__mimoid_leave_depth");
                emit_err_check(asm);
            }
        }
        SsaInst::MakeClosure {
            dst,
            func,
            captures,
        } => {
            let meta = env
                .fn_lookup
                .get(func)
                .ok_or_else(|| LowerError::new(format!("unknown closure target '{func}'")))?;
            let fn_id = meta
                .adapter_idx
                .ok_or_else(|| LowerError::new(format!("missing closure adapter for '{func}'")))?;
            let adapter_sym = format!("__mimoid_adapter_{fn_id}");
            let step_sym = meta
                .step_adapter_idx
                .map(|id| format!("__mimoid_adapter_{id}"));
            let is_tramp_k = func.starts_with("__tramp_k_") && step_sym.is_some();
            let arity_and_flags: u32 = (meta.arity as u32) | (u32::from(is_tramp_k) << 31);
            if captures.is_empty()
                && let Some(&off) = env.rodata.closure_data_offsets.get(func)
            {
                let dl = loc_of(*dst);
                let is_mt = env.opts.concurrency == ConcurrencyMode::MultiThread;
                let init_done = asm.new_label();
                asm.adrp_add(T0, RelocTarget::Data(off));
                asm.add_imm12(T1, T0, 16);
                if is_mt {
                    asm.ldar(T2, T1);
                } else {
                    asm.ldr_base(T2, T1, 0);
                }
                asm.cbnz_label(T2, init_done);
                asm.mov_imm64(T2, i32::MAX as u64);
                asm.strw_base(T2, T0, 0);
                asm.mov_imm64(T2, u64::from(TAG_CLOSURE));
                asm.strw_base(T2, T0, 4);
                asm.mov_imm64(T2, 0);
                asm.strw_base(T2, T0, 8);
                asm.mov_imm64(T2, u64::from(arity_and_flags));
                asm.strw_base(T2, T0, 12);
                if let Some(ref ssym) = step_sym {
                    asm.adrp_add(T2, RelocTarget::Func(ssym.clone()));
                } else {
                    asm.mov_imm64(T2, 0);
                }
                asm.str_base(T2, T0, 24);
                asm.adrp_add(T2, RelocTarget::Func(adapter_sym));
                if is_mt {
                    asm.stlr(T2, T1);
                } else {
                    asm.str_base(T2, T1, 0);
                }
                asm.bind(init_done);
                store_loc(asm, dl, T0, slot_off);
            } else {
                asm.mov_imm64(0, (32 + captures.len() * 8) as u64);
                asm.bl_sym("__mimoid_alloc_uninit");
                if let Some(bail) = bail_label {
                    asm.cbz_label(0, bail);
                }
                asm.mov_imm64(T0, 1);
                asm.strw_base(T0, 0, 0);
                asm.mov_imm64(T0, u64::from(TAG_CLOSURE));
                asm.strw_base(T0, 0, 4);
                asm.mov_imm64(T0, captures.len() as u64);
                asm.strw_base(T0, 0, 8);
                asm.mov_imm64(T0, u64::from(arity_and_flags));
                asm.strw_base(T0, 0, 12);
                asm.adrp_add(T0, RelocTarget::Func(adapter_sym));
                asm.str_base(T0, 0, 16);
                if let Some(ssym) = step_sym {
                    asm.adrp_add(T0, RelocTarget::Func(ssym));
                } else {
                    asm.mov_imm64(T0, 0);
                }
                asm.str_base(T0, 0, 24);
                for (i, c) in captures.iter().enumerate() {
                    let rc = load_loc(asm, loc_of(*c), T0, slot_off);
                    asm.str_base(rc, 0, 32 + i * 8);
                }
                store_loc(asm, loc_of(*dst), 0, slot_off);
            }
        }
        SsaInst::MakeBounceClosure {
            dst,
            func: target_fn,
            captures,
        } => {
            let meta = env
                .fn_lookup
                .get(target_fn)
                .ok_or_else(|| LowerError::new(format!("unknown bounce target '{target_fn}'")))?;
            let bounce_id = meta
                .bounce_adapter_idx
                .ok_or_else(|| LowerError::new(format!("unknown bounce target '{target_fn}'")))?;
            let mut non_ptr_mask: u32 = 0;
            for (i, c) in captures.iter().enumerate() {
                if i < 32
                    && func
                        .vreg_types
                        .get(*c)
                        .is_some_and(|t| !t.may_be_heap_ptr())
                {
                    non_ptr_mask |= 1 << i;
                }
            }
            asm.mov_imm64(0, (24 + captures.len() * 8) as u64);
            asm.bl_sym("__mimoid_alloc_uninit");
            if let Some(bail) = bail_label {
                asm.cbz_label(0, bail);
            }
            asm.mov_imm64(T0, 1);
            asm.strw_base(T0, 0, 0);
            asm.mov_imm64(T0, u64::from(TAG_TRAMP_MORE));
            asm.strw_base(T0, 0, 4);
            asm.mov_imm64(T0, captures.len() as u64);
            asm.strw_base(T0, 0, 8);
            asm.mov_imm64(T0, u64::from(non_ptr_mask));
            asm.strw_base(T0, 0, 12);
            asm.mov_imm64(T0, bounce_id as u64);
            asm.strw_base(T0, 0, 16);
            asm.mov_imm64(T0, (-1_i64) as u64);
            asm.strw_base(T0, 0, 20);
            for (i, c) in captures.iter().enumerate() {
                let rc = load_loc(asm, loc_of(*c), T0, slot_off);
                asm.str_base(rc, 0, 24 + i * 8);
            }
            store_loc(asm, loc_of(*dst), 0, slot_off);
        }
        SsaInst::AllocThunk {
            dst,
            func: thunk_fn,
            captures,
            result_traced,
        } => {
            let size = 32usize.max(24 + captures.len() * 8);
            let meta: u32 = (u32::from(*result_traced) << 31) | (captures.len() as u32);
            asm.mov_imm64(0, size as u64);
            asm.bl_sym("__mimoid_alloc_uninit");
            if let Some(bail) = bail_label {
                asm.cbz_label(0, bail);
            }
            asm.mov_imm64(T0, 1);
            asm.strw_base(T0, 0, 0);
            asm.mov_imm64(T0, u64::from(TAG_THUNK));
            asm.strw_base(T0, 0, 4);
            asm.mov_imm64(T0, u64::from(THUNK_STATE_UNFORCED));
            asm.strw_base(T0, 0, 8);
            asm.mov_imm64(T0, u64::from(meta));
            asm.strw_base(T0, 0, 12);
            asm.adrp_add(T0, RelocTarget::Func((env.user_sym)(thunk_fn)));
            asm.str_base(T0, 0, 16);
            if captures.is_empty() {
                asm.mov_imm64(T0, 0);
                asm.str_base(T0, 0, 24);
            } else {
                for (i, c) in captures.iter().enumerate() {
                    let rc = load_loc(asm, loc_of(*c), T0, slot_off);
                    asm.str_base(rc, 0, 24 + i * 8);
                }
            }
            store_loc(asm, loc_of(*dst), 0, slot_off);
        }
        SsaInst::Force { dst, src } => {
            let dl = loc_of(*dst);
            if !func
                .vreg_types
                .get(*src)
                .copied()
                .is_none_or(ValType::may_be_heap_ptr)
            {
                let rs = load_loc(asm, loc_of(*src), T0, slot_off);
                let rd = dst_loc_reg(dl, T0);
                if rd != rs {
                    asm.mov_reg(rd, rs);
                }
                store_loc(asm, dl, rd, slot_off);
            } else {
                let rs = load_loc(asm, loc_of(*src), 0, slot_off);
                if rs != 0 {
                    asm.mov_reg(0, rs);
                }
                asm.bl_sym("__mimoid_force");
                store_loc(asm, dl, 0, slot_off);
                emit_err_check(asm);
            }
        }
        SsaInst::ThunkYield { .. } => {}
        SsaInst::ExcThrow { val } => {
            let rv = load_loc(asm, loc_of(*val), T0, slot_off);
            asm.adrp_add(T1, RelocTarget::Data(0));
            asm.str_base(rv, T1, DATA_OFF_EXC_VAL);
            asm.mov_imm64(T2, 1);
            asm.str_base(T2, T1, DATA_OFF_EXC_ACTIVE);
        }
        SsaInst::ExcCheck { dst } => {
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            asm.adrp_add(T1, RelocTarget::Data(0));
            asm.ldr_base(rd, T1, DATA_OFF_EXC_ACTIVE);
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::ExcTake { dst } => {
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            asm.adrp_add(T1, RelocTarget::Data(0));
            asm.mov_imm64(T2, 0);
            asm.str_base(T2, T1, DATA_OFF_EXC_ACTIVE);
            asm.ldr_base(rd, T1, DATA_OFF_EXC_VAL);
            asm.str_base(T2, T1, DATA_OFF_EXC_VAL);
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::ClosureFlags { dst, closure } => {
            let rc = load_loc(asm, loc_of(*closure), T0, slot_off);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            if rc != rd {
                asm.mov_reg(rd, rc);
            }
            let non_null = asm.new_label();
            let has_step = asm.new_label();
            let ret_neg1 = asm.new_label();
            let done = asm.new_label();
            asm.cbnz_label(rd, non_null);
            asm.bind(ret_neg1);
            asm.mov_imm64(rd, (-1_i64) as u64);
            asm.b_label(done);
            asm.bind(non_null);
            asm.ldr_base(T1, rd, 24); // step_adapter_ptr
            asm.cbz_label(T1, ret_neg1);
            asm.ldrw_base(T1, rd, 12); // arity | (is_tramp_k << 31)
            asm.mov_imm64(T2, 0x8000_0000);
            asm.and_reg(T1, T1, T2);
            asm.cbnz_label(T1, has_step);
            asm.mov_imm64(rd, 0);
            asm.b_label(done);
            asm.bind(has_step);
            asm.mov_imm64(rd, 0x4000_0000);
            asm.bind(done);
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::ApplyClosure { dst, closure, args } => {
            if env.metering_active {
                asm.bl_sym("__mimoid_enter_depth");
                if let Some(bail) = bail_label {
                    asm.cbnz_label(0, bail);
                }
            }
            // The trampoline driver keeps what it passes.
            let borrows = func.name.starts_with("__tramp_apply_step_");
            emit_apply_closure_seq(asm, *dst, *closure, args, loc_of, slot_off, false, borrows);
            if env.metering_active {
                asm.bl_sym("__mimoid_leave_depth");
                emit_err_check(asm);
            }
        }
        SsaInst::ApplyClosureStep { dst, closure, args } => {
            if env.metering_active {
                asm.bl_sym("__mimoid_enter_depth");
                if let Some(bail) = bail_label {
                    asm.cbnz_label(0, bail);
                }
            }
            emit_apply_closure_seq(asm, *dst, *closure, args, loc_of, slot_off, true, true);
            if env.metering_active {
                asm.bl_sym("__mimoid_leave_depth");
                emit_err_check(asm);
            }
        }
        SsaInst::ApplyBounce { dst, bounce } => {
            if env.metering_active {
                asm.bl_sym("__mimoid_enter_depth");
                if let Some(bail) = bail_label {
                    asm.cbnz_label(0, bail);
                }
            }
            let rb = load_loc(asm, loc_of(*bounce), 0, slot_off);
            if rb != 0 {
                asm.mov_reg(0, rb);
            }
            asm.bl_sym("__mimoid_apply_bounce");
            store_loc(asm, loc_of(*dst), 0, slot_off);
            if env.metering_active {
                asm.bl_sym("__mimoid_leave_depth");
                emit_err_check(asm);
            }
        }
        SsaInst::Builtin { dst, name, args } => match (name.as_str(), args.as_slice()) {
            ("List.length", [xs]) => {
                let rxs = load_loc(asm, loc_of(*xs), 0, slot_off);
                if rxs != 0 {
                    asm.mov_reg(0, rxs);
                }
                asm.bl_sym("__mimoid_list_length");
                store_loc(asm, loc_of(*dst), 0, slot_off);
            }
            ("List.reverse", [xs]) => {
                let rxs = load_loc(asm, loc_of(*xs), 0, slot_off);
                if rxs != 0 {
                    asm.mov_reg(0, rxs);
                }
                asm.bl_sym("__mimoid_list_reverse");
                emit_err_check(asm);
                store_loc(asm, loc_of(*dst), 0, slot_off);
            }
            ("List.range", [a0, a1]) => {
                let r0 = load_loc(asm, loc_of(*a0), 0, slot_off);
                if r0 != 0 {
                    asm.mov_reg(0, r0);
                }
                let r1 = load_loc(asm, loc_of(*a1), 1, slot_off);
                if r1 != 1 {
                    asm.mov_reg(1, r1);
                }
                asm.bl_sym("__mimoid_list_range");
                emit_err_check(asm);
                store_loc(asm, loc_of(*dst), 0, slot_off);
            }
            ("List.isEmpty", [xs]) => {
                let rxs = load_loc(asm, loc_of(*xs), 0, slot_off);
                if rxs != 0 {
                    asm.mov_reg(0, rxs);
                }
                asm.bl_sym("__mimoid_list_length");
                let dl = loc_of(*dst);
                let rd = dst_loc_reg(dl, T0);
                asm.cmp_imm12(0, 0);
                asm.cset(rd, Cond::Eq);
                store_loc(asm, dl, rd, slot_off);
            }
            ("String.length", [s]) => {
                let rs = load_loc(asm, loc_of(*s), T0, slot_off);
                let dl = loc_of(*dst);
                let rd = dst_loc_reg(dl, T0);
                asm.ldrw_base(rd, rs, 8);
                store_loc(asm, dl, rd, slot_off);
            }
            _ => {
                return Err(LowerError::new(format!(
                    "backend has no lowering for builtin '{name}' with {} argument(s)",
                    args.len()
                )));
            }
        },
        SsaInst::HostCall {
            dst,
            eff,
            op,
            args,
            arg_types,
            ret_type,
            metered,
            ..
        } => {
            if env.metering_active {
                asm.bl_sym("__mimoid_enter_depth");
                if let Some(bail) = bail_label {
                    asm.cbnz_label(0, bail);
                }
            }
            match env.opts.host_dispatch {
                HostDispatchMode::DirectExtern => {
                    emit_call_args(asm, args, loc_of, slot_off, tmp_slot);
                    for (idx, vt) in arg_types.iter().enumerate() {
                        if *vt == ValType::HostOpaque {
                            if idx < 8 {
                                asm.ldr_base(idx as u8, idx as u8, 16);
                            } else {
                                asm.ldr_sp_off(T0, (idx - 8) * 8);
                                asm.ldr_base(T0, T0, 16);
                                asm.str_sp_off(T0, (idx - 8) * 8);
                            }
                        }
                    }
                    let ext_sym = if env.os == NativeOsKind::Darwin {
                        format!("___mimoid_host_{op}")
                    } else {
                        format!("__mimoid_host_{op}")
                    };
                    asm.bl_sym(&ext_sym);
                }
                HostDispatchMode::ContextTable => {
                    let cost_idx = args.len();
                    let err_idx = args.len() + 1;
                    for (idx, a) in args.iter().enumerate() {
                        let ra = load_loc(asm, loc_of(*a), T0, slot_off);
                        if arg_types.get(idx).copied() == Some(ValType::HostOpaque) {
                            asm.ldr_base(T1, ra, 16);
                            asm.str_sp_off(T1, tmp_slot(idx));
                        } else {
                            asm.str_sp_off(ra, tmp_slot(idx));
                        }
                    }
                    asm.mov_imm64(T0, 0);
                    asm.str_sp_off(T0, tmp_slot(cost_idx));
                    asm.str_sp_off(T0, tmp_slot(err_idx));

                    let op_id = env
                        .host_indices
                        .get(&(eff.clone(), op.clone()))
                        .copied()
                        .unwrap_or(0);
                    asm.adrp_add(T0, RelocTarget::Data(0));
                    asm.ldr_base(T4, T0, DATA_OFF_HOST_FN);
                    let have_fn = asm.new_label();
                    asm.cbnz_label(T4, have_fn);
                    asm.mov_imm64(T1, NATIVE_ERR_HOST_EFFECT);
                    asm.str_base(T1, T0, DATA_OFF_ERR);
                    if let Some(bail) = bail_label {
                        asm.b_label(bail);
                    } else {
                        asm.brk();
                    }
                    asm.bind(have_fn);
                    asm.ldr_base(0, T0, DATA_OFF_HOST_CTX);
                    asm.mov_imm64(1, op_id as u64);
                    if args.is_empty() {
                        asm.mov_imm64(2, 0);
                    } else {
                        asm.add_imm12(2, REG_SP, tmp_slot(0) as u32);
                    }
                    asm.mov_imm64(3, args.len() as u64);
                    asm.add_imm12(4, REG_SP, tmp_slot(cost_idx) as u32);
                    asm.add_imm12(5, REG_SP, tmp_slot(err_idx) as u32);
                    asm.blr_reg(T4);

                    // Check out_err != 0
                    asm.str_sp_off(0, tmp_slot(0));
                    asm.ldr_sp_off(T1, tmp_slot(err_idx));
                    let host_err_ok = asm.new_label();
                    asm.cbz_label(T1, host_err_ok);
                    asm.adrp_add(T0, RelocTarget::Data(0));
                    asm.mov_imm64(T1, NATIVE_ERR_HOST_EFFECT);
                    asm.str_base(T1, T0, DATA_OFF_ERR);
                    if let Some(bail) = bail_label {
                        asm.b_label(bail);
                    } else {
                        asm.brk();
                    }
                    asm.bind(host_err_ok);

                    if env.metering_active && *metered {
                        asm.ldr_sp_off(T1, tmp_slot(cost_idx));
                        asm.cmp_imm12(T1, 0);
                        let cost_nonneg = asm.new_label();
                        asm.b_cond_label(Cond::Ge, cost_nonneg);
                        asm.adrp_add(T0, RelocTarget::Data(0));
                        asm.mov_imm64(T1, NATIVE_ERR_HOST_EFFECT);
                        asm.str_base(T1, T0, DATA_OFF_ERR);
                        if let Some(bail) = bail_label {
                            asm.b_label(bail);
                        } else {
                            asm.brk();
                        }
                        asm.bind(cost_nonneg);
                        asm.mov_reg(0, T1);
                        asm.bl_sym("__mimoid_consume_fuel");
                        if let Some(bail) = bail_label {
                            asm.cbnz_label(0, bail);
                        }
                    }
                    asm.ldr_sp_off(0, tmp_slot(0));
                }
            }
            if *ret_type == ValType::HostOpaque {
                asm.str_sp_off(0, tmp_slot(0));
                asm.mov_imm64(0, 24);
                asm.bl_sym("__mimoid_alloc");
                if let Some(bail) = bail_label {
                    asm.cbz_label(0, bail);
                }
                asm.mov_imm64(T0, 1);
                asm.strw_base(T0, 0, 0);
                asm.mov_imm64(T0, u64::from(TAG_HOST_OPAQUE));
                asm.strw_base(T0, 0, 4);
                asm.mov_imm64(T0, 0);
                asm.strw_base(T0, 0, 8);
                asm.strw_base(T0, 0, 12);
                asm.ldr_sp_off(T0, tmp_slot(0));
                asm.str_base(T0, 0, 16);
            }
            store_loc(asm, loc_of(*dst), 0, slot_off);
            if env.metering_active {
                asm.bl_sym("__mimoid_leave_depth");
                emit_err_check(asm);
            }
        }
        SsaInst::Copy { dst, src } => {
            let dl = loc_of(*dst);
            let sl = loc_of(*src);
            if dl != sl {
                match (dl, sl) {
                    (RegLoc::Reg(rd), RegLoc::Stack(so)) => asm.ldr_sp_off(rd, slot_off(so)),
                    (RegLoc::Reg(rd), RegLoc::Reg(rs)) => asm.mov_reg(rd, rs),
                    (RegLoc::Stack(doff), _) => {
                        let rs = load_loc(asm, sl, T0, slot_off);
                        asm.str_sp_off(rs, slot_off(doff));
                    }
                }
            }
        }
        SsaInst::ConstTaggedInt { dst, raw_bits } => {
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            asm.mov_imm64(rd, *raw_bits as u64);
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::TagImm63 { dst, src } => {
            let rs = load_loc(asm, loc_of(*src), T0, slot_off);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            asm.lsl_imm(T1, rs, 1);
            asm.mov_imm64(T2, 1);
            asm.orr_reg(rd, T1, T2);
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::UntagImm63 { dst, src } => {
            let rs = load_loc(asm, loc_of(*src), T0, slot_off);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            asm.asr_imm(rd, rs, 1);
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::BoxInt { dst, src } => {
            let rs = load_loc(asm, loc_of(*src), T0, slot_off);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            asm.lsl_imm(T1, rs, 1);
            asm.asr_imm(T2, T1, 1);
            asm.cmp_reg(T2, rs);
            let slow = asm.new_label();
            let done = asm.new_label();
            asm.b_cond_label(Cond::Ne, slow);
            asm.mov_imm64(T2, 1);
            asm.orr_reg(rd, T1, T2);
            asm.b_label(done);
            asm.bind(slow);
            asm.sub_sp_imm(16);
            asm.str_sp_off(rs, 0);
            asm.mov_imm64(0, 24);
            asm.bl_sym("__mimoid_alloc");
            asm.ldr_sp_off(T1, 0);
            asm.add_sp_imm(16);
            if let Some(bail) = bail_label {
                asm.cbz_label(0, bail);
            }
            asm.mov_imm64(T2, 1);
            asm.strw_base(T2, 0, 0);
            asm.mov_imm64(T2, u64::from(TAG_BOXED_I64));
            asm.strw_base(T2, 0, 4);
            asm.mov_imm64(T2, 1);
            asm.strw_base(T2, 0, 8);
            asm.mov_imm64(T2, 0);
            asm.strw_base(T2, 0, 12);
            asm.str_base(T1, 0, 16);
            if rd != 0 {
                asm.mov_reg(rd, 0);
            }
            asm.bind(done);
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::BoxF64 { dst, src } => {
            let rs = load_loc(asm, loc_of(*src), T0, slot_off);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            asm.sub_sp_imm(16);
            asm.str_sp_off(rs, 0);
            asm.mov_imm64(0, 24);
            asm.bl_sym("__mimoid_alloc");
            asm.ldr_sp_off(T1, 0);
            asm.add_sp_imm(16);
            if let Some(bail) = bail_label {
                asm.cbz_label(0, bail);
            }
            asm.mov_imm64(T2, 1);
            asm.strw_base(T2, 0, 0);
            asm.mov_imm64(T2, u64::from(TAG_BOXED_F64));
            asm.strw_base(T2, 0, 4);
            asm.mov_imm64(T2, 1);
            asm.strw_base(T2, 0, 8);
            asm.mov_imm64(T2, 0);
            asm.strw_base(T2, 0, 12);
            asm.str_base(T1, 0, 16);
            if rd != 0 {
                asm.mov_reg(rd, 0);
            }
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::UnboxInt { dst, src } => {
            let rs = load_loc(asm, loc_of(*src), T0, slot_off);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            asm.mov_imm64(T1, 1);
            asm.and_reg(T2, rs, T1);
            let boxed = asm.new_label();
            let done = asm.new_label();
            asm.cbz_label(T2, boxed);
            asm.asr_imm(rd, rs, 1);
            asm.b_label(done);
            asm.bind(boxed);
            let not_null = asm.new_label();
            asm.cbnz_label(rs, not_null);
            asm.mov_imm64(rd, 0);
            asm.b_label(done);
            asm.bind(not_null);
            asm.ldr_base(rd, rs, 16);
            asm.bind(done);
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::UnboxF64 { dst, src } => {
            let rs = load_loc(asm, loc_of(*src), T0, slot_off);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            let not_null = asm.new_label();
            let done = asm.new_label();
            asm.cbnz_label(rs, not_null);
            asm.mov_imm64(rd, 0);
            asm.b_label(done);
            asm.bind(not_null);
            asm.ldr_base(rd, rs, 16);
            asm.bind(done);
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::DecodeBits { dst, src } => {
            let rs = load_loc(asm, loc_of(*src), T0, slot_off);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            let check_ptr = asm.new_label();
            let keep_raw = asm.new_label();
            let unbox_val = asm.new_label();
            let done = asm.new_label();
            asm.mov_imm64(T1, 1);
            asm.and_reg(T2, rs, T1);
            asm.cbz_label(T2, check_ptr);
            asm.asr_imm(rd, rs, 1);
            asm.b_label(done);
            asm.bind(check_ptr);
            asm.cmp_imm12(rs, 0xFFF);
            asm.b_cond_label(Cond::Le, keep_raw);
            asm.mov_imm64(T1, 7);
            asm.and_reg(T2, rs, T1);
            asm.cbnz_label(T2, keep_raw);
            asm.ldrw_base(T1, rs, 4);
            asm.mov_imm64(T2, u64::from(TAG_BOXED_I64));
            asm.cmp_reg(T1, T2);
            asm.b_cond_label(Cond::Eq, unbox_val);
            asm.mov_imm64(T2, u64::from(TAG_BOXED_F64));
            asm.cmp_reg(T1, T2);
            asm.b_cond_label(Cond::Ne, keep_raw);
            asm.bind(unbox_val);
            asm.ldr_base(rd, rs, 16);
            asm.b_label(done);
            asm.bind(keep_raw);
            if rd != rs {
                asm.mov_reg(rd, rs);
            }
            asm.bind(done);
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::SimdSplat {
            dst, elem, scalar, ..
        } => {
            let vd = simd_vreg_of(*dst);
            let rs = load_loc(asm, loc_of(*scalar), T0, slot_off);
            match elem {
                SimdElem::I8 => asm.dup_16b(vd, rs),
                SimdElem::I32 => asm.dup_4s(vd, rs),
                SimdElem::I64 => asm.dup_2d(vd, rs),
                SimdElem::F64 => {
                    asm.fmov_d_x(6, rs);
                    asm.dup_2d_f(vd, 6);
                }
            }
        }
        SsaInst::SimdIota { dst, elem, .. } => {
            let vd = simd_vreg_of(*dst);
            match elem {
                SimdElem::I64 => {
                    asm.mov_imm64(T0, 0);
                    asm.ins_d_x(vd, 0, T0);
                    asm.mov_imm64(T0, 1);
                    asm.ins_d_x(vd, 1, T0);
                }
                _ => {
                    return Err(LowerError::new(format!(
                        "unsupported aarch64 SimdIota {elem:?}"
                    )));
                }
            }
        }
        SsaInst::SimdLoad {
            dst,
            elem,
            base_ptr,
            index,
            header_bytes,
            ..
        } => {
            let vd = simd_vreg_of(*dst);
            let rb = load_loc(asm, loc_of(*base_ptr), T0, slot_off);
            let ri = load_loc(asm, loc_of(*index), T1, slot_off);
            match elem {
                SimdElem::I64 | SimdElem::F64 => {
                    asm.lsl_imm(T2, ri, 3);
                    asm.add_reg(T0, rb, T2);
                }
                SimdElem::I32 => {
                    asm.lsl_imm(T2, ri, 2);
                    asm.add_reg(T0, rb, T2);
                }
                SimdElem::I8 => {
                    asm.add_reg(T0, rb, ri);
                }
            }
            if *header_bytes != 0 {
                asm.add_imm12(T0, T0, *header_bytes);
            }
            asm.ldr_q(vd, T0);
            if *elem == SimdElem::I64 && *header_bytes == 16 {
                asm.sshr_2d(vd, vd, 1);
            }
        }
        SsaInst::SimdStore {
            elem,
            base_ptr,
            index,
            header_bytes,
            val,
            ..
        } => {
            let vs = simd_vreg_of(*val);
            let rb = load_loc(asm, loc_of(*base_ptr), T0, slot_off);
            let ri = load_loc(asm, loc_of(*index), T1, slot_off);
            match elem {
                SimdElem::I64 | SimdElem::F64 => {
                    asm.lsl_imm(T2, ri, 3);
                    asm.add_reg(T0, rb, T2);
                }
                SimdElem::I32 => {
                    asm.lsl_imm(T2, ri, 2);
                    asm.add_reg(T0, rb, T2);
                }
                SimdElem::I8 => {
                    asm.add_reg(T0, rb, ri);
                }
            }
            if *header_bytes != 0 {
                asm.add_imm12(T0, T0, *header_bytes);
            }
            if *elem == SimdElem::I64 && *header_bytes == 16 {
                asm.shl_2d(6, vs, 1);
                asm.mov_imm64(T1, 1);
                asm.dup_2d(7, T1);
                asm.orr_16b(6, 6, 7);
                asm.str_q(6, T0);
            } else {
                asm.str_q(vs, T0);
            }
        }
        SsaInst::SimdBinOp {
            dst,
            elem,
            op,
            lhs,
            rhs,
            ..
        } => {
            let vd = simd_vreg_of(*dst);
            let vn = simd_vreg_of(*lhs);
            let vm = simd_vreg_of(*rhs);
            match (elem, op) {
                (_, SimdBinOpKind::BitAnd) => asm.and_16b(vd, vn, vm),
                (_, SimdBinOpKind::BitOr) => asm.orr_16b(vd, vn, vm),
                (_, SimdBinOpKind::BitXor) => asm.eor_16b(vd, vn, vm),
                (SimdElem::I8, SimdBinOpKind::Add) => asm.add_16b(vd, vn, vm),
                (SimdElem::I8, SimdBinOpKind::Sub) => asm.sub_16b(vd, vn, vm),
                (SimdElem::I32, SimdBinOpKind::Add) => asm.add_4s(vd, vn, vm),
                (SimdElem::I32, SimdBinOpKind::Sub) => asm.sub_4s(vd, vn, vm),
                (SimdElem::I32, SimdBinOpKind::Mul) => asm.mul_4s(vd, vn, vm),
                (SimdElem::I64, SimdBinOpKind::Add) => asm.add_2d(vd, vn, vm),
                (SimdElem::I64, SimdBinOpKind::Sub) => asm.sub_2d(vd, vn, vm),
                (SimdElem::I64, SimdBinOpKind::Mul) => {
                    asm.umov_x_d(T0, vn, 0);
                    asm.umov_x_d(T1, vm, 0);
                    asm.mul_reg(T0, T0, T1);
                    asm.umov_x_d(T1, vn, 1);
                    asm.umov_x_d(T2, vm, 1);
                    asm.mul_reg(T1, T1, T2);
                    asm.ins_d_x(vd, 0, T0);
                    asm.ins_d_x(vd, 1, T1);
                }
                (SimdElem::F64, SimdBinOpKind::FAdd) => asm.fadd_2d(vd, vn, vm),
                (SimdElem::F64, SimdBinOpKind::FSub) => asm.fsub_2d(vd, vn, vm),
                (SimdElem::F64, SimdBinOpKind::FMul) => asm.fmul_2d(vd, vn, vm),
                _ => {
                    return Err(LowerError::new(format!(
                        "unsupported aarch64 SimdBinOp {elem:?} {op:?}"
                    )));
                }
            }
        }
        SsaInst::SimdReduce {
            dst, elem, op, vec, ..
        } => {
            let vn = simd_vreg_of(*vec);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            match elem {
                SimdElem::I64 => {
                    asm.umov_x_d(T1, vn, 0);
                    asm.umov_x_d(T2, vn, 1);
                    match op {
                        SimdReduceKind::Add => asm.add_reg(rd, T1, T2),
                        SimdReduceKind::BitAnd => asm.and_reg(rd, T1, T2),
                        SimdReduceKind::BitOr => asm.orr_reg(rd, T1, T2),
                        SimdReduceKind::BitXor => asm.eor_reg(rd, T1, T2),
                    }
                }
                SimdElem::I32 => {
                    asm.umov_w_s(rd, vn, 0);
                    for lane in 1..4u8 {
                        asm.umov_w_s(T1, vn, lane);
                        match op {
                            SimdReduceKind::Add => asm.add_reg(rd, rd, T1),
                            SimdReduceKind::BitAnd => asm.and_reg(rd, rd, T1),
                            SimdReduceKind::BitOr => asm.orr_reg(rd, rd, T1),
                            SimdReduceKind::BitXor => asm.eor_reg(rd, rd, T1),
                        }
                    }
                }
                SimdElem::I8 => {
                    asm.umov_w_b(rd, vn, 0);
                    for lane in 1..16u8 {
                        asm.umov_w_b(T1, vn, lane);
                        match op {
                            SimdReduceKind::Add => asm.add_reg(rd, rd, T1),
                            SimdReduceKind::BitAnd => asm.and_reg(rd, rd, T1),
                            SimdReduceKind::BitOr => asm.orr_reg(rd, rd, T1),
                            SimdReduceKind::BitXor => asm.eor_reg(rd, rd, T1),
                        }
                    }
                    if *op == SimdReduceKind::Add {
                        asm.mov_imm64(T1, 0xFF);
                        asm.and_reg(rd, rd, T1);
                    }
                }
                SimdElem::F64 => {
                    return Err(LowerError::new("unsupported aarch64 SimdReduce for F64"));
                }
            }
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::SimdExtractLane {
            dst,
            elem,
            vec,
            lane,
        } => {
            let vn = simd_vreg_of(*vec);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            match elem {
                SimdElem::I8 => asm.umov_w_b(rd, vn, *lane),
                SimdElem::I32 => asm.umov_w_s(rd, vn, *lane),
                SimdElem::I64 | SimdElem::F64 => asm.umov_x_d(rd, vn, *lane),
            }
            store_loc(asm, dl, rd, slot_off);
        }
    }
    Ok(())
}

fn emit_init_con_fields<L: Fn(VReg) -> RegLoc>(
    asm: &mut ArmAsm,
    func: &SsaFunc,
    tag: u32,
    fields: &[VReg],
    loc_of: &L,
    slot_off: &impl Fn(usize) -> usize,
) {
    asm.mov_imm64(T0, 1);
    asm.strw_base(T0, 0, 0);
    asm.mov_imm64(T0, u64::from(tag));
    asm.strw_base(T0, 0, 4);
    asm.mov_imm64(T0, fields.len() as u64);
    asm.strw_base(T0, 0, 8);
    let mut ptr_mask: u32 = 0;
    if tag != TAG_TRAMP_MORE && tag != TAG_TRAMP_DONE {
        for (idx, f) in fields.iter().enumerate() {
            if idx < 32
                && func
                    .vreg_types
                    .get(*f)
                    .is_some_and(|t| t.trace_in_ptr_mask())
            {
                ptr_mask |= 1u32 << idx;
            }
        }
    }
    asm.mov_imm64(T0, u64::from(ptr_mask));
    asm.strw_base(T0, 0, 12);
    for (idx, f) in fields.iter().enumerate() {
        let rf = load_loc(asm, loc_of(*f), T0, slot_off);
        asm.str_base(rf, 0, 16 + idx * 8);
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_ssa_term<F, L>(
    asm: &mut ArmAsm,
    func: &SsaFunc,
    bb_idx: usize,
    bb_insts_len: usize,
    term: &SsaTerm,
    fused_cmp: Option<(PrimOp, VReg, VReg)>,
    const_ints: &[Option<i64>],
    block_labels: &[usize],
    loc_of: &L,
    slot_off: &impl Fn(usize) -> usize,
    tmp_slot: &impl Fn(usize) -> usize,
    plan: &RegAllocPlan,
    save_base: usize,
    env: &ArmEmitEnv<'_, F>,
    bail_label: Option<usize>,
) -> Result<(), LowerError>
where
    F: Fn(&str) -> String,
    L: Fn(VReg) -> RegLoc,
{
    let needs_edge_fuel = |target: usize| -> bool {
        env.metering_active && (target <= bb_idx || env.opts.limits.metering == MeteringMode::Exact)
    };
    let emit_edge_fuel = |asm: &mut ArmAsm, target: usize| {
        if needs_edge_fuel(target) {
            let base_cost = if env.opts.limits.metering == MeteringMode::Exact {
                (bb_insts_len as u64).max(1)
            } else {
                1
            };
            let lane_mult = if target <= bb_idx {
                simd_block_lane_cost(&func.blocks[bb_idx])
            } else {
                1
            };
            let cost = base_cost * lane_mult;
            asm.mov_imm64(0, cost);
            asm.bl_sym("__mimoid_consume_fuel");
            if let Some(bail) = bail_label {
                asm.cbnz_label(0, bail);
            }
        }
    };
    let branch_has_moves = |target: BlockId, args: &[VReg]| -> bool {
        let params = &func.blocks[target].params;
        let pairs: Vec<(RegLoc, RegLoc)> = args
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                !matches!(
                    func.vreg_types.get(params[*i]),
                    Some(ValType::Simd128 | ValType::Simd256)
                )
            })
            .map(|(i, a)| (loc_of(params[i]), loc_of(*a)))
            .collect();
        let has_simd_move = args.iter().enumerate().any(|(i, a)| {
            matches!(
                func.vreg_types.get(params[i]),
                Some(ValType::Simd128 | ValType::Simd256)
            ) && simd_vreg_of(params[i]) != simd_vreg_of(*a)
        });
        has_simd_move || !plan_parallel_copies(&pairs, T0).is_empty()
    };
    let emit_cond_jump = |asm: &mut ArmAsm, cond_vreg: VReg, jump_on_true: bool, lbl: usize| {
        if let Some((op, lhs, rhs)) = fused_cmp {
            let cond = int_cmp_cond(op).expect("verified int cmp op");
            let eq_zero_vreg = if matches!(op, PrimOp::Eq | PrimOp::Ne) {
                if const_ints.get(rhs).copied().flatten() == Some(0) {
                    Some(lhs)
                } else if const_ints.get(lhs).copied().flatten() == Some(0) {
                    Some(rhs)
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(v) = eq_zero_vreg {
                let rv = load_loc(asm, loc_of(v), T0, slot_off);
                let branch_if_zero = if op == PrimOp::Eq {
                    jump_on_true
                } else {
                    !jump_on_true
                };
                if branch_if_zero {
                    asm.cbz_label(rv, lbl);
                } else {
                    asm.cbnz_label(rv, lbl);
                }
            } else {
                let eff_cond = emit_int_cmp(asm, cond, lhs, rhs, const_ints, loc_of, slot_off);
                let branch_cond = if jump_on_true {
                    eff_cond
                } else {
                    invert_cond(eff_cond)
                };
                asm.b_cond_label(branch_cond, lbl);
            }
        } else {
            let rc = load_loc(asm, loc_of(cond_vreg), T0, slot_off);
            if jump_on_true {
                asm.cbnz_label(rc, lbl);
            } else {
                asm.cbz_label(rc, lbl);
            }
        }
    };
    let user_sym = env.user_sym;
    match term {
        SsaTerm::Return { val } => {
            let rv = load_loc(asm, loc_of(*val), 0, slot_off);
            if rv != 0 {
                asm.mov_reg(0, rv);
            }
            emit_restore_callee(asm, plan, save_base);
            asm.ldp_fp_lr_post();
            asm.ret();
        }
        SsaTerm::TailCall { func: callee, args } => {
            if !env.fn_lookup.contains(callee) {
                return Err(LowerError::new(format!("unknown function '{callee}'")));
            }
            emit_call_args(asm, args, loc_of, slot_off, tmp_slot);
            if args.len() <= 8 {
                emit_restore_callee(asm, plan, save_base);
                asm.ldp_fp_lr_post();
                asm.b_sym(&user_sym(callee));
            } else {
                asm.bl_sym(&user_sym(callee));
                emit_restore_callee(asm, plan, save_base);
                asm.ldp_fp_lr_post();
                asm.ret();
            }
        }
        SsaTerm::TailApplyClosure { closure, args } => {
            let rc = load_loc(asm, loc_of(*closure), 0, slot_off);
            if rc != 0 {
                asm.mov_reg(0, rc);
            }
            if let Some((&last_arg, prefix_args)) = args.split_last() {
                for (idx, a) in prefix_args.iter().enumerate() {
                    let sp_adjust = if idx > 0 {
                        asm.sub_sp_imm(16);
                        asm.str_sp_off(0, 0);
                        16
                    } else {
                        0
                    };
                    let ra = load_loc(asm, loc_of(*a), 1, &|slot| slot_off(slot) + sp_adjust);
                    if ra != 1 {
                        asm.mov_reg(1, ra);
                    }
                    asm.bl_sym("__mimoid_apply1");
                    if idx > 0 && closures_consume() {
                        asm.add_sp_imm(16);
                    } else if idx > 0 {
                        asm.str_sp_off(0, 8);
                        asm.ldr_sp_off(0, 0);
                        asm.bl_sym("__mimoid_drop");
                        asm.ldr_sp_off(0, 8);
                        asm.add_sp_imm(16);
                    }
                }
                let ra_last = load_loc(asm, loc_of(last_arg), 1, slot_off);
                if ra_last != 1 {
                    asm.mov_reg(1, ra_last);
                }
                emit_restore_callee(asm, plan, save_base);
                asm.ldp_fp_lr_post();
                asm.b_sym("__mimoid_apply1");
            } else {
                emit_restore_callee(asm, plan, save_base);
                asm.ldp_fp_lr_post();
                asm.ret();
            }
        }
        SsaTerm::Br { target, args } => {
            emit_edge_fuel(asm, *target);
            emit_branch_assign(asm, func, *target, args, loc_of, slot_off, tmp_slot);
            if *target != bb_idx + 1 {
                asm.b_label(block_labels[*target]);
            }
        }
        SsaTerm::CondBr {
            cond,
            then_target,
            then_args,
            else_target,
            else_args,
        } => {
            let then_tramp =
                needs_edge_fuel(*then_target) || branch_has_moves(*then_target, then_args);
            let else_tramp =
                needs_edge_fuel(*else_target) || branch_has_moves(*else_target, else_args);
            match (then_tramp, else_tramp) {
                (false, false) => {
                    if *then_target == bb_idx + 1 && *else_target == bb_idx + 1 {
                        // Both branches fall through cleanly to the next block.
                    } else if *else_target == bb_idx + 1 {
                        emit_cond_jump(asm, *cond, true, block_labels[*then_target]);
                    } else if *then_target == bb_idx + 1 {
                        emit_cond_jump(asm, *cond, false, block_labels[*else_target]);
                    } else {
                        emit_cond_jump(asm, *cond, true, block_labels[*then_target]);
                        asm.b_label(block_labels[*else_target]);
                    }
                }
                (false, true) => {
                    emit_cond_jump(asm, *cond, true, block_labels[*then_target]);
                    emit_edge_fuel(asm, *else_target);
                    emit_branch_assign(
                        asm,
                        func,
                        *else_target,
                        else_args,
                        loc_of,
                        slot_off,
                        tmp_slot,
                    );
                    if *else_target != bb_idx + 1 {
                        asm.b_label(block_labels[*else_target]);
                    }
                }
                (true, false) => {
                    emit_cond_jump(asm, *cond, false, block_labels[*else_target]);
                    emit_edge_fuel(asm, *then_target);
                    emit_branch_assign(
                        asm,
                        func,
                        *then_target,
                        then_args,
                        loc_of,
                        slot_off,
                        tmp_slot,
                    );
                    if *then_target != bb_idx + 1 {
                        asm.b_label(block_labels[*then_target]);
                    }
                }
                (true, true) => {
                    let else_lbl = asm.new_label();
                    emit_cond_jump(asm, *cond, false, else_lbl);
                    emit_edge_fuel(asm, *then_target);
                    emit_branch_assign(
                        asm,
                        func,
                        *then_target,
                        then_args,
                        loc_of,
                        slot_off,
                        tmp_slot,
                    );
                    asm.b_label(block_labels[*then_target]);
                    asm.bind(else_lbl);
                    emit_edge_fuel(asm, *else_target);
                    emit_branch_assign(
                        asm,
                        func,
                        *else_target,
                        else_args,
                        loc_of,
                        slot_off,
                        tmp_slot,
                    );
                    if *else_target != bb_idx + 1 {
                        asm.b_label(block_labels[*else_target]);
                    }
                }
            }
        }
        SsaTerm::Trap => {
            if let Some(bail) = bail_label {
                asm.b_label(bail);
            } else {
                asm.brk();
            }
        }
        SsaTerm::RuntimeFail { code } => {
            let err = native_runtime_fail_code(*code);
            if env.emit_exe {
                asm.mov_imm64(0, err);
                asm.bl_sym("__mimoid_runtime_fail");
                asm.brk();
            } else {
                asm.adrp_add(T0, RelocTarget::Data(0));
                asm.mov_imm64(T1, err);
                asm.str_base(T1, T0, DATA_OFF_ERR);
                if let Some(bail) = bail_label {
                    asm.b_label(bail);
                } else {
                    asm.brk();
                }
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_apply_closure_seq<L: Fn(VReg) -> RegLoc>(
    asm: &mut ArmAsm,
    dst: VReg,
    closure: VReg,
    args: &[VReg],
    loc_of: &L,
    slot_off: &impl Fn(usize) -> usize,
    last_is_step: bool,
    borrows: bool,
) {
    let consume = closures_consume();
    let rc = load_loc(asm, loc_of(closure), 0, slot_off);
    if rc != 0 {
        asm.mov_reg(0, rc);
    }
    let last = args.len().saturating_sub(1);
    for (idx, a) in args.iter().enumerate() {
        let sp_adjust = if idx > 0 {
            asm.sub_sp_imm(16);
            asm.str_sp_off(0, 0);
            16
        } else {
            0
        };
        let ra = load_loc(asm, loc_of(*a), 1, &|slot| slot_off(slot) + sp_adjust);
        if ra != 1 {
            asm.mov_reg(1, ra);
        }
        let helper = if last_is_step && idx == last {
            "__mimoid_apply1_step"
        } else {
            "__mimoid_apply1"
        };
        let step = last_is_step && idx == last;
        if consume && borrows && !step {
            // Give `__mimoid_apply1` its own references. A partial application is ours already.
            asm.sub_sp_imm(16);
            asm.str_sp_off(0, 0);
            asm.str_sp_off(1, 8);
            if idx == 0 {
                asm.bl_sym("__mimoid_dup");
            }
            asm.ldr_sp_off(0, 8);
            asm.bl_sym("__mimoid_dup");
            asm.ldr_sp_off(0, 0);
            asm.ldr_sp_off(1, 8);
            asm.add_sp_imm(16);
        }
        asm.bl_sym(helper);
        if idx > 0 && consume && !step {
            asm.add_sp_imm(16);
        } else if idx > 0 {
            asm.str_sp_off(0, 8);
            asm.ldr_sp_off(0, 0);
            asm.bl_sym("__mimoid_drop");
            asm.ldr_sp_off(0, 8);
            asm.add_sp_imm(16);
        }
    }
    store_loc(asm, loc_of(dst), 0, slot_off);
}

fn simd_vreg_of(v: VReg) -> u8 {
    // Map SIMD virtual registers into NEON scratch bank v0..v5 (v6, v7 reserved as scratch).
    (v % 6) as u8
}

#[inline]
fn simd_block_lane_cost(bb: &SsaBlock) -> u64 {
    mimoid_ir::mssa::simd_block_lane_cost(bb) as u64
}

fn emit_branch_assign<L: Fn(VReg) -> RegLoc>(
    asm: &mut ArmAsm,
    func: &SsaFunc,
    target: BlockId,
    args: &[VReg],
    loc_of: &L,
    slot_off: &impl Fn(usize) -> usize,
    tmp_slot: &impl Fn(usize) -> usize,
) {
    let params = &func.blocks[target].params;
    let mut pairs: Vec<(RegLoc, RegLoc)> = Vec::new();
    for (i, a) in args.iter().enumerate() {
        if matches!(
            func.vreg_types.get(params[i]),
            Some(ValType::Simd128 | ValType::Simd256)
        ) {
            let vd = simd_vreg_of(params[i]);
            let vs = simd_vreg_of(*a);
            if vd != vs {
                asm.orr_16b(vd, vs, vs);
            }
        } else {
            pairs.push((loc_of(params[i]), loc_of(*a)));
        }
    }
    emit_parallel_copies(asm, &pairs, slot_off, tmp_slot);
}

use mimoid_ir::mssa::max_block_arg_count;

fn max_call_extra_args(func: &SsaFunc) -> usize {
    let mut best = 0usize;
    for bb in &func.blocks {
        for inst in &bb.insts {
            if let SsaInst::Call { args, .. } | SsaInst::HostCall { args, .. } = inst {
                best = best.max(args.len().saturating_sub(8));
            }
        }
        if let SsaTerm::TailCall { args, .. } = &bb.term {
            best = best.max(args.len().saturating_sub(8));
        }
    }
    best
}

fn max_host_call_slots(func: &SsaFunc) -> usize {
    let mut best = 0usize;
    for bb in &func.blocks {
        for inst in &bb.insts {
            if let SsaInst::HostCall { args, .. } = inst {
                best = best.max(args.len() + 2);
            }
        }
    }
    best
}

// ---- Run stack switching (ADR 0182) ----

/// `munmap(x0, x1)`.
fn emit_run_stack_munmap(asm: &mut ArmAsm, os: NativeOsKind) {
    if os == NativeOsKind::Darwin {
        asm.bl_sym("_munmap");
    } else {
        asm.mov_imm64(8, 215); // __NR_munmap
        asm.svc(0);
    }
}

/// `mmap(x0, x1, x2, flags, -1, 0)`; branches to `fail` when it fails.
fn emit_run_stack_mmap(asm: &mut ArmAsm, os: NativeOsKind, fixed: bool, fail: usize) {
    asm.mov_imm64(4, u64::MAX);
    asm.mov_imm64(5, 0);
    if os == NativeOsKind::Darwin {
        // MAP_PRIVATE | MAP_ANON (| MAP_FIXED)
        asm.mov_imm64(3, if fixed { 0x1012 } else { 0x1002 });
        asm.bl_sym("_mmap");
        asm.mov_imm64(T1, u64::MAX);
        asm.cmp_reg(0, T1);
        asm.b_cond_label(Cond::Eq, fail);
    } else {
        // MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, or MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE
        asm.mov_imm64(3, if fixed { 0x32 } else { 0x4022 });
        asm.mov_imm64(8, 222); // __NR_mmap
        asm.svc(0);
        asm.mov_imm64(T1, (-4095i64) as u64);
        asm.cmp_reg(0, T1);
        asm.b_cond_label(Cond::Cs, fail);
    }
}

/// Emits the run stack runtime: reservation, per-thread state, enter and leave, and, in
/// libraries, `__mimoid_release_run_stack` (ADR 0182).
fn emit_run_stack_runtime(
    asm: &mut ArmAsm,
    symbols: &mut Vec<NativeSymbol>,
    os: NativeOsKind,
    plan: &RunStackPlan,
) {
    let darwin = os == NativeOsKind::Darwin;
    let ext = |n: &str| {
        if darwin {
            format!("_{n}")
        } else {
            n.to_owned()
        }
    };
    let release_sym = ext("__mimoid_release_run_stack");
    let bytes = plan.bytes;
    if bytes == 0 {
        // Nothing is reserved; the release function stays for hosts that call it.
        symbols.push(NativeSymbol {
            name: release_sym,
            offset: asm.pos(),
            is_global: true,
        });
        asm.mov_imm64(0, 0);
        asm.ret();
        return;
    }

    // __mimoid_rs_reserve() -> x0 = base, or 0 when either mapping fails.
    symbols.push(NativeSymbol {
        name: "__mimoid_rs_reserve".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    {
        let fail = asm.new_label();
        let guard_fail = asm.new_label();
        asm.stp_fp_lr_pre();
        asm.sub_sp_imm(16);
        asm.mov_imm64(0, 0);
        asm.mov_imm64(1, bytes);
        asm.mov_imm64(2, 3); // PROT_READ | PROT_WRITE
        emit_run_stack_mmap(asm, os, false, fail);
        asm.str_sp_off(0, 0);
        asm.mov_imm64(1, RUN_STACK_GUARD_BYTES);
        asm.mov_imm64(2, 0); // PROT_NONE
        emit_run_stack_mmap(asm, os, true, guard_fail);
        asm.ldr_sp_off(0, 0);
        asm.ldp_fp_lr_post();
        asm.ret();
        asm.bind(guard_fail);
        // A Darwin executable leaves the mapping in place: it does not import `_munmap`
        // (ADR 0159 A4), and the process ends when the entry function returns.
        if !(darwin && !plan.lib) {
            asm.ldr_sp_off(0, 0);
            asm.mov_imm64(1, bytes);
            emit_run_stack_munmap(asm, os);
        }
        asm.bind(fail);
        asm.mov_imm64(0, 0);
        asm.ldp_fp_lr_post();
        asm.ret();
    }

    // __mimoid_rs_state() -> x0 = &{base, nest} of this thread, or 0.
    symbols.push(NativeSymbol {
        name: "__mimoid_rs_state".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    if !plan.mt {
        asm.adrp_add(0, RelocTarget::Data(0));
        asm.add_imm12(0, 0, DATA_OFF_RUN_STACK_BASE as u32);
        asm.ret();
    } else {
        let ready = asm.new_label();
        let lp = asm.new_label();
        let wait = asm.new_label();
        let created = asm.new_label();
        let done = asm.new_label();
        let fail = asm.new_label();
        let free_fail = asm.new_label();
        asm.stp_fp_lr_pre();
        asm.sub_sp_imm(16);
        asm.adrp_add(T0, RelocTarget::Data(0));
        asm.add_imm12(T3, T0, DATA_OFF_RUN_STACK_KEY_STATE as u32);
        asm.ldarw(T1, T3);
        asm.cmp_imm12(T1, 2);
        asm.b_cond_label(Cond::Eq, ready);
        // One thread moves the state from 0 to 1 and creates the key; the others wait.
        asm.bind(lp);
        asm.ldaxrw(T1, T3);
        asm.cbnz_label(T1, wait);
        asm.mov_imm64(T2, 1);
        asm.stlxrw(T4, T2, T3);
        asm.cbnz_label(T4, lp);
        asm.add_imm12(0, T0, DATA_OFF_RUN_STACK_KEY as u32);
        asm.adrp_add(1, RelocTarget::Func("__mimoid_rs_dtor".to_owned()));
        asm.bl_sym(&ext("pthread_key_create"));
        asm.adrp_add(T0, RelocTarget::Data(0));
        asm.add_imm12(T3, T0, DATA_OFF_RUN_STACK_KEY_STATE as u32);
        asm.mov_imm64(T2, 2);
        asm.cbz_label(0, created);
        asm.mov_imm64(T2, 3);
        asm.bind(created);
        asm.stlrw(T2, T3);
        asm.b_label(ready);
        asm.bind(wait);
        asm.yield_insn();
        asm.ldarw(T1, T3);
        asm.cmp_imm12(T1, 1);
        asm.b_cond_label(Cond::Eq, wait);
        asm.bind(ready);
        asm.adrp_add(T0, RelocTarget::Data(0));
        asm.add_imm12(T3, T0, DATA_OFF_RUN_STACK_KEY_STATE as u32);
        asm.ldarw(T1, T3);
        asm.cmp_imm12(T1, 2);
        asm.b_cond_label(Cond::Ne, fail);
        if darwin {
            asm.ldr_base(0, T0, DATA_OFF_RUN_STACK_KEY);
        } else {
            asm.ldrw_base(0, T0, DATA_OFF_RUN_STACK_KEY);
        }
        asm.str_sp_off(0, 0);
        asm.bl_sym(&ext("pthread_getspecific"));
        asm.cbnz_label(0, done);
        asm.mov_imm64(0, 1);
        asm.mov_imm64(1, 16);
        asm.bl_sym(&ext("calloc"));
        asm.cbz_label(0, fail);
        asm.str_sp_off(0, 8);
        asm.mov_reg(1, 0);
        asm.ldr_sp_off(0, 0);
        asm.bl_sym(&ext("pthread_setspecific"));
        asm.cbnz_label(0, free_fail);
        asm.ldr_sp_off(0, 8);
        asm.bind(done);
        asm.ldp_fp_lr_post();
        asm.ret();
        asm.bind(free_fail);
        asm.ldr_sp_off(0, 8);
        asm.bl_sym(&ext("free"));
        asm.bind(fail);
        asm.mov_imm64(0, 0);
        asm.ldp_fp_lr_post();
        asm.ret();

        // __mimoid_rs_dtor(state): the key destructor returns the thread's reservation.
        symbols.push(NativeSymbol {
            name: "__mimoid_rs_dtor".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        let skip = asm.new_label();
        asm.stp_fp_lr_pre();
        asm.sub_sp_imm(16);
        asm.str_sp_off(0, 0);
        asm.ldr_base(T0, 0, 0);
        asm.cbz_label(T0, skip);
        asm.mov_reg(0, T0);
        asm.mov_imm64(1, bytes);
        emit_run_stack_munmap(asm, os);
        asm.bind(skip);
        asm.ldr_sp_off(0, 0);
        asm.bl_sym(&ext("free"));
        asm.ldp_fp_lr_post();
        asm.ret();
    }

    // __mimoid_rs_enter() -> x0 = top of the reserved stack to switch to (0: stay), x1 = state.
    symbols.push(NativeSymbol {
        name: "__mimoid_rs_enter".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    {
        let none = asm.new_label();
        let stay = asm.new_label();
        let have = asm.new_label();
        asm.stp_fp_lr_pre();
        asm.sub_sp_imm(16);
        asm.bl_sym("__mimoid_rs_state");
        asm.cbz_label(0, none);
        asm.str_sp_off(0, 0);
        asm.ldr_base(T0, 0, 8);
        asm.add_imm12(T1, T0, 1);
        asm.str_base(T1, 0, 8); // nest += 1
        asm.cbnz_label(T0, stay); // already on the reserved stack
        asm.ldr_base(T1, 0, 0);
        asm.cbnz_label(T1, have);
        asm.bl_sym("__mimoid_rs_reserve");
        asm.cbz_label(0, stay);
        asm.ldr_sp_off(1, 0);
        asm.str_base(0, 1, 0);
        asm.mov_reg(T1, 0);
        asm.bind(have);
        asm.mov_imm64(T2, bytes);
        asm.add_reg(0, T1, T2);
        asm.ldr_sp_off(1, 0);
        asm.ldp_fp_lr_post();
        asm.ret();
        asm.bind(stay);
        asm.mov_imm64(0, 0);
        asm.ldr_sp_off(1, 0);
        asm.ldp_fp_lr_post();
        asm.ret();
        asm.bind(none);
        asm.mov_imm64(1, 0);
        asm.ldp_fp_lr_post();
        asm.ret();
    }

    // __mimoid_rs_leave(state): nest -= 1.
    symbols.push(NativeSymbol {
        name: "__mimoid_rs_leave".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    {
        let out = asm.new_label();
        asm.cbz_label(0, out);
        asm.ldr_base(T0, 0, 8);
        asm.sub_imm12(T0, T0, 1);
        asm.str_base(T0, 0, 8);
        asm.bind(out);
        asm.ret();
    }

    if plan.lib {
        // __mimoid_release_run_stack(): unmaps the reservation when called off it.
        symbols.push(NativeSymbol {
            name: release_sym,
            offset: asm.pos(),
            is_global: true,
        });
        let out = asm.new_label();
        asm.stp_fp_lr_pre();
        asm.sub_sp_imm(16);
        asm.bl_sym("__mimoid_rs_state");
        asm.cbz_label(0, out);
        asm.ldr_base(T0, 0, 8);
        asm.cbnz_label(T0, out);
        asm.ldr_base(T1, 0, 0);
        asm.cbz_label(T1, out);
        asm.str_sp_off(0, 0);
        asm.mov_reg(0, T1);
        asm.mov_imm64(1, bytes);
        emit_run_stack_munmap(asm, os);
        asm.ldr_sp_off(0, 0);
        asm.mov_imm64(T0, 0);
        asm.str_base(T0, 0, 0);
        asm.bind(out);
        asm.mov_imm64(0, 0);
        asm.ldp_fp_lr_post();
        asm.ret();
    }
}

/// Emits a switching function that runs `body` on the reserved stack (ADR 0182). It keeps
/// `x0`..`x7`, copies the arguments past the eighth to the new stack, and returns `x0`.
/// With `exit` (`Some(atomic)`), it also counts the library call depth and, back on the
/// original stack, reports an exception that leaves the outermost call (ADR 0193). With
/// `guard`, it records the calling thread before anything else and stops a concurrent call
/// (ADR 0194).
fn emit_run_stack_switch(
    asm: &mut ArmAsm,
    nparams: usize,
    body: &str,
    exit: Option<bool>,
    guard: bool,
) -> Result<(), LowerError> {
    let stack_args = nparams.saturating_sub(8);
    let stack_arg_bytes = (stack_args * 8 + 15) & !15;
    if stack_arg_bytes > 0xFFF {
        return Err(LowerError::new(format!(
            "exported function `{body}` has too many parameters to switch stacks ({nparams})"
        )));
    }
    // Slots: x0..x7 at 0..56, the state from `__mimoid_rs_enter` at 64, the result at 72,
    // and the owner flag of ADR 0194 at 80.
    let frame: u32 = if guard { 96 } else { 80 };
    let switch = asm.new_label();
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(frame);
    for i in 0..8u8 {
        asm.str_sp_off(i, usize::from(i) * 8);
    }
    if guard {
        asm.bl_sym(CALL_OWNER_ENTER_SYM);
        asm.str_sp_off(T1, 80);
    }
    if let Some(atomic) = exit {
        emit_lib_depth_add(asm, atomic, true);
    }
    asm.bl_sym("__mimoid_rs_enter");
    asm.str_sp_off(1, 64);
    asm.cbnz_label(0, switch);
    asm.mov_reg(0, REG_SP);
    asm.bind(switch);
    asm.sub_imm12(16, 0, stack_arg_bytes as u32);
    for i in 0..stack_args {
        asm.ldr_base(17, REG_FRAME, 16 + i * 8);
        asm.str_base(17, 16, i * 8);
    }
    for i in 0..8u8 {
        asm.ldr_sp_off(i, usize::from(i) * 8);
    }
    asm.mov_reg(REG_SP, 16);
    asm.bl_sym(body);
    asm.sub_imm12(REG_SP, REG_FRAME, frame);
    asm.str_sp_off(0, 72);
    asm.ldr_sp_off(0, 64);
    asm.bl_sym("__mimoid_rs_leave");
    asm.ldr_sp_off(0, 72);
    if let Some(atomic) = exit {
        emit_lib_exit_check(asm, atomic);
    }
    if guard {
        asm.ldr_sp_off(T1, 80);
        emit_call_owner_leave(asm);
    }
    asm.ldp_fp_lr_post();
    asm.ret();
    Ok(())
}

/// Local helper that clears an exception left by the outermost library call and records
/// `9 = UncaughtException` unless an earlier error is kept (ADR 0193).
const LIB_EXC_EXIT_SYM: &str = "__mimoid_lib_exc_exit";

/// Adds one to (`inc`) or subtracts one from the library call depth; the new depth is left
/// in `T1`. Touches only `T0`..`T2` (ADR 0193).
fn emit_lib_depth_add(asm: &mut ArmAsm, atomic: bool, inc: bool) {
    asm.adrp_add(T0, RelocTarget::Data(0));
    asm.add_imm12(T0, T0, DATA_OFF_LIB_CALL_DEPTH as u32);
    let retry = asm.new_label();
    asm.bind(retry);
    if atomic {
        asm.ldaxr(T1, T0);
    } else {
        asm.ldr_base(T1, T0, 0);
    }
    if inc {
        asm.add_imm12(T1, T1, 1);
    } else {
        asm.sub_imm12(T1, T1, 1);
    }
    if atomic {
        asm.stlxr(T2, T1, T0);
        asm.cbnz_label(T2, retry);
    } else {
        asm.str_base(T1, T0, 0);
    }
}

/// Leaves the library call: subtracts one from the depth and, at the outermost call with the
/// exception flag set, clears it and returns `0` in `x0`. Otherwise `x0` is kept (ADR 0193).
/// Needs a frame that saved `lr`.
fn emit_lib_exit_check(asm: &mut ArmAsm, atomic: bool) {
    let done = asm.new_label();
    emit_lib_depth_add(asm, atomic, false);
    asm.cbnz_label(T1, done);
    asm.adrp_add(T0, RelocTarget::Data(0));
    asm.ldr_base(T1, T0, DATA_OFF_EXC_ACTIVE);
    asm.cbz_label(T1, done);
    asm.bl_sym(LIB_EXC_EXIT_SYM);
    asm.mov_imm64(0, 0);
    asm.bind(done);
}

/// Emits [`LIB_EXC_EXIT_SYM`]: drops the exception value, clears the flag, and writes
/// `9` to the error word when it is `0` (ADR 0193).
fn emit_lib_exc_exit(asm: &mut ArmAsm) {
    let keep = asm.new_label();
    asm.stp_fp_lr_pre();
    asm.adrp_add(T0, RelocTarget::Data(0));
    asm.ldr_base(0, T0, DATA_OFF_EXC_VAL);
    asm.mov_imm64(T1, 0);
    asm.str_base(T1, T0, DATA_OFF_EXC_VAL);
    asm.bl_sym("__mimoid_drop");
    asm.adrp_add(T0, RelocTarget::Data(0));
    asm.mov_imm64(T1, 0);
    asm.str_base(T1, T0, DATA_OFF_EXC_ACTIVE);
    asm.ldr_base(T1, T0, DATA_OFF_ERR);
    asm.cbnz_label(T1, keep);
    asm.mov_imm64(T1, NATIVE_ERR_UNCAUGHT_EXCEPTION);
    asm.str_base(T1, T0, DATA_OFF_ERR);
    asm.bind(keep);
    asm.ldp_fp_lr_post();
    asm.ret();
}

/// Emits the wrapper of an exported function that does not switch stacks. With `exit`
/// (`Some(atomic)`), it counts the library call depth around `body` and reports an exception
/// that leaves the outermost call (ADR 0193). With `guard`, it records the calling thread
/// before anything else and stops a concurrent call (ADR 0194). It keeps `x0`..`x7` and
/// copies the arguments past the eighth.
fn emit_lib_exit_wrapper(
    asm: &mut ArmAsm,
    nparams: usize,
    body: &str,
    exit: Option<bool>,
    guard: bool,
) -> Result<(), LowerError> {
    let stack_args = nparams.saturating_sub(8);
    let stack_arg_bytes = (stack_args * 8 + 15) & !15;
    if stack_arg_bytes > 0xFFF {
        return Err(LowerError::new(format!(
            "exported function `{body}` has too many parameters to wrap ({nparams})"
        )));
    }
    asm.stp_fp_lr_pre();
    if guard {
        // The owner flag sits at `fp - 16`.
        asm.sub_sp_imm(16);
        asm.bl_sym(CALL_OWNER_ENTER_SYM);
        asm.str_sp_off(T1, 0);
    }
    if let Some(atomic) = exit {
        emit_lib_depth_add(asm, atomic, true);
    }
    asm.sub_sp_imm(stack_arg_bytes as u32);
    for i in 0..stack_args {
        asm.ldr_base(17, REG_FRAME, 16 + i * 8);
        asm.str_sp_off(17, i * 8);
    }
    asm.bl_sym(body);
    if let Some(atomic) = exit {
        emit_lib_exit_check(asm, atomic);
    }
    if guard {
        asm.sub_imm12(T0, REG_FRAME, 16);
        asm.ldr_base(T1, T0, 0);
        emit_call_owner_leave(asm);
    }
    asm.ldp_fp_lr_post();
    asm.ret();
    Ok(())
}

/// Local helper that records the calling thread in [`DATA_OFF_CALL_OWNER`] (ADR 0194).
const CALL_OWNER_ENTER_SYM: &str = "__mimoid_call_owner_enter";
/// libc functions a single-threaded library imports for its call owner guard (ADR 0194).
const CALL_OWNER_IMPORTS: [&str; 2] = ["pthread_self", "abort"];

/// Emits [`CALL_OWNER_ENTER_SYM`]. It keeps `x0`..`x7` and returns in `T1` `1` when it moved
/// the owner word from `0` to this thread (the outermost call) and `0` when the word already
/// held this thread (a nested call). When the word holds another thread, it writes `msg` to
/// fd 2 without touching the data section and calls `abort` (ADR 0194).
fn emit_call_owner_enter(asm: &mut ArmAsm, os: NativeOsKind, msg: (usize, usize)) {
    let ext = |n: &str| {
        if os == NativeOsKind::Darwin {
            format!("_{n}")
        } else {
            n.to_owned()
        }
    };
    let retry = asm.new_label();
    let taken = asm.new_label();
    let done = asm.new_label();
    let concurrent = asm.new_label();
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(64);
    for i in 0..8u8 {
        asm.str_sp_off(i, usize::from(i) * 8);
    }
    asm.bl_sym(&ext("pthread_self"));
    asm.adrp_add(T0, RelocTarget::Data(0));
    asm.add_imm12(T0, T0, DATA_OFF_CALL_OWNER as u32);
    asm.bind(retry);
    asm.ldaxr(T1, T0);
    asm.cbnz_label(T1, taken);
    asm.stlxr(T2, 0, T0);
    asm.cbnz_label(T2, retry);
    asm.mov_imm64(T1, 1);
    asm.b_label(done);
    asm.bind(taken);
    asm.clrex();
    asm.cmp_reg(T1, 0);
    asm.b_cond_label(Cond::Ne, concurrent);
    asm.mov_imm64(T1, 0);
    asm.bind(done);
    for i in 0..8u8 {
        asm.ldr_sp_off(i, usize::from(i) * 8);
    }
    asm.ldp_fp_lr_post();
    asm.ret();
    asm.bind(concurrent);
    let (off, len) = msg;
    asm.mov_imm64(0, 2);
    asm.adrp_add(1, RelocTarget::Rodata(off));
    asm.mov_imm64(2, len as u64);
    emit_os_write(asm, os);
    asm.bl_sym(&ext("abort"));
    asm.brk();
}

/// Clears the owner word with a release store when `T1` (the flag from
/// [`CALL_OWNER_ENTER_SYM`]) marks the outermost call. Touches only `T0` (ADR 0194).
fn emit_call_owner_leave(asm: &mut ArmAsm) {
    let nested = asm.new_label();
    asm.cbz_label(T1, nested);
    asm.adrp_add(T0, RelocTarget::Data(0));
    asm.add_imm12(T0, T0, DATA_OFF_CALL_OWNER as u32);
    asm.stlr(REG_SP, T0); // stlr xzr, [T0]
    asm.bind(nested);
}

#[cfg(test)]
mod tests {
    use super::*;
    use mimoid_ir::mcore::CoreProgram;
    use mimoid_ir::mssa::SsaBlock;

    #[test]
    fn adrp_and_call26_patching_ranges() {
        // Sanity check empty program compiles cleanly.
        let p = SsaProgram {
            origins: Vec::new(),
            thunk_origins: Default::default(),
            cafs: Vec::new(),
            funcs: vec![SsaFunc {
                name: "f".to_owned(),
                is_pub: true,
                params: vec![],
                borrowed_params: Default::default(),
                unique_params: Default::default(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![],
                    term: SsaTerm::Return { val: 0 },
                }],
                num_vregs: 1,
                vreg_types: vec![mimoid_ir::builtins::ValType::Scalar],
                ret_type: mimoid_ir::builtins::ValType::Scalar,
                purity: mimoid_ir::mcore::Purity::TotalPure,
            }],
            ctors: Default::default(),
            host_effects: vec![],
            reachable_ctors: None,
        };
        let _ = CoreProgram::new();
        assert!(emit_aarch64_program(&p, NativeOsKind::LinuxGnu, true).is_ok());
    }

    #[test]
    fn adr0163_i2_backend_default_arm_errors() {
        let p = SsaProgram {
            origins: Vec::new(),
            thunk_origins: Default::default(),
            cafs: Vec::new(),
            funcs: vec![SsaFunc {
                name: "main".to_owned(),
                is_pub: true,
                params: vec![],
                borrowed_params: Default::default(),
                unique_params: Default::default(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![SsaInst::Builtin {
                        dst: 0,
                        name: "nope".to_owned(),
                        args: vec![],
                    }],
                    term: SsaTerm::Return { val: 0 },
                }],
                num_vregs: 1,
                vreg_types: vec![mimoid_ir::builtins::ValType::Unknown],
                ret_type: mimoid_ir::builtins::ValType::Unknown,
                purity: mimoid_ir::mcore::Purity::TotalPure,
            }],
            ctors: Default::default(),
            host_effects: vec![],
            reachable_ctors: None,
        };
        for os in [NativeOsKind::Darwin, NativeOsKind::LinuxGnu] {
            let err = emit_aarch64_program(&p, os, true).expect_err("unknown builtin must fail");
            assert!(
                err.message
                    .contains("backend has no lowering for builtin 'nope' with 0 argument(s)"),
                "{err:?}"
            );
        }
    }
}
