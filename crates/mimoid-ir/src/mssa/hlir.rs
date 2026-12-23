use super::*;

/// High-level typed SSA instruction set excluding RC, boxing, tagged-imm, and trampoline ops (root ADR 0149).
#[derive(Debug, Clone)]
pub enum HlirInst {
    ConstInt {
        dst: VReg,
        val: i64,
    },
    ConstBool {
        dst: VReg,
        val: bool,
    },
    ConstStr {
        dst: VReg,
        text: String,
    },
    HostOpaqueLit {
        dst: VReg,
        type_tag: String,
        handle: u64,
    },
    BigIntLit {
        dst: VReg,
        neg: bool,
        words: Vec<u64>,
    },
    ConstFloat {
        dst: VReg,
        bits: u64,
    },
    UnOp {
        dst: VReg,
        op: PrimOp,
        arg: VReg,
    },
    BinOp {
        dst: VReg,
        op: PrimOp,
        lhs: VReg,
        rhs: VReg,
    },
    TriOp {
        dst: VReg,
        op: PrimOp,
        arg0: VReg,
        arg1: VReg,
        arg2: VReg,
    },
    BytesCopy {
        dst: VReg,
        dst_bytes: VReg,
        dst_off: VReg,
        src_bytes: VReg,
        src_off: VReg,
        len: VReg,
    },
    BytesFill {
        dst: VReg,
        dst_bytes: VReg,
        off: VReg,
        len: VReg,
        byte_val: VReg,
    },
    Select {
        dst: VReg,
        cond: VReg,
        then_val: VReg,
        else_val: VReg,
    },
    AllocCon {
        dst: VReg,
        tag: u32,
        fields: Vec<VReg>,
    },
    LoadTag {
        dst: VReg,
        src: VReg,
    },
    LoadField {
        dst: VReg,
        src: VReg,
        index: usize,
    },
    StoreField {
        obj: VReg,
        byte_offset: usize,
        val: VReg,
    },
    AllocThunk {
        dst: VReg,
        func: String,
        captures: Vec<VReg>,
        result_traced: bool,
    },
    Force {
        dst: VReg,
        src: VReg,
    },
    ExcThrow {
        val: VReg,
    },
    ExcCheck {
        dst: VReg,
    },
    ExcTake {
        dst: VReg,
    },
    Call {
        dst: VReg,
        func: String,
        args: Vec<VReg>,
    },
    MakeClosure {
        dst: VReg,
        func: String,
        captures: Vec<VReg>,
    },
    ApplyClosure {
        dst: VReg,
        closure: VReg,
        args: Vec<VReg>,
    },
    Builtin {
        dst: VReg,
        name: String,
        args: Vec<VReg>,
    },
    HostCall {
        dst: VReg,
        eff: Option<String>,
        op: String,
        import_module: Option<String>,
        import_name: Option<String>,
        args: Vec<VReg>,
        arg_types: Vec<ValType>,
        ret_type: ValType,
        purity: Purity,
        metered: bool,
    },
    Copy {
        dst: VReg,
        src: VReg,
    },
    SimdSplat {
        dst: VReg,
        width: SimdWidth,
        elem: SimdElem,
        scalar: VReg,
    },
    SimdIota {
        dst: VReg,
        width: SimdWidth,
        elem: SimdElem,
    },
    SimdLoad {
        dst: VReg,
        width: SimdWidth,
        elem: SimdElem,
        base_ptr: VReg,
        index: VReg,
        header_bytes: u32,
    },
    SimdStore {
        width: SimdWidth,
        elem: SimdElem,
        base_ptr: VReg,
        index: VReg,
        header_bytes: u32,
        val: VReg,
    },
    SimdBinOp {
        dst: VReg,
        width: SimdWidth,
        elem: SimdElem,
        op: SimdBinOpKind,
        lhs: VReg,
        rhs: VReg,
    },
    SimdReduce {
        dst: VReg,
        width: SimdWidth,
        elem: SimdElem,
        op: SimdReduceKind,
        vec: VReg,
    },
    SimdExtractLane {
        dst: VReg,
        elem: SimdElem,
        vec: VReg,
        lane: u8,
    },
}

#[derive(Debug, Clone)]
pub struct HlirBlock {
    pub id: BlockId,
    pub params: Vec<VReg>,
    pub insts: Vec<HlirInst>,
    pub term: SsaTerm,
}

#[derive(Debug, Clone)]
pub struct HlirFunc {
    pub name: String,
    pub is_pub: bool,
    pub params: Vec<VReg>,
    pub borrowed_params: BTreeSet<usize>,
    pub unique_params: BTreeSet<usize>,
    pub blocks: Vec<HlirBlock>,
    pub num_vregs: usize,
    pub vreg_types: Vec<ValType>,
    pub ret_type: ValType,
    pub purity: Purity,
}

#[derive(Debug, Clone)]
pub struct HlirProgram {
    pub funcs: Vec<HlirFunc>,
    pub ctors: BTreeMap<String, CtorInfo>,
    pub host_effects: Vec<CoreHostEffect>,
    pub reachable_ctors: Option<BTreeSet<String>>,
}

/// Type-inference and closed-constructor layout summary handed from HLIR to LLIR (root ADR 0149).
#[derive(Debug, Clone)]
pub struct HlirTypeAnalysis {
    pub ctor_layouts: Vec<CtorFieldLayoutMap>,
    pub closed_ctor_analysis_runs: usize,
}

/// Returns `true` when `inst` belongs to the high-level HLIR instruction subset (root ADR 0149 I1).
#[must_use]
pub const fn is_hlir_inst(inst: &SsaInst) -> bool {
    !matches!(
        inst,
        SsaInst::Dup { .. }
            | SsaInst::Drop { .. }
            | SsaInst::DropReuse { .. }
            | SsaInst::AllocReuse { .. }
            | SsaInst::BoxInt { .. }
            | SsaInst::BoxF64 { .. }
            | SsaInst::UnboxInt { .. }
            | SsaInst::UnboxF64 { .. }
            | SsaInst::DecodeBits { .. }
            | SsaInst::ConstTaggedInt { .. }
            | SsaInst::TagImm63 { .. }
            | SsaInst::UntagImm63 { .. }
            | SsaInst::MakeBounceClosure { .. }
            | SsaInst::ClosureFlags { .. }
            | SsaInst::ApplyClosureStep { .. }
            | SsaInst::ApplyBounce { .. }
            | SsaInst::MakeImmortal { .. }
            | SsaInst::MakeCyclic { .. }
    )
}

/// Verifies that no block in `program` contains LLIR-only RC, boxing, tagged-imm, or trampoline ops.
pub fn verify_hlir_boundary(program: &SsaProgram) -> Result<(), String> {
    for func in &program.funcs {
        for bb in &func.blocks {
            for inst in &bb.insts {
                if !is_hlir_inst(inst) {
                    return Err(format!(
                        "{} bb{}: LLIR-only instruction crossed HLIR boundary: {inst:?}",
                        func.name, bb.id
                    ));
                }
            }
        }
    }
    Ok(())
}
