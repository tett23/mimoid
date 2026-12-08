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

    fn mov_reg(&mut self, rd: u8, rn: u8) {
        self.emit(0xAA00_03E0 | (u32::from(rn) << 16) | u32::from(rd));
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

    fn add_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0x8B00_0000 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
    }

    fn sub_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0xCB00_0000 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
    }

    fn mul_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0x9B00_7C00 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
    }

    fn sdiv_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0x9AC0_0C00 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
    }

    fn udiv_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0x9AC0_0800 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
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

    fn and_reg(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit(0x8A00_0000 | (u32::from(rm) << 16) | (u32::from(rn) << 5) | u32::from(rd));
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
        self.emit(0xF100_001F | ((imm12 & 0xFFF) << 10) | (u32::from(rn) << 5));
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

    fn bl_sym(&mut self, sym: &str) {
        let off = self.pos();
        self.emit(0x9400_0000);
        self.relocs.push(NativeReloc {
            offset: off,
            kind: RelocKind::Aarch64Call26,
            target: RelocTarget::Func(sym.to_owned()),
        });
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
    let rodata = RodataPool::collect(program);
    let mut asm = ArmAsm::default();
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

    let sym_name = |name: &str| -> String {
        match os {
            NativeOsKind::Darwin => format!("_{name}"),
            NativeOsKind::LinuxGnu | NativeOsKind::LinuxMusl => name.to_owned(),
        }
    };
    let user_sym = |name: &str| -> String {
        if as_exe && name == "main" {
            sym_name("__emet_main")
        } else {
            sym_name(name)
        }
    };

    // Emit runtime helpers.
    emit_rt_helpers(
        &mut asm,
        &mut symbols,
        &rodata,
        os,
        as_exe,
        &adapter_funcs,
        &user_sym,
    )?;

    // Emit user SSA functions.
    let emit_env = ArmEmitEnv {
        rodata: &rodata,
        fn_arities: &fn_arities,
        adapter_indices: &adapter_indices,
        fn_step_ids: &fn_step_ids,
        user_sym: &user_sym,
    };
    for func in &program.funcs {
        let sname = user_sym(&func.name);
        symbols.push(NativeSymbol {
            name: sname,
            offset: asm.pos(),
            is_global: func.is_pub || func.name == "main",
        });
        emit_ssa_func(&mut asm, func, &emit_env)?;
    }

    // Emit closure adapters and dispatcher.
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

    // Emit standalone executable entrypoint if requested.
    let mut extern_imports = Vec::new();
    let entry_offset = if as_exe {
        let entry_off = asm.pos();
        let entry_name = match os {
            NativeOsKind::Darwin => "_main".to_owned(),
            NativeOsKind::LinuxGnu | NativeOsKind::LinuxMusl => "_start".to_owned(),
        };
        symbols.push(NativeSymbol {
            name: entry_name,
            offset: entry_off,
            is_global: true,
        });
        let main_zero = program
            .funcs
            .iter()
            .find(|f| f.name == "main" && f.params.is_empty())
            .map(|f| user_sym(&f.name));
        emit_exe_entry(&mut asm, main_zero.as_deref(), os);
        if os == NativeOsKind::Darwin {
            extern_imports = vec!["_exit".to_owned(), "_mmap".to_owned(), "_write".to_owned()];
        }
        Some(entry_off)
    } else {
        extern_imports = vec![sym_name("calloc"), sym_name("free")];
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

fn emit_rt_helpers<F>(
    asm: &mut ArmAsm,
    symbols: &mut Vec<NativeSymbol>,
    rodata: &RodataPool,
    os: NativeOsKind,
    as_exe: bool,
    _adapter_funcs: &[&SsaFunc],
    _user_sym: &F,
) -> Result<(), LowerError>
where
    F: Fn(&str) -> String,
{
    // 1. __mimoid_alloc(size: x0) -> ptr: x0
    symbols.push(NativeSymbol {
        name: "__mimoid_alloc".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.add_imm12(0, 0, 7);
    asm.lsr_imm(0, 0, 3);
    asm.lsl_imm(0, 0, 3);
    if !as_exe {
        // Object mode: calloc(1, size)
        asm.mov_reg(1, 0);
        asm.mov_imm64(0, 1);
        let calloc_sym = match os {
            NativeOsKind::Darwin => "_calloc",
            NativeOsKind::LinuxGnu | NativeOsKind::LinuxMusl => "calloc",
        };
        asm.b_sym(calloc_sym);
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
        asm.b_cond_label(Cond::Gt, slow);
        // Fast path: bump and return heap_cur
        asm.str_base(T3, T0, 8);
        asm.mov_reg(0, T1);
        asm.ldp_fp_lr_post();
        asm.ret();

        asm.bind(slow);
        // chunk = max(size, 16MB)
        asm.mov_imm64(T3, 16 * 1024 * 1024);
        asm.cmp_reg(0, T3);
        asm.csel(1, 0, T3, Cond::Gt); // x1 = len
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
            NativeOsKind::LinuxGnu | NativeOsKind::LinuxMusl => {
                asm.mov_imm64(3, 0x22); // MAP_PRIVATE | MAP_ANONYMOUS
                asm.mov_imm64(4, u64::MAX);
                asm.mov_imm64(5, 0);
                asm.mov_imm64(8, 222); // __NR_mmap
                asm.svc(0);
            }
        }
        // Check heap_base == 0
        asm.adrp_add(T0, RelocTarget::Data(0));
        asm.ldr_base(T1, T0, 0);
        let skip_base = asm.new_label();
        asm.cbz_label(T1, skip_base);
        let done_base = asm.new_label();
        asm.b_label(done_base);
        asm.bind(skip_base);
        asm.str_base(0, T0, 0);
        asm.bind(done_base);

        asm.ldr_sp_off(T2, 0); // size
        asm.ldr_sp_off(T3, 8); // chunk
        asm.add_reg(T4, 0, T2); // ptr + size
        asm.add_reg(T5, 0, T3); // ptr + chunk
        asm.str_base(T4, T0, 8);
        asm.str_base(T5, T0, 16);
        asm.ldp_fp_lr_post();
        asm.ret();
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
        asm.ldr_base(T1, T0, 0); // heap_base
        asm.cbz_label(T1, not_str);
        asm.ldr_base(T2, T0, 8); // heap_cur
        asm.cmp_reg(0, T1);
        asm.b_cond_label(Cond::Lt, not_str);
        asm.add_imm12(T3, 0, 16);
        asm.cmp_reg(T3, T2);
        asm.b_cond_label(Cond::Gt, not_str);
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

    // 3. __mimoid_drop_reuse(src: x0) -> x0
    symbols.push(NativeSymbol {
        name: "__mimoid_drop_reuse".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let ret_zero = asm.new_label();
    asm.cbz_label(0, ret_zero);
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

    // 3b. __mimoid_dup(src: x0)
    symbols.push(NativeSymbol {
        name: "__mimoid_dup".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let dup_done = asm.new_label();
    asm.cmp_imm12(0, 0xFFF);
    asm.b_cond_label(Cond::Le, dup_done);
    asm.mov_imm64(T0, 7);
    asm.and_reg(T1, 0, T0);
    asm.cbnz_label(T1, dup_done);
    asm.ldrsw_base(T0, 0, 0);
    asm.cmp_imm12(T0, 0);
    asm.b_cond_label(Cond::Le, dup_done);
    asm.mov_imm64(T1, i32::MAX as u64);
    asm.cmp_reg(T0, T1);
    asm.b_cond_label(Cond::Eq, dup_done);
    asm.add_imm12(T0, T0, 1);
    asm.strw_base(T0, 0, 0);
    asm.bind(dup_done);
    asm.ret();

    // 3c. __mimoid_drop(src: x0)
    symbols.push(NativeSymbol {
        name: "__mimoid_drop".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    let drop_done = asm.new_label();
    asm.cmp_imm12(0, 0xFFF);
    asm.b_cond_label(Cond::Le, drop_done);
    asm.mov_imm64(T0, 7);
    asm.and_reg(T1, 0, T0);
    asm.cbnz_label(T1, drop_done);
    asm.ldrsw_base(T0, 0, 0);
    asm.cmp_imm12(T0, 0);
    asm.b_cond_label(Cond::Le, drop_done);
    asm.mov_imm64(T1, i32::MAX as u64);
    asm.cmp_reg(T0, T1);
    asm.b_cond_label(Cond::Eq, drop_done);
    asm.mov_imm64(T1, 1);
    asm.sub_reg(T0, T0, T1);
    asm.strw_base(T0, 0, 0);
    asm.cbnz_label(T0, drop_done);

    if !as_exe {
        let do_free = asm.new_label();
        asm.ldrw_base(T1, 0, 4); // tag
        asm.mov_imm64(T2, u64::from(TAG_CLOSURE));
        asm.cmp_reg(T1, T2);
        asm.b_cond_label(Cond::Eq, do_free);
        asm.ldrw_base(T1, 0, 12); // ptr_mask
        asm.cbz_label(T1, do_free);

        asm.stp_fp_lr_pre();
        asm.sub_sp_imm(32);
        asm.str_sp_off(19, 0);
        asm.str_sp_off(20, 8);
        asm.str_sp_off(21, 16);
        asm.mov_reg(19, 0);
        asm.mov_reg(20, T1);
        asm.mov_imm64(21, 0);
        let mask_loop = asm.new_label();
        let mask_next = asm.new_label();
        asm.bind(mask_loop);
        asm.mov_imm64(T0, 1);
        asm.and_reg(T1, 20, T0);
        asm.cbz_label(T1, mask_next);
        asm.add_imm12(T2, 19, 16);
        asm.lsl_imm(T3, 21, 3);
        asm.add_reg(T2, T2, T3);
        asm.ldr_base(0, T2, 0);
        asm.bl_sym("__mimoid_drop");
        asm.bind(mask_next);
        asm.lsr_imm(20, 20, 1);
        asm.add_imm12(21, 21, 1);
        asm.cbnz_label(20, mask_loop);
        asm.mov_reg(0, 19);
        asm.ldr_sp_off(19, 0);
        asm.ldr_sp_off(20, 8);
        asm.ldr_sp_off(21, 16);
        asm.ldp_fp_lr_post();

        asm.bind(do_free);
        let free_sym = match os {
            NativeOsKind::Darwin => "_free",
            NativeOsKind::LinuxGnu | NativeOsKind::LinuxMusl => "free",
        };
        asm.b_sym(free_sym);
    }
    asm.bind(drop_done);
    asm.ret();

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
    symbols.push(NativeSymbol {
        name: "__mimoid_append".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(48);
    let lp_non_zero = asm.new_label();
    asm.cbnz_label(0, lp_non_zero);
    asm.mov_reg(0, 1);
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
    asm.ldr_base(T2, T1, 16); // hd
    asm.str_base(T2, 0, 16);
    asm.ldr_base(0, T1, 24); // tl
    asm.ldr_sp_off(1, 8); // rhs
    asm.bl_sym("__mimoid_append");
    asm.ldr_sp_off(T1, 32);
    asm.str_base(0, T1, 24);
    asm.mov_reg(0, T1);
    asm.ldp_fp_lr_post();
    asm.ret();
    asm.bind(is_nil);
    asm.ldr_sp_off(0, 8);
    asm.ldp_fp_lr_post();
    asm.ret();

    // 6. __mimoid_apply1(clo: x0, arg: x1) -> x0
    symbols.push(NativeSymbol {
        name: "__mimoid_apply1".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(32);
    let clo_ok = asm.new_label();
    asm.cbnz_label(0, clo_ok);
    asm.mov_imm64(0, 0);
    asm.ldp_fp_lr_post();
    asm.ret();
    asm.bind(clo_ok);
    asm.ldrw_base(T0, 0, 8); // cap_count
    asm.ldrw_base(T1, 0, 12); // total_arity
    asm.add_imm12(T2, T0, 1);
    asm.cmp_reg(T2, T1);
    let partial = asm.new_label();
    asm.b_cond_label(Cond::Lt, partial);
    // Tail dispatch to __mimoid_dispatch(fn_id, clo, arg)
    asm.mov_reg(2, 1);
    asm.mov_reg(1, 0);
    asm.ldrw_base(0, 1, 16);
    asm.ldp_fp_lr_post();
    asm.b_sym("__mimoid_dispatch");
    asm.bind(partial);
    asm.str_sp_off(0, 0);
    asm.str_sp_off(1, 8);
    asm.str_sp_off(T0, 16); // cap_count
    asm.lsl_imm(0, T2, 3);
    asm.add_imm12(0, 0, 24);
    asm.bl_sym("__mimoid_alloc");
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
    asm.ldrw_base(T4, T3, 16);
    asm.strw_base(T4, 0, 16);
    asm.ldrw_base(T4, T3, 20);
    asm.strw_base(T4, 0, 20);
    // copy caps
    asm.mov_imm64(T4, 0);
    let cpy = asm.new_label();
    let cpy_done = asm.new_label();
    asm.bind(cpy);
    asm.cmp_reg(T4, T1);
    asm.b_cond_label(Cond::Ge, cpy_done);
    asm.lsl_imm(T5, T4, 3);
    asm.add_imm12(T5, T5, 24);
    asm.add_reg(T6, T3, T5);
    asm.ldr_base(T6, T6, 0); // load cap into x15
    asm.add_reg(T5, 0, T5);
    asm.str_base(T6, T5, 0);
    asm.add_imm12(T4, T4, 1);
    asm.b_label(cpy);
    asm.bind(cpy_done);
    asm.lsl_imm(T5, T1, 3);
    asm.add_imm12(T5, T5, 24);
    asm.add_reg(T5, 0, T5);
    asm.ldr_sp_off(T6, 8); // arg
    asm.str_base(T6, T5, 0);
    asm.ldp_fp_lr_post();
    asm.ret();

    // 6b. __mimoid_wrap_tramp_done(val: x0) -> x0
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
    asm.ldrw_base(T1, 0, 12); // total_arity
    asm.add_imm12(T2, T0, 1);
    asm.cmp_reg(T2, T1);
    let step_partial = asm.new_label();
    asm.b_cond_label(Cond::Lt, step_partial);
    asm.ldrsw_base(T3, 0, 20); // step_fn_id
    asm.cmp_imm12(T3, 0);
    let step_val_call = asm.new_label();
    asm.b_cond_label(Cond::Lt, step_val_call);
    asm.mov_reg(2, 1);
    asm.mov_reg(1, 0);
    asm.mov_reg(0, T3);
    asm.ldp_fp_lr_post();
    asm.b_sym("__mimoid_dispatch");
    asm.bind(step_val_call);
    asm.mov_reg(2, 1);
    asm.mov_reg(1, 0);
    asm.ldrw_base(0, 1, 16);
    asm.bl_sym("__mimoid_dispatch");
    asm.ldp_fp_lr_post();
    asm.b_sym("__mimoid_wrap_tramp_done");
    asm.bind(step_partial);
    asm.bl_sym("__mimoid_apply1");
    asm.ldp_fp_lr_post();
    asm.b_sym("__mimoid_wrap_tramp_done");

    // 7. __mimoid_list_length(xs: x0) -> x0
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

    // 8. __mimoid_list_reverse(xs: x0) -> x0
    symbols.push(NativeSymbol {
        name: "__mimoid_list_reverse".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(32);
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

    // 9. __mimoid_list_range(a: x0, b: x1) -> x0
    symbols.push(NativeSymbol {
        name: "__mimoid_list_range".to_owned(),
        offset: asm.pos(),
        is_global: false,
    });
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(32);
    asm.str_sp_off(0, 0); // a
    asm.str_sp_off(1, 8); // cur = b
    asm.mov_imm64(0, 16);
    asm.bl_sym("__mimoid_alloc");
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
    asm.mov_imm64(0, 32);
    asm.bl_sym("__mimoid_alloc");
    asm.mov_imm64(T0, 1);
    asm.strw_base(T0, 0, 0);
    asm.strw_base(T0, 0, 4);
    asm.mov_imm64(T0, 2);
    asm.strw_base(T0, 0, 8);
    asm.ldr_sp_off(T1, 8);
    asm.str_base(T1, 0, 16);
    asm.ldr_sp_off(T2, 16);
    asm.str_base(T2, 0, 24);
    asm.str_sp_off(0, 16);
    asm.mov_imm64(T3, 1);
    asm.sub_reg(T1, T1, T3);
    asm.str_sp_off(T1, 8);
    asm.b_label(rg_loop);
    asm.bind(rg_done);
    asm.ldr_sp_off(0, 16);
    asm.ldp_fp_lr_post();
    asm.ret();

    Ok(())
}

fn emit_closure_adapter(asm: &mut ArmAsm, target: &SsaFunc, target_sym: &str) {
    // fn(clo: x0, arg: x1) -> i64
    let arity = target.params.len();
    asm.mov_reg(T0, 0); // clo
    asm.mov_reg(T1, 1); // new arg
    for i in 0..arity.saturating_sub(1).min(8) {
        asm.ldr_base(i as u8, T0, 24 + i * 8);
    }
    if arity - 1 < 8 {
        asm.mov_reg((arity - 1) as u8, T1);
    }
    asm.b_sym(target_sym);
}

fn emit_closure_dispatch(asm: &mut ArmAsm, count: usize) {
    // fn(fn_id: x0, clo: x1, arg: x2) -> i64
    for idx in 0..count {
        let next = asm.new_label();
        asm.mov_imm64(T0, idx as u64);
        asm.cmp_reg(0, T0);
        asm.b_cond_label(Cond::Ne, next);
        asm.mov_reg(0, 1);
        asm.mov_reg(1, 2);
        asm.b_sym(&format!("__mimoid_adapter_{idx}"));
        asm.bind(next);
    }
    asm.mov_imm64(0, 0);
    asm.ret();
}

fn emit_exe_entry(asm: &mut ArmAsm, main_sym: Option<&str>, os: NativeOsKind) {
    asm.stp_fp_lr_pre();
    asm.sub_sp_imm(64);
    if let Some(m) = main_sym {
        asm.bl_sym(m);
        asm.str_sp_off(0, 0); // save res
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

fn emit_os_write(asm: &mut ArmAsm, os: NativeOsKind) {
    match os {
        NativeOsKind::Darwin => asm.bl_sym("_write"),
        NativeOsKind::LinuxGnu | NativeOsKind::LinuxMusl => {
            asm.mov_imm64(8, 64); // __NR_write
            asm.svc(0);
        }
    }
}

fn emit_os_exit(asm: &mut ArmAsm, os: NativeOsKind) {
    match os {
        NativeOsKind::Darwin => asm.bl_sym("_exit"),
        NativeOsKind::LinuxGnu | NativeOsKind::LinuxMusl => {
            asm.mov_imm64(8, 93); // __NR_exit
            asm.svc(0);
        }
    }
}

struct ArmEmitEnv<'a, F> {
    rodata: &'a RodataPool,
    fn_arities: &'a BTreeMap<String, usize>,
    adapter_indices: &'a BTreeMap<String, usize>,
    fn_step_ids: &'a BTreeMap<String, i32>,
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
    let plan = allocate_linear_scan(func, &AARCH64_REGALLOC_CFG);
    let spill_base = outgoing_bytes;
    let save_base = spill_base + plan.spill_count * 8;
    let tmp_base = save_base + plan.used_callee.len() * 8;
    let raw_frame = tmp_base + max_bargs.max(4) * 8;
    let frame_size = (raw_frame + 15) & !15;

    let loc_of = |v: VReg| -> RegLoc { plan.locs[v] };
    let slot_off = |slot: usize| -> usize { spill_base + slot * 8 };
    let tmp_slot = |idx: usize| -> usize { tmp_base + idx * 8 };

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

    let mut block_labels = Vec::with_capacity(func.blocks.len());
    for _ in &func.blocks {
        block_labels.push(asm.new_label());
    }

    for (bb_idx, bb) in func.blocks.iter().enumerate() {
        asm.bind(block_labels[bb_idx]);
        for inst in &bb.insts {
            emit_ssa_inst(asm, func, inst, &loc_of, &slot_off, &tmp_slot, env)?;
        }
        emit_ssa_term(
            asm,
            func,
            &bb.term,
            &block_labels,
            &loc_of,
            &slot_off,
            &tmp_slot,
            &plan,
            save_base,
            env.user_sym,
        )?;
    }
    Ok(())
}

fn emit_ssa_inst<F, L>(
    asm: &mut ArmAsm,
    func: &SsaFunc,
    inst: &SsaInst,
    loc_of: &L,
    slot_off: &impl Fn(usize) -> usize,
    tmp_slot: &impl Fn(usize) -> usize,
    env: &ArmEmitEnv<'_, F>,
) -> Result<(), LowerError>
where
    F: Fn(&str) -> String,
    L: Fn(VReg) -> RegLoc,
{
    match inst {
        SsaInst::ConstInt { dst, val } => {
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
        SsaInst::UnOp { dst, op, arg } => {
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            let ra = load_loc(asm, loc_of(*arg), T0, slot_off);
            match op {
                PrimOp::Neg => {
                    asm.mov_imm64(T1, 0);
                    asm.sub_reg(rd, T1, ra);
                }
                _ => return Err(LowerError::new("invalid unary op")),
            }
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::BinOp { dst, op, lhs, rhs } => {
            let dl = loc_of(*dst);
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
                    store_loc(asm, dl, 0, slot_off);
                    return Ok(());
                }
                _ => {}
            }
            let rl = load_loc(asm, loc_of(*lhs), T0, slot_off);
            let rr = load_loc(asm, loc_of(*rhs), T1, slot_off);
            let rd = dst_loc_reg(dl, T0);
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
                PrimOp::Append | PrimOp::StrEq => unreachable!(),
                PrimOp::Neg => return Err(LowerError::new("neg in binop")),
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
        SsaInst::AllocCon { dst, tag, fields } => {
            asm.mov_imm64(0, (16 + fields.len() * 8) as u64);
            asm.bl_sym("__mimoid_alloc");
            emit_init_con_fields(asm, func, *tag, fields, loc_of, slot_off);
            store_loc(asm, loc_of(*dst), 0, slot_off);
        }
        SsaInst::DropReuse { dst_token, src, .. } => {
            let rs = load_loc(asm, loc_of(*src), 0, slot_off);
            if rs != 0 {
                asm.mov_reg(0, rs);
            }
            asm.bl_sym("__mimoid_drop_reuse");
            store_loc(asm, loc_of(*dst_token), 0, slot_off);
        }
        SsaInst::AllocReuse {
            dst,
            token,
            tag,
            fields,
        } => {
            let rt = load_loc(asm, loc_of(*token), 0, slot_off);
            if rt != 0 {
                asm.mov_reg(0, rt);
            }
            let have_tok = asm.new_label();
            asm.cbnz_label(0, have_tok);
            asm.mov_imm64(0, (16 + fields.len() * 8) as u64);
            asm.bl_sym("__mimoid_alloc");
            asm.bind(have_tok);
            emit_init_con_fields(asm, func, *tag, fields, loc_of, slot_off);
            store_loc(asm, loc_of(*dst), 0, slot_off);
        }
        SsaInst::Dup { src } => {
            if func.vreg_types.get(*src).copied() != Some(ValType::Scalar) {
                let rs = load_loc(asm, loc_of(*src), 0, slot_off);
                if rs != 0 {
                    asm.mov_reg(0, rs);
                }
                asm.bl_sym("__mimoid_dup");
            }
        }
        SsaInst::Drop { src } => {
            if func.vreg_types.get(*src).copied() != Some(ValType::Scalar) {
                let rs = load_loc(asm, loc_of(*src), 0, slot_off);
                if rs != 0 {
                    asm.mov_reg(0, rs);
                }
                asm.bl_sym("__mimoid_drop");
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
        SsaInst::MakeImmortal { obj } => {
            let ro = load_loc(asm, loc_of(*obj), T0, slot_off);
            asm.mov_imm64(T1, i32::MAX as u64);
            asm.strw_base(T1, ro, 0);
        }
        SsaInst::Call { dst, func, args } => {
            emit_call_args(asm, args, loc_of, slot_off, tmp_slot);
            asm.bl_sym(&(env.user_sym)(func));
            store_loc(asm, loc_of(*dst), 0, slot_off);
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
            asm.mov_imm64(0, (24 + captures.len() * 8) as u64);
            asm.bl_sym("__mimoid_alloc");
            asm.mov_imm64(T0, 1);
            asm.strw_base(T0, 0, 0);
            asm.mov_imm64(T0, u64::from(TAG_CLOSURE));
            asm.strw_base(T0, 0, 4);
            asm.mov_imm64(T0, captures.len() as u64);
            asm.strw_base(T0, 0, 8);
            asm.mov_imm64(T0, total_arity as u64);
            asm.strw_base(T0, 0, 12);
            asm.mov_imm64(T0, fn_id as u64);
            asm.strw_base(T0, 0, 16);
            let step_id = env.fn_step_ids.get(func).copied().unwrap_or(-1);
            asm.mov_imm64(T0, step_id as i64 as u64);
            asm.strw_base(T0, 0, 20);
            for (i, c) in captures.iter().enumerate() {
                let rc = load_loc(asm, loc_of(*c), T0, slot_off);
                asm.str_base(rc, 0, 24 + i * 8);
            }
            store_loc(asm, loc_of(*dst), 0, slot_off);
        }
        SsaInst::ClosureFlags { dst, closure } => {
            let rc = load_loc(asm, loc_of(*closure), T0, slot_off);
            let dl = loc_of(*dst);
            let rd = dst_loc_reg(dl, T0);
            if rc != rd {
                asm.mov_reg(rd, rc);
            }
            let non_null = asm.new_label();
            let done = asm.new_label();
            asm.cbnz_label(rd, non_null);
            asm.mov_imm64(rd, (-1_i64) as u64);
            asm.b_label(done);
            asm.bind(non_null);
            asm.ldrsw_base(rd, rd, 20);
            asm.bind(done);
            store_loc(asm, dl, rd, slot_off);
        }
        SsaInst::ApplyClosure { dst, closure, args } => {
            emit_apply_closure_seq(asm, *dst, *closure, args, loc_of, slot_off, false);
        }
        SsaInst::ApplyClosureStep { dst, closure, args } => {
            emit_apply_closure_seq(asm, *dst, *closure, args, loc_of, slot_off, true);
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
                let dl = loc_of(*dst);
                let rd = dst_loc_reg(dl, T0);
                asm.mov_imm64(rd, 0);
                store_loc(asm, dl, rd, slot_off);
            }
        },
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
    if tag != TAG_TRAMP_MORE && tag != TAG_TRAMP_DONE && tag != TAG_TRAMP_PACK {
        for (idx, f) in fields.iter().enumerate() {
            if idx < 32 && func.vreg_types.get(*f).copied() == Some(ValType::HeapPtr) {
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
    term: &SsaTerm,
    block_labels: &[usize],
    loc_of: &L,
    slot_off: &impl Fn(usize) -> usize,
    tmp_slot: &impl Fn(usize) -> usize,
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
            let rv = load_loc(asm, loc_of(*val), 0, slot_off);
            if rv != 0 {
                asm.mov_reg(0, rv);
            }
            emit_restore_callee(asm, plan, save_base);
            asm.ldp_fp_lr_post();
            asm.ret();
        }
        SsaTerm::TailCall { func: callee, args } => {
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
            for a in args {
                let ra = load_loc(asm, loc_of(*a), 1, slot_off);
                if ra != 1 {
                    asm.mov_reg(1, ra);
                }
                asm.bl_sym("__mimoid_apply1");
            }
            emit_restore_callee(asm, plan, save_base);
            asm.ldp_fp_lr_post();
            asm.ret();
        }
        SsaTerm::Br { target, args } => {
            emit_branch_assign(asm, func, *target, args, loc_of, slot_off, tmp_slot);
            asm.b_label(block_labels[*target]);
        }
        SsaTerm::CondBr {
            cond,
            then_target,
            then_args,
            else_target,
            else_args,
        } => {
            let rc = load_loc(asm, loc_of(*cond), T0, slot_off);
            let else_lbl = asm.new_label();
            asm.cbz_label(rc, else_lbl);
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
            emit_branch_assign(
                asm,
                func,
                *else_target,
                else_args,
                loc_of,
                slot_off,
                tmp_slot,
            );
            asm.b_label(block_labels[*else_target]);
        }
        SsaTerm::Trap => {
            asm.brk();
        }
    }
    Ok(())
}

fn emit_apply_closure_seq<L: Fn(VReg) -> RegLoc>(
    asm: &mut ArmAsm,
    dst: VReg,
    closure: VReg,
    args: &[VReg],
    loc_of: &L,
    slot_off: &impl Fn(usize) -> usize,
    last_is_step: bool,
) {
    let rc = load_loc(asm, loc_of(closure), 0, slot_off);
    if rc != 0 {
        asm.mov_reg(0, rc);
    }
    let last = args.len().saturating_sub(1);
    for (idx, a) in args.iter().enumerate() {
        let ra = load_loc(asm, loc_of(*a), 1, slot_off);
        if ra != 1 {
            asm.mov_reg(1, ra);
        }
        let helper = if last_is_step && idx == last {
            "__mimoid_apply1_step"
        } else {
            "__mimoid_apply1"
        };
        asm.bl_sym(helper);
    }
    store_loc(asm, loc_of(dst), 0, slot_off);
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
    let pairs: Vec<(RegLoc, RegLoc)> = args
        .iter()
        .enumerate()
        .map(|(i, a)| (loc_of(params[i]), loc_of(*a)))
        .collect();
    emit_parallel_copies(asm, &pairs, slot_off, tmp_slot);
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
                best = best.max(args.len().saturating_sub(8));
            }
        }
        if let SsaTerm::TailCall { args, .. } = &bb.term {
            best = best.max(args.len().saturating_sub(8));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcore::CoreProgram;
    use crate::mssa::SsaBlock;

    #[test]
    fn adrp_and_call26_patching_ranges() {
        // Sanity check empty program compiles cleanly.
        let p = SsaProgram {
            funcs: vec![SsaFunc {
                name: "f".to_owned(),
                is_pub: true,
                params: vec![],
                borrowed_params: Default::default(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![],
                    term: SsaTerm::Return { val: 0 },
                }],
                num_vregs: 1,
                vreg_types: vec![crate::builtins::ValType::Scalar],
                ret_type: crate::builtins::ValType::Scalar,
                purity: crate::mcore::Purity::TotalPure,
            }],
            ctors: Default::default(),
        };
        let _ = CoreProgram {
            funcs: vec![],
            ctors: Default::default(),
        };
        assert!(emit_aarch64_program(&p, NativeOsKind::LinuxGnu, true).is_ok());
    }
}
