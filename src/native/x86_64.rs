use super::{
    CopyOp, NativeObject, NativeOsKind, NativeReloc, NativeSymbol, RegAllocConfig, RegAllocPlan,
    RegLoc, RelocKind, RelocTarget, RodataPool, TAG_CLOSURE, TAG_STRING, allocate_linear_scan,
    plan_parallel_copies,
};
use crate::builtins::ValType;
use crate::mcore::{LowerError, PrimOp};
use crate::mssa::{
    BlockId, SsaFunc, SsaInst, SsaProgram, SsaTerm, TAG_TRAMP_DONE, TAG_TRAMP_MORE, TAG_TRAMP_PACK,
    VReg,
};
use std::collections::BTreeMap;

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

const ARG_REGS: [u8; 6] = [RDI, RSI, RDX, RCX, R8, R9];

#[derive(Debug, Clone, Copy)]
enum Cc {
    E = 0x04,
    Ne = 0x05,
    B = 0x02,
    A = 0x07,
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

    fn neg_r(&mut self, dst: u8) {
        self.rex_w(0, dst);
        self.code.push(0xF7);
        self.code.push(0xD8 | (dst & 7));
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
}

pub fn emit_x86_64_program(
    program: &SsaProgram,
    _os: NativeOsKind,
    as_exe: bool,
) -> Result<NativeObject, LowerError> {
    let rodata = RodataPool::collect(program);
    let mut asm = X64Asm::default();
    let mut symbols = Vec::new();

    let mut fn_arities: BTreeMap<String, usize> = BTreeMap::new();
    let mut adapter_indices: BTreeMap<String, usize> = BTreeMap::new();
    let mut adapter_funcs: Vec<&SsaFunc> = Vec::new();
    for f in &program.funcs {
        fn_arities.insert(f.name.clone(), f.params.len());
        if !f.params.is_empty() {
            let id = adapter_funcs.len();
            adapter_indices.insert(f.name.clone(), id);
            adapter_funcs.push(f);
        }
    }
    let mut fn_step_ids: BTreeMap<String, i32> = BTreeMap::new();
    for f in &program.funcs {
        let sid = if f.returns_bounce {
            adapter_indices.get(&f.name).map_or(-1, |&id| id as i32)
        } else if let Some(sf) = &f.step_func {
            adapter_indices.get(sf).map_or(-1, |&id| id as i32)
        } else {
            -1
        };
        fn_step_ids.insert(f.name.clone(), sid);
    }

    let user_sym = |name: &str| -> String {
        if as_exe && name == "_start" {
            "__emet_user_start".to_owned()
        } else {
            name.to_owned()
        }
    };

    emit_rt_helpers(&mut asm, &mut symbols, &rodata, as_exe);

    let emit_env = X64EmitEnv {
        rodata: &rodata,
        fn_arities: &fn_arities,
        adapter_indices: &adapter_indices,
        fn_step_ids: &fn_step_ids,
        user_sym: &user_sym,
    };
    for func in &program.funcs {
        symbols.push(NativeSymbol {
            name: user_sym(&func.name),
            offset: asm.pos(),
            is_global: func.is_pub || func.name == "main",
        });
        emit_ssa_func(&mut asm, func, &emit_env)?;
    }

    for (idx, func) in adapter_funcs.iter().enumerate() {
        symbols.push(NativeSymbol {
            name: format!("__mimoid_adapter_{idx}"),
            offset: asm.pos(),
            is_global: false,
        });
        emit_closure_adapter(&mut asm, func, &user_sym(&func.name));
    }
    symbols.push(NativeSymbol {
        name: "__mimoid_dispatch".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    emit_closure_dispatch(&mut asm, adapter_funcs.len());

    let mut extern_imports = Vec::new();
    let entry_offset = if as_exe {
        let off = asm.pos();
        symbols.push(NativeSymbol {
            name: "_start".to_owned(),
            offset: off,
            is_global: true,
        });
        let main_zero = program
            .funcs
            .iter()
            .find(|f| f.name == "main" && f.params.is_empty())
            .map(|f| user_sym(&f.name));
        emit_exe_entry(&mut asm, main_zero.as_deref());
        Some(off)
    } else {
        extern_imports.push("calloc".to_owned());
        extern_imports.push("free".to_owned());
        None
    };

    asm.resolve_fixups()?;

    Ok(NativeObject {
        text: asm.code,
        rodata: rodata.bytes,
        data_size: 32,
        symbols,
        relocs: asm.relocs,
        extern_imports,
        entry_offset,
    })
}

fn emit_rt_helpers(
    asm: &mut X64Asm,
    symbols: &mut Vec<NativeSymbol>,
    rodata: &RodataPool,
    as_exe: bool,
) {
    // 1. __mimoid_alloc(size: rdi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_alloc".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.add_ri32(RDI, 7);
    asm.shr_ri(RDI, 3);
    asm.shl_ri(RDI, 3);
    if !as_exe {
        asm.mov_rr(RSI, RDI);
        asm.mov_ri64(RDI, 1);
        asm.jmp_sym("calloc");
    } else {
        asm.prologue(32);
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
        asm.jcc_label(Cc::G, slow);
        asm.store_m64(R8, 8, RDX);
        asm.epilogue();
        asm.ret();

        asm.bind(slow);
        asm.mov_rr(RSI, RDI);
        asm.mov_ri64(RCX, 16 * 1024 * 1024);
        asm.cmp_rr(RSI, RCX);
        let size_ok = asm.new_label();
        asm.jcc_label(Cc::G, size_ok);
        asm.mov_rr(RSI, RCX);
        asm.bind(size_ok);
        asm.store_m64(RBP, -16, RSI); // save chunk
        asm.mov_ri64(RAX, 9); // __NR_mmap
        asm.mov_ri64(RDI, 0);
        asm.mov_ri64(RDX, 3); // PROT_READ | PROT_WRITE
        asm.mov_ri64(R10, 0x22); // MAP_PRIVATE | MAP_ANONYMOUS
        asm.mov_ri64(R8, -1);
        asm.mov_ri64(R9, 0);
        asm.syscall();

        asm.lea_rip(R8, RelocTarget::Data(0));
        asm.load_m64(RCX, R8, 0);
        let has_base = asm.new_label();
        asm.test_rr(RCX, RCX);
        asm.jcc_label(Cc::Ne, has_base);
        asm.store_m64(R8, 0, RAX);
        asm.bind(has_base);

        asm.load_m64(RCX, RBP, -8); // size
        asm.load_m64(RDX, RBP, -16); // chunk
        asm.mov_rr(R9, RAX);
        asm.add_rr(R9, RCX);
        asm.store_m64(R8, 8, R9);
        asm.mov_rr(R9, RAX);
        asm.add_rr(R9, RDX);
        asm.store_m64(R8, 16, R9);
        asm.epilogue();
        asm.ret();
    }

    // 2. __mimoid_is_string(val: rdi) -> rax (1 or 0)
    symbols.push(NativeSymbol {
        name: "__mimoid_is_string".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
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
        asm.load_m64(RAX, R8, 0);
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, not_str);
        asm.load_m64(RCX, R8, 8);
        asm.cmp_rr(RDI, RAX);
        asm.jcc_label(Cc::L, not_str);
        asm.mov_rr(RDX, RDI);
        asm.add_ri32(RDX, 16);
        asm.cmp_rr(RDX, RCX);
        asm.jcc_label(Cc::G, not_str);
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
    asm.ret();
    asm.bind(not_str);
    asm.mov_ri64(RAX, 0);
    asm.ret();

    // 3. __mimoid_drop_reuse(src: rdi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_drop_reuse".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let ret_zero = asm.new_label();
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::E, ret_zero);
    asm.load_m32z_to_64(RAX, RDI, 0);
    asm.cmp_ri32(RAX, 1);
    let not_one = asm.new_label();
    asm.jcc_label(Cc::Ne, not_one);
    asm.mov_rr(RAX, RDI);
    asm.ret();
    asm.bind(not_one);
    asm.cmp_ri32(RAX, i32::MAX);
    asm.jcc_label(Cc::E, ret_zero);
    asm.sub_ri32(RAX, 1);
    asm.store_m32(RDI, 0, RAX);
    asm.bind(ret_zero);
    asm.mov_ri64(RAX, 0);
    asm.ret();

    // 3b. __mimoid_dup(src: rdi)
    symbols.push(NativeSymbol {
        name: "__mimoid_dup".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let dup_done = asm.new_label();
    asm.cmp_ri32(RDI, 0xFFF);
    asm.jcc_label(Cc::Le, dup_done);
    asm.mov_rr(RAX, RDI);
    asm.mov_ri64(RCX, 7);
    asm.and_rr(RAX, RCX);
    asm.jcc_label(Cc::Ne, dup_done);
    asm.load_m32s_to_64(RAX, RDI, 0);
    asm.cmp_ri32(RAX, 0);
    asm.jcc_label(Cc::Le, dup_done);
    asm.cmp_ri32(RAX, i32::MAX);
    asm.jcc_label(Cc::E, dup_done);
    asm.add_ri32(RAX, 1);
    asm.store_m32(RDI, 0, RAX);
    asm.bind(dup_done);
    asm.ret();

    // 3c. __mimoid_drop(src: rdi)
    symbols.push(NativeSymbol {
        name: "__mimoid_drop".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let drop_done = asm.new_label();
    asm.cmp_ri32(RDI, 0xFFF);
    asm.jcc_label(Cc::Le, drop_done);
    asm.mov_rr(RAX, RDI);
    asm.mov_ri64(RCX, 7);
    asm.and_rr(RAX, RCX);
    asm.jcc_label(Cc::Ne, drop_done);
    asm.load_m32s_to_64(RAX, RDI, 0);
    asm.cmp_ri32(RAX, 0);
    asm.jcc_label(Cc::Le, drop_done);
    asm.cmp_ri32(RAX, i32::MAX);
    asm.jcc_label(Cc::E, drop_done);
    asm.sub_ri32(RAX, 1);
    asm.store_m32(RDI, 0, RAX);
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::Ne, drop_done);

    if !as_exe {
        let do_free = asm.new_label();
        asm.load_m32z_to_64(RAX, RDI, 4); // tag
        asm.mov_ri64(RCX, i64::from(TAG_CLOSURE));
        asm.cmp_rr(RAX, RCX);
        asm.jcc_label(Cc::E, do_free);
        asm.load_m32z_to_64(RAX, RDI, 12); // ptr_mask
        asm.test_rr(RAX, RAX);
        asm.jcc_label(Cc::E, do_free);

        asm.prologue(32);
        asm.store_m64(RBP, -8, RBX);
        asm.store_m64(RBP, -16, R12);
        asm.store_m64(RBP, -24, R13);
        asm.mov_rr(R12, RDI);
        asm.mov_rr(RBX, RAX);
        asm.mov_ri64(R13, 0);
        let mask_loop = asm.new_label();
        let mask_next = asm.new_label();
        asm.bind(mask_loop);
        asm.mov_ri64(RCX, 1);
        asm.test_rr(RBX, RCX);
        asm.jcc_label(Cc::E, mask_next);
        asm.mov_rr(RCX, R13);
        asm.shl_ri(RCX, 3);
        asm.add_rr(RCX, R12);
        asm.load_m64(RDI, RCX, 16);
        asm.call_sym("__mimoid_drop");
        asm.bind(mask_next);
        asm.shr_ri(RBX, 1);
        asm.add_ri32(R13, 1);
        asm.test_rr(RBX, RBX);
        asm.jcc_label(Cc::Ne, mask_loop);
        asm.mov_rr(RDI, R12);
        asm.load_m64(RBX, RBP, -8);
        asm.load_m64(R12, RBP, -16);
        asm.load_m64(R13, RBP, -24);
        asm.epilogue();

        asm.bind(do_free);
        asm.jmp_sym("free");
    }
    asm.bind(drop_done);
    asm.ret();

    // 4. __mimoid_str_eq(lhs: rdi, rhs: rsi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_str_eq".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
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
    asm.ret();
    asm.bind(eq_false);
    asm.mov_ri64(RAX, 0);
    asm.ret();

    // 5. __mimoid_append(lhs: rdi, rhs: rsi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_append".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.prologue(48);
    let lp_nz = asm.new_label();
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::Ne, lp_nz);
    asm.mov_rr(RAX, RSI);
    asm.epilogue();
    asm.ret();
    asm.bind(lp_nz);
    asm.store_m64(RBP, -8, RDI);
    asm.store_m64(RBP, -16, RSI);
    asm.load_m32z_to_64(RAX, RDI, 4);
    asm.mov_ri64(RCX, i64::from(TAG_STRING));
    asm.cmp_rr(RAX, RCX);
    let list_app = asm.new_label();
    asm.jcc_label(Cc::Ne, list_app);
    // String append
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
    asm.add_ri32(RDI, 16);
    asm.call_sym("__mimoid_alloc");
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
    asm.ret();

    // List append
    asm.bind(list_app);
    let is_nil = asm.new_label();
    asm.test_rr(RAX, RAX);
    asm.jcc_label(Cc::E, is_nil);
    asm.mov_ri64(RDI, 32);
    asm.call_sym("__mimoid_alloc");
    asm.store_m64(RBP, -40, RAX);
    asm.mov_ri64(RCX, 1);
    asm.store_m32(RAX, 0, RCX);
    asm.store_m32(RAX, 4, RCX);
    asm.mov_ri64(RCX, 2);
    asm.store_m32(RAX, 8, RCX);
    asm.load_m64(RCX, RBP, -8);
    asm.load_m64(RDX, RCX, 16);
    asm.store_m64(RAX, 16, RDX);
    asm.load_m64(RDI, RCX, 24);
    asm.load_m64(RSI, RBP, -16);
    asm.call_sym("__mimoid_append");
    asm.load_m64(RCX, RBP, -40);
    asm.store_m64(RCX, 24, RAX);
    asm.mov_rr(RAX, RCX);
    asm.epilogue();
    asm.ret();
    asm.bind(is_nil);
    asm.load_m64(RAX, RBP, -16);
    asm.epilogue();
    asm.ret();

    // 6. __mimoid_apply1(clo: rdi, arg: rsi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_apply1".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.prologue(32);
    let clo_ok = asm.new_label();
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::Ne, clo_ok);
    asm.mov_ri64(RAX, 0);
    asm.epilogue();
    asm.ret();
    asm.bind(clo_ok);
    asm.load_m32z_to_64(RAX, RDI, 8);
    asm.load_m32z_to_64(RCX, RDI, 12);
    asm.mov_rr(RDX, RAX);
    asm.add_ri32(RDX, 1);
    asm.cmp_rr(RDX, RCX);
    let partial = asm.new_label();
    asm.jcc_label(Cc::L, partial);
    // Tail dispatch: __mimoid_dispatch(fn_id: rdi, clo: rsi, arg: rdx)
    asm.mov_rr(RDX, RSI);
    asm.mov_rr(RSI, RDI);
    asm.load_m32z_to_64(RDI, RDI, 16);
    asm.epilogue();
    asm.jmp_sym("__mimoid_dispatch");
    asm.bind(partial);
    asm.store_m64(RBP, -8, RDI);
    asm.store_m64(RBP, -16, RSI);
    asm.store_m64(RBP, -24, RAX);
    asm.mov_rr(RDI, RDX);
    asm.shl_ri(RDI, 3);
    asm.add_ri32(RDI, 24);
    asm.call_sym("__mimoid_alloc");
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
    asm.load_m32z_to_64(RCX, R9, 16);
    asm.store_m32(RAX, 16, RCX);
    asm.load_m32z_to_64(RCX, R9, 20);
    asm.store_m32(RAX, 20, RCX);
    asm.mov_ri64(RDX, 0);
    let cpy = asm.new_label();
    let cpy_done = asm.new_label();
    asm.bind(cpy);
    asm.cmp_rr(RDX, R8);
    asm.jcc_label(Cc::Ge, cpy_done);
    asm.mov_rr(R10, RDX);
    asm.shl_ri(R10, 3);
    asm.add_ri32(R10, 24);
    asm.mov_rr(R11, R9);
    asm.add_rr(R11, R10);
    asm.load_m64(RCX, R11, 0);
    asm.mov_rr(R11, RAX);
    asm.add_rr(R11, R10);
    asm.store_m64(R11, 0, RCX);
    asm.add_ri32(RDX, 1);
    asm.jmp_label(cpy);
    asm.bind(cpy_done);
    asm.mov_rr(R10, R8);
    asm.shl_ri(R10, 3);
    asm.add_ri32(R10, 24);
    asm.add_rr(R10, RAX);
    asm.load_m64(RCX, RBP, -16);
    asm.store_m64(R10, 0, RCX);
    asm.epilogue();
    asm.ret();

    // 6b. __mimoid_wrap_tramp_done(val: rdi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_wrap_tramp_done".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.prologue(16);
    asm.store_m64(RBP, -8, RDI);
    asm.mov_ri64(RDI, 24);
    asm.call_sym("__mimoid_alloc");
    asm.mov_ri64(RCX, 1);
    asm.store_m32(RAX, 0, RCX);
    asm.mov_ri64(RCX, i64::from(TAG_TRAMP_DONE));
    asm.store_m32(RAX, 4, RCX);
    asm.mov_ri64(RCX, 1);
    asm.store_m32(RAX, 8, RCX);
    asm.load_m64(RCX, RBP, -8);
    asm.store_m64(RAX, 16, RCX);
    asm.epilogue();
    asm.ret();

    // 6c. __mimoid_apply1_step(clo: rdi, arg: rsi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_apply1_step".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.prologue(16);
    let step_clo_ok = asm.new_label();
    asm.test_rr(RDI, RDI);
    asm.jcc_label(Cc::Ne, step_clo_ok);
    asm.mov_ri64(RDI, 0);
    asm.epilogue();
    asm.jmp_sym("__mimoid_wrap_tramp_done");
    asm.bind(step_clo_ok);
    asm.load_m32z_to_64(RAX, RDI, 8);
    asm.load_m32z_to_64(RCX, RDI, 12);
    asm.mov_rr(RDX, RAX);
    asm.add_ri32(RDX, 1);
    asm.cmp_rr(RDX, RCX);
    let step_partial = asm.new_label();
    asm.jcc_label(Cc::L, step_partial);
    asm.load_m32s_to_64(RCX, RDI, 20); // step_fn_id
    asm.cmp_ri32(RCX, 0);
    let step_val_call = asm.new_label();
    asm.jcc_label(Cc::L, step_val_call);
    asm.mov_rr(RDX, RSI);
    asm.mov_rr(RSI, RDI);
    asm.mov_rr(RDI, RCX);
    asm.epilogue();
    asm.jmp_sym("__mimoid_dispatch");
    asm.bind(step_val_call);
    asm.mov_rr(RDX, RSI);
    asm.mov_rr(RSI, RDI);
    asm.load_m32z_to_64(RDI, RDI, 16);
    asm.call_sym("__mimoid_dispatch");
    asm.mov_rr(RDI, RAX);
    asm.epilogue();
    asm.jmp_sym("__mimoid_wrap_tramp_done");
    asm.bind(step_partial);
    asm.call_sym("__mimoid_apply1");
    asm.mov_rr(RDI, RAX);
    asm.epilogue();
    asm.jmp_sym("__mimoid_wrap_tramp_done");

    // 7. __mimoid_list_length(xs: rdi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_list_length".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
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
    asm.ret();

    // 8. __mimoid_list_reverse(xs: rdi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_list_reverse".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.prologue(32);
    asm.store_m64(RBP, -8, RDI);
    asm.mov_ri64(RDI, 16);
    asm.call_sym("__mimoid_alloc");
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
    asm.call_sym("__mimoid_alloc");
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
    asm.ret();

    // 9. __mimoid_list_range(a: rdi, b: rsi) -> rax
    symbols.push(NativeSymbol {
        name: "__mimoid_list_range".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.prologue(32);
    asm.store_m64(RBP, -8, RDI);
    asm.store_m64(RBP, -16, RSI);
    asm.mov_ri64(RDI, 16);
    asm.call_sym("__mimoid_alloc");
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
    asm.mov_ri64(RDI, 32);
    asm.call_sym("__mimoid_alloc");
    asm.mov_ri64(RCX, 1);
    asm.store_m32(RAX, 0, RCX);
    asm.store_m32(RAX, 4, RCX);
    asm.mov_ri64(RCX, 2);
    asm.store_m32(RAX, 8, RCX);
    asm.load_m64(RCX, RBP, -16);
    asm.store_m64(RAX, 16, RCX);
    asm.load_m64(RDX, RBP, -24);
    asm.store_m64(RAX, 24, RDX);
    asm.store_m64(RBP, -24, RAX);
    asm.sub_ri32(RCX, 1);
    asm.store_m64(RBP, -16, RCX);
    asm.jmp_label(rg_loop);
    asm.bind(rg_done);
    asm.load_m64(RAX, RBP, -24);
    asm.epilogue();
    asm.ret();
}

fn emit_closure_adapter(asm: &mut X64Asm, target: &SsaFunc, target_sym: &str) {
    // fn(clo: rdi, arg: rsi) -> rax
    let arity = target.params.len();
    asm.mov_rr(R10, RDI);
    asm.mov_rr(R11, RSI);
    for (i, &reg) in ARG_REGS.iter().enumerate().take(arity.saturating_sub(1)) {
        asm.load_m64(reg, R10, (24 + i * 8) as i32);
    }
    if arity - 1 < 6 {
        asm.mov_rr(ARG_REGS[arity - 1], R11);
    }
    asm.jmp_sym(target_sym);
}

fn emit_closure_dispatch(asm: &mut X64Asm, count: usize) {
    // fn(fn_id: rdi, clo: rsi, arg: rdx) -> rax
    for idx in 0..count {
        let next = asm.new_label();
        asm.cmp_ri32(RDI, idx as i32);
        asm.jcc_label(Cc::Ne, next);
        asm.mov_rr(RDI, RSI);
        asm.mov_rr(RSI, RDX);
        asm.jmp_sym(&format!("__mimoid_adapter_{idx}"));
        asm.bind(next);
    }
    asm.mov_ri64(RAX, 0);
    asm.ret();
}

fn emit_exe_entry(asm: &mut X64Asm, main_sym: Option<&str>) {
    asm.prologue(64);
    if let Some(m) = main_sym {
        asm.call_sym(m);
        asm.store_m64(RBP, -8, RAX);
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
    asm.mov_ri64(RAX, 60); // sys_exit
    asm.mov_ri64(RDI, 0);
    asm.syscall();
}

struct X64EmitEnv<'a, F> {
    rodata: &'a RodataPool,
    fn_arities: &'a BTreeMap<String, usize>,
    adapter_indices: &'a BTreeMap<String, usize>,
    fn_step_ids: &'a BTreeMap<String, i32>,
    user_sym: &'a F,
}

const X86_64_REGALLOC_CFG: RegAllocConfig<'static> = RegAllocConfig {
    caller_saved: &[R10, R11],
    callee_saved: &[RBX, R12, R13, R14, R15],
    direct_tail_arg_limit: 6,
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
) where
    L: Fn(VReg) -> RegLoc,
{
    for (idx, a) in args.iter().enumerate().skip(6) {
        let ra = load_loc(asm, loc_of(*a), RAX, slot_disp);
        asm.store_m64(RSP, ((idx - 6) * 8) as i32, ra);
    }
    let pairs: Vec<(RegLoc, RegLoc)> = args
        .iter()
        .take(6)
        .enumerate()
        .map(|(idx, a)| (RegLoc::Reg(ARG_REGS[idx]), loc_of(*a)))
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
    let outgoing_extra = max_call_extra_args(func);
    let max_bargs = max_block_arg_count(func);
    let plan = allocate_linear_scan(func, &X86_64_REGALLOC_CFG);
    let save_base = (plan.spill_count + 1) * 8;
    let tmp_base = save_base + plan.used_callee.len() * 8;
    let total_slots = plan.spill_count + plan.used_callee.len() + max_bargs.max(4) + outgoing_extra;
    let frame_size = (((total_slots * 8) + 15) & !15) as u32;

    let loc_of = |v: VReg| -> RegLoc { plan.locs[v] };
    let slot_disp = |slot: usize| -> i32 { -(((slot + 1) * 8) as i32) };
    let tmp_disp = |idx: usize| -> i32 { -((tmp_base + idx * 8) as i32) };

    asm.prologue(frame_size);

    for (idx, &r) in plan.used_callee.iter().enumerate() {
        asm.store_m64(RBP, -((save_base + idx * 8) as i32), r);
    }

    for (idx, &v) in func.params.iter().enumerate() {
        let dst_loc = loc_of(v);
        if idx < 6 {
            store_loc(asm, dst_loc, ARG_REGS[idx], &slot_disp);
        } else {
            let rd = dst_loc_reg(dst_loc, RAX);
            asm.load_m64(rd, RBP, (16 + (idx - 6) * 8) as i32);
            store_loc(asm, dst_loc, rd, &slot_disp);
        }
    }

    let mut block_labels = Vec::with_capacity(func.blocks.len());
    for _ in &func.blocks {
        block_labels.push(asm.new_label());
    }

    for (bb_idx, bb) in func.blocks.iter().enumerate() {
        asm.bind(block_labels[bb_idx]);
        for inst in &bb.insts {
            emit_ssa_inst(asm, func, inst, &loc_of, &slot_disp, &tmp_disp, env)?;
        }
        emit_ssa_term(
            asm,
            func,
            &bb.term,
            &block_labels,
            &loc_of,
            &slot_disp,
            &tmp_disp,
            &plan,
            save_base,
            env.user_sym,
        )?;
    }
    Ok(())
}

fn emit_ssa_inst<F, L>(
    asm: &mut X64Asm,
    func: &SsaFunc,
    inst: &SsaInst,
    loc_of: &L,
    slot_disp: &impl Fn(usize) -> i32,
    tmp_disp: &impl Fn(usize) -> i32,
    env: &X64EmitEnv<'_, F>,
) -> Result<(), LowerError>
where
    F: Fn(&str) -> String,
    L: Fn(VReg) -> RegLoc,
{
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
        SsaInst::UnOp { dst, op, arg } => {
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
                _ => return Err(LowerError::new("invalid unary op")),
            }
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::BinOp { dst, op, lhs, rhs } => {
            let dl = loc_of(*dst);
            match op {
                PrimOp::Append | PrimOp::StrEq => {
                    let r0 = load_loc(asm, loc_of(*lhs), RDI, slot_disp);
                    if r0 != RDI {
                        asm.mov_rr(RDI, r0);
                    }
                    let r1 = load_loc(asm, loc_of(*rhs), RSI, slot_disp);
                    if r1 != RSI {
                        asm.mov_rr(RSI, r1);
                    }
                    let helper = if matches!(op, PrimOp::Append) {
                        "__mimoid_append"
                    } else {
                        "__mimoid_str_eq"
                    };
                    asm.call_sym(helper);
                    store_loc(asm, dl, RAX, slot_disp);
                }
                PrimOp::Div | PrimOp::Mod => {
                    let rl = load_loc(asm, loc_of(*lhs), RAX, slot_disp);
                    if rl != RAX {
                        asm.mov_rr(RAX, rl);
                    }
                    let rr = load_loc(asm, loc_of(*rhs), RCX, slot_disp);
                    asm.idiv_r(rr);
                    let res = if matches!(op, PrimOp::Div) { RAX } else { RDX };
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
                PrimOp::Add | PrimOp::Sub | PrimOp::Mul => {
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
                        _ => unreachable!(),
                    }
                    store_loc(asm, dl, work, slot_disp);
                }
                PrimOp::Neg => return Err(LowerError::new("neg in binop")),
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
        SsaInst::AllocCon { dst, tag, fields } => {
            asm.mov_ri64(RDI, (16 + fields.len() * 8) as i64);
            asm.call_sym("__mimoid_alloc");
            emit_init_con_fields(asm, func, *tag, fields, loc_of, slot_disp);
            store_loc(asm, loc_of(*dst), RAX, slot_disp);
        }
        SsaInst::DropReuse { dst_token, src, .. } => {
            let rs = load_loc(asm, loc_of(*src), RDI, slot_disp);
            if rs != RDI {
                asm.mov_rr(RDI, rs);
            }
            asm.call_sym("__mimoid_drop_reuse");
            store_loc(asm, loc_of(*dst_token), RAX, slot_disp);
        }
        SsaInst::AllocReuse {
            dst,
            token,
            tag,
            fields,
        } => {
            let rt = load_loc(asm, loc_of(*token), RAX, slot_disp);
            if rt != RAX {
                asm.mov_rr(RAX, rt);
            }
            let have_tok = asm.new_label();
            asm.test_rr(RAX, RAX);
            asm.jcc_label(Cc::Ne, have_tok);
            asm.mov_ri64(RDI, (16 + fields.len() * 8) as i64);
            asm.call_sym("__mimoid_alloc");
            asm.bind(have_tok);
            emit_init_con_fields(asm, func, *tag, fields, loc_of, slot_disp);
            store_loc(asm, loc_of(*dst), RAX, slot_disp);
        }
        SsaInst::Dup { src } => {
            if func.vreg_types.get(*src).copied() != Some(ValType::Scalar) {
                let rs = load_loc(asm, loc_of(*src), RDI, slot_disp);
                if rs != RDI {
                    asm.mov_rr(RDI, rs);
                }
                asm.call_sym("__mimoid_dup");
            }
        }
        SsaInst::Drop { src } => {
            if func.vreg_types.get(*src).copied() != Some(ValType::Scalar) {
                let rs = load_loc(asm, loc_of(*src), RDI, slot_disp);
                if rs != RDI {
                    asm.mov_rr(RDI, rs);
                }
                asm.call_sym("__mimoid_drop");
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
        SsaInst::MakeImmortal { obj } => {
            let ro = load_loc(asm, loc_of(*obj), RAX, slot_disp);
            asm.mov_ri64(RCX, i64::from(i32::MAX));
            asm.store_m32(ro, 0, RCX);
        }
        SsaInst::Call { dst, func, args } => {
            emit_call_args(asm, args, loc_of, slot_disp, tmp_disp);
            asm.call_sym(&(env.user_sym)(func));
            store_loc(asm, loc_of(*dst), RAX, slot_disp);
        }
        SsaInst::MakeClosure {
            dst,
            func,
            captures,
        } => {
            let fn_id = *env
                .adapter_indices
                .get(func)
                .ok_or_else(|| LowerError::new(format!("unknown closure target '{func}'")))?;
            let total_arity = env.fn_arities[func];
            asm.mov_ri64(RDI, (24 + captures.len() * 8) as i64);
            asm.call_sym("__mimoid_alloc");
            asm.mov_ri64(RCX, 1);
            asm.store_m32(RAX, 0, RCX);
            asm.mov_ri64(RCX, i64::from(TAG_CLOSURE));
            asm.store_m32(RAX, 4, RCX);
            asm.mov_ri64(RCX, captures.len() as i64);
            asm.store_m32(RAX, 8, RCX);
            asm.mov_ri64(RCX, total_arity as i64);
            asm.store_m32(RAX, 12, RCX);
            asm.mov_ri64(RCX, fn_id as i64);
            asm.store_m32(RAX, 16, RCX);
            let step_id = env.fn_step_ids.get(func).copied().unwrap_or(-1);
            asm.mov_ri64(RCX, i64::from(step_id));
            asm.store_m32(RAX, 20, RCX);
            for (i, c) in captures.iter().enumerate() {
                let rc = load_loc(asm, loc_of(*c), RCX, slot_disp);
                asm.store_m64(RAX, (24 + i * 8) as i32, rc);
            }
            store_loc(asm, loc_of(*dst), RAX, slot_disp);
        }
        SsaInst::ClosureFlags { dst, closure } => {
            let rc = load_loc(asm, loc_of(*closure), RCX, slot_disp);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, RAX);
            let non_null = asm.new_label();
            let done = asm.new_label();
            asm.test_rr(rc, rc);
            asm.jcc_label(Cc::Ne, non_null);
            asm.mov_ri64(rd, -1);
            asm.jmp_label(done);
            asm.bind(non_null);
            asm.load_m32s_to_64(rd, rc, 20);
            asm.bind(done);
            store_loc(asm, dl, rd, slot_disp);
        }
        SsaInst::ApplyClosure { dst, closure, args } => {
            emit_apply_closure_seq(asm, *dst, *closure, args, loc_of, slot_disp, false);
        }
        SsaInst::ApplyClosureStep { dst, closure, args } => {
            emit_apply_closure_seq(asm, *dst, *closure, args, loc_of, slot_disp, true);
        }
        SsaInst::Builtin { dst, name, args } => match (name.as_str(), args.as_slice()) {
            ("List.length", [xs]) => {
                let rxs = load_loc(asm, loc_of(*xs), RDI, slot_disp);
                if rxs != RDI {
                    asm.mov_rr(RDI, rxs);
                }
                asm.call_sym("__mimoid_list_length");
                store_loc(asm, loc_of(*dst), RAX, slot_disp);
            }
            ("List.reverse", [xs]) => {
                let rxs = load_loc(asm, loc_of(*xs), RDI, slot_disp);
                if rxs != RDI {
                    asm.mov_rr(RDI, rxs);
                }
                asm.call_sym("__mimoid_list_reverse");
                store_loc(asm, loc_of(*dst), RAX, slot_disp);
            }
            ("List.range", [a0, a1]) => {
                let r0 = load_loc(asm, loc_of(*a0), RDI, slot_disp);
                if r0 != RDI {
                    asm.mov_rr(RDI, r0);
                }
                let r1 = load_loc(asm, loc_of(*a1), RSI, slot_disp);
                if r1 != RSI {
                    asm.mov_rr(RSI, r1);
                }
                asm.call_sym("__mimoid_list_range");
                store_loc(asm, loc_of(*dst), RAX, slot_disp);
            }
            ("List.isEmpty", [xs]) => {
                let rxs = load_loc(asm, loc_of(*xs), RDI, slot_disp);
                if rxs != RDI {
                    asm.mov_rr(RDI, rxs);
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
                let dl = loc_of(*dst);
                let rd = dst_loc_reg(dl, RAX);
                asm.mov_ri64(rd, 0);
                store_loc(asm, dl, rd, slot_disp);
            }
        },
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
    if tag != TAG_TRAMP_MORE && tag != TAG_TRAMP_DONE && tag != TAG_TRAMP_PACK {
        for (idx, f) in fields.iter().enumerate() {
            if idx < 32 && func.vreg_types.get(*f).copied() == Some(ValType::HeapPtr) {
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
    term: &SsaTerm,
    block_labels: &[usize],
    loc_of: &L,
    slot_disp: &impl Fn(usize) -> i32,
    tmp_disp: &impl Fn(usize) -> i32,
    plan: &RegAllocPlan,
    save_base: usize,
    user_sym: &F,
) -> Result<(), LowerError>
where
    F: Fn(&str) -> String,
    L: Fn(VReg) -> RegLoc,
{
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
            emit_call_args(asm, args, loc_of, slot_disp, tmp_disp);
            if args.len() <= 6 {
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
            for a in args {
                asm.mov_rr(RDI, RAX);
                let ra = load_loc(asm, loc_of(*a), RSI, slot_disp);
                if ra != RSI {
                    asm.mov_rr(RSI, ra);
                }
                asm.call_sym("__mimoid_apply1");
            }
            emit_restore_callee(asm, plan, save_base);
            asm.epilogue();
            asm.ret();
        }
        SsaTerm::Br { target, args } => {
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
            asm.ud2();
        }
    }
    Ok(())
}

fn emit_apply_closure_seq<L: Fn(VReg) -> RegLoc>(
    asm: &mut X64Asm,
    dst: VReg,
    closure: VReg,
    args: &[VReg],
    loc_of: &L,
    slot_disp: &impl Fn(usize) -> i32,
    last_is_step: bool,
) {
    let rc = load_loc(asm, loc_of(closure), RAX, slot_disp);
    if rc != RAX {
        asm.mov_rr(RAX, rc);
    }
    let last = args.len().saturating_sub(1);
    for (idx, a) in args.iter().enumerate() {
        asm.mov_rr(RDI, RAX);
        let ra = load_loc(asm, loc_of(*a), RSI, slot_disp);
        if ra != RSI {
            asm.mov_rr(RSI, ra);
        }
        let helper = if last_is_step && idx == last {
            "__mimoid_apply1_step"
        } else {
            "__mimoid_apply1"
        };
        asm.call_sym(helper);
    }
    store_loc(asm, loc_of(dst), RAX, slot_disp);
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
    let pairs: Vec<(RegLoc, RegLoc)> = args
        .iter()
        .enumerate()
        .map(|(i, a)| (loc_of(params[i]), loc_of(*a)))
        .collect();
    emit_parallel_copies(asm, &pairs, slot_disp, tmp_disp);
}

fn max_block_arg_count(func: &SsaFunc) -> usize {
    func.blocks
        .iter()
        .map(|b| b.params.len())
        .max()
        .unwrap_or(0)
}

fn max_call_extra_args(func: &SsaFunc) -> usize {
    let mut best = 0usize;
    for bb in &func.blocks {
        for inst in &bb.insts {
            if let SsaInst::Call { args, .. } = inst {
                best = best.max(args.len().saturating_sub(6));
            }
        }
        if let SsaTerm::TailCall { args, .. } = &bb.term {
            best = best.max(args.len().saturating_sub(6));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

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
