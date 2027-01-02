use super::{CONCURRENT_CALL_MESSAGE, DATA_OFF_CALL_OWNER};
use super::{
    CYCLE_COLLECT_SYM, CYCLE_NEW_SYM, CYCLE_RESET_WORDS, CYCLE_STATE_SYM, CYCLE_UNLINK_SYM, CopyOp,
    CyclicReportTables, DATA_OFF_ARENA_HEAD, DATA_OFF_DEPTH, DATA_OFF_ERR, DATA_OFF_ERR_ORIGIN,
    DATA_OFF_EXC_ACTIVE, DATA_OFF_EXC_VAL, DATA_OFF_EXE_BINS, DATA_OFF_EXE_FIRST,
    DATA_OFF_EXE_LATE, DATA_OFF_FORCE_CONT_HEAD, DATA_OFF_FORCE_CONT_LEN,
    DATA_OFF_FORCE_YIELD_CHILD, DATA_OFF_FORCE_YIELD_CONT, DATA_OFF_FREELIST_BINS, DATA_OFF_FUEL,
    DATA_OFF_HEAP_BASE, DATA_OFF_HEAP_CUR, DATA_OFF_HEAP_END, DATA_OFF_HEAP_LIMIT,
    DATA_OFF_HEAP_LOCK, DATA_OFF_HEAP_MAX, DATA_OFF_HEAP_MIN, DATA_OFF_HEAP_USED,
    DATA_OFF_HOST_CTX, DATA_OFF_HOST_FN, DATA_OFF_INITED, EXE_FIRST_ARENA_LOG2, EXE_SMALL_MAX,
    HeapPlan, ListHelpers, MIMOID_EXIT_RUNTIME_ERROR, NATIVE_ALLOC_COOKIE,
    NATIVE_ALLOC_COOKIE_MMAP, NATIVE_ARENA_BYTES, NATIVE_ERR_CYCLIC_THUNK, NATIVE_ERR_DEPTH_LIMIT,
    NATIVE_ERR_HEAP_LIMIT, NATIVE_ERR_HOST_EFFECT, NATIVE_ERR_STEP_LIMIT,
    NATIVE_FREELIST_BIN_SIZES, NativeFuncLookup, NativeObject, NativeOsKind, NativeReloc,
    NativeSymbol, OUT_OF_MEMORY_MESSAGE, RegAllocConfig, RegAllocPlan, RegLoc, RelocKind,
    RelocTarget, RodataPool, TAG_CLOSURE, TAG_STRING, allocate_linear_scan, collect_host_indices,
    host_opaque_type_id, native_runtime_fail_code, pack_local_alloc_slots, plan_parallel_copies,
    program_has_exact_ops, program_has_exceptions, program_has_mut_ops, program_has_str_ext_prims,
    program_unshares_arrays, small_int_imm_native,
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
use super::{
    SAFEPOINT_REQUEST_OFF, THREAD_STATE_WORDS, initial_depth, swap_thread_state_sym,
    thread_state_words,
};
use mimoid_ir::RUN_STACK_GUARD_BYTES;
use mimoid_ir::builtins::ValType;
use mimoid_ir::cycle_rt::{
    CellRange, CycleSettings, collect_routine, new_candidate_routine, unlink_candidate_routine,
};
use mimoid_ir::mcore::{LowerError, PrimOp};
use mimoid_ir::mssa::{
    BlockId, CAF_CELL_BYTES, ConcurrencyMode, RuntimeFailure, SsaFunc, SsaInst, SsaProgram,
    SsaTerm, TAG_BIGINT, TAG_BOXED_F64, TAG_BOXED_I64, TAG_BYTEARRAY, TAG_HOST_OPAQUE,
    TAG_MUTARRAY, TAG_MUTREF, TAG_THUNK, TAG_TRAMP_DONE, TAG_TRAMP_MORE, THUNK_STATE_BLACKHOLE,
    THUNK_STATE_EVALUATED, THUNK_STATE_EVALUATING, THUNK_STATE_UNFORCED, VReg, caf_entry_name,
    const_int_regs,
};
use mimoid_ir::mssa::{SimdBinOpKind, SimdElem, SimdReduceKind, SsaBlock};
use mimoid_ir::sym::SymTable;
use mimoid_ir::{CompileOptions, HostDispatchMode, MeteringMode, TrapMode};
use std::collections::BTreeMap;

mod cycles;

const RAX: u8 = 0;
const RCX: u8 = 1;
const RDX: u8 = 2;
const RBX: u8 = 3;
const RSP: u8 = 4;
const RBP: u8 = 5;
const RSI: u8 = 6;
const RDI: u8 = 7;
const R8: u8 = 8;
const R9: u8 = 9;
const R10: u8 = 10;
const R11: u8 = 11;
const R12: u8 = 12;
const R13: u8 = 13;
const R14: u8 = 14;
const R15: u8 = 15;

const ARG_REGS_SYSV: [u8; 6] = [RDI, RSI, RDX, RCX, R8, R9];
const ARG_REGS_WIN64: [u8; 4] = [RCX, RDX, R8, R9];

const fn arg_regs(os: NativeOsKind) -> &'static [u8] {
    if os.is_windows() {
        &ARG_REGS_WIN64
    } else {
        &ARG_REGS_SYSV
    }
}

const fn regalloc_cfg(os: NativeOsKind) -> &'static RegAllocConfig<'static> {
    if os.is_windows() {
        &X86_64_WIN64_REGALLOC_CFG
    } else {
        &X86_64_REGALLOC_CFG
    }
}

#[derive(Debug, Clone, Copy)]
enum Cc {
    B = 0x02,
    Ae = 0x03,
    E = 0x04,
    Ne = 0x05,
    Be = 0x06,
    A = 0x07,
    P = 0x0A,
    Np = 0x0B,
    L = 0x0C,
    Ge = 0x0D,
    Le = 0x0E,
    G = 0x0F,
}

#[derive(Default)]
struct X64Asm {
    code: Vec<u8>,
    relocs: Vec<NativeReloc>,
    labels: BTreeMap<usize, usize>,
    fixups: Vec<(usize, usize)>,
    next_label: usize,
}

impl X64Asm {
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

    fn resolve_fixups(&mut self) -> Result<(), LowerError> {
        for (disp_off, label) in &self.fixups {
            let target = *self
                .labels
                .get(label)
                .ok_or_else(|| LowerError::new("unresolved x86_64 label"))?;
            let rel = (target as isize) - (*disp_off as isize + 4);
            self.code[*disp_off..*disp_off + 4].copy_from_slice(&(rel as i32).to_le_bytes());
        }
        self.fixups.clear();
        Ok(())
    }

    fn rex(&mut self, w: u8, r: u8, x: u8, b: u8) {
        let byte = 0x40 | (w << 3) | ((r >> 3) << 2) | ((x >> 3) << 1) | (b >> 3);
        if byte != 0x40 {
            self.code.push(byte);
        }
    }

    fn rex_w(&mut self, r: u8, b: u8) {
        self.rex(1, r, 0, b);
    }

    fn prologue(&mut self, frame_size: u32) {
        self.code.push(0x55); // push rbp
        self.code.extend_from_slice(&[0x48, 0x89, 0xE5]); // mov rbp, rsp
        if frame_size > 0 {
            self.code.extend_from_slice(&[0x48, 0x81, 0xEC]); // sub rsp, imm32
            self.code.extend_from_slice(&frame_size.to_le_bytes());
        }
    }

    fn epilogue(&mut self) {
        self.code.extend_from_slice(&[0x48, 0x89, 0xEC]); // mov rsp, rbp
        self.code.push(0x5D); // pop rbp
    }

    fn ret(&mut self) {
        self.code.push(0xC3);
    }

    fn ud2(&mut self) {
        self.code.extend_from_slice(&[0x0F, 0x0B]);
    }

    fn syscall(&mut self) {
        self.code.extend_from_slice(&[0x0F, 0x05]);
    }

    fn mov_rr(&mut self, dst: u8, src: u8) {
        self.rex_w(src, dst);
        self.code.push(0x89);
        self.code.push(0xC0 | ((src & 7) << 3) | (dst & 7));
    }

    fn mov_ri64(&mut self, dst: u8, val: i64) {
        if let Ok(v32) = i32::try_from(val) {
            self.rex_w(0, dst);
            self.code.push(0xC7);
            self.code.push(0xC0 | (dst & 7));
            self.code.extend_from_slice(&v32.to_le_bytes());
        } else {
            self.rex_w(0, dst);
            self.code.push(0xB8 | (dst & 7));
            self.code.extend_from_slice(&(val as u64).to_le_bytes());
        }
    }

    fn alu_rr(&mut self, opcode: u8, dst: u8, src: u8) {
        self.rex_w(src, dst);
        self.code.push(opcode);
        self.code.push(0xC0 | ((src & 7) << 3) | (dst & 7));
    }

    fn add_rr(&mut self, dst: u8, src: u8) {
        self.alu_rr(0x01, dst, src);
    }

    fn sub_rr(&mut self, dst: u8, src: u8) {
        self.alu_rr(0x29, dst, src);
    }

    fn cmp_rr(&mut self, lhs: u8, rhs: u8) {
        self.alu_rr(0x39, lhs, rhs);
    }

    fn and_rr(&mut self, dst: u8, src: u8) {
        self.alu_rr(0x21, dst, src);
    }

    fn and_ri8(&mut self, dst: u8, imm: i8) {
        self.rex_w(0, dst);
        self.code
            .extend_from_slice(&[0x83, 0xE0 | (dst & 7), imm as u8]);
    }

    fn add_ri32(&mut self, dst: u8, imm: i32) {
        self.rex_w(0, dst);
        self.code.push(0x81);
        self.code.push(0xC0 | (dst & 7));
        self.code.extend_from_slice(&imm.to_le_bytes());
    }

    fn sub_ri32(&mut self, dst: u8, imm: i32) {
        self.rex_w(0, dst);
        self.code.push(0x81);
        self.code.push(0xE8 | (dst & 7));
        self.code.extend_from_slice(&imm.to_le_bytes());
    }

    fn cmp_ri32(&mut self, lhs: u8, imm: i32) {
        self.rex_w(0, lhs);
        self.code.push(0x81);
        self.code.push(0xF8 | (lhs & 7));
        self.code.extend_from_slice(&imm.to_le_bytes());
    }

    fn test_rr(&mut self, a: u8, b: u8) {
        self.rex_w(b, a);
        self.code.push(0x85);
        self.code.push(0xC0 | ((b & 7) << 3) | (a & 7));
    }

    /// `BSR dst, src` (64-bit); `dst` is undefined when `src == 0`.
    fn bsr_rr(&mut self, dst: u8, src: u8) {
        self.rex_w(dst, src);
        self.code.extend_from_slice(&[0x0F, 0xBD]);
        self.code.push(0xC0 | ((dst & 7) << 3) | (src & 7));
    }

    fn neg_r(&mut self, dst: u8) {
        self.rex_w(0, dst);
        self.code.push(0xF7);
        self.code.push(0xD8 | (dst & 7));
    }

    fn not_r(&mut self, dst: u8) {
        self.rex_w(0, dst);
        self.code.push(0xF7);
        self.code.push(0xD0 | (dst & 7));
    }

    fn shl_cl(&mut self, dst: u8) {
        self.rex_w(0, dst);
        self.code.push(0xD3);
        self.code.push(0xE0 | (dst & 7));
    }

    fn shr_cl(&mut self, dst: u8) {
        self.rex_w(0, dst);
        self.code.push(0xD3);
        self.code.push(0xE8 | (dst & 7));
    }

    fn sar_cl(&mut self, dst: u8) {
        self.rex_w(0, dst);
        self.code.push(0xD3);
        self.code.push(0xF8 | (dst & 7));
    }

    fn movq_xmm_r(&mut self, xmm: u8, r: u8) {
        self.code.push(0x66);
        self.rex_w(xmm, r);
        self.code
            .extend_from_slice(&[0x0F, 0x6E, 0xC0 | ((xmm & 7) << 3) | (r & 7)]);
    }

    fn movq_r_xmm(&mut self, r: u8, xmm: u8) {
        self.code.push(0x66);
        self.rex_w(xmm, r);
        self.code
            .extend_from_slice(&[0x0F, 0x7E, 0xC0 | ((xmm & 7) << 3) | (r & 7)]);
    }

    fn sse_sd(&mut self, prefix: u8, op2: u8, w: u8, reg: u8, rm: u8) {
        self.code.push(prefix);
        self.rex(w, reg, 0, rm);
        self.code
            .extend_from_slice(&[0x0F, op2, 0xC0 | ((reg & 7) << 3) | (rm & 7)]);
    }

    fn addsd(&mut self, xd: u8, xm: u8) {
        self.sse_sd(0xF2, 0x58, 0, xd, xm);
    }

    fn subsd(&mut self, xd: u8, xm: u8) {
        self.sse_sd(0xF2, 0x5C, 0, xd, xm);
    }

    fn mulsd(&mut self, xd: u8, xm: u8) {
        self.sse_sd(0xF2, 0x59, 0, xd, xm);
    }

    fn divsd(&mut self, xd: u8, xm: u8) {
        self.sse_sd(0xF2, 0x5E, 0, xd, xm);
    }

    fn sqrtsd(&mut self, xd: u8, xm: u8) {
        self.sse_sd(0xF2, 0x51, 0, xd, xm);
    }

    fn ucomisd(&mut self, xn: u8, xm: u8) {
        self.sse_sd(0x66, 0x2E, 0, xn, xm);
    }

    fn cvtsi2sd_r(&mut self, xd: u8, rm: u8) {
        self.sse_sd(0xF2, 0x2A, 1, xd, rm);
    }

    fn cvttsd2si_r(&mut self, rd: u8, xm: u8) {
        self.sse_sd(0xF2, 0x2C, 1, rd, xm);
    }

    fn cvtsd2ss(&mut self, xd: u8, xm: u8) {
        self.sse_sd(0xF2, 0x5A, 0, xd, xm);
    }

    fn cvtss2sd(&mut self, xd: u8, xm: u8) {
        self.sse_sd(0xF3, 0x5A, 0, xd, xm);
    }

    // x86_64 AVX2 / VEX / CPUID encoders (ADR 0098)
    fn cpuid(&mut self) {
        self.code.extend_from_slice(&[0x0F, 0xA2]);
    }

    fn push_r(&mut self, r: u8) {
        if r >= 8 {
            self.code.push(0x41);
        }
        self.code.push(0x50 + (r & 7));
    }

    fn pop_r(&mut self, r: u8) {
        if r >= 8 {
            self.code.push(0x41);
        }
        self.code.push(0x58 + (r & 7));
    }

    fn test_ri32(&mut self, r: u8, imm: i32) {
        if r >= 8 {
            self.code.push(0x41);
        }
        self.code.push(0xF7);
        self.code.push(0xC0 | (r & 7));
        self.code.extend_from_slice(&imm.to_le_bytes());
    }

    fn xorps_xmm0(&mut self) {
        self.code.extend_from_slice(&[0x0F, 0x57, 0xC0]);
    }

    /// movups [rdx + disp], xmm0
    fn movups_store_rdx_xmm0(&mut self, disp: u8) {
        self.code.extend_from_slice(&[0x0F, 0x11, 0x42, disp]);
    }

    fn vzeroupper(&mut self) {
        self.code.extend_from_slice(&[0xC5, 0xF8, 0x77]);
    }

    fn vex2_256_66_0f(&mut self, op: u8, yd: u8, yn: u8, ym: u8) {
        let b1 = 0x80 | ((!yn & 0xF) << 3) | 0x05;
        self.code
            .extend_from_slice(&[0xC5, b1, op, 0xC0 | ((yd & 7) << 3) | (ym & 7)]);
    }

    fn vmovdqu_ymm_load(&mut self, yd: u8, base: u8, disp32: i32) {
        let b1 = 0xC0 | (if base < 8 { 0x20 } else { 0 }) | 0x01;
        self.code.extend_from_slice(&[0xC4, b1, 0x7E, 0x6F]);
        let modrm = 0x80 | ((yd & 7) << 3) | (base & 7);
        self.code.push(modrm);
        if (base & 7) == 4 {
            self.code.push(0x24);
        }
        self.code.extend_from_slice(&disp32.to_le_bytes());
    }

    fn vmovdqu_ymm_store(&mut self, base: u8, disp32: i32, ys: u8) {
        let b1 = 0xC0 | (if base < 8 { 0x20 } else { 0 }) | 0x01;
        self.code.extend_from_slice(&[0xC4, b1, 0x7E, 0x7F]);
        let modrm = 0x80 | ((ys & 7) << 3) | (base & 7);
        self.code.push(modrm);
        if (base & 7) == 4 {
            self.code.push(0x24);
        }
        self.code.extend_from_slice(&disp32.to_le_bytes());
    }

    fn vpbroadcastq(&mut self, yd: u8, xs: u8) {
        self.code
            .extend_from_slice(&[0xC4, 0xE2, 0x7D, 0x59, 0xC0 | ((yd & 7) << 3) | (xs & 7)]);
    }

    fn vpbroadcastd(&mut self, yd: u8, xs: u8) {
        self.code
            .extend_from_slice(&[0xC4, 0xE2, 0x7D, 0x58, 0xC0 | ((yd & 7) << 3) | (xs & 7)]);
    }

    fn vpbroadcastb(&mut self, yd: u8, xs: u8) {
        self.code
            .extend_from_slice(&[0xC4, 0xE2, 0x7D, 0x78, 0xC0 | ((yd & 7) << 3) | (xs & 7)]);
    }

    fn vbroadcastsd(&mut self, yd: u8, xs: u8) {
        self.code
            .extend_from_slice(&[0xC4, 0xE2, 0x7D, 0x19, 0xC0 | ((yd & 7) << 3) | (xs & 7)]);
    }

    fn vextracti128(&mut self, xd: u8, ys: u8, imm8: u8) {
        self.code.extend_from_slice(&[
            0xC4,
            0xE3,
            0x7D,
            0x39,
            0xC0 | ((ys & 7) << 3) | (xd & 7),
            imm8,
        ]);
    }

    fn vpsrldq_xmm(&mut self, xd: u8, xs: u8, imm8: u8) {
        let b1 = 0x80 | ((!xd & 0xF) << 3) | 0x01;
        self.code
            .extend_from_slice(&[0xC5, b1, 0x73, 0xD8 | (xs & 7), imm8]);
    }

    fn vpsllq_ymm_imm(&mut self, yd: u8, ym: u8, imm8: u8) {
        let b1 = 0x80 | ((!yd & 0xF) << 3) | 0x05;
        self.code
            .extend_from_slice(&[0xC5, b1, 0x73, 0xF0 | (ym & 7), imm8]);
    }

    fn vpsrlq_ymm_imm(&mut self, yd: u8, ym: u8, imm8: u8) {
        let b1 = 0x80 | ((!yd & 0xF) << 3) | 0x05;
        self.code
            .extend_from_slice(&[0xC5, b1, 0x73, 0xD0 | (ym & 7), imm8]);
    }

    fn vpcmpgtq_ymm(&mut self, yd: u8, yn: u8, ym: u8) {
        let b2 = ((!yn & 0xF) << 3) | 0x05;
        self.code
            .extend_from_slice(&[0xC4, 0xE2, b2, 0x37, 0xC0 | ((yd & 7) << 3) | (ym & 7)]);
    }

    fn vpmulld_ymm(&mut self, yd: u8, yn: u8, ym: u8) {
        let b2 = ((!yn & 0xF) << 3) | 0x05;
        self.code
            .extend_from_slice(&[0xC4, 0xE2, b2, 0x40, 0xC0 | ((yd & 7) << 3) | (ym & 7)]);
    }

    fn vmovdqa_ymm(&mut self, yd: u8, ym: u8) {
        self.code
            .extend_from_slice(&[0xC5, 0xFD, 0x6F, 0xC0 | ((yd & 7) << 3) | (ym & 7)]);
    }

    fn shl_ri(&mut self, dst: u8, shift: u8) {
        self.rex_w(0, dst);
        self.code.push(0xC1);
        self.code.push(0xE0 | (dst & 7));
        self.code.push(shift);
    }

    fn shr_ri(&mut self, dst: u8, shift: u8) {
        self.rex_w(0, dst);
        self.code.push(0xC1);
        self.code.push(0xE8 | (dst & 7));
        self.code.push(shift);
    }

    fn sar_ri(&mut self, dst: u8, shift: u8) {
        self.rex_w(0, dst);
        self.code.push(0xC1);
        self.code.push(0xF8 | (dst & 7));
        self.code.push(shift);
    }

    fn or_rr(&mut self, dst: u8, src: u8) {
        self.alu_rr(0x09, dst, src);
    }

    fn xor_rr(&mut self, dst: u8, src: u8) {
        self.alu_rr(0x31, dst, src);
    }

    fn umul_r(&mut self, src: u8) {
        self.rex_w(0, src);
        self.code.push(0xF7);
        self.code.push(0xE0 | (src & 7));
    }

    fn imul_rr(&mut self, dst: u8, src: u8) {
        self.rex_w(dst, src);
        self.code.extend_from_slice(&[0x0F, 0xAF]);
        self.code.push(0xC0 | ((dst & 7) << 3) | (src & 7));
    }

    fn idiv_r(&mut self, src: u8) {
        self.code.extend_from_slice(&[0x48, 0x99]); // cqo
        self.rex_w(0, src);
        self.code.push(0xF7);
        self.code.push(0xF8 | (src & 7));
    }

    fn udiv_r(&mut self, src: u8) {
        self.code.extend_from_slice(&[0x31, 0xD2]); // xor edx, edx
        self.rex_w(0, src);
        self.code.push(0xF7);
        self.code.push(0xF0 | (src & 7));
    }

    fn setcc_rax(&mut self, cc: Cc) {
        self.setcc_r(RAX, cc);
    }

    fn setcc_r(&mut self, dst: u8, cc: Cc) {
        if dst >= 4 {
            self.code.push(0x40 | (dst >> 3));
        }
        self.code
            .extend_from_slice(&[0x0F, 0x90 | (cc as u8), 0xC0 | (dst & 7)]);
        self.rex_w(dst, dst);
        self.code
            .extend_from_slice(&[0x0F, 0xB6, 0xC0 | ((dst & 7) << 3) | (dst & 7)]);
    }

    fn cmovne_rr(&mut self, dst: u8, src: u8) {
        self.rex_w(dst, src);
        self.code.extend_from_slice(&[0x0F, 0x45]);
        self.code.push(0xC0 | ((dst & 7) << 3) | (src & 7));
    }

    fn emit_modrm_disp32(&mut self, reg: u8, base: u8, disp: i32) {
        self.code.push(0x80 | ((reg & 7) << 3) | (base & 7));
        if (base & 7) == 4 {
            self.code.push(0x24); // SIB for RSP/R12
        }
        self.code.extend_from_slice(&disp.to_le_bytes());
    }

    fn load_m64(&mut self, dst: u8, base: u8, disp: i32) {
        self.rex_w(dst, base);
        self.code.push(0x8B);
        self.emit_modrm_disp32(dst, base, disp);
    }

    /// ModRM, SIB, and displacement of `[base + idx * 8 + disp]`. `idx` is not RSP.
    fn emit_modrm_idx8(&mut self, opcode: u8, reg: u8, base: u8, idx: u8, disp: i8) {
        debug_assert_ne!(idx, RSP);
        self.rex(1, reg, idx, base);
        self.code.extend_from_slice(&[
            opcode,
            0x44 | ((reg & 7) << 3),
            0xC0 | ((idx & 7) << 3) | (base & 7),
            disp as u8,
        ]);
    }

    fn load_m64_idx8(&mut self, dst: u8, base: u8, idx: u8, disp: i8) {
        self.emit_modrm_idx8(0x8B, dst, base, idx, disp);
    }

    fn store_m64_idx8(&mut self, base: u8, idx: u8, disp: i8, src: u8) {
        self.emit_modrm_idx8(0x89, src, base, idx, disp);
    }

    fn lea_m64(&mut self, dst: u8, base: u8, disp: i32) {
        self.rex_w(dst, base);
        self.code.push(0x8D);
        self.emit_modrm_disp32(dst, base, disp);
    }

    fn store_m64(&mut self, base: u8, disp: i32, src: u8) {
        self.rex_w(src, base);
        self.code.push(0x89);
        self.emit_modrm_disp32(src, base, disp);
    }

    fn load_m32s_to_64(&mut self, dst: u8, base: u8, disp: i32) {
        self.rex_w(dst, base);
        self.code.push(0x63); // movsxd
        self.emit_modrm_disp32(dst, base, disp);
    }

    fn load_m32z_to_64(&mut self, dst: u8, base: u8, disp: i32) {
        self.rex(0, dst, 0, base);
        self.code.push(0x8B);
        self.emit_modrm_disp32(dst, base, disp);
    }

    fn store_m32(&mut self, base: u8, disp: i32, src: u8) {
        self.rex(0, src, 0, base);
        self.code.push(0x89);
        self.emit_modrm_disp32(src, base, disp);
    }

    /// `lock xadd qword [base + disp], src`.
    fn lock_xadd_m64(&mut self, base: u8, disp: i32, src: u8) {
        self.code.push(0xF0); // LOCK
        self.rex_w(src, base);
        self.code.extend_from_slice(&[0x0F, 0xC1]);
        self.emit_modrm_disp32(src, base, disp);
    }

    /// `lock cmpxchg qword [base + disp], new_reg`.
    fn lock_cmpxchg_m64(&mut self, base: u8, disp: i32, new_reg: u8) {
        self.code.push(0xF0); // LOCK
        self.rex_w(new_reg, base);
        self.code.extend_from_slice(&[0x0F, 0xB1]);
        self.emit_modrm_disp32(new_reg, base, disp);
    }

    fn lock_cmpxchg_m32(&mut self, base: u8, disp: i32, new_reg: u8) {
        self.code.push(0xF0); // LOCK
        self.rex(0, new_reg, 0, base);
        self.code.extend_from_slice(&[0x0F, 0xB1]);
        self.emit_modrm_disp32(new_reg, base, disp);
    }

    fn pause(&mut self) {
        self.code.extend_from_slice(&[0xF3, 0x90]);
    }

    fn read_fs_zero_rax(&mut self) {
        // mov rax, qword ptr fs:[0]
        self.code
            .extend_from_slice(&[0x64, 0x48, 0x8B, 0x04, 0x25, 0, 0, 0, 0]);
    }

    fn read_gs_teb_rax(&mut self) {
        // mov rax, qword ptr gs:[0x30] (Windows x64 TEB self-pointer)
        self.code
            .extend_from_slice(&[0x65, 0x48, 0x8B, 0x04, 0x25, 0x30, 0, 0, 0]);
    }

    fn read_linux_tid_rax(&mut self) {
        // Linux x86_64 sys_gettid (syscall 186). `syscall` clobbers RCX, R11, and RAX;
        // preserve RCX and R11 and avoid fs:[0], which SIGSEGVs in standalone ET_EXEC
        // binaries where fs_base is 0.
        self.push_r(RCX);
        self.push_r(R11);
        self.code.extend_from_slice(&[0xB8, 0xBA, 0x00, 0x00, 0x00]); // mov eax, 186
        self.syscall();
        self.pop_r(R11);
        self.pop_r(RCX);
    }

    fn read_thread_id_rax(&mut self, os: NativeOsKind) {
        match os {
            NativeOsKind::WindowsGnu | NativeOsKind::WindowsMsvc => self.read_gs_teb_rax(),
            NativeOsKind::LinuxGnu | NativeOsKind::LinuxMusl => self.read_linux_tid_rax(),
            NativeOsKind::Darwin => self.read_fs_zero_rax(),
        }
    }

    fn rt_enter(&mut self, win64: bool) {
        if win64 {
            self.push_r(RDI);
            self.push_r(RSI);
            self.mov_rr(RDI, RCX);
            self.mov_rr(RSI, RDX);
            self.mov_rr(RDX, R8);
            self.mov_rr(RCX, R9);
        }
    }

    fn rt_ret(&mut self, win64: bool) {
        if win64 {
            self.pop_r(RSI);
            self.pop_r(RDI);
        }
        self.ret();
    }

    fn rt_prologue(&mut self, frame_size: u32, win64: bool) {
        let f = if win64 { frame_size + 32 } else { frame_size };
        self.prologue(f);
    }

    fn rt_call_sym(&mut self, sym: &str, win64: bool) {
        if win64 {
            self.mov_rr(R9, RCX);
            self.mov_rr(R8, RDX);
            self.mov_rr(RDX, RSI);
            self.mov_rr(RCX, RDI);
        }
        self.call_sym(sym);
    }

    fn rt_jmp_sym(&mut self, sym: &str, has_frame: bool, win64: bool) {
        if win64 {
            if !has_frame {
                self.prologue(32);
            }
            self.rt_call_sym(sym, true);
            self.epilogue();
            self.rt_ret(true);
        } else {
            self.jmp_sym(sym);
        }
    }

    fn load_m8z_idx(&mut self, dst: u8, base: u8, idx: u8) {
        self.rex(0, dst, idx, base);
        self.code.extend_from_slice(&[0x0F, 0xB6]); // movzx r32, byte [base + idx]
        self.code.push(0x04 | ((dst & 7) << 3));
        self.code.push(((idx & 7) << 3) | (base & 7));
    }

    fn store_m8_idx(&mut self, base: u8, idx: u8, src: u8) {
        // Force REX if src >= 4 so SIL/DIL encode cleanly instead of AH/CH/DH/BH!
        let mut r = 0x40;
        if src >= 8 {
            r |= 4;
        }
        if idx >= 8 {
            r |= 2;
        }
        if base >= 8 {
            r |= 1;
        }
        if r != 0x40 || src >= 4 {
            self.code.push(r);
        }
        self.code.push(0x88);
        self.code.push(0x04 | ((src & 7) << 3));
        self.code.push(((idx & 7) << 3) | (base & 7));
    }

    fn load_m8z_disp(&mut self, dst: u8, base: u8, disp: i32) {
        self.rex(0, dst, 0, base);
        self.code.extend_from_slice(&[0x0F, 0xB6]);
        self.emit_modrm_disp32(dst, base, disp);
    }

    fn store_m8_disp(&mut self, base: u8, disp: i32, src: u8) {
        let mut r = 0x40;
        if src >= 8 {
            r |= 4;
        }
        if base >= 8 {
            r |= 1;
        }
        if r != 0x40 || src >= 4 {
            self.code.push(r);
        }
        self.code.push(0x88);
        self.emit_modrm_disp32(src, base, disp);
    }

    fn jmp_label(&mut self, label: usize) {
        self.code.push(0xE9);
        let disp_off = self.pos();
        self.code.extend_from_slice(&0i32.to_le_bytes());
        self.fixups.push((disp_off, label));
    }

    fn jcc_label(&mut self, cc: Cc, label: usize) {
        self.code.extend_from_slice(&[0x0F, 0x80 | (cc as u8)]);
        let disp_off = self.pos();
        self.code.extend_from_slice(&0i32.to_le_bytes());
        self.fixups.push((disp_off, label));
    }

    fn call_sym(&mut self, sym: &str) {
        self.code.push(0xE8);
        let disp_off = self.pos();
        self.code.extend_from_slice(&0i32.to_le_bytes());
        self.relocs.push(NativeReloc {
            offset: disp_off,
            kind: RelocKind::X86CallRel32,
            target: RelocTarget::Func(sym.to_owned()),
        });
    }

    fn call_r(&mut self, r: u8) {
        if r >= 8 {
            self.rex(0, 0, 0, r);
        }
        self.code.extend_from_slice(&[0xFF, 0xD0 | (r & 7)]);
    }

    fn jmp_r(&mut self, r: u8) {
        if r >= 8 {
            self.rex(0, 0, 0, r);
        }
        self.code.extend_from_slice(&[0xFF, 0xE0 | (r & 7)]);
    }

    fn nop(&mut self) {
        self.code.push(0x90);
    }

    fn lea_rip_label(&mut self, dst: u8, label: usize) {
        self.rex_w(dst, 0);
        self.code.push(0x8D);
        self.code.push(0x05 | ((dst & 7) << 3));
        let disp_off = self.pos();
        self.code.extend_from_slice(&0i32.to_le_bytes());
        self.fixups.push((disp_off, label));
    }

    fn jmp_sym(&mut self, sym: &str) {
        self.code.push(0xE9);
        let disp_off = self.pos();
        self.code.extend_from_slice(&0i32.to_le_bytes());
        self.relocs.push(NativeReloc {
            offset: disp_off,
            kind: RelocKind::X86JmpRel32,
            target: RelocTarget::Func(sym.to_owned()),
        });
    }

    fn lea_rip(&mut self, dst: u8, target: RelocTarget) {
        self.rex_w(dst, 0);
        self.code.push(0x8D);
        self.code.push(0x05 | ((dst & 7) << 3));
        let disp_off = self.pos();
        self.code.extend_from_slice(&0i32.to_le_bytes());
        self.relocs.push(NativeReloc {
            offset: disp_off,
            kind: RelocKind::X86LeaRipRel32,
            target,
        });
    }

    /// Compares the 64-bit word at `target` against `0` (`cmp qword ptr [rip + disp32], 0`).
    fn cmp_rip_imm0(&mut self, target: RelocTarget) {
        self.code.extend_from_slice(&[0x48, 0x83, 0x3D]);
        let disp_off = self.pos();
        self.code.extend_from_slice(&[0, 0, 0, 0, 0]);
        self.relocs.push(NativeReloc {
            offset: disp_off,
            kind: RelocKind::X86CmpRipRel32,
            target,
        });
    }

    fn movdqu_xmm_to_rsp(&mut self, xmm: u8, disp: i32) {
        self.code
            .extend_from_slice(&[0xF3, 0x0F, 0x7F, 0x84 | ((xmm & 7) << 3), 0x24]);
        self.code.extend_from_slice(&disp.to_le_bytes());
    }

    fn movdqu_rsp_to_xmm(&mut self, xmm: u8, disp: i32) {
        self.code
            .extend_from_slice(&[0xF3, 0x0F, 0x6F, 0x84 | ((xmm & 7) << 3), 0x24]);
        self.code.extend_from_slice(&disp.to_le_bytes());
    }

    fn cmp_m64_rsp_imm0(&mut self, disp: i32) {
        self.code.extend_from_slice(&[0x48, 0x83, 0xBC, 0x24]);
        self.code.extend_from_slice(&disp.to_le_bytes());
        self.code.push(0x00);
    }
}

pub fn emit_x86_64_program(
    program: &SsaProgram,
    os: NativeOsKind,
    as_exe: bool,
) -> Result<NativeObject, LowerError> {
    emit_x86_64_program_with_options(program, os, &CompileOptions::default(), as_exe)
}

pub fn emit_x86_64_program_with_options(
    program: &SsaProgram,
    os: NativeOsKind,
    opts: &CompileOptions,
    as_exe: bool,
) -> Result<NativeObject, LowerError> {
    let fn_lookup = NativeFuncLookup::from_program(program);
    let mut rodata = RodataPool::collect(
        program,
        &fn_lookup,
        opts.counts_mutable_cells(),
        opts.safepoints,
    );
    let mut asm = X64Asm::default();
    let mut symbols = Vec::new();
    let is_library = opts.emit.is_library();
    let emit_entry = as_exe && !is_library;
    // Runtime failures write their message and end the process (ADR 0234).
    let report_failures = emit_entry || opts.exit_on_runtime_failure;
    let metering_active = opts.limits.metering != MeteringMode::Disabled;
    let has_exact_ops = program_has_exact_ops(program);
    let has_str_ext_prims = program_has_str_ext_prims(program);
    let list_helpers = ListHelpers::of(program);
    let has_mut_ops = program_has_mut_ops(program);
    let has_exceptions = program_has_exceptions(program);
    let uncaught_msg = (emit_entry && has_exceptions && !os.is_windows())
        .then(|| rodata.push_message(UNCAUGHT_EXCEPTION_MESSAGE));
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
    let heap = HeapPlan::new(as_exe, os, opts, has_thunks || has_mut_ops);
    let oom_msg =
        (report_failures && !os.is_windows()).then(|| rodata.push_message(OUT_OF_MEMORY_MESSAGE));

    let prefix = opts.symbol_prefix.as_deref().unwrap_or("");
    let pub_sym = |name: &str| -> String {
        if emit_entry && name == "_start" {
            "__emet_user_start".to_owned()
        } else {
            format!("{prefix}{name}")
        }
    };
    let run_stack = RunStackPlan::new(program, opts, emit_entry);
    // Windows writes no message, as the executables of ADR 0167 do (ADR 0194).
    let concurrent_msg = (run_stack.owner_guard && !os.is_windows())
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

    emit_rt_helpers(
        &mut asm,
        &mut symbols,
        &rodata,
        os,
        as_exe,
        heap,
        oom_msg,
        opts,
        is_library,
        metering_active,
        has_exact_ops,
        has_str_ext_prims,
        list_helpers,
        has_mut_ops,
        program_unshares_arrays(program),
        has_exceptions,
        has_thunks,
        has_thunk_yield,
        !host_indices.is_empty(),
        cycle,
        rodata.bounce_slot.map(|(at, _)| at),
        rodata.thunk_wait,
        rodata.safepoint_state,
        rodata.safepoint_fn,
    );
    if has_thunks {
        // __mimoid_cyclic_report(cell: rdi): records ERR_CYCLIC_THUNK and its origin (ADR 0161).
        symbols.push(NativeSymbol {
            name: "__mimoid_cyclic_report".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        emit_cyclic_report_x64(&mut asm, &rodata.cyclic, os, report_failures, &user_sym);
    }

    if report_failures && !rodata.runtime_fail_msgs.is_empty() {
        symbols.push(NativeSymbol {
            name: "__mimoid_runtime_fail".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        emit_runtime_fail_report_x64(&mut asm, &rodata.runtime_fail_msgs, os);
    }

    if run_stack.bytes != 0 || run_stack.lib {
        emit_run_stack_runtime(&mut asm, &mut symbols, &run_stack);
    }
    if run_stack.exc_exit {
        symbols.push(NativeSymbol {
            name: LIB_EXC_EXIT_SYM.to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        emit_lib_exc_exit(&mut asm, os.is_windows());
    }
    if run_stack.owner_guard {
        symbols.push(NativeSymbol {
            name: CALL_OWNER_ENTER_SYM.to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        emit_call_owner_enter(&mut asm, os, concurrent_msg);
    }

    let emit_env = X64EmitEnv {
        os,
        report_failures,
        rodata: &rodata,
        fn_lookup: &fn_lookup,
        host_indices: &host_indices,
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
                emit_run_stack_switch(&mut asm, func.params.len(), &sname, exit, guard);
            } else {
                emit_lib_exit_wrapper(&mut asm, os, func.params.len(), &sname, exit, guard);
            }
        }
    }

    for (idx, func) in fn_lookup.adapter_funcs.iter().enumerate() {
        symbols.push(NativeSymbol {
            name: format!("__mimoid_adapter_{idx}"),
            offset: asm.pos(),
            is_global: false,
        });
        emit_closure_adapter(&mut asm, func, &user_sym(&func.name), os);
    }
    if !fn_lookup.bounce_adapter_funcs.is_empty() {
        for (idx, func) in fn_lookup.bounce_adapter_funcs.iter().enumerate() {
            symbols.push(NativeSymbol {
                name: format!("__mimoid_bounce_adapter_{idx}"),
                offset: asm.pos(),
                is_global: false,
            });
            emit_bounce_adapter(&mut asm, func, &user_sym(&func.name), os);
        }
        symbols.push(NativeSymbol {
            name: "__mimoid_apply_bounce".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        emit_bounce_dispatch(&mut asm, fn_lookup.bounce_adapter_funcs.len(), os);
    }

    let emit_standalone_host = emit_entry
        && !host_indices.is_empty()
        && opts.host_dispatch == HostDispatchMode::ContextTable;
    if emit_standalone_host {
        crate::check_standalone_host_effects(&host_indices)?;
    }
    if emit_standalone_host {
        symbols.push(NativeSymbol {
            name: "__mimoid_standalone_host_dispatch".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        emit_standalone_host_dispatch(&mut asm, &host_indices, os);
    }

    let mut extern_imports = Vec::new();
    let mut extern_set = SymTable::new();
    let mut push_import = |name: String| {
        if extern_set.get(&name).is_none() {
            extern_set.intern(&name);
            extern_imports.push(name);
        }
    };
    let entry_offset = if emit_entry {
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
                emit_run_stack_switch(&mut asm, 0, body, None, false);
                Some(RUN_STACK_ENTRY_SYM.to_owned())
            }
            _ => entry_sym,
        };
        let off = asm.pos();
        symbols.push(NativeSymbol {
            name: "_start".to_owned(),
            offset: off,
            is_global: true,
        });
        emit_exe_entry(
            &mut asm,
            entry_call.as_deref(),
            print_ret,
            has_exceptions,
            uncaught_msg,
            os,
            emit_standalone_host,
        );
        if os.is_windows() {
            push_import("GetStdHandle".to_owned());
            push_import("WriteFile".to_owned());
            push_import("ExitProcess".to_owned());
            push_import("VirtualAlloc".to_owned());
            push_import("VirtualFree".to_owned());
        }
        Some(off)
    } else if !as_exe {
        if os == NativeOsKind::Darwin {
            push_import("_calloc".to_owned());
            push_import("_free".to_owned());
            if has_thunk_yield && opts.concurrency != ConcurrencyMode::MultiThread {
                push_import("_mmap".to_owned());
                push_import("_munmap".to_owned());
            }
        } else if os.is_windows() {
            push_import("calloc".to_owned());
            push_import("free".to_owned());
            if cycle.is_some()
                || (has_thunk_yield && opts.concurrency != ConcurrencyMode::MultiThread)
            {
                push_import("VirtualAlloc".to_owned());
                push_import("VirtualFree".to_owned());
            }
        }
        None
    } else {
        if os.is_windows() {
            push_import("VirtualAlloc".to_owned());
            push_import("VirtualFree".to_owned());
        } else if os == NativeOsKind::Darwin
            && has_thunk_yield
            && opts.concurrency != ConcurrencyMode::MultiThread
        {
            push_import("_mmap".to_owned());
            push_import("_munmap".to_owned());
        }
        None
    };

    if run_stack.mt && run_stack.bytes != 0 {
        for name in RUN_STACK_MT_IMPORTS {
            push_import(name.to_owned());
        }
    }
    if run_stack.owner_guard {
        let tid = if os.is_windows() {
            "GetCurrentThreadId"
        } else {
            "pthread_self"
        };
        push_import(tid.to_owned());
        push_import("abort".to_owned());
    }

    if opts.host_dispatch == HostDispatchMode::DirectExtern {
        for func in &program.funcs {
            for bb in &func.blocks {
                for inst in &bb.insts {
                    if let SsaInst::HostCall { op, .. } = inst {
                        push_import(format!("__mimoid_host_{op}"));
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
fn emit_rt_helpers(
    asm: &mut X64Asm,
    symbols: &mut Vec<NativeSymbol>,
    rodata: &RodataPool,
    os: NativeOsKind,
    as_exe: bool,
    heap: HeapPlan,
    oom_msg: Option<(usize, usize)>,
    opts: &CompileOptions,
    is_library: bool,
    metering_active: bool,
    has_exact_ops: bool,
    has_str_ext_prims: bool,
    list_helpers: ListHelpers,
    has_mut_ops: bool,
    unshares_arrays: bool,
    has_exceptions: bool,
    has_thunks: bool,
    has_thunk_yield: bool,
    has_host_calls: bool,
    cycle: Option<(usize, CycleSettings)>,
    bounce_slot: Option<usize>,
    thunk_wait: Option<usize>,
    safepoint_state: Option<usize>,
    safepoint_fn: Option<usize>,
) {
    let is_mt = opts.concurrency == ConcurrencyMode::MultiThread;
    let is_win = os.is_windows();
    let has_spans = if as_exe {
        heap != HeapPlan::Never
    } else {
        matches!(os, NativeOsKind::LinuxGnu | NativeOsKind::LinuxMusl)
    };
    let short_headers = heap.has_short_headers();
    // Executables record where each arena ends, for `__mimoid_is_string`.
    let arena_hdr = if as_exe { 32 } else { 16 };
    let prefix = opts.symbol_prefix.as_deref().unwrap_or("");
    let push_rt = |symbols: &mut Vec<NativeSymbol>, internal_name: &str, offset: usize| {
        if is_library && prefix.is_empty() {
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
            if is_library {
                symbols.push(NativeSymbol {
                    name: format!("{prefix}{internal_name}"),
                    offset,
                    is_global: true,
                });
            }
        }
    };

    // 1. __mimoid_alloc(size: rdi) -> rax, and __mimoid_alloc_uninit(size: rdi) -> rax
    if has_spans {
        // Both share the code for blocks above 256 bytes, which clears the requested bytes. The
        // second one asks it to clear 0 bytes.
        let above_256 = asm.new_label();
        for (sym_name, zero_on_freelist) in
            [("__mimoid_alloc", true), ("__mimoid_alloc_uninit", false)]
        {
            push_rt(symbols, sym_name, asm.pos());
            asm.rt_enter(is_win);
            let too_big = asm.new_label();
            asm.add_ri32(RDI, 7);
            asm.jcc_label(Cc::B, too_big); // size + 7 wrapped around
            asm.and_ri8(RDI, -8);
            if short_headers {
                emit_exe_small_alloc_x64(asm, os, heap == HeapPlan::Switch, zero_on_freelist);
            }

            // Compute R10 = charge_bytes (block_size or mapped_bytes), R11 = bin_idx (0..8, 8 = mmap)
            let bin_done = asm.new_label();
            if !short_headers {
                asm.cmp_ri32(RDI, 16);
                let size_ge_16 = asm.new_label();
                asm.jcc_label(Cc::Ae, size_ge_16);
                asm.mov_ri64(RDI, 16);
                asm.bind(size_ge_16);
                let large_calc = asm.new_label();
                asm.cmp_ri32(RDI, 256);
                asm.jcc_label(Cc::A, large_calc);
                for (idx, &bsz) in NATIVE_FREELIST_BIN_SIZES.iter().enumerate() {
                    if idx == NATIVE_FREELIST_BIN_SIZES.len() - 1 {
                        asm.mov_ri64(R10, bsz as i64);
                        asm.mov_ri64(R11, idx as i64);
                        asm.jmp_label(bin_done);
                    } else {
                        let next_bin = asm.new_label();
                        asm.cmp_ri32(RDI, bsz as i32);
                        asm.jcc_label(Cc::A, next_bin);
                        asm.mov_ri64(R10, bsz as i64);
                        asm.mov_ri64(R11, idx as i64);
                        asm.jmp_label(bin_done);
                        asm.bind(next_bin);
                    }
                }
                asm.bind(large_calc);
            }
            let big_calc = asm.new_label();
            asm.cmp_ri32(RDI, SPAN_MAX_BLOCK as i32);
            asm.jcc_label(Cc::A, big_calc);
            // class = (e - 8) * 4 + sub, size = (sub + 5) << (e - 2), e = floor(log2(size - 1))
            asm.mov_rr(R10, RDI);
            asm.sub_ri32(R10, 1);
            asm.bsr_rr(RCX, R10);
            asm.sub_ri32(RCX, 2);
            asm.shr_cl(R10); // 4 + sub
            asm.mov_rr(R11, RCX);
            asm.shl_ri(R11, 2);
            asm.add_rr(R11, R10);
            asm.sub_ri32(R11, 12); // 16 + class
            asm.add_ri32(R10, 1);
            asm.shl_cl(R10);
            asm.jmp_label(bin_done);
            asm.bind(big_calc);
            asm.mov_rr(R10, RDI);
            asm.add_ri32(R10, 32 + 4095);
            asm.shr_ri(R10, 12);
            asm.shl_ri(R10, 12);
            // The mapped size wraps around for a size near 2^64. Ask for a size that cannot be
            // mapped, which fails like any other block that does not fit.
            let fits = asm.new_label();
            asm.cmp_rr(R10, RDI);
            asm.jcc_label(Cc::Ae, fits);
            asm.bind(too_big);
            asm.mov_ri64(R10, i64::MIN);
            asm.bind(fits);
            asm.mov_ri64(R11, 8);
            asm.bind(bin_done);

            if metering_active {
                emit_ensure_limits_x64(asm, opts);
                asm.load_m64(R9, R8, DATA_OFF_ERR as i32);
                let alloc_fail = asm.new_label();
                asm.test_rr(R9, R9);
                asm.jcc_label(Cc::Ne, alloc_fail);
                asm.load_m64(R9, R8, DATA_OFF_HEAP_LIMIT as i32);
                let no_limit = asm.new_label();
                asm.test_rr(R9, R9);
                asm.jcc_label(Cc::E, no_limit);
                asm.load_m64(RCX, R8, DATA_OFF_HEAP_USED as i32);
                asm.add_rr(RCX, R10);
                asm.cmp_rr(RCX, R9);
                let within_limit = asm.new_label();
                asm.jcc_label(Cc::Be, within_limit);
                asm.mov_ri64(R9, NATIVE_ERR_HEAP_LIMIT as i64);
                asm.store_m64(R8, DATA_OFF_ERR as i32, R9);
                asm.bind(alloc_fail);
                if opts.limits.trap_mode == TrapMode::WasmTrap {
                    asm.ud2();
                } else {
                    asm.mov_ri64(RAX, 0);
                    asm.rt_ret(is_win);
                }
                asm.bind(within_limit);
                asm.bind(no_limit);
            }

            asm.rt_prologue(32, is_win);
            asm.store_m64(RBP, -8, R10); // save charge_bytes
            asm.store_m64(RBP, -16, R11); // save bin_idx

            let try_bump = asm.new_label();
            let alloc_arena = asm.new_label();
            let finish_alloc = asm.new_label();
            let mmap_fail = asm.new_label();

            let above_256_here = if zero_on_freelist {
                above_256
            } else {
                asm.new_label()
            };
            asm.cmp_ri32(R11, 8);
            asm.jcc_label(Cc::Ae, above_256_here);
            if !short_headers {
                if is_mt {
                    emit_heap_lock_x64(asm);
                }

                // Small/medium block (aligned <= 256): check freelist bin
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.mov_rr(RCX, R11);
                asm.shl_ri(RCX, 3);
                asm.add_rr(RCX, R8);
                asm.load_m64(RAX, RCX, DATA_OFF_FREELIST_BINS as i32);
                asm.test_rr(RAX, RAX);
                asm.jcc_label(Cc::E, try_bump);
                // Freelist hit: pop (and zero payload only when zero_on_freelist)
                asm.load_m64(RDX, RAX, 0);
                asm.store_m64(RCX, DATA_OFF_FREELIST_BINS as i32, RDX);
                if zero_on_freelist {
                    asm.mov_ri64(RCX, 0);
                    asm.mov_ri64(RDX, 0);
                    let zero_loop = asm.new_label();
                    asm.bind(zero_loop);
                    asm.mov_rr(R11, RAX);
                    asm.add_rr(R11, RCX);
                    asm.store_m64(R11, 0, RDX);
                    asm.add_ri32(RCX, 8);
                    asm.cmp_rr(RCX, R10);
                    asm.jcc_label(Cc::B, zero_loop);
                }
                asm.jmp_label(finish_alloc);

                // Bump from current arena
                asm.bind(try_bump);
                asm.load_m64(RCX, R8, DATA_OFF_HEAP_CUR as i32);
                asm.test_rr(RCX, RCX);
                asm.jcc_label(Cc::E, alloc_arena);
                asm.mov_rr(RDX, R10);
                asm.add_ri32(RDX, 16); // total = 16 + block_size
                asm.add_rr(RDX, RCX);
                asm.load_m64(R9, R8, DATA_OFF_HEAP_END as i32);
                asm.cmp_rr(RDX, R9);
                asm.jcc_label(Cc::A, alloc_arena);
                asm.store_m64(R8, DATA_OFF_HEAP_CUR as i32, RDX);
                asm.store_m64(RCX, 0, R10);
                asm.mov_ri64(RDX, NATIVE_ALLOC_COOKIE as i64);
                asm.store_m64(RCX, 8, RDX);
                asm.mov_rr(RAX, RCX);
                asm.add_ri32(RAX, 16);
                asm.jmp_label(finish_alloc);

                // Allocate new 16 MiB arena
                asm.bind(alloc_arena);
                asm.mov_ri64(RSI, NATIVE_ARENA_BYTES as i64);
                emit_os_map_x64(asm, os, mmap_fail);

                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(RCX, R8, DATA_OFF_ARENA_HEAD as i32);
                if as_exe {
                    emit_end_arena_x64(asm);
                }
                asm.store_m64(RAX, 0, RCX); // prev_arena
                asm.mov_ri64(RCX, NATIVE_ARENA_BYTES as i64);
                asm.store_m64(RAX, 8, RCX); // arena_bytes
                asm.store_m64(R8, DATA_OFF_ARENA_HEAD as i32, RAX);
                asm.load_m64(RDX, R8, DATA_OFF_HEAP_BASE as i32);
                let skip_set_base = asm.new_label();
                asm.test_rr(RDX, RDX);
                asm.jcc_label(Cc::Ne, skip_set_base);
                asm.store_m64(R8, DATA_OFF_HEAP_BASE as i32, RAX);
                asm.bind(skip_set_base);
                asm.mov_rr(RDX, RAX);
                asm.add_rr(RDX, RCX);
                asm.store_m64(R8, DATA_OFF_HEAP_END as i32, RDX);
                asm.load_m64(R10, RBP, -8); // block_size
                asm.mov_rr(RCX, RAX);
                asm.add_ri32(RCX, arena_hdr); // block_base
                asm.mov_rr(RDX, R10);
                asm.add_ri32(RDX, 16);
                asm.add_rr(RDX, RCX);
                asm.store_m64(R8, DATA_OFF_HEAP_CUR as i32, RDX);
                asm.store_m64(RCX, 0, R10);
                asm.mov_ri64(RDX, NATIVE_ALLOC_COOKIE as i64);
                asm.store_m64(RCX, 8, RDX);
                asm.mov_rr(RAX, RCX);
                asm.add_ri32(RAX, 16);
                asm.jmp_label(finish_alloc);
            }

            let span_alloc = asm.new_label();
            let large_fail = asm.new_label();
            if zero_on_freelist {
                // Block above SPAN_MAX_BLOCK: a mapping of its own, linked for `__mimoid_reset_heap`
                asm.bind(above_256);
                asm.jcc_label(Cc::Ne, span_alloc);
                asm.mov_rr(RSI, R10);
                emit_os_map_x64(asm, os, large_fail);
                asm.load_m64(R10, RBP, -8); // mapped_bytes
                asm.store_m64(RAX, 16, R10);
                asm.mov_ri64(RCX, NATIVE_ALLOC_COOKIE_MMAP as i64);
                asm.store_m64(RAX, 24, RCX);
                if is_mt {
                    asm.mov_rr(RDX, RAX);
                    emit_heap_lock_x64(asm);
                    asm.mov_rr(RAX, RDX);
                } else {
                    asm.lea_rip(R8, RelocTarget::Data(0));
                }
                emit_link_x64(asm, RAX, 0, 8, DATA_OFF_BIG_HEAD);
                asm.add_ri32(RAX, 32);
            }

            asm.bind(finish_alloc);
            asm.load_m64(R9, R8, DATA_OFF_HEAP_USED as i32);
            asm.add_rr(R9, R10);
            asm.store_m64(R8, DATA_OFF_HEAP_USED as i32, R9);
            if has_thunks || has_mut_ops {
                emit_update_heap_bounds_x64(asm);
            }
            if is_mt {
                emit_heap_unlock_x64(asm);
            }
            asm.epilogue();
            asm.rt_ret(is_win);

            if zero_on_freelist {
                asm.bind(span_alloc);
                if is_mt {
                    emit_heap_lock_x64(asm);
                }
                emit_span_alloc_x64(asm, os, is_mt, has_thunks || has_mut_ops, mmap_fail);

                asm.bind(large_fail);
                if is_mt {
                    emit_heap_lock_x64(asm);
                }
            }
            asm.bind(mmap_fail);
            if oom_msg.is_some() {
                asm.jmp_sym(OUT_OF_MEMORY_SYM);
            } else {
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.mov_ri64(R9, NATIVE_ERR_HEAP_LIMIT as i64);
                asm.store_m64(R8, DATA_OFF_ERR as i32, R9);
                if is_mt {
                    emit_heap_unlock_x64(asm);
                }
                if opts.limits.trap_mode == TrapMode::WasmTrap {
                    asm.ud2();
                }
                asm.mov_ri64(RAX, 0);
                asm.epilogue();
                asm.rt_ret(is_win);
            }
            if !zero_on_freelist {
                asm.bind(above_256_here);
                asm.mov_ri64(RDI, 0); // keeps the flags
                asm.jmp_label(above_256);
            }
        }
    } else {
        let alloc_pos = asm.pos();
        push_rt(symbols, "__mimoid_alloc", alloc_pos);
        push_rt(symbols, "__mimoid_alloc_uninit", alloc_pos);
        asm.rt_enter(is_win);
        if is_library {
            // The sums below wrap around for a size near 2^64.
            let fits = asm.new_label();
            asm.test_rr(RDI, RDI);
            asm.jcc_label(Cc::Ge, fits);
            asm.mov_ri64(RDI, i64::MIN);
            asm.bind(fits);
        }
        asm.add_ri32(RDI, 7);
        asm.shr_ri(RDI, 3);
        asm.shl_ri(RDI, 3);
        if metering_active {
            emit_ensure_limits_x64(asm, opts);
            asm.load_m64(R9, R8, DATA_OFF_ERR as i32);
            let alloc_fail = asm.new_label();
            asm.test_rr(R9, R9);
            asm.jcc_label(Cc::Ne, alloc_fail);
            asm.load_m64(R9, R8, DATA_OFF_HEAP_LIMIT as i32);
            let no_limit = asm.new_label();
            asm.test_rr(R9, R9);
            asm.jcc_label(Cc::E, no_limit);
            asm.load_m64(R10, R8, DATA_OFF_HEAP_USED as i32);
            asm.add_rr(R10, RDI);
            asm.cmp_rr(R10, R9);
            let within_limit = asm.new_label();
            asm.jcc_label(Cc::B, within_limit);
            asm.jcc_label(Cc::E, within_limit);
            asm.mov_ri64(R9, NATIVE_ERR_HEAP_LIMIT as i64);
            asm.store_m64(R8, DATA_OFF_ERR as i32, R9);
            asm.bind(alloc_fail);
            if opts.limits.trap_mode == TrapMode::WasmTrap {
                asm.ud2();
            } else {
                asm.mov_ri64(RAX, 0);
                asm.rt_ret(is_win);
            }
            asm.bind(within_limit);
            if !is_library {
                asm.store_m64(R8, DATA_OFF_HEAP_USED as i32, R10);
            }
            asm.bind(no_limit);
        }
        if !as_exe {
            if is_library {
                asm.rt_prologue(16, is_win);
                asm.store_m64(RBP, -8, RBX);
                asm.mov_rr(RBX, RDI);
                asm.mov_rr(RSI, RDI);
                asm.add_ri32(RSI, 16);
                asm.mov_ri64(RDI, 1);
                asm.rt_call_sym("calloc", is_win);
                let alloc_null = asm.new_label();
                asm.test_rr(RAX, RAX);
                asm.jcc_label(Cc::E, alloc_null);
                asm.store_m64(RAX, 0, RBX);
                asm.mov_ri64(RCX, NATIVE_ALLOC_COOKIE as i64);
                asm.store_m64(RAX, 8, RCX);
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(R9, R8, DATA_OFF_HEAP_USED as i32);
                asm.add_rr(R9, RBX);
                asm.store_m64(R8, DATA_OFF_HEAP_USED as i32, R9);
                asm.add_ri32(RAX, 16);
                if has_thunks || has_mut_ops {
                    emit_update_heap_bounds_x64(asm);
                }
                asm.bind(alloc_null);
                asm.load_m64(RBX, RBP, -8);
                asm.epilogue();
                asm.rt_ret(is_win);
            } else if has_thunks || has_mut_ops {
                asm.rt_prologue(16, is_win);
                asm.mov_rr(RSI, RDI);
                asm.mov_ri64(RDI, 1);
                asm.rt_call_sym("calloc", is_win);
                emit_update_heap_bounds_x64(asm);
                asm.epilogue();
                asm.rt_ret(is_win);
            } else {
                asm.mov_rr(RSI, RDI);
                asm.mov_ri64(RDI, 1);
                asm.rt_jmp_sym("calloc", false, is_win);
            }
        } else {
            asm.rt_prologue(32, is_win);
            asm.store_m64(RBP, -8, RDI); // save size
            asm.lea_rip(R8, RelocTarget::Data(0));
            asm.load_m64(RAX, R8, 8); // heap_cur
            asm.load_m64(RCX, R8, 16); // heap_end
            let slow = asm.new_label();
            asm.test_rr(RAX, RAX);
            asm.jcc_label(Cc::E, slow);
            asm.mov_rr(RDX, RAX);
            asm.add_rr(RDX, RDI);
            asm.cmp_rr(RDX, RCX);
            asm.jcc_label(Cc::A, slow);
            asm.store_m64(R8, 8, RDX);
            if is_library {
                asm.load_m64(R9, R8, DATA_OFF_HEAP_USED as i32);
                asm.add_rr(R9, RDI);
                asm.store_m64(R8, DATA_OFF_HEAP_USED as i32, R9);
            }
            if has_thunks || has_mut_ops {
                emit_update_heap_bounds_x64(asm);
            }
            asm.epilogue();
            asm.rt_ret(is_win);

            asm.bind(slow);
            let overflow = asm.new_label();
            asm.mov_rr(RSI, RDI);
            asm.add_ri32(RSI, 32);
            asm.cmp_rr(RSI, RDI);
            asm.jcc_label(Cc::B, overflow);
            asm.mov_ri64(RCX, 16 * 1024 * 1024);
            asm.cmp_rr(RSI, RCX);
            let size_ok = asm.new_label();
            asm.jcc_label(Cc::A, size_ok);
            asm.mov_rr(RSI, RCX);
            asm.bind(size_ok);
            asm.store_m64(RBP, -16, RSI); // save chunk
            asm.mov_ri64(RCX, 0);
            asm.mov_rr(RDX, RSI);
            asm.mov_ri64(R8, 0x3000); // MEM_COMMIT | MEM_RESERVE
            asm.mov_ri64(R9, 0x04); // PAGE_READWRITE
            asm.call_sym("VirtualAlloc");
            // `VirtualAlloc` returns 0 without the memory.
            asm.test_rr(RAX, RAX);
            asm.jcc_label(Cc::E, overflow);

            asm.lea_rip(R8, RelocTarget::Data(0));
            asm.load_m64(R10, R8, DATA_OFF_ARENA_HEAD as i32); // old_head
            let no_old_head = asm.new_label();
            asm.test_rr(R10, R10);
            asm.jcc_label(Cc::E, no_old_head);
            asm.load_m64(R11, R8, DATA_OFF_HEAP_CUR as i32);
            asm.store_m64(R10, 16, R11); // [old_head + 16] = used_end
            asm.bind(no_old_head);

            asm.load_m64(RCX, RBP, -8); // size
            asm.load_m64(RDX, RBP, -16); // chunk
            asm.store_m64(RAX, 0, R10); // [new_arena + 0] = prev_arena
            asm.store_m64(RAX, 8, RDX); // [new_arena + 8] = arena_bytes
            asm.mov_ri64(R11, 0);
            asm.store_m64(RAX, 16, R11); // [new_arena + 16] = used_end
            asm.store_m64(RAX, 24, R11); // [new_arena + 24] = reserved

            asm.store_m64(R8, DATA_OFF_ARENA_HEAD as i32, RAX);
            asm.load_m64(R9, R8, DATA_OFF_HEAP_BASE as i32);
            let has_base = asm.new_label();
            asm.test_rr(R9, R9);
            asm.jcc_label(Cc::Ne, has_base);
            asm.store_m64(R8, DATA_OFF_HEAP_BASE as i32, RAX);
            asm.bind(has_base);

            asm.mov_rr(R9, RAX);
            asm.add_rr(R9, RDX);
            asm.store_m64(R8, DATA_OFF_HEAP_END as i32, R9);
            asm.add_ri32(RAX, 32); // returned ptr = new_arena + 32
            asm.mov_rr(R9, RAX);
            asm.add_rr(R9, RCX);
            asm.store_m64(R8, DATA_OFF_HEAP_CUR as i32, R9);
            if is_library {
                asm.load_m64(R9, R8, DATA_OFF_HEAP_USED as i32);
                asm.add_rr(R9, RCX);
                asm.store_m64(R8, DATA_OFF_HEAP_USED as i32, R9);
            }
            if has_thunks || has_mut_ops {
                emit_update_heap_bounds_x64(asm);
            }
            asm.epilogue();
            asm.rt_ret(is_win);

            asm.bind(overflow);
            asm.mov_ri64(RAX, 0);
            asm.epilogue();
            asm.rt_ret(is_win);
        }
    }

    if let Some((off, len)) = oom_msg {
        symbols.push(NativeSymbol {
            name: OUT_OF_MEMORY_SYM.to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.lea_rip(R8, RelocTarget::Data(0));
        asm.mov_ri64(R9, NATIVE_ERR_HEAP_LIMIT as i64);
        asm.store_m64(R8, DATA_OFF_ERR as i32, R9);
        asm.lea_rip(RSI, RelocTarget::Rodata(off));
        asm.mov_ri64(RDX, len as i64);
        emit_runtime_error_exit_x64(asm, os);
    }

    // 2. __mimoid_is_string(val: rdi) -> rax (1 or 0)
    symbols.push(NativeSymbol {
        name: "__mimoid_is_string".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    let not_str = asm.new_label();
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::E, not_str);
    asm.mov_rr(RAX, RDI);
    asm.mov_ri64(RCX, 7);
    asm.and_rr(RAX, RCX);
    asm.jcc_label(Cc::Ne, not_str);

    let check_tag = asm.new_label();
    if !rodata.bytes.is_empty() {
        asm.lea_rip(RAX, RelocTarget::Rodata(0));
        asm.mov_ri64(RCX, rodata.bytes.len().saturating_sub(12) as i64);
        asm.add_rr(RCX, RAX);
        let try_heap = asm.new_label();
        asm.cmp_rr(RDI, RAX);
        asm.jcc_label(Cc::B, try_heap);
        asm.cmp_rr(RDI, RCX);
        asm.jcc_label(Cc::A, try_heap);
        asm.jmp_label(check_tag);
        asm.bind(try_heap);
    }
    if as_exe {
        asm.lea_rip(R8, RelocTarget::Data(0));
        asm.load_m64(R9, R8, DATA_OFF_ARENA_HEAD as i32); // head
        asm.mov_rr(R10, R9); // cur = head
        let arena_loop = asm.new_label();
        let arenas_done = asm.new_label();
        let arena_next = asm.new_label();
        let use_used_end = asm.new_label();
        let have_end = asm.new_label();
        asm.bind(arena_loop);
        asm.test_rr(R10, R10);
        asm.jcc_label(Cc::E, arenas_done);
        // start = cur + 32
        asm.mov_rr(RAX, R10);
        asm.add_ri32(RAX, 32);
        // end = (cur == head) ? DATA_OFF_HEAP_CUR : [cur + 16]
        asm.cmp_rr(R10, R9);
        asm.jcc_label(Cc::Ne, use_used_end);
        asm.load_m64(RCX, R8, DATA_OFF_HEAP_CUR as i32);
        asm.jmp_label(have_end);
        asm.bind(use_used_end);
        asm.load_m64(RCX, R10, 16);
        asm.bind(have_end);
        // end >= start && (end - start) >= 16 && val >= start && (val - start) <= (end - start - 16)
        asm.cmp_rr(RCX, RAX);
        asm.jcc_label(Cc::B, arena_next);
        asm.sub_rr(RCX, RAX);
        asm.mov_ri64(RDX, 16);
        asm.cmp_rr(RCX, RDX);
        asm.jcc_label(Cc::B, arena_next);
        asm.cmp_rr(RDI, RAX);
        asm.jcc_label(Cc::B, arena_next);
        asm.sub_rr(RCX, RDX);
        asm.mov_rr(R11, RDI);
        asm.sub_rr(R11, RAX);
        asm.cmp_rr(R11, RCX);
        asm.jcc_label(Cc::Be, check_tag);
        asm.bind(arena_next);
        asm.load_m64(R10, R10, 0); // cur = [cur + 0]
        asm.jmp_label(arena_loop);
        asm.bind(arenas_done);
        if has_spans {
            // A block of a span: in the part that was handed out once, with the mark in its header.
            let span_loop = asm.new_label();
            let span_next = asm.new_label();
            let spans_done = asm.new_label();
            asm.load_m64(R10, R8, DATA_OFF_SPAN_ALL as i32);
            asm.bind(span_loop);
            asm.test_rr(R10, R10);
            asm.jcc_label(Cc::E, spans_done);
            asm.mov_rr(RAX, R10);
            asm.add_ri32(RAX, SPAN_HDR as i32 + 16);
            asm.cmp_rr(RDI, RAX);
            asm.jcc_label(Cc::B, span_next);
            asm.load_m64(RAX, R10, SP_DIRTY as i32);
            asm.cmp_rr(RDI, RAX);
            asm.jcc_label(Cc::Ae, span_next);
            asm.load_m64(RAX, RDI, -8);
            asm.mov_ri64(RCX, NATIVE_ALLOC_COOKIE_SPAN as i64);
            asm.cmp_rr(RAX, RCX);
            asm.jcc_label(Cc::E, check_tag);
            asm.jmp_label(not_str);
            asm.bind(span_next);
            asm.load_m64(R10, R10, SP_ALL_NEXT as i32);
            asm.jmp_label(span_loop);

            // A block with a mapping of its own.
            asm.bind(spans_done);
            let big_loop = asm.new_label();
            asm.load_m64(R10, R8, DATA_OFF_BIG_HEAD as i32);
            asm.bind(big_loop);
            asm.test_rr(R10, R10);
            asm.jcc_label(Cc::E, not_str);
            asm.mov_rr(RAX, R10);
            asm.add_ri32(RAX, 32);
            asm.cmp_rr(RDI, RAX);
            asm.jcc_label(Cc::E, check_tag);
            asm.load_m64(R10, R10, 0);
            asm.jmp_label(big_loop);
        } else {
            asm.jmp_label(not_str);
        }
    } else {
        asm.mov_ri64(RAX, 0x10000);
        asm.cmp_rr(RDI, RAX);
        asm.jcc_label(Cc::L, not_str);
    }
    asm.bind(check_tag);
    asm.load_m32z_to_64(RAX, RDI, 4);
    asm.mov_ri64(RCX, i64::from(TAG_STRING));
    asm.cmp_rr(RAX, RCX);
    asm.setcc_rax(Cc::E);
    asm.rt_ret(is_win);
    asm.bind(not_str);
    asm.mov_ri64(RAX, 0);
    asm.rt_ret(is_win);

    if let Some((state, settings)) = cycle {
        symbols.push(NativeSymbol {
            name: CYCLE_NEW_SYM.to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        cycles::emit_routine(asm, &new_candidate_routine(&settings), state, is_win);
        if settings.refs && has_mut_ops {
            push_rt(symbols, CYCLE_UNLINK_SYM, asm.pos());
            cycles::emit_routine(asm, &unlink_candidate_routine(), state, is_win);
        }
        push_rt(symbols, CYCLE_COLLECT_SYM, asm.pos());
        cycles::emit_routine(
            asm,
            &collect_routine(&settings, CellRange::NATIVE),
            state,
            is_win,
        );
        if settings.check {
            push_rt(symbols, CYCLE_STATE_SYM, asm.pos());
            asm.lea_rip(RAX, RelocTarget::Data(state));
            asm.ret();
        }
    } else if is_library && opts.reclaims_cycles() {
        // No candidate, no cycle: the public function has nothing to do.
        push_rt(symbols, CYCLE_COLLECT_SYM, asm.pos());
        asm.ret();
    }

    // 3. __mimoid_drop_reuse(src: rdi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_drop_reuse".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    let ret_zero = asm.new_label();
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::E, ret_zero);
    if is_mt {
        let reuse_cas = asm.new_label();
        asm.load_m32z_to_64(RAX, RDI, 0);
        asm.bind(reuse_cas);
        asm.cmp_ri32(RAX, 1);
        let not_one = asm.new_label();
        asm.jcc_label(Cc::Ne, not_one);
        asm.mov_rr(RAX, RDI);
        asm.rt_ret(is_win);
        asm.bind(not_one);
        asm.cmp_ri32(RAX, 0);
        asm.jcc_label(Cc::Le, ret_zero);
        asm.cmp_ri32(RAX, i32::MAX);
        asm.jcc_label(Cc::E, ret_zero);
        asm.mov_rr(RCX, RAX);
        asm.sub_ri32(RCX, 1);
        asm.lock_cmpxchg_m32(RDI, 0, RCX);
        asm.jcc_label(Cc::Ne, reuse_cas);
        asm.bind(ret_zero);
        asm.mov_ri64(RAX, 0);
        asm.rt_ret(is_win);
    } else {
        asm.load_m32z_to_64(RAX, RDI, 0);
        asm.cmp_ri32(RAX, 1);
        let not_one = asm.new_label();
        asm.jcc_label(Cc::Ne, not_one);
        asm.mov_rr(RAX, RDI);
        asm.rt_ret(is_win);
        asm.bind(not_one);
        asm.cmp_ri32(RAX, i32::MAX);
        asm.jcc_label(Cc::E, ret_zero);
        asm.sub_ri32(RAX, 1);
        asm.store_m32(RDI, 0, RAX);
        asm.bind(ret_zero);
        asm.mov_ri64(RAX, 0);
        asm.rt_ret(is_win);
    }

    // 3b. __mimoid_dup(src: rdi)
    push_rt(symbols, "__mimoid_dup", asm.pos());
    asm.rt_enter(is_win);
    let dup_done = asm.new_label();
    asm.cmp_ri32(RDI, 0xFFF);
    asm.jcc_label(Cc::Le, dup_done);
    asm.mov_rr(RAX, RDI);
    asm.mov_ri64(RCX, 7);
    asm.and_rr(RAX, RCX);
    asm.jcc_label(Cc::Ne, dup_done);
    if is_mt {
        let dup_cas = asm.new_label();
        asm.load_m32s_to_64(RAX, RDI, 0);
        asm.bind(dup_cas);
        asm.cmp_ri32(RAX, 0);
        asm.jcc_label(Cc::Le, dup_done);
        asm.cmp_ri32(RAX, i32::MAX);
        asm.jcc_label(Cc::E, dup_done);
        asm.mov_rr(RCX, RAX);
        asm.add_ri32(RCX, 1);
        asm.lock_cmpxchg_m32(RDI, 0, RCX);
        asm.jcc_label(Cc::Ne, dup_cas);
        asm.bind(dup_done);
        asm.rt_ret(is_win);
    } else {
        asm.load_m32s_to_64(RAX, RDI, 0);
        asm.cmp_ri32(RAX, 0);
        // The count of a candidate is negative (ADR 0209).
        let skip = if cycle.is_some() { Cc::E } else { Cc::Le };
        asm.jcc_label(skip, dup_done);
        asm.cmp_ri32(RAX, i32::MAX);
        asm.jcc_label(Cc::E, dup_done);
        asm.add_ri32(RAX, 1);
        asm.store_m32(RDI, 0, RAX);
        asm.bind(dup_done);
        asm.rt_ret(is_win);
    }

    // 3c. __mimoid_drop(src: rdi)
    push_rt(symbols, "__mimoid_drop", asm.pos());
    asm.rt_enter(is_win);
    let drop_done = asm.new_label();
    let candidate = cycle.map(|(_, settings)| (asm.new_label(), settings));
    asm.cmp_ri32(RDI, 0xFFF);
    asm.jcc_label(Cc::Le, drop_done);
    asm.mov_rr(RAX, RDI);
    asm.mov_ri64(RCX, 7);
    asm.and_rr(RAX, RCX);
    asm.jcc_label(Cc::Ne, drop_done);
    if is_mt {
        let drop_cas = asm.new_label();
        asm.load_m32s_to_64(RAX, RDI, 0);
        asm.bind(drop_cas);
        asm.cmp_ri32(RAX, 0);
        asm.jcc_label(Cc::Le, drop_done);
        asm.cmp_ri32(RAX, i32::MAX);
        asm.jcc_label(Cc::E, drop_done);
        asm.mov_rr(RCX, RAX);
        asm.sub_ri32(RCX, 1);
        asm.lock_cmpxchg_m32(RDI, 0, RCX);
        asm.jcc_label(Cc::Ne, drop_cas);
        // Only the unique thread whose CAS observed old rc == 1 proceeds to free.
        asm.cmp_ri32(RAX, 1);
        asm.jcc_label(Cc::Ne, drop_done);
    } else {
        asm.load_m32s_to_64(RAX, RDI, 0);
        asm.cmp_ri32(RAX, 0);
        asm.jcc_label(Cc::Le, candidate.map_or(drop_done, |(l, _)| l));
        asm.cmp_ri32(RAX, i32::MAX);
        asm.jcc_label(Cc::E, drop_done);
        asm.sub_ri32(RAX, 1);
        asm.store_m32(RDI, 0, RAX);
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::Ne, drop_done);
    }

    if heap == HeapPlan::Switch {
        // Before the switch a dead cell keeps its children and its memory (ADR 0239).
        asm.lea_rip(RAX, RelocTarget::Data(0));
        asm.load_m64(RAX, RAX, DATA_OFF_EXE_LATE as i32);
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, drop_done);
    }
    let reclaim = asm.new_label();
    asm.bind(reclaim);
    if heap != HeapPlan::Never {
        emit_drop_reclaim_x64(
            asm,
            is_mt,
            has_mut_ops,
            is_win,
            cycle.map(|(_, settings)| settings),
        );
        let free_cell_body = if is_win {
            let lbl = asm.new_label();
            asm.jmp_label(lbl);
            Some(lbl)
        } else {
            None
        };
        symbols.push(NativeSymbol {
            name: "__mimoid_free_cell".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        if let Some(lbl) = free_cell_body {
            asm.rt_enter(true);
            asm.bind(lbl);
        }
        if has_spans {
            if heap == HeapPlan::Switch {
                // The memory of the first arena never comes back.
                asm.lea_rip(RCX, RelocTarget::Data(0));
                asm.load_m64(RCX, RCX, DATA_OFF_EXE_FIRST as i32);
                asm.mov_rr(RAX, RDI);
                asm.sub_rr(RAX, RCX);
                asm.shr_ri(RAX, EXE_FIRST_ARENA_LOG2 as u8);
                asm.jcc_label(Cc::E, drop_done);
            }
            asm.mov_rr(RCX, RDI);
            asm.sub_ri32(RCX, 16);
            asm.load_m64(RAX, RCX, 8);
            let check_mmap_cookie = asm.new_label();
            if short_headers {
                // The 8-byte header holds the size, and the mark of a larger block is above it.
                asm.cmp_ri32(RAX, EXE_SMALL_MAX as i32);
                asm.jcc_label(Cc::A, check_mmap_cookie);
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.add_rr(R8, RAX);
                asm.load_m64(RDX, R8, DATA_OFF_EXE_BINS as i32);
                asm.store_m64(RDI, 0, RDX);
                asm.store_m64(R8, DATA_OFF_EXE_BINS as i32, RDI);
                asm.rt_ret(is_win);
            } else {
                asm.load_m64(R10, RCX, 0);
                asm.mov_ri64(RDX, NATIVE_ALLOC_COOKIE as i64);
                asm.cmp_rr(RAX, RDX);
                asm.jcc_label(Cc::Ne, check_mmap_cookie);

                // Freelist block: saturate-sub DATA_OFF_HEAP_USED and push onto bin
                if is_mt {
                    emit_heap_lock_x64(asm);
                }
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(RDX, R8, DATA_OFF_HEAP_USED as i32);
                asm.cmp_rr(RDX, R10);
                let zero_used_fl = asm.new_label();
                let store_used_fl = asm.new_label();
                asm.jcc_label(Cc::B, zero_used_fl);
                asm.sub_rr(RDX, R10);
                asm.jmp_label(store_used_fl);
                asm.bind(zero_used_fl);
                asm.mov_ri64(RDX, 0);
                asm.bind(store_used_fl);
                asm.store_m64(R8, DATA_OFF_HEAP_USED as i32, RDX);

                let drop_bin_done = asm.new_label();
                for (idx, &bsz) in NATIVE_FREELIST_BIN_SIZES.iter().enumerate() {
                    if idx == NATIVE_FREELIST_BIN_SIZES.len() - 1 {
                        asm.mov_ri64(R11, idx as i64);
                        asm.jmp_label(drop_bin_done);
                    } else {
                        let next_bin = asm.new_label();
                        asm.cmp_ri32(R10, bsz as i32);
                        asm.jcc_label(Cc::A, next_bin);
                        asm.mov_ri64(R11, idx as i64);
                        asm.jmp_label(drop_bin_done);
                        asm.bind(next_bin);
                    }
                }
                asm.bind(drop_bin_done);
                asm.shl_ri(R11, 3);
                asm.add_rr(R11, R8);
                asm.load_m64(RDX, R11, DATA_OFF_FREELIST_BINS as i32);
                asm.store_m64(RDI, 0, RDX);
                asm.store_m64(R11, DATA_OFF_FREELIST_BINS as i32, RDI);
                if is_mt {
                    emit_heap_unlock_x64(asm);
                }
                asm.rt_ret(is_win);
            }

            asm.bind(check_mmap_cookie);
            if short_headers {
                asm.load_m64(R10, RCX, 0);
            }
            let not_span = asm.new_label();
            asm.mov_ri64(RDX, NATIVE_ALLOC_COOKIE_SPAN as i64);
            asm.cmp_rr(RAX, RDX);
            asm.jcc_label(Cc::Ne, not_span);
            emit_span_free_x64(asm, os, is_mt);
            asm.bind(not_span);

            // Block with a mapping of its own: saturate-sub DATA_OFF_HEAP_USED, unlink, unmap
            asm.mov_ri64(RDX, NATIVE_ALLOC_COOKIE_MMAP as i64);
            asm.cmp_rr(RAX, RDX);
            asm.jcc_label(Cc::Ne, drop_done);
            if is_mt {
                emit_heap_lock_x64(asm);
            }
            asm.lea_rip(R8, RelocTarget::Data(0));
            emit_sub_used_x64(asm, R10);
            asm.sub_ri32(RCX, 16);
            emit_unlink_x64(asm, RCX, 0, 8, DATA_OFF_BIG_HEAD);
            if is_mt {
                emit_heap_unlock_x64(asm);
            }
            asm.mov_rr(RDI, RCX);
            asm.mov_rr(RSI, R10);
            emit_os_unmap_tail_x64(asm, os);
        } else {
            if is_library {
                asm.mov_rr(RCX, RDI);
                asm.sub_ri32(RCX, 16);
                asm.load_m64(RAX, RCX, 8);
                asm.mov_ri64(RDX, NATIVE_ALLOC_COOKIE as i64);
                asm.cmp_rr(RAX, RDX);
                let plain_free = asm.new_label();
                asm.jcc_label(Cc::Ne, plain_free);
                asm.load_m64(RAX, RCX, 0);
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(RDX, R8, DATA_OFF_HEAP_USED as i32);
                asm.cmp_rr(RDX, RAX);
                let zero_used = asm.new_label();
                let store_used = asm.new_label();
                asm.jcc_label(Cc::B, zero_used);
                asm.sub_rr(RDX, RAX);
                asm.jmp_label(store_used);
                asm.bind(zero_used);
                asm.mov_ri64(RDX, 0);
                asm.bind(store_used);
                asm.store_m64(R8, DATA_OFF_HEAP_USED as i32, RDX);
                asm.mov_rr(RDI, RCX);
                asm.bind(plain_free);
            }
            asm.rt_jmp_sym("free", false, is_win);
        }
    }
    asm.bind(drop_done);
    asm.rt_ret(is_win);
    if let Some((candidate, settings)) = candidate {
        // Apart from the path of ordinary cells (ADR 0209 I5).
        asm.bind(candidate);
        emit_candidate_dec_x64(asm, settings, has_mut_ops, is_win, drop_done, reclaim);
        asm.jmp_label(drop_done);
    }

    // 4. __mimoid_str_eq(lhs: rdi, rhs: rsi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_str_eq".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    let eq_true = asm.new_label();
    let eq_false = asm.new_label();
    asm.cmp_rr(RDI, RSI);
    asm.jcc_label(Cc::E, eq_true);
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::E, eq_false);
    asm.test_rr(RSI, RSI);
    asm.jcc_label(Cc::E, eq_false);
    asm.load_m32z_to_64(RAX, RDI, 8);
    asm.load_m32z_to_64(RCX, RSI, 8);
    asm.cmp_rr(RAX, RCX);
    asm.jcc_label(Cc::Ne, eq_false);
    asm.add_ri32(RDI, 16);
    asm.add_ri32(RSI, 16);
    asm.mov_ri64(RDX, 0);
    let eq_loop = asm.new_label();
    asm.bind(eq_loop);
    asm.cmp_rr(RDX, RAX);
    asm.jcc_label(Cc::Ge, eq_true);
    asm.load_m8z_idx(R8, RDI, RDX);
    asm.load_m8z_idx(R9, RSI, RDX);
    asm.cmp_rr(R8, R9);
    asm.jcc_label(Cc::Ne, eq_false);
    asm.add_ri32(RDX, 1);
    asm.jmp_label(eq_loop);
    asm.bind(eq_true);
    asm.mov_ri64(RAX, 1);
    asm.rt_ret(is_win);
    asm.bind(eq_false);
    asm.mov_ri64(RAX, 0);
    asm.rt_ret(is_win);

    // 5. __mimoid_append(lhs: rdi, rhs: rsi) -> rax
    if list_helpers.append {
        symbols.push(NativeSymbol {
            name: "__mimoid_append".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.rt_enter(is_win);
        // Slots rbp-8 .. rbp-40 fit in a 48-byte frame that keeps rsp 16-byte aligned (ADR 0195).
        asm.rt_prologue(48, is_win);
        let lp_nz = asm.new_label();
        asm.test_rr(RDI, RDI);
        asm.jcc_label(Cc::Ne, lp_nz);
        // The result is rhs itself: count its reference (ADR 0195).
        asm.store_m64(RBP, -16, RSI);
        asm.mov_rr(RDI, RSI);
        asm.rt_call_sym("__mimoid_dup", is_win);
        asm.load_m64(RAX, RBP, -16);
        asm.epilogue();
        asm.rt_ret(is_win);
        asm.bind(lp_nz);
        asm.store_m64(RBP, -8, RDI);
        asm.store_m64(RBP, -16, RSI);
        asm.load_m32z_to_64(RAX, RDI, 4);
        asm.mov_ri64(RCX, i64::from(TAG_STRING));
        asm.cmp_rr(RAX, RCX);
        let str_app = asm.new_label();
        asm.jcc_label(Cc::E, str_app);
        // Bytes have the layout of a string.
        asm.mov_ri64(RCX, i64::from(TAG_BYTEARRAY));
        asm.cmp_rr(RAX, RCX);
        let list_app = asm.new_label();
        asm.jcc_label(Cc::Ne, list_app);
        // String append
        asm.bind(str_app);
        asm.load_m32z_to_64(RAX, RDI, 8);
        asm.store_m64(RBP, -24, RAX);
        let r_nz = asm.new_label();
        let r_done = asm.new_label();
        asm.test_rr(RSI, RSI);
        asm.jcc_label(Cc::Ne, r_nz);
        asm.mov_ri64(RCX, 0);
        asm.jmp_label(r_done);
        asm.bind(r_nz);
        asm.load_m32z_to_64(RCX, RSI, 8);
        asm.bind(r_done);
        asm.store_m64(RBP, -32, RCX);
        asm.mov_rr(RDI, RAX);
        asm.add_rr(RDI, RCX);
        asm.mov_rr(RCX, RDI);
        asm.add_ri32(RDI, 16);
        emit_check_len_x64(asm, RCX);
        asm.rt_call_sym("__mimoid_alloc", is_win);
        let sa_ok = asm.new_label();
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::Ne, sa_ok);
        asm.epilogue();
        asm.rt_ret(is_win);
        asm.bind(sa_ok);
        asm.mov_ri64(RCX, 1);
        asm.store_m32(RAX, 0, RCX);
        asm.mov_ri64(RCX, i64::from(TAG_STRING));
        asm.store_m32(RAX, 4, RCX);
        asm.load_m64(R8, RBP, -24);
        asm.load_m64(R9, RBP, -32);
        asm.mov_rr(RCX, R8);
        asm.add_rr(RCX, R9);
        asm.store_m32(RAX, 8, RCX);
        // Copy lhs bytes
        asm.load_m64(RDI, RBP, -8);
        asm.add_ri32(RDI, 16);
        asm.mov_rr(RSI, RAX);
        asm.add_ri32(RSI, 16);
        asm.mov_ri64(RDX, 0);
        let cp1 = asm.new_label();
        let cp1_done = asm.new_label();
        asm.bind(cp1);
        asm.cmp_rr(RDX, R8);
        asm.jcc_label(Cc::Ge, cp1_done);
        asm.load_m8z_idx(R10, RDI, RDX);
        asm.store_m8_idx(RSI, RDX, R10);
        asm.add_ri32(RDX, 1);
        asm.jmp_label(cp1);
        asm.bind(cp1_done);
        // Copy rhs bytes
        asm.load_m64(RDI, RBP, -16);
        let cp2_done = asm.new_label();
        asm.test_rr(RDI, RDI);
        asm.jcc_label(Cc::E, cp2_done);
        asm.add_ri32(RDI, 16);
        asm.add_rr(RSI, R8);
        asm.mov_ri64(RDX, 0);
        let cp2 = asm.new_label();
        asm.bind(cp2);
        asm.cmp_rr(RDX, R9);
        asm.jcc_label(Cc::Ge, cp2_done);
        asm.load_m8z_idx(R10, RDI, RDX);
        asm.store_m8_idx(RSI, RDX, R10);
        asm.add_ri32(RDX, 1);
        asm.jmp_label(cp2);
        asm.bind(cp2_done);
        asm.epilogue();
        asm.rt_ret(is_win);

        // List append
        asm.bind(list_app);
        let is_nil = asm.new_label();
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, is_nil);
        asm.mov_ri64(RDI, 32);
        asm.rt_call_sym("__mimoid_alloc", is_win);
        asm.store_m64(RBP, -40, RAX);
        asm.mov_ri64(RCX, 1);
        asm.store_m32(RAX, 0, RCX);
        asm.store_m32(RAX, 4, RCX);
        asm.mov_ri64(RCX, 2);
        asm.store_m32(RAX, 8, RCX);
        asm.load_m64(RCX, RBP, -8);
        // ptr_mask = lhs ptr_mask | 2: the head keeps the lhs bit, the tail is traced (ADR 0195).
        asm.load_m32z_to_64(R8, RCX, 12);
        asm.mov_ri64(R9, 2);
        asm.or_rr(R9, R8);
        asm.store_m32(RAX, 12, R9);
        asm.load_m64(RDX, RCX, 16);
        asm.store_m64(RAX, 16, RDX);
        // The copied head gains a reference when the lhs ptr_mask traces slot 0 (ADR 0195).
        let hd_raw = asm.new_label();
        asm.test_ri32(R8, 1);
        asm.jcc_label(Cc::E, hd_raw);
        asm.mov_rr(RDI, RDX);
        asm.rt_call_sym("__mimoid_dup", is_win);
        asm.bind(hd_raw);
        asm.load_m64(RCX, RBP, -8);
        asm.load_m64(RDI, RCX, 24);
        asm.load_m64(RSI, RBP, -16);
        asm.rt_call_sym("__mimoid_append", is_win);
        asm.load_m64(RCX, RBP, -40);
        asm.store_m64(RCX, 24, RAX);
        asm.mov_rr(RAX, RCX);
        asm.epilogue();
        asm.rt_ret(is_win);
        asm.bind(is_nil);
        // The result is rhs itself: count its reference (ADR 0195).
        asm.load_m64(RDI, RBP, -16);
        asm.rt_call_sym("__mimoid_dup", is_win);
        asm.load_m64(RAX, RBP, -16);
        asm.epilogue();
        asm.rt_ret(is_win);
    }

    // 6. __mimoid_apply1(clo: rdi, arg: rsi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_apply1".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    asm.rt_prologue(48, is_win);
    let clo_ok = asm.new_label();
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::Ne, clo_ok);
    asm.mov_ri64(RAX, 0);
    asm.epilogue();
    asm.rt_ret(is_win);
    asm.bind(clo_ok);
    if has_thunks {
        asm.mov_ri64(RAX, 0);
        asm.store_m64(RBP, -48, RAX);
        asm.load_m32z_to_64(RAX, RDI, 4);
        asm.mov_ri64(RCX, i64::from(TAG_THUNK));
        asm.cmp_rr(RAX, RCX);
        let not_thunk = asm.new_label();
        asm.jcc_label(Cc::Ne, not_thunk);
        asm.store_m64(RBP, -8, RSI);
        asm.rt_call_sym("__mimoid_force", is_win);
        asm.store_m64(RBP, -48, RAX);
        asm.load_m64(RSI, RBP, -8);
        asm.mov_rr(RDI, RAX);
        asm.test_rr(RDI, RDI);
        asm.jcc_label(Cc::Ne, not_thunk);
        asm.mov_ri64(RAX, 0);
        asm.epilogue();
        asm.rt_ret(is_win);
        asm.bind(not_thunk);
    }
    asm.load_m32z_to_64(RAX, RDI, 8);
    asm.load_m32z_to_64(RCX, RDI, 12);
    asm.mov_ri64(R8, 0x7FFF_FFFF);
    asm.and_rr(RCX, R8); // total_arity (strip is_tramp_k bit 31)
    asm.mov_rr(RDX, RAX);
    asm.add_ri32(RDX, 1);
    asm.cmp_rr(RDX, RCX);
    let partial = asm.new_label();
    asm.jcc_label(Cc::L, partial);
    // Direct call to adapter_ptr(clo, arg) loaded from [clo + 16]
    if has_thunks {
        let tail_dispatch = asm.new_label();
        asm.load_m64(RCX, RBP, -48);
        asm.test_rr(RCX, RCX);
        asm.jcc_label(Cc::E, tail_dispatch);
        asm.load_m64(RAX, RDI, 16);
        if is_win {
            asm.mov_rr(RCX, RDI);
            asm.mov_rr(RDX, RSI);
        }
        asm.call_r(RAX);
        asm.store_m64(RBP, -32, RAX);
        asm.load_m64(RDI, RBP, -48);
        asm.rt_call_sym("__mimoid_drop", is_win);
        asm.load_m64(RAX, RBP, -32);
        asm.epilogue();
        asm.rt_ret(is_win);
        asm.bind(tail_dispatch);
    }
    asm.load_m64(RAX, RDI, 16);
    if is_win {
        asm.mov_rr(RCX, RDI);
        asm.mov_rr(RDX, RSI);
    }
    asm.epilogue();
    asm.jmp_r(RAX);
    asm.bind(partial);
    asm.store_m64(RBP, -8, RDI);
    asm.store_m64(RBP, -16, RSI);
    asm.store_m64(RBP, -24, RAX);
    asm.mov_rr(RDI, RDX);
    asm.shl_ri(RDI, 3);
    asm.add_ri32(RDI, 32);
    asm.rt_call_sym("__mimoid_alloc_uninit", is_win);
    asm.store_m64(RBP, -32, RAX);
    asm.mov_ri64(RCX, 1);
    asm.store_m32(RAX, 0, RCX);
    asm.mov_ri64(RCX, i64::from(TAG_CLOSURE));
    asm.store_m32(RAX, 4, RCX);
    asm.load_m64(R8, RBP, -24);
    asm.mov_rr(RCX, R8);
    asm.add_ri32(RCX, 1);
    asm.store_m32(RAX, 8, RCX);
    asm.load_m64(R9, RBP, -8);
    asm.load_m32z_to_64(RCX, R9, 12);
    asm.store_m32(RAX, 12, RCX);
    asm.load_m64(RCX, R9, 16); // adapter_ptr
    asm.store_m64(RAX, 16, RCX);
    asm.load_m64(RCX, R9, 24); // step_adapter_ptr
    asm.store_m64(RAX, 24, RCX);
    asm.mov_ri64(RDX, 0);
    asm.store_m64(RBP, -40, RDX);
    let cpy = asm.new_label();
    let cpy_done = asm.new_label();
    asm.bind(cpy);
    asm.load_m64(RDX, RBP, -40);
    asm.load_m64(R8, RBP, -24);
    asm.cmp_rr(RDX, R8);
    asm.jcc_label(Cc::Ge, cpy_done);
    asm.load_m64(R9, RBP, -8);
    asm.load_m64(RAX, RBP, -32);
    asm.mov_rr(R10, RDX);
    asm.shl_ri(R10, 3);
    asm.add_ri32(R10, 32);
    asm.mov_rr(R11, R9);
    asm.add_rr(R11, R10);
    asm.load_m64(RCX, R11, 0);
    asm.mov_rr(R11, RAX);
    asm.add_rr(R11, R10);
    asm.store_m64(R11, 0, RCX);
    asm.mov_rr(RDI, RCX);
    asm.rt_call_sym("__mimoid_dup", is_win);
    asm.load_m64(RDX, RBP, -40);
    asm.add_ri32(RDX, 1);
    asm.store_m64(RBP, -40, RDX);
    asm.jmp_label(cpy);
    asm.bind(cpy_done);
    asm.load_m64(RAX, RBP, -32);
    asm.load_m64(R8, RBP, -24);
    asm.mov_rr(R10, R8);
    asm.shl_ri(R10, 3);
    asm.add_ri32(R10, 32);
    asm.add_rr(R10, RAX);
    asm.load_m64(RCX, RBP, -16);
    asm.store_m64(R10, 0, RCX);
    asm.mov_rr(RDI, RCX);
    asm.rt_call_sym("__mimoid_dup", is_win);
    if has_thunks {
        let no_forced_partial = asm.new_label();
        asm.load_m64(RDI, RBP, -48);
        asm.test_rr(RDI, RDI);
        asm.jcc_label(Cc::E, no_forced_partial);
        asm.rt_call_sym("__mimoid_drop", is_win);
        asm.bind(no_forced_partial);
    }
    asm.load_m64(RAX, RBP, -32);
    asm.epilogue();
    asm.rt_ret(is_win);

    if has_thunks {
        // 6b0. __mimoid_thunk_id(thunk_ptr) -> rax (used when rolling back pending chains on error)
        symbols.push(NativeSymbol {
            name: "__mimoid_thunk_id".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.rt_enter(is_win);
        asm.rt_prologue(16, is_win);
        asm.load_m64(RDI, RDI, 24);
        asm.store_m64(RBP, -8, RDI);
        asm.rt_call_sym("__mimoid_dup", is_win);
        asm.load_m64(RAX, RBP, -8);
        asm.epilogue();
        asm.rt_ret(is_win);

        // 6b. __mimoid_force(val: rdi) -> rax
        symbols.push(NativeSymbol {
            name: "__mimoid_force".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.rt_enter(is_win);
        asm.rt_prologue(96, is_win);
        let force_ret_orig = asm.new_label();
        let force_ret_dup = asm.new_label();
        asm.cmp_ri32(RDI, 0xFFF);
        asm.jcc_label(Cc::Le, force_ret_orig);
        asm.mov_ri64(RCX, 7);
        asm.and_rr(RCX, RDI);
        asm.jcc_label(Cc::Ne, force_ret_orig);
        asm.load_m32z_to_64(RCX, RDI, 4);
        asm.mov_ri64(RDX, i64::from(TAG_THUNK));
        asm.cmp_rr(RCX, RDX);
        asm.jcc_label(Cc::Ne, force_ret_dup);

        let force_loop = asm.new_label();
        if is_mt {
            asm.bind(force_loop);
            asm.load_m32z_to_64(RCX, RDI, 8);
            asm.cmp_ri32(RCX, THUNK_STATE_EVALUATED as i32);
            let check_bh = asm.new_label();
            asm.jcc_label(Cc::Ne, check_bh);
            asm.load_m32z_to_64(RDX, RDI, 12);
            asm.load_m64(RAX, RDI, 24);
            asm.mov_ri64(RCX, 0x8000_0000);
            asm.and_rr(RDX, RCX); // result_traced bit
            let eval_ret = asm.new_label();
            asm.test_rr(RDX, RDX);
            asm.jcc_label(Cc::E, eval_ret);
            asm.store_m64(RBP, -8, RAX);
            asm.mov_rr(RDI, RAX);
            asm.rt_call_sym("__mimoid_dup", is_win);
            asm.load_m64(RAX, RBP, -8);
            asm.bind(eval_ret);
            asm.epilogue();
            asm.rt_ret(is_win);

            asm.bind(check_bh);
            asm.cmp_ri32(RCX, THUNK_STATE_EVALUATING as i32);
            let do_eval = asm.new_label();
            asm.jcc_label(Cc::Ne, do_eval);
            asm.read_thread_id_rax(os);
            asm.load_m64(RCX, RDI, 16);
            asm.cmp_rr(RCX, RAX);
            let cyclic_hit = asm.new_label();
            asm.jcc_label(Cc::E, cyclic_hit);
            asm.pause();
            asm.jmp_label(force_loop);
            asm.bind(cyclic_hit);
            asm.rt_call_sym("__mimoid_cyclic_report", is_win);
            if opts.limits.trap_mode == TrapMode::WasmTrap {
                asm.ud2();
            } else {
                asm.mov_ri64(RAX, 0);
                asm.epilogue();
                asm.rt_ret(is_win);
            }

            asm.bind(do_eval);
            asm.mov_ri64(RAX, i64::from(THUNK_STATE_UNFORCED));
            asm.mov_ri64(RCX, i64::from(THUNK_STATE_EVALUATING));
            asm.lock_cmpxchg_m32(RDI, 8, RCX);
            asm.jcc_label(Cc::Ne, force_loop);
            asm.store_m64(RBP, -8, RDI); // thunk_ptr
            asm.load_m64(R11, RDI, 16); // saved_code_ptr
            asm.load_m32z_to_64(R10, RDI, 12); // saved_meta
            asm.store_m64(RBP, -16, R11);
            asm.store_m64(RBP, -24, R10);
            asm.read_thread_id_rax(os);
            asm.store_m64(RDI, 16, RAX); // owner_tid
            if is_win {
                asm.mov_rr(RCX, RDI);
            }
            asm.call_r(R11); // direct call thunk_fn(thunk_ptr)
            asm.store_m64(RBP, -32, RAX); // res
            let rollback_mt = asm.new_label();
            let have_res_mt = asm.new_label();
            if has_exceptions {
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(RCX, R8, DATA_OFF_EXC_ACTIVE as i32);
                asm.test_rr(RCX, RCX);
                asm.jcc_label(Cc::Ne, rollback_mt);
            }
            if opts.limits.trap_mode == TrapMode::StructuredError {
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(RCX, R8, DATA_OFF_ERR as i32);
                asm.test_rr(RCX, RCX);
                asm.jcc_label(Cc::Ne, rollback_mt);
            }
            // If evaluation returned another thunk (only possible when result_traced), force it to WHNF before caching.
            let cache_res = asm.new_label();
            asm.load_m64(RCX, RBP, -24);
            asm.mov_ri64(RDX, 0x8000_0000);
            asm.and_rr(RCX, RDX);
            asm.test_rr(RCX, RCX);
            asm.jcc_label(Cc::E, cache_res);
            asm.load_m64(RDI, RBP, -32);
            asm.cmp_ri32(RDI, 0xFFF);
            asm.jcc_label(Cc::Le, cache_res);
            asm.mov_ri64(RCX, 7);
            asm.and_rr(RCX, RDI);
            asm.jcc_label(Cc::Ne, cache_res);
            asm.load_m32z_to_64(RCX, RDI, 4);
            asm.mov_ri64(RDX, i64::from(TAG_THUNK));
            asm.cmp_rr(RCX, RDX);
            asm.jcc_label(Cc::Ne, cache_res);
            asm.store_m64(RBP, -40, RDI);
            asm.rt_call_sym("__mimoid_force", is_win);
            asm.store_m64(RBP, -32, RAX);
            asm.load_m64(RDI, RBP, -40);
            asm.rt_call_sym("__mimoid_drop", is_win);
            if has_exceptions {
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(RCX, R8, DATA_OFF_EXC_ACTIVE as i32);
                asm.test_rr(RCX, RCX);
                asm.jcc_label(Cc::Ne, rollback_mt);
            }
            if opts.limits.trap_mode == TrapMode::StructuredError {
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(RCX, R8, DATA_OFF_ERR as i32);
                asm.test_rr(RCX, RCX);
                asm.jcc_label(Cc::Ne, rollback_mt);
            }
            asm.jmp_label(cache_res);

            asm.bind(rollback_mt);
            asm.load_m64(RDI, RBP, -8);
            asm.load_m64(RCX, RBP, -16);
            asm.store_m64(RDI, 16, RCX); // restore saved_code_ptr
            asm.mov_ri64(RCX, i64::from(THUNK_STATE_UNFORCED));
            asm.store_m32(RDI, 8, RCX); // release store (x86 TSO)
            asm.mov_ri64(RAX, 0);
            asm.epilogue();
            asm.rt_ret(is_win);

            asm.bind(cache_res);
            // Drop captures [thunk_ptr + 24 + i*8] for i in 0..(saved_meta & 0x7FFF_FFFF)
            asm.load_m64(RDX, RBP, -24);
            asm.mov_ri64(RCX, 0x7FFF_FFFF);
            asm.and_rr(RDX, RCX);
            asm.test_rr(RDX, RDX);
            asm.jcc_label(Cc::E, have_res_mt);
            asm.store_m64(RBP, -48, RDX); // cap_count
            asm.mov_ri64(RCX, 0);
            asm.store_m64(RBP, -40, RCX); // i = 0
            let mt_cap_loop = asm.new_label();
            let mt_cap_next = asm.new_label();
            asm.bind(mt_cap_loop);
            asm.load_m64(R8, RBP, -8); // thunk_ptr
            asm.load_m64(RCX, RBP, -40); // i
            asm.shl_ri(RCX, 3);
            asm.add_ri32(RCX, 24);
            asm.add_rr(R8, RCX);
            asm.load_m64(RDI, R8, 0);
            asm.cmp_ri32(RDI, 0xFFF);
            asm.jcc_label(Cc::Le, mt_cap_next);
            asm.mov_ri64(RCX, 7);
            asm.and_rr(RCX, RDI);
            asm.jcc_label(Cc::Ne, mt_cap_next);
            asm.rt_call_sym("__mimoid_drop", is_win);
            asm.bind(mt_cap_next);
            asm.load_m64(RCX, RBP, -40);
            asm.add_ri32(RCX, 1);
            asm.store_m64(RBP, -40, RCX);
            asm.load_m64(RDX, RBP, -48);
            asm.cmp_rr(RCX, RDX);
            asm.jcc_label(Cc::B, mt_cap_loop);
            asm.bind(have_res_mt);
            asm.load_m64(RDI, RBP, -8);
            asm.load_m64(RCX, RBP, -32);
            asm.load_m64(RDX, RBP, -24);
            asm.mov_ri64(R8, 0x8000_0000);
            asm.and_rr(RDX, R8); // result_traced bit only (cap_count=0)
            asm.store_m64(RDI, 24, RCX);
            asm.store_m32(RDI, 12, RDX);
            asm.mov_ri64(R8, 0);
            asm.store_m64(RDI, 16, R8);
            asm.mov_ri64(RCX, i64::from(THUNK_STATE_EVALUATED));
            asm.store_m32(RDI, 8, RCX); // release store (x86 TSO)
            let skip_dup_res = asm.new_label();
            asm.test_rr(RDX, RDX);
            asm.jcc_label(Cc::E, skip_dup_res);
            asm.load_m64(RDI, RBP, -32);
            asm.rt_call_sym("__mimoid_dup", is_win);
            asm.bind(skip_dup_res);
            asm.load_m64(RAX, RBP, -32);
            asm.epilogue();
            asm.rt_ret(is_win);
        } else {
            // Iterative pending_head + explicit ForceContFrame stack loop (root ADR 0160):
            // [RBP-8] = cur, [RBP-16] = res, [RBP-24] = cur_meta, [RBP-32] = pending_head
            // [RBP-40] = drop_idx, [RBP-48] = cap_count, [RBP-56] = base_cont_len,
            // [RBP-64] = cont_fn, [RBP-72] = child/chunk scratch, [RBP-80] = idx scratch
            const FORCE_CONT_CHUNK_BYTES: i64 = 4096;
            const FORCE_CONT_CHUNK_CAP: i64 = 168;
            const FORCE_CONT_FRAME_BYTES: i32 = 24;

            asm.store_m64(RBP, -8, RDI);
            asm.mov_ri64(RAX, 0);
            asm.store_m64(RBP, -32, RAX);
            if has_thunk_yield {
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(RAX, R8, DATA_OFF_FORCE_CONT_LEN as i32);
                asm.store_m64(RBP, -56, RAX); // base_cont_len
            } else {
                asm.store_m64(RBP, -56, RAX);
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

            let emit_push_cont_x64 = |asm: &mut X64Asm| {
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(RAX, R8, DATA_OFF_FORCE_CONT_LEN as i32);
                asm.mov_ri64(RCX, FORCE_CONT_CHUNK_CAP);
                asm.udiv_r(RCX); // RDX = len % 168
                asm.store_m64(RBP, -80, RDX);
                let have_chunk = asm.new_label();
                asm.test_rr(RDX, RDX);
                asm.jcc_label(Cc::Ne, have_chunk);
                let have_raw = asm.new_label();
                let map_fail = asm.new_label();
                asm.load_m64(RAX, R8, DATA_OFF_FORCE_CONT_SPARE as i32);
                asm.mov_ri64(RCX, 0);
                asm.store_m64(R8, DATA_OFF_FORCE_CONT_SPARE as i32, RCX);
                asm.test_rr(RAX, RAX);
                asm.jcc_label(Cc::Ne, have_raw);
                asm.mov_ri64(RSI, FORCE_CONT_CHUNK_BYTES);
                emit_os_map_x64(asm, os, map_fail);
                asm.jmp_label(have_raw);
                asm.bind(map_fail);
                asm.ud2();
                asm.bind(have_raw);
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(RCX, R8, DATA_OFF_FORCE_CONT_HEAD as i32);
                asm.store_m64(RAX, 0, RCX);
                asm.mov_ri64(RCX, FORCE_CONT_CHUNK_CAP);
                asm.store_m64(RAX, 8, RCX);
                asm.store_m64(R8, DATA_OFF_FORCE_CONT_HEAD as i32, RAX);
                asm.bind(have_chunk);
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(R9, R8, DATA_OFF_FORCE_CONT_HEAD as i32);
                asm.load_m64(RCX, RBP, -80); // idx
                asm.mov_ri64(RDX, i64::from(FORCE_CONT_FRAME_BYTES));
                asm.imul_rr(RCX, RDX);
                asm.add_ri32(RCX, 16);
                asm.add_rr(R9, RCX); // frame_addr
                asm.load_m64(RAX, RBP, -8);
                asm.store_m64(R9, 0, RAX); // thunk_ptr
                asm.load_m64(RAX, RBP, -64);
                asm.store_m64(R9, 8, RAX); // cont_fn
                asm.load_m64(RAX, RBP, -32);
                asm.store_m64(R9, 16, RAX); // saved_pending_head
                asm.load_m64(RAX, R8, DATA_OFF_FORCE_CONT_LEN as i32);
                asm.add_ri32(RAX, 1);
                asm.store_m64(R8, DATA_OFF_FORCE_CONT_LEN as i32, RAX);
            };

            let emit_pop_cont_x64 = |asm: &mut X64Asm| {
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(RAX, R8, DATA_OFF_FORCE_CONT_LEN as i32);
                asm.sub_ri32(RAX, 1);
                asm.store_m64(R8, DATA_OFF_FORCE_CONT_LEN as i32, RAX);
                asm.mov_ri64(RCX, FORCE_CONT_CHUNK_CAP);
                asm.udiv_r(RCX); // RDX = idx
                asm.store_m64(RBP, -80, RDX);
                asm.load_m64(R9, R8, DATA_OFF_FORCE_CONT_HEAD as i32);
                asm.store_m64(RBP, -72, R9); // chunk
                asm.mov_ri64(RCX, i64::from(FORCE_CONT_FRAME_BYTES));
                asm.imul_rr(RDX, RCX);
                asm.add_ri32(RDX, 16);
                asm.add_rr(R9, RDX); // frame_addr
                asm.load_m64(RAX, R9, 0);
                asm.store_m64(RBP, -8, RAX); // cur = thunk_ptr
                asm.load_m64(RAX, R9, 8);
                asm.store_m64(RBP, -64, RAX); // cont_fn
                asm.load_m64(RAX, R9, 16);
                asm.store_m64(RBP, -32, RAX); // pending_head = saved_pending_head
                asm.load_m64(RDX, RBP, -80);
                let pop_done = asm.new_label();
                asm.test_rr(RDX, RDX);
                asm.jcc_label(Cc::Ne, pop_done);
                // Unlink the empty ForceContChunk. One empty chunk stays for the next push (ADR 0222).
                asm.load_m64(RDI, RBP, -72); // chunk
                asm.load_m64(RAX, RDI, 0); // prev_chunk
                asm.store_m64(R8, DATA_OFF_FORCE_CONT_HEAD as i32, RAX);
                asm.load_m64(RAX, R8, DATA_OFF_FORCE_CONT_SPARE as i32);
                let give_back = asm.new_label();
                asm.test_rr(RAX, RAX);
                asm.jcc_label(Cc::Ne, give_back);
                asm.store_m64(R8, DATA_OFF_FORCE_CONT_SPARE as i32, RDI);
                asm.jmp_label(pop_done);
                asm.bind(give_back);
                asm.mov_ri64(RSI, FORCE_CONT_CHUNK_BYTES);
                emit_os_unmap_x64(asm, os);
                asm.bind(pop_done);
            };

            let emit_check_yield_x64 = |asm: &mut X64Asm, on_yield_label: usize| {
                if has_thunk_yield {
                    let no_yield = asm.new_label();
                    asm.lea_rip(R8, RelocTarget::Data(0));
                    asm.load_m64(RCX, R8, DATA_OFF_FORCE_YIELD_CONT as i32);
                    asm.test_rr(RCX, RCX);
                    asm.jcc_label(Cc::E, no_yield);
                    asm.store_m64(RBP, -64, RCX); // cont_fn
                    asm.load_m64(RDX, R8, DATA_OFF_FORCE_YIELD_CHILD as i32);
                    asm.store_m64(RBP, -72, RDX); // child
                    asm.mov_ri64(RAX, 0);
                    asm.store_m64(R8, DATA_OFF_FORCE_YIELD_CHILD as i32, RAX);
                    asm.store_m64(R8, DATA_OFF_FORCE_YIELD_CONT as i32, RAX);
                    emit_push_cont_x64(asm);
                    asm.mov_ri64(RAX, 0);
                    asm.store_m64(RBP, -32, RAX); // pending_head = 0
                    asm.load_m64(RDX, RBP, -72);
                    asm.store_m64(RBP, -8, RDX); // cur = child
                    asm.jmp_label(on_yield_label);
                    asm.bind(no_yield);
                }
            };

            asm.bind(force_loop);
            asm.load_m64(RDI, RBP, -8); // cur
            if has_thunk_yield {
                let not_thunk_imm = asm.new_label();
                let is_thunk_cur = asm.new_label();
                asm.cmp_ri32(RDI, 0xFFF);
                asm.jcc_label(Cc::Le, not_thunk_imm);
                asm.mov_ri64(RCX, 7);
                asm.and_rr(RCX, RDI);
                asm.jcc_label(Cc::Ne, not_thunk_imm);
                asm.load_m32z_to_64(RCX, RDI, 4);
                asm.mov_ri64(RDX, i64::from(TAG_THUNK));
                asm.cmp_rr(RCX, RDX);
                asm.jcc_label(Cc::E, is_thunk_cur);
                asm.rt_call_sym("__mimoid_dup", is_win);
                asm.load_m64(RDI, RBP, -8);
                asm.bind(not_thunk_imm);
                asm.store_m64(RBP, -16, RDI); // res = cur
                asm.jmp_label(dispatch_after_value);
                asm.bind(is_thunk_cur);
            }
            asm.load_m32z_to_64(RCX, RDI, 8); // state
            asm.cmp_ri32(RCX, THUNK_STATE_EVALUATED as i32);
            asm.jcc_label(Cc::Ne, check_bh);
            asm.load_m32z_to_64(RDX, RDI, 12); // cur_meta (cap_count=0)
            asm.load_m64(RAX, RDI, 24); // cached_val
            asm.store_m64(RBP, -24, RDX);
            asm.store_m64(RBP, -16, RAX);
            asm.jmp_label(after_cur_evaluated);

            asm.bind(check_bh);
            asm.cmp_ri32(RCX, THUNK_STATE_BLACKHOLE as i32);
            asm.jcc_label(Cc::Ne, eval_cur);
            if let Some(slot) = thunk_wait {
                let exc_unwind = safepoint_state.map(|_| unwind_error_pending);
                emit_thunk_wait_x64(asm, slot, force_loop, exc_unwind, is_win);
            }
            asm.rt_call_sym("__mimoid_cyclic_report", is_win);
            if opts.limits.trap_mode == TrapMode::WasmTrap {
                asm.ud2();
            } else {
                asm.jmp_label(unwind_error_pending);
            }

            asm.bind(eval_cur);
            asm.load_m64(R11, RDI, 16); // direct_code_ptr
            asm.load_m32z_to_64(R10, RDI, 12); // cur_meta
            asm.store_m64(RBP, -24, R10);
            asm.mov_ri64(RCX, i64::from(THUNK_STATE_BLACKHOLE));
            asm.store_m32(RDI, 8, RCX);
            if is_win {
                asm.mov_rr(RCX, RDI);
            }
            asm.call_r(R11); // direct call thunk_fn(cur)
            asm.store_m64(RBP, -16, RAX); // res

            if has_exceptions {
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(RCX, R8, DATA_OFF_EXC_ACTIVE as i32);
                asm.test_rr(RCX, RCX);
                asm.jcc_label(Cc::Ne, unwind_error_cur);
            }
            if opts.limits.trap_mode == TrapMode::StructuredError {
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(RCX, R8, DATA_OFF_ERR as i32);
                asm.test_rr(RCX, RCX);
                asm.jcc_label(Cc::Ne, unwind_error_cur);
            }
            emit_check_yield_x64(asm, force_loop);
            asm.jmp_label(after_thunk_returned);

            if has_thunk_yield {
                asm.bind(resume_cont);
                emit_pop_cont_x64(asm);
                asm.load_m64(RDI, RBP, -8); // cur
                asm.load_m32z_to_64(RDX, RDI, 12); // cur_meta
                asm.store_m64(RBP, -24, RDX);
                asm.load_m64(R11, RBP, -64); // cont_fn
                asm.load_m64(RSI, RBP, -16); // forced_child
                if is_win {
                    asm.mov_rr(RCX, RDI);
                    asm.mov_rr(RDX, RSI);
                }
                asm.call_r(R11); // cont_fn(cur, forced_child)
                asm.store_m64(RBP, -16, RAX);
                if has_exceptions {
                    asm.lea_rip(R8, RelocTarget::Data(0));
                    asm.load_m64(RCX, R8, DATA_OFF_EXC_ACTIVE as i32);
                    asm.test_rr(RCX, RCX);
                    asm.jcc_label(Cc::Ne, unwind_error_cur);
                }
                if metering_active && opts.limits.trap_mode == TrapMode::StructuredError {
                    asm.lea_rip(R8, RelocTarget::Data(0));
                    asm.load_m64(RCX, R8, DATA_OFF_ERR as i32);
                    asm.test_rr(RCX, RCX);
                    asm.jcc_label(Cc::Ne, unwind_error_cur);
                }
                emit_check_yield_x64(asm, force_loop);
            }

            asm.bind(after_thunk_returned);
            // Drop cur's captures [cur + 24 + i*8] now that thunk_fn/cont_fn returned.
            asm.load_m64(RDX, RBP, -24);
            asm.mov_ri64(RCX, 0x7FFF_FFFF);
            asm.and_rr(RDX, RCX);
            asm.test_rr(RDX, RDX);
            asm.jcc_label(Cc::E, caps_dropped);
            asm.store_m64(RBP, -48, RDX); // cap_count
            asm.mov_ri64(RCX, 0);
            asm.store_m64(RBP, -40, RCX); // i = 0
            let st_cap_loop = asm.new_label();
            let st_cap_next = asm.new_label();
            asm.bind(st_cap_loop);
            asm.load_m64(R8, RBP, -8); // cur
            asm.load_m64(RCX, RBP, -40); // i
            asm.shl_ri(RCX, 3);
            asm.add_ri32(RCX, 24);
            asm.add_rr(R8, RCX);
            asm.load_m64(RDI, R8, 0);
            asm.cmp_ri32(RDI, 0xFFF);
            asm.jcc_label(Cc::Le, st_cap_next);
            asm.mov_ri64(RCX, 7);
            asm.and_rr(RCX, RDI);
            asm.jcc_label(Cc::Ne, st_cap_next);
            asm.rt_call_sym("__mimoid_drop", is_win);
            asm.bind(st_cap_next);
            asm.load_m64(RCX, RBP, -40);
            asm.add_ri32(RCX, 1);
            asm.store_m64(RBP, -40, RCX);
            asm.load_m64(RDX, RBP, -48);
            asm.cmp_rr(RCX, RDX);
            asm.jcc_label(Cc::B, st_cap_loop);
            asm.bind(caps_dropped);
            asm.load_m64(RDI, RBP, -8);
            asm.load_m64(RDX, RBP, -24);
            asm.mov_ri64(RCX, 0x8000_0000);
            asm.and_rr(RDX, RCX); // keep result_traced bit, cap_count = 0
            asm.store_m64(RBP, -24, RDX);
            asm.store_m32(RDI, 12, RDX);
            asm.load_m64(RAX, RBP, -16); // res

            // If res is a TAG_THUNK (only possible when result_traced), push cur onto pending_head and loop with cur = res.
            asm.test_rr(RDX, RDX);
            asm.jcc_label(Cc::E, unwind_cache);
            asm.cmp_ri32(RAX, 0xFFF);
            asm.jcc_label(Cc::Le, unwind_cache);
            asm.mov_ri64(RCX, 7);
            asm.and_rr(RCX, RAX);
            asm.jcc_label(Cc::Ne, unwind_cache);
            asm.load_m32z_to_64(RCX, RAX, 4);
            asm.mov_ri64(RDX, i64::from(TAG_THUNK));
            asm.cmp_rr(RCX, RDX);
            asm.jcc_label(Cc::Ne, unwind_cache);

            asm.load_m64(RDI, RBP, -8); // cur
            asm.load_m64(RDX, RBP, -32); // pending_head
            asm.store_m64(RDI, 24, RDX);
            asm.store_m64(RBP, -32, RDI); // pending_head = cur
            asm.store_m64(RBP, -8, RAX); // cur = res
            asm.jmp_label(force_loop);

            asm.bind(unwind_cache);
            asm.load_m64(RDI, RBP, -8); // cur
            asm.load_m64(RCX, RBP, -16); // res
            asm.load_m64(RDX, RBP, -24); // result_traced bit (cap_count=0)
            asm.store_m64(RDI, 24, RCX);
            asm.store_m32(RDI, 12, RDX);
            asm.mov_ri64(RCX, 0);
            asm.store_m64(RDI, 16, RCX);
            asm.mov_ri64(RCX, i64::from(THUNK_STATE_EVALUATED));
            asm.store_m32(RDI, 8, RCX);

            asm.bind(after_cur_evaluated);
            asm.load_m64(RDX, RBP, -24);
            let skip_dup_res = asm.new_label();
            asm.test_rr(RDX, RDX);
            asm.jcc_label(Cc::E, skip_dup_res);
            asm.load_m64(RDI, RBP, -16);
            asm.rt_call_sym("__mimoid_dup", is_win);
            asm.bind(skip_dup_res);
            asm.load_m64(R8, RBP, -32); // pending_head
            asm.test_rr(R8, R8);
            asm.jcc_label(Cc::E, dispatch_after_value);
            asm.load_m64(RDI, RBP, -8); // drop intermediate returned thunk cur
            asm.rt_call_sym("__mimoid_drop", is_win);
            asm.load_m64(R8, RBP, -32);
            asm.store_m64(RBP, -8, R8);
            asm.load_m64(RCX, R8, 24); // next pending_head
            asm.store_m64(RBP, -32, RCX);
            asm.load_m32z_to_64(RDX, R8, 12); // result_traced bit
            asm.store_m64(RBP, -24, RDX);
            asm.jmp_label(unwind_cache);

            asm.bind(dispatch_after_value);
            if has_thunk_yield {
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(RCX, R8, DATA_OFF_FORCE_CONT_LEN as i32);
                asm.load_m64(RDX, RBP, -56);
                asm.cmp_rr(RCX, RDX);
                asm.jcc_label(Cc::A, resume_cont);
            }
            asm.load_m64(RAX, RBP, -16);
            asm.epilogue();
            asm.rt_ret(is_win);

            asm.bind(unwind_error_cur);
            asm.load_m64(RDI, RBP, -8);
            asm.mov_ri64(RCX, i64::from(THUNK_STATE_UNFORCED));
            asm.store_m32(RDI, 8, RCX); // captures, meta, and code_ptr untouched
            asm.bind(unwind_error_pending);
            let check_err_cont = asm.new_label();
            asm.load_m64(R8, RBP, -32);
            asm.test_rr(R8, R8);
            asm.jcc_label(Cc::E, check_err_cont);
            asm.load_m64(R9, RBP, -8); // child thunk
            asm.store_m64(RBP, -8, R8); // cur = parent
            asm.load_m64(RCX, R8, 24); // next pending_head
            asm.store_m64(RBP, -32, RCX);
            asm.store_m64(R8, 24, R9); // parent adopts child thunk in slot 0
            asm.lea_rip(RCX, RelocTarget::Func("__mimoid_thunk_id".to_owned()));
            asm.store_m64(R8, 16, RCX);
            asm.mov_ri64(RCX, 0x8000_0001_i64); // result_traced=1, cap_count=1
            asm.store_m32(R8, 12, RCX);
            asm.mov_ri64(RCX, i64::from(THUNK_STATE_UNFORCED));
            asm.store_m32(R8, 8, RCX);
            asm.jmp_label(unwind_error_pending);
            asm.bind(check_err_cont);
            if has_thunk_yield {
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.load_m64(RCX, R8, DATA_OFF_FORCE_CONT_LEN as i32);
                asm.load_m64(RDX, RBP, -56);
                asm.cmp_rr(RCX, RDX);
                asm.jcc_label(Cc::Be, err_ret_zero);
                emit_pop_cont_x64(asm);
                asm.load_m64(RDI, RBP, -8);
                asm.mov_ri64(RCX, i64::from(THUNK_STATE_UNFORCED));
                asm.store_m32(RDI, 8, RCX); // captures, meta, code_ptr untouched
                asm.jmp_label(unwind_error_pending);
            }

            asm.bind(err_ret_zero);
            asm.mov_ri64(RAX, 0);
            asm.epilogue();
            asm.rt_ret(is_win);
        }

        asm.bind(force_ret_orig);
        asm.mov_rr(RAX, RDI);
        asm.epilogue();
        asm.rt_ret(is_win);

        asm.bind(force_ret_dup);
        asm.store_m64(RBP, -8, RDI);
        asm.rt_call_sym("__mimoid_dup", is_win);
        asm.load_m64(RAX, RBP, -8);
        asm.epilogue();
        asm.rt_ret(is_win);
    }

    // 6c. __mimoid_wrap_tramp_done(val: rdi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_wrap_tramp_done".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    asm.rt_prologue(16, is_win);
    asm.store_m64(RBP, -8, RDI);
    if let Some(slot) = bounce_slot {
        asm.lea_rip(RAX, RelocTarget::Data(slot));
    } else {
        asm.mov_ri64(RDI, 24);
        asm.rt_call_sym("__mimoid_alloc", is_win);
    }
    asm.mov_ri64(RCX, 1);
    asm.store_m32(RAX, 0, RCX);
    asm.mov_ri64(RCX, i64::from(TAG_TRAMP_DONE));
    asm.store_m32(RAX, 4, RCX);
    asm.mov_ri64(RCX, 1);
    asm.store_m32(RAX, 8, RCX);
    asm.mov_ri64(RCX, 0);
    asm.store_m32(RAX, 12, RCX);
    asm.load_m64(RCX, RBP, -8);
    asm.store_m64(RAX, 16, RCX);
    asm.epilogue();
    asm.rt_ret(is_win);

    // 6c. __mimoid_apply1_step(clo: rdi, arg: rsi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_apply1_step".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    asm.rt_prologue(16, is_win);
    let step_clo_ok = asm.new_label();
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::Ne, step_clo_ok);
    asm.mov_ri64(RDI, 0);
    asm.epilogue();
    asm.rt_jmp_sym("__mimoid_wrap_tramp_done", true, is_win);
    asm.bind(step_clo_ok);
    asm.load_m32z_to_64(RAX, RDI, 8);
    asm.load_m32z_to_64(RCX, RDI, 12);
    asm.mov_ri64(R8, 0x7FFF_FFFF);
    asm.and_rr(RCX, R8);
    asm.mov_rr(RDX, RAX);
    asm.add_ri32(RDX, 1);
    asm.cmp_rr(RDX, RCX);
    let step_partial = asm.new_label();
    asm.jcc_label(Cc::L, step_partial);
    asm.load_m64(RAX, RDI, 24); // step_adapter_ptr (u64, 0 if none)
    let step_val_call = asm.new_label();
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, step_val_call);
    if is_win {
        asm.mov_rr(RCX, RDI);
        asm.mov_rr(RDX, RSI);
    }
    asm.epilogue();
    asm.jmp_r(RAX);
    asm.bind(step_val_call);
    asm.load_m64(RAX, RDI, 16); // adapter_ptr
    if is_win {
        asm.mov_rr(RCX, RDI);
        asm.mov_rr(RDX, RSI);
    }
    asm.call_r(RAX);
    asm.mov_rr(RDI, RAX);
    asm.epilogue();
    asm.rt_jmp_sym("__mimoid_wrap_tramp_done", true, is_win);
    asm.bind(step_partial);
    asm.rt_call_sym("__mimoid_apply1", is_win);
    asm.mov_rr(RDI, RAX);
    asm.epilogue();
    asm.rt_jmp_sym("__mimoid_wrap_tramp_done", true, is_win);

    // 7. __mimoid_list_length(xs: rdi) -> rax
    if list_helpers.length {
        symbols.push(NativeSymbol {
            name: "__mimoid_list_length".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.rt_enter(is_win);
        asm.mov_ri64(RAX, 0);
        let ll_loop = asm.new_label();
        let ll_done = asm.new_label();
        asm.bind(ll_loop);
        asm.test_rr(RDI, RDI);
        asm.jcc_label(Cc::E, ll_done);
        asm.load_m32z_to_64(RCX, RDI, 4);
        asm.test_rr(RCX, RCX);
        asm.jcc_label(Cc::E, ll_done);
        asm.add_ri32(RAX, 1);
        asm.load_m64(RDI, RDI, 24);
        asm.jmp_label(ll_loop);
        asm.bind(ll_done);
        asm.rt_ret(is_win);
    }

    // 8. __mimoid_list_reverse(xs: rdi) -> rax
    if list_helpers.reverse {
        symbols.push(NativeSymbol {
            name: "__mimoid_list_reverse".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.rt_enter(is_win);
        asm.rt_prologue(32, is_win);
        asm.store_m64(RBP, -8, RDI);
        asm.mov_ri64(RDI, 16);
        asm.rt_call_sym("__mimoid_alloc", is_win);
        asm.mov_ri64(RCX, 1);
        asm.store_m32(RAX, 0, RCX);
        asm.store_m64(RBP, -16, RAX);
        let lr_loop = asm.new_label();
        let lr_done = asm.new_label();
        asm.bind(lr_loop);
        asm.load_m64(R8, RBP, -8);
        asm.test_rr(R8, R8);
        asm.jcc_label(Cc::E, lr_done);
        asm.load_m32z_to_64(RCX, R8, 4);
        asm.test_rr(RCX, RCX);
        asm.jcc_label(Cc::E, lr_done);
        asm.mov_ri64(RDI, 32);
        asm.rt_call_sym("__mimoid_alloc", is_win);
        asm.mov_ri64(RCX, 1);
        asm.store_m32(RAX, 0, RCX);
        asm.store_m32(RAX, 4, RCX);
        asm.mov_ri64(RCX, 2);
        asm.store_m32(RAX, 8, RCX);
        asm.load_m64(R8, RBP, -8);
        asm.load_m64(RCX, R8, 16);
        asm.store_m64(RAX, 16, RCX);
        asm.load_m64(RDX, RBP, -16);
        asm.store_m64(RAX, 24, RDX);
        asm.store_m64(RBP, -16, RAX);
        asm.load_m64(RCX, R8, 24);
        asm.store_m64(RBP, -8, RCX);
        asm.jmp_label(lr_loop);
        asm.bind(lr_done);
        asm.load_m64(RAX, RBP, -16);
        asm.epilogue();
        asm.rt_ret(is_win);
    }

    // 9. __mimoid_list_range(a: rdi, b: rsi) -> rax
    if list_helpers.range {
        symbols.push(NativeSymbol {
            name: "__mimoid_list_range".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.rt_enter(is_win);
        asm.rt_prologue(32, is_win);
        asm.store_m64(RBP, -8, RDI);
        asm.store_m64(RBP, -16, RSI);
        let rg_fail = asm.new_label();
        if metering_active {
            asm.cmp_rr(RSI, RDI);
            let rg_empty = asm.new_label();
            asm.jcc_label(Cc::L, rg_empty);
            asm.mov_rr(R10, RSI);
            asm.sub_rr(R10, RDI);
            asm.add_ri32(R10, 1);
            asm.mov_rr(RDI, R10);
            asm.rt_call_sym("__mimoid_consume_fuel", is_win);
            asm.test_rr(RAX, RAX);
            asm.jcc_label(Cc::Ne, rg_fail);
            asm.bind(rg_empty);
        }
        asm.mov_ri64(RDI, 16);
        asm.rt_call_sym("__mimoid_alloc", is_win);
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, rg_fail);
        asm.mov_ri64(RCX, 1);
        asm.store_m32(RAX, 0, RCX);
        asm.store_m64(RBP, -24, RAX);
        let rg_loop = asm.new_label();
        let rg_done = asm.new_label();
        asm.bind(rg_loop);
        asm.load_m64(RCX, RBP, -16); // cur
        asm.load_m64(RDX, RBP, -8); // a
        asm.cmp_rr(RCX, RDX);
        asm.jcc_label(Cc::L, rg_done);
        // Box cur into [RBP - 32]
        asm.mov_rr(RDX, RCX);
        asm.shl_ri(RDX, 1);
        asm.mov_rr(RAX, RDX);
        asm.sar_ri(RAX, 1);
        asm.cmp_rr(RAX, RCX);
        let rg_box_alloc = asm.new_label();
        let rg_box_ready = asm.new_label();
        asm.jcc_label(Cc::Ne, rg_box_alloc);
        asm.mov_ri64(RAX, 1);
        asm.or_rr(RDX, RAX);
        asm.store_m64(RBP, -32, RDX);
        asm.jmp_label(rg_box_ready);
        asm.bind(rg_box_alloc);
        asm.mov_ri64(RDI, 24);
        asm.rt_call_sym("__mimoid_alloc", is_win);
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, rg_fail);
        asm.mov_ri64(RCX, 1);
        asm.store_m32(RAX, 0, RCX);
        asm.mov_ri64(RCX, i64::from(TAG_BOXED_I64));
        asm.store_m32(RAX, 4, RCX);
        asm.mov_ri64(RCX, 1);
        asm.store_m32(RAX, 8, RCX);
        asm.mov_ri64(RCX, 0);
        asm.store_m32(RAX, 12, RCX);
        asm.load_m64(RCX, RBP, -16);
        asm.store_m64(RAX, 16, RCX);
        asm.store_m64(RBP, -32, RAX);
        asm.bind(rg_box_ready);
        asm.mov_ri64(RDI, 32);
        asm.rt_call_sym("__mimoid_alloc", is_win);
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, rg_fail);
        asm.mov_ri64(RCX, 1);
        asm.store_m32(RAX, 0, RCX);
        asm.store_m32(RAX, 4, RCX);
        asm.mov_ri64(RCX, 2);
        asm.store_m32(RAX, 8, RCX);
        asm.load_m64(RCX, RBP, -32);
        asm.store_m64(RAX, 16, RCX);
        asm.load_m64(RDX, RBP, -24);
        asm.store_m64(RAX, 24, RDX);
        asm.store_m64(RBP, -24, RAX);
        asm.load_m64(RCX, RBP, -16);
        asm.sub_ri32(RCX, 1);
        asm.store_m64(RBP, -16, RCX);
        asm.jmp_label(rg_loop);
        asm.bind(rg_done);
        asm.load_m64(RAX, RBP, -24);
        asm.epilogue();
        asm.rt_ret(is_win);
        asm.bind(rg_fail);
        asm.mov_ri64(RAX, 0);
        asm.epilogue();
        asm.rt_ret(is_win);
    }

    // 10. Host & metering ABI control helpers (only emitted when needed to keep pure builds zero-overhead).
    if is_library || has_host_calls {
        push_rt(symbols, "__mimoid_set_host_ctx", asm.pos());
        asm.rt_enter(is_win);
        asm.lea_rip(R8, RelocTarget::Data(0));
        asm.store_m64(R8, DATA_OFF_HOST_CTX as i32, RDI);
        asm.store_m64(R8, DATA_OFF_HOST_FN as i32, RSI);
        asm.rt_ret(is_win);
    }
    if let Some(slot) = thunk_wait {
        push_rt(symbols, "__mimoid_set_thunk_wait", asm.pos());
        asm.rt_enter(is_win);
        asm.lea_rip(R8, RelocTarget::Data(slot));
        asm.store_m64(R8, 0, RDI);
        asm.rt_ret(is_win);
        push_rt(symbols, swap_thread_state_sym(safepoint_state), asm.pos());
        asm.rt_enter(is_win);
        emit_swap_thread_state_x64(asm, initial_depth(opts), safepoint_state, is_win);
    }
    if let Some(base) = safepoint_state {
        push_rt(symbols, "__mimoid_safepoint_flag", asm.pos());
        asm.rt_enter(is_win);
        asm.lea_rip(RAX, RelocTarget::Data(base + SAFEPOINT_REQUEST_OFF));
        asm.rt_ret(is_win);
        push_rt(symbols, "__mimoid_set_safepoint", asm.pos());
        asm.rt_enter(is_win);
        if let Some(slot) = safepoint_fn {
            asm.lea_rip(R8, RelocTarget::Data(slot));
            asm.store_m64(R8, 0, RDI);
        }
        asm.rt_ret(is_win);
        push_rt(symbols, "__mimoid_raise_exc", asm.pos());
        asm.rt_enter(is_win);
        asm.lea_rip(R8, RelocTarget::Data(0));
        asm.store_m64(R8, DATA_OFF_EXC_VAL as i32, RDI);
        asm.mov_ri64(RCX, 1);
        asm.store_m64(R8, DATA_OFF_EXC_ACTIVE as i32, RCX);
        asm.rt_ret(is_win);
    }

    if is_library || metering_active {
        push_rt(symbols, "__mimoid_reset_heap", asm.pos());
        asm.rt_enter(is_win);
        if let Some((state, _)) = cycle {
            // The candidates go with the heap; the pages of the list stay (ADR 0209).
            asm.mov_ri64(R9, 0);
            for w in CYCLE_RESET_WORDS {
                asm.lea_rip(R8, RelocTarget::Data(state + w as usize * 8));
                asm.store_m64(R8, 0, R9);
            }
        }
        if has_spans || as_exe {
            asm.rt_prologue(16, is_win);
            asm.lea_rip(R8, RelocTarget::Data(0));
            asm.load_m64(R9, R8, DATA_OFF_ARENA_HEAD as i32);
            let arena_loop = asm.new_label();
            let arena_done = asm.new_label();
            asm.bind(arena_loop);
            asm.test_rr(R9, R9);
            asm.jcc_label(Cc::E, arena_done);
            asm.load_m64(RAX, R9, 0); // next_arena
            asm.store_m64(RBP, -8, RAX);
            asm.load_m64(RSI, R9, 8); // arena_bytes
            asm.mov_rr(RDI, R9);
            emit_os_unmap_x64(asm, os);
            asm.load_m64(R9, RBP, -8);
            asm.jmp_label(arena_loop);
            asm.bind(arena_done);
            asm.lea_rip(R8, RelocTarget::Data(0));
            asm.mov_ri64(R9, 0);
            asm.store_m64(R8, DATA_OFF_HEAP_BASE as i32, R9);
            asm.store_m64(R8, DATA_OFF_HEAP_CUR as i32, R9);
            asm.store_m64(R8, DATA_OFF_HEAP_END as i32, R9);
            asm.store_m64(R8, DATA_OFF_ARENA_HEAD as i32, R9);
            asm.store_m64(R8, DATA_OFF_HEAP_USED as i32, R9);
            asm.store_m64(R8, DATA_OFF_ERR as i32, R9);
            if has_exceptions {
                // The last guard against an exception flag left behind (ADR 0193).
                asm.store_m64(R8, DATA_OFF_EXC_ACTIVE as i32, R9);
                asm.store_m64(R8, DATA_OFF_EXC_VAL as i32, R9);
            }
            if has_spans {
                for i in 0..NATIVE_FREELIST_BIN_SIZES.len() {
                    asm.store_m64(R8, (DATA_OFF_FREELIST_BINS + i * 8) as i32, R9);
                }
                emit_unmap_list_x64(asm, os, DATA_OFF_SPAN_ALL, SP_ALL_NEXT, Some(SP_BYTES));
                emit_unmap_list_x64(asm, os, DATA_OFF_BIG_HEAD, 0, Some(16));
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.mov_ri64(R9, 0);
                for off in (DATA_OFF_SPAN_HEADS..DATA_OFF_FORCE_CONT_SPARE).step_by(8) {
                    asm.store_m64(R8, off as i32, R9);
                }
            }
            if has_thunk_yield && !is_mt {
                emit_reset_cont_x64(asm, os);
            }
            emit_reset_cyclic_state_x64(asm, &rodata.cyclic);
            asm.epilogue();
            asm.rt_ret(is_win);
        } else if has_thunk_yield && !is_mt {
            asm.rt_prologue(16, is_win);
            asm.lea_rip(R8, RelocTarget::Data(0));
            asm.load_m64(R9, R8, DATA_OFF_HEAP_BASE as i32);
            asm.store_m64(R8, DATA_OFF_HEAP_CUR as i32, R9);
            asm.mov_ri64(R9, 0);
            asm.store_m64(R8, DATA_OFF_HEAP_USED as i32, R9);
            asm.store_m64(R8, DATA_OFF_ERR as i32, R9);
            if has_exceptions {
                // The last guard against an exception flag left behind (ADR 0193).
                asm.store_m64(R8, DATA_OFF_EXC_ACTIVE as i32, R9);
                asm.store_m64(R8, DATA_OFF_EXC_VAL as i32, R9);
            }
            emit_reset_cont_x64(asm, os);
            emit_reset_cyclic_state_x64(asm, &rodata.cyclic);
            asm.epilogue();
            asm.rt_ret(is_win);
        } else {
            asm.lea_rip(R8, RelocTarget::Data(0));
            asm.load_m64(R9, R8, DATA_OFF_HEAP_BASE as i32);
            asm.store_m64(R8, DATA_OFF_HEAP_CUR as i32, R9);
            asm.mov_ri64(R9, 0);
            asm.store_m64(R8, DATA_OFF_HEAP_USED as i32, R9);
            asm.store_m64(R8, DATA_OFF_ERR as i32, R9);
            if has_exceptions {
                // The last guard against an exception flag left behind (ADR 0193).
                asm.store_m64(R8, DATA_OFF_EXC_ACTIVE as i32, R9);
                asm.store_m64(R8, DATA_OFF_EXC_VAL as i32, R9);
            }
            emit_reset_cyclic_state_x64(asm, &rodata.cyclic);
            asm.rt_ret(is_win);
        }

        push_rt(symbols, "__mimoid_set_limits", asm.pos());
        asm.rt_enter(is_win);
        asm.lea_rip(R8, RelocTarget::Data(0));
        asm.mov_ri64(R9, 1);
        asm.store_m64(R8, DATA_OFF_INITED as i32, R9);
        asm.store_m64(R8, DATA_OFF_FUEL as i32, RDI);
        let set_depth_ok = asm.new_label();
        asm.test_rr(RSI, RSI);
        asm.jcc_label(Cc::Ne, set_depth_ok);
        asm.mov_ri64(RSI, i64::MAX);
        asm.bind(set_depth_ok);
        asm.store_m64(R8, DATA_OFF_DEPTH as i32, RSI);
        asm.mov_ri64(R9, 0);
        asm.store_m64(R8, DATA_OFF_HEAP_USED as i32, R9);
        asm.store_m64(R8, DATA_OFF_HEAP_LIMIT as i32, RDX);
        asm.store_m64(R8, DATA_OFF_ERR as i32, R9);
        asm.store_m64(R8, DATA_OFF_ERR_ORIGIN as i32, R9);
        asm.rt_ret(is_win);

        push_rt(symbols, "__mimoid_remaining_fuel", asm.pos());
        asm.rt_enter(is_win);
        emit_ensure_limits_x64(asm, opts);
        asm.load_m64(RAX, R8, DATA_OFF_FUEL as i32);
        asm.rt_ret(is_win);

        push_rt(symbols, "__mimoid_last_error", asm.pos());
        asm.rt_enter(is_win);
        asm.lea_rip(R8, RelocTarget::Data(0));
        asm.load_m64(RAX, R8, DATA_OFF_ERR as i32);
        asm.rt_ret(is_win);

        // __mimoid_last_error_origin() -> origin of the last error, or -1 (ADR 0161).
        push_rt(symbols, "__mimoid_last_error_origin", asm.pos());
        asm.rt_enter(is_win);
        asm.lea_rip(R8, RelocTarget::Data(0));
        asm.load_m64(RAX, R8, DATA_OFF_ERR_ORIGIN as i32);
        asm.sub_ri32(RAX, 1);
        asm.rt_ret(is_win);

        push_rt(symbols, "__mimoid_heap_in_use", asm.pos());
        asm.rt_enter(is_win);
        asm.lea_rip(R8, RelocTarget::Data(0));
        asm.load_m64(RAX, R8, DATA_OFF_HEAP_USED as i32);
        asm.rt_ret(is_win);
    }

    if metering_active {
        symbols.push(NativeSymbol {
            name: "__mimoid_consume_fuel".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.rt_enter(is_win);
        emit_ensure_limits_x64(asm, opts);
        asm.load_m64(R9, R8, DATA_OFF_ERR as i32);
        let fuel_err = asm.new_label();
        asm.test_rr(R9, R9);
        asm.jcc_label(Cc::Ne, fuel_err);
        asm.load_m64(R9, R8, DATA_OFF_FUEL as i32);
        asm.sub_rr(R9, RDI);
        asm.store_m64(R8, DATA_OFF_FUEL as i32, R9);
        asm.cmp_ri32(R9, 0);
        let fuel_ok = asm.new_label();
        asm.jcc_label(Cc::G, fuel_ok);
        asm.mov_ri64(R9, NATIVE_ERR_STEP_LIMIT as i64);
        asm.store_m64(R8, DATA_OFF_ERR as i32, R9);
        asm.bind(fuel_err);
        if opts.limits.trap_mode == TrapMode::WasmTrap {
            asm.ud2();
        } else {
            asm.mov_ri64(RAX, 1);
            asm.rt_ret(is_win);
        }
        asm.bind(fuel_ok);
        asm.mov_ri64(RAX, 0);
        asm.rt_ret(is_win);

        symbols.push(NativeSymbol {
            name: "__mimoid_enter_depth".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.rt_enter(is_win);
        emit_ensure_limits_x64(asm, opts);
        asm.load_m64(R9, R8, DATA_OFF_ERR as i32);
        let depth_err = asm.new_label();
        asm.test_rr(R9, R9);
        asm.jcc_label(Cc::Ne, depth_err);
        asm.load_m64(R9, R8, DATA_OFF_DEPTH as i32);
        asm.cmp_ri32(R9, 0);
        let depth_avail = asm.new_label();
        asm.jcc_label(Cc::G, depth_avail);
        asm.mov_ri64(R9, NATIVE_ERR_DEPTH_LIMIT as i64);
        asm.store_m64(R8, DATA_OFF_ERR as i32, R9);
        asm.bind(depth_err);
        if opts.limits.trap_mode == TrapMode::WasmTrap {
            asm.ud2();
        } else {
            asm.mov_ri64(RAX, 1);
            asm.rt_ret(is_win);
        }
        asm.bind(depth_avail);
        asm.sub_ri32(R9, 1);
        asm.store_m64(R8, DATA_OFF_DEPTH as i32, R9);
        asm.mov_ri64(RAX, 0);
        asm.rt_ret(is_win);

        symbols.push(NativeSymbol {
            name: "__mimoid_leave_depth".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.rt_enter(is_win);
        asm.lea_rip(R8, RelocTarget::Data(0));
        asm.load_m64(R9, R8, DATA_OFF_DEPTH as i32);
        asm.add_ri32(R9, 1);
        asm.store_m64(R8, DATA_OFF_DEPTH as i32, R9);
        asm.rt_ret(is_win);
    }

    if has_exact_ops {
        emit_exact_int_x64_helpers(asm, symbols, is_win);
    }
    if has_str_ext_prims {
        emit_str_ext_x64_helpers(asm, symbols, is_win);
    }
    if has_mut_ops {
        let candidates = cycle.is_some_and(|(_, s)| s.refs);
        emit_mut_x64_helpers(asm, symbols, is_win, unshares_arrays, candidates);
    }
}

/// With `candidates`, new cells take part in the cycle collection (ADR 0209).
fn emit_mut_x64_helpers(
    asm: &mut X64Asm,
    symbols: &mut Vec<NativeSymbol>,
    is_win: bool,
    unshares: bool,
    candidates: bool,
) {
    // __mimoid_ref_new(init: rdi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_ref_new".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    asm.rt_prologue(16, is_win);
    asm.store_m64(RBP, -8, RBX);
    asm.mov_rr(RBX, RDI);
    asm.rt_call_sym("__mimoid_dup", is_win);
    asm.mov_ri64(RDI, 24);
    asm.rt_call_sym("__mimoid_alloc", is_win);
    let rn_ret = asm.new_label();
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, rn_ret);
    asm.mov_ri64(RCX, 1);
    asm.store_m32(RAX, 0, RCX);
    // A candidate is an array of one element: that layout has room for its place in the list.
    let [tag, len, mask] = if candidates {
        [TAG_MUTARRAY, 1, 0]
    } else {
        [TAG_MUTREF, 0, 1]
    };
    asm.mov_ri64(RCX, i64::from(tag));
    asm.store_m32(RAX, 4, RCX);
    asm.mov_ri64(RCX, i64::from(len));
    asm.store_m32(RAX, 8, RCX);
    asm.mov_ri64(RCX, i64::from(mask));
    asm.store_m32(RAX, 12, RCX);
    asm.store_m64(RAX, 16, RBX);
    if candidates {
        asm.mov_rr(RBX, RAX);
        asm.mov_rr(RDI, RAX);
        asm.rt_call_sym(CYCLE_NEW_SYM, is_win);
        asm.mov_rr(RAX, RBX);
    }
    asm.bind(rn_ret);
    asm.load_m64(RBX, RBP, -8);
    asm.epilogue();
    asm.rt_ret(is_win);

    // __mimoid_ref_get(r: rdi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_ref_get".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    let rg_nz = asm.new_label();
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::Ne, rg_nz);
    asm.mov_ri64(RAX, 0);
    asm.rt_ret(is_win);
    asm.bind(rg_nz);
    asm.rt_prologue(16, is_win);
    asm.store_m64(RBP, -8, RBX);
    asm.load_m64(RBX, RDI, 16);
    asm.mov_rr(RDI, RBX);
    asm.rt_call_sym("__mimoid_dup", is_win);
    asm.mov_rr(RAX, RBX);
    asm.load_m64(RBX, RBP, -8);
    asm.epilogue();
    asm.rt_ret(is_win);

    // __mimoid_ref_set(r: rdi, val: rsi) -> rax (0)
    symbols.push(NativeSymbol {
        name: "__mimoid_ref_set".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    let rs_nz = asm.new_label();
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::Ne, rs_nz);
    asm.mov_ri64(RAX, 0);
    asm.rt_ret(is_win);
    asm.bind(rs_nz);
    asm.rt_prologue(16, is_win);
    asm.store_m64(RBP, -8, RBX);
    asm.store_m64(RBP, -16, R12);
    asm.mov_rr(RBX, RDI);
    asm.mov_rr(R12, RSI);
    asm.mov_rr(RDI, R12);
    asm.rt_call_sym("__mimoid_dup", is_win);
    asm.load_m64(RDI, RBX, 16);
    asm.rt_call_sym("__mimoid_drop", is_win);
    asm.store_m64(RBX, 16, R12);
    asm.mov_ri64(RAX, 0);
    asm.load_m64(RBX, RBP, -8);
    asm.load_m64(R12, RBP, -16);
    asm.epilogue();
    asm.rt_ret(is_win);

    // __mimoid_array_new(len: rdi, init: rsi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_array_new".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    asm.rt_prologue(32, is_win);
    asm.store_m64(RBP, -8, RBX);
    asm.store_m64(RBP, -16, R12);
    asm.store_m64(RBP, -24, R13);
    asm.store_m64(RBP, -32, R14);
    asm.mov_rr(RBX, RDI); // len
    asm.mov_rr(R12, RSI); // init
    asm.shl_ri(RDI, 3);
    asm.add_ri32(RDI, 16);
    emit_check_len_x64(asm, RBX);
    asm.rt_call_sym("__mimoid_alloc", is_win);
    let an_ret = asm.new_label();
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, an_ret);
    asm.mov_rr(R13, RAX); // ptr
    asm.mov_ri64(RCX, 1);
    asm.store_m32(R13, 0, RCX);
    asm.mov_ri64(RCX, i64::from(TAG_MUTARRAY));
    asm.store_m32(R13, 4, RCX);
    asm.store_m32(R13, 8, RBX);
    asm.mov_ri64(RCX, 0);
    asm.store_m32(R13, 12, RCX);
    let an_done = asm.new_label();
    asm.test_rr(RBX, RBX);
    asm.jcc_label(Cc::E, an_done);
    asm.mov_ri64(R14, 0);
    let an_loop = asm.new_label();
    asm.bind(an_loop);
    asm.mov_rr(RDI, R12);
    asm.rt_call_sym("__mimoid_dup", is_win);
    asm.mov_rr(RCX, R14);
    asm.shl_ri(RCX, 3);
    asm.add_rr(RCX, R13);
    asm.store_m64(RCX, 16, R12);
    asm.add_ri32(R14, 1);
    asm.cmp_rr(R14, RBX);
    asm.jcc_label(Cc::B, an_loop);
    asm.bind(an_done);
    if candidates {
        asm.mov_rr(RDI, R13);
        asm.rt_call_sym(CYCLE_NEW_SYM, is_win);
    }
    asm.mov_rr(RAX, R13);
    asm.bind(an_ret);
    asm.load_m64(RBX, RBP, -8);
    asm.load_m64(R12, RBP, -16);
    asm.load_m64(R13, RBP, -24);
    asm.load_m64(R14, RBP, -32);
    asm.epilogue();
    asm.rt_ret(is_win);

    if unshares {
        // __mimoid_array_unshare(arr: rdi) -> rax
        symbols.push(NativeSymbol {
            name: crate::ARRAY_UNSHARE_SYM.to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        asm.rt_enter(is_win);
        let same = asm.new_label();
        asm.test_rr(RDI, RDI);
        asm.jcc_label(Cc::E, same);
        asm.load_m32z_to_64(RAX, RDI, 0);
        // The count of a candidate is 0x8000_0000 + n (ADR 0209).
        asm.shl_ri(RAX, 33);
        asm.mov_ri64(RCX, 1 << 33);
        asm.cmp_rr(RAX, RCX);
        asm.jcc_label(Cc::E, same);
        asm.rt_prologue(48, is_win);
        asm.store_m64(RBP, -8, RBX);
        asm.store_m64(RBP, -16, R12);
        asm.store_m64(RBP, -24, R13);
        asm.store_m64(RBP, -32, R14);
        asm.store_m64(RBP, -40, R15);
        asm.mov_rr(RBX, RDI); // arr
        asm.load_m32z_to_64(R12, RBX, 8); // len
        asm.mov_rr(RDI, R12);
        asm.mov_ri64(RSI, 0);
        asm.rt_call_sym("__mimoid_array_new", is_win);
        asm.mov_rr(R13, RAX); // copy, or 0 without the memory
        let au_done = asm.new_label();
        asm.test_rr(R13, R13);
        asm.jcc_label(Cc::E, au_done);
        asm.test_rr(R12, R12);
        asm.jcc_label(Cc::E, au_done);
        asm.mov_ri64(R14, 0);
        let au_loop = asm.new_label();
        asm.bind(au_loop);
        asm.mov_rr(RCX, R14);
        asm.shl_ri(RCX, 3);
        asm.add_rr(RCX, RBX);
        asm.load_m64(R15, RCX, 16);
        asm.mov_rr(RDI, R15);
        asm.rt_call_sym("__mimoid_dup", is_win);
        asm.mov_rr(RCX, R14);
        asm.shl_ri(RCX, 3);
        asm.add_rr(RCX, R13);
        asm.store_m64(RCX, 16, R15);
        asm.add_ri32(R14, 1);
        asm.cmp_rr(R14, R12);
        asm.jcc_label(Cc::B, au_loop);
        asm.bind(au_done);
        asm.mov_rr(RDI, RBX);
        asm.rt_call_sym("__mimoid_drop", is_win);
        asm.mov_rr(RAX, R13);
        asm.load_m64(RBX, RBP, -8);
        asm.load_m64(R12, RBP, -16);
        asm.load_m64(R13, RBP, -24);
        asm.load_m64(R14, RBP, -32);
        asm.load_m64(R15, RBP, -40);
        asm.epilogue();
        asm.rt_ret(is_win);
        asm.bind(same);
        asm.mov_rr(RAX, RDI);
        asm.rt_ret(is_win);
    }

    // __mimoid_array_get(arr: rdi, idx: rsi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_array_get".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    let ag_oob = asm.new_label();
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::E, ag_oob);
    asm.cmp_ri32(RSI, 0);
    asm.jcc_label(Cc::L, ag_oob);
    asm.load_m32z_to_64(RCX, RDI, 8);
    asm.cmp_rr(RSI, RCX);
    asm.jcc_label(Cc::Ge, ag_oob);
    asm.rt_prologue(16, is_win);
    asm.store_m64(RBP, -8, RBX);
    asm.mov_rr(RCX, RSI);
    asm.shl_ri(RCX, 3);
    asm.add_rr(RCX, RDI);
    asm.load_m64(RBX, RCX, 16);
    asm.mov_rr(RDI, RBX);
    asm.rt_call_sym("__mimoid_dup", is_win);
    asm.mov_rr(RAX, RBX);
    asm.load_m64(RBX, RBP, -8);
    asm.epilogue();
    asm.rt_ret(is_win);
    asm.bind(ag_oob);
    asm.mov_ri64(RAX, 0);
    asm.rt_ret(is_win);

    // __mimoid_array_set(arr: rdi, idx: rsi, val: rdx) -> rax (0)
    symbols.push(NativeSymbol {
        name: "__mimoid_array_set".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    let as_oob = asm.new_label();
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::E, as_oob);
    asm.cmp_ri32(RSI, 0);
    asm.jcc_label(Cc::L, as_oob);
    asm.load_m32z_to_64(RCX, RDI, 8);
    asm.cmp_rr(RSI, RCX);
    asm.jcc_label(Cc::Ge, as_oob);
    asm.rt_prologue(16, is_win);
    asm.store_m64(RBP, -8, RBX);
    asm.store_m64(RBP, -16, R12);
    asm.mov_rr(RBX, RSI);
    asm.shl_ri(RBX, 3);
    asm.add_rr(RBX, RDI);
    asm.add_ri32(RBX, 16);
    asm.mov_rr(R12, RDX);
    asm.mov_rr(RDI, R12);
    asm.rt_call_sym("__mimoid_dup", is_win);
    asm.load_m64(RDI, RBX, 0);
    asm.rt_call_sym("__mimoid_drop", is_win);
    asm.store_m64(RBX, 0, R12);
    asm.mov_ri64(RAX, 0);
    asm.load_m64(RBX, RBP, -8);
    asm.load_m64(R12, RBP, -16);
    asm.epilogue();
    asm.rt_ret(is_win);
    asm.bind(as_oob);
    asm.mov_ri64(RAX, 0);
    asm.rt_ret(is_win);

    // __mimoid_bytes_new(len: rdi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_bytes_new".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    asm.rt_prologue(16, is_win);
    asm.store_m64(RBP, -8, RBX);
    asm.store_m64(RBP, -16, R12);
    asm.mov_rr(RBX, RDI);
    asm.mov_rr(RCX, RBX);
    asm.add_ri32(RCX, 7);
    asm.mov_ri64(RDX, !7i64);
    asm.and_rr(RCX, RDX);
    asm.add_ri32(RCX, 16);
    asm.mov_rr(R12, RCX);
    asm.mov_rr(RDI, RCX);
    emit_check_len_x64(asm, RBX);
    asm.rt_call_sym("__mimoid_alloc", is_win);
    let bn_ret = asm.new_label();
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, bn_ret);
    asm.mov_ri64(RCX, 1);
    asm.store_m32(RAX, 0, RCX);
    asm.mov_ri64(RCX, i64::from(TAG_BYTEARRAY));
    asm.store_m32(RAX, 4, RCX);
    asm.store_m32(RAX, 8, RBX);
    asm.mov_ri64(RCX, 0);
    asm.store_m32(RAX, 12, RCX);
    asm.mov_ri64(RCX, 16);
    let bn_zloop = asm.new_label();
    asm.bind(bn_zloop);
    asm.cmp_rr(RCX, R12);
    asm.jcc_label(Cc::Ge, bn_ret);
    asm.mov_rr(RDX, RAX);
    asm.add_rr(RDX, RCX);
    asm.mov_ri64(R8, 0);
    asm.store_m64(RDX, 0, R8);
    asm.add_ri32(RCX, 8);
    asm.jmp_label(bn_zloop);
    asm.bind(bn_ret);
    asm.load_m64(RBX, RBP, -8);
    asm.load_m64(R12, RBP, -16);
    asm.epilogue();
    asm.rt_ret(is_win);

    // __mimoid_bytes_copy(dst: rdi, dst_off: rsi, src: rdx, src_off: rcx, len: r8) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_bytes_copy".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    if is_win {
        asm.load_m64(R10, RSP, 40);
    }
    asm.rt_enter(is_win);
    if is_win {
        asm.mov_rr(R8, R10);
    }
    let bc_ret = asm.new_label();
    let bc_fwd = asm.new_label();
    let bc_fwd8 = asm.new_label();
    let bc_fwd1 = asm.new_label();
    let bc_bwd8 = asm.new_label();
    let bc_bwd1 = asm.new_label();

    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::E, bc_ret);
    asm.test_rr(RDX, RDX);
    asm.jcc_label(Cc::E, bc_ret);
    asm.cmp_ri32(R8, 0);
    asm.jcc_label(Cc::Le, bc_ret);
    asm.cmp_ri32(RSI, 0);
    asm.jcc_label(Cc::L, bc_ret);
    asm.cmp_ri32(RCX, 0);
    asm.jcc_label(Cc::L, bc_ret);

    // Bounds check dst
    asm.load_m32z_to_64(R9, RDI, 8);
    asm.cmp_rr(RSI, R9);
    asm.jcc_label(Cc::G, bc_ret);
    asm.sub_rr(R9, RSI);
    asm.cmp_rr(R8, R9);
    asm.jcc_label(Cc::G, bc_ret);

    // Bounds check src
    asm.load_m32z_to_64(R9, RDX, 8);
    asm.cmp_rr(RCX, R9);
    asm.jcc_label(Cc::G, bc_ret);
    asm.sub_rr(R9, RCX);
    asm.cmp_rr(R8, R9);
    asm.jcc_label(Cc::G, bc_ret);

    // dst_ptr = dst + 16 + dst_off, src_ptr = src + 16 + src_off
    asm.lea_m64(RDI, RDI, 16);
    asm.add_rr(RDI, RSI);
    asm.lea_m64(RDX, RDX, 16);
    asm.add_rr(RDX, RCX);
    asm.cmp_rr(RDI, RDX);
    asm.jcc_label(Cc::E, bc_ret);

    // Overlap check: backward iff dst_ptr > src_ptr && dst_ptr < src_ptr + len
    asm.jcc_label(Cc::B, bc_fwd);
    asm.mov_rr(R9, RDX);
    asm.add_rr(R9, R8);
    asm.cmp_rr(RDI, R9);
    asm.jcc_label(Cc::Ae, bc_fwd);

    // Backward copy
    asm.add_rr(RDI, R8);
    asm.add_rr(RDX, R8);
    asm.bind(bc_bwd8);
    asm.cmp_ri32(R8, 8);
    asm.jcc_label(Cc::L, bc_bwd1);
    asm.sub_ri32(RDI, 8);
    asm.sub_ri32(RDX, 8);
    asm.load_m64(R9, RDX, 0);
    asm.store_m64(RDI, 0, R9);
    asm.sub_ri32(R8, 8);
    asm.jmp_label(bc_bwd8);

    asm.bind(bc_bwd1);
    asm.test_rr(R8, R8);
    asm.jcc_label(Cc::E, bc_ret);
    asm.sub_ri32(RDI, 1);
    asm.sub_ri32(RDX, 1);
    asm.load_m8z_disp(R9, RDX, 0);
    asm.store_m8_disp(RDI, 0, R9);
    asm.sub_ri32(R8, 1);
    asm.jmp_label(bc_bwd1);

    // Forward copy
    asm.bind(bc_fwd);
    asm.bind(bc_fwd8);
    asm.cmp_ri32(R8, 8);
    asm.jcc_label(Cc::L, bc_fwd1);
    asm.load_m64(R9, RDX, 0);
    asm.store_m64(RDI, 0, R9);
    asm.add_ri32(RDI, 8);
    asm.add_ri32(RDX, 8);
    asm.sub_ri32(R8, 8);
    asm.jmp_label(bc_fwd8);

    asm.bind(bc_fwd1);
    asm.test_rr(R8, R8);
    asm.jcc_label(Cc::E, bc_ret);
    asm.load_m8z_disp(R9, RDX, 0);
    asm.store_m8_disp(RDI, 0, R9);
    asm.add_ri32(RDI, 1);
    asm.add_ri32(RDX, 1);
    asm.sub_ri32(R8, 1);
    asm.jmp_label(bc_fwd1);

    asm.bind(bc_ret);
    asm.mov_ri64(RAX, 0);
    asm.rt_ret(is_win);

    // __mimoid_bytes_fill(dst: rdi, off: rsi, len: rdx, byte_val: rcx) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_bytes_fill".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    let bf_ret = asm.new_label();
    let bf_loop = asm.new_label();

    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::E, bf_ret);
    asm.cmp_ri32(RDX, 0);
    asm.jcc_label(Cc::Le, bf_ret);
    asm.cmp_ri32(RSI, 0);
    asm.jcc_label(Cc::L, bf_ret);

    // Bounds check dst
    asm.load_m32z_to_64(R8, RDI, 8);
    asm.cmp_rr(RSI, R8);
    asm.jcc_label(Cc::G, bf_ret);
    asm.sub_rr(R8, RSI);
    asm.cmp_rr(RDX, R8);
    asm.jcc_label(Cc::G, bf_ret);

    // dst_ptr = dst + 16 + off
    asm.lea_m64(RDI, RDI, 16);
    asm.add_rr(RDI, RSI);
    asm.bind(bf_loop);
    asm.test_rr(RDX, RDX);
    asm.jcc_label(Cc::E, bf_ret);
    asm.store_m8_disp(RDI, 0, RCX);
    asm.add_ri32(RDI, 1);
    asm.sub_ri32(RDX, 1);
    asm.jmp_label(bf_loop);

    asm.bind(bf_ret);
    asm.mov_ri64(RAX, 0);
    asm.rt_ret(is_win);
}

/// Takes one from the count of the candidate in `rdi`, whose count word is in `rax`, or jumps
/// to `freed` when the word is 0. The candidate stays until the next collection, even at count
/// 0 (ADR 0209). Clobbers `rax`.
fn emit_candidate_dec_x64(
    asm: &mut X64Asm,
    settings: CycleSettings,
    has_mut_ops: bool,
    is_win: bool,
    freed: usize,
    reclaim: usize,
) {
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, freed);
    if settings.check {
        let counted = asm.new_label();
        asm.cmp_ri32(RAX, i32::MIN);
        asm.jcc_label(Cc::Ne, counted);
        asm.ud2();
        asm.bind(counted);
    }
    asm.sub_ri32(RAX, 1);
    asm.store_m32(RDI, 0, RAX);
    if settings.refs && has_mut_ops {
        // The last reference to a mutable cell.
        let stays = asm.new_label();
        asm.cmp_ri32(RAX, i32::MIN);
        asm.jcc_label(Cc::Ne, stays);
        asm.load_m32z_to_64(RAX, RDI, 4);
        asm.cmp_ri32(RAX, TAG_MUTARRAY as i32);
        asm.jcc_label(Cc::Ne, stays);
        asm.rt_prologue(16, is_win);
        asm.store_m64(RBP, -8, RDI);
        asm.rt_call_sym(CYCLE_UNLINK_SYM, is_win);
        asm.load_m64(RDI, RBP, -8);
        asm.epilogue();
        asm.jmp_label(reclaim);
        asm.bind(stays);
    }
}

/// Root ADR 0165 `dec_to_zero(rdi)`: decrements the reference count of the heap cell in `rdi`
/// and leaves the cell in `rdi` when the count reached zero, and `0` otherwise (not a heap
/// pointer, `rc <= 0`, or immortal). Clobbers `rax` and `rcx` and calls no function.
fn emit_dec_to_zero_x64(
    asm: &mut X64Asm,
    is_mt: bool,
    has_mut_ops: bool,
    is_win: bool,
    cycle: Option<CycleSettings>,
) {
    let zero = asm.new_label();
    let candidate = cycle.map(|settings| (asm.new_label(), settings));
    let done = asm.new_label();
    asm.cmp_ri32(RDI, 0xFFF);
    asm.jcc_label(Cc::Le, zero);
    asm.mov_rr(RAX, RDI);
    asm.mov_ri64(RCX, 7);
    asm.and_rr(RAX, RCX);
    asm.jcc_label(Cc::Ne, zero);
    if is_mt {
        let cas = asm.new_label();
        asm.load_m32s_to_64(RAX, RDI, 0);
        asm.bind(cas);
        asm.cmp_ri32(RAX, 0);
        asm.jcc_label(Cc::Le, zero);
        asm.cmp_ri32(RAX, i32::MAX);
        asm.jcc_label(Cc::E, zero);
        asm.mov_rr(RCX, RAX);
        asm.sub_ri32(RCX, 1);
        asm.lock_cmpxchg_m32(RDI, 0, RCX);
        asm.jcc_label(Cc::Ne, cas);
        // Only the unique thread whose CAS observed old rc == 1 reclaims the cell.
        asm.cmp_ri32(RAX, 1);
        asm.jcc_label(Cc::Ne, zero);
    } else {
        asm.load_m32s_to_64(RAX, RDI, 0);
        asm.cmp_ri32(RAX, 0);
        asm.jcc_label(Cc::Le, candidate.map_or(zero, |(l, _)| l));
        asm.cmp_ri32(RAX, i32::MAX);
        asm.jcc_label(Cc::E, zero);
        asm.sub_ri32(RAX, 1);
        asm.store_m32(RDI, 0, RAX);
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::Ne, zero);
    }
    asm.jmp_label(done);
    if let Some((candidate, settings)) = candidate {
        asm.bind(candidate);
        emit_candidate_dec_x64(asm, settings, has_mut_ops, is_win, zero, done);
    }
    asm.bind(zero);
    asm.mov_ri64(RDI, 0);
    asm.bind(done);
}

/// Root ADR 0165 `shape(cell)`: sets `base`, `n`, and `mask` so that slot `i < n` lives at
/// `cell + base + 8 i` and is dropped when `i >= 32 || (mask >> i) & 1 != 0`.
/// Clobbers `rax` and `rcx`.
fn emit_drop_shape_x64(asm: &mut X64Asm, cell: u8, base: u8, n: u8, mask: u8, has_mut_ops: bool) {
    let done = asm.new_label();
    let is_closure = asm.new_label();
    let is_tramp_more = asm.new_label();
    let is_thunk = asm.new_label();
    let is_array = asm.new_label();
    let narrow = asm.new_label();
    asm.load_m32z_to_64(RAX, cell, 4); // tag
    asm.mov_ri64(RCX, i64::from(TAG_CLOSURE));
    asm.cmp_rr(RAX, RCX);
    asm.jcc_label(Cc::E, is_closure);
    asm.mov_ri64(RCX, i64::from(TAG_TRAMP_MORE));
    asm.cmp_rr(RAX, RCX);
    asm.jcc_label(Cc::E, is_tramp_more);
    asm.mov_ri64(RCX, i64::from(TAG_THUNK));
    asm.cmp_rr(RAX, RCX);
    asm.jcc_label(Cc::E, is_thunk);
    if has_mut_ops {
        asm.mov_ri64(RCX, i64::from(TAG_MUTARRAY));
        asm.cmp_rr(RAX, RCX);
        asm.jcc_label(Cc::E, is_array);
    }

    // Other tags: fields from +16 under ptr_mask; constructors with arity > 32 trace every
    // field at index 32 and above.
    asm.mov_ri64(base, 16);
    asm.load_m32z_to_64(n, cell, 8); // arity
    asm.load_m32z_to_64(mask, cell, 12); // ptr_mask
    asm.cmp_ri32(n, 32);
    asm.jcc_label(Cc::Le, narrow);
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
        asm.mov_ri64(RCX, i64::from(non_con_tag));
        asm.cmp_rr(RAX, RCX);
        asm.jcc_label(Cc::E, narrow);
    }
    asm.jmp_label(done);
    asm.bind(narrow);
    // n = ptr_mask == 0 ? 0 : bsr(ptr_mask) + 1
    asm.mov_ri64(n, 0);
    asm.test_rr(mask, mask);
    asm.jcc_label(Cc::E, done);
    asm.bsr_rr(n, mask);
    asm.add_ri32(n, 1);
    asm.jmp_label(done);

    asm.bind(is_closure);
    asm.mov_ri64(base, 32);
    asm.load_m32z_to_64(n, cell, 8); // cap_count
    asm.mov_ri64(mask, 0xFFFF_FFFF);
    asm.jmp_label(done);

    asm.bind(is_tramp_more);
    asm.mov_ri64(base, 24);
    asm.load_m32z_to_64(n, cell, 8); // cap_count
    asm.load_m32z_to_64(RCX, cell, 12); // non_ptr_mask
    asm.mov_ri64(mask, 0xFFFF_FFFF);
    asm.xor_rr(mask, RCX);
    asm.jmp_label(done);

    if has_mut_ops {
        asm.bind(is_array);
        asm.mov_ri64(base, 16);
        asm.load_m32z_to_64(n, cell, 8); // len
        asm.mov_ri64(mask, 0xFFFF_FFFF);
        asm.jmp_label(done);
    }

    // TAG_THUNK: captures when unforced, the result when evaluated and result-traced.
    asm.bind(is_thunk);
    let not_unforced = asm.new_label();
    asm.mov_ri64(base, 24);
    asm.mov_ri64(mask, 0xFFFF_FFFF);
    asm.load_m32z_to_64(RCX, cell, 8); // state
    asm.cmp_ri32(RCX, THUNK_STATE_UNFORCED as i32);
    asm.jcc_label(Cc::Ne, not_unforced);
    asm.load_m32z_to_64(n, cell, 12); // meta
    asm.mov_ri64(RCX, 0x7FFF_FFFF);
    asm.and_rr(n, RCX); // cap_count
    asm.jmp_label(done);
    asm.bind(not_unforced);
    asm.mov_ri64(n, 0);
    asm.cmp_ri32(RCX, THUNK_STATE_EVALUATED as i32);
    asm.jcc_label(Cc::Ne, done);
    asm.load_m32z_to_64(n, cell, 12); // meta
    asm.shr_ri(n, 31); // result_traced
    asm.bind(done);
}

/// `rax = cell + base + (idx << 3)`.
fn emit_drop_slot_addr_x64(asm: &mut X64Asm, cell: u8, base: u8, idx: u8) {
    asm.mov_rr(RAX, idx);
    asm.shl_ri(RAX, 3);
    asm.add_rr(RAX, cell);
    asm.add_rr(RAX, base);
}

/// Root ADR 0165 reclamation for a cell (in `rdi`) whose reference count just reached zero:
/// the pointer-reversal walk of the ADR's "アルゴリズム" section. Before descending into a
/// child that is not in the last slot, it writes `0x8000_0000 | i` into the cell's `rc` word
/// and the parent pointer into slot `i`; the call stack depth stays constant. Ends with
/// `rt_ret`.
fn emit_drop_reclaim_x64(
    asm: &mut X64Asm,
    is_mt: bool,
    has_mut_ops: bool,
    is_win: bool,
    cycle: Option<CycleSettings>,
) {
    const B: u8 = R12;
    const I: u8 = RBX;
    const BASE: u8 = R13;
    const N: u8 = R14;
    const MASK: u8 = R15;
    const SAVED: [(u8, i32); 5] = [(RBX, -8), (R12, -16), (R13, -24), (R14, -32), (R15, -40)];
    const PARENT: i32 = -48;
    const C: i32 = -56;
    const CBASE: i32 = -64;
    const CN: i32 = -72;
    const CMASK: i32 = -80;

    asm.rt_prologue(80, is_win);
    for &(r, off) in &SAVED {
        asm.store_m64(RBP, off, r);
    }
    asm.mov_rr(B, RDI);
    asm.mov_ri64(I, 0);
    asm.mov_ri64(RAX, 0);
    asm.store_m64(RBP, PARENT, RAX);

    let reshape = asm.new_label();
    let scan = asm.new_label();
    let next = asm.new_label();
    let cell_done = asm.new_label();
    let descend = asm.new_label();
    let last = asm.new_label();
    let enter = asm.new_label();
    let exit = asm.new_label();

    asm.bind(reshape);
    emit_drop_shape_x64(asm, B, BASE, N, MASK, has_mut_ops);
    // Returning to a parent: I holds its scan word; restore the grandparent from the slot.
    asm.mov_ri64(RAX, 0x8000_0000);
    asm.test_rr(I, RAX);
    asm.jcc_label(Cc::E, scan);
    asm.xor_rr(I, RAX);
    emit_drop_slot_addr_x64(asm, B, BASE, I);
    asm.load_m64(RCX, RAX, 0);
    asm.store_m64(RBP, PARENT, RCX);
    asm.add_ri32(I, 1);

    asm.bind(scan);
    asm.cmp_rr(I, N);
    asm.jcc_label(Cc::Ae, cell_done);
    // is_ptr(i) = i >= 32 || (mask >> i) & 1
    let is_ptr = asm.new_label();
    asm.cmp_ri32(I, 32);
    asm.jcc_label(Cc::Ae, is_ptr);
    asm.mov_rr(RAX, MASK);
    asm.mov_rr(RCX, I);
    asm.shr_cl(RAX);
    asm.mov_ri64(RCX, 1);
    asm.and_rr(RAX, RCX);
    asm.jcc_label(Cc::E, next);
    asm.bind(is_ptr);
    emit_drop_slot_addr_x64(asm, B, BASE, I);
    asm.load_m64(RDI, RAX, 0);
    emit_dec_to_zero_x64(asm, is_mt, has_mut_ops, is_win, cycle);
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::E, next);
    asm.store_m64(RBP, C, RDI);
    emit_drop_shape_x64(asm, RDI, R8, R9, R10, has_mut_ops);
    asm.store_m64(RBP, CBASE, R8);
    asm.store_m64(RBP, CN, R9);
    asm.store_m64(RBP, CMASK, R10);
    asm.test_rr(R9, R9);
    asm.jcc_label(Cc::Ne, descend);
    // A child without slots is freed without descending.
    asm.rt_call_sym("__mimoid_free_cell", is_win);
    asm.jmp_label(next);

    asm.bind(descend);
    asm.mov_rr(RAX, I);
    asm.add_ri32(RAX, 1);
    asm.cmp_rr(RAX, N);
    asm.jcc_label(Cc::Ae, last);
    // Not the last slot: record the slot index and the parent, then descend.
    asm.mov_ri64(RAX, 0x8000_0000);
    asm.or_rr(RAX, I);
    asm.store_m32(B, 0, RAX);
    emit_drop_slot_addr_x64(asm, B, BASE, I);
    asm.load_m64(RCX, RBP, PARENT);
    asm.store_m64(RAX, 0, RCX);
    asm.store_m64(RBP, PARENT, B);
    asm.jmp_label(enter);
    // The last slot: nothing is left to scan in b, so free it before descending.
    asm.bind(last);
    asm.mov_rr(RDI, B);
    asm.rt_call_sym("__mimoid_free_cell", is_win);
    asm.bind(enter);
    asm.load_m64(B, RBP, C);
    asm.load_m64(BASE, RBP, CBASE);
    asm.load_m64(N, RBP, CN);
    asm.load_m64(MASK, RBP, CMASK);
    asm.mov_ri64(I, 0);
    asm.jmp_label(scan);

    asm.bind(next);
    asm.add_ri32(I, 1);
    asm.jmp_label(scan);

    asm.bind(cell_done);
    asm.mov_rr(RDI, B);
    asm.rt_call_sym("__mimoid_free_cell", is_win);
    asm.load_m64(RAX, RBP, PARENT);
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, exit);
    asm.mov_rr(B, RAX);
    asm.load_m32z_to_64(I, B, 0);
    asm.jmp_label(reshape);

    asm.bind(exit);
    for &(r, off) in &SAVED {
        asm.load_m64(r, RBP, off);
    }
    asm.epilogue();
    asm.rt_ret(is_win);
}

fn emit_heap_lock_x64(asm: &mut X64Asm) {
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.mov_ri64(R9, 1);
    let spin = asm.new_label();
    let spin_wait = asm.new_label();
    asm.bind(spin);
    asm.mov_ri64(RAX, 0);
    asm.lock_cmpxchg_m32(R8, DATA_OFF_HEAP_LOCK as i32, R9);
    let acquired = asm.new_label();
    asm.jcc_label(Cc::E, acquired);
    asm.bind(spin_wait);
    asm.pause();
    asm.load_m32z_to_64(RAX, R8, DATA_OFF_HEAP_LOCK as i32);
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::Ne, spin_wait);
    asm.jmp_label(spin);
    asm.bind(acquired);
}

fn emit_heap_unlock_x64(asm: &mut X64Asm) {
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.mov_ri64(R9, 0);
    asm.store_m32(R8, DATA_OFF_HEAP_LOCK as i32, R9);
}

const OUT_OF_MEMORY_SYM: &str = "__mimoid_out_of_memory";

/// Writes the end of the arena in RCX, if any, to its header, for `__mimoid_is_string`.
/// R8 = data. Clobbers RDX.
fn emit_end_arena_x64(asm: &mut X64Asm) {
    let none = asm.new_label();
    asm.test_rr(RCX, RCX);
    asm.jcc_label(Cc::E, none);
    asm.load_m64(RDX, R8, DATA_OFF_HEAP_CUR as i32);
    asm.store_m64(RCX, 16, RDX);
    asm.bind(none);
}

/// Maps an arena of `bytes` for an executable and keeps RDI. Leaves the data address in R8 and the
/// arena in RAX. The first block starts at 32, after `skip` bytes and its header (ADR 0239).
fn emit_exe_arena_x64(asm: &mut X64Asm, os: NativeOsKind, bytes: i64, skip: i32) {
    asm.rt_prologue(16, false);
    asm.store_m64(RBP, -8, RDI);
    asm.mov_ri64(RSI, bytes);
    let failed = asm.new_label();
    let mapped = asm.new_label();
    emit_os_map_x64(asm, os, failed);
    asm.jmp_label(mapped);
    asm.bind(failed);
    asm.jmp_sym(OUT_OF_MEMORY_SYM);
    asm.bind(mapped);
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.load_m64(RCX, R8, DATA_OFF_ARENA_HEAD as i32);
    emit_end_arena_x64(asm);
    asm.store_m64(RAX, 0, RCX); // previous arena
    asm.mov_ri64(RCX, bytes);
    asm.store_m64(RAX, 8, RCX);
    asm.store_m64(R8, DATA_OFF_ARENA_HEAD as i32, RAX);
    asm.add_rr(RCX, RAX);
    asm.store_m64(R8, DATA_OFF_HEAP_END as i32, RCX);
    asm.lea_m64(RCX, RAX, skip);
    asm.store_m64(R8, DATA_OFF_HEAP_CUR as i32, RCX);
    asm.load_m64(RDI, RBP, -8);
    asm.epilogue();
}

/// Replaces the size in RDI with one that cannot be allocated when the length in `len` does not
/// fit in the 32-bit length field of a value. A negative length does not fit.
fn emit_check_len_x64(asm: &mut X64Asm, len: u8) {
    let fits = asm.new_label();
    asm.mov_rr(RAX, len);
    asm.shr_ri(RAX, 32);
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, fits);
    asm.mov_ri64(RDI, i64::MIN);
    asm.bind(fits);
}

/// Allocates the RDI bytes, a multiple of 8, for an executable and returns from the function.
/// Falls through with RDI when the request is above `EXE_SMALL_MAX` and the program reclaims
/// (ADR 0239).
fn emit_exe_small_alloc_x64(asm: &mut X64Asm, os: NativeOsKind, switch: bool, zero: bool) {
    let above = asm.new_label();
    asm.lea_rip(R8, RelocTarget::Data(0));
    if switch {
        let reclaim = asm.new_label();
        let bump = asm.new_label();
        let first = asm.new_label();
        let late = asm.new_label();
        asm.load_m64(RCX, R8, DATA_OFF_EXE_LATE as i32);
        asm.test_rr(RCX, RCX);
        asm.jcc_label(Cc::Ne, reclaim);
        asm.bind(bump);
        asm.load_m64(RAX, R8, DATA_OFF_HEAP_CUR as i32);
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, first);
        asm.load_m64(RDX, R8, DATA_OFF_HEAP_END as i32);
        asm.sub_rr(RDX, RAX);
        asm.cmp_rr(RDI, RDX);
        asm.jcc_label(Cc::A, late);
        asm.add_rr(RDI, RAX);
        asm.store_m64(R8, DATA_OFF_HEAP_CUR as i32, RDI);
        asm.rt_ret(false);

        asm.bind(first);
        let bytes = 1i64 << EXE_FIRST_ARENA_LOG2;
        asm.mov_ri64(RDX, bytes - 32);
        asm.cmp_rr(RDI, RDX);
        asm.jcc_label(Cc::A, late);
        emit_exe_arena_x64(asm, os, bytes, 32);
        asm.store_m64(R8, DATA_OFF_EXE_FIRST as i32, RAX);
        asm.jmp_label(bump);

        // The switch: the rest of the arena stays unused, so that the next block maps a new one.
        asm.bind(late);
        asm.mov_ri64(RCX, 1);
        asm.store_m64(R8, DATA_OFF_EXE_LATE as i32, RCX);
        asm.store_m64(R8, DATA_OFF_HEAP_END as i32, RAX);
        asm.bind(reclaim);
    }
    asm.cmp_ri32(RDI, EXE_SMALL_MAX as i32);
    asm.jcc_label(Cc::A, above);
    let size_ok = asm.new_label();
    asm.cmp_ri32(RDI, 16);
    asm.jcc_label(Cc::Ae, size_ok);
    asm.mov_ri64(RDI, 16);
    asm.bind(size_ok);
    let fresh = asm.new_label();
    let slow = asm.new_label();
    asm.mov_rr(RCX, R8);
    asm.add_rr(RCX, RDI);
    asm.load_m64(RAX, RCX, DATA_OFF_EXE_BINS as i32);
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, fresh);
    asm.load_m64(RDX, RAX, 0);
    asm.store_m64(RCX, DATA_OFF_EXE_BINS as i32, RDX);
    if zero {
        let clear = asm.new_label();
        asm.mov_ri64(RDX, 0);
        asm.mov_rr(RCX, RAX);
        asm.add_rr(RDI, RAX);
        asm.bind(clear);
        asm.store_m64(RCX, 0, RDX);
        asm.add_ri32(RCX, 8);
        asm.cmp_rr(RCX, RDI);
        asm.jcc_label(Cc::B, clear);
    }
    asm.rt_ret(false);

    asm.bind(fresh);
    asm.load_m64(RAX, R8, DATA_OFF_HEAP_CUR as i32);
    asm.load_m64(RDX, R8, DATA_OFF_HEAP_END as i32);
    asm.sub_rr(RDX, RAX);
    asm.lea_m64(RCX, RDI, 8);
    asm.cmp_rr(RCX, RDX);
    asm.jcc_label(Cc::A, slow);
    asm.add_rr(RCX, RAX);
    asm.store_m64(R8, DATA_OFF_HEAP_CUR as i32, RCX);
    asm.store_m64(RAX, 0, RDI);
    asm.add_ri32(RAX, 8);
    asm.rt_ret(false);
    asm.bind(slow);
    emit_exe_arena_x64(asm, os, NATIVE_ARENA_BYTES as i64, 24);
    asm.jmp_label(fresh);
    asm.bind(above);
}

/// Maps RSI fresh zeroed bytes. Returns them in RAX, or jumps to `fail`. The stack must be aligned
/// and, on Windows, have 32 bytes of shadow space. Clobbers the caller-saved registers.
fn emit_os_map_x64(asm: &mut X64Asm, os: NativeOsKind, fail: usize) {
    if os.is_windows() {
        asm.mov_ri64(RCX, 0);
        asm.mov_rr(RDX, RSI);
        asm.mov_ri64(R8, 0x3000); // MEM_COMMIT | MEM_RESERVE
        asm.mov_ri64(R9, 0x04); // PAGE_READWRITE
        asm.call_sym("VirtualAlloc");
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, fail);
        return;
    }
    asm.mov_ri64(RDI, 0);
    asm.mov_ri64(RDX, 3); // PROT_READ | PROT_WRITE
    asm.mov_ri64(R8, -1);
    asm.mov_ri64(R9, 0);
    if os == NativeOsKind::Darwin {
        asm.mov_ri64(RCX, 0x1002); // MAP_PRIVATE | MAP_ANON
        asm.call_sym("_mmap");
    } else {
        asm.mov_ri64(R10, 0x22); // MAP_PRIVATE | MAP_ANONYMOUS
        asm.mov_ri64(RAX, 9); // __NR_mmap
        asm.syscall();
    }
    asm.mov_ri64(RCX, -4095);
    asm.cmp_rr(RAX, RCX);
    asm.jcc_label(Cc::Ae, fail);
}

/// Unmaps the RSI bytes at RDI, with the same conditions as `emit_os_map_x64`.
fn emit_os_unmap_x64(asm: &mut X64Asm, os: NativeOsKind) {
    if os.is_windows() {
        asm.mov_rr(RCX, RDI);
        asm.mov_ri64(RDX, 0);
        asm.mov_ri64(R8, 0x8000); // MEM_RELEASE
        asm.call_sym("VirtualFree");
    } else if os == NativeOsKind::Darwin {
        asm.call_sym("_munmap");
    } else {
        asm.mov_ri64(RAX, 11); // __NR_munmap
        asm.syscall();
    }
}

/// Unmaps the RSI bytes at RDI and returns, in a function without a frame. Not for Windows.
fn emit_os_unmap_tail_x64(asm: &mut X64Asm, os: NativeOsKind) {
    if os == NativeOsKind::Darwin {
        asm.jmp_sym("_munmap");
    } else {
        emit_os_unmap_x64(asm, os);
        asm.ret();
    }
}

/// Puts `node` at the front of the doubly linked list at `[R8 + head]`. Clobbers R9.
fn emit_link_x64(asm: &mut X64Asm, node: u8, next: i32, prev: i32, head: usize) {
    let first = asm.new_label();
    asm.mov_ri64(R9, 0);
    asm.store_m64(node, prev, R9);
    asm.load_m64(R9, R8, head as i32);
    asm.store_m64(node, next, R9);
    asm.test_rr(R9, R9);
    asm.jcc_label(Cc::E, first);
    asm.store_m64(R9, prev, node);
    asm.bind(first);
    asm.store_m64(R8, head as i32, node);
}

/// Unlinks `node` from the doubly linked list at `[R8 + head]`. Clobbers RAX, R9.
fn emit_unlink_x64(asm: &mut X64Asm, node: u8, next: i32, prev: i32, head: usize) {
    let is_head = asm.new_label();
    let fix_next = asm.new_label();
    let done = asm.new_label();
    asm.load_m64(RAX, node, next);
    asm.load_m64(R9, node, prev);
    asm.test_rr(R9, R9);
    asm.jcc_label(Cc::E, is_head);
    asm.store_m64(R9, next, RAX);
    asm.jmp_label(fix_next);
    asm.bind(is_head);
    asm.store_m64(R8, head as i32, RAX);
    asm.bind(fix_next);
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, done);
    asm.store_m64(RAX, prev, R9);
    asm.bind(done);
}

/// Subtracts `bytes` from the heap use at R8, stopping at 0. Clobbers RDX.
fn emit_sub_used_x64(asm: &mut X64Asm, bytes: u8) {
    let enough = asm.new_label();
    asm.load_m64(RDX, R8, DATA_OFF_HEAP_USED as i32);
    asm.sub_rr(RDX, bytes);
    asm.jcc_label(Cc::Ae, enough);
    asm.mov_ri64(RDX, 0);
    asm.bind(enough);
    asm.store_m64(R8, DATA_OFF_HEAP_USED as i32, RDX);
}

/// Unmaps every node of the list at `head`. The size is at `[node + bytes]`, or 4096.
/// Uses `[RBP - 8]`.
fn emit_unmap_list_x64(
    asm: &mut X64Asm,
    os: NativeOsKind,
    head: usize,
    next: usize,
    bytes: Option<usize>,
) {
    let top = asm.new_label();
    let done = asm.new_label();
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.load_m64(RDI, R8, head as i32);
    asm.bind(top);
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::E, done);
    asm.load_m64(RAX, RDI, next as i32);
    asm.store_m64(RBP, -8, RAX);
    match bytes {
        Some(off) => asm.load_m64(RSI, RDI, off as i32),
        None => asm.mov_ri64(RSI, 4096),
    }
    emit_os_unmap_x64(asm, os);
    asm.load_m64(RDI, RBP, -8);
    asm.jmp_label(top);
    asm.bind(done);
}

/// Unmaps the continuation chunks, with the spare one, and clears the state of forcing.
fn emit_reset_cont_x64(asm: &mut X64Asm, os: NativeOsKind) {
    let no_spare = asm.new_label();
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.load_m64(RAX, R8, DATA_OFF_FORCE_CONT_SPARE as i32);
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, no_spare);
    asm.load_m64(RCX, R8, DATA_OFF_FORCE_CONT_HEAD as i32);
    asm.store_m64(RAX, 0, RCX);
    asm.store_m64(R8, DATA_OFF_FORCE_CONT_HEAD as i32, RAX);
    asm.bind(no_spare);
    emit_unmap_list_x64(asm, os, DATA_OFF_FORCE_CONT_HEAD, 0, None);
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.mov_ri64(R9, 0);
    for off in [
        DATA_OFF_FORCE_CONT_SPARE,
        DATA_OFF_FORCE_YIELD_CHILD,
        DATA_OFF_FORCE_YIELD_CONT,
        DATA_OFF_FORCE_CONT_HEAD,
        DATA_OFF_FORCE_CONT_LEN,
    ] {
        asm.store_m64(R8, off as i32, R9);
    }
}

/// Takes a block from a span (ADR 0222) and returns it from the function.
/// RDI = requested bytes, R10 = class bytes, R11 = 16 + class, also at `[RBP - 8]` and
/// `[RBP - 16]`. The heap lock is held.
fn emit_span_alloc_x64(
    asm: &mut X64Asm,
    os: NativeOsKind,
    is_mt: bool,
    bounds: bool,
    map_fail: usize,
) {
    let have_span = asm.new_label();
    let need_span = asm.new_label();
    let bump = asm.new_label();
    let taken = asm.new_label();
    let not_full = asm.new_label();
    let heads = (DATA_OFF_SPAN_HEADS - 128) as i32; // the class in R11 starts at 16
    asm.store_m64(RBP, -24, RDI);
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.mov_rr(R9, R11);
    asm.shl_ri(R9, 3);
    asm.add_rr(R9, R8);
    asm.add_ri32(R9, heads); // list head of the class
    asm.load_m64(RDX, R9, 0);
    asm.test_rr(RDX, RDX);
    asm.jcc_label(Cc::E, need_span);

    asm.bind(have_span);
    asm.load_m64(RAX, RDX, SP_FREE as i32);
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, bump);
    asm.load_m64(RCX, RAX, 8);
    asm.store_m64(RDX, SP_FREE as i32, RCX);
    asm.lea_m64(RDI, RAX, -16);
    asm.mov_ri64(RSI, 1); // the block may hold old bytes
    asm.jmp_label(taken);

    asm.bind(bump);
    let clean = asm.new_label();
    let dirty_done = asm.new_label();
    asm.load_m64(RDI, RDX, SP_BUMP as i32);
    asm.lea_m64(RAX, RDI, 16);
    asm.mov_rr(RCX, RAX);
    asm.add_rr(RCX, R10);
    asm.store_m64(RDX, SP_BUMP as i32, RCX);
    asm.load_m64(R11, RDX, SP_DIRTY as i32);
    asm.mov_ri64(RSI, 0);
    asm.cmp_rr(RDI, R11);
    asm.jcc_label(Cc::Ae, clean);
    asm.mov_ri64(RSI, 1);
    asm.bind(clean);
    asm.cmp_rr(RCX, R11);
    asm.jcc_label(Cc::Be, dirty_done);
    asm.store_m64(RDX, SP_DIRTY as i32, RCX);
    asm.bind(dirty_done);
    asm.mov_rr(R11, RAX);
    asm.sub_rr(R11, RDX);
    asm.shl_ri(R11, 32);
    asm.or_rr(R11, R10);
    asm.store_m64(RDI, 0, R11);

    asm.bind(taken);
    asm.mov_ri64(R11, NATIVE_ALLOC_COOKIE_SPAN as i64);
    asm.store_m64(RDI, 8, R11);
    asm.load_m64(R11, RDX, SP_LIVE as i32);
    asm.add_ri32(R11, 1);
    asm.store_m64(RDX, SP_LIVE as i32, R11);
    // A span without a free block leaves the list. It is always the head here.
    asm.load_m64(R11, RDX, SP_FREE as i32);
    asm.test_rr(R11, R11);
    asm.jcc_label(Cc::Ne, not_full);
    asm.load_m64(RCX, RDX, SP_BUMP as i32);
    asm.load_m64(R11, RDX, SP_END as i32);
    asm.cmp_rr(RCX, R11);
    asm.jcc_label(Cc::Ne, not_full);
    asm.load_m64(RCX, RDX, SP_NEXT as i32);
    asm.store_m64(R9, 0, RCX);
    asm.test_rr(RCX, RCX);
    asm.jcc_label(Cc::E, not_full);
    asm.mov_ri64(R11, 0);
    asm.store_m64(RCX, SP_PREV as i32, R11);
    asm.bind(not_full);
    asm.load_m64(R11, R8, DATA_OFF_HEAP_USED as i32);
    asm.add_rr(R11, R10);
    asm.store_m64(R8, DATA_OFF_HEAP_USED as i32, R11);
    if bounds {
        emit_update_heap_bounds_x64(asm);
    }
    if is_mt {
        emit_heap_unlock_x64(asm);
    }
    let done = asm.new_label();
    let wide = asm.new_label();
    let tail = asm.new_label();
    asm.test_rr(RSI, RSI);
    asm.jcc_label(Cc::E, done);
    asm.load_m64(RCX, RBP, -24);
    asm.add_rr(RCX, RAX); // end
    asm.mov_rr(RDX, RAX);
    asm.xorps_xmm0();
    asm.bind(wide);
    asm.lea_m64(R11, RDX, 64);
    asm.cmp_rr(R11, RCX);
    asm.jcc_label(Cc::A, tail);
    for off in [0, 16, 32, 48] {
        asm.movups_store_rdx_xmm0(off);
    }
    asm.mov_rr(RDX, R11);
    asm.jmp_label(wide);
    asm.bind(tail);
    asm.mov_ri64(R11, 0);
    let tail_loop = asm.new_label();
    asm.bind(tail_loop);
    asm.cmp_rr(RDX, RCX);
    asm.jcc_label(Cc::Ae, done);
    asm.store_m64(RDX, 0, R11);
    asm.add_ri32(RDX, 8);
    asm.jmp_label(tail_loop);
    asm.bind(done);
    asm.epilogue();
    asm.ret();

    // Take an empty span from the cache of its size, or map one.
    asm.bind(need_span);
    let sized = asm.new_label();
    let map = asm.new_label();
    let init = asm.new_label();
    asm.mov_ri64(RSI, SPAN_LARGE_BYTES as i64);
    asm.lea_m64(RDI, R8, DATA_OFF_SPAN_CACHE as i32 + 8);
    asm.cmp_ri32(R11, 32);
    asm.jcc_label(Cc::Ae, sized);
    asm.mov_ri64(RSI, SPAN_SMALL_BYTES as i64);
    asm.sub_ri32(RDI, 8);
    asm.bind(sized);
    asm.load_m64(RDX, RDI, 0);
    asm.test_rr(RDX, RDX);
    asm.jcc_label(Cc::E, map);
    let count = (DATA_OFF_SPAN_COUNT - DATA_OFF_SPAN_CACHE) as i32;
    asm.load_m64(RAX, RDX, SP_NEXT as i32);
    asm.store_m64(RDI, 0, RAX);
    asm.load_m64(RAX, RDI, count);
    asm.sub_ri32(RAX, 1);
    asm.store_m64(RDI, count, RAX);
    asm.jmp_label(init);

    asm.bind(map);
    asm.store_m64(RBP, -32, RSI);
    emit_os_map_x64(asm, os, map_fail);
    asm.mov_rr(RDX, RAX);
    asm.load_m64(RSI, RBP, -32);
    asm.load_m64(R10, RBP, -8);
    asm.load_m64(R11, RBP, -16);
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.store_m64(RDX, SP_BYTES as i32, RSI);
    emit_link_x64(
        asm,
        RDX,
        SP_ALL_NEXT as i32,
        SP_ALL_PREV as i32,
        DATA_OFF_SPAN_ALL,
    );

    asm.bind(init);
    asm.mov_rr(R9, R11);
    asm.shl_ri(R9, 3);
    asm.add_rr(R9, R8);
    asm.add_ri32(R9, heads);
    asm.mov_ri64(RAX, 0);
    asm.store_m64(RDX, SP_NEXT as i32, RAX);
    asm.store_m64(RDX, SP_PREV as i32, RAX);
    asm.store_m64(RDX, SP_FREE as i32, RAX);
    asm.store_m64(R9, 0, RDX);
    asm.store_m64(RDX, SP_CLASS as i32, R9);
    asm.lea_m64(RCX, RDX, SPAN_HDR as i32);
    asm.store_m64(RDX, SP_BUMP as i32, RCX);
    asm.mov_rr(RAX, RSI);
    asm.sub_ri32(RAX, SPAN_HDR as i32);
    asm.lea_m64(RDI, R10, 16);
    asm.mov_rr(R11, RDX);
    asm.udiv_r(RDI);
    asm.mov_rr(RDX, R11);
    asm.imul_rr(RAX, RDI);
    asm.add_rr(RAX, RCX);
    asm.store_m64(RDX, SP_END as i32, RAX);
    asm.jmp_label(have_span);
}

/// Returns a block to its span (ADR 0222) and returns from the function.
/// RDI = payload, RCX = payload - 16, R10 = `[RCX]`.
fn emit_span_free_x64(asm: &mut X64Asm, os: NativeOsKind, is_mt: bool) {
    let out = asm.new_label();
    let not_full = asm.new_label();
    let alone = asm.new_label();
    let give_back = asm.new_label();
    if is_mt {
        emit_heap_lock_x64(asm);
    }
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.mov_rr(RAX, R10);
    asm.shr_ri(RAX, 32);
    asm.mov_rr(R11, RDI);
    asm.sub_rr(R11, RAX); // span
    asm.shl_ri(R10, 32);
    asm.shr_ri(R10, 32); // class bytes
    // A freed block has no cookie and a count of 0, so that dropping it again does nothing.
    asm.mov_ri64(RAX, 0);
    asm.store_m64(RCX, 8, RAX);
    asm.store_m64(RDI, 0, RAX);
    emit_sub_used_x64(asm, R10);
    asm.load_m64(R9, R11, SP_FREE as i32);
    asm.store_m64(RDI, 8, R9);
    asm.store_m64(R11, SP_FREE as i32, RDI);
    asm.load_m64(RDX, R11, SP_LIVE as i32);
    asm.sub_ri32(RDX, 1);
    asm.store_m64(R11, SP_LIVE as i32, RDX);
    asm.test_rr(R9, R9);
    asm.jcc_label(Cc::Ne, not_full);
    asm.load_m64(RAX, R11, SP_BUMP as i32);
    asm.load_m64(R9, R11, SP_END as i32);
    asm.cmp_rr(RAX, R9);
    asm.jcc_label(Cc::Ne, not_full);
    // The span was full. Link it again. It holds 15 blocks or more, so it is not empty yet.
    asm.load_m64(R9, R11, SP_CLASS as i32);
    asm.load_m64(RAX, R9, 0);
    asm.store_m64(R11, SP_NEXT as i32, RAX);
    asm.mov_ri64(RDX, 0);
    asm.store_m64(R11, SP_PREV as i32, RDX);
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, alone);
    asm.store_m64(RAX, SP_PREV as i32, R11);
    asm.bind(alone);
    asm.store_m64(R9, 0, R11);
    asm.jmp_label(out);

    asm.bind(not_full);
    asm.test_rr(RDX, RDX);
    asm.jcc_label(Cc::Ne, out);
    // Empty. The only span of its class with space stays in place.
    let is_head = asm.new_label();
    let fix_next = asm.new_label();
    let unlinked = asm.new_label();
    let large = asm.new_label();
    asm.load_m64(RAX, R11, SP_NEXT as i32);
    asm.load_m64(R9, R11, SP_PREV as i32);
    asm.mov_rr(RCX, RAX);
    asm.or_rr(RCX, R9);
    asm.test_rr(RCX, RCX);
    asm.jcc_label(Cc::E, out);
    asm.test_rr(R9, R9);
    asm.jcc_label(Cc::E, is_head);
    asm.store_m64(R9, SP_NEXT as i32, RAX);
    asm.jmp_label(fix_next);
    asm.bind(is_head);
    asm.load_m64(RCX, R11, SP_CLASS as i32);
    asm.store_m64(RCX, 0, RAX);
    asm.bind(fix_next);
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, unlinked);
    asm.store_m64(RAX, SP_PREV as i32, R9);
    asm.bind(unlinked);
    asm.load_m64(RDX, R11, SP_BYTES as i32);
    asm.shr_ri(RDX, 20); // 1 for a large span
    asm.mov_ri64(RCX, SPAN_CACHE_MAX[1] as i64);
    asm.test_rr(RDX, RDX);
    asm.jcc_label(Cc::Ne, large);
    asm.mov_ri64(RCX, SPAN_CACHE_MAX[0] as i64);
    asm.bind(large);
    asm.shl_ri(RDX, 3);
    asm.add_rr(RDX, R8);
    asm.load_m64(RAX, RDX, DATA_OFF_SPAN_COUNT as i32);
    asm.cmp_rr(RAX, RCX);
    asm.jcc_label(Cc::Ae, give_back);
    asm.add_ri32(RAX, 1);
    asm.store_m64(RDX, DATA_OFF_SPAN_COUNT as i32, RAX);
    asm.load_m64(RAX, RDX, DATA_OFF_SPAN_CACHE as i32);
    asm.store_m64(R11, SP_NEXT as i32, RAX);
    asm.store_m64(RDX, DATA_OFF_SPAN_CACHE as i32, R11);
    asm.bind(out);
    if is_mt {
        emit_heap_unlock_x64(asm);
    }
    asm.ret();

    asm.bind(give_back);
    emit_unlink_x64(
        asm,
        R11,
        SP_ALL_NEXT as i32,
        SP_ALL_PREV as i32,
        DATA_OFF_SPAN_ALL,
    );
    asm.mov_rr(RDI, R11);
    asm.load_m64(RSI, R11, SP_BYTES as i32);
    if is_mt {
        emit_heap_unlock_x64(asm);
    }
    emit_os_unmap_tail_x64(asm, os);
}

fn emit_update_heap_bounds_x64(asm: &mut X64Asm) {
    let skip = asm.new_label();
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, skip);
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.load_m64(R9, R8, DATA_OFF_HEAP_MIN as i32);
    let set_min = asm.new_label();
    let chk_max = asm.new_label();
    asm.test_rr(R9, R9);
    asm.jcc_label(Cc::E, set_min);
    asm.cmp_rr(RAX, R9);
    asm.jcc_label(Cc::B, set_min);
    asm.jmp_label(chk_max);
    asm.bind(set_min);
    asm.store_m64(R8, DATA_OFF_HEAP_MIN as i32, RAX);
    asm.bind(chk_max);
    asm.load_m64(R9, R8, DATA_OFF_HEAP_MAX as i32);
    asm.cmp_rr(RAX, R9);
    let set_max = asm.new_label();
    asm.jcc_label(Cc::A, set_max);
    asm.jmp_label(skip);
    asm.bind(set_max);
    asm.store_m64(R8, DATA_OFF_HEAP_MAX as i32, RAX);
    asm.bind(skip);
}

fn emit_str_ext_x64_helpers(asm: &mut X64Asm, symbols: &mut Vec<NativeSymbol>, is_win: bool) {
    // __mimoid_char_to_str(cp: rdi) -> str: rax
    symbols.push(NativeSymbol {
        name: "__mimoid_char_to_str".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    asm.rt_prologue(16, is_win);
    let cp_bad = asm.new_label();
    let cp_ok = asm.new_label();
    asm.mov_ri64(RCX, 0x10_FFFF);
    asm.cmp_rr(RDI, RCX);
    asm.jcc_label(Cc::A, cp_bad);
    asm.mov_ri64(RCX, 0xD800);
    asm.cmp_rr(RDI, RCX);
    asm.jcc_label(Cc::B, cp_ok);
    asm.mov_ri64(RCX, 0xDFFF);
    asm.cmp_rr(RDI, RCX);
    asm.jcc_label(Cc::A, cp_ok);
    asm.bind(cp_bad);
    asm.mov_ri64(RDI, 0xFFFD);
    asm.bind(cp_ok);
    asm.store_m64(RBP, -8, RDI);
    asm.mov_ri64(RDI, 24);
    asm.rt_call_sym("__mimoid_alloc", is_win);
    let c2s_ret = asm.new_label();
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, c2s_ret);
    asm.mov_ri64(RCX, 1);
    asm.store_m32(RAX, 0, RCX);
    asm.mov_ri64(RCX, i64::from(TAG_STRING));
    asm.store_m32(RAX, 4, RCX);
    asm.mov_ri64(RCX, 0);
    asm.store_m32(RAX, 12, RCX);
    asm.store_m64(RAX, 16, RCX);
    asm.load_m64(RDI, RBP, -8);

    let enc2 = asm.new_label();
    let enc3 = asm.new_label();
    let enc4 = asm.new_label();
    let enc_done = asm.new_label();

    asm.mov_ri64(RCX, 0x7F);
    asm.cmp_rr(RDI, RCX);
    asm.jcc_label(Cc::A, enc2);
    asm.mov_ri64(RSI, 1);
    asm.store_m8_disp(RAX, 16, RDI);
    asm.jmp_label(enc_done);

    asm.bind(enc2);
    asm.mov_ri64(RCX, 0x7FF);
    asm.cmp_rr(RDI, RCX);
    asm.jcc_label(Cc::A, enc3);
    asm.mov_ri64(RSI, 2);
    asm.mov_rr(RDX, RDI);
    asm.shr_ri(RDX, 6);
    asm.mov_ri64(RCX, 0xC0);
    asm.or_rr(RDX, RCX);
    asm.store_m8_disp(RAX, 16, RDX);
    asm.mov_rr(RDX, RDI);
    asm.mov_ri64(RCX, 0x3F);
    asm.and_rr(RDX, RCX);
    asm.mov_ri64(RCX, 0x80);
    asm.or_rr(RDX, RCX);
    asm.store_m8_disp(RAX, 17, RDX);
    asm.jmp_label(enc_done);

    asm.bind(enc3);
    asm.mov_ri64(RCX, 0xFFFF);
    asm.cmp_rr(RDI, RCX);
    asm.jcc_label(Cc::A, enc4);
    asm.mov_ri64(RSI, 3);
    asm.mov_rr(RDX, RDI);
    asm.shr_ri(RDX, 12);
    asm.mov_ri64(RCX, 0xE0);
    asm.or_rr(RDX, RCX);
    asm.store_m8_disp(RAX, 16, RDX);
    asm.mov_rr(RDX, RDI);
    asm.shr_ri(RDX, 6);
    asm.mov_ri64(RCX, 0x3F);
    asm.and_rr(RDX, RCX);
    asm.mov_ri64(RCX, 0x80);
    asm.or_rr(RDX, RCX);
    asm.store_m8_disp(RAX, 17, RDX);
    asm.mov_rr(RDX, RDI);
    asm.mov_ri64(RCX, 0x3F);
    asm.and_rr(RDX, RCX);
    asm.mov_ri64(RCX, 0x80);
    asm.or_rr(RDX, RCX);
    asm.store_m8_disp(RAX, 18, RDX);
    asm.jmp_label(enc_done);

    asm.bind(enc4);
    asm.mov_ri64(RSI, 4);
    asm.mov_rr(RDX, RDI);
    asm.shr_ri(RDX, 18);
    asm.mov_ri64(RCX, 0xF0);
    asm.or_rr(RDX, RCX);
    asm.store_m8_disp(RAX, 16, RDX);
    asm.mov_rr(RDX, RDI);
    asm.shr_ri(RDX, 12);
    asm.mov_ri64(RCX, 0x3F);
    asm.and_rr(RDX, RCX);
    asm.mov_ri64(RCX, 0x80);
    asm.or_rr(RDX, RCX);
    asm.store_m8_disp(RAX, 17, RDX);
    asm.mov_rr(RDX, RDI);
    asm.shr_ri(RDX, 6);
    asm.mov_ri64(RCX, 0x3F);
    asm.and_rr(RDX, RCX);
    asm.mov_ri64(RCX, 0x80);
    asm.or_rr(RDX, RCX);
    asm.store_m8_disp(RAX, 18, RDX);
    asm.mov_rr(RDX, RDI);
    asm.mov_ri64(RCX, 0x3F);
    asm.and_rr(RDX, RCX);
    asm.mov_ri64(RCX, 0x80);
    asm.or_rr(RDX, RCX);
    asm.store_m8_disp(RAX, 19, RDX);

    asm.bind(enc_done);
    asm.store_m32(RAX, 8, RSI);
    asm.bind(c2s_ret);
    asm.epilogue();
    asm.rt_ret(is_win);

    // __mimoid_int_to_str(n: rdi) -> str: rax
    symbols.push(NativeSymbol {
        name: "__mimoid_int_to_str".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    asm.rt_prologue(32, is_win);
    let i2s_pos = asm.new_label();
    let i2s_cnt = asm.new_label();
    asm.cmp_ri32(RDI, 0);
    asm.jcc_label(Cc::Ge, i2s_pos);
    asm.mov_ri64(RCX, 1);
    asm.store_m64(RBP, -8, RCX); // is_neg = 1
    asm.neg_r(RDI);
    asm.jmp_label(i2s_cnt);
    asm.bind(i2s_pos);
    asm.mov_ri64(RCX, 0);
    asm.store_m64(RBP, -8, RCX);
    asm.bind(i2s_cnt);
    asm.store_m64(RBP, -16, RDI); // u

    asm.mov_rr(RAX, RDI);
    asm.mov_ri64(RCX, 0); // len
    asm.mov_ri64(R9, 10);
    let cnt_loop = asm.new_label();
    asm.bind(cnt_loop);
    asm.add_ri32(RCX, 1);
    asm.udiv_r(R9);
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::Ne, cnt_loop);
    asm.load_m64(RDX, RBP, -8);
    asm.add_rr(RCX, RDX);
    asm.store_m64(RBP, -24, RCX); // total len

    asm.mov_ri64(RDI, 40);
    asm.rt_call_sym("__mimoid_alloc", is_win);
    let i2s_ret = asm.new_label();
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, i2s_ret);
    asm.mov_rr(RSI, RAX);
    asm.mov_ri64(RCX, 1);
    asm.store_m32(RSI, 0, RCX);
    asm.mov_ri64(RCX, i64::from(TAG_STRING));
    asm.store_m32(RSI, 4, RCX);
    asm.load_m64(RCX, RBP, -24);
    asm.store_m32(RSI, 8, RCX);
    asm.mov_ri64(RDX, 0);
    asm.store_m32(RSI, 12, RDX);
    asm.store_m64(RSI, 16, RDX);
    asm.store_m64(RSI, 24, RDX);
    asm.store_m64(RSI, 32, RDX);

    asm.load_m64(RDI, RBP, -8); // is_neg
    let no_minus = asm.new_label();
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::E, no_minus);
    asm.mov_ri64(RDX, 45);
    asm.store_m8_disp(RSI, 16, RDX);
    asm.bind(no_minus);

    asm.sub_ri32(RCX, 1); // idx = len - 1
    asm.load_m64(R8, RBP, -16); // u
    asm.mov_ri64(R9, 10);
    let dig_loop = asm.new_label();
    asm.bind(dig_loop);
    asm.mov_rr(RAX, R8);
    asm.udiv_r(R9);
    asm.mov_rr(R8, RAX); // u / 10
    asm.add_ri32(RDX, 48); // '0' + rem
    asm.lea_m64(RAX, RSI, 16);
    asm.add_rr(RAX, RCX);
    asm.store_m8_disp(RAX, 0, RDX);
    asm.sub_ri32(RCX, 1);
    asm.cmp_rr(RCX, RDI);
    asm.jcc_label(Cc::Ge, dig_loop);

    asm.mov_rr(RAX, RSI);
    asm.bind(i2s_ret);
    asm.epilogue();
    asm.rt_ret(is_win);

    // __mimoid_str_slice(s: rdi, start: rsi, req_len: rdx) -> str: rax
    symbols.push(NativeSymbol {
        name: "__mimoid_str_slice".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.rt_enter(is_win);
    asm.rt_prologue(32, is_win);
    asm.store_m64(RBP, -8, RDI); // s
    let s_nz = asm.new_label();
    let s_len_ok = asm.new_label();
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::Ne, s_nz);
    asm.mov_ri64(RAX, 0);
    asm.jmp_label(s_len_ok);
    asm.bind(s_nz);
    asm.load_m32z_to_64(RAX, RDI, 8); // slen
    asm.bind(s_len_ok);

    // st in RCX
    let st_pos = asm.new_label();
    let st_clamp = asm.new_label();
    let st_done = asm.new_label();
    asm.cmp_ri32(RSI, 0);
    asm.jcc_label(Cc::G, st_pos);
    asm.mov_ri64(RCX, 0);
    asm.jmp_label(st_done);
    asm.bind(st_pos);
    asm.cmp_rr(RSI, RAX);
    asm.jcc_label(Cc::L, st_clamp);
    asm.mov_rr(RCX, RAX);
    asm.jmp_label(st_done);
    asm.bind(st_clamp);
    asm.mov_rr(RCX, RSI);
    asm.bind(st_done);
    asm.store_m64(RBP, -16, RCX); // st

    // ln in R8
    asm.mov_rr(R8, RAX);
    asm.sub_rr(R8, RCX); // max = slen - st
    let ln_pos = asm.new_label();
    let ln_done = asm.new_label();
    asm.cmp_ri32(RDX, 0);
    asm.jcc_label(Cc::G, ln_pos);
    asm.mov_ri64(R8, 0);
    asm.jmp_label(ln_done);
    asm.bind(ln_pos);
    asm.cmp_rr(RDX, R8);
    asm.jcc_label(Cc::Ge, ln_done);
    asm.mov_rr(R8, RDX);
    asm.bind(ln_done);
    asm.store_m64(RBP, -24, R8); // ln

    // alloc_sz = 16 + ((ln + 7) & !7)
    asm.mov_rr(RDI, R8);
    asm.add_ri32(RDI, 7);
    asm.mov_ri64(RCX, !7);
    asm.and_rr(RDI, RCX);
    asm.add_ri32(RDI, 16);
    asm.store_m64(RBP, -32, RDI); // alloc_sz
    asm.rt_call_sym("__mimoid_alloc", is_win);
    let sl_ret = asm.new_label();
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, sl_ret);

    asm.load_m64(R8, RBP, -24); // ln
    asm.load_m64(RCX, RBP, -32); // alloc_sz
    asm.mov_ri64(RDX, 1);
    asm.store_m32(RAX, 0, RDX);
    asm.mov_ri64(RDX, i64::from(TAG_STRING));
    asm.store_m32(RAX, 4, RDX);
    asm.store_m32(RAX, 8, R8);
    asm.mov_ri64(RDX, 0);
    asm.store_m32(RAX, 12, RDX);

    // Zero payload words
    asm.mov_ri64(RSI, 16);
    let sl_zero = asm.new_label();
    let sl_zero_done = asm.new_label();
    asm.bind(sl_zero);
    asm.cmp_rr(RSI, RCX);
    asm.jcc_label(Cc::Ge, sl_zero_done);
    asm.mov_rr(R9, RAX);
    asm.add_rr(R9, RSI);
    asm.store_m64(R9, 0, RDX);
    asm.add_ri32(RSI, 8);
    asm.jmp_label(sl_zero);
    asm.bind(sl_zero_done);

    asm.test_rr(R8, R8);
    asm.jcc_label(Cc::E, sl_ret);
    asm.load_m64(RDI, RBP, -8); // s
    asm.load_m64(RCX, RBP, -16); // st
    asm.lea_m64(RDI, RDI, 16);
    asm.add_rr(RDI, RCX);
    asm.lea_m64(RSI, RAX, 16);
    asm.mov_ri64(RDX, 0);
    let sl_cp = asm.new_label();
    asm.bind(sl_cp);
    asm.cmp_rr(RDX, R8);
    asm.jcc_label(Cc::Ge, sl_ret);
    asm.load_m8z_idx(R9, RDI, RDX);
    asm.store_m8_idx(RSI, RDX, R9);
    asm.add_ri32(RDX, 1);
    asm.jmp_label(sl_cp);

    asm.bind(sl_ret);
    asm.epilogue();
    asm.rt_ret(is_win);
}

fn emit_ensure_limits_x64(asm: &mut X64Asm, opts: &CompileOptions) {
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.load_m64(R9, R8, DATA_OFF_INITED as i32);
    let already = asm.new_label();
    asm.test_rr(R9, R9);
    asm.jcc_label(Cc::Ne, already);
    asm.mov_ri64(R9, 1);
    asm.store_m64(R8, DATA_OFF_INITED as i32, R9);
    asm.mov_ri64(R9, opts.limits.default_step_limit.max(0));
    asm.store_m64(R8, DATA_OFF_FUEL as i32, R9);
    let depth = if opts.limits.default_depth_limit == 0 {
        i64::MAX
    } else {
        i64::from(opts.limits.default_depth_limit)
    };
    asm.mov_ri64(R9, depth);
    asm.store_m64(R8, DATA_OFF_DEPTH as i32, R9);
    asm.mov_ri64(R9, opts.limits.heap_limit_bytes.unwrap_or(0) as i64);
    asm.store_m64(R8, DATA_OFF_HEAP_LIMIT as i32, R9);
    asm.mov_ri64(R9, 0);
    asm.store_m64(R8, DATA_OFF_HEAP_USED as i32, R9);
    asm.store_m64(R8, DATA_OFF_ERR as i32, R9);
    asm.bind(already);
}

/// See `emit_exact_int_arm_helpers` (root ADR 0185).
fn emit_exact_int_x64_helpers(asm: &mut X64Asm, symbols: &mut Vec<NativeSymbol>, is_win: bool) {
    let mut start = |asm: &X64Asm, name: &str| {
        symbols.push(NativeSymbol {
            name: name.to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
    };

    // __mimoid_box_new(words: RDI) -> box: RAX, or 0 without the memory
    start(asm, "__mimoid_box_new");
    asm.rt_enter(is_win);
    asm.rt_prologue(16, is_win);
    asm.store_m64(RBP, -8, RDI);
    asm.shl_ri(RDI, 3);
    asm.add_ri32(RDI, 16);
    asm.rt_call_sym("__mimoid_alloc_uninit", is_win);
    let bx_null = asm.new_label();
    let bx_ret = asm.new_label();
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, bx_null);
    asm.mov_ri64(RCX, (i64::from(TAG_BIGINT) << 32) | 1);
    asm.store_m64(RAX, 0, RCX);
    asm.load_m64(RCX, RBP, -8);
    asm.store_m64(RAX, 8, RCX);
    asm.jmp_label(bx_ret);
    // The Windows allocator does not set the error value.
    asm.bind(bx_null);
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.load_m64(RCX, R8, DATA_OFF_ERR as i32);
    asm.test_rr(RCX, RCX);
    asm.jcc_label(Cc::Ne, bx_ret);
    asm.mov_ri64(RCX, NATIVE_ERR_HEAP_LIMIT as i64);
    asm.store_m64(R8, DATA_OFF_ERR as i32, RCX);
    asm.bind(bx_ret);
    asm.epilogue();
    asm.rt_ret(is_win);

    // __mimoid_box_finish(box: RDI, words: RSI, neg: RDX) -> exact integer: RAX
    // The box counts one more reference: the caller still owns its own.
    start(asm, "__mimoid_box_finish");
    asm.rt_enter(is_win);
    let bf_trim = asm.new_label();
    let bf_trimmed = asm.new_label();
    let bf_zero = asm.new_label();
    let bf_box = asm.new_label();
    let bf_neg = asm.new_label();
    asm.bind(bf_trim);
    asm.test_rr(RSI, RSI);
    asm.jcc_label(Cc::E, bf_zero);
    asm.load_m64_idx8(RCX, RDI, RSI, 8);
    asm.test_rr(RCX, RCX);
    asm.jcc_label(Cc::Ne, bf_trimmed);
    asm.sub_ri32(RSI, 1);
    asm.jmp_label(bf_trim);
    asm.bind(bf_zero);
    asm.mov_ri64(RAX, 1);
    asm.rt_ret(is_win);
    asm.bind(bf_trimmed);
    asm.cmp_ri32(RSI, 1);
    asm.jcc_label(Cc::Ne, bf_box);
    // The magnitude of an immediate is below 2^62, or 2^62 itself when it is negative.
    asm.mov_ri64(RAX, 1 << 62);
    asm.add_rr(RAX, RDX);
    asm.cmp_rr(RCX, RAX);
    asm.jcc_label(Cc::Ae, bf_box);
    asm.mov_rr(RAX, RCX);
    asm.shl_ri(RAX, 1);
    asm.test_rr(RDX, RDX);
    asm.jcc_label(Cc::Ne, bf_neg);
    asm.add_ri32(RAX, 1);
    asm.rt_ret(is_win);
    asm.bind(bf_neg);
    asm.neg_r(RAX);
    asm.add_ri32(RAX, 1);
    asm.rt_ret(is_win);
    asm.bind(bf_box);
    asm.shl_ri(RDX, 31);
    asm.or_rr(RDX, RSI);
    asm.store_m64(RDI, 8, RDX);
    asm.load_m32z_to_64(RCX, RDI, 0);
    asm.add_ri32(RCX, 1);
    asm.store_m32(RDI, 0, RCX);
    asm.mov_rr(RAX, RDI);
    asm.rt_ret(is_win);

    // __mimoid_box_to_str(box: RDI, bytes: RSI) -> string: RAX, with one more reference
    start(asm, "__mimoid_box_to_str");
    asm.rt_enter(is_win);
    asm.store_m64(RDI, 8, RSI);
    asm.mov_ri64(RCX, i64::from(TAG_STRING));
    asm.store_m32(RDI, 4, RCX);
    asm.load_m32z_to_64(RCX, RDI, 0);
    asm.add_ri32(RCX, 1);
    asm.store_m32(RDI, 0, RCX);
    asm.mov_rr(RAX, RDI);
    asm.rt_ret(is_win);
}

fn emit_closure_adapter(asm: &mut X64Asm, target: &SsaFunc, target_sym: &str, os: NativeOsKind) {
    // fn(clo: a0, arg: a1) -> rax
    let regs = arg_regs(os);
    let reg_limit = regs.len();
    let arity = target.params.len();
    if arity <= reg_limit {
        asm.mov_rr(R10, regs[0]);
        asm.mov_rr(R11, regs[1]);
        for (i, &reg) in regs.iter().enumerate().take(arity.saturating_sub(1)) {
            asm.load_m64(reg, R10, (32 + i * 8) as i32);
        }
        if arity >= 1 {
            asm.mov_rr(regs[arity - 1], R11);
        }
        asm.jmp_sym(target_sym);
    } else {
        let extra = arity - reg_limit;
        let shadow = if os.is_windows() { 32 } else { 0 };
        let frame = (((shadow + extra * 8) + 15) & !15) as u32;
        asm.prologue(frame);
        asm.mov_rr(R10, regs[0]);
        asm.mov_rr(R11, regs[1]);
        for (i, &reg) in regs.iter().enumerate() {
            asm.load_m64(reg, R10, (32 + i * 8) as i32);
        }
        for i in reg_limit..(arity - 1) {
            asm.load_m64(RAX, R10, (32 + i * 8) as i32);
            asm.store_m64(RSP, (shadow + (i - reg_limit) * 8) as i32, RAX);
        }
        asm.store_m64(RSP, (shadow + (arity - 1 - reg_limit) * 8) as i32, R11);
        asm.call_sym(target_sym);
        asm.epilogue();
        asm.ret();
    }
}

fn emit_bounce_adapter(asm: &mut X64Asm, target: &SsaFunc, target_sym: &str, os: NativeOsKind) {
    // fn(bounce: a0) -> rax
    let regs = arg_regs(os);
    let reg_limit = regs.len();
    let arity = target.params.len();
    if arity == 0 {
        asm.jmp_sym(target_sym);
    } else if arity <= reg_limit {
        asm.mov_rr(R10, regs[0]);
        for (i, &reg) in regs.iter().enumerate().take(arity) {
            asm.load_m64(reg, R10, (24 + i * 8) as i32);
        }
        asm.jmp_sym(target_sym);
    } else {
        let extra = arity - reg_limit;
        let shadow = if os.is_windows() { 32 } else { 0 };
        let frame = (((shadow + extra * 8) + 15) & !15) as u32;
        asm.prologue(frame);
        asm.mov_rr(R10, regs[0]);
        for (i, &reg) in regs.iter().enumerate() {
            asm.load_m64(reg, R10, (24 + i * 8) as i32);
        }
        for i in reg_limit..arity {
            asm.load_m64(RAX, R10, (24 + i * 8) as i32);
            asm.store_m64(RSP, (shadow + (i - reg_limit) * 8) as i32, RAX);
        }
        asm.call_sym(target_sym);
        asm.epilogue();
        asm.ret();
    }
}

fn emit_bounce_dispatch(asm: &mut X64Asm, count: usize, os: NativeOsKind) {
    // fn(bounce: a0) -> rax
    let a0 = arg_regs(os)[0];
    if count == 0 {
        asm.mov_ri64(RAX, 0);
        asm.ret();
        return;
    }
    let invalid = asm.new_label();
    let table = asm.new_label();
    asm.test_rr(a0, a0);
    asm.jcc_label(Cc::E, invalid);
    asm.load_m32z_to_64(RAX, a0, 16);
    if let Ok(c32) = i32::try_from(count) {
        asm.cmp_ri32(RAX, c32);
    } else {
        asm.mov_ri64(R10, count as i64);
        asm.cmp_rr(RAX, R10);
    }
    asm.jcc_label(Cc::Ae, invalid);
    let table_reg = if os.is_windows() { R10 } else { R8 };
    asm.lea_rip_label(table_reg, table);
    asm.shl_ri(RAX, 3);
    asm.add_rr(table_reg, RAX);
    asm.jmp_r(table_reg);
    asm.bind(invalid);
    asm.mov_ri64(RAX, 0);
    asm.ret();
    asm.bind(table);
    for idx in 0..count {
        let start = asm.pos();
        asm.jmp_sym(&format!("__mimoid_bounce_adapter_{idx}"));
        while asm.pos() - start < 8 {
            asm.nop();
        }
    }
}

/// Writes the message at `RSI` (`RDX` bytes) to fd 2 and exits with
/// `MIMOID_EXIT_RUNTIME_ERROR`, without allocating or forcing (ADR 0161, ADR 0167).
/// On Windows the caller's frame must hold 24 bytes below `RBP` and 40 bytes above `RSP`.
fn emit_runtime_error_exit_x64(asm: &mut X64Asm, os: NativeOsKind) {
    if os.is_windows() {
        asm.store_m64(RBP, -8, RSI);
        asm.store_m64(RBP, -16, RDX);
        asm.mov_ri64(RCX, -12); // STD_ERROR_HANDLE
        asm.call_sym("GetStdHandle");
        asm.mov_rr(RCX, RAX);
        asm.load_m64(RDX, RBP, -8);
        asm.load_m64(R8, RBP, -16);
        asm.lea_m64(R9, RBP, -24);
        asm.mov_ri64(RAX, 0);
        asm.store_m64(RSP, 32, RAX);
        asm.call_sym("WriteFile");
        asm.mov_ri64(RCX, i64::from(MIMOID_EXIT_RUNTIME_ERROR));
        asm.call_sym("ExitProcess");
    } else {
        asm.mov_ri64(RDI, 2);
        asm.mov_ri64(RAX, 1); // __NR_write
        asm.syscall();
        asm.mov_ri64(RDI, i64::from(MIMOID_EXIT_RUNTIME_ERROR));
        asm.mov_ri64(RAX, 231); // __NR_exit_group
        asm.syscall();
    }
}

fn emit_exe_entry(
    asm: &mut X64Asm,
    main_sym: Option<&str>,
    print_ret: bool,
    has_exceptions: bool,
    uncaught_msg: Option<(usize, usize)>,
    os: NativeOsKind,
    has_standalone_host_dispatch: bool,
) {
    if os.is_windows() {
        emit_exe_entry_windows(
            asm,
            main_sym,
            print_ret,
            has_exceptions,
            has_standalone_host_dispatch,
        );
        return;
    }
    asm.prologue(64);
    if has_standalone_host_dispatch {
        asm.lea_rip(R8, RelocTarget::Data(0));
        asm.mov_ri64(RCX, 0);
        asm.store_m64(R8, DATA_OFF_HOST_CTX as i32, RCX);
        asm.lea_rip(
            RCX,
            RelocTarget::Func("__mimoid_standalone_host_dispatch".to_owned()),
        );
        asm.store_m64(R8, DATA_OFF_HOST_FN as i32, RCX);
    }
    if let Some(m) = main_sym {
        asm.call_sym(m);
        asm.store_m64(RBP, -8, RAX);
        if let Some((off, len)) = uncaught_msg {
            asm.lea_rip(R8, RelocTarget::Data(0));
            asm.load_m64(RCX, R8, DATA_OFF_EXC_ACTIVE as i32);
            let no_exc = asm.new_label();
            asm.test_rr(RCX, RCX);
            asm.jcc_label(Cc::E, no_exc);
            asm.mov_ri64(RCX, NATIVE_ERR_UNCAUGHT_EXCEPTION as i64);
            asm.store_m64(R8, DATA_OFF_ERR as i32, RCX);
            asm.lea_rip(RSI, RelocTarget::Rodata(off));
            asm.mov_ri64(RDX, len as i64);
            emit_runtime_error_exit_x64(asm, os);
            asm.bind(no_exc);
        }
        if !print_ret {
            asm.mov_rr(RDI, RAX);
            asm.mov_ri64(RAX, 231); // sys_exit_group
            asm.syscall();
            return;
        }
        asm.mov_rr(RDI, RAX);
        asm.call_sym("__mimoid_is_string");
        let int_branch = asm.new_label();
        let after_print = asm.new_label();
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, int_branch);

        // String branch
        asm.load_m64(R8, RBP, -8);
        asm.mov_rr(RSI, R8);
        asm.add_ri32(RSI, 16);
        asm.load_m32z_to_64(RDX, R8, 8);
        asm.mov_ri64(RDI, 1);
        asm.mov_ri64(RAX, 1); // sys_write
        asm.syscall();
        asm.mov_ri64(RCX, 10);
        asm.store_m8_disp(RSP, 0, RCX);
        asm.mov_ri64(RAX, 1);
        asm.mov_ri64(RDI, 1);
        asm.mov_rr(RSI, RSP);
        asm.mov_ri64(RDX, 1);
        asm.syscall();
        asm.jmp_label(after_print);

        // Decimal integer branch
        asm.bind(int_branch);
        asm.load_m64(RAX, RBP, -8);
        asm.mov_ri64(RCX, 10);
        asm.store_m8_disp(RSP, 63, RCX);
        asm.mov_rr(R8, RSP);
        asm.add_ri32(R8, 63);
        asm.mov_ri64(R9, 0);
        asm.cmp_ri32(RAX, 0);
        let non_neg = asm.new_label();
        asm.jcc_label(Cc::Ge, non_neg);
        asm.mov_ri64(R9, 1);
        asm.neg_r(RAX);
        asm.bind(non_neg);

        let loop_lbl = asm.new_label();
        asm.mov_ri64(R10, 10);
        asm.bind(loop_lbl);
        asm.sub_ri32(R8, 1);
        asm.udiv_r(R10); // rax = q, rdx = rem
        asm.add_ri32(RDX, 48);
        asm.store_m8_disp(R8, 0, RDX);
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::Ne, loop_lbl);

        let no_minus = asm.new_label();
        asm.test_rr(R9, R9);
        asm.jcc_label(Cc::E, no_minus);
        asm.sub_ri32(R8, 1);
        asm.mov_ri64(RCX, 45);
        asm.store_m8_disp(R8, 0, RCX);
        asm.bind(no_minus);

        asm.mov_rr(RDX, RSP);
        asm.add_ri32(RDX, 64);
        asm.sub_rr(RDX, R8);
        asm.mov_rr(RSI, R8);
        asm.mov_ri64(RDI, 1);
        asm.mov_ri64(RAX, 1); // sys_write
        asm.syscall();

        asm.bind(after_print);
    }
    asm.mov_ri64(RAX, 231); // sys_exit_group
    asm.mov_ri64(RDI, 0);
    asm.syscall();
}

/// Places the address of a CAF cell in `RDX`, materializing its initial thunk header on first
/// use (ADR 0162). See `emit_caf_cell_ref_arm` for the layout; x86-64 stores are release-ordered.
fn emit_caf_cell_ref_x64(asm: &mut X64Asm, data_off: usize, entry_sym: &str, is_mt: bool) {
    let done = asm.new_label();
    asm.lea_rip(RDX, RelocTarget::Data(data_off));
    asm.load_m32z_to_64(RCX, RDX, 4);
    asm.test_rr(RCX, RCX);
    asm.jcc_label(Cc::Ne, done);
    if is_mt {
        let wait = asm.new_label();
        let init = asm.new_label();
        asm.mov_ri64(RAX, 0);
        asm.mov_ri64(RCX, 1);
        asm.lock_cmpxchg_m32(RDX, 0, RCX);
        asm.jcc_label(Cc::E, init);
        asm.bind(wait);
        asm.pause();
        asm.load_m32z_to_64(RCX, RDX, 4);
        asm.test_rr(RCX, RCX);
        asm.jcc_label(Cc::E, wait);
        asm.jmp_label(done);
        asm.bind(init);
    }
    asm.mov_ri64(RCX, i64::from(THUNK_STATE_UNFORCED));
    asm.store_m32(RDX, 8, RCX);
    asm.mov_ri64(RCX, 0x8000_0000);
    asm.store_m32(RDX, 12, RCX);
    asm.lea_rip(RCX, RelocTarget::Func(entry_sym.to_owned()));
    asm.store_m64(RDX, 16, RCX);
    asm.mov_ri64(RCX, 0);
    asm.store_m64(RDX, 24, RCX);
    asm.mov_ri64(RCX, i64::from(i32::MAX));
    asm.store_m32(RDX, 0, RCX);
    asm.mov_ri64(RCX, i64::from(TAG_THUNK));
    asm.store_m32(RDX, 4, RCX);
    asm.bind(done);
}

/// The x86_64 form of `emit_thunk_wait_arm` for the loop of `__mimoid_force`: the thunk is at
/// `[rbp - 8]`, and `[rbp - 80]` is free. Falls through with the thunk in `rdi` (ADR 0216).
fn emit_thunk_wait_x64(
    asm: &mut X64Asm,
    slot: usize,
    retry: usize,
    exc_unwind: Option<usize>,
    is_win: bool,
) {
    let again = asm.new_label();
    let report = asm.new_label();
    let exc_ret = exc_unwind.map(|_| asm.new_label());
    asm.mov_ri64(RAX, 0);
    asm.store_m64(RBP, -80, RAX);
    asm.bind(again);
    asm.lea_rip(R8, RelocTarget::Data(slot));
    asm.load_m64(RAX, R8, 0);
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, report);
    let (first, second) = if is_win { (RCX, RDX) } else { (RDI, RSI) };
    asm.load_m64(first, RBP, -8);
    asm.load_m64(second, RBP, -80);
    asm.call_r(RAX);
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, report);
    if let Some(lbl) = exc_ret {
        asm.cmp_ri32(RAX, 1);
        asm.jcc_label(Cc::Ne, lbl);
    }
    asm.mov_ri64(RAX, 1);
    asm.store_m64(RBP, -80, RAX);
    asm.load_m64(RDI, RBP, -8);
    asm.load_m32z_to_64(RCX, RDI, 8);
    asm.cmp_ri32(RCX, THUNK_STATE_BLACKHOLE as i32);
    asm.jcc_label(Cc::E, again);
    asm.jmp_label(retry);
    if let (Some(lbl), Some(target)) = (exc_ret, exc_unwind) {
        asm.bind(lbl);
        asm.load_m64(RDI, RBP, -8);
        asm.jmp_label(target);
    }
    asm.bind(report);
    asm.load_m64(RDI, RBP, -8);
}

/// The body of `__mimoid_swap_thread_state(save: rdi, load: rsi)` (or `_15` with safepoints); see
/// `emit_swap_thread_state_arm` (ADR 0216, 0459).
fn emit_swap_thread_state_x64(
    asm: &mut X64Asm,
    depth: u64,
    safepoint_state: Option<usize>,
    is_win: bool,
) {
    let load = asm.new_label();
    let fresh = asm.new_label();
    asm.lea_rip(R8, RelocTarget::Data(0));
    if let Some(base) = safepoint_state {
        asm.lea_rip(R9, RelocTarget::Data(base));
    }
    let words = thread_state_words(safepoint_state);
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::E, load);
    for (i, &off) in words.iter().enumerate() {
        let (base_reg, field_off) = match safepoint_state {
            Some(base) if i >= THREAD_STATE_WORDS.len() => (R9, off - base),
            _ => (R8, off),
        };
        asm.load_m64(RAX, base_reg, field_off as i32);
        asm.store_m64(RDI, i as i32 * 8, RAX);
    }
    asm.bind(load);
    asm.test_rr(RSI, RSI);
    asm.jcc_label(Cc::E, fresh);
    for (i, &off) in words.iter().enumerate() {
        let (base_reg, field_off) = match safepoint_state {
            Some(base) if i >= THREAD_STATE_WORDS.len() => (R9, off - base),
            _ => (R8, off),
        };
        asm.load_m64(RAX, RSI, i as i32 * 8);
        asm.store_m64(base_reg, field_off as i32, RAX);
    }
    asm.rt_ret(is_win);
    asm.bind(fresh);
    asm.mov_ri64(RAX, 0);
    for (i, &off) in words.iter().enumerate() {
        let (base_reg, field_off) = match safepoint_state {
            Some(base) if i >= THREAD_STATE_WORDS.len() => (R9, off - base),
            _ => (R8, off),
        };
        asm.store_m64(base_reg, field_off as i32, RAX);
    }
    asm.mov_ri64(RAX, depth as i64);
    asm.store_m64(R8, DATA_OFF_DEPTH as i32, RAX);
    asm.rt_ret(is_win);
}

/// Emits `__mimoid_cyclic_report(cell: rdi)` (ADR 0161, ADR 0162). See `emit_cyclic_report_arm`.
fn emit_cyclic_report_x64<F>(
    asm: &mut X64Asm,
    tables: &CyclicReportTables,
    os: NativeOsKind,
    report_failures: bool,
    user_sym: &F,
) where
    F: Fn(&str) -> String,
{
    let is_win = os.is_windows();
    asm.rt_enter(is_win);
    asm.rt_prologue(32, is_win);
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.mov_ri64(R9, NATIVE_ERR_CYCLIC_THUNK as i64);
    asm.store_m64(R8, DATA_OFF_ERR as i32, R9);
    asm.mov_ri64(R10, 0);
    let found = asm.new_label();
    for cell in &tables.caf_cells {
        let next = asm.new_label();
        asm.lea_rip(R11, RelocTarget::Data(cell.data_off));
        asm.cmp_rr(RDI, R11);
        asm.jcc_label(Cc::Ne, next);
        asm.mov_ri64(R10, cell.origin.map_or(0, |o| i64::from(o) + 1));
        asm.jmp_label(found);
        asm.bind(next);
    }
    if !tables.thunk_origins.is_empty() {
        asm.load_m64(R9, RDI, 16);
        for (name, origin) in &tables.thunk_origins {
            let next = asm.new_label();
            asm.lea_rip(R11, RelocTarget::Func(user_sym(name)));
            asm.cmp_rr(R9, R11);
            asm.jcc_label(Cc::Ne, next);
            asm.mov_ri64(R10, i64::from(*origin) + 1);
            asm.jmp_label(found);
            asm.bind(next);
        }
    }
    asm.bind(found);
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.store_m64(R8, DATA_OFF_ERR_ORIGIN as i32, R10);
    if !report_failures {
        asm.epilogue();
        asm.rt_ret(is_win);
        return;
    }
    let write = asm.new_label();
    for (idx, &(off, len)) in tables.origin_msgs.iter().enumerate() {
        let next = asm.new_label();
        asm.mov_ri64(R9, idx as i64 + 1);
        asm.cmp_rr(R10, R9);
        asm.jcc_label(Cc::Ne, next);
        asm.lea_rip(RSI, RelocTarget::Rodata(off));
        asm.mov_ri64(RDX, len as i64);
        asm.jmp_label(write);
        asm.bind(next);
    }
    asm.lea_rip(RSI, RelocTarget::Rodata(tables.default_msg.0));
    asm.mov_ri64(RDX, tables.default_msg.1 as i64);
    asm.bind(write);
    emit_runtime_error_exit_x64(asm, os);
}

/// Emits `__mimoid_runtime_fail(err: rdi)` for outputs that report failures (root ADR 0163, 0234). See
/// `emit_runtime_fail_report_arm`. Never returns.
fn emit_runtime_fail_report_x64(
    asm: &mut X64Asm,
    msgs: &[(RuntimeFailure, usize, usize)],
    os: NativeOsKind,
) {
    let is_win = os.is_windows();
    asm.rt_enter(is_win);
    asm.rt_prologue(32, is_win);
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.store_m64(R8, DATA_OFF_ERR as i32, RDI);
    let write = asm.new_label();
    for &(kind, off, len) in msgs {
        let next = asm.new_label();
        asm.mov_ri64(R9, native_runtime_fail_code(kind) as i64);
        asm.cmp_rr(RDI, R9);
        asm.jcc_label(Cc::Ne, next);
        if is_win && kind == RuntimeFailure::NumericOverflow {
            // Windows only sets the exit status for a numeric overflow (root ADR 0170).
            asm.mov_ri64(RCX, i64::from(MIMOID_EXIT_RUNTIME_ERROR));
            asm.call_sym("ExitProcess");
        } else {
            asm.lea_rip(RSI, RelocTarget::Rodata(off));
            asm.mov_ri64(RDX, len as i64);
            asm.jmp_label(write);
        }
        asm.bind(next);
    }
    asm.ud2();
    asm.bind(write);
    emit_runtime_error_exit_x64(asm, os);
    asm.ud2();
}

/// Resets the cyclic-error origin and every CAF cell to zero (ADR 0161, ADR 0162).
/// Clobbers `R8` and `R9`.
fn emit_reset_cyclic_state_x64(asm: &mut X64Asm, tables: &CyclicReportTables) {
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.mov_ri64(R9, 0);
    asm.store_m64(R8, DATA_OFF_ERR_ORIGIN as i32, R9);
    for cell in &tables.caf_cells {
        asm.lea_rip(R8, RelocTarget::Data(cell.data_off));
        for word in 0..CAF_CELL_BYTES / 8 {
            asm.store_m64(R8, (word * 8) as i32, R9);
        }
    }
}

fn emit_exe_entry_windows(
    asm: &mut X64Asm,
    main_sym: Option<&str>,
    print_ret: bool,
    has_exceptions: bool,
    has_standalone_host_dispatch: bool,
) {
    // Stack layout:
    //   [RBP - 8]       : main return value
    //   [RBP - 16]      : hStdOut
    //   [RBP - 24]      : lpNumberOfBytesWritten (DWORD)
    //   [RBP - 96..-32] : 64-byte decimal / newline scratch buffer
    //   [RSP + 32]      : 5th arg for WriteFile (lpOverlapped = NULL)
    //   [RSP + 0..32]   : 32-byte Win64 shadow space
    // Total frame = 144 (multiple of 16; 96 + 48 = 144)
    asm.prologue(144);
    if has_standalone_host_dispatch {
        asm.lea_rip(R8, RelocTarget::Data(0));
        asm.mov_ri64(RCX, 0);
        asm.store_m64(R8, DATA_OFF_HOST_CTX as i32, RCX);
        asm.lea_rip(
            RCX,
            RelocTarget::Func("__mimoid_standalone_host_dispatch".to_owned()),
        );
        asm.store_m64(R8, DATA_OFF_HOST_FN as i32, RCX);
    }
    if let Some(m) = main_sym {
        asm.call_sym(m);
        asm.store_m64(RBP, -8, RAX);
        if has_exceptions {
            asm.lea_rip(R8, RelocTarget::Data(0));
            asm.load_m64(RCX, R8, DATA_OFF_EXC_ACTIVE as i32);
            let no_exc = asm.new_label();
            asm.test_rr(RCX, RCX);
            asm.jcc_label(Cc::E, no_exc);
            asm.mov_ri64(RCX, NATIVE_ERR_UNCAUGHT_EXCEPTION as i64);
            asm.store_m64(R8, DATA_OFF_ERR as i32, RCX);
            asm.mov_ri64(RCX, i64::from(MIMOID_EXIT_RUNTIME_ERROR));
            asm.call_sym("ExitProcess");
            asm.bind(no_exc);
        }
        if !print_ret {
            asm.mov_rr(RCX, RAX);
            asm.call_sym("ExitProcess");
            return;
        }
        asm.mov_rr(RCX, RAX);
        asm.call_sym("__mimoid_is_string");
        let int_branch = asm.new_label();
        let write_buf = asm.new_label();
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, int_branch);

        // String branch: write payload, then write '\n'
        asm.mov_ri64(RCX, -11); // STD_OUTPUT_HANDLE
        asm.call_sym("GetStdHandle");
        asm.store_m64(RBP, -16, RAX);
        asm.mov_rr(RCX, RAX);
        asm.load_m64(R10, RBP, -8);
        asm.mov_rr(RDX, R10);
        asm.add_ri32(RDX, 16);
        asm.load_m32z_to_64(R8, R10, 8);
        asm.lea_m64(R9, RBP, -24);
        asm.mov_ri64(RAX, 0);
        asm.store_m64(RSP, 32, RAX);
        asm.call_sym("WriteFile");

        asm.mov_ri64(RAX, 10);
        asm.store_m8_disp(RBP, -32, RAX);
        asm.load_m64(RCX, RBP, -16);
        asm.lea_m64(RDX, RBP, -32);
        asm.mov_ri64(R8, 1);
        asm.lea_m64(R9, RBP, -24);
        asm.mov_ri64(RAX, 0);
        asm.store_m64(RSP, 32, RAX);
        asm.call_sym("WriteFile");
        let after_print = asm.new_label();
        asm.jmp_label(after_print);

        // Decimal integer branch
        asm.bind(int_branch);
        asm.load_m64(RAX, RBP, -8);
        asm.mov_ri64(RCX, 10);
        asm.store_m8_disp(RBP, -33, RCX);
        asm.lea_m64(R8, RBP, -33);
        asm.mov_ri64(R9, 0);
        asm.cmp_ri32(RAX, 0);
        let non_neg = asm.new_label();
        asm.jcc_label(Cc::Ge, non_neg);
        asm.mov_ri64(R9, 1);
        asm.neg_r(RAX);
        asm.bind(non_neg);

        let loop_lbl = asm.new_label();
        asm.mov_ri64(R10, 10);
        asm.bind(loop_lbl);
        asm.sub_ri32(R8, 1);
        asm.udiv_r(R10); // rax = q, rdx = rem
        asm.add_ri32(RDX, 48);
        asm.store_m8_disp(R8, 0, RDX);
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::Ne, loop_lbl);

        let no_minus = asm.new_label();
        asm.test_rr(R9, R9);
        asm.jcc_label(Cc::E, no_minus);
        asm.sub_ri32(R8, 1);
        asm.mov_ri64(RCX, 45);
        asm.store_m8_disp(R8, 0, RCX);
        asm.bind(no_minus);

        asm.bind(write_buf);
        asm.lea_m64(R11, RBP, -32);
        asm.sub_rr(R11, R8);
        asm.store_m64(RBP, -16, R8); // save ptr
        asm.store_m64(RBP, -24, R11); // save len temporarily
        asm.mov_ri64(RCX, -11); // STD_OUTPUT_HANDLE
        asm.call_sym("GetStdHandle");
        asm.mov_rr(RCX, RAX);
        asm.load_m64(RDX, RBP, -16);
        asm.load_m64(R8, RBP, -24);
        asm.lea_m64(R9, RBP, -24);
        asm.mov_ri64(RAX, 0);
        asm.store_m64(RSP, 32, RAX);
        asm.call_sym("WriteFile");

        asm.bind(after_print);
    }
    asm.mov_ri64(RCX, 0);
    asm.call_sym("ExitProcess");
}

/// Emits `__mimoid_standalone_host_dispatch` (ADR 0140) without libc startup or `malloc`.
fn emit_standalone_host_dispatch(
    asm: &mut X64Asm,
    host_indices: &BTreeMap<(Option<String>, String), usize>,
    os: NativeOsKind,
) {
    if os.is_windows() {
        emit_standalone_host_dispatch_windows(asm, host_indices);
        return;
    }

    const STAT_DISP: i32 = -192; // 144 bytes: [rbp - 192 .. rbp - 48]
    const STAT_MODE_DISP: i32 = STAT_DISP + 24; // u32 st_mode
    const STAT_SIZE_DISP: i32 = STAT_DISP + 48; // i64 st_size
    const PATH_BUF_DISP: i32 = -4288; // 4096 bytes: [rbp - 4288 .. rbp - 192]
    const FRAME_SIZE: u32 = 4304; // multiple of 16

    // SysV ABI: (rdi=ctx, rsi=op_id, rdx=argv, rcx=argc, r8=out_cost, r9=out_err)
    asm.prologue(FRAME_SIZE);
    asm.store_m64(RBP, -8, RBX);
    asm.store_m64(RBP, -16, R12);
    asm.store_m64(RBP, -24, R13);
    asm.store_m64(RBP, -32, R14);
    asm.store_m64(RBP, -40, R15);

    asm.mov_rr(R12, RSI); // op_id
    asm.mov_rr(R13, RDX); // argv
    asm.mov_rr(R14, RCX); // argc
    asm.mov_rr(R15, R9); // out_err
    asm.mov_ri64(RAX, 0);
    let no_cost = asm.new_label();
    asm.test_rr(R8, R8);
    asm.jcc_label(Cc::E, no_cost);
    asm.store_m64(R8, 0, RAX);
    asm.bind(no_cost);
    let no_err = asm.new_label();
    asm.test_rr(R15, R15);
    asm.jcc_label(Cc::E, no_err);
    asm.store_m64(R15, 0, RAX);
    asm.bind(no_err);

    let epilogue = asm.new_label();

    let emit_map_path_errno = |asm: &mut X64Asm, epilogue: usize| {
        // Expects positive errno in RAX
        let ret_neg2 = asm.new_label();
        let ret_neg1 = asm.new_label();
        asm.cmp_ri32(RAX, 13); // EACCES
        asm.jcc_label(Cc::E, ret_neg2);
        asm.cmp_ri32(RAX, 1); // EPERM
        asm.jcc_label(Cc::E, ret_neg2);
        asm.cmp_ri32(RAX, 2); // ENOENT
        asm.jcc_label(Cc::E, ret_neg1);
        asm.cmp_ri32(RAX, 20); // ENOTDIR
        asm.jcc_label(Cc::E, ret_neg1);
        asm.cmp_ri32(RAX, 36); // ENAMETOOLONG (Linux)
        asm.jcc_label(Cc::E, ret_neg1);
        asm.mov_ri64(RAX, -3);
        asm.jmp_label(epilogue);
        asm.bind(ret_neg2);
        asm.mov_ri64(RAX, -2);
        asm.jmp_label(epilogue);
        asm.bind(ret_neg1);
        asm.mov_ri64(RAX, -1);
        asm.jmp_label(epilogue);
    };

    // The numbers of ADR 0212, for the errors of `lstat`.
    let emit_map_lstat_errno = |asm: &mut X64Asm, epilogue: usize| {
        // Expects positive errno in RAX
        for (errno, rc) in [
            (13, -2),  // EACCES
            (1, -2),   // EPERM
            (2, -1),   // ENOENT
            (20, -14), // ENOTDIR
            (36, -13), // ENAMETOOLONG (Linux)
            (40, -13), // ELOOP (Linux)
        ] {
            let next = asm.new_label();
            asm.cmp_ri32(RAX, errno);
            asm.jcc_label(Cc::Ne, next);
            asm.mov_ri64(RAX, rc);
            asm.jmp_label(epilogue);
            asm.bind(next);
        }
        asm.mov_ri64(RAX, -3);
        asm.jmp_label(epilogue);
    };

    let emit_map_fd_errno = |asm: &mut X64Asm, epilogue: usize| {
        // Expects positive errno in RAX
        let ret_closed = asm.new_label();
        let ret_neg2 = asm.new_label();
        asm.cmp_ri32(RAX, 9); // EBADF
        asm.jcc_label(Cc::E, ret_closed);
        asm.cmp_ri32(RAX, 13); // EACCES
        asm.jcc_label(Cc::E, ret_neg2);
        asm.cmp_ri32(RAX, 1); // EPERM
        asm.jcc_label(Cc::E, ret_neg2);
        asm.mov_ri64(RAX, -3);
        asm.jmp_label(epilogue);
        asm.bind(ret_closed);
        asm.mov_ri64(RAX, -9);
        asm.jmp_label(epilogue);
        asm.bind(ret_neg2);
        asm.mov_ri64(RAX, -2);
        asm.jmp_label(epilogue);
    };

    let emit_copy_path = |asm: &mut X64Asm, empty_or_nul: usize, too_long: usize| {
        // Input: path HeapPtr in RAX. Output: NUL-terminated path at [rbp + PATH_BUF_DISP].
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, empty_or_nul);
        asm.load_m32z_to_64(R8, RAX, 8);
        asm.test_rr(R8, R8);
        asm.jcc_label(Cc::E, empty_or_nul);
        asm.cmp_ri32(R8, 4096);
        asm.jcc_label(Cc::Ae, too_long);
        asm.lea_m64(RDI, RAX, 16);
        asm.lea_m64(RSI, RBP, PATH_BUF_DISP);
        asm.mov_ri64(RBX, 0);
        let loop_lbl = asm.new_label();
        let done_lbl = asm.new_label();
        asm.bind(loop_lbl);
        asm.cmp_rr(RBX, R8);
        asm.jcc_label(Cc::E, done_lbl);
        asm.load_m8z_idx(RAX, RDI, RBX);
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, empty_or_nul);
        asm.store_m8_idx(RSI, RBX, RAX);
        asm.add_ri32(RBX, 1);
        asm.jmp_label(loop_lbl);
        asm.bind(done_lbl);
        asm.mov_ri64(RAX, 0);
        asm.store_m8_idx(RSI, R8, RAX);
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
                | "rt_monotonic_now"
                | "rt_realtime_now"
        );
        if !is_known {
            continue;
        }
        let next_arm = asm.new_label();
        asm.mov_ri64(RAX, op_id as i64);
        asm.cmp_rr(R12, RAX);
        asm.jcc_label(Cc::Ne, next_arm);

        match op.as_str() {
            "rt_monotonic_now" | "rt_realtime_now" => {
                let clock_id = i64::from(op == "rt_monotonic_now");
                let unavailable = asm.new_label();
                asm.mov_ri64(RDI, clock_id); // CLOCK_REALTIME (0) or CLOCK_MONOTONIC (1)
                asm.lea_m64(RSI, RBP, STAT_DISP); // struct timespec
                asm.mov_ri64(RAX, 228); // sys_clock_gettime
                asm.syscall();
                asm.test_rr(RAX, RAX);
                asm.jcc_label(Cc::Ne, unavailable);
                asm.load_m64(RAX, RBP, STAT_DISP);
                asm.mov_ri64(RCX, i64::MAX / 1_000_000_000);
                asm.cmp_rr(RAX, RCX);
                asm.jcc_label(Cc::A, unavailable);
                asm.mov_ri64(RCX, 1_000_000_000);
                asm.imul_rr(RAX, RCX);
                asm.load_m64(RCX, RBP, STAT_DISP + 8);
                asm.add_rr(RAX, RCX);
                asm.cmp_ri32(RAX, 0);
                asm.jcc_label(Cc::Ge, epilogue);
                asm.bind(unavailable);
                asm.mov_ri64(RAX, i64::MIN);
                asm.jmp_label(epilogue);
            }
            "rt_putstr" => {
                let ret0 = asm.new_label();
                asm.cmp_ri32(R14, 1);
                asm.jcc_label(Cc::L, ret0);
                asm.load_m64(RAX, R13, 0);
                asm.test_rr(RAX, RAX);
                asm.jcc_label(Cc::E, ret0);
                asm.mov_ri64(RBX, 1); // fd = stdout
                asm.lea_m64(R8, RAX, 16); // cur
                asm.load_m32z_to_64(R9, RAX, 8); // remaining
                let wloop = asm.new_label();
                let w_pos = asm.new_label();
                asm.bind(wloop);
                asm.test_rr(R9, R9);
                asm.jcc_label(Cc::E, ret0);
                asm.mov_rr(RDI, RBX);
                asm.mov_rr(RSI, R8);
                asm.mov_rr(RDX, R9);
                asm.mov_ri64(RAX, 1); // sys_write
                asm.syscall();
                asm.cmp_ri32(RAX, 0);
                asm.jcc_label(Cc::G, w_pos);
                asm.jcc_label(Cc::E, ret0);
                asm.neg_r(RAX);
                asm.cmp_ri32(RAX, 4); // EINTR
                asm.jcc_label(Cc::E, wloop);
                asm.jmp_label(ret0);
                asm.bind(w_pos);
                asm.add_rr(R8, RAX);
                asm.sub_rr(R9, RAX);
                asm.jmp_label(wloop);
                asm.bind(ret0);
                asm.mov_ri64(RAX, 0);
                asm.jmp_label(epilogue);
            }
            "rt_does_file_exist" => {
                let ret0 = asm.new_label();
                asm.cmp_ri32(R14, 1);
                asm.jcc_label(Cc::L, ret0);
                asm.load_m64(RAX, R13, 0);
                emit_copy_path(asm, ret0, ret0);
                asm.mov_ri64(RDI, -100); // AT_FDCWD
                asm.lea_m64(RSI, RBP, PATH_BUF_DISP);
                asm.lea_m64(RDX, RBP, STAT_DISP);
                asm.mov_ri64(R10, 0);
                asm.mov_ri64(RAX, 262); // sys_newfstatat
                asm.syscall();
                asm.test_rr(RAX, RAX);
                asm.jcc_label(Cc::Ne, ret0);
                asm.load_m32z_to_64(RAX, RBP, STAT_MODE_DISP);
                asm.mov_ri64(RDX, 0xF000);
                asm.and_rr(RAX, RDX);
                asm.cmp_ri32(RAX, 0x8000); // S_IFREG
                asm.jcc_label(Cc::Ne, ret0);
                asm.mov_ri64(RAX, 1);
                asm.jmp_label(epilogue);
                asm.bind(ret0);
                asm.mov_ri64(RAX, 0);
                asm.jmp_label(epilogue);
            }
            "rt_path_is_symlink" => {
                let ret_neg1 = asm.new_label();
                let ret_neg13 = asm.new_label();
                let ret_zero = asm.new_label();
                let stat_ok = asm.new_label();
                asm.cmp_ri32(R14, 1);
                asm.jcc_label(Cc::L, ret_neg1);
                asm.load_m64(RAX, R13, 0);
                emit_copy_path(asm, ret_neg1, ret_neg13);
                asm.mov_ri64(RDI, -100); // AT_FDCWD
                asm.lea_m64(RSI, RBP, PATH_BUF_DISP);
                asm.lea_m64(RDX, RBP, STAT_DISP);
                asm.mov_ri64(R10, 0x100); // AT_SYMLINK_NOFOLLOW
                asm.mov_ri64(RAX, 262); // sys_newfstatat
                asm.syscall();
                asm.test_rr(RAX, RAX);
                asm.jcc_label(Cc::E, stat_ok);
                asm.neg_r(RAX);
                emit_map_lstat_errno(asm, epilogue);
                asm.bind(stat_ok);
                asm.load_m32z_to_64(RAX, RBP, STAT_MODE_DISP);
                asm.mov_ri64(RDX, 0xF000);
                asm.and_rr(RAX, RDX);
                asm.cmp_ri32(RAX, 0xA000); // S_IFLNK
                asm.jcc_label(Cc::Ne, ret_zero);
                asm.mov_ri64(RAX, 1);
                asm.jmp_label(epilogue);
                asm.bind(ret_zero);
                asm.mov_ri64(RAX, 0);
                asm.jmp_label(epilogue);
                asm.bind(ret_neg1);
                asm.mov_ri64(RAX, -1);
                asm.jmp_label(epilogue);
                asm.bind(ret_neg13);
                asm.mov_ri64(RAX, -13);
                asm.jmp_label(epilogue);
            }
            "rt_file_size" => {
                let ret_neg1 = asm.new_label();
                let ret_neg3 = asm.new_label();
                let stat_ok = asm.new_label();
                asm.cmp_ri32(R14, 1);
                asm.jcc_label(Cc::L, ret_neg1);
                asm.load_m64(RAX, R13, 0);
                emit_copy_path(asm, ret_neg1, ret_neg3);
                asm.mov_ri64(RDI, -100); // AT_FDCWD
                asm.lea_m64(RSI, RBP, PATH_BUF_DISP);
                asm.lea_m64(RDX, RBP, STAT_DISP);
                asm.mov_ri64(R10, 0);
                asm.mov_ri64(RAX, 262); // sys_newfstatat
                asm.syscall();
                asm.test_rr(RAX, RAX);
                asm.jcc_label(Cc::E, stat_ok);
                asm.neg_r(RAX);
                emit_map_path_errno(asm, epilogue);
                asm.bind(stat_ok);
                asm.load_m64(RAX, RBP, STAT_SIZE_DISP);
                asm.cmp_ri32(RAX, 0);
                asm.jcc_label(Cc::L, ret_neg3);
                asm.jmp_label(epilogue);
                asm.bind(ret_neg1);
                asm.mov_ri64(RAX, -1);
                asm.jmp_label(epilogue);
                asm.bind(ret_neg3);
                asm.mov_ri64(RAX, -3);
                asm.jmp_label(epilogue);
            }
            "rt_read_file_into" => {
                let ret_neg1 = asm.new_label();
                let ret_neg3 = asm.new_label();
                let ret_zero = asm.new_label();
                let open_ok = asm.new_label();
                let len_ok = asm.new_label();
                let rloop = asm.new_label();
                let r_pos = asm.new_label();
                let close_ok = asm.new_label();
                let close_err = asm.new_label();
                asm.cmp_ri32(R14, 3);
                asm.jcc_label(Cc::L, ret_neg1);
                asm.load_m64(RAX, R13, 0);
                emit_copy_path(asm, ret_neg1, ret_neg3);
                asm.load_m64(R8, R13, 8); // buf_ptr
                asm.test_rr(R8, R8);
                asm.jcc_label(Cc::E, ret_neg1);
                asm.load_m64(R9, R13, 16); // max_len
                asm.cmp_ri32(R9, 0);
                asm.jcc_label(Cc::Le, ret_zero);
                asm.load_m32z_to_64(RAX, R8, 8);
                asm.cmp_rr(R9, RAX);
                asm.jcc_label(Cc::Le, len_ok);
                asm.mov_rr(R9, RAX);
                asm.bind(len_ok);
                asm.test_rr(R9, R9);
                asm.jcc_label(Cc::E, ret_zero);
                asm.add_ri32(R8, 16); // cur = buf_ptr + 16
                asm.mov_ri64(RDI, -100); // AT_FDCWD
                asm.lea_m64(RSI, RBP, PATH_BUF_DISP);
                asm.mov_ri64(RDX, 0); // O_RDONLY
                asm.mov_ri64(R10, 0);
                asm.mov_ri64(RAX, 257); // sys_openat
                asm.syscall();
                asm.cmp_ri32(RAX, 0);
                asm.jcc_label(Cc::Ge, open_ok);
                asm.neg_r(RAX);
                emit_map_path_errno(asm, epilogue);
                asm.bind(open_ok);
                asm.mov_rr(RBX, RAX); // fd
                asm.mov_ri64(R10, 0);
                asm.store_m64(RBP, -48, R10); // total = 0 (stat buffer no longer needed)
                asm.bind(rloop);
                asm.test_rr(R9, R9);
                asm.jcc_label(Cc::E, close_ok);
                asm.mov_rr(RDI, RBX);
                asm.mov_rr(RSI, R8);
                asm.mov_rr(RDX, R9);
                asm.mov_ri64(RAX, 0); // sys_read
                asm.syscall();
                asm.cmp_ri32(RAX, 0);
                asm.jcc_label(Cc::G, r_pos);
                asm.jcc_label(Cc::E, close_ok);
                asm.neg_r(RAX);
                asm.cmp_ri32(RAX, 4); // EINTR
                asm.jcc_label(Cc::E, rloop);
                asm.mov_ri64(R8, -1);
                asm.cmp_ri32(RAX, 9); // EBADF
                asm.jcc_label(Cc::E, close_err);
                asm.mov_ri64(R8, -2);
                asm.cmp_ri32(RAX, 13); // EACCES
                asm.jcc_label(Cc::E, close_err);
                asm.cmp_ri32(RAX, 1); // EPERM
                asm.jcc_label(Cc::E, close_err);
                asm.mov_ri64(R8, -3);
                asm.bind(close_err);
                asm.mov_rr(RDI, RBX);
                asm.mov_ri64(RAX, 3); // sys_close
                asm.syscall();
                asm.mov_rr(RAX, R8);
                asm.jmp_label(epilogue);
                asm.bind(r_pos);
                asm.add_rr(R8, RAX);
                asm.sub_rr(R9, RAX);
                asm.load_m64(RDX, RBP, -48);
                asm.add_rr(RDX, RAX);
                asm.store_m64(RBP, -48, RDX);
                asm.jmp_label(rloop);
                asm.bind(close_ok);
                asm.mov_rr(RDI, RBX);
                asm.mov_ri64(RAX, 3); // sys_close
                asm.syscall();
                asm.load_m64(RAX, RBP, -48);
                asm.jmp_label(epilogue);
                asm.bind(ret_zero);
                asm.mov_ri64(RAX, 0);
                asm.jmp_label(epilogue);
                asm.bind(ret_neg1);
                asm.mov_ri64(RAX, -1);
                asm.jmp_label(epilogue);
                asm.bind(ret_neg3);
                asm.mov_ri64(RAX, -3);
                asm.jmp_label(epilogue);
            }
            "rt_hget_some_into" => {
                let ret_neg1 = asm.new_label();
                let ret_closed = asm.new_label();
                let ret_zero = asm.new_label();
                let len_ok = asm.new_label();
                let rloop = asm.new_label();
                asm.cmp_ri32(R14, 3);
                asm.jcc_label(Cc::L, ret_neg1);
                asm.load_m64(RBX, R13, 0); // fd
                asm.cmp_ri32(RBX, 0);
                asm.jcc_label(Cc::L, ret_closed);
                asm.load_m64(R8, R13, 8); // buf_ptr
                asm.test_rr(R8, R8);
                asm.jcc_label(Cc::E, ret_neg1);
                asm.load_m64(R9, R13, 16); // max_len
                asm.cmp_ri32(R9, 0);
                asm.jcc_label(Cc::Le, ret_zero);
                asm.load_m32z_to_64(RAX, R8, 8);
                asm.cmp_rr(R9, RAX);
                asm.jcc_label(Cc::Le, len_ok);
                asm.mov_rr(R9, RAX);
                asm.bind(len_ok);
                asm.test_rr(R9, R9);
                asm.jcc_label(Cc::E, ret_zero);
                asm.add_ri32(R8, 16);
                asm.bind(rloop);
                asm.mov_rr(RDI, RBX);
                asm.mov_rr(RSI, R8);
                asm.mov_rr(RDX, R9);
                asm.mov_ri64(RAX, 0); // sys_read
                asm.syscall();
                asm.cmp_ri32(RAX, 0);
                asm.jcc_label(Cc::Ge, epilogue);
                asm.neg_r(RAX);
                asm.cmp_ri32(RAX, 4); // EINTR
                asm.jcc_label(Cc::E, rloop);
                emit_map_fd_errno(asm, epilogue);
                asm.bind(ret_zero);
                asm.mov_ri64(RAX, 0);
                asm.jmp_label(epilogue);
                asm.bind(ret_neg1);
                asm.mov_ri64(RAX, -1);
                asm.jmp_label(epilogue);
                asm.bind(ret_closed);
                asm.mov_ri64(RAX, -9);
                asm.jmp_label(epilogue);
            }
            "rt_hput_bytes" => {
                let ret_neg1 = asm.new_label();
                let ret_closed = asm.new_label();
                let ret_wrong_way = asm.new_label();
                let ret_neg3 = asm.new_label();
                let ret_zero = asm.new_label();
                let len_ok = asm.new_label();
                let wloop = asm.new_label();
                let w_pos = asm.new_label();
                asm.cmp_ri32(R14, 3);
                asm.jcc_label(Cc::L, ret_neg1);
                asm.load_m64(RBX, R13, 0); // fd
                asm.cmp_ri32(RBX, 0);
                asm.jcc_label(Cc::L, ret_closed);
                asm.jcc_label(Cc::E, ret_wrong_way);
                asm.load_m64(R8, R13, 8); // buf_ptr
                asm.test_rr(R8, R8);
                asm.jcc_label(Cc::E, ret_neg1);
                asm.load_m64(R9, R13, 16); // len
                asm.cmp_ri32(R9, 0);
                asm.jcc_label(Cc::Le, ret_zero);
                asm.load_m32z_to_64(RAX, R8, 8);
                asm.cmp_rr(R9, RAX);
                asm.jcc_label(Cc::Le, len_ok);
                asm.mov_rr(R9, RAX);
                asm.bind(len_ok);
                asm.test_rr(R9, R9);
                asm.jcc_label(Cc::E, ret_zero);
                asm.add_ri32(R8, 16);
                asm.bind(wloop);
                asm.test_rr(R9, R9);
                asm.jcc_label(Cc::E, ret_zero);
                asm.mov_rr(RDI, RBX);
                asm.mov_rr(RSI, R8);
                asm.mov_rr(RDX, R9);
                asm.mov_ri64(RAX, 1); // sys_write
                asm.syscall();
                asm.cmp_ri32(RAX, 0);
                asm.jcc_label(Cc::G, w_pos);
                asm.jcc_label(Cc::E, ret_neg3);
                asm.neg_r(RAX);
                asm.cmp_ri32(RAX, 4); // EINTR
                asm.jcc_label(Cc::E, wloop);
                emit_map_fd_errno(asm, epilogue);
                asm.bind(w_pos);
                asm.add_rr(R8, RAX);
                asm.sub_rr(R9, RAX);
                asm.jmp_label(wloop);
                asm.bind(ret_zero);
                asm.mov_ri64(RAX, 0);
                asm.jmp_label(epilogue);
                asm.bind(ret_neg1);
                asm.mov_ri64(RAX, -1);
                asm.jmp_label(epilogue);
                asm.bind(ret_neg3);
                asm.mov_ri64(RAX, -3);
                asm.jmp_label(epilogue);
                asm.bind(ret_closed);
                asm.mov_ri64(RAX, -9);
                asm.jmp_label(epilogue);
                asm.bind(ret_wrong_way);
                asm.mov_ri64(RAX, -10);
                asm.jmp_label(epilogue);
            }
            _ => unreachable!(),
        }
        asm.bind(next_arm);
    }

    // Unknown op_id: set *out_err = 1 and return 0 so caller traps with NATIVE_ERR_HOST_EFFECT.
    let skip_err = asm.new_label();
    asm.test_rr(R15, R15);
    asm.jcc_label(Cc::E, skip_err);
    asm.mov_ri64(RAX, 1);
    asm.store_m64(R15, 0, RAX);
    asm.bind(skip_err);
    asm.mov_ri64(RAX, 0);

    asm.bind(epilogue);
    asm.load_m64(RBX, RBP, -8);
    asm.load_m64(R12, RBP, -16);
    asm.load_m64(R13, RBP, -24);
    asm.load_m64(R14, RBP, -32);
    asm.load_m64(R15, RBP, -40);
    asm.epilogue();
    asm.ret();
}

/// Safe unsupported stubs for Windows x86_64 standalone executables (ADR 0140).
fn emit_standalone_host_dispatch_windows(
    asm: &mut X64Asm,
    host_indices: &BTreeMap<(Option<String>, String), usize>,
) {
    // Win64 ABI: (rcx=ctx, rdx=op_id, r8=argv, r9=argc, [rbp+48]=out_cost, [rbp+56]=out_err)
    asm.prologue(0);
    asm.mov_ri64(RAX, 0);
    asm.load_m64(R10, RBP, 48); // out_cost
    let no_cost = asm.new_label();
    asm.test_rr(R10, R10);
    asm.jcc_label(Cc::E, no_cost);
    asm.store_m64(R10, 0, RAX);
    asm.bind(no_cost);
    asm.load_m64(R11, RBP, 56); // out_err
    let no_err = asm.new_label();
    asm.test_rr(R11, R11);
    asm.jcc_label(Cc::E, no_err);
    asm.store_m64(R11, 0, RAX);
    asm.bind(no_err);

    let epilogue = asm.new_label();
    for ((eff, op), &op_id) in host_indices {
        if eff.is_some() {
            continue;
        }
        let stub_ret = match op.as_str() {
            "rt_putstr" | "rt_does_file_exist" => 0i64,
            "rt_path_is_symlink" | "rt_file_size" | "rt_read_file_into" | "rt_hget_some_into"
            | "rt_hput_bytes" => -3i64,
            "rt_monotonic_now" | "rt_realtime_now" => i64::MIN,
            _ => continue,
        };
        let next_arm = asm.new_label();
        asm.mov_ri64(RAX, op_id as i64);
        asm.cmp_rr(RDX, RAX);
        asm.jcc_label(Cc::Ne, next_arm);
        asm.mov_ri64(RAX, stub_ret);
        asm.jmp_label(epilogue);
        asm.bind(next_arm);
    }

    let skip_err = asm.new_label();
    asm.test_rr(R11, R11);
    asm.jcc_label(Cc::E, skip_err);
    asm.mov_ri64(RAX, 1);
    asm.store_m64(R11, 0, RAX);
    asm.bind(skip_err);
    asm.mov_ri64(RAX, 0);

    asm.bind(epilogue);
    asm.epilogue();
    asm.ret();
}

struct X64EmitEnv<'a, F> {
    os: NativeOsKind,
    /// Standalone executable: runtime failures report and exit (root ADR 0163).
    report_failures: bool,
    rodata: &'a RodataPool,
    fn_lookup: &'a NativeFuncLookup<'a>,
    host_indices: &'a BTreeMap<(Option<String>, String), usize>,
    opts: &'a CompileOptions,
    metering_active: bool,
    user_sym: &'a F,
}

const X86_64_REGALLOC_CFG: RegAllocConfig<'static> = RegAllocConfig {
    caller_saved: &[R10, R11],
    callee_saved: &[RBX, R12, R13, R14, R15],
    direct_tail_arg_limit: 6,
};

const X86_64_WIN64_REGALLOC_CFG: RegAllocConfig<'static> = RegAllocConfig {
    caller_saved: &[R10, R11],
    callee_saved: &[RBX, RSI, RDI, R12, R13, R14, R15],
    direct_tail_arg_limit: 4,
};

fn load_loc(asm: &mut X64Asm, loc: RegLoc, scratch: u8, slot_disp: &impl Fn(usize) -> i32) -> u8 {
    match loc {
        RegLoc::Reg(r) => r,
        RegLoc::Stack(slot) => {
            asm.load_m64(scratch, RBP, slot_disp(slot));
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

fn store_loc(asm: &mut X64Asm, loc: RegLoc, reg: u8, slot_disp: &impl Fn(usize) -> i32) {
    match loc {
        RegLoc::Reg(r) => {
            if r != reg {
                asm.mov_rr(r, reg);
            }
        }
        RegLoc::Stack(slot) => asm.store_m64(RBP, slot_disp(slot), reg),
    }
}

fn emit_restore_callee(asm: &mut X64Asm, plan: &RegAllocPlan, save_base: usize) {
    for (idx, &r) in plan.used_callee.iter().enumerate() {
        asm.load_m64(r, RBP, -((save_base + idx * 8) as i32));
    }
}

fn emit_parallel_copies(
    asm: &mut X64Asm,
    pairs: &[(RegLoc, RegLoc)],
    slot_disp: &impl Fn(usize) -> i32,
    tmp_disp: &impl Fn(usize) -> i32,
) {
    for op in plan_parallel_copies(pairs, RAX) {
        match op {
            CopyOp::SaveToTemp { src, tmp_idx } => {
                let r = load_loc(asm, src, RAX, slot_disp);
                asm.store_m64(RBP, tmp_disp(tmp_idx), r);
            }
            CopyOp::RegMove { dst, src } => asm.mov_rr(dst, src),
            CopyOp::LoadStack { dst, slot } => asm.load_m64(dst, RBP, slot_disp(slot)),
            CopyOp::StoreTempToStack { slot, tmp_idx } => {
                asm.load_m64(RAX, RBP, tmp_disp(tmp_idx));
                asm.store_m64(RBP, slot_disp(slot), RAX);
            }
        }
    }
}

fn emit_call_args<L>(
    asm: &mut X64Asm,
    args: &[VReg],
    loc_of: &L,
    slot_disp: &impl Fn(usize) -> i32,
    tmp_disp: &impl Fn(usize) -> i32,
    os: NativeOsKind,
) where
    L: Fn(VReg) -> RegLoc,
{
    let regs = arg_regs(os);
    let reg_limit = regs.len();
    let stack_base = if os.is_windows() { 32 } else { 0 };
    for (idx, a) in args.iter().enumerate().skip(reg_limit) {
        let ra = load_loc(asm, loc_of(*a), RAX, slot_disp);
        asm.store_m64(RSP, (stack_base + (idx - reg_limit) * 8) as i32, ra);
    }
    let pairs: Vec<(RegLoc, RegLoc)> = args
        .iter()
        .take(reg_limit)
        .enumerate()
        .map(|(idx, a)| (RegLoc::Reg(regs[idx]), loc_of(*a)))
        .collect();
    emit_parallel_copies(asm, &pairs, slot_disp, tmp_disp);
}

fn emit_ssa_func<F>(
    asm: &mut X64Asm,
    func: &SsaFunc,
    env: &X64EmitEnv<'_, F>,
) -> Result<(), LowerError>
where
    F: Fn(&str) -> String,
{
    let outgoing_extra = max_call_stack_slots(func, env.os, env.opts.host_dispatch);
    let max_bargs = max_block_arg_count(func);
    let max_host = max_host_call_slots(func);
    let plan = allocate_linear_scan(func, regalloc_cfg(env.os));
    let save_base = (plan.spill_count + 1) * 8;
    let tmp_base = save_base + plan.used_callee.len() * 8;
    let tmp_count = max_bargs.max(max_host).max(4);
    let (rel_local_offs, local_bytes) = pack_local_alloc_slots(func, &plan);
    let local_slots = local_bytes / 8;
    let const_ints = const_int_regs(func);
    let mut local_alloc_disps = BTreeMap::new();
    for bb in &func.blocks {
        for inst in &bb.insts {
            if let SsaInst::AllocCon {
                dst,
                fields,
                is_local: true,
                ..
            } = inst
                && let Some(&off) = rel_local_offs.get(dst)
            {
                let sz = (2 + fields.len()) * 8;
                let disp = -((tmp_base + (tmp_count - 1) * 8 + off + sz) as i32);
                local_alloc_disps.insert(*dst, disp);
            }
        }
    }
    let total_slots =
        plan.spill_count + plan.used_callee.len() + tmp_count + local_slots + outgoing_extra;
    let frame_size = (((total_slots * 8) + 15) & !15) as u32;

    let loc_of = |v: VReg| -> RegLoc { plan.locs[v] };
    let slot_disp = |slot: usize| -> i32 { -(((slot + 1) * 8) as i32) };
    let tmp_disp = |idx: usize| -> i32 { -((tmp_base + idx * 8) as i32) };
    let bail_label =
        if env.metering_active && env.opts.limits.trap_mode == TrapMode::StructuredError {
            Some(asm.new_label())
        } else {
            None
        };

    asm.prologue(frame_size);

    for (idx, &r) in plan.used_callee.iter().enumerate() {
        asm.store_m64(RBP, -((save_base + idx * 8) as i32), r);
    }

    let regs = arg_regs(env.os);
    let reg_limit = regs.len();
    let incoming_stack_base = if env.os.is_windows() { 48 } else { 16 };
    for (idx, &v) in func.params.iter().enumerate() {
        let dst_loc = loc_of(v);
        if idx < reg_limit {
            store_loc(asm, dst_loc, regs[idx], &slot_disp);
        } else {
            let rd = dst_loc_reg(dst_loc, RAX);
            asm.load_m64(
                rd,
                RBP,
                (incoming_stack_base + (idx - reg_limit) * 8) as i32,
            );
            store_loc(asm, dst_loc, rd, &slot_disp);
        }
    }

    if env.metering_active {
        asm.mov_ri64(regs[0], 1);
        asm.call_sym("__mimoid_consume_fuel");
        if let Some(bail) = bail_label {
            asm.test_rr(RAX, RAX);
            asm.jcc_label(Cc::Ne, bail);
        }
    }

    let mut block_labels = Vec::with_capacity(func.blocks.len());
    for _ in &func.blocks {
        block_labels.push(asm.new_label());
    }

    let mut safepoint_stubs: Vec<(usize, usize, usize)> = Vec::new();
    for (bb_idx, bb) in func.blocks.iter().enumerate() {
        asm.bind(block_labels[bb_idx]);
        if let (
            [SsaInst::Safepoint, SsaInst::ExcCheck { dst }],
            SsaTerm::CondBr {
                cond,
                then_target,
                then_args,
                else_target,
                else_args,
            },
        ) = (bb.insts.as_slice(), &bb.term)
            && *cond == *dst
            && then_args.is_empty()
            && else_args.is_empty()
            && let Some(base) = env.rodata.safepoint_state
        {
            let slow = asm.new_label();
            asm.cmp_rip_imm0(RelocTarget::Data(base + SAFEPOINT_REQUEST_OFF));
            asm.jcc_label(Cc::Ne, slow);
            if *else_target != bb_idx + 1 {
                asm.jmp_label(block_labels[*else_target]);
            }
            safepoint_stubs.push((slow, block_labels[*then_target], block_labels[*else_target]));
            continue;
        }
        for inst in &bb.insts {
            if let SsaInst::Safepoint = inst {
                if let Some(base) = env.rodata.safepoint_state {
                    let slow = asm.new_label();
                    let cont = asm.new_label();
                    asm.cmp_rip_imm0(RelocTarget::Data(base + SAFEPOINT_REQUEST_OFF));
                    asm.jcc_label(Cc::Ne, slow);
                    asm.bind(cont);
                    safepoint_stubs.push((slow, cont, cont));
                }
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
                    let rc = load_loc(asm, loc_of(*child), regs[0], &slot_disp);
                    if rc != regs[0] {
                        asm.mov_rr(regs[0], rc);
                    }
                    asm.call_sym("__mimoid_force");
                    let failed = asm.new_label();
                    let done = asm.new_label();
                    if bail_label.is_some() {
                        asm.lea_rip(R8, RelocTarget::Data(0));
                        asm.load_m64(RCX, R8, DATA_OFF_EXC_ACTIVE as i32);
                        asm.test_rr(RCX, RCX);
                        asm.jcc_label(Cc::Ne, failed);
                        if env.metering_active
                            && env.opts.limits.trap_mode == TrapMode::StructuredError
                        {
                            asm.load_m64(RCX, R8, DATA_OFF_ERR as i32);
                            asm.test_rr(RCX, RCX);
                            asm.jcc_label(Cc::Ne, failed);
                        }
                    }
                    asm.mov_rr(R10, RAX); // forced_child
                    let rs = load_loc(asm, loc_of(*thunk_self), regs[0], &slot_disp);
                    if rs != regs[0] {
                        asm.mov_rr(regs[0], rs);
                    }
                    asm.mov_rr(regs[1], R10);
                    asm.call_sym(&(env.user_sym)(cont_func));
                    store_loc(asm, loc_of(*dst), RAX, &slot_disp);
                    asm.jmp_label(done);
                    asm.bind(failed);
                    asm.mov_ri64(RAX, 1); // tagged 0
                    store_loc(asm, loc_of(*dst), RAX, &slot_disp);
                    asm.bind(done);
                } else {
                    let rc = load_loc(asm, loc_of(*child), RAX, &slot_disp);
                    asm.lea_rip(R8, RelocTarget::Data(0));
                    asm.store_m64(R8, DATA_OFF_FORCE_YIELD_CHILD as i32, rc);
                    asm.lea_rip(R9, RelocTarget::Func((env.user_sym)(cont_func)));
                    asm.store_m64(R8, DATA_OFF_FORCE_YIELD_CONT as i32, R9);
                    asm.mov_ri64(RAX, 1); // tagged 0
                    store_loc(asm, loc_of(*dst), RAX, &slot_disp);
                }
                continue;
            }
            emit_ssa_inst(
                asm,
                func,
                inst,
                &loc_of,
                &slot_disp,
                &tmp_disp,
                tmp_count,
                &local_alloc_disps,
                &const_ints,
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
            &block_labels,
            &loc_of,
            &slot_disp,
            &tmp_disp,
            &plan,
            save_base,
            env,
            bail_label,
        )?;
    }

    if let Some(bail) = bail_label {
        asm.bind(bail);
        asm.mov_ri64(RAX, 0);
        emit_restore_callee(asm, &plan, save_base);
        asm.epilogue();
        asm.ret();
    }
    for (slow, exc_lbl, ok_lbl) in safepoint_stubs {
        asm.bind(slow);
        emit_safepoint_slow_stub_x64(asm, env.rodata.safepoint_fn, exc_lbl, ok_lbl);
    }
    Ok(())
}

/// Cold slow-path stub for a safepoint on x86_64 (root ADR 0250): saves caller-saved GPRs and
/// `xmm0..=xmm7`, calls `rt_safepoint` if installed, restores all registers without clobbering
/// any, and branches to `exc_lbl` when `rt_safepoint` returns non-zero or `ok_lbl` otherwise.
fn emit_safepoint_slow_stub_x64(
    asm: &mut X64Asm,
    safepoint_fn: Option<usize>,
    exc_lbl: usize,
    ok_lbl: usize,
) {
    const FRAME_BYTES: i32 = 240; // 32 shadow + 9 GPRs (72) + saved ret (8) + 8 XMMs (128)
    const GPRS: [u8; 9] = [RAX, RCX, RDX, RSI, RDI, R8, R9, R10, R11];
    asm.sub_ri32(RSP, FRAME_BYTES);
    for (i, &r) in GPRS.iter().enumerate() {
        asm.store_m64(RSP, 32 + i as i32 * 8, r);
    }
    asm.mov_ri64(RAX, 0);
    asm.store_m64(RSP, 104, RAX);
    for xmm in 0..8u8 {
        asm.movdqu_xmm_to_rsp(xmm, 112 + i32::from(xmm) * 16);
    }
    if let Some(slot) = safepoint_fn {
        let skip = asm.new_label();
        asm.lea_rip(RAX, RelocTarget::Data(slot));
        asm.load_m64(RAX, RAX, 0);
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, skip);
        asm.call_r(RAX);
        asm.store_m64(RSP, 104, RAX);
        asm.bind(skip);
    }
    for xmm in 0..8u8 {
        asm.movdqu_rsp_to_xmm(xmm, 112 + i32::from(xmm) * 16);
    }
    for (i, &r) in GPRS.iter().enumerate().skip(1) {
        asm.load_m64(r, RSP, 32 + i as i32 * 8);
    }
    if exc_lbl != ok_lbl {
        let slow_ok = asm.new_label();
        asm.cmp_m64_rsp_imm0(104);
        asm.load_m64(RAX, RSP, 32); // preserves RFLAGS
        asm.jcc_label(Cc::E, slow_ok);
        asm.add_ri32(RSP, FRAME_BYTES);
        asm.jmp_label(exc_lbl);
        asm.bind(slow_ok);
        asm.add_ri32(RSP, FRAME_BYTES);
        asm.jmp_label(ok_lbl);
    } else {
        asm.load_m64(RAX, RSP, 32);
        asm.add_ri32(RSP, FRAME_BYTES);
        asm.jmp_label(ok_lbl);
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_ssa_inst<F, L>(
    asm: &mut X64Asm,
    func: &SsaFunc,
    inst: &SsaInst,
    loc_of: &L,
    slot_disp: &impl Fn(usize) -> i32,
    tmp_disp: &impl Fn(usize) -> i32,
    tmp_count: usize,
    local_alloc_disps: &BTreeMap<VReg, i32>,
    const_ints: &[Option<i64>],
    env: &X64EmitEnv<'_, F>,
    bail_label: Option<usize>,
) -> Result<(), LowerError>
where
    F: Fn(&str) -> String,
    L: Fn(VReg) -> RegLoc,
{
    let regs = arg_regs(env.os);
    let (a0, a1, a2) = (regs[0], regs[1], regs[2]);
    let emit_err_check = |asm: &mut X64Asm| {
        if let Some(bail) = bail_label {
            asm.lea_rip(R8, RelocTarget::Data(0));
            asm.load_m64(R9, R8, DATA_OFF_ERR as i32);
            asm.test_rr(R9, R9);
            asm.jcc_label(Cc::Ne, bail);
        }
    };
    match inst {
        SsaInst::ConstInt { dst, val } => {
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            asm.mov_ri64(rd, *val);
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::ConstBool { dst, val } => {
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            asm.mov_ri64(rd, i64::from(*val));
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::ConstFloat { dst, bits } => {
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            asm.mov_ri64(rd, *bits as i64);
            store_loc(asm, dl, rd, slot_disp);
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
            emit_caf_cell_ref_x64(asm, cell.data_off, &entry_sym, is_mt);
            store_loc(asm, loc_of(*dst), RDX, slot_disp);
        }
        SsaInst::ConstStr { dst, text } => {
            let off = env
                .rodata
                .offsets
                .get(text)
                .copied()
                .ok_or_else(|| LowerError::new(format!("missing string literal '{text}'")))?;
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            asm.lea_rip(rd, RelocTarget::Rodata(off));
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::HostOpaqueLit {
            dst,
            type_tag,
            handle,
        } => {
            asm.mov_ri64(a0, 24);
            asm.call_sym("__mimoid_alloc");
            if let Some(bail) = bail_label {
                asm.test_rr(RAX, RAX);
                asm.jcc_label(Cc::E, bail);
            }
            asm.mov_ri64(RCX, 1);
            asm.store_m32(RAX, 0, RCX);
            asm.mov_ri64(RCX, i64::from(TAG_HOST_OPAQUE));
            asm.store_m32(RAX, 4, RCX);
            asm.mov_ri64(RCX, i64::from(host_opaque_type_id(type_tag)));
            asm.store_m32(RAX, 8, RCX);
            asm.mov_ri64(RCX, 0);
            asm.store_m32(RAX, 12, RCX);
            asm.mov_ri64(RCX, *handle as i64);
            asm.store_m64(RAX, 16, RCX);
            store_loc(asm, loc_of(*dst), RAX, slot_disp);
        }
        SsaInst::BigIntLit { dst, neg, words } => {
            let mut trimmed = words.clone();
            while let Some(&0) = trimmed.last() {
                trimmed.pop();
            }
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            if let Some(imm) = small_int_imm_native(*neg, &trimmed) {
                asm.mov_ri64(rd, imm);
            } else {
                let off = env
                    .rodata
                    .bigint_offsets
                    .get(&(*neg, trimmed))
                    .copied()
                    .ok_or_else(|| LowerError::new("missing BigIntLit rodata entry"))?;
                asm.lea_rip(rd, RelocTarget::Rodata(off));
            }
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::UnOp { dst, op, arg, .. } => {
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            let ra = load_loc(asm, loc_of(*arg), RAX, slot_disp);
            match op {
                PrimOp::Neg => {
                    if rd != ra {
                        asm.mov_rr(rd, ra);
                    }
                    asm.neg_r(rd);
                }
                PrimOp::BitNot => {
                    if rd != ra {
                        asm.mov_rr(rd, ra);
                    }
                    asm.not_r(rd);
                }
                PrimOp::FNeg => {
                    asm.mov_ri64(RCX, i64::MIN);
                    if rd != ra {
                        asm.mov_rr(rd, ra);
                    }
                    asm.xor_rr(rd, RCX);
                }
                PrimOp::FAbs => {
                    asm.mov_ri64(RCX, i64::MAX);
                    if rd != ra {
                        asm.mov_rr(rd, ra);
                    }
                    asm.and_rr(rd, RCX);
                }
                PrimOp::FSqrt => {
                    asm.movq_xmm_r(0, ra);
                    asm.sqrtsd(0, 0);
                    asm.movq_r_xmm(rd, 0);
                }
                PrimOp::FRound32 => {
                    asm.movq_xmm_r(0, ra);
                    asm.cvtsd2ss(0, 0);
                    asm.cvtss2sd(0, 0);
                    asm.movq_r_xmm(rd, 0);
                }
                // Floats are kept in general registers, so the bits do not change.
                PrimOp::FloatToBits | PrimOp::BitsToFloat => {
                    if rd != ra {
                        asm.mov_rr(rd, ra);
                    }
                }
                PrimOp::IntToFloat => {
                    asm.cvtsi2sd_r(0, ra);
                    asm.movq_r_xmm(rd, 0);
                }
                PrimOp::FloatToInt => {
                    // `cvttsd2si` returns `i64::MIN` for every value it cannot represent;
                    // saturate, and turn NaN into 0 (root ADR 0170).
                    let done = asm.new_label();
                    let nan = asm.new_label();
                    asm.movq_xmm_r(0, ra);
                    asm.cvttsd2si_r(rd, 0);
                    asm.mov_ri64(RCX, i64::MIN);
                    asm.cmp_rr(rd, RCX);
                    asm.jcc_label(Cc::Ne, done);
                    asm.mov_ri64(RCX, 0);
                    asm.movq_xmm_r(1, RCX);
                    asm.ucomisd(0, 1);
                    asm.jcc_label(Cc::P, nan);
                    asm.jcc_label(Cc::Be, done);
                    asm.mov_ri64(rd, i64::MAX);
                    asm.jmp_label(done);
                    asm.bind(nan);
                    asm.mov_ri64(rd, 0);
                    asm.bind(done);
                }
                PrimOp::StrLen | PrimOp::ArrayLen | PrimOp::BytesLen => {
                    let nz = asm.new_label();
                    let done = asm.new_label();
                    asm.test_rr(ra, ra);
                    asm.jcc_label(Cc::Ne, nz);
                    asm.mov_ri64(rd, 0);
                    asm.jmp_label(done);
                    asm.bind(nz);
                    asm.load_m32z_to_64(rd, ra, 8);
                    asm.bind(done);
                }
                PrimOp::RefNew
                | PrimOp::RefGet
                | PrimOp::ArrayUnshare
                | PrimOp::BytesNew
                | PrimOp::ExactNew => {
                    if ra != a0 {
                        asm.mov_rr(a0, ra);
                    }
                    let helper = match op {
                        PrimOp::RefNew => "__mimoid_ref_new",
                        PrimOp::RefGet => "__mimoid_ref_get",
                        PrimOp::ArrayUnshare => crate::ARRAY_UNSHARE_SYM,
                        PrimOp::BytesNew => "__mimoid_bytes_new",
                        PrimOp::ExactNew => "__mimoid_box_new",
                        _ => unreachable!(),
                    };
                    asm.call_sym(helper);
                    if matches!(op, PrimOp::RefNew | PrimOp::ArrayUnshare | PrimOp::BytesNew) {
                        emit_err_check(asm);
                    }
                    store_loc(asm, dl, RAX, slot_disp);
                    return Ok(());
                }
                PrimOp::CharToStr | PrimOp::IntToStr => {
                    if ra != a0 {
                        asm.mov_rr(a0, ra);
                    }
                    let helper = if *op == PrimOp::CharToStr {
                        "__mimoid_char_to_str"
                    } else {
                        "__mimoid_int_to_str"
                    };
                    asm.call_sym(helper);
                    emit_err_check(asm);
                    store_loc(asm, dl, RAX, slot_disp);
                    return Ok(());
                }
                PrimOp::ExactIsSmall => {
                    if rd != ra {
                        asm.mov_rr(rd, ra);
                    }
                    asm.mov_ri64(RCX, 1);
                    asm.and_rr(rd, RCX);
                }
                PrimOp::ExactSmallVal => {
                    if rd != ra {
                        asm.mov_rr(rd, ra);
                    }
                    asm.sar_ri(rd, 1);
                }
                PrimOp::ExactFromSmall => {
                    if rd != ra {
                        asm.mov_rr(rd, ra);
                    }
                    asm.shl_ri(rd, 1);
                    asm.mov_ri64(RCX, 1);
                    asm.or_rr(rd, RCX);
                }
                PrimOp::ExactLen | PrimOp::ExactNeg => {
                    // The sign is the top bit of the length. Null has no words.
                    let null = asm.new_label();
                    asm.mov_ri64(RCX, 0);
                    asm.test_rr(ra, ra);
                    asm.jcc_label(Cc::E, null);
                    asm.load_m32z_to_64(RCX, ra, 8);
                    asm.bind(null);
                    if *op == PrimOp::ExactLen {
                        asm.shl_ri(RCX, 33);
                        asm.shr_ri(RCX, 33);
                    } else {
                        asm.shr_ri(RCX, 31);
                    }
                    asm.mov_rr(rd, RCX);
                }
                PrimOp::ClosureArity => {
                    // The total, without the flag in its top bit, less the captures.
                    let null = asm.new_label();
                    let done = asm.new_label();
                    asm.test_rr(ra, ra);
                    asm.jcc_label(Cc::E, null);
                    asm.load_m32z_to_64(RCX, ra, 12);
                    asm.shl_ri(RCX, 33);
                    asm.shr_ri(RCX, 33);
                    asm.load_m32z_to_64(rd, ra, 8);
                    asm.sub_rr(RCX, rd);
                    asm.mov_rr(rd, RCX);
                    asm.jmp_label(done);
                    asm.bind(null);
                    asm.mov_ri64(rd, 0);
                    asm.bind(done);
                }
                PrimOp::ExactIsNull => {
                    asm.test_rr(ra, ra);
                    asm.setcc_r(rd, Cc::E);
                }
                PrimOp::ExactFailed => {
                    asm.lea_rip(RCX, RelocTarget::Data(0));
                    asm.load_m64(RCX, RCX, DATA_OFF_ERR as i32);
                    asm.test_rr(RCX, RCX);
                    asm.setcc_r(rd, Cc::Ne);
                }
                _ => return Err(LowerError::new("invalid unary op")),
            }
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::TriOp {
            dst,
            op,
            arg0,
            arg1,
            arg2,
        } => match op {
            PrimOp::StrSlice | PrimOp::ArraySet => {
                let r0 = load_loc(asm, loc_of(*arg0), a0, slot_disp);
                let r1 = load_loc(asm, loc_of(*arg1), a1, slot_disp);
                let r2 = load_loc(asm, loc_of(*arg2), a2, slot_disp);
                if r0 != a0 {
                    asm.mov_rr(a0, r0);
                }
                if r1 != a1 {
                    asm.mov_rr(a1, r1);
                }
                if r2 != a2 {
                    asm.mov_rr(a2, r2);
                }
                let helper = if *op == PrimOp::StrSlice {
                    "__mimoid_str_slice"
                } else {
                    "__mimoid_array_set"
                };
                asm.call_sym(helper);
                if *op == PrimOp::StrSlice {
                    emit_err_check(asm);
                }
                store_loc(asm, loc_of(*dst), RAX, slot_disp);
            }
            PrimOp::BytesSet => {
                let r0 = load_loc(asm, loc_of(*arg0), RAX, slot_disp);
                let r1 = load_loc(asm, loc_of(*arg1), RCX, slot_disp);
                let r2 = load_loc(asm, loc_of(*arg2), RDX, slot_disp);
                let done = asm.new_label();
                asm.test_rr(r0, r0);
                asm.jcc_label(Cc::E, done);
                asm.cmp_ri32(r1, 0);
                asm.jcc_label(Cc::L, done);
                asm.load_m32z_to_64(R8, r0, 8);
                asm.cmp_rr(r1, R8);
                asm.jcc_label(Cc::Ge, done);
                asm.mov_rr(R8, r0);
                asm.add_rr(R8, r1);
                asm.store_m8_disp(R8, 16, r2);
                asm.bind(done);
                let dl = loc_of(*dst);
                let rd = dst_loc_reg(dl, RAX);
                asm.mov_ri64(rd, 0);
                store_loc(asm, dl, rd, slot_disp);
            }
            PrimOp::BytesSetU32 => {
                let r0 = load_loc(asm, loc_of(*arg0), RAX, slot_disp);
                let r1 = load_loc(asm, loc_of(*arg1), RCX, slot_disp);
                let r2 = load_loc(asm, loc_of(*arg2), RDX, slot_disp);
                let done = asm.new_label();
                asm.test_rr(r0, r0);
                asm.jcc_label(Cc::E, done);
                asm.cmp_ri32(r1, 0);
                asm.jcc_label(Cc::L, done);
                asm.load_m32z_to_64(R8, r0, 8);
                asm.cmp_ri32(R8, 4);
                asm.jcc_label(Cc::B, done);
                asm.sub_ri32(R8, 4);
                asm.shr_ri(R8, 2);
                asm.cmp_rr(r1, R8);
                asm.jcc_label(Cc::A, done);
                asm.mov_rr(R8, r1);
                asm.shl_ri(R8, 2);
                asm.add_rr(R8, r0);
                asm.store_m32(R8, 16, r2);
                asm.bind(done);
                let dl = loc_of(*dst);
                let rd = dst_loc_reg(dl, RAX);
                asm.mov_ri64(rd, 0);
                store_loc(asm, dl, rd, slot_disp);
            }
            PrimOp::ExactSetWord => {
                let r0 = load_loc(asm, loc_of(*arg0), RAX, slot_disp);
                let r1 = load_loc(asm, loc_of(*arg1), RCX, slot_disp);
                let r2 = load_loc(asm, loc_of(*arg2), RDX, slot_disp);
                asm.store_m64_idx8(r0, r1, 16, r2);
                // The library never uses the result.
            }
            PrimOp::ExactFinish => {
                emit_call_args(
                    asm,
                    &[*arg0, *arg1, *arg2],
                    loc_of,
                    slot_disp,
                    tmp_disp,
                    env.os,
                );
                asm.call_sym("__mimoid_box_finish");
                store_loc(asm, loc_of(*dst), RAX, slot_disp);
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
                slot_disp,
                tmp_disp,
                env.os,
            );
            asm.rt_call_sym("__mimoid_bytes_copy", env.os.is_windows());
            store_loc(asm, loc_of(*dst), RAX, slot_disp);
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
                slot_disp,
                tmp_disp,
                env.os,
            );
            asm.rt_call_sym("__mimoid_bytes_fill", env.os.is_windows());
            store_loc(asm, loc_of(*dst), RAX, slot_disp);
        }
        SsaInst::BinOp {
            dst, op, lhs, rhs, ..
        } => {
            let dl = loc_of(*dst);
            match op {
                PrimOp::Append | PrimOp::StrEq => {
                    let r0 = load_loc(asm, loc_of(*lhs), a0, slot_disp);
                    if r0 != a0 {
                        asm.mov_rr(a0, r0);
                    }
                    let r1 = load_loc(asm, loc_of(*rhs), a1, slot_disp);
                    if r1 != a1 {
                        asm.mov_rr(a1, r1);
                    }
                    let helper = if matches!(op, PrimOp::Append) {
                        "__mimoid_append"
                    } else {
                        "__mimoid_str_eq"
                    };
                    asm.call_sym(helper);
                    if matches!(op, PrimOp::Append) {
                        emit_err_check(asm);
                    }
                    store_loc(asm, dl, RAX, slot_disp);
                }
                PrimOp::ExactToStr => {
                    emit_call_args(asm, &[*lhs, *rhs], loc_of, slot_disp, tmp_disp, env.os);
                    asm.call_sym("__mimoid_box_to_str");
                    store_loc(asm, dl, RAX, slot_disp);
                }
                PrimOp::UMulHi => {
                    let rl = load_loc(asm, loc_of(*lhs), RAX, slot_disp);
                    let rr = load_loc(asm, loc_of(*rhs), RCX, slot_disp);
                    if rl != RAX {
                        asm.mov_rr(RAX, rl);
                    }
                    asm.umul_r(rr);
                    store_loc(asm, dl, RDX, slot_disp);
                }
                PrimOp::ExactWord => {
                    let rl = load_loc(asm, loc_of(*lhs), RAX, slot_disp);
                    let rr = load_loc(asm, loc_of(*rhs), RCX, slot_disp);
                    let rd = dst_loc_reg(dl, RAX);
                    asm.load_m64_idx8(rd, rl, rr, 16);
                    store_loc(asm, dl, rd, slot_disp);
                }
                PrimOp::Div | PrimOp::Mod => {
                    let rl = load_loc(asm, loc_of(*lhs), RAX, slot_disp);
                    if rl != RAX {
                        asm.mov_rr(RAX, rl);
                    }
                    let rr = load_loc(asm, loc_of(*rhs), RCX, slot_disp);
                    let is_div = matches!(op, PrimOp::Div);
                    let res = if is_div { RAX } else { RDX };
                    // `idiv` faults on a divisor of 0 and on `MIN / -1`; give both the values of
                    // root ADR 0170 instead.
                    let checked =
                        !matches!(const_ints.get(*rhs), Some(Some(d)) if *d != 0 && *d != -1);
                    let done = asm.new_label();
                    if checked {
                        let not_zero = asm.new_label();
                        let divide = asm.new_label();
                        asm.test_rr(rr, rr);
                        asm.jcc_label(Cc::Ne, not_zero);
                        if is_div {
                            asm.mov_ri64(RAX, 0);
                        } else {
                            asm.mov_rr(RDX, RAX);
                        }
                        asm.jmp_label(done);
                        asm.bind(not_zero);
                        asm.cmp_ri32(rr, -1);
                        asm.jcc_label(Cc::Ne, divide);
                        if is_div {
                            asm.neg_r(RAX);
                        } else {
                            asm.mov_ri64(RDX, 0);
                        }
                        asm.jmp_label(done);
                        asm.bind(divide);
                    }
                    asm.idiv_r(rr);
                    asm.bind(done);
                    store_loc(asm, dl, res, slot_disp);
                }
                PrimOp::Eq | PrimOp::Ne | PrimOp::Lt | PrimOp::Le | PrimOp::Gt | PrimOp::Ge => {
                    let rl = load_loc(asm, loc_of(*lhs), RAX, slot_disp);
                    let rr = load_loc(asm, loc_of(*rhs), RCX, slot_disp);
                    asm.cmp_rr(rl, rr);
                    let cc = match op {
                        PrimOp::Eq => Cc::E,
                        PrimOp::Ne => Cc::Ne,
                        PrimOp::Lt => Cc::L,
                        PrimOp::Le => Cc::Le,
                        PrimOp::Gt => Cc::G,
                        PrimOp::Ge => Cc::Ge,
                        _ => unreachable!(),
                    };
                    let rd = dst_loc_reg(dl, RAX);
                    asm.setcc_r(rd, cc);
                    store_loc(asm, dl, rd, slot_disp);
                }
                PrimOp::Add
                | PrimOp::Sub
                | PrimOp::Mul
                | PrimOp::BitAnd
                | PrimOp::BitOr
                | PrimOp::BitXor => {
                    let rl = load_loc(asm, loc_of(*lhs), RAX, slot_disp);
                    let rr = load_loc(asm, loc_of(*rhs), RCX, slot_disp);
                    let work = if let RegLoc::Reg(rd) = dl
                        && (rd == rl || rd != rr)
                    {
                        if rd != rl {
                            asm.mov_rr(rd, rl);
                        }
                        rd
                    } else {
                        if rl != RAX {
                            asm.mov_rr(RAX, rl);
                        }
                        RAX
                    };
                    match op {
                        PrimOp::Add => asm.add_rr(work, rr),
                        PrimOp::Sub => asm.sub_rr(work, rr),
                        PrimOp::Mul => asm.imul_rr(work, rr),
                        PrimOp::BitAnd => asm.and_rr(work, rr),
                        PrimOp::BitOr => asm.or_rr(work, rr),
                        PrimOp::BitXor => asm.xor_rr(work, rr),
                        _ => unreachable!(),
                    }
                    store_loc(asm, dl, work, slot_disp);
                }
                PrimOp::Shl | PrimOp::LShr | PrimOp::AShr => {
                    let rl = load_loc(asm, loc_of(*lhs), RAX, slot_disp);
                    let rr = load_loc(asm, loc_of(*rhs), RCX, slot_disp);
                    let work = dst_loc_reg(dl, RAX);
                    if rr != RCX {
                        asm.mov_rr(RCX, rr);
                    }
                    if work != rl {
                        asm.mov_rr(work, rl);
                    }
                    match op {
                        PrimOp::Shl => asm.shl_cl(work),
                        PrimOp::LShr => asm.shr_cl(work),
                        PrimOp::AShr => asm.sar_cl(work),
                        _ => unreachable!(),
                    }
                    store_loc(asm, dl, work, slot_disp);
                }
                PrimOp::UDiv | PrimOp::UMod => {
                    let rl = load_loc(asm, loc_of(*lhs), RAX, slot_disp);
                    let rr = load_loc(asm, loc_of(*rhs), RCX, slot_disp);
                    let rd = dst_loc_reg(dl, RAX);
                    let nz = asm.new_label();
                    let done = asm.new_label();
                    asm.test_rr(rr, rr);
                    asm.jcc_label(Cc::Ne, nz);
                    asm.mov_ri64(rd, 0);
                    asm.jmp_label(done);
                    asm.bind(nz);
                    if rl != RAX {
                        asm.mov_rr(RAX, rl);
                    }
                    asm.udiv_r(rr);
                    let res = if *op == PrimOp::UDiv { RAX } else { RDX };
                    if rd != res {
                        asm.mov_rr(rd, res);
                    }
                    asm.bind(done);
                    store_loc(asm, dl, rd, slot_disp);
                }
                PrimOp::ULt | PrimOp::ULe | PrimOp::UGt | PrimOp::UGe => {
                    let rl = load_loc(asm, loc_of(*lhs), RAX, slot_disp);
                    let rr = load_loc(asm, loc_of(*rhs), RCX, slot_disp);
                    asm.cmp_rr(rl, rr);
                    let cc = match op {
                        PrimOp::ULt => Cc::B,
                        PrimOp::ULe => Cc::Be,
                        PrimOp::UGt => Cc::A,
                        PrimOp::UGe => Cc::Ae,
                        _ => unreachable!(),
                    };
                    let rd = dst_loc_reg(dl, RAX);
                    asm.setcc_r(rd, cc);
                    store_loc(asm, dl, rd, slot_disp);
                }
                PrimOp::FAdd | PrimOp::FSub | PrimOp::FMul | PrimOp::FDiv => {
                    let rl = load_loc(asm, loc_of(*lhs), RAX, slot_disp);
                    let rr = load_loc(asm, loc_of(*rhs), RCX, slot_disp);
                    asm.movq_xmm_r(0, rl);
                    asm.movq_xmm_r(1, rr);
                    match op {
                        PrimOp::FAdd => asm.addsd(0, 1),
                        PrimOp::FSub => asm.subsd(0, 1),
                        PrimOp::FMul => asm.mulsd(0, 1),
                        PrimOp::FDiv => asm.divsd(0, 1),
                        _ => unreachable!(),
                    }
                    let rd = dst_loc_reg(dl, RAX);
                    asm.movq_r_xmm(rd, 0);
                    store_loc(asm, dl, rd, slot_disp);
                }
                PrimOp::FEq
                | PrimOp::FNe
                | PrimOp::FLt
                | PrimOp::FLe
                | PrimOp::FGt
                | PrimOp::FGe => {
                    let rl = load_loc(asm, loc_of(*lhs), RAX, slot_disp);
                    let rr = load_loc(asm, loc_of(*rhs), RCX, slot_disp);
                    let rd = dst_loc_reg(dl, RAX);
                    asm.movq_xmm_r(0, rl);
                    asm.movq_xmm_r(1, rr);
                    match op {
                        PrimOp::FEq => {
                            asm.ucomisd(0, 1);
                            asm.setcc_r(rd, Cc::E);
                            asm.setcc_r(RCX, Cc::Np);
                            asm.and_rr(rd, RCX);
                        }
                        PrimOp::FNe => {
                            asm.ucomisd(0, 1);
                            asm.setcc_r(rd, Cc::Ne);
                            asm.setcc_r(RCX, Cc::P);
                            asm.or_rr(rd, RCX);
                        }
                        PrimOp::FGt => {
                            asm.ucomisd(0, 1);
                            asm.setcc_r(rd, Cc::A);
                        }
                        PrimOp::FGe => {
                            asm.ucomisd(0, 1);
                            asm.setcc_r(rd, Cc::Ae);
                        }
                        PrimOp::FLt => {
                            asm.ucomisd(1, 0);
                            asm.setcc_r(rd, Cc::A);
                        }
                        PrimOp::FLe => {
                            asm.ucomisd(1, 0);
                            asm.setcc_r(rd, Cc::Ae);
                        }
                        _ => unreachable!(),
                    }
                    store_loc(asm, dl, rd, slot_disp);
                }
                PrimOp::StrByteAt | PrimOp::BytesGet => {
                    let rl = load_loc(asm, loc_of(*lhs), RAX, slot_disp);
                    let rr = load_loc(asm, loc_of(*rhs), RCX, slot_disp);
                    let rd = dst_loc_reg(dl, RAX);
                    let oob = asm.new_label();
                    let done = asm.new_label();
                    asm.test_rr(rl, rl);
                    asm.jcc_label(Cc::E, oob);
                    asm.cmp_ri32(rr, 0);
                    asm.jcc_label(Cc::L, oob);
                    asm.load_m32z_to_64(RDX, rl, 8);
                    asm.cmp_rr(rr, RDX);
                    asm.jcc_label(Cc::Ge, oob);
                    asm.mov_rr(RDX, rl);
                    asm.add_rr(RDX, rr);
                    asm.load_m8z_disp(rd, RDX, 16);
                    asm.jmp_label(done);
                    asm.bind(oob);
                    asm.mov_ri64(rd, -1);
                    asm.bind(done);
                    store_loc(asm, dl, rd, slot_disp);
                }
                PrimOp::BytesGetU32 => {
                    let rl = load_loc(asm, loc_of(*lhs), RAX, slot_disp);
                    let rr = load_loc(asm, loc_of(*rhs), RCX, slot_disp);
                    let rd = dst_loc_reg(dl, RAX);
                    let oob = asm.new_label();
                    let done = asm.new_label();
                    asm.test_rr(rl, rl);
                    asm.jcc_label(Cc::E, oob);
                    asm.cmp_ri32(rr, 0);
                    asm.jcc_label(Cc::L, oob);
                    asm.load_m32z_to_64(RDX, rl, 8);
                    asm.cmp_ri32(RDX, 4);
                    asm.jcc_label(Cc::B, oob);
                    asm.sub_ri32(RDX, 4);
                    asm.shr_ri(RDX, 2);
                    asm.cmp_rr(rr, RDX);
                    asm.jcc_label(Cc::A, oob);
                    asm.mov_rr(RDX, rr);
                    asm.shl_ri(RDX, 2);
                    asm.add_rr(RDX, rl);
                    asm.load_m32z_to_64(rd, RDX, 16);
                    asm.jmp_label(done);
                    asm.bind(oob);
                    asm.mov_ri64(rd, 0);
                    asm.bind(done);
                    store_loc(asm, dl, rd, slot_disp);
                }
                PrimOp::RefSet | PrimOp::ArrayNew | PrimOp::ArrayGet => {
                    let r0 = load_loc(asm, loc_of(*lhs), a0, slot_disp);
                    let r1 = load_loc(asm, loc_of(*rhs), a1, slot_disp);
                    if r0 != a0 {
                        asm.mov_rr(a0, r0);
                    }
                    if r1 != a1 {
                        asm.mov_rr(a1, r1);
                    }
                    let helper = match op {
                        PrimOp::RefSet => "__mimoid_ref_set",
                        PrimOp::ArrayNew => "__mimoid_array_new",
                        PrimOp::ArrayGet => "__mimoid_array_get",
                        _ => unreachable!(),
                    };
                    asm.call_sym(helper);
                    if *op == PrimOp::ArrayNew {
                        emit_err_check(asm);
                    }
                    store_loc(asm, dl, RAX, slot_disp);
                }
                _ => return Err(LowerError::new("unary/ternary op in binop")),
            }
        }
        SsaInst::Select {
            dst,
            cond,
            then_val,
            else_val,
        } => {
            let r_else = load_loc(asm, loc_of(*else_val), RAX, slot_disp);
            let r_then = load_loc(asm, loc_of(*then_val), RCX, slot_disp);
            let r_cond = load_loc(asm, loc_of(*cond), RDX, slot_disp);
            let dl = loc_of(*dst);
            let work = if let RegLoc::Reg(rd) = dl
                && rd < 8
                && rd != r_then
                && rd != r_cond
            {
                if rd != r_else {
                    asm.mov_rr(rd, r_else);
                }
                rd
            } else {
                if r_else != RAX {
                    asm.mov_rr(RAX, r_else);
                }
                RAX
            };
            let src_then = if r_then >= 8 {
                asm.mov_rr(RCX, r_then);
                RCX
            } else {
                r_then
            };
            asm.test_rr(r_cond, r_cond);
            asm.cmovne_rr(work, src_then);
            store_loc(asm, dl, work, slot_disp);
        }
        SsaInst::AllocCon {
            dst,
            tag,
            fields,
            is_local,
        } => {
            if *is_local && let Some(&disp) = local_alloc_disps.get(dst) {
                asm.lea_m64(RAX, RBP, disp);
            } else if *tag == TAG_TRAMP_DONE
                && let Some((slot, _)) = env.rodata.bounce_slot
            {
                asm.lea_rip(RAX, RelocTarget::Data(slot));
            } else {
                asm.mov_ri64(a0, (16 + fields.len() * 8) as i64);
                asm.call_sym("__mimoid_alloc_uninit");
                if let Some(bail) = bail_label {
                    asm.test_rr(RAX, RAX);
                    asm.jcc_label(Cc::E, bail);
                }
            }
            emit_init_con_fields(asm, func, *tag, fields, loc_of, slot_disp);
            if *is_local && local_alloc_disps.contains_key(dst) {
                asm.mov_ri64(RCX, i64::from(i32::MAX));
                asm.store_m32(RAX, 0, RCX);
            }
            store_loc(asm, loc_of(*dst), RAX, slot_disp);
        }
        SsaInst::DropReuse { dst_token, src, .. } => {
            let rs = load_loc(asm, loc_of(*src), a0, slot_disp);
            if rs != a0 {
                asm.mov_rr(a0, rs);
            }
            let slow = asm.new_label();
            let done = asm.new_label();
            asm.test_rr(a0, a0);
            asm.jcc_label(Cc::E, slow);
            let rc_tmp = if env.os.is_windows() { R11 } else { RCX };
            asm.load_m32z_to_64(rc_tmp, a0, 0);
            asm.cmp_ri32(rc_tmp, 1);
            asm.jcc_label(Cc::Ne, slow);
            asm.mov_rr(RAX, a0);
            asm.jmp_label(done);
            asm.bind(slow);
            asm.call_sym("__mimoid_drop_reuse");
            asm.bind(done);
            store_loc(asm, loc_of(*dst_token), RAX, slot_disp);
        }
        SsaInst::AllocReuse {
            dst,
            token,
            tag,
            fields,
            guaranteed_unique,
        } => {
            let rt = load_loc(asm, loc_of(*token), RAX, slot_disp);
            if rt != RAX {
                asm.mov_rr(RAX, rt);
            }
            if !*guaranteed_unique {
                let have_tok = asm.new_label();
                asm.test_rr(RAX, RAX);
                asm.jcc_label(Cc::Ne, have_tok);
                asm.mov_ri64(a0, (16 + fields.len() * 8) as i64);
                asm.call_sym("__mimoid_alloc_uninit");
                if let Some(bail) = bail_label {
                    asm.test_rr(RAX, RAX);
                    asm.jcc_label(Cc::E, bail);
                }
                asm.bind(have_tok);
            }
            emit_init_con_fields(asm, func, *tag, fields, loc_of, slot_disp);
            store_loc(asm, loc_of(*dst), RAX, slot_disp);
        }
        SsaInst::Dup { src } => {
            if func
                .vreg_types
                .get(*src)
                .is_none_or(|t| t.may_be_heap_ptr())
            {
                let rs = load_loc(asm, loc_of(*src), a0, slot_disp);
                let done = asm.new_label();
                if matches!(
                    func.vreg_types.get(*src),
                    None | Some(ValType::SmallInt | ValType::Unknown)
                ) {
                    asm.test_ri32(rs, 1);
                    asm.jcc_label(Cc::Ne, done);
                }
                if rs != a0 {
                    asm.mov_rr(a0, rs);
                }
                asm.call_sym("__mimoid_dup");
                asm.bind(done);
            }
        }
        SsaInst::Drop { src } => {
            if func
                .vreg_types
                .get(*src)
                .is_none_or(|t| t.may_be_heap_ptr())
            {
                let rs = load_loc(asm, loc_of(*src), a0, slot_disp);
                let done = asm.new_label();
                if matches!(
                    func.vreg_types.get(*src),
                    None | Some(ValType::SmallInt | ValType::Unknown)
                ) {
                    asm.test_ri32(rs, 1);
                    asm.jcc_label(Cc::Ne, done);
                }
                if rs != a0 {
                    asm.mov_rr(a0, rs);
                }
                asm.call_sym("__mimoid_drop");
                asm.bind(done);
            }
        }
        SsaInst::LoadTag { dst, src } => {
            let rs = load_loc(asm, loc_of(*src), RCX, slot_disp);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            asm.load_m32s_to_64(rd, rs, 4);
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::LoadField { dst, src, index } => {
            let rs = load_loc(asm, loc_of(*src), RCX, slot_disp);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            asm.load_m64(rd, rs, (16 + index * 8) as i32);
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::StoreField {
            obj,
            byte_offset,
            val,
        } => {
            let ro = load_loc(asm, loc_of(*obj), RAX, slot_disp);
            let rv = load_loc(asm, loc_of(*val), RCX, slot_disp);
            asm.store_m64(ro, *byte_offset as i32, rv);
        }
        SsaInst::MakeCyclic { obj } => {
            let ro = load_loc(asm, loc_of(*obj), a0, slot_disp);
            if ro != a0 {
                asm.mov_rr(a0, ro);
            }
            asm.call_sym(CYCLE_NEW_SYM);
        }
        SsaInst::MakeImmortal { obj } => {
            let ro = load_loc(asm, loc_of(*obj), RAX, slot_disp);
            asm.mov_ri64(RCX, i64::from(i32::MAX));
            asm.store_m32(ro, 0, RCX);
        }
        SsaInst::Call {
            dst,
            func: callee,
            args,
        } => {
            if !env.fn_lookup.contains(callee) {
                return Err(LowerError::new(format!("unknown function '{callee}'")));
            }
            if env.metering_active {
                asm.call_sym("__mimoid_enter_depth");
                if let Some(bail) = bail_label {
                    asm.test_rr(RAX, RAX);
                    asm.jcc_label(Cc::Ne, bail);
                }
            }
            emit_call_args(asm, args, loc_of, slot_disp, tmp_disp, env.os);
            asm.call_sym(&(env.user_sym)(callee));
            store_loc(asm, loc_of(*dst), RAX, slot_disp);
            if env.metering_active {
                asm.call_sym("__mimoid_leave_depth");
                if !super::checks_failures_itself(func) {
                    emit_err_check(asm);
                }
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
                let init_done = asm.new_label();
                asm.lea_rip(RAX, RelocTarget::Data(off));
                asm.load_m64(RCX, RAX, 16);
                asm.test_rr(RCX, RCX);
                asm.jcc_label(Cc::Ne, init_done);
                asm.mov_ri64(RCX, i64::from(i32::MAX));
                asm.store_m32(RAX, 0, RCX);
                asm.mov_ri64(RCX, i64::from(TAG_CLOSURE));
                asm.store_m32(RAX, 4, RCX);
                asm.mov_ri64(RCX, 0);
                asm.store_m32(RAX, 8, RCX);
                asm.mov_ri64(RCX, i64::from(arity_and_flags));
                asm.store_m32(RAX, 12, RCX);
                if let Some(ref ssym) = step_sym {
                    asm.lea_rip(RCX, RelocTarget::Func(ssym.clone()));
                } else {
                    asm.mov_ri64(RCX, 0);
                }
                asm.store_m64(RAX, 24, RCX);
                asm.lea_rip(RCX, RelocTarget::Func(adapter_sym));
                asm.store_m64(RAX, 16, RCX); // release store (x86 TSO)
                asm.bind(init_done);
                store_loc(asm, dl, RAX, slot_disp);
            } else {
                asm.mov_ri64(a0, (32 + captures.len() * 8) as i64);
                asm.call_sym("__mimoid_alloc_uninit");
                if let Some(bail) = bail_label {
                    asm.test_rr(RAX, RAX);
                    asm.jcc_label(Cc::E, bail);
                }
                asm.mov_ri64(RCX, 1);
                asm.store_m32(RAX, 0, RCX);
                asm.mov_ri64(RCX, i64::from(TAG_CLOSURE));
                asm.store_m32(RAX, 4, RCX);
                asm.mov_ri64(RCX, captures.len() as i64);
                asm.store_m32(RAX, 8, RCX);
                asm.mov_ri64(RCX, i64::from(arity_and_flags));
                asm.store_m32(RAX, 12, RCX);
                asm.lea_rip(RCX, RelocTarget::Func(adapter_sym));
                asm.store_m64(RAX, 16, RCX);
                if let Some(ssym) = step_sym {
                    asm.lea_rip(RCX, RelocTarget::Func(ssym));
                } else {
                    asm.mov_ri64(RCX, 0);
                }
                asm.store_m64(RAX, 24, RCX);
                for (i, c) in captures.iter().enumerate() {
                    let rc = load_loc(asm, loc_of(*c), RCX, slot_disp);
                    asm.store_m64(RAX, (32 + i * 8) as i32, rc);
                }
                store_loc(asm, loc_of(*dst), RAX, slot_disp);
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
            if let Some((slot, _)) = env.rodata.bounce_slot {
                asm.lea_rip(RAX, RelocTarget::Data(slot));
            } else {
                asm.mov_ri64(a0, (24 + captures.len() * 8) as i64);
                asm.call_sym("__mimoid_alloc_uninit");
                if let Some(bail) = bail_label {
                    asm.test_rr(RAX, RAX);
                    asm.jcc_label(Cc::E, bail);
                }
            }
            asm.mov_ri64(RCX, 1);
            asm.store_m32(RAX, 0, RCX);
            asm.mov_ri64(RCX, i64::from(TAG_TRAMP_MORE));
            asm.store_m32(RAX, 4, RCX);
            asm.mov_ri64(RCX, captures.len() as i64);
            asm.store_m32(RAX, 8, RCX);
            asm.mov_ri64(RCX, i64::from(non_ptr_mask));
            asm.store_m32(RAX, 12, RCX);
            asm.mov_ri64(RCX, bounce_id as i64);
            asm.store_m32(RAX, 16, RCX);
            asm.mov_ri64(RCX, -1);
            asm.store_m32(RAX, 20, RCX);
            for (i, c) in captures.iter().enumerate() {
                let rc = load_loc(asm, loc_of(*c), RCX, slot_disp);
                asm.store_m64(RAX, (24 + i * 8) as i32, rc);
            }
            store_loc(asm, loc_of(*dst), RAX, slot_disp);
        }
        SsaInst::AllocThunk {
            dst,
            func: thunk_fn,
            captures,
            result_traced,
        } => {
            let size = 32usize.max(24 + captures.len() * 8);
            let meta: u32 = (u32::from(*result_traced) << 31) | (captures.len() as u32);
            asm.mov_ri64(a0, size as i64);
            asm.call_sym("__mimoid_alloc_uninit");
            if let Some(bail) = bail_label {
                asm.test_rr(RAX, RAX);
                asm.jcc_label(Cc::E, bail);
            }
            asm.mov_ri64(RCX, 1);
            asm.store_m32(RAX, 0, RCX);
            asm.mov_ri64(RCX, i64::from(TAG_THUNK));
            asm.store_m32(RAX, 4, RCX);
            asm.mov_ri64(RCX, i64::from(THUNK_STATE_UNFORCED));
            asm.store_m32(RAX, 8, RCX);
            asm.mov_ri64(RCX, i64::from(meta));
            asm.store_m32(RAX, 12, RCX);
            asm.lea_rip(RCX, RelocTarget::Func((env.user_sym)(thunk_fn)));
            asm.store_m64(RAX, 16, RCX);
            if captures.is_empty() {
                asm.mov_ri64(RCX, 0);
                asm.store_m64(RAX, 24, RCX);
            } else {
                for (i, c) in captures.iter().enumerate() {
                    let rc = load_loc(asm, loc_of(*c), RCX, slot_disp);
                    asm.store_m64(RAX, (24 + i * 8) as i32, rc);
                }
            }
            store_loc(asm, loc_of(*dst), RAX, slot_disp);
        }
        SsaInst::Force { dst, src } => {
            let dl = loc_of(*dst);
            if !func
                .vreg_types
                .get(*src)
                .copied()
                .is_none_or(ValType::may_be_heap_ptr)
            {
                let rs = load_loc(asm, loc_of(*src), RCX, slot_disp);
                let rd = dst_loc_reg(dl, RAX);
                if rd != rs {
                    asm.mov_rr(rd, rs);
                }
                store_loc(asm, dl, rd, slot_disp);
            } else {
                let rs = load_loc(asm, loc_of(*src), a0, slot_disp);
                if rs != a0 {
                    asm.mov_rr(a0, rs);
                }
                asm.call_sym("__mimoid_force");
                store_loc(asm, dl, RAX, slot_disp);
                emit_err_check(asm);
            }
        }
        SsaInst::ThunkYield { .. } | SsaInst::Safepoint => {}
        SsaInst::ClosureFlags { dst, closure } => {
            let rc = load_loc(asm, loc_of(*closure), RCX, slot_disp);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            let non_null = asm.new_label();
            let has_step = asm.new_label();
            let ret_neg1 = asm.new_label();
            let done = asm.new_label();
            asm.test_rr(rc, rc);
            asm.jcc_label(Cc::Ne, non_null);
            asm.bind(ret_neg1);
            asm.mov_ri64(rd, -1);
            asm.jmp_label(done);
            asm.bind(non_null);
            asm.load_m64(R8, rc, 24); // step_adapter_ptr
            asm.test_rr(R8, R8);
            asm.jcc_label(Cc::E, ret_neg1);
            asm.load_m32z_to_64(R8, rc, 12); // arity | (is_tramp_k << 31)
            asm.mov_ri64(R9, 0x8000_0000);
            asm.and_rr(R8, R9);
            asm.test_rr(R8, R8);
            asm.jcc_label(Cc::Ne, has_step);
            asm.mov_ri64(rd, 0);
            asm.jmp_label(done);
            asm.bind(has_step);
            asm.mov_ri64(rd, 0x4000_0000);
            asm.bind(done);
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::ApplyClosure { dst, closure, args } => {
            if env.metering_active {
                asm.call_sym("__mimoid_enter_depth");
                if let Some(bail) = bail_label {
                    asm.test_rr(RAX, RAX);
                    asm.jcc_label(Cc::Ne, bail);
                }
            }
            emit_apply_closure_seq(asm, *dst, *closure, args, loc_of, slot_disp, false, env.os);
            if env.metering_active {
                asm.call_sym("__mimoid_leave_depth");
                emit_err_check(asm);
            }
        }
        SsaInst::ApplyClosureStep { dst, closure, args } => {
            if env.metering_active {
                asm.call_sym("__mimoid_enter_depth");
                if let Some(bail) = bail_label {
                    asm.test_rr(RAX, RAX);
                    asm.jcc_label(Cc::Ne, bail);
                }
            }
            emit_apply_closure_seq(asm, *dst, *closure, args, loc_of, slot_disp, true, env.os);
            if env.metering_active {
                asm.call_sym("__mimoid_leave_depth");
                emit_err_check(asm);
            }
        }
        SsaInst::ApplyBounce { dst, bounce } => {
            if env.metering_active {
                asm.call_sym("__mimoid_enter_depth");
                if let Some(bail) = bail_label {
                    asm.test_rr(RAX, RAX);
                    asm.jcc_label(Cc::Ne, bail);
                }
            }
            let rb = load_loc(asm, loc_of(*bounce), a0, slot_disp);
            if rb != a0 {
                asm.mov_rr(a0, rb);
            }
            asm.call_sym("__mimoid_apply_bounce");
            store_loc(asm, loc_of(*dst), RAX, slot_disp);
            if env.metering_active {
                asm.call_sym("__mimoid_leave_depth");
                emit_err_check(asm);
            }
        }
        SsaInst::Builtin { dst, name, args } => match (name.as_str(), args.as_slice()) {
            ("List.length", [xs]) => {
                let rxs = load_loc(asm, loc_of(*xs), a0, slot_disp);
                if rxs != a0 {
                    asm.mov_rr(a0, rxs);
                }
                asm.call_sym("__mimoid_list_length");
                store_loc(asm, loc_of(*dst), RAX, slot_disp);
            }
            ("List.reverse", [xs]) => {
                let rxs = load_loc(asm, loc_of(*xs), a0, slot_disp);
                if rxs != a0 {
                    asm.mov_rr(a0, rxs);
                }
                asm.call_sym("__mimoid_list_reverse");
                emit_err_check(asm);
                store_loc(asm, loc_of(*dst), RAX, slot_disp);
            }
            ("List.range", [x0, x1]) => {
                let r0 = load_loc(asm, loc_of(*x0), a0, slot_disp);
                if r0 != a0 {
                    asm.mov_rr(a0, r0);
                }
                let r1 = load_loc(asm, loc_of(*x1), a1, slot_disp);
                if r1 != a1 {
                    asm.mov_rr(a1, r1);
                }
                asm.call_sym("__mimoid_list_range");
                emit_err_check(asm);
                store_loc(asm, loc_of(*dst), RAX, slot_disp);
            }
            ("List.isEmpty", [xs]) => {
                let rxs = load_loc(asm, loc_of(*xs), a0, slot_disp);
                if rxs != a0 {
                    asm.mov_rr(a0, rxs);
                }
                asm.call_sym("__mimoid_list_length");
                let dl = loc_of(*dst);
                let rd = dst_loc_reg(dl, RAX);
                asm.test_rr(RAX, RAX);
                asm.setcc_r(rd, Cc::E);
                store_loc(asm, dl, rd, slot_disp);
            }
            ("String.length", [s]) => {
                let rs = load_loc(asm, loc_of(*s), RCX, slot_disp);
                let dl = loc_of(*dst);
                let rd = dst_loc_reg(dl, RAX);
                asm.load_m32z_to_64(rd, rs, 8);
                store_loc(asm, dl, rd, slot_disp);
            }
            _ => {
                return Err(LowerError::new(format!(
                    "backend has no lowering for builtin '{name}' with {} argument(s)",
                    args.len()
                )));
            }
        },
        SsaInst::ExcThrow { val } => {
            let rv = load_loc(asm, loc_of(*val), RAX, slot_disp);
            asm.lea_rip(R8, RelocTarget::Data(0));
            asm.store_m64(R8, DATA_OFF_EXC_VAL as i32, rv);
            asm.mov_ri64(RCX, 1);
            asm.store_m64(R8, DATA_OFF_EXC_ACTIVE as i32, RCX);
        }
        SsaInst::ExcCheck { dst } => {
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            asm.lea_rip(R8, RelocTarget::Data(0));
            asm.load_m64(rd, R8, DATA_OFF_EXC_ACTIVE as i32);
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::ExcTake { dst } => {
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            asm.lea_rip(R8, RelocTarget::Data(0));
            asm.mov_ri64(RCX, 0);
            asm.store_m64(R8, DATA_OFF_EXC_ACTIVE as i32, RCX);
            asm.load_m64(rd, R8, DATA_OFF_EXC_VAL as i32);
            asm.store_m64(R8, DATA_OFF_EXC_VAL as i32, RCX);
            store_loc(asm, dl, rd, slot_disp);
        }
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
                asm.call_sym("__mimoid_enter_depth");
                if let Some(bail) = bail_label {
                    asm.test_rr(RAX, RAX);
                    asm.jcc_label(Cc::Ne, bail);
                }
            }
            match env.opts.host_dispatch {
                HostDispatchMode::DirectExtern => {
                    emit_call_args(asm, args, loc_of, slot_disp, tmp_disp, env.os);
                    let reg_limit = regs.len();
                    let stack_base = if env.os.is_windows() { 32 } else { 0 };
                    for (idx, vt) in arg_types.iter().enumerate() {
                        if *vt == ValType::HostOpaque {
                            if idx < reg_limit {
                                let r = regs[idx];
                                asm.load_m64(r, r, 16);
                            } else {
                                let disp = (stack_base + (idx - reg_limit) * 8) as i32;
                                asm.load_m64(RAX, RSP, disp);
                                asm.load_m64(RAX, RAX, 16);
                                asm.store_m64(RSP, disp, RAX);
                            }
                        }
                    }
                    asm.call_sym(&format!("__mimoid_host_{op}"));
                }
                HostDispatchMode::ContextTable => {
                    let host_disp = |idx: usize| -> i32 { tmp_disp(tmp_count - 1 - idx) };
                    let cost_idx = args.len();
                    let err_idx = args.len() + 1;
                    for (idx, a) in args.iter().enumerate() {
                        let ra = load_loc(asm, loc_of(*a), RAX, slot_disp);
                        if arg_types.get(idx).copied() == Some(ValType::HostOpaque) {
                            asm.load_m64(RCX, ra, 16);
                            asm.store_m64(RBP, host_disp(idx), RCX);
                        } else {
                            asm.store_m64(RBP, host_disp(idx), ra);
                        }
                    }
                    asm.mov_ri64(RAX, 0);
                    asm.store_m64(RBP, host_disp(cost_idx), RAX);
                    asm.store_m64(RBP, host_disp(err_idx), RAX);

                    let op_id = env
                        .host_indices
                        .get(&(eff.clone(), op.clone()))
                        .copied()
                        .unwrap_or(0);
                    asm.lea_rip(R10, RelocTarget::Data(0));
                    asm.load_m64(R11, R10, DATA_OFF_HOST_FN as i32);
                    let have_fn = asm.new_label();
                    asm.test_rr(R11, R11);
                    asm.jcc_label(Cc::Ne, have_fn);
                    asm.mov_ri64(RCX, NATIVE_ERR_HOST_EFFECT as i64);
                    asm.store_m64(R10, DATA_OFF_ERR as i32, RCX);
                    if let Some(bail) = bail_label {
                        asm.jmp_label(bail);
                    } else {
                        asm.ud2();
                    }
                    asm.bind(have_fn);
                    if env.os.is_windows() {
                        asm.load_m64(RCX, R10, DATA_OFF_HOST_CTX as i32);
                        asm.mov_ri64(RDX, op_id as i64);
                        if args.is_empty() {
                            asm.mov_ri64(R8, 0);
                        } else {
                            asm.lea_m64(R8, RBP, host_disp(0));
                        }
                        asm.mov_ri64(R9, args.len() as i64);
                        asm.lea_m64(RAX, RBP, host_disp(cost_idx));
                        asm.store_m64(RSP, 32, RAX);
                        asm.lea_m64(RAX, RBP, host_disp(err_idx));
                        asm.store_m64(RSP, 40, RAX);
                    } else {
                        asm.load_m64(RDI, R10, DATA_OFF_HOST_CTX as i32);
                        asm.mov_ri64(RSI, op_id as i64);
                        if args.is_empty() {
                            asm.mov_ri64(RDX, 0);
                        } else {
                            asm.lea_m64(RDX, RBP, host_disp(0));
                        }
                        asm.mov_ri64(RCX, args.len() as i64);
                        asm.lea_m64(R8, RBP, host_disp(cost_idx));
                        asm.lea_m64(R9, RBP, host_disp(err_idx));
                    }
                    asm.call_r(R11);

                    asm.store_m64(RBP, host_disp(0), RAX);
                    asm.load_m64(RCX, RBP, host_disp(err_idx));
                    let host_err_ok = asm.new_label();
                    asm.test_rr(RCX, RCX);
                    asm.jcc_label(Cc::E, host_err_ok);
                    asm.lea_rip(R8, RelocTarget::Data(0));
                    asm.mov_ri64(RCX, NATIVE_ERR_HOST_EFFECT as i64);
                    asm.store_m64(R8, DATA_OFF_ERR as i32, RCX);
                    if let Some(bail) = bail_label {
                        asm.jmp_label(bail);
                    } else {
                        asm.ud2();
                    }
                    asm.bind(host_err_ok);

                    if env.metering_active && *metered {
                        asm.load_m64(a0, RBP, host_disp(cost_idx));
                        asm.cmp_ri32(a0, 0);
                        let cost_nonneg = asm.new_label();
                        asm.jcc_label(Cc::Ge, cost_nonneg);
                        asm.lea_rip(R8, RelocTarget::Data(0));
                        asm.mov_ri64(RCX, NATIVE_ERR_HOST_EFFECT as i64);
                        asm.store_m64(R8, DATA_OFF_ERR as i32, RCX);
                        if let Some(bail) = bail_label {
                            asm.jmp_label(bail);
                        } else {
                            asm.ud2();
                        }
                        asm.bind(cost_nonneg);
                        asm.call_sym("__mimoid_consume_fuel");
                        if let Some(bail) = bail_label {
                            asm.test_rr(RAX, RAX);
                            asm.jcc_label(Cc::Ne, bail);
                        }
                    }
                    asm.load_m64(RAX, RBP, host_disp(0));
                }
            }
            if *ret_type == ValType::HostOpaque {
                asm.store_m64(RBP, tmp_disp(0), RAX);
                asm.mov_ri64(a0, 24);
                asm.call_sym("__mimoid_alloc");
                if let Some(bail) = bail_label {
                    asm.test_rr(RAX, RAX);
                    asm.jcc_label(Cc::E, bail);
                }
                asm.mov_ri64(RCX, 1);
                asm.store_m32(RAX, 0, RCX);
                asm.mov_ri64(RCX, i64::from(TAG_HOST_OPAQUE));
                asm.store_m32(RAX, 4, RCX);
                asm.mov_ri64(RCX, 0);
                asm.store_m32(RAX, 8, RCX);
                asm.store_m32(RAX, 12, RCX);
                asm.load_m64(RCX, RBP, tmp_disp(0));
                asm.store_m64(RAX, 16, RCX);
            }
            store_loc(asm, loc_of(*dst), RAX, slot_disp);
            if env.metering_active {
                asm.call_sym("__mimoid_leave_depth");
                emit_err_check(asm);
            }
        }
        SsaInst::Copy { dst, src } => {
            let dl = loc_of(*dst);
            let sl = loc_of(*src);
            if dl != sl {
                match (dl, sl) {
                    (RegLoc::Reg(rd), RegLoc::Stack(so)) => {
                        asm.load_m64(rd, RBP, slot_disp(so));
                    }
                    (RegLoc::Reg(rd), RegLoc::Reg(rs)) => asm.mov_rr(rd, rs),
                    (RegLoc::Stack(doff), _) => {
                        let rs = load_loc(asm, sl, RAX, slot_disp);
                        asm.store_m64(RBP, slot_disp(doff), rs);
                    }
                }
            }
        }
        SsaInst::ConstTaggedInt { dst, raw_bits } => {
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            asm.mov_ri64(rd, *raw_bits);
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::TagImm63 { dst, src } => {
            let rs = load_loc(asm, loc_of(*src), RAX, slot_disp);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            if rd != rs {
                asm.mov_rr(rd, rs);
            }
            asm.shl_ri(rd, 1);
            asm.mov_ri64(RCX, 1);
            asm.or_rr(rd, RCX);
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::UntagImm63 { dst, src } => {
            let rs = load_loc(asm, loc_of(*src), RAX, slot_disp);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            if rd != rs {
                asm.mov_rr(rd, rs);
            }
            asm.sar_ri(rd, 1);
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::BoxInt { dst, src } => {
            let rs = load_loc(asm, loc_of(*src), RAX, slot_disp);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            asm.mov_rr(RCX, rs);
            asm.shl_ri(RCX, 1);
            asm.mov_rr(RDX, RCX);
            asm.sar_ri(RDX, 1);
            asm.cmp_rr(RDX, rs);
            let slow = asm.new_label();
            let done = asm.new_label();
            asm.jcc_label(Cc::Ne, slow);
            asm.mov_ri64(RDX, 1);
            asm.or_rr(RCX, RDX);
            if rd != RCX {
                asm.mov_rr(rd, RCX);
            }
            asm.jmp_label(done);
            asm.bind(slow);
            asm.sub_ri32(RSP, 16);
            asm.store_m64(RSP, 0, rs);
            asm.mov_ri64(a0, 24);
            asm.call_sym("__mimoid_alloc");
            asm.load_m64(RCX, RSP, 0);
            asm.add_ri32(RSP, 16);
            if let Some(bail) = bail_label {
                asm.test_rr(RAX, RAX);
                asm.jcc_label(Cc::E, bail);
            }
            asm.mov_ri64(RDX, 1);
            asm.store_m32(RAX, 0, RDX);
            asm.mov_ri64(RDX, i64::from(TAG_BOXED_I64));
            asm.store_m32(RAX, 4, RDX);
            asm.mov_ri64(RDX, 1);
            asm.store_m32(RAX, 8, RDX);
            asm.mov_ri64(RDX, 0);
            asm.store_m32(RAX, 12, RDX);
            asm.store_m64(RAX, 16, RCX);
            if rd != RAX {
                asm.mov_rr(rd, RAX);
            }
            asm.bind(done);
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::BoxF64 { dst, src } => {
            let rs = load_loc(asm, loc_of(*src), RAX, slot_disp);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            asm.sub_ri32(RSP, 16);
            asm.store_m64(RSP, 0, rs);
            asm.mov_ri64(a0, 24);
            asm.call_sym("__mimoid_alloc");
            asm.load_m64(RCX, RSP, 0);
            asm.add_ri32(RSP, 16);
            if let Some(bail) = bail_label {
                asm.test_rr(RAX, RAX);
                asm.jcc_label(Cc::E, bail);
            }
            asm.mov_ri64(RDX, 1);
            asm.store_m32(RAX, 0, RDX);
            asm.mov_ri64(RDX, i64::from(TAG_BOXED_F64));
            asm.store_m32(RAX, 4, RDX);
            asm.mov_ri64(RDX, 1);
            asm.store_m32(RAX, 8, RDX);
            asm.mov_ri64(RDX, 0);
            asm.store_m32(RAX, 12, RDX);
            asm.store_m64(RAX, 16, RCX);
            if rd != RAX {
                asm.mov_rr(rd, RAX);
            }
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::UnboxInt { dst, src } => {
            let rs = load_loc(asm, loc_of(*src), RAX, slot_disp);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            asm.mov_ri64(RCX, 1);
            asm.and_rr(RCX, rs);
            let boxed = asm.new_label();
            let done = asm.new_label();
            asm.test_rr(RCX, RCX);
            asm.jcc_label(Cc::E, boxed);
            if rd != rs {
                asm.mov_rr(rd, rs);
            }
            asm.sar_ri(rd, 1);
            asm.jmp_label(done);
            asm.bind(boxed);
            let not_null = asm.new_label();
            asm.test_rr(rs, rs);
            asm.jcc_label(Cc::Ne, not_null);
            asm.mov_ri64(rd, 0);
            asm.jmp_label(done);
            asm.bind(not_null);
            asm.load_m64(rd, rs, 16);
            asm.bind(done);
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::UnboxF64 { dst, src } => {
            let rs = load_loc(asm, loc_of(*src), RAX, slot_disp);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            let not_null = asm.new_label();
            let done = asm.new_label();
            asm.test_rr(rs, rs);
            asm.jcc_label(Cc::Ne, not_null);
            asm.mov_ri64(rd, 0);
            asm.jmp_label(done);
            asm.bind(not_null);
            asm.load_m64(rd, rs, 16);
            asm.bind(done);
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::DecodeBits { dst, src } => {
            let rs = load_loc(asm, loc_of(*src), RAX, slot_disp);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            let check_ptr = asm.new_label();
            let keep_raw = asm.new_label();
            let unbox_val = asm.new_label();
            let done = asm.new_label();
            asm.mov_ri64(RCX, 1);
            asm.and_rr(RCX, rs);
            asm.test_rr(RCX, RCX);
            asm.jcc_label(Cc::E, check_ptr);
            if rd != rs {
                asm.mov_rr(rd, rs);
            }
            asm.sar_ri(rd, 1);
            asm.jmp_label(done);
            asm.bind(check_ptr);
            asm.cmp_ri32(rs, 0xFFF);
            asm.jcc_label(Cc::Le, keep_raw);
            asm.mov_ri64(RCX, 7);
            asm.and_rr(RCX, rs);
            asm.test_rr(RCX, RCX);
            asm.jcc_label(Cc::Ne, keep_raw);
            asm.load_m32z_to_64(RCX, rs, 4);
            asm.mov_ri64(RDX, i64::from(TAG_BOXED_I64));
            asm.cmp_rr(RCX, RDX);
            asm.jcc_label(Cc::E, unbox_val);
            asm.mov_ri64(RDX, i64::from(TAG_BOXED_F64));
            asm.cmp_rr(RCX, RDX);
            asm.jcc_label(Cc::Ne, keep_raw);
            asm.bind(unbox_val);
            asm.load_m64(rd, rs, 16);
            asm.jmp_label(done);
            asm.bind(keep_raw);
            if rd != rs {
                asm.mov_rr(rd, rs);
            }
            asm.bind(done);
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::SimdSplat {
            dst, elem, scalar, ..
        } => {
            let yd = simd_vreg_of(*dst);
            let rs = load_loc(asm, loc_of(*scalar), RAX, slot_disp);
            asm.movq_xmm_r(6, rs);
            match elem {
                SimdElem::I8 => asm.vpbroadcastb(yd, 6),
                SimdElem::I32 => asm.vpbroadcastd(yd, 6),
                SimdElem::I64 => asm.vpbroadcastq(yd, 6),
                SimdElem::F64 => asm.vbroadcastsd(yd, 6),
            }
        }
        SsaInst::SimdIota { dst, elem, .. } => {
            let yd = simd_vreg_of(*dst);
            match elem {
                SimdElem::I64 => {
                    for lane in 0..4i32 {
                        asm.mov_ri64(RAX, i64::from(lane));
                        asm.store_m64(RSP, -32 + lane * 8, RAX);
                    }
                    asm.vmovdqu_ymm_load(yd, RSP, -32);
                }
                _ => {
                    return Err(LowerError::new(format!(
                        "unsupported x86_64 SimdIota {elem:?}"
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
            let yd = simd_vreg_of(*dst);
            let rb = load_loc(asm, loc_of(*base_ptr), RAX, slot_disp);
            let ri = load_loc(asm, loc_of(*index), RCX, slot_disp);
            if ri != RCX {
                asm.mov_rr(RCX, ri);
            }
            match elem {
                SimdElem::I64 | SimdElem::F64 => asm.shl_ri(RCX, 3),
                SimdElem::I32 => asm.shl_ri(RCX, 2),
                SimdElem::I8 => {}
            }
            asm.add_rr(RCX, rb);
            asm.vmovdqu_ymm_load(yd, RCX, *header_bytes as i32);
            if *elem == SimdElem::I64 && *header_bytes == 16 {
                asm.vex2_256_66_0f(0xEF, 6, 6, 6);
                asm.vpcmpgtq_ymm(7, 6, yd);
                asm.vpsllq_ymm_imm(7, 7, 63);
                asm.vpsrlq_ymm_imm(yd, yd, 1);
                asm.vex2_256_66_0f(0xEB, yd, yd, 7);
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
            let ys = simd_vreg_of(*val);
            let rb = load_loc(asm, loc_of(*base_ptr), RAX, slot_disp);
            let ri = load_loc(asm, loc_of(*index), RCX, slot_disp);
            if ri != RCX {
                asm.mov_rr(RCX, ri);
            }
            match elem {
                SimdElem::I64 | SimdElem::F64 => asm.shl_ri(RCX, 3),
                SimdElem::I32 => asm.shl_ri(RCX, 2),
                SimdElem::I8 => {}
            }
            asm.add_rr(RCX, rb);
            if *elem == SimdElem::I64 && *header_bytes == 16 {
                asm.vpsllq_ymm_imm(6, ys, 1);
                asm.mov_ri64(RDX, 1);
                asm.movq_xmm_r(7, RDX);
                asm.vpbroadcastq(7, 7);
                asm.vex2_256_66_0f(0xEB, 6, 6, 7);
                asm.vmovdqu_ymm_store(RCX, *header_bytes as i32, 6);
            } else {
                asm.vmovdqu_ymm_store(RCX, *header_bytes as i32, ys);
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
            let yd = simd_vreg_of(*dst);
            let yn = simd_vreg_of(*lhs);
            let ym = simd_vreg_of(*rhs);
            match (elem, op) {
                (_, SimdBinOpKind::BitAnd) => asm.vex2_256_66_0f(0xDB, yd, yn, ym),
                (_, SimdBinOpKind::BitOr) => asm.vex2_256_66_0f(0xEB, yd, yn, ym),
                (_, SimdBinOpKind::BitXor) => asm.vex2_256_66_0f(0xEF, yd, yn, ym),
                (SimdElem::I8, SimdBinOpKind::Add) => asm.vex2_256_66_0f(0xFC, yd, yn, ym),
                (SimdElem::I8, SimdBinOpKind::Sub) => asm.vex2_256_66_0f(0xF8, yd, yn, ym),
                (SimdElem::I32, SimdBinOpKind::Add) => asm.vex2_256_66_0f(0xFE, yd, yn, ym),
                (SimdElem::I32, SimdBinOpKind::Sub) => asm.vex2_256_66_0f(0xFA, yd, yn, ym),
                (SimdElem::I32, SimdBinOpKind::Mul) => asm.vpmulld_ymm(yd, yn, ym),
                (SimdElem::I64, SimdBinOpKind::Add) => asm.vex2_256_66_0f(0xD4, yd, yn, ym),
                (SimdElem::I64, SimdBinOpKind::Sub) => asm.vex2_256_66_0f(0xFB, yd, yn, ym),
                (SimdElem::I64, SimdBinOpKind::Mul) => {
                    asm.vmovdqa_ymm(6, yn);
                    asm.vmovdqa_ymm(7, ym);
                    asm.movq_r_xmm(RAX, 6);
                    asm.movq_r_xmm(RCX, 7);
                    asm.imul_rr(RAX, RCX);
                    asm.store_m64(RSP, -32, RAX);
                    asm.vpsrldq_xmm(6, 6, 8);
                    asm.vpsrldq_xmm(7, 7, 8);
                    asm.movq_r_xmm(RAX, 6);
                    asm.movq_r_xmm(RCX, 7);
                    asm.imul_rr(RAX, RCX);
                    asm.store_m64(RSP, -24, RAX);
                    asm.vextracti128(6, yn, 1);
                    asm.vextracti128(7, ym, 1);
                    asm.movq_r_xmm(RAX, 6);
                    asm.movq_r_xmm(RCX, 7);
                    asm.imul_rr(RAX, RCX);
                    asm.store_m64(RSP, -16, RAX);
                    asm.vpsrldq_xmm(6, 6, 8);
                    asm.vpsrldq_xmm(7, 7, 8);
                    asm.movq_r_xmm(RAX, 6);
                    asm.movq_r_xmm(RCX, 7);
                    asm.imul_rr(RAX, RCX);
                    asm.store_m64(RSP, -8, RAX);
                    asm.vmovdqu_ymm_load(yd, RSP, -32);
                }
                (SimdElem::F64, SimdBinOpKind::FAdd) => asm.vex2_256_66_0f(0x58, yd, yn, ym),
                (SimdElem::F64, SimdBinOpKind::FSub) => asm.vex2_256_66_0f(0x5C, yd, yn, ym),
                (SimdElem::F64, SimdBinOpKind::FMul) => asm.vex2_256_66_0f(0x59, yd, yn, ym),
                _ => {
                    return Err(LowerError::new(format!(
                        "unsupported x86_64 SimdBinOp {elem:?} {op:?}"
                    )));
                }
            }
        }
        SsaInst::SimdReduce {
            dst, elem, op, vec, ..
        } => {
            let yn = simd_vreg_of(*vec);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            match elem {
                SimdElem::I64 => {
                    asm.vextracti128(6, yn, 1);
                    let vex_op = match op {
                        SimdReduceKind::Add => 0xD4,
                        SimdReduceKind::BitAnd => 0xDB,
                        SimdReduceKind::BitOr => 0xEB,
                        SimdReduceKind::BitXor => 0xEF,
                    };
                    asm.vex2_256_66_0f(vex_op, 6, yn, 6);
                    asm.movq_r_xmm(rd, 6);
                    asm.vpsrldq_xmm(7, 6, 8);
                    asm.movq_r_xmm(RCX, 7);
                    match op {
                        SimdReduceKind::Add => asm.add_rr(rd, RCX),
                        SimdReduceKind::BitAnd => asm.and_rr(rd, RCX),
                        SimdReduceKind::BitOr => asm.or_rr(rd, RCX),
                        SimdReduceKind::BitXor => asm.xor_rr(rd, RCX),
                    }
                }
                _ => {
                    asm.vmovdqu_ymm_store(RSP, -32, yn);
                    match elem {
                        SimdElem::I32 => {
                            asm.load_m32z_to_64(rd, RSP, -32);
                            for l in 1..8i32 {
                                asm.load_m32z_to_64(RCX, RSP, -32 + l * 4);
                                match op {
                                    SimdReduceKind::Add => asm.add_rr(rd, RCX),
                                    SimdReduceKind::BitAnd => asm.and_rr(rd, RCX),
                                    SimdReduceKind::BitOr => asm.or_rr(rd, RCX),
                                    SimdReduceKind::BitXor => asm.xor_rr(rd, RCX),
                                }
                            }
                        }
                        SimdElem::I8 => {
                            asm.mov_ri64(rd, 0);
                            asm.load_m8z_disp(rd, RSP, -32);
                            for l in 1..32i32 {
                                asm.load_m8z_disp(RCX, RSP, -32 + l);
                                match op {
                                    SimdReduceKind::Add => asm.add_rr(rd, RCX),
                                    SimdReduceKind::BitAnd => asm.and_rr(rd, RCX),
                                    SimdReduceKind::BitOr => asm.or_rr(rd, RCX),
                                    SimdReduceKind::BitXor => asm.xor_rr(rd, RCX),
                                }
                            }
                            if *op == SimdReduceKind::Add {
                                asm.mov_ri64(RCX, 0xFF);
                                asm.and_rr(rd, RCX);
                            }
                        }
                        SimdElem::I64 | SimdElem::F64 => {
                            return Err(LowerError::new("unsupported x86_64 SimdReduce"));
                        }
                    }
                }
            }
            asm.vzeroupper();
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::SimdExtractLane {
            dst,
            elem,
            vec,
            lane,
        } => {
            let yn = simd_vreg_of(*vec);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            asm.vmovdqu_ymm_store(RSP, -32, yn);
            match elem {
                SimdElem::I8 => asm.load_m8z_disp(rd, RSP, -32 + i32::from(*lane)),
                SimdElem::I32 => asm.load_m32z_to_64(rd, RSP, -32 + i32::from(*lane) * 4),
                SimdElem::I64 | SimdElem::F64 => asm.load_m64(rd, RSP, -32 + i32::from(*lane) * 8),
            }
            asm.vzeroupper();
            store_loc(asm, dl, rd, slot_disp);
        }
    }
    Ok(())
}

fn emit_init_con_fields<L: Fn(VReg) -> RegLoc>(
    asm: &mut X64Asm,
    func: &SsaFunc,
    tag: u32,
    fields: &[VReg],
    loc_of: &L,
    slot_disp: &impl Fn(usize) -> i32,
) {
    asm.mov_ri64(RCX, 1);
    asm.store_m32(RAX, 0, RCX);
    asm.mov_ri64(RCX, i64::from(tag));
    asm.store_m32(RAX, 4, RCX);
    asm.mov_ri64(RCX, fields.len() as i64);
    asm.store_m32(RAX, 8, RCX);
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
    asm.mov_ri64(RCX, i64::from(ptr_mask));
    asm.store_m32(RAX, 12, RCX);
    for (idx, f) in fields.iter().enumerate() {
        let rf = load_loc(asm, loc_of(*f), RCX, slot_disp);
        asm.store_m64(RAX, (16 + idx * 8) as i32, rf);
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_ssa_term<F, L>(
    asm: &mut X64Asm,
    func: &SsaFunc,
    bb_idx: usize,
    bb_insts_len: usize,
    term: &SsaTerm,
    block_labels: &[usize],
    loc_of: &L,
    slot_disp: &impl Fn(usize) -> i32,
    tmp_disp: &impl Fn(usize) -> i32,
    plan: &RegAllocPlan,
    save_base: usize,
    env: &X64EmitEnv<'_, F>,
    bail_label: Option<usize>,
) -> Result<(), LowerError>
where
    F: Fn(&str) -> String,
    L: Fn(VReg) -> RegLoc,
{
    let regs = arg_regs(env.os);
    let (a0, a1) = (regs[0], regs[1]);
    let emit_edge_fuel = |asm: &mut X64Asm, target: usize| {
        if env.metering_active
            && (target <= bb_idx || env.opts.limits.metering == MeteringMode::Exact)
        {
            let base_cost = if env.opts.limits.metering == MeteringMode::Exact {
                (bb_insts_len as i64).max(1)
            } else {
                1
            };
            let lane_mult = if target <= bb_idx {
                simd_block_lane_cost(&func.blocks[bb_idx])
            } else {
                1
            };
            let cost = base_cost * lane_mult;
            asm.mov_ri64(a0, cost);
            asm.call_sym("__mimoid_consume_fuel");
            if let Some(bail) = bail_label {
                asm.test_rr(RAX, RAX);
                asm.jcc_label(Cc::Ne, bail);
            }
        }
    };
    let user_sym = env.user_sym;
    match term {
        SsaTerm::Return { val } => {
            let rv = load_loc(asm, loc_of(*val), RAX, slot_disp);
            if rv != RAX {
                asm.mov_rr(RAX, rv);
            }
            emit_restore_callee(asm, plan, save_base);
            asm.epilogue();
            asm.ret();
        }
        SsaTerm::TailCall { func: callee, args } => {
            if !env.fn_lookup.contains(callee) {
                return Err(LowerError::new(format!("unknown function '{callee}'")));
            }
            emit_call_args(asm, args, loc_of, slot_disp, tmp_disp, env.os);
            if args.len() <= regs.len() {
                emit_restore_callee(asm, plan, save_base);
                asm.epilogue();
                asm.jmp_sym(&user_sym(callee));
            } else {
                asm.call_sym(&user_sym(callee));
                emit_restore_callee(asm, plan, save_base);
                asm.epilogue();
                asm.ret();
            }
        }
        SsaTerm::TailApplyClosure { closure, args } => {
            let rc = load_loc(asm, loc_of(*closure), RAX, slot_disp);
            if rc != RAX {
                asm.mov_rr(RAX, rc);
            }
            if let Some((&last_arg, prefix_args)) = args.split_last() {
                let stack_save = if env.os.is_windows() { 48 } else { 16 };
                let save_off = if env.os.is_windows() { 32 } else { 0 };
                for (idx, a) in prefix_args.iter().enumerate() {
                    if idx > 0 {
                        asm.sub_ri32(RSP, stack_save);
                        asm.store_m64(RSP, save_off, RAX);
                    }
                    asm.mov_rr(a0, RAX);
                    let ra = load_loc(asm, loc_of(*a), a1, slot_disp);
                    if ra != a1 {
                        asm.mov_rr(a1, ra);
                    }
                    asm.call_sym("__mimoid_apply1");
                    if idx > 0 {
                        asm.store_m64(RSP, save_off + 8, RAX);
                        asm.load_m64(a0, RSP, save_off);
                        asm.call_sym("__mimoid_drop");
                        asm.load_m64(RAX, RSP, save_off + 8);
                        asm.add_ri32(RSP, stack_save);
                    }
                }
                asm.mov_rr(a0, RAX);
                let ra_last = load_loc(asm, loc_of(last_arg), a1, slot_disp);
                if ra_last != a1 {
                    asm.mov_rr(a1, ra_last);
                }
                emit_restore_callee(asm, plan, save_base);
                asm.epilogue();
                asm.jmp_sym("__mimoid_apply1");
            } else {
                emit_restore_callee(asm, plan, save_base);
                asm.epilogue();
                asm.ret();
            }
        }
        SsaTerm::Br { target, args } => {
            emit_edge_fuel(asm, *target);
            emit_branch_assign(asm, func, *target, args, loc_of, slot_disp, tmp_disp);
            asm.jmp_label(block_labels[*target]);
        }
        SsaTerm::CondBr {
            cond,
            then_target,
            then_args,
            else_target,
            else_args,
        } => {
            let rc = load_loc(asm, loc_of(*cond), RAX, slot_disp);
            asm.test_rr(rc, rc);
            let else_lbl = asm.new_label();
            asm.jcc_label(Cc::E, else_lbl);
            if func.blocks[*then_target]
                .insts
                .iter()
                .any(|inst| matches!(inst, SsaInst::SimdSplat { .. }))
            {
                // Runtime CPUID AVX2 check (EAX=7, ECX=0 -> EBX bit 5).
                asm.push_r(RBX);
                asm.mov_ri64(RAX, 7);
                asm.xor_rr(RCX, RCX);
                asm.cpuid();
                asm.test_ri32(RBX, 1 << 5);
                asm.pop_r(RBX);
                asm.jcc_label(Cc::E, else_lbl);
            }
            emit_edge_fuel(asm, *then_target);
            emit_branch_assign(
                asm,
                func,
                *then_target,
                then_args,
                loc_of,
                slot_disp,
                tmp_disp,
            );
            asm.jmp_label(block_labels[*then_target]);
            asm.bind(else_lbl);
            emit_edge_fuel(asm, *else_target);
            emit_branch_assign(
                asm,
                func,
                *else_target,
                else_args,
                loc_of,
                slot_disp,
                tmp_disp,
            );
            asm.jmp_label(block_labels[*else_target]);
        }
        SsaTerm::Trap => {
            if let Some(bail) = bail_label {
                asm.jmp_label(bail);
            } else {
                asm.ud2();
            }
        }
        SsaTerm::RuntimeFail { code } => {
            let err = native_runtime_fail_code(*code) as i64;
            if env.report_failures {
                asm.mov_ri64(RDI, err);
                asm.rt_call_sym("__mimoid_runtime_fail", env.os.is_windows());
                asm.ud2();
            } else {
                asm.lea_rip(R8, RelocTarget::Data(0));
                asm.mov_ri64(R9, err);
                asm.store_m64(R8, DATA_OFF_ERR as i32, R9);
                if let Some(bail) = bail_label {
                    asm.jmp_label(bail);
                } else {
                    asm.ud2();
                }
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_apply_closure_seq<L: Fn(VReg) -> RegLoc>(
    asm: &mut X64Asm,
    dst: VReg,
    closure: VReg,
    args: &[VReg],
    loc_of: &L,
    slot_disp: &impl Fn(usize) -> i32,
    last_is_step: bool,
    os: NativeOsKind,
) {
    let regs = arg_regs(os);
    let (a0, a1) = (regs[0], regs[1]);
    let rc = load_loc(asm, loc_of(closure), RAX, slot_disp);
    if rc != RAX {
        asm.mov_rr(RAX, rc);
    }
    let last = args.len().saturating_sub(1);
    let stack_save = if os.is_windows() { 48 } else { 16 };
    let save_off = if os.is_windows() { 32 } else { 0 };
    for (idx, a) in args.iter().enumerate() {
        if idx > 0 {
            asm.sub_ri32(RSP, stack_save);
            asm.store_m64(RSP, save_off, RAX);
        }
        asm.mov_rr(a0, RAX);
        let ra = load_loc(asm, loc_of(*a), a1, slot_disp);
        if ra != a1 {
            asm.mov_rr(a1, ra);
        }
        let helper = if last_is_step && idx == last {
            "__mimoid_apply1_step"
        } else {
            "__mimoid_apply1"
        };
        asm.call_sym(helper);
        if idx > 0 {
            asm.store_m64(RSP, save_off + 8, RAX);
            asm.load_m64(a0, RSP, save_off);
            asm.call_sym("__mimoid_drop");
            asm.load_m64(RAX, RSP, save_off + 8);
            asm.add_ri32(RSP, stack_save);
        }
    }
    store_loc(asm, loc_of(dst), RAX, slot_disp);
}

fn simd_vreg_of(v: VReg) -> u8 {
    // Map SIMD virtual registers into AVX2 scratch bank ymm0..ymm5 (ymm6, ymm7 reserved).
    (v % 6) as u8
}

#[inline]
fn simd_block_lane_cost(bb: &SsaBlock) -> i64 {
    mimoid_ir::mssa::simd_block_lane_cost(bb) as i64
}

fn emit_branch_assign<L: Fn(VReg) -> RegLoc>(
    asm: &mut X64Asm,
    func: &SsaFunc,
    target: BlockId,
    args: &[VReg],
    loc_of: &L,
    slot_disp: &impl Fn(usize) -> i32,
    tmp_disp: &impl Fn(usize) -> i32,
) {
    let params = &func.blocks[target].params;
    let mut pairs: Vec<(RegLoc, RegLoc)> = Vec::new();
    for (i, a) in args.iter().enumerate() {
        if matches!(
            func.vreg_types.get(params[i]),
            Some(ValType::Simd128 | ValType::Simd256)
        ) {
            let yd = simd_vreg_of(params[i]);
            let ys = simd_vreg_of(*a);
            if yd != ys {
                asm.vmovdqa_ymm(yd, ys);
            }
        } else {
            pairs.push((loc_of(params[i]), loc_of(*a)));
        }
    }
    emit_parallel_copies(asm, &pairs, slot_disp, tmp_disp);
}

use mimoid_ir::mssa::max_block_arg_count;

fn max_call_stack_slots(
    func: &SsaFunc,
    os: NativeOsKind,
    host_dispatch: HostDispatchMode,
) -> usize {
    if !os.is_windows() {
        let mut best = 0usize;
        for bb in &func.blocks {
            for inst in &bb.insts {
                if let SsaInst::Call { args, .. } | SsaInst::HostCall { args, .. } = inst {
                    best = best.max(args.len().saturating_sub(6));
                }
            }
            if let SsaTerm::TailCall { args, .. } = &bb.term {
                best = best.max(args.len().saturating_sub(6));
            }
        }
        return best;
    }
    let mut extra = 0usize;
    for bb in &func.blocks {
        for inst in &bb.insts {
            match inst {
                SsaInst::Call { args, .. } => {
                    extra = extra.max(args.len().saturating_sub(4));
                }
                SsaInst::HostCall { args, .. } => {
                    let call_args = if host_dispatch == HostDispatchMode::ContextTable {
                        6
                    } else {
                        args.len()
                    };
                    extra = extra.max(call_args.saturating_sub(4));
                }
                _ => {}
            }
        }
        if let SsaTerm::TailCall { args, .. } = &bb.term {
            extra = extra.max(args.len().saturating_sub(4));
        }
    }
    4 + extra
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

/// Emits the run stack runtime of the Linux targets: reservation, per-thread state, enter and
/// leave, and, in libraries, `__mimoid_release_run_stack` (ADR 0182).
fn emit_run_stack_runtime(asm: &mut X64Asm, symbols: &mut Vec<NativeSymbol>, plan: &RunStackPlan) {
    let bytes = plan.bytes as i64;
    if plan.bytes == 0 {
        // Nothing is reserved; the release function stays for hosts that call it.
        symbols.push(NativeSymbol {
            name: "__mimoid_release_run_stack".to_owned(),
            offset: asm.pos(),
            is_global: true,
        });
        asm.mov_ri64(RAX, 0);
        asm.ret();
        return;
    }
    let munmap = |asm: &mut X64Asm| {
        asm.mov_ri64(RAX, 11); // __NR_munmap
        asm.syscall();
    };

    // __mimoid_rs_reserve() -> rax = base, or 0 when either mapping fails.
    symbols.push(NativeSymbol {
        name: "__mimoid_rs_reserve".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    {
        let fail = asm.new_label();
        let guard_fail = asm.new_label();
        asm.prologue(16);
        asm.mov_ri64(RAX, 9); // __NR_mmap
        asm.mov_ri64(RDI, 0);
        asm.mov_ri64(RSI, bytes);
        asm.mov_ri64(RDX, 3); // PROT_READ | PROT_WRITE
        asm.mov_ri64(R10, 0x4022); // MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE
        asm.mov_ri64(R8, -1);
        asm.mov_ri64(R9, 0);
        asm.syscall();
        asm.mov_ri64(RCX, -4095);
        asm.cmp_rr(RAX, RCX);
        asm.jcc_label(Cc::Ae, fail);
        asm.store_m64(RBP, -8, RAX);
        asm.mov_rr(RDI, RAX);
        asm.mov_ri64(RAX, 9);
        asm.mov_ri64(RSI, RUN_STACK_GUARD_BYTES as i64);
        asm.mov_ri64(RDX, 0); // PROT_NONE
        asm.mov_ri64(R10, 0x32); // MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED
        asm.mov_ri64(R8, -1);
        asm.mov_ri64(R9, 0);
        asm.syscall();
        asm.mov_ri64(RCX, -4095);
        asm.cmp_rr(RAX, RCX);
        asm.jcc_label(Cc::Ae, guard_fail);
        asm.load_m64(RAX, RBP, -8);
        asm.epilogue();
        asm.ret();
        asm.bind(guard_fail);
        asm.load_m64(RDI, RBP, -8);
        asm.mov_ri64(RSI, bytes);
        munmap(asm);
        asm.bind(fail);
        asm.mov_ri64(RAX, 0);
        asm.epilogue();
        asm.ret();
    }

    // __mimoid_rs_state() -> rax = &{base, nest} of this thread, or 0.
    symbols.push(NativeSymbol {
        name: "__mimoid_rs_state".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    if !plan.mt {
        asm.lea_rip(RAX, RelocTarget::Data(0));
        asm.add_ri32(RAX, DATA_OFF_RUN_STACK_BASE as i32);
        asm.ret();
    } else {
        let ready = asm.new_label();
        let wait = asm.new_label();
        let created = asm.new_label();
        let done = asm.new_label();
        let fail = asm.new_label();
        let free_fail = asm.new_label();
        let state = DATA_OFF_RUN_STACK_KEY_STATE as i32;
        asm.prologue(16);
        asm.lea_rip(R8, RelocTarget::Data(0));
        asm.load_m32z_to_64(RAX, R8, state);
        asm.cmp_ri32(RAX, 2);
        asm.jcc_label(Cc::E, ready);
        // One thread moves the state from 0 to 1 and creates the key; the others wait.
        asm.mov_ri64(RAX, 0);
        asm.mov_ri64(RCX, 1);
        asm.lock_cmpxchg_m32(R8, state, RCX);
        asm.jcc_label(Cc::Ne, wait);
        asm.lea_m64(RDI, R8, DATA_OFF_RUN_STACK_KEY as i32);
        asm.lea_rip(RSI, RelocTarget::Func("__mimoid_rs_dtor".to_owned()));
        asm.call_sym("pthread_key_create");
        asm.lea_rip(R8, RelocTarget::Data(0));
        asm.mov_ri64(RCX, 2);
        asm.shl_ri(RAX, 32); // the result is an `int`
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, created);
        asm.mov_ri64(RCX, 3);
        asm.bind(created);
        asm.store_m32(R8, state, RCX);
        asm.jmp_label(ready);
        asm.bind(wait);
        asm.pause();
        asm.load_m32z_to_64(RAX, R8, state);
        asm.cmp_ri32(RAX, 1);
        asm.jcc_label(Cc::E, wait);
        asm.bind(ready);
        asm.lea_rip(R8, RelocTarget::Data(0));
        asm.load_m32z_to_64(RAX, R8, state);
        asm.cmp_ri32(RAX, 2);
        asm.jcc_label(Cc::Ne, fail);
        asm.load_m32z_to_64(RDI, R8, DATA_OFF_RUN_STACK_KEY as i32);
        asm.store_m64(RBP, -8, RDI);
        asm.call_sym("pthread_getspecific");
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::Ne, done);
        asm.mov_ri64(RDI, 1);
        asm.mov_ri64(RSI, 16);
        asm.call_sym("calloc");
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, fail);
        asm.store_m64(RBP, -16, RAX);
        asm.mov_rr(RSI, RAX);
        asm.load_m64(RDI, RBP, -8);
        asm.call_sym("pthread_setspecific");
        asm.shl_ri(RAX, 32);
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::Ne, free_fail);
        asm.load_m64(RAX, RBP, -16);
        asm.bind(done);
        asm.epilogue();
        asm.ret();
        asm.bind(free_fail);
        asm.load_m64(RDI, RBP, -16);
        asm.call_sym("free");
        asm.bind(fail);
        asm.mov_ri64(RAX, 0);
        asm.epilogue();
        asm.ret();

        // __mimoid_rs_dtor(state): the key destructor returns the thread's reservation.
        symbols.push(NativeSymbol {
            name: "__mimoid_rs_dtor".to_owned(),
            offset: asm.pos(),
            is_global: false,
        });
        let skip = asm.new_label();
        asm.prologue(16);
        asm.store_m64(RBP, -8, RDI);
        asm.load_m64(RAX, RDI, 0);
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, skip);
        asm.mov_rr(RDI, RAX);
        asm.mov_ri64(RSI, bytes);
        munmap(asm);
        asm.bind(skip);
        asm.load_m64(RDI, RBP, -8);
        asm.call_sym("free");
        asm.epilogue();
        asm.ret();
    }

    // __mimoid_rs_enter() -> rax = top of the reserved stack to switch to (0: stay), rdx = state.
    symbols.push(NativeSymbol {
        name: "__mimoid_rs_enter".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    {
        let none = asm.new_label();
        let stay = asm.new_label();
        let have = asm.new_label();
        asm.prologue(16);
        asm.call_sym("__mimoid_rs_state");
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, none);
        asm.store_m64(RBP, -8, RAX);
        asm.load_m64(RCX, RAX, 8);
        asm.mov_rr(RDX, RCX);
        asm.add_ri32(RDX, 1);
        asm.store_m64(RAX, 8, RDX); // nest += 1
        asm.test_rr(RCX, RCX);
        asm.jcc_label(Cc::Ne, stay); // already on the reserved stack
        asm.load_m64(RCX, RAX, 0);
        asm.test_rr(RCX, RCX);
        asm.jcc_label(Cc::Ne, have);
        asm.call_sym("__mimoid_rs_reserve");
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, stay);
        asm.load_m64(RDX, RBP, -8);
        asm.store_m64(RDX, 0, RAX);
        asm.mov_rr(RCX, RAX);
        asm.bind(have);
        asm.mov_ri64(RAX, bytes);
        asm.add_rr(RAX, RCX);
        asm.load_m64(RDX, RBP, -8);
        asm.epilogue();
        asm.ret();
        asm.bind(stay);
        asm.mov_ri64(RAX, 0);
        asm.load_m64(RDX, RBP, -8);
        asm.epilogue();
        asm.ret();
        asm.bind(none);
        asm.mov_ri64(RDX, 0);
        asm.epilogue();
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
        asm.test_rr(RDI, RDI);
        asm.jcc_label(Cc::E, out);
        asm.load_m64(RAX, RDI, 8);
        asm.sub_ri32(RAX, 1);
        asm.store_m64(RDI, 8, RAX);
        asm.bind(out);
        asm.ret();
    }

    if plan.lib {
        // __mimoid_release_run_stack(): unmaps the reservation when called off it.
        symbols.push(NativeSymbol {
            name: "__mimoid_release_run_stack".to_owned(),
            offset: asm.pos(),
            is_global: true,
        });
        let out = asm.new_label();
        asm.prologue(16);
        asm.call_sym("__mimoid_rs_state");
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, out);
        asm.load_m64(RCX, RAX, 8);
        asm.test_rr(RCX, RCX);
        asm.jcc_label(Cc::Ne, out);
        asm.load_m64(RDI, RAX, 0);
        asm.test_rr(RDI, RDI);
        asm.jcc_label(Cc::E, out);
        asm.store_m64(RBP, -8, RAX);
        asm.mov_ri64(RSI, bytes);
        munmap(asm);
        asm.load_m64(RAX, RBP, -8);
        asm.mov_ri64(RCX, 0);
        asm.store_m64(RAX, 0, RCX);
        asm.bind(out);
        asm.mov_ri64(RAX, 0);
        asm.epilogue();
        asm.ret();
    }
}

/// Emits a switching function that runs `body` on the reserved stack (ADR 0182). It keeps
/// the six System V argument registers, copies the arguments past the sixth to the new stack,
/// and returns `rax`. With `exit` (`Some(atomic)`), it also counts the library call depth and,
/// back on the original stack, reports an exception that leaves the outermost call
/// (ADR 0193). With `guard`, it records the calling thread before anything else and stops a
/// concurrent call (ADR 0194).
fn emit_run_stack_switch(
    asm: &mut X64Asm,
    nparams: usize,
    body: &str,
    exit: Option<bool>,
    guard: bool,
) {
    let regs = &ARG_REGS_SYSV;
    let stack_args = nparams.saturating_sub(regs.len());
    let stack_arg_bytes = ((stack_args * 8 + 15) & !15) as i32;
    // Slots: the argument registers at -8..-48, the state from `__mimoid_rs_enter` at -56,
    // the result at -64, and the owner flag of ADR 0194 at -72.
    let frame: u32 = if guard { 80 } else { 64 };
    let switch = asm.new_label();
    asm.prologue(frame);
    for (i, &r) in regs.iter().enumerate() {
        asm.store_m64(RBP, -8 * (i as i32 + 1), r);
    }
    if guard {
        asm.call_sym(CALL_OWNER_ENTER_SYM);
        asm.store_m64(RBP, -72, RAX);
    }
    if let Some(atomic) = exit {
        emit_lib_depth_add(asm, atomic, true);
    }
    asm.call_sym("__mimoid_rs_enter");
    asm.store_m64(RBP, -56, RDX);
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::Ne, switch);
    // No switch: stay on this stack, 16-byte aligned for the call.
    asm.mov_rr(RAX, RSP);
    asm.mov_ri64(RCX, -16);
    asm.and_rr(RAX, RCX);
    asm.bind(switch);
    if stack_arg_bytes != 0 {
        asm.sub_ri32(RAX, stack_arg_bytes);
    }
    for i in 0..stack_args {
        asm.load_m64(R10, RBP, 16 + 8 * i as i32);
        asm.store_m64(RAX, 8 * i as i32, R10);
    }
    asm.mov_rr(RSP, RAX);
    for (i, &r) in regs.iter().enumerate() {
        asm.load_m64(r, RBP, -8 * (i as i32 + 1));
    }
    asm.call_sym(body);
    asm.lea_m64(RSP, RBP, -(frame as i32));
    asm.store_m64(RBP, -64, RAX);
    asm.load_m64(RDI, RBP, -56);
    asm.call_sym("__mimoid_rs_leave");
    asm.load_m64(RAX, RBP, -64);
    if let Some(atomic) = exit {
        emit_lib_exit_check(asm, atomic);
    }
    if guard {
        emit_call_owner_leave(asm, -72);
    }
    asm.epilogue();
    asm.ret();
}

/// Local helper that clears an exception left by the outermost library call and records
/// `9 = UncaughtException` unless an earlier error is kept (ADR 0193).
const LIB_EXC_EXIT_SYM: &str = "__mimoid_lib_exc_exit";

/// Adds one to (`inc`) or subtracts one from the library call depth; the new depth is left
/// in `r10`. Touches only `r10` and `r11`, which no argument or result uses (ADR 0193).
fn emit_lib_depth_add(asm: &mut X64Asm, atomic: bool, inc: bool) {
    let delta = if inc { 1 } else { -1 };
    asm.lea_rip(R11, RelocTarget::Data(0));
    if atomic {
        asm.mov_ri64(R10, i64::from(delta));
        asm.lock_xadd_m64(R11, DATA_OFF_LIB_CALL_DEPTH as i32, R10);
        asm.add_ri32(R10, delta);
    } else {
        asm.load_m64(R10, R11, DATA_OFF_LIB_CALL_DEPTH as i32);
        asm.add_ri32(R10, delta);
        asm.store_m64(R11, DATA_OFF_LIB_CALL_DEPTH as i32, R10);
    }
}

/// Leaves the library call: subtracts one from the depth and, at the outermost call with the
/// exception flag set, clears it and returns `0` in `rax`. Otherwise `rax` is kept
/// (ADR 0193). Needs `rsp` 16-byte aligned.
fn emit_lib_exit_check(asm: &mut X64Asm, atomic: bool) {
    let done = asm.new_label();
    emit_lib_depth_add(asm, atomic, false);
    asm.test_rr(R10, R10);
    asm.jcc_label(Cc::Ne, done);
    asm.load_m64(R10, R11, DATA_OFF_EXC_ACTIVE as i32);
    asm.test_rr(R10, R10);
    asm.jcc_label(Cc::E, done);
    asm.call_sym(LIB_EXC_EXIT_SYM);
    asm.mov_ri64(RAX, 0);
    asm.bind(done);
}

/// Emits [`LIB_EXC_EXIT_SYM`]: drops the exception value, clears the flag, and writes
/// `9` to the error word when it is `0` (ADR 0193).
fn emit_lib_exc_exit(asm: &mut X64Asm, is_win: bool) {
    let keep = asm.new_label();
    asm.rt_enter(is_win);
    asm.rt_prologue(16, is_win);
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.load_m64(RDI, R8, DATA_OFF_EXC_VAL as i32);
    asm.mov_ri64(RCX, 0);
    asm.store_m64(R8, DATA_OFF_EXC_VAL as i32, RCX);
    asm.rt_call_sym("__mimoid_drop", is_win);
    asm.lea_rip(R8, RelocTarget::Data(0));
    asm.mov_ri64(RCX, 0);
    asm.store_m64(R8, DATA_OFF_EXC_ACTIVE as i32, RCX);
    asm.load_m64(RCX, R8, DATA_OFF_ERR as i32);
    asm.test_rr(RCX, RCX);
    asm.jcc_label(Cc::Ne, keep);
    asm.mov_ri64(RCX, NATIVE_ERR_UNCAUGHT_EXCEPTION as i64);
    asm.store_m64(R8, DATA_OFF_ERR as i32, RCX);
    asm.bind(keep);
    asm.epilogue();
    asm.rt_ret(is_win);
}

/// Emits the wrapper of an exported function that does not switch stacks (Windows, and
/// `run_stack_bytes == 0`). With `exit` (`Some(atomic)`), it counts the library call depth
/// around `body` and reports an exception that leaves the outermost call (ADR 0193). With
/// `guard`, it records the calling thread before anything else and stops a concurrent call
/// (ADR 0194). It keeps the argument registers of the target's convention and copies the
/// stack arguments.
fn emit_lib_exit_wrapper(
    asm: &mut X64Asm,
    os: NativeOsKind,
    nparams: usize,
    body: &str,
    exit: Option<bool>,
    guard: bool,
) {
    let win = os.is_windows();
    let regs = arg_regs(os);
    let incoming_base: i32 = if win { 48 } else { 16 };
    let shadow: i32 = if win { 32 } else { 0 };
    let stack_args = nparams.saturating_sub(regs.len());
    // The owner flag of ADR 0194 sits at `rbp - 8`, above the outgoing arguments.
    let guard_bytes = if guard { 16 } else { 0 };
    let frame = (((shadow as usize + stack_args * 8 + 15) & !15) + guard_bytes) as u32;
    asm.prologue(frame);
    if guard {
        asm.call_sym(CALL_OWNER_ENTER_SYM);
        asm.store_m64(RBP, -8, RAX);
    }
    if let Some(atomic) = exit {
        emit_lib_depth_add(asm, atomic, true);
    }
    for i in 0..stack_args {
        asm.load_m64(R10, RBP, incoming_base + 8 * i as i32);
        asm.store_m64(RSP, shadow + 8 * i as i32, R10);
    }
    asm.call_sym(body);
    if let Some(atomic) = exit {
        emit_lib_exit_check(asm, atomic);
    }
    if guard {
        emit_call_owner_leave(asm, -8);
    }
    asm.epilogue();
    asm.ret();
}

/// Local helper that records the calling thread in [`DATA_OFF_CALL_OWNER`] (ADR 0194).
const CALL_OWNER_ENTER_SYM: &str = "__mimoid_call_owner_enter";

/// Emits [`CALL_OWNER_ENTER_SYM`]. It keeps the argument registers of both conventions
/// (`rdi`, `rsi`, `rdx`, `rcx`, `r8`, `r9`) and returns in `rax` `1` when it moved the owner
/// word from `0` to this thread (the outermost call) and `0` when the word already held this
/// thread (a nested call). When the word holds another thread, it writes `msg` to fd 2 (none
/// on Windows) without touching the data section and calls `abort` (ADR 0194). The caller
/// keeps `rsp` 16-byte aligned.
fn emit_call_owner_enter(asm: &mut X64Asm, os: NativeOsKind, msg: Option<(usize, usize)>) {
    const SAVED: [u8; 6] = [RDI, RSI, RDX, RCX, R8, R9];
    let win = os.is_windows();
    let outer = asm.new_label();
    let done = asm.new_label();
    let concurrent = asm.new_label();
    // Six saved registers at -8..-48, and the shadow space of Windows below them.
    asm.prologue(if win { 80 } else { 48 });
    for (i, &r) in SAVED.iter().enumerate() {
        asm.store_m64(RBP, -8 * (i as i32 + 1), r);
    }
    asm.call_sym(if win {
        "GetCurrentThreadId"
    } else {
        "pthread_self"
    });
    asm.mov_rr(R10, RAX);
    asm.lea_rip(R11, RelocTarget::Data(0));
    asm.mov_ri64(RAX, 0);
    asm.lock_cmpxchg_m64(R11, DATA_OFF_CALL_OWNER as i32, R10);
    asm.jcc_label(Cc::E, outer);
    asm.cmp_rr(RAX, R10);
    asm.jcc_label(Cc::Ne, concurrent);
    asm.mov_ri64(RAX, 0);
    asm.jmp_label(done);
    asm.bind(outer);
    asm.mov_ri64(RAX, 1);
    asm.bind(done);
    for (i, &r) in SAVED.iter().enumerate() {
        asm.load_m64(r, RBP, -8 * (i as i32 + 1));
    }
    asm.epilogue();
    asm.ret();
    asm.bind(concurrent);
    if let Some((off, len)) = msg {
        asm.mov_ri64(RDI, 2);
        asm.lea_rip(RSI, RelocTarget::Rodata(off));
        asm.mov_ri64(RDX, len as i64);
        asm.mov_ri64(RAX, 1); // __NR_write
        asm.syscall();
    }
    asm.call_sym("abort");
    asm.ud2();
}

/// Clears the owner word when the flag at `rbp + flag_disp` marks the outermost call. Keeps
/// `rax`; touches only `r10` and `r11`. An x86 store has release semantics (ADR 0194).
fn emit_call_owner_leave(asm: &mut X64Asm, flag_disp: i32) {
    let nested = asm.new_label();
    asm.load_m64(R10, RBP, flag_disp);
    asm.test_rr(R10, R10);
    asm.jcc_label(Cc::E, nested);
    asm.lea_rip(R11, RelocTarget::Data(0));
    asm.mov_ri64(R10, 0);
    asm.store_m64(R11, DATA_OFF_CALL_OWNER as i32, R10);
    asm.bind(nested);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0163_i2_backend_default_arm_errors() {
        let p = SsaProgram {
            closure_cycles: Default::default(),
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
                blocks: vec![mimoid_ir::mssa::SsaBlock {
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
        for os in [NativeOsKind::LinuxGnu, NativeOsKind::WindowsGnu] {
            let err = emit_x86_64_program(&p, os, true).expect_err("unknown builtin must fail");
            assert!(
                err.message
                    .contains("backend has no lowering for builtin 'nope' with 0 argument(s)"),
                "{err:?}"
            );
        }
    }

    #[test]
    fn rex_and_sib_encoding_for_r12_to_r15() {
        let mut a = X64Asm::default();
        a.mov_rr(R12, R13);
        a.add_rr(R14, R15);
        a.imul_rr(R12, R15);
        a.cmp_rr(R13, R14);
        a.cmovne_rr(R15, R12);
        a.load_m64(R13, R12, 16);
        a.store_m64(R12, -8, R14);
        a.load_m32s_to_64(R15, R12, 4);
        a.load_m32z_to_64(R12, R13, 8);
        a.store_m32(R12, 0, R15);

        assert_eq!(
            a.code,
            vec![
                // mov r12, r13: REX.WRB=0x4D, 89, C0|(5<<3)|4=EC
                0x4D, 0x89, 0xEC, // add r14, r15: REX.WRB=0x4D, 01, C0|(7<<3)|6=FE
                0x4D, 0x01, 0xFE, // imul r12, r15: REX.WRB=0x4D, 0F AF, C0|(4<<3)|7=E7
                0x4D, 0x0F, 0xAF, 0xE7, // cmp r13, r14: REX.WRB=0x4D, 39, C0|(6<<3)|5=F5
                0x4D, 0x39, 0xF5, // cmovne r15, r12: REX.WRB=0x4D, 0F 45, C0|(7<<3)|4=FC
                0x4D, 0x0F, 0x45, 0xFC,
                // mov r13, [r12 + 16]: REX.WRB=0x4D, 8B, ModRM=0xAC, SIB=0x24, disp32=16
                0x4D, 0x8B, 0xAC, 0x24, 16, 0, 0, 0,
                // mov [r12 - 8], r14: REX.WRB=0x4D, 89, ModRM=0xB4, SIB=0x24, disp32=-8
                0x4D, 0x89, 0xB4, 0x24, 0xF8, 0xFF, 0xFF, 0xFF,
                // movsxd r15, [r12 + 4]: REX.WRB=0x4D, 63, ModRM=0xBC, SIB=0x24, disp32=4
                0x4D, 0x63, 0xBC, 0x24, 4, 0, 0, 0,
                // mov r12d, [r13 + 8]: REX.RB=0x45, 8B, ModRM=0xA5, disp32=8
                0x45, 0x8B, 0xA5, 8, 0, 0, 0,
                // mov [r12 + 0], r15d: REX.RB=0x45, 89, ModRM=0xBC, SIB=0x24, disp32=0
                0x45, 0x89, 0xBC, 0x24, 0, 0, 0, 0,
            ]
        );
    }
}
