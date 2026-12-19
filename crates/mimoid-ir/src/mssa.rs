mod cfg;
mod dce;
pub use cfg::compact_cfg;

use crate::TailCallMode;
use crate::TargetTriple;
use crate::builtins::{CtorInfo, ValType};
use crate::mcore::{
    CoreExpr, CoreFunc, CoreHostEffect, CoreProgram, LowerError, OptimizationStats, PrimOp, Purity,
};
use crate::profiler::{PassTimingUs, measure_slot_us};
use crate::sym::{BitSet, SymTable};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub type BlockId = usize;
pub type VReg = usize;

pub const TAG_TRAMP_DONE: u32 = 0x5452_444E;
pub const TAG_TRAMP_MORE: u32 = 0x5452_4D52;
pub const TAG_HOST_OPAQUE: u32 = 0x484F_5051; // "HOPQ"
pub const TAG_BIGINT: u32 = 0x4249_4E54; // "BINT"
pub const TAG_BOXED_I64: u32 = 0x4249_3634; // "BI64"
pub const TAG_BOXED_F64: u32 = 0x4246_3634; // "BF64"
pub const TAG_THUNK: u32 = 0x5448_4E4B; // "THNK"
pub const TAG_MUTREF: u32 = 0x4D52_4546; // "MREF"
pub const TAG_MUTARRAY: u32 = 0x4D41_5252; // "MARR"
pub const TAG_BYTEARRAY: u32 = 0x4241_5252; // "BARR"
pub const THUNK_STATE_UNFORCED: u32 = 0;
pub const THUNK_STATE_EVALUATING: u32 = 1;
pub const THUNK_STATE_BLACKHOLE: u32 = THUNK_STATE_EVALUATING;
pub const THUNK_STATE_EVALUATED: u32 = 2;

/// Compile-time and runtime concurrency mode (ADR 0095).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConcurrencyMode {
    #[default]
    SingleThread,
    MultiThread,
}

#[derive(Debug, Clone)]
pub struct SsaProgram {
    pub funcs: Vec<SsaFunc>,
    pub ctors: BTreeMap<String, CtorInfo>,
    pub host_effects: Vec<CoreHostEffect>,
    pub reachable_ctors: Option<BTreeSet<String>>,
}

#[derive(Debug, Clone)]
pub struct SsaFunc {
    pub name: String,
    pub is_pub: bool,
    pub params: Vec<VReg>,
    pub borrowed_params: BTreeSet<usize>,
    pub unique_params: BTreeSet<usize>,
    pub returns_bounce: bool,
    pub step_func: Option<String>,
    pub blocks: Vec<SsaBlock>,
    pub num_vregs: usize,
    pub vreg_types: Vec<ValType>,
    pub ret_type: ValType,
    pub purity: Purity,
}

/// Summary computed by the unified ownership and borrowing analysis (root ADR 0146).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnershipSummary {
    /// Parameter positions callers may pass without transferring ownership.
    pub borrowed_params: BTreeSet<usize>,
    /// Parameter positions guaranteed to have RC == 1 (uniquely owned) on entry.
    pub unique_params: BTreeSet<usize>,
    /// Parameter positions consumed (e.g. reused or forwarded to non-expanded `TailCall`).
    pub consumed_params: BTreeSet<usize>,
}

/// Metadata required to validate `DropReuse` safety and emit compensating RC ops (root ADR 0146).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReuseSiteInfo {
    pub drop_reuse_bb: BlockId,
    pub drop_reuse_inst: usize,
    pub scrut_reg: VReg,
    /// Parent constructor cell `VReg` when `scrut_reg` comes from `LoadField`.
    pub parent_scrut: Option<VReg>,
    /// `LoadField` `VReg`s moved from `scrut_reg` that need `Dup` on the `rc > 1` fallback path.
    pub fallback_dup_fields: Vec<VReg>,
    /// Unused RC-managed `LoadField` `VReg`s dropped on the `rc == 1` reuse path before `AllocReuse`.
    pub unused_rc_fields: Vec<VReg>,
    /// Whether forward uniqueness analysis statically proved `rc == 1` at this site.
    pub guaranteed_unique: bool,
}

#[derive(Debug, Clone)]
pub struct SsaBlock {
    pub id: BlockId,
    pub params: Vec<VReg>,
    pub insts: Vec<SsaInst>,
    pub term: SsaTerm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdWidth {
    W128,
    W256,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdElem {
    I8,
    I32,
    I64,
    F64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdBinOpKind {
    Add,
    Sub,
    Mul,
    BitAnd,
    BitOr,
    BitXor,
    FAdd,
    FSub,
    FMul,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdReduceKind {
    Add,
    BitAnd,
    BitOr,
    BitXor,
}

#[derive(Debug, Clone)]
pub enum SsaInst {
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
    BinOp {
        dst: VReg,
        op: PrimOp,
        lhs: VReg,
        rhs: VReg,
    },
    UnOp {
        dst: VReg,
        op: PrimOp,
        arg: VReg,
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
        is_local: bool,
    },
    DropReuse {
        dst_token: VReg,
        src: VReg,
        arity: usize,
    },
    AllocReuse {
        dst: VReg,
        token: VReg,
        tag: u32,
        fields: Vec<VReg>,
        guaranteed_unique: bool,
    },
    Dup {
        src: VReg,
    },
    Drop {
        src: VReg,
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
    MakeImmortal {
        obj: VReg,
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
    MakeBounceClosure {
        dst: VReg,
        func: String,
        captures: Vec<VReg>,
    },
    ClosureFlags {
        dst: VReg,
        closure: VReg,
    },
    ApplyClosure {
        dst: VReg,
        closure: VReg,
        args: Vec<VReg>,
    },
    ApplyClosureStep {
        dst: VReg,
        closure: VReg,
        args: Vec<VReg>,
    },
    ApplyBounce {
        dst: VReg,
        bounce: VReg,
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
    BoxInt {
        dst: VReg,
        src: VReg,
    },
    BoxF64 {
        dst: VReg,
        src: VReg,
    },
    UnboxInt {
        dst: VReg,
        src: VReg,
    },
    UnboxF64 {
        dst: VReg,
        src: VReg,
    },
    DecodeBits {
        dst: VReg,
        src: VReg,
    },
    ConstTaggedInt {
        dst: VReg,
        raw_bits: i64,
    },
    TagImm63 {
        dst: VReg,
        src: VReg,
    },
    UntagImm63 {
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
pub enum SsaTerm {
    Br {
        target: BlockId,
        args: Vec<VReg>,
    },
    CondBr {
        cond: VReg,
        then_target: BlockId,
        then_args: Vec<VReg>,
        else_target: BlockId,
        else_args: Vec<VReg>,
    },
    TailCall {
        func: String,
        args: Vec<VReg>,
    },
    TailApplyClosure {
        closure: VReg,
        args: Vec<VReg>,
    },
    Return {
        val: VReg,
    },
    Trap,
}

/// Low-level representation SSA aliases (root ADR 0149).
pub type LlirProgram = SsaProgram;
pub type LlirFunc = SsaFunc;
pub type LlirBlock = SsaBlock;
pub type LlirInst = SsaInst;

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

impl fmt::Display for SsaProgram {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for func in &self.funcs {
            let params: Vec<String> = func.params.iter().map(|r| format!("v{r}")).collect();
            let vtypes: Vec<String> = func
                .vreg_types
                .iter()
                .enumerate()
                .map(|(i, t)| format!("v{i}:{t:?}"))
                .collect();
            writeln!(
                f,
                "ssa fn {}({}) -> {:?} [{}] {{",
                func.name,
                params.join(", "),
                func.ret_type,
                vtypes.join(", ")
            )?;
            for bb in &func.blocks {
                let bparams: Vec<String> = bb.params.iter().map(|r| format!("v{r}")).collect();
                writeln!(f, "  bb{}({}):", bb.id, bparams.join(", "))?;
                for inst in &bb.insts {
                    writeln!(f, "    {inst:?}")?;
                }
                writeln!(f, "    {:?}", bb.term)?;
            }
            writeln!(f, "}}")?;
        }
        Ok(())
    }
}

pub fn lower_to_ssa(
    core: &CoreProgram,
    optimize: bool,
    stats: &mut OptimizationStats,
) -> Result<SsaProgram, LowerError> {
    let mut ssa = lower_to_ssa_profiled(core, optimize, stats, None)?;
    if optimize {
        analyze_local_allocs(&mut ssa, stats);
    }
    Ok(ssa)
}

struct SsaFuncEnv {
    syms: SymTable,
    arities: Vec<usize>,
    purities: Vec<Purity>,
    zero_arity: BitSet,
    small_int: BitSet,
}

impl SsaFuncEnv {
    fn with_capacity(cap: usize) -> Self {
        Self {
            syms: SymTable::with_capacity(cap),
            arities: Vec::with_capacity(cap),
            purities: Vec::with_capacity(cap),
            zero_arity: BitSet::with_bits(cap),
            small_int: BitSet::with_bits(cap),
        }
    }

    fn register(&mut self, func: &CoreFunc, mark_zero_arity: bool) {
        let id = self.syms.intern(&func.name);
        let idx = id.as_usize();
        if idx >= self.arities.len() {
            self.arities.resize(idx + 1, 0);
            self.purities.resize(idx + 1, Purity::PartialPure);
        }
        self.arities[idx] = func.params.len();
        self.purities[idx] = func.purity;
        if func.ret_type == ValType::SmallInt {
            self.small_int.insert(idx);
        }
        if mark_zero_arity && func.params.is_empty() {
            self.zero_arity.insert(idx);
        }
    }

    #[inline]
    fn arity(&self, name: &str) -> Option<usize> {
        self.syms.get(name).map(|id| self.arities[id.as_usize()])
    }

    #[inline]
    fn purity(&self, name: &str) -> Option<Purity> {
        self.syms.get(name).map(|id| self.purities[id.as_usize()])
    }

    #[inline]
    fn is_zero_arity(&self, name: &str) -> bool {
        self.syms
            .get(name)
            .is_some_and(|id| self.zero_arity.contains(id.as_usize()))
    }

    #[inline]
    fn is_small_int(&self, name: &str) -> bool {
        self.syms
            .get(name)
            .is_some_and(|id| self.small_int.contains(id.as_usize()))
    }
}

/// Lowers a `CoreProgram` to `SsaProgram`, optionally recording per-subpass timings when `timings` is `Some`.
pub fn lower_to_ssa_profiled(
    core: &CoreProgram,
    optimize: bool,
    stats: &mut OptimizationStats,
    timings: Option<&mut PassTimingUs>,
) -> Result<SsaProgram, LowerError> {
    lower_to_ssa_profiled_with_worklist(core, optimize, stats, timings, false)
}

pub(crate) fn lower_to_ssa_profiled_with_worklist(
    core: &CoreProgram,
    optimize: bool,
    stats: &mut OptimizationStats,
    timings: Option<&mut PassTimingUs>,
    worklist_dce: bool,
) -> Result<SsaProgram, LowerError> {
    lower_to_ssa_profiled_with_worklist_and_simd(core, optimize, stats, timings, worklist_dce, None)
}

pub fn lower_to_ssa_profiled_with_worklist_and_simd(
    core: &CoreProgram,
    optimize: bool,
    stats: &mut OptimizationStats,
    mut timings: Option<&mut PassTimingUs>,
    worklist_dce: bool,
    simd_width: Option<SimdWidth>,
) -> Result<SsaProgram, LowerError> {
    let core_cow = break_cyclic_closure_letrecs(core);
    let core = core_cow.as_ref();
    let mut env = SsaFuncEnv::with_capacity(core.funcs.len());
    let mut existing_fn_names = SymTable::with_capacity(core.funcs.len());
    for f in &core.funcs {
        env.register(f, true);
        existing_fn_names.intern(&f.name);
    }

    let exc_analysis = analyze_exceptions(core);
    let mut lifted_thunks: Vec<LiftedThunk> = Vec::new();
    let mut thunk_counter: usize = 0;
    let mut ssa_funcs = Vec::with_capacity(core.funcs.len());
    let mut alloc_ctor_fields: BTreeMap<(String, VReg), Vec<ValType>> = BTreeMap::new();
    for func in &core.funcs {
        let is_reachable = exc_analysis.is_func_reachable(&func.name);
        let in_checked_context = exc_analysis.any_reachable_throw && is_reachable;
        let (mut ssa, mut ctor_fields) = measure_slot_us(
            timings.as_deref_mut().map(|t| &mut t.ssa_lower_func_us),
            || {
                lower_func(
                    func,
                    &[],
                    &[],
                    &core.ctors,
                    &core.host_effects,
                    &env,
                    &exc_analysis,
                    is_reachable,
                    in_checked_context,
                    &mut lifted_thunks,
                    &mut thunk_counter,
                    &mut existing_fn_names,
                    stats,
                )
            },
        )?;
        if optimize {
            optimize_ssa_func(
                &mut ssa,
                &env,
                &mut ctor_fields,
                stats,
                timings.as_deref_mut(),
                worklist_dce,
                simd_width,
            );
        }
        for (v, fts) in ctor_fields {
            alloc_ctor_fields.insert((ssa.name.clone(), v), fts);
        }
        ssa_funcs.push(ssa);
    }
    let mut idx = 0usize;
    while idx < lifted_thunks.len() {
        let lifted = lifted_thunks[idx].clone();
        idx += 1;
        env.register(&lifted.func, false);
        let (mut ssa, mut ctor_fields) = measure_slot_us(
            timings.as_deref_mut().map(|t| &mut t.ssa_lower_func_us),
            || {
                lower_func(
                    &lifted.func,
                    &lifted.captures,
                    &lifted.cap_exc_facts,
                    &core.ctors,
                    &core.host_effects,
                    &env,
                    &exc_analysis,
                    lifted.parent_is_reachable,
                    lifted.parent_in_checked_context,
                    &mut lifted_thunks,
                    &mut thunk_counter,
                    &mut existing_fn_names,
                    stats,
                )
            },
        )?;
        if optimize {
            optimize_ssa_func(
                &mut ssa,
                &env,
                &mut ctor_fields,
                stats,
                timings.as_deref_mut(),
                worklist_dce,
                simd_width,
            );
        }
        for (v, fts) in ctor_fields {
            alloc_ctor_fields.insert((ssa.name.clone(), v), fts);
        }
        ssa_funcs.push(ssa);
    }
    let mut program = SsaProgram {
        funcs: ssa_funcs,
        ctors: core.ctors.clone(),
        host_effects: core.host_effects.clone(),
        reachable_ctors: Some(crate::mcore::collect_reachable_ctors(core)),
    };
    cleanup_dead_exc_checks(&mut program);
    if optimize && worklist_dce {
        measure_slot_us(
            timings.as_deref_mut().map(|t| &mut t.compact_cfg_us),
            || {
                compact_cfg(&mut program);
            },
        );
    }
    let type_analysis = measure_slot_us(
        timings.as_deref_mut().map(|t| &mut t.infer_vreg_types_us),
        || {
            let analysis = infer_vreg_types_with_analysis(&mut program, &alloc_ctor_fields, stats);
            insert_uniform_boxing_with_layouts(
                &mut program,
                &alloc_ctor_fields,
                &analysis.ctor_layouts,
                stats,
            );
            analysis
        },
    );
    debug_assert_eq!(type_analysis.closed_ctor_analysis_runs, 1);
    let ownership = measure_slot_us(
        timings.as_deref_mut().map(|t| &mut t.insert_shared_dups_us),
        || analyze_ownership_and_borrowing(&mut program),
    );
    let reuse_plans = measure_slot_us(
        if optimize {
            timings.map(|t| &mut t.analyze_uniqueness_us)
        } else {
            None
        },
        || plan_reuse_and_uniqueness(&mut program, &ownership, optimize, stats),
    );
    insert_perceus_rc(&mut program, &ownership, reuse_plans, stats);
    debug_assert!(
        verify_uniform_representation(&program).is_ok(),
        "ADR 0053/0067 mSSA verification failed after boxing: {:?}",
        verify_uniform_representation(&program)
    );
    Ok(program)
}

fn optimize_ssa_func(
    ssa: &mut SsaFunc,
    env: &SsaFuncEnv,
    ctor_fields: &mut BTreeMap<VReg, Vec<ValType>>,
    stats: &mut OptimizationStats,
    mut timings: Option<&mut PassTimingUs>,
    worklist_dce: bool,
    simd_width: Option<SimdWidth>,
) {
    measure_slot_us(
        timings.as_deref_mut().map(|t| &mut t.compact_cfg_us),
        || {
            if worklist_dce {
                cfg::compact_func(ssa);
            }
        },
    );
    measure_slot_us(
        timings
            .as_deref_mut()
            .map(|t| &mut t.if_convert_diamonds_us),
        || if_convert_diamonds(ssa, stats),
    );
    measure_slot_us(timings.as_deref_mut().map(|t| &mut t.licm_ssa_us), || {
        licm_ssa(ssa, stats);
    });
    measure_slot_us(timings.as_deref_mut().map(|t| &mut t.cse_ssa_us), || {
        cse_ssa_impl(ssa, PuritySource::Env(env), stats);
        reassociate_int_ops_impl(ssa, SmallIntSource::Env(env), stats);
        cse_ssa_impl(ssa, PuritySource::Env(env), stats);
        prune_loop_block_args_and_dce(ssa, ctor_fields, worklist_dce);
    });
    if let Some(width) = simd_width {
        measure_slot_us(
            timings
                .as_deref_mut()
                .map(|t| &mut t.vectorize_loops_ssa_us),
            || vectorize_loops_ssa(ssa, width, stats),
        );
        measure_slot_us(timings.map(|t| &mut t.cse_ssa_us), || {
            prune_loop_block_args_and_dce(ssa, ctor_fields, worklist_dce);
        });
    }
}

/// Interprocedural `may_throw` and `TryCatch` reachability analysis result (root ADR 0147).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExceptionAnalysis {
    /// Function name -> whether calling this function may exit with an uncaught exception.
    pub func_may_throw: BTreeMap<String, bool>,
    /// Function name -> whether transitively reachable from the `body` of a reachable `TryCatch`.
    pub reachable_from_try_catch: BTreeSet<String>,
    /// Function name -> whether reachable from program entry points (`main`, `mimoid_entry`, `is_pub`).
    pub reachable_from_entry: BTreeSet<String>,
    /// Whether any reachable function contains a `Throw` or a conservatively throwing host/builtin call.
    pub any_reachable_throw: bool,
}

impl ExceptionAnalysis {
    #[inline]
    fn is_func_reachable(&self, name: &str) -> bool {
        self.reachable_from_entry.contains(name) || self.reachable_from_try_catch.contains(name)
    }

    #[inline]
    fn func_may_throw(&self, name: &str) -> bool {
        if !self.any_reachable_throw {
            return false;
        }
        self.func_may_throw.get(name).copied().unwrap_or(true)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct LocalExcFact {
    force_non_throwing: bool,
    whnf: bool,
    closure_target: Option<String>,
}

impl LocalExcFact {
    const fn unknown() -> Self {
        Self {
            force_non_throwing: false,
            whnf: false,
            closure_target: None,
        }
    }

    const fn whnf() -> Self {
        Self {
            force_non_throwing: true,
            whnf: true,
            closure_target: None,
        }
    }

    fn closure(func: String) -> Self {
        Self {
            force_non_throwing: true,
            whnf: true,
            closure_target: Some(func),
        }
    }

    fn non_throwing_thunk(closure_target: Option<String>) -> Self {
        let is_closure = closure_target.is_some();
        Self {
            force_non_throwing: true,
            whnf: is_closure,
            closure_target,
        }
    }

    fn merge(&self, other: &Self) -> Self {
        Self {
            force_non_throwing: self.force_non_throwing && other.force_non_throwing,
            whnf: self.whnf && other.whnf,
            closure_target: if self.closure_target == other.closure_target {
                self.closure_target.clone()
            } else {
                None
            },
        }
    }
}

#[derive(Clone)]
struct LiftedThunk {
    func: CoreFunc,
    captures: Vec<(String, ValType)>,
    cap_exc_facts: Vec<LocalExcFact>,
    parent_is_reachable: bool,
    parent_in_checked_context: bool,
}

struct FuncBuilder<'a> {
    func_name: &'a str,
    ctors: &'a BTreeMap<String, CtorInfo>,
    host_effects: &'a [CoreHostEffect],
    fn_env: &'a SsaFuncEnv,
    exc_analysis: &'a ExceptionAnalysis,
    is_reachable_func: bool,
    in_checked_context: bool,
    catch_stack: Vec<BlockId>,
    next_vreg: usize,
    seed_vreg_types: Vec<Option<ValType>>,
    vreg_exc_facts: Vec<LocalExcFact>,
    blocks: Vec<SsaBlock>,
    cur_bb: BlockId,
    loop_header: Option<BlockId>,
    joins: BTreeMap<String, BlockId>,
    forced_from: BTreeMap<VReg, VReg>,
    field_from: BTreeMap<VReg, VReg>,
    alloc_ctor_fields: BTreeMap<VReg, Vec<ValType>>,
    lifted_thunks: &'a mut Vec<LiftedThunk>,
    thunk_counter: &'a mut usize,
    existing_fn_names: &'a mut SymTable,
    stats: &'a mut OptimizationStats,
}

impl<'a> FuncBuilder<'a> {
    fn fresh_vreg(&mut self) -> VReg {
        let r = self.next_vreg;
        self.next_vreg += 1;
        self.seed_vreg_types.push(None);
        self.vreg_exc_facts.push(LocalExcFact::unknown());
        r
    }

    fn set_seed_type(&mut self, reg: VReg, ty: ValType) {
        if reg >= self.seed_vreg_types.len() {
            self.seed_vreg_types.resize(reg + 1, None);
        }
        self.seed_vreg_types[reg] = Some(ty);
    }

    fn set_exc_fact(&mut self, reg: VReg, fact: LocalExcFact) {
        if reg >= self.vreg_exc_facts.len() {
            self.vreg_exc_facts.resize(reg + 1, LocalExcFact::unknown());
        }
        self.vreg_exc_facts[reg] = fact;
    }

    #[inline]
    fn exc_fact(&self, reg: VReg) -> &LocalExcFact {
        static UNKNOWN: LocalExcFact = LocalExcFact::unknown();
        self.vreg_exc_facts.get(reg).unwrap_or(&UNKNOWN)
    }

    #[inline]
    fn exc_should_check_func(&self, func: &str) -> bool {
        self.in_checked_context && self.exc_analysis.func_may_throw(func)
    }

    #[inline]
    fn exc_force_may_throw(&self, src: VReg) -> bool {
        self.in_checked_context && !self.exc_fact(src).force_non_throwing
    }

    #[inline]
    fn exc_call_closure_may_throw(&self, closure: VReg) -> bool {
        if !self.in_checked_context {
            return false;
        }
        match self.exc_fact(closure).closure_target.as_deref() {
            Some(target) => self.exc_analysis.func_may_throw(target),
            None => true,
        }
    }

    fn exc_expr_may_throw(&self, expr: &CoreExpr, env: &BTreeMap<String, VReg>) -> bool {
        if !self.in_checked_context {
            return false;
        }
        let mut locals: BTreeMap<&str, LocalExcFact> = env
            .iter()
            .map(|(k, &r)| (k.as_str(), self.exc_fact(r).clone()))
            .collect();
        eval_expr_exc_fact(
            expr,
            &self.exc_analysis.func_may_throw,
            &self.fn_env.syms,
            &self.fn_env.zero_arity,
            true,
            &mut locals,
        )
        .0
    }

    fn exc_expr_may_throw_and_fact(
        &self,
        expr: &CoreExpr,
        env: &BTreeMap<String, VReg>,
    ) -> (bool, LocalExcFact) {
        if !self.in_checked_context {
            return (false, LocalExcFact::unknown());
        }
        let mut locals: BTreeMap<&str, LocalExcFact> = env
            .iter()
            .map(|(k, &r)| (k.as_str(), self.exc_fact(r).clone()))
            .collect();
        eval_expr_exc_fact(
            expr,
            &self.exc_analysis.func_may_throw,
            &self.fn_env.syms,
            &self.fn_env.zero_arity,
            true,
            &mut locals,
        )
    }

    fn new_block(&mut self, params: Vec<VReg>) -> BlockId {
        let id = self.blocks.len();
        self.blocks.push(SsaBlock {
            id,
            params,
            insts: Vec::new(),
            term: SsaTerm::Trap,
        });
        id
    }

    fn emit(&mut self, inst: SsaInst) {
        self.blocks[self.cur_bb].insts.push(inst);
    }

    fn set_term(&mut self, term: SsaTerm) {
        self.blocks[self.cur_bb].term = term;
    }
}

#[allow(clippy::too_many_arguments)]
fn lower_func(
    func: &CoreFunc,
    thunk_captures: &[(String, ValType)],
    cap_exc_facts: &[LocalExcFact],
    ctors: &BTreeMap<String, CtorInfo>,
    host_effects: &[CoreHostEffect],
    fn_env: &SsaFuncEnv,
    exc_analysis: &ExceptionAnalysis,
    is_reachable_func: bool,
    in_checked_context: bool,
    lifted_thunks: &mut Vec<LiftedThunk>,
    thunk_counter: &mut usize,
    existing_fn_names: &mut SymTable,
    stats: &mut OptimizationStats,
) -> Result<(SsaFunc, BTreeMap<VReg, Vec<ValType>>), LowerError> {
    let has_self_tail = contains_self_tail_call(&func.body, &func.name, func.params.len());
    let mut builder = FuncBuilder {
        func_name: &func.name,
        ctors,
        host_effects,
        fn_env,
        exc_analysis,
        is_reachable_func,
        in_checked_context,
        catch_stack: Vec::new(),
        next_vreg: 0,
        seed_vreg_types: Vec::new(),
        vreg_exc_facts: Vec::new(),
        blocks: Vec::new(),
        cur_bb: 0,
        loop_header: None,
        joins: BTreeMap::new(),
        forced_from: BTreeMap::new(),
        field_from: BTreeMap::new(),
        alloc_ctor_fields: BTreeMap::new(),
        lifted_thunks,
        thunk_counter,
        existing_fn_names,
        stats,
    };

    let mut params = Vec::with_capacity(func.params.len());
    let mut env = BTreeMap::new();
    for (idx, p) in func.params.iter().enumerate() {
        let r = builder.fresh_vreg();
        let pty = func
            .param_types
            .get(idx)
            .copied()
            .unwrap_or(ValType::Unknown);
        builder.set_seed_type(r, pty);
        params.push(r);
        env.insert(p.clone(), r);
    }

    let entry = builder.new_block(Vec::new());
    builder.cur_bb = entry;

    if !thunk_captures.is_empty() {
        let self_reg = params[0];
        for (i, (cname, cty)) in thunk_captures.iter().enumerate() {
            let cr = builder.fresh_vreg();
            builder.set_seed_type(cr, *cty);
            if let Some(fact) = cap_exc_facts.get(i) {
                builder.set_exc_fact(cr, fact.clone());
            }
            builder.emit(SsaInst::LoadField {
                dst: cr,
                src: self_reg,
                index: i + 1,
            });
            env.insert(cname.clone(), cr);
        }
    }

    if has_self_tail {
        let mut loop_params = Vec::with_capacity(func.params.len());
        let mut loop_env = BTreeMap::new();
        for (idx, p) in func.params.iter().enumerate() {
            let lr = builder.fresh_vreg();
            let pty = func
                .param_types
                .get(idx)
                .copied()
                .unwrap_or(ValType::Unknown);
            builder.set_seed_type(lr, pty);
            loop_params.push(lr);
            loop_env.insert(p.clone(), lr);
        }
        let header = builder.new_block(loop_params);
        builder.set_term(SsaTerm::Br {
            target: header,
            args: params.clone(),
        });
        builder.cur_bb = header;
        builder.loop_header = Some(header);
        builder.stats.loops_lowered += 1;
        lower_tail_expr(&mut builder, &func.body, &loop_env, None)?;
    } else {
        lower_tail_expr(&mut builder, &func.body, &env, None)?;
    }

    let mut borrowed_params = BTreeSet::new();
    for (idx, &r) in params.iter().enumerate() {
        if !is_vreg_reused(&builder.blocks, r) {
            borrowed_params.insert(idx);
        }
    }

    let mut vreg_types = vec![ValType::Unknown; builder.next_vreg];
    for (idx, seed) in builder.seed_vreg_types.into_iter().enumerate() {
        if let Some(ty) = seed
            && idx < vreg_types.len()
        {
            vreg_types[idx] = ty;
        }
    }

    Ok((
        SsaFunc {
            name: func.name.clone(),
            is_pub: func.is_pub,
            params,
            borrowed_params,
            unique_params: func.unique_params.clone(),
            returns_bounce: false,
            step_func: None,
            blocks: builder.blocks,
            num_vregs: builder.next_vreg,
            vreg_types,
            ret_type: func.ret_type,
            purity: func.purity,
        },
        builder.alloc_ctor_fields,
    ))
}

fn is_vreg_reused(blocks: &[SsaBlock], reg: VReg) -> bool {
    let mut visited = BTreeSet::new();
    let mut worklist = vec![reg];
    while let Some(v) = worklist.pop() {
        if !visited.insert(v) {
            continue;
        }
        for b in blocks {
            for inst in &b.insts {
                match inst {
                    SsaInst::DropReuse { src, .. } if *src == v => return true,
                    SsaInst::AllocReuse {
                        token,
                        guaranteed_unique: true,
                        ..
                    } if *token == v => return true,
                    SsaInst::Copy { dst, src } if *src == v => worklist.push(*dst),
                    _ => {}
                }
            }
            let mut forward = |target: BlockId, args: &[VReg]| {
                if let Some(tb) = blocks.get(target) {
                    for (idx, &a) in args.iter().enumerate() {
                        if a == v
                            && let Some(&param) = tb.params.get(idx)
                        {
                            worklist.push(param);
                        }
                    }
                }
            };
            match &b.term {
                SsaTerm::Br { target, args } => forward(*target, args),
                SsaTerm::CondBr {
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                    ..
                } => {
                    forward(*then_target, then_args);
                    forward(*else_target, else_args);
                }
                _ => {}
            }
        }
    }
    false
}

/// Computes interprocedural `may_throw` and `TryCatch` reachability for a `CoreProgram` (root ADR 0147).
#[must_use]
pub fn analyze_exceptions(core: &CoreProgram) -> ExceptionAnalysis {
    if core.funcs.is_empty() {
        return ExceptionAnalysis::default();
    }

    let mut name_to_idx: BTreeMap<&str, usize> = BTreeMap::new();
    let mut syms = SymTable::with_capacity(core.funcs.len());
    let mut zero_arity = BitSet::with_bits(core.funcs.len());
    for (idx, f) in core.funcs.iter().enumerate() {
        name_to_idx.insert(f.name.as_str(), idx);
        let id = syms.intern(&f.name);
        if f.params.is_empty() {
            zero_arity.insert(id.as_usize());
        }
    }

    // 1. Entry roots (main / mimoid_entry / is_pub); if none exist, conservatively treat all funcs as roots.
    let mut reachable_entry = vec![false; core.funcs.len()];
    let mut queue = std::collections::VecDeque::new();
    for (idx, f) in core.funcs.iter().enumerate() {
        if f.is_pub || f.name == "main" || f.name == "mimoid_entry" {
            reachable_entry[idx] = true;
            queue.push_back(idx);
        }
    }
    if queue.is_empty() {
        for (idx, flag) in reachable_entry.iter_mut().enumerate() {
            *flag = true;
            queue.push_back(idx);
        }
    }

    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); core.funcs.len()];
    let mut seen_entry = vec![false; core.funcs.len()];
    for &idx in &queue {
        seen_entry[idx] = true;
    }
    while let Some(idx) = queue.pop_front() {
        let mut locals = BTreeSet::new();
        for p in &core.funcs[idx].params {
            locals.insert(p.as_str());
        }
        let mut refs = BTreeSet::new();
        collect_func_refs_for_exc(&core.funcs[idx].body, &name_to_idx, &mut locals, &mut refs);
        for target in refs {
            adj[idx].push(target);
            if !seen_entry[target] {
                seen_entry[target] = true;
                reachable_entry[target] = true;
                queue.push_back(target);
            }
        }
    }

    // 2. Check if any reachable function contains a direct throw source (Throw / Perform / BuiltinCall / unknown App).
    let mut any_reachable_throw = false;
    for (idx, f) in core.funcs.iter().enumerate() {
        if !reachable_entry[idx] {
            continue;
        }
        let mut locals = BTreeSet::new();
        for p in &f.params {
            locals.insert(p.as_str());
        }
        if has_direct_throw_source(&f.body, &name_to_idx, &mut locals) {
            any_reachable_throw = true;
            break;
        }
    }

    let reachable_from_entry: BTreeSet<String> = core
        .funcs
        .iter()
        .enumerate()
        .filter(|(idx, _)| reachable_entry[*idx])
        .map(|(_, f)| f.name.clone())
        .collect();

    if !any_reachable_throw {
        let func_may_throw = core.funcs.iter().map(|f| (f.name.clone(), false)).collect();
        return ExceptionAnalysis {
            func_may_throw,
            reachable_from_try_catch: BTreeSet::new(),
            reachable_from_entry,
            any_reachable_throw: false,
        };
    }

    // 3. Least fixed-point for func_may_throw (starting from false for every defined function).
    // Build reverse adjacency so worklist only re-evaluates callers whose callee flipped to true.
    let mut rev_adj: Vec<Vec<usize>> = vec![Vec::new(); core.funcs.len()];
    for (caller, callees) in adj.iter().enumerate() {
        for &callee in callees {
            rev_adj[callee].push(caller);
        }
    }

    let mut func_may_throw: BTreeMap<String, bool> =
        core.funcs.iter().map(|f| (f.name.clone(), false)).collect();
    let mut in_work = vec![false; core.funcs.len()];
    let mut work = std::collections::VecDeque::new();
    for (idx, &is_reach) in reachable_entry.iter().enumerate() {
        if is_reach {
            in_work[idx] = true;
            work.push_back(idx);
        }
    }
    while let Some(idx) = work.pop_front() {
        in_work[idx] = false;
        let f = &core.funcs[idx];
        let mut locals: BTreeMap<&str, LocalExcFact> = f
            .params
            .iter()
            .map(|p| (p.as_str(), LocalExcFact::unknown()))
            .collect();
        let (may_throw, _) = eval_expr_exc_fact(
            &f.body,
            &func_may_throw,
            &syms,
            &zero_arity,
            true,
            &mut locals,
        );
        if may_throw && !func_may_throw.get(&f.name).copied().unwrap_or(false) {
            func_may_throw.insert(f.name.clone(), true);
            for &caller in &rev_adj[idx] {
                if reachable_entry[caller] && !in_work[caller] {
                    in_work[caller] = true;
                    work.push_back(caller);
                }
            }
        }
    }

    // 4. Compute reachable_from_try_catch (seeded only from non-pruned TryCatch bodies in reachable funcs).
    let mut catch_reach = vec![false; core.funcs.len()];
    let mut catch_queue = std::collections::VecDeque::new();
    for (idx, f) in core.funcs.iter().enumerate() {
        if !reachable_entry[idx] {
            continue;
        }
        let mut locals: BTreeMap<&str, LocalExcFact> = f
            .params
            .iter()
            .map(|p| (p.as_str(), LocalExcFact::unknown()))
            .collect();
        let mut seeds = BTreeSet::new();
        collect_try_catch_seeds(
            &f.body,
            &name_to_idx,
            &func_may_throw,
            &syms,
            &zero_arity,
            &mut locals,
            &mut seeds,
        );
        for target in seeds {
            if !catch_reach[target] {
                catch_reach[target] = true;
                catch_queue.push_back(target);
            }
        }
    }
    while let Some(idx) = catch_queue.pop_front() {
        for &target in &adj[idx] {
            if !catch_reach[target] {
                catch_reach[target] = true;
                catch_queue.push_back(target);
            }
        }
    }
    let reachable_from_try_catch: BTreeSet<String> = core
        .funcs
        .iter()
        .enumerate()
        .filter(|(idx, _)| catch_reach[*idx])
        .map(|(_, f)| f.name.clone())
        .collect();

    ExceptionAnalysis {
        func_may_throw,
        reachable_from_try_catch,
        reachable_from_entry,
        any_reachable_throw: true,
    }
}

fn collect_func_refs_for_exc<'a>(
    expr: &'a CoreExpr,
    name_to_idx: &BTreeMap<&str, usize>,
    locals: &mut BTreeSet<&'a str>,
    refs: &mut BTreeSet<usize>,
) {
    match expr {
        CoreExpr::Var(name) => {
            if !locals.contains(name.as_str())
                && let Some(&idx) = name_to_idx.get(name.as_str())
            {
                refs.insert(idx);
            }
        }
        CoreExpr::App { func, args, .. } => {
            if let Some(&idx) = name_to_idx.get(func.as_str()) {
                refs.insert(idx);
            }
            for a in args {
                collect_func_refs_for_exc(a, name_to_idx, locals, refs);
            }
        }
        CoreExpr::Closure { func, captures } => {
            if let Some(&idx) = name_to_idx.get(func.as_str()) {
                refs.insert(idx);
            }
            for c in captures {
                collect_func_refs_for_exc(c, name_to_idx, locals, refs);
            }
        }
        CoreExpr::Let {
            name, value, body, ..
        }
        | CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            collect_func_refs_for_exc(value, name_to_idx, locals, refs);
            let inserted = locals.insert(name.as_str());
            collect_func_refs_for_exc(body, name_to_idx, locals, refs);
            if inserted {
                locals.remove(name.as_str());
            }
        }
        CoreExpr::LetRec { bindings, body } => {
            let mut inserted = Vec::with_capacity(bindings.len());
            for b in bindings {
                if locals.insert(b.name.as_str()) {
                    inserted.push(b.name.as_str());
                }
            }
            for b in bindings {
                collect_func_refs_for_exc(&b.value, name_to_idx, locals, refs);
            }
            collect_func_refs_for_exc(body, name_to_idx, locals, refs);
            for n in inserted {
                locals.remove(n);
            }
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            let mut inserted = Vec::with_capacity(params.len());
            for p in params {
                if locals.insert(p.as_str()) {
                    inserted.push(p.as_str());
                }
            }
            collect_func_refs_for_exc(body, name_to_idx, locals, refs);
            for n in inserted {
                locals.remove(n);
            }
            collect_func_refs_for_exc(cont, name_to_idx, locals, refs);
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Throw(e)
        | CoreExpr::Assume { body: e, .. } => {
            collect_func_refs_for_exc(e, name_to_idx, locals, refs);
        }
        CoreExpr::While { cond, body } => {
            collect_func_refs_for_exc(cond, name_to_idx, locals, refs);
            collect_func_refs_for_exc(body, name_to_idx, locals, refs);
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                collect_func_refs_for_exc(a, name_to_idx, locals, refs);
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            collect_func_refs_for_exc(closure, name_to_idx, locals, refs);
            for a in args {
                collect_func_refs_for_exc(a, name_to_idx, locals, refs);
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            collect_func_refs_for_exc(cond, name_to_idx, locals, refs);
            collect_func_refs_for_exc(then_br, name_to_idx, locals, refs);
            collect_func_refs_for_exc(else_br, name_to_idx, locals, refs);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_func_refs_for_exc(scrutinee, name_to_idx, locals, refs);
            for alt in alts {
                let mut inserted = Vec::with_capacity(alt.bindings.len());
                for b in &alt.bindings {
                    if locals.insert(b.as_str()) {
                        inserted.push(b.as_str());
                    }
                }
                collect_func_refs_for_exc(&alt.body, name_to_idx, locals, refs);
                for n in inserted {
                    locals.remove(n);
                }
            }
            if let Some(d) = default {
                collect_func_refs_for_exc(d, name_to_idx, locals, refs);
            }
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            collect_func_refs_for_exc(body, name_to_idx, locals, refs);
            let inserted = locals.insert(catch_var.as_str());
            collect_func_refs_for_exc(handler, name_to_idx, locals, refs);
            if inserted {
                locals.remove(catch_var.as_str());
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_func_refs_for_exc(body, name_to_idx, locals, refs);
            for h in handlers {
                let mut inserted = Vec::with_capacity(h.params.len());
                for p in &h.params {
                    if locals.insert(p.as_str()) {
                        inserted.push(p.as_str());
                    }
                }
                collect_func_refs_for_exc(&h.body, name_to_idx, locals, refs);
                for n in inserted {
                    locals.remove(n);
                }
            }
            if let Some((rname, rbody)) = ret {
                let inserted = locals.insert(rname.as_str());
                collect_func_refs_for_exc(rbody, name_to_idx, locals, refs);
                if inserted {
                    locals.remove(rname.as_str());
                }
            }
        }
        _ => {}
    }
}

fn has_direct_throw_source<'a>(
    expr: &'a CoreExpr,
    name_to_idx: &BTreeMap<&str, usize>,
    locals: &mut BTreeSet<&'a str>,
) -> bool {
    match expr {
        CoreExpr::Throw(_)
        | CoreExpr::Perform { .. }
        | CoreExpr::HostCall { .. }
        | CoreExpr::BuiltinCall { .. } => true,
        CoreExpr::App { func, args, .. } => {
            !name_to_idx.contains_key(func.as_str())
                || args
                    .iter()
                    .any(|a| has_direct_throw_source(a, name_to_idx, locals))
        }
        CoreExpr::Let {
            name, value, body, ..
        }
        | CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            if has_direct_throw_source(value, name_to_idx, locals) {
                return true;
            }
            let inserted = locals.insert(name.as_str());
            let res = has_direct_throw_source(body, name_to_idx, locals);
            if inserted {
                locals.remove(name.as_str());
            }
            res
        }
        CoreExpr::LetRec { bindings, body } => {
            let mut inserted = Vec::with_capacity(bindings.len());
            for b in bindings {
                if locals.insert(b.name.as_str()) {
                    inserted.push(b.name.as_str());
                }
            }
            let res = bindings
                .iter()
                .any(|b| has_direct_throw_source(&b.value, name_to_idx, locals))
                || has_direct_throw_source(body, name_to_idx, locals);
            for n in inserted {
                locals.remove(n);
            }
            res
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            let mut inserted = Vec::with_capacity(params.len());
            for p in params {
                if locals.insert(p.as_str()) {
                    inserted.push(p.as_str());
                }
            }
            let b_res = has_direct_throw_source(body, name_to_idx, locals);
            for n in inserted {
                locals.remove(n);
            }
            b_res || has_direct_throw_source(cont, name_to_idx, locals)
        }
        CoreExpr::While { cond, body } => {
            has_direct_throw_source(cond, name_to_idx, locals)
                || has_direct_throw_source(body, name_to_idx, locals)
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            has_direct_throw_source(e, name_to_idx, locals)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| has_direct_throw_source(a, name_to_idx, locals)),
        CoreExpr::CallClosure { closure, args, .. } => {
            has_direct_throw_source(closure, name_to_idx, locals)
                || args
                    .iter()
                    .any(|a| has_direct_throw_source(a, name_to_idx, locals))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            has_direct_throw_source(cond, name_to_idx, locals)
                || has_direct_throw_source(then_br, name_to_idx, locals)
                || has_direct_throw_source(else_br, name_to_idx, locals)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            if has_direct_throw_source(scrutinee, name_to_idx, locals) {
                return true;
            }
            for alt in alts {
                let mut inserted = Vec::with_capacity(alt.bindings.len());
                for b in &alt.bindings {
                    if locals.insert(b.as_str()) {
                        inserted.push(b.as_str());
                    }
                }
                let res = has_direct_throw_source(&alt.body, name_to_idx, locals);
                for n in inserted {
                    locals.remove(n);
                }
                if res {
                    return true;
                }
            }
            default
                .as_deref()
                .is_some_and(|d| has_direct_throw_source(d, name_to_idx, locals))
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            if has_direct_throw_source(body, name_to_idx, locals) {
                return true;
            }
            let inserted = locals.insert(catch_var.as_str());
            let res = has_direct_throw_source(handler, name_to_idx, locals);
            if inserted {
                locals.remove(catch_var.as_str());
            }
            res
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            if has_direct_throw_source(body, name_to_idx, locals) {
                return true;
            }
            for h in handlers {
                let mut inserted = Vec::with_capacity(h.params.len());
                for p in &h.params {
                    if locals.insert(p.as_str()) {
                        inserted.push(p.as_str());
                    }
                }
                let res = has_direct_throw_source(&h.body, name_to_idx, locals);
                for n in inserted {
                    locals.remove(n);
                }
                if res {
                    return true;
                }
            }
            if let Some((rname, rbody)) = ret {
                let inserted = locals.insert(rname.as_str());
                let res = has_direct_throw_source(rbody, name_to_idx, locals);
                if inserted {
                    locals.remove(rname.as_str());
                }
                if res {
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

fn eval_expr_exc_fact<'a>(
    expr: &'a CoreExpr,
    func_may_throw: &BTreeMap<String, bool>,
    syms: &SymTable,
    zero_arity: &BitSet,
    any_reachable_throw: bool,
    locals: &mut BTreeMap<&'a str, LocalExcFact>,
) -> (bool, LocalExcFact) {
    if !any_reachable_throw {
        return (false, LocalExcFact::unknown());
    }
    match expr {
        CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::FloatLit(_)
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::UnitLit
        | CoreExpr::Erased => (false, LocalExcFact::whnf()),
        CoreExpr::Var(name) => {
            if let Some(fact) = locals.get(name.as_str()) {
                (false, fact.clone())
            } else if let Some(id) = syms.get(name) {
                if zero_arity.contains(id.as_usize()) {
                    let throws = func_may_throw.get(name).copied().unwrap_or(true);
                    (throws, LocalExcFact::unknown())
                } else {
                    (false, LocalExcFact::closure(name.clone()))
                }
            } else {
                (true, LocalExcFact::unknown())
            }
        }
        CoreExpr::Throw(inner) => {
            let _ = eval_expr_exc_fact(inner, func_may_throw, syms, zero_arity, true, locals);
            (true, LocalExcFact::unknown())
        }
        CoreExpr::Perform { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::BuiltinCall { args, .. } => {
            for a in args {
                let _ = eval_expr_exc_fact(a, func_may_throw, syms, zero_arity, true, locals);
            }
            (true, LocalExcFact::unknown())
        }
        CoreExpr::App { func, args, .. } => {
            let mut throws = func_may_throw.get(func).copied().unwrap_or(true);
            for a in args {
                throws |= eval_expr_exc_fact(a, func_may_throw, syms, zero_arity, true, locals).0;
            }
            (throws, LocalExcFact::unknown())
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            let (mut throws, c_fact) =
                eval_expr_exc_fact(closure, func_may_throw, syms, zero_arity, true, locals);
            throws |= match c_fact.closure_target.as_deref() {
                Some(target) => func_may_throw.get(target).copied().unwrap_or(true),
                None => true,
            };
            for a in args {
                throws |= eval_expr_exc_fact(a, func_may_throw, syms, zero_arity, true, locals).0;
            }
            (throws, LocalExcFact::unknown())
        }
        CoreExpr::Force(inner) => {
            let (inner_throws, fact) =
                eval_expr_exc_fact(inner, func_may_throw, syms, zero_arity, true, locals);
            let throws = inner_throws || !fact.force_non_throwing;
            let res_fact = if let Some(target) = fact.closure_target {
                LocalExcFact::closure(target)
            } else if fact.whnf {
                LocalExcFact::whnf()
            } else {
                LocalExcFact::unknown()
            };
            (throws, res_fact)
        }
        CoreExpr::Prim { args, .. } | CoreExpr::MakeCon { fields: args, .. } => {
            let mut throws = false;
            for a in args {
                throws |= eval_expr_exc_fact(a, func_may_throw, syms, zero_arity, true, locals).0;
            }
            (throws, LocalExcFact::whnf())
        }
        CoreExpr::Closure { func, captures } => {
            let mut throws = false;
            for c in captures {
                throws |= eval_expr_exc_fact(c, func_may_throw, syms, zero_arity, true, locals).0;
            }
            (throws, LocalExcFact::closure(func.clone()))
        }
        CoreExpr::Assume { body, .. } => {
            eval_expr_exc_fact(body, func_may_throw, syms, zero_arity, true, locals)
        }
        CoreExpr::Let {
            name, value, body, ..
        } => {
            let (v_throws, v_fact) =
                eval_expr_exc_fact(value, func_may_throw, syms, zero_arity, true, locals);
            let prev = locals.insert(name.as_str(), v_fact);
            let (b_throws, b_fact) =
                eval_expr_exc_fact(body, func_may_throw, syms, zero_arity, true, locals);
            match prev {
                Some(old) => {
                    locals.insert(name.as_str(), old);
                }
                None => {
                    locals.remove(name.as_str());
                }
            }
            (v_throws || b_throws, b_fact)
        }
        CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            let (v_throws, v_fact) =
                eval_expr_exc_fact(value, func_may_throw, syms, zero_arity, true, locals);
            let thunk_fact = if !v_throws {
                LocalExcFact::non_throwing_thunk(v_fact.closure_target)
            } else {
                LocalExcFact::unknown()
            };
            let prev = locals.insert(name.as_str(), thunk_fact);
            let (b_throws, b_fact) =
                eval_expr_exc_fact(body, func_may_throw, syms, zero_arity, true, locals);
            match prev {
                Some(old) => {
                    locals.insert(name.as_str(), old);
                }
                None => {
                    locals.remove(name.as_str());
                }
            }
            (b_throws, b_fact)
        }
        CoreExpr::LetRec { bindings, body } => {
            let mut prevs = Vec::with_capacity(bindings.len());
            for b in bindings {
                let init = match &b.value {
                    CoreExpr::Closure { func, .. } => LocalExcFact::closure(func.clone()),
                    CoreExpr::MakeCon { .. } => LocalExcFact::whnf(),
                    _ => LocalExcFact::unknown(),
                };
                prevs.push((b.name.as_str(), locals.insert(b.name.as_str(), init)));
            }
            let (b_throws, b_fact) =
                eval_expr_exc_fact(body, func_may_throw, syms, zero_arity, true, locals);
            // Any MakeCon/Closure initializer itself evaluates its fields/captures eagerly at allocation time.
            let mut init_throws = false;
            for b in bindings {
                match &b.value {
                    CoreExpr::MakeCon { fields, .. } => {
                        for f in fields {
                            init_throws |= eval_expr_exc_fact(
                                f,
                                func_may_throw,
                                syms,
                                zero_arity,
                                true,
                                locals,
                            )
                            .0;
                        }
                    }
                    CoreExpr::Closure { captures, .. } => {
                        for c in captures {
                            init_throws |= eval_expr_exc_fact(
                                c,
                                func_may_throw,
                                syms,
                                zero_arity,
                                true,
                                locals,
                            )
                            .0;
                        }
                    }
                    _ => {}
                }
            }
            for (name, prev) in prevs.into_iter().rev() {
                match prev {
                    Some(old) => {
                        locals.insert(name, old);
                    }
                    None => {
                        locals.remove(name);
                    }
                }
            }
            (init_throws || b_throws, b_fact)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let c_throws =
                eval_expr_exc_fact(cond, func_may_throw, syms, zero_arity, true, locals).0;
            let (t_throws, t_fact) =
                eval_expr_exc_fact(then_br, func_may_throw, syms, zero_arity, true, locals);
            let (e_throws, e_fact) =
                eval_expr_exc_fact(else_br, func_may_throw, syms, zero_arity, true, locals);
            (c_throws || t_throws || e_throws, t_fact.merge(&e_fact))
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let mut throws =
                eval_expr_exc_fact(scrutinee, func_may_throw, syms, zero_arity, true, locals).0;
            let mut merged: Option<LocalExcFact> = None;
            for alt in alts {
                let mut prevs = Vec::with_capacity(alt.bindings.len());
                for b in &alt.bindings {
                    prevs.push((
                        b.as_str(),
                        locals.insert(b.as_str(), LocalExcFact::unknown()),
                    ));
                }
                let (a_throws, a_fact) =
                    eval_expr_exc_fact(&alt.body, func_may_throw, syms, zero_arity, true, locals);
                throws |= a_throws;
                merged = Some(match merged {
                    Some(m) => m.merge(&a_fact),
                    None => a_fact,
                });
                for (name, prev) in prevs.into_iter().rev() {
                    match prev {
                        Some(old) => {
                            locals.insert(name, old);
                        }
                        None => {
                            locals.remove(name);
                        }
                    }
                }
            }
            if let Some(d) = default {
                let (d_throws, d_fact) =
                    eval_expr_exc_fact(d, func_may_throw, syms, zero_arity, true, locals);
                throws |= d_throws;
                merged = Some(match merged {
                    Some(m) => m.merge(&d_fact),
                    None => d_fact,
                });
            }
            (throws, merged.unwrap_or_else(LocalExcFact::whnf))
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            let mut prevs = Vec::with_capacity(params.len());
            for p in params {
                prevs.push((
                    p.as_str(),
                    locals.insert(p.as_str(), LocalExcFact::unknown()),
                ));
            }
            let (b_throws, b_fact) =
                eval_expr_exc_fact(body, func_may_throw, syms, zero_arity, true, locals);
            for (name, prev) in prevs.into_iter().rev() {
                match prev {
                    Some(old) => {
                        locals.insert(name, old);
                    }
                    None => {
                        locals.remove(name);
                    }
                }
            }
            let (c_throws, c_fact) =
                eval_expr_exc_fact(cont, func_may_throw, syms, zero_arity, true, locals);
            (b_throws || c_throws, b_fact.merge(&c_fact))
        }
        CoreExpr::Jump { args, .. } => {
            let mut throws = false;
            for a in args {
                throws |= eval_expr_exc_fact(a, func_may_throw, syms, zero_arity, true, locals).0;
            }
            (throws, LocalExcFact::unknown())
        }
        CoreExpr::While { cond, body } => {
            let c_throws =
                eval_expr_exc_fact(cond, func_may_throw, syms, zero_arity, true, locals).0;
            let b_throws =
                eval_expr_exc_fact(body, func_may_throw, syms, zero_arity, true, locals).0;
            (c_throws || b_throws, LocalExcFact::whnf())
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let (body_throws, body_fact) =
                eval_expr_exc_fact(body, func_may_throw, syms, zero_arity, true, locals);
            if !body_throws {
                return (false, body_fact);
            }
            let prev = locals.insert(catch_var.as_str(), LocalExcFact::unknown());
            let (h_throws, h_fact) =
                eval_expr_exc_fact(handler, func_may_throw, syms, zero_arity, true, locals);
            match prev {
                Some(old) => {
                    locals.insert(catch_var.as_str(), old);
                }
                None => {
                    locals.remove(catch_var.as_str());
                }
            }
            (h_throws, body_fact.merge(&h_fact))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut throws =
                eval_expr_exc_fact(body, func_may_throw, syms, zero_arity, true, locals).0;
            for h in handlers {
                let mut prevs = Vec::with_capacity(h.params.len());
                for p in &h.params {
                    prevs.push((
                        p.as_str(),
                        locals.insert(p.as_str(), LocalExcFact::unknown()),
                    ));
                }
                throws |=
                    eval_expr_exc_fact(&h.body, func_may_throw, syms, zero_arity, true, locals).0;
                for (name, prev) in prevs.into_iter().rev() {
                    match prev {
                        Some(old) => {
                            locals.insert(name, old);
                        }
                        None => {
                            locals.remove(name);
                        }
                    }
                }
            }
            if let Some((rname, rbody)) = ret {
                let prev = locals.insert(rname.as_str(), LocalExcFact::unknown());
                throws |=
                    eval_expr_exc_fact(rbody, func_may_throw, syms, zero_arity, true, locals).0;
                match prev {
                    Some(old) => {
                        locals.insert(rname.as_str(), old);
                    }
                    None => {
                        locals.remove(rname.as_str());
                    }
                }
            }
            (throws, LocalExcFact::unknown())
        }
        CoreExpr::Resume(e) => {
            let throws = eval_expr_exc_fact(e, func_may_throw, syms, zero_arity, true, locals).0;
            (throws, LocalExcFact::unknown())
        }
        CoreExpr::RecordMake { .. } | CoreExpr::RecordGet { .. } | CoreExpr::RecordSet { .. } => {
            (false, LocalExcFact::unknown())
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_try_catch_seeds<'a>(
    expr: &'a CoreExpr,
    name_to_idx: &BTreeMap<&str, usize>,
    func_may_throw: &BTreeMap<String, bool>,
    syms: &SymTable,
    zero_arity: &BitSet,
    locals: &mut BTreeMap<&'a str, LocalExcFact>,
    seeds: &mut BTreeSet<usize>,
) {
    match expr {
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let (body_throws, _) =
                eval_expr_exc_fact(body, func_may_throw, syms, zero_arity, true, locals);
            if body_throws {
                let mut local_names: BTreeSet<&str> = locals.keys().copied().collect();
                collect_func_refs_for_exc(body, name_to_idx, &mut local_names, seeds);
            }
            collect_try_catch_seeds(
                body,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                locals,
                seeds,
            );
            let prev = locals.insert(catch_var.as_str(), LocalExcFact::unknown());
            collect_try_catch_seeds(
                handler,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                locals,
                seeds,
            );
            match prev {
                Some(old) => {
                    locals.insert(catch_var.as_str(), old);
                }
                None => {
                    locals.remove(catch_var.as_str());
                }
            }
        }
        CoreExpr::Let {
            name, value, body, ..
        } => {
            collect_try_catch_seeds(
                value,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                locals,
                seeds,
            );
            let (_, v_fact) =
                eval_expr_exc_fact(value, func_may_throw, syms, zero_arity, true, locals);
            let prev = locals.insert(name.as_str(), v_fact);
            collect_try_catch_seeds(
                body,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                locals,
                seeds,
            );
            match prev {
                Some(old) => {
                    locals.insert(name.as_str(), old);
                }
                None => {
                    locals.remove(name.as_str());
                }
            }
        }
        CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            collect_try_catch_seeds(
                value,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                locals,
                seeds,
            );
            let (v_throws, v_fact) =
                eval_expr_exc_fact(value, func_may_throw, syms, zero_arity, true, locals);
            let fact = if !v_throws {
                LocalExcFact::non_throwing_thunk(v_fact.closure_target)
            } else {
                LocalExcFact::unknown()
            };
            let prev = locals.insert(name.as_str(), fact);
            collect_try_catch_seeds(
                body,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                locals,
                seeds,
            );
            match prev {
                Some(old) => {
                    locals.insert(name.as_str(), old);
                }
                None => {
                    locals.remove(name.as_str());
                }
            }
        }
        CoreExpr::LetRec { bindings, body } => {
            let mut prevs = Vec::with_capacity(bindings.len());
            for b in bindings {
                let init = match &b.value {
                    CoreExpr::Closure { func, .. } => LocalExcFact::closure(func.clone()),
                    CoreExpr::MakeCon { .. } => LocalExcFact::whnf(),
                    _ => LocalExcFact::unknown(),
                };
                prevs.push((b.name.as_str(), locals.insert(b.name.as_str(), init)));
            }
            for b in bindings {
                collect_try_catch_seeds(
                    &b.value,
                    name_to_idx,
                    func_may_throw,
                    syms,
                    zero_arity,
                    locals,
                    seeds,
                );
            }
            collect_try_catch_seeds(
                body,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                locals,
                seeds,
            );
            for (name, prev) in prevs.into_iter().rev() {
                match prev {
                    Some(old) => {
                        locals.insert(name, old);
                    }
                    None => {
                        locals.remove(name);
                    }
                }
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            for e in [cond, then_br, else_br] {
                collect_try_catch_seeds(
                    e,
                    name_to_idx,
                    func_may_throw,
                    syms,
                    zero_arity,
                    locals,
                    seeds,
                );
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_try_catch_seeds(
                scrutinee,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                locals,
                seeds,
            );
            for alt in alts {
                let mut prevs = Vec::with_capacity(alt.bindings.len());
                for b in &alt.bindings {
                    prevs.push((
                        b.as_str(),
                        locals.insert(b.as_str(), LocalExcFact::unknown()),
                    ));
                }
                collect_try_catch_seeds(
                    &alt.body,
                    name_to_idx,
                    func_may_throw,
                    syms,
                    zero_arity,
                    locals,
                    seeds,
                );
                for (name, prev) in prevs.into_iter().rev() {
                    match prev {
                        Some(old) => {
                            locals.insert(name, old);
                        }
                        None => {
                            locals.remove(name);
                        }
                    }
                }
            }
            if let Some(d) = default {
                collect_try_catch_seeds(
                    d,
                    name_to_idx,
                    func_may_throw,
                    syms,
                    zero_arity,
                    locals,
                    seeds,
                );
            }
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            let mut prevs = Vec::with_capacity(params.len());
            for p in params {
                prevs.push((
                    p.as_str(),
                    locals.insert(p.as_str(), LocalExcFact::unknown()),
                ));
            }
            collect_try_catch_seeds(
                body,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                locals,
                seeds,
            );
            for (name, prev) in prevs.into_iter().rev() {
                match prev {
                    Some(old) => {
                        locals.insert(name, old);
                    }
                    None => {
                        locals.remove(name);
                    }
                }
            }
            collect_try_catch_seeds(
                cont,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                locals,
                seeds,
            );
        }
        CoreExpr::While { cond, body } => {
            collect_try_catch_seeds(
                cond,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                locals,
                seeds,
            );
            collect_try_catch_seeds(
                body,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                locals,
                seeds,
            );
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Throw(e)
        | CoreExpr::Assume { body: e, .. } => {
            collect_try_catch_seeds(
                e,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                locals,
                seeds,
            );
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                collect_try_catch_seeds(
                    a,
                    name_to_idx,
                    func_may_throw,
                    syms,
                    zero_arity,
                    locals,
                    seeds,
                );
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            collect_try_catch_seeds(
                closure,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                locals,
                seeds,
            );
            for a in args {
                collect_try_catch_seeds(
                    a,
                    name_to_idx,
                    func_may_throw,
                    syms,
                    zero_arity,
                    locals,
                    seeds,
                );
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_try_catch_seeds(
                body,
                name_to_idx,
                func_may_throw,
                syms,
                zero_arity,
                locals,
                seeds,
            );
            for h in handlers {
                let mut prevs = Vec::with_capacity(h.params.len());
                for p in &h.params {
                    prevs.push((
                        p.as_str(),
                        locals.insert(p.as_str(), LocalExcFact::unknown()),
                    ));
                }
                collect_try_catch_seeds(
                    &h.body,
                    name_to_idx,
                    func_may_throw,
                    syms,
                    zero_arity,
                    locals,
                    seeds,
                );
                for (name, prev) in prevs.into_iter().rev() {
                    match prev {
                        Some(old) => {
                            locals.insert(name, old);
                        }
                        None => {
                            locals.remove(name);
                        }
                    }
                }
            }
            if let Some((rname, rbody)) = ret {
                let prev = locals.insert(rname.as_str(), LocalExcFact::unknown());
                collect_try_catch_seeds(
                    rbody,
                    name_to_idx,
                    func_may_throw,
                    syms,
                    zero_arity,
                    locals,
                    seeds,
                );
                match prev {
                    Some(old) => {
                        locals.insert(rname.as_str(), old);
                    }
                    None => {
                        locals.remove(rname.as_str());
                    }
                }
            }
        }
        _ => {}
    }
}

fn cleanup_dead_exc_checks(program: &mut SsaProgram) {
    let may_set_exc = program.funcs.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.insts.iter().any(|i| {
                matches!(
                    i,
                    SsaInst::ExcThrow { .. } | SsaInst::HostCall { .. } | SsaInst::Builtin { .. }
                )
            })
        })
    });
    if !may_set_exc {
        for f in &mut program.funcs {
            let mut fn_changed = false;
            for b in &mut f.blocks {
                let mut exc_flags = BTreeSet::new();
                b.insts.retain(|i| match i {
                    SsaInst::ExcCheck { dst } => {
                        exc_flags.insert(*dst);
                        fn_changed = true;
                        false
                    }
                    SsaInst::ExcTake { .. } => {
                        fn_changed = true;
                        false
                    }
                    _ => true,
                });
                if !exc_flags.is_empty()
                    && let SsaTerm::CondBr {
                        cond,
                        else_target,
                        else_args,
                        ..
                    } = &b.term
                    && exc_flags.contains(cond)
                {
                    b.term = SsaTerm::Br {
                        target: *else_target,
                        args: else_args.clone(),
                    };
                    fn_changed = true;
                }
            }
            if fn_changed {
                cfg::compact_func(f);
            }
        }
        return;
    }

    for f in &mut program.funcs {
        if f.blocks.len() < 2 {
            continue;
        }
        let live = compute_reachable_blocks(&f.blocks);
        let has_dead_exc = f.blocks.iter().enumerate().any(|(idx, b)| {
            !live[idx]
                && b.insts.iter().any(|i| {
                    matches!(
                        i,
                        SsaInst::ExcCheck { .. }
                            | SsaInst::ExcTake { .. }
                            | SsaInst::ExcThrow { .. }
                    )
                })
        });
        if has_dead_exc {
            cfg::compact_func(f);
        }
    }
}

fn contains_self_tail_call(expr: &CoreExpr, func_name: &str, expected_arity: usize) -> bool {
    match expr {
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => *is_tail && func == func_name && args.len() == expected_arity,
        CoreExpr::Let { body, .. }
        | CoreExpr::LetThunk { body, .. }
        | CoreExpr::LetRec { body, .. }
        | CoreExpr::Assume { body, .. } => contains_self_tail_call(body, func_name, expected_arity),
        CoreExpr::If {
            then_br, else_br, ..
        } => {
            contains_self_tail_call(then_br, func_name, expected_arity)
                || contains_self_tail_call(else_br, func_name, expected_arity)
        }
        CoreExpr::Case { alts, default, .. } => {
            alts.iter()
                .any(|a| contains_self_tail_call(&a.body, func_name, expected_arity))
                || default
                    .as_ref()
                    .is_some_and(|d| contains_self_tail_call(d, func_name, expected_arity))
        }
        CoreExpr::Join { body, cont, .. } => {
            contains_self_tail_call(body, func_name, expected_arity)
                || contains_self_tail_call(cont, func_name, expected_arity)
        }
        CoreExpr::TryCatch { handler, .. } => {
            contains_self_tail_call(handler, func_name, expected_arity)
        }
        _ => false,
    }
}

fn lower_tail_expr(
    b: &mut FuncBuilder<'_>,
    expr: &CoreExpr,
    env: &BTreeMap<String, VReg>,
    mut reuse_token: Option<(VReg, usize)>,
) -> Result<(), LowerError> {
    match expr {
        CoreExpr::App {
            func,
            args,
            is_tail: true,
        } if b.catch_stack.is_empty() => {
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                let tok = take_matching_reuse(&mut reuse_token, a);
                arg_regs.push(lower_val_expr(b, a, env, tok)?);
            }
            if func == b.func_name
                && let Some(header) = b.loop_header
                && arg_regs.len() == b.blocks[header].params.len()
            {
                b.set_term(SsaTerm::Br {
                    target: header,
                    args: arg_regs,
                });
                return Ok(());
            }
            b.stats.tail_calls_emitted += 1;
            b.set_term(SsaTerm::TailCall {
                func: func.clone(),
                args: arg_regs,
            });
            Ok(())
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail: true,
        } if b.catch_stack.is_empty() => {
            let c_reg = lower_val_expr(b, closure, env, None)?;
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                let tok = take_matching_reuse(&mut reuse_token, a);
                arg_regs.push(lower_val_expr(b, a, env, tok)?);
            }
            b.set_term(SsaTerm::TailApplyClosure {
                closure: c_reg,
                args: arg_regs,
            });
            Ok(())
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let c_reg = lower_val_expr(b, cond, env, None)?;
            let then_bb = b.new_block(Vec::new());
            let else_bb = b.new_block(Vec::new());
            b.set_term(SsaTerm::CondBr {
                cond: c_reg,
                then_target: then_bb,
                then_args: Vec::new(),
                else_target: else_bb,
                else_args: Vec::new(),
            });
            b.cur_bb = then_bb;
            lower_tail_expr(b, then_br, env, reuse_token)?;
            b.cur_bb = else_bb;
            lower_tail_expr(b, else_br, env, reuse_token)?;
            Ok(())
        }
        CoreExpr::Let {
            name, value, body, ..
        } => {
            let val_tok = take_matching_reuse(&mut reuse_token, value);
            let v_reg = lower_val_expr(b, value, env, val_tok)?;
            let mut next_env = env.clone();
            next_env.insert(name.clone(), v_reg);
            lower_tail_expr(b, body, &next_env, reuse_token)
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            let next_env =
                lower_let_thunk_binding(b, name, *cycle_mode, value, env, &mut reuse_token)?;
            lower_tail_expr(b, body, &next_env, reuse_token)
        }
        CoreExpr::LetRec { bindings, body } => {
            let next_env = lower_letrec_bindings(b, bindings, env)?;
            lower_tail_expr(b, body, &next_env, reuse_token)
        }
        CoreExpr::Assume { body, .. } => lower_tail_expr(b, body, env, reuse_token),
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            let mut j_regs = Vec::with_capacity(params.len());
            let mut j_env = env.clone();
            for p in params {
                let r = b.fresh_vreg();
                j_regs.push(r);
                j_env.insert(p.clone(), r);
            }
            let j_bb = b.new_block(j_regs);
            b.joins.insert(name.clone(), j_bb);
            let saved = b.cur_bb;
            b.cur_bb = j_bb;
            lower_tail_expr(b, body, &j_env, None)?;
            b.cur_bb = saved;
            lower_tail_expr(b, cont, env, reuse_token)
        }
        CoreExpr::Jump { name, args } => {
            let Some(j_bb) = b.joins.get(name).copied() else {
                return Err(LowerError::new(format!("unknown join point '{name}'")));
            };
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                arg_regs.push(lower_val_expr(b, a, env, None)?);
            }
            b.set_term(SsaTerm::Br {
                target: j_bb,
                args: arg_regs,
            });
            Ok(())
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let s_reg = lower_val_expr(b, scrutinee, env, None)?;
            let tag_reg = b.fresh_vreg();
            b.emit(SsaInst::LoadTag {
                dst: tag_reg,
                src: s_reg,
            });
            let mut cur_bb = b.cur_bb;
            for alt in alts {
                let alt_bb = b.new_block(Vec::new());
                let next_bb = b.new_block(Vec::new());
                let expected_tag = b.fresh_vreg();
                let cond_reg = b.fresh_vreg();
                b.cur_bb = cur_bb;
                b.emit(SsaInst::ConstInt {
                    dst: expected_tag,
                    val: alt.tag as i64,
                });
                b.emit(SsaInst::BinOp {
                    dst: cond_reg,
                    op: PrimOp::Eq,
                    lhs: tag_reg,
                    rhs: expected_tag,
                });
                b.set_term(SsaTerm::CondBr {
                    cond: cond_reg,
                    then_target: alt_bb,
                    then_args: Vec::new(),
                    else_target: next_bb,
                    else_args: Vec::new(),
                });

                b.cur_bb = alt_bb;
                let mut alt_env = env.clone();
                let ctor_fields = b.ctors.get(&alt.ctor_name).map(|c| &c.field_types);
                let loaded_fields: Vec<VReg> = alt
                    .bindings
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, binding)| {
                        let f_reg = b.fresh_vreg();
                        let field_ty = ctor_fields
                            .and_then(|ft| ft.get(idx))
                            .copied()
                            .unwrap_or(ValType::Unknown);
                        b.set_seed_type(f_reg, field_ty);
                        b.emit(SsaInst::LoadField {
                            dst: f_reg,
                            src: s_reg,
                            index: idx,
                        });
                        b.field_from.insert(f_reg, s_reg);
                        alt_env.insert(binding.clone(), f_reg);
                        occurs_in(binding, &alt.body).then_some(f_reg)
                    })
                    .collect();
                let scrut_reused = is_scrutinee_reused(
                    s_reg,
                    env,
                    &alt.bindings,
                    &alt.body,
                    &b.forced_from,
                    &b.field_from,
                );
                let reuse = if scrut_reused || alt.tag == crate::mcore::TAG_EVIDENCE_VEC {
                    None
                } else {
                    maybe_emit_reuse(b, s_reg, alt.bindings.len(), &alt.body, &loaded_fields)
                };
                lower_tail_expr(b, &alt.body, &alt_env, reuse)?;
                cur_bb = next_bb;
            }

            b.cur_bb = cur_bb;
            if let Some(def) = default {
                lower_tail_expr(b, def, env, reuse_token)?;
            } else {
                let zero = b.fresh_vreg();
                b.emit(SsaInst::ConstInt { dst: zero, val: 0 });
                b.set_term(SsaTerm::Return { val: zero });
            }
            Ok(())
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            if !b.exc_expr_may_throw(body, env) {
                return lower_tail_expr(b, body, env, reuse_token);
            }
            let catch_bb = b.new_block(Vec::new());
            b.catch_stack.push(catch_bb);
            let try_val = lower_val_expr(b, body, env, None)?;
            b.catch_stack.pop();
            b.set_term(SsaTerm::Return { val: try_val });

            b.cur_bb = catch_bb;
            let exc_reg = b.fresh_vreg();
            b.emit(SsaInst::ExcTake { dst: exc_reg });
            let mut h_env = env.clone();
            h_env.insert(catch_var.clone(), exc_reg);
            lower_tail_expr(b, handler, &h_env, reuse_token)
        }
        other => {
            let val = lower_val_expr(b, other, env, reuse_token)?;
            b.set_term(SsaTerm::Return { val });
            Ok(())
        }
    }
}

fn take_matching_reuse(
    reuse_token: &mut Option<(VReg, usize)>,
    expr: &CoreExpr,
) -> Option<(VReg, usize)> {
    if let Some((_, arity)) = *reuse_token
        && contains_matching_alloc(expr, arity)
    {
        reuse_token.take()
    } else {
        None
    }
}

fn is_scrutinee_reused(
    s_reg: VReg,
    env: &BTreeMap<String, VReg>,
    bindings: &[String],
    body: &CoreExpr,
    forced_from: &BTreeMap<VReg, VReg>,
    _field_from: &BTreeMap<VReg, VReg>,
) -> bool {
    let orig_s_reg = forced_from.get(&s_reg).copied().unwrap_or(s_reg);
    env.iter().any(|(name, &reg)| {
        let orig_reg = forced_from.get(&reg).copied().unwrap_or(reg);
        (reg == s_reg || reg == orig_s_reg || orig_reg == orig_s_reg)
            && !bindings.iter().any(|b| b == name)
            && occurs_in(name, body)
    })
}

fn occurs_in(target: &str, expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::Var(n) => n == target,
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            occurs_in(target, e)
        }
        CoreExpr::Let {
            name, value, body, ..
        } => occurs_in(target, value) || (name != target && occurs_in(target, body)),
        CoreExpr::LetThunk {
            name, value, body, ..
        } => name != target && (occurs_in(target, value) || occurs_in(target, body)),
        CoreExpr::LetRec { bindings, body } => {
            !bindings.iter().any(|b| b.name == target)
                && (bindings.iter().any(|b| occurs_in(target, &b.value)) || occurs_in(target, body))
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            (!params.iter().any(|p| p == target) && occurs_in(target, body))
                || occurs_in(target, cont)
        }
        CoreExpr::Jump { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => args.iter().any(|a| occurs_in(target, a)),
        CoreExpr::CallClosure { closure, args, .. } => {
            occurs_in(target, closure) || args.iter().any(|a| occurs_in(target, a))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => occurs_in(target, cond) || occurs_in(target, then_br) || occurs_in(target, else_br),
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            occurs_in(target, scrutinee)
                || alts
                    .iter()
                    .any(|a| !a.bindings.iter().any(|b| b == target) && occurs_in(target, &a.body))
                || default.as_deref().is_some_and(|d| occurs_in(target, d))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            occurs_in(target, body)
                || handlers
                    .iter()
                    .any(|h| !h.params.iter().any(|p| p == target) && occurs_in(target, &h.body))
                || ret
                    .as_ref()
                    .is_some_and(|(v, r)| v != target && occurs_in(target, r))
        }
        CoreExpr::Throw(e) => occurs_in(target, e),
        CoreExpr::While { cond, body } => occurs_in(target, cond) || occurs_in(target, body),
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => occurs_in(target, body) || (catch_var != target && occurs_in(target, handler)),
        _ => false,
    }
}

fn try_lower_cyclic_thunk(
    b: &mut FuncBuilder<'_>,
    name: &str,
    value: &CoreExpr,
    env: &BTreeMap<String, VReg>,
) -> Result<Option<BTreeMap<String, VReg>>, LowerError> {
    let (exprs, base_offset, is_con, tag, ctor_name, func_name) = match value {
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => (
            fields.as_slice(),
            16usize,
            true,
            *tag,
            ctor_name.as_str(),
            "",
        ),
        CoreExpr::Closure { func, captures } => {
            (captures.as_slice(), 32usize, false, 0, "", func.as_str())
        }
        _ => return Ok(None),
    };

    let zero = b.fresh_vreg();
    b.emit(SsaInst::ConstInt { dst: zero, val: 0 });
    let cell = b.fresh_vreg();
    b.set_seed_type(cell, ValType::HeapPtr);
    let placeholders = vec![zero; exprs.len()];
    if is_con {
        if let Some(info) = b.ctors.get(ctor_name) {
            b.alloc_ctor_fields.insert(cell, info.field_types.clone());
        }
        b.emit(SsaInst::AllocCon {
            dst: cell,
            tag,
            fields: placeholders,
            is_local: false,
        });
    } else {
        b.emit(SsaInst::MakeClosure {
            dst: cell,
            func: func_name.to_owned(),
            captures: placeholders,
        });
    }
    b.emit(SsaInst::MakeImmortal { obj: cell });

    let mut next_env = env.clone();
    next_env.insert(name.to_owned(), cell);
    for (idx, expr) in exprs.iter().enumerate() {
        let reg = lower_val_expr(b, expr, &next_env, None)?;
        b.emit(SsaInst::StoreField {
            obj: cell,
            byte_offset: base_offset + idx * 8,
            val: reg,
        });
    }
    Ok(Some(next_env))
}

fn expr_result_val_type(expr: &CoreExpr) -> ValType {
    match expr {
        CoreExpr::IntLit(_) | CoreExpr::BoolLit(_) | CoreExpr::UnitLit | CoreExpr::Erased => {
            ValType::Scalar
        }
        CoreExpr::FloatLit(_) => ValType::Float64,
        CoreExpr::BigIntLit { .. } => ValType::SmallInt,
        CoreExpr::HostOpaqueLit { .. } => ValType::HostOpaque,
        CoreExpr::StrLit(_) | CoreExpr::MakeCon { .. } | CoreExpr::Closure { .. } => {
            ValType::HeapPtr
        }
        CoreExpr::Prim { op, .. } => match op {
            crate::mcore::PrimOp::Append
            | crate::mcore::PrimOp::CharToStr
            | crate::mcore::PrimOp::IntToStr
            | crate::mcore::PrimOp::StrSlice
            | crate::mcore::PrimOp::RefNew
            | crate::mcore::PrimOp::ArrayNew => ValType::HeapPtr,
            crate::mcore::PrimOp::BytesNew => ValType::Bytes,
            crate::mcore::PrimOp::RefGet | crate::mcore::PrimOp::ArrayGet => ValType::Unknown,
            crate::mcore::PrimOp::FAdd
            | crate::mcore::PrimOp::FSub
            | crate::mcore::PrimOp::FMul
            | crate::mcore::PrimOp::FDiv
            | crate::mcore::PrimOp::FNeg
            | crate::mcore::PrimOp::FSqrt
            | crate::mcore::PrimOp::FAbs
            | crate::mcore::PrimOp::IntToFloat
            | crate::mcore::PrimOp::FRound32 => ValType::Float64,
            _ => ValType::Scalar,
        },
        CoreExpr::Assume { body, .. } => expr_result_val_type(body),
        CoreExpr::Let { body, .. }
        | CoreExpr::LetThunk { body, .. }
        | CoreExpr::LetRec { body, .. } => expr_result_val_type(body),
        _ => ValType::Unknown,
    }
}

fn con_fields_safe_for_direct_patch(fields: &[CoreExpr], group_names: &BTreeSet<&str>) -> bool {
    fn check(e: &CoreExpr, group_names: &BTreeSet<&str>) -> bool {
        match e {
            CoreExpr::Var(_)
            | CoreExpr::IntLit(_)
            | CoreExpr::BoolLit(_)
            | CoreExpr::StrLit(_)
            | CoreExpr::UnitLit
            | CoreExpr::Erased
            | CoreExpr::HostOpaqueLit { .. }
            | CoreExpr::BigIntLit { .. }
            | CoreExpr::FloatLit(_)
            | CoreExpr::Closure { .. } => true,
            CoreExpr::MakeCon { fields, .. } => fields.iter().all(|f| check(f, group_names)),
            CoreExpr::Assume { body, .. } => check(body, group_names),
            _ => !group_names.iter().any(|n| occurs_in(n, e)),
        }
    }
    fields.iter().all(|f| check(f, group_names))
}

fn is_direct_whnf_non_computed(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::Var(_)
        | CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased
        | CoreExpr::Closure { .. } => true,
        CoreExpr::MakeCon { fields, .. } => {
            con_fields_safe_for_direct_patch(fields, &BTreeSet::new())
                && fields.iter().all(is_direct_whnf_non_computed)
        }
        CoreExpr::Assume { body, .. } => is_direct_whnf_non_computed(body),
        _ => false,
    }
}

fn thunk_result_traced(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::BoolLit(_) | CoreExpr::UnitLit | CoreExpr::Erased => false,
        CoreExpr::IntLit(n) => ((n << 1) >> 1) != *n,
        CoreExpr::FloatLit(_) => true,
        CoreExpr::Prim { op, .. } => !matches!(
            op,
            crate::mcore::PrimOp::Eq
                | crate::mcore::PrimOp::Ne
                | crate::mcore::PrimOp::Lt
                | crate::mcore::PrimOp::Le
                | crate::mcore::PrimOp::Gt
                | crate::mcore::PrimOp::Ge
                | crate::mcore::PrimOp::StrEq
                | crate::mcore::PrimOp::ULt
                | crate::mcore::PrimOp::ULe
                | crate::mcore::PrimOp::UGt
                | crate::mcore::PrimOp::UGe
                | crate::mcore::PrimOp::FEq
                | crate::mcore::PrimOp::FNe
                | crate::mcore::PrimOp::FLt
                | crate::mcore::PrimOp::FLe
                | crate::mcore::PrimOp::FGt
                | crate::mcore::PrimOp::FGe
                | crate::mcore::PrimOp::StrLen
                | crate::mcore::PrimOp::StrByteAt
                | crate::mcore::PrimOp::ArrayLen
        ),
        CoreExpr::Assume { body, .. }
        | CoreExpr::Let { body, .. }
        | CoreExpr::LetThunk { body, .. }
        | CoreExpr::LetRec { body, .. } => thunk_result_traced(body),
        _ => expr_result_val_type(expr).may_be_heap_ptr(),
    }
}

fn outline_blackhole_thunk(
    b: &mut FuncBuilder<'_>,
    value: &CoreExpr,
    env: &BTreeMap<String, VReg>,
    extra_names: &BTreeSet<&str>,
) -> (String, Vec<String>, Vec<VReg>) {
    let mut fv = BTreeSet::new();
    crate::mcore::collect_free_vars(value, &mut fv);
    let mut cap_names = Vec::new();
    let mut cap_regs = Vec::new();
    let mut captures = Vec::new();
    let mut cap_exc_facts = Vec::new();
    for name in fv {
        if let Some(&reg) = env.get(&name) {
            let raw_ty = b
                .seed_vreg_types
                .get(reg)
                .and_then(|t| *t)
                .unwrap_or(ValType::Unknown);
            let cap_ty = if is_raw_val_type(raw_ty) {
                ValType::Unknown
            } else {
                raw_ty
            };
            cap_names.push(name.clone());
            cap_regs.push(reg);
            captures.push((name, cap_ty));
            cap_exc_facts.push(b.exc_fact(reg).clone());
        } else if extra_names.contains(name.as_str()) {
            cap_names.push(name.clone());
            captures.push((name, ValType::HeapPtr));
            cap_exc_facts.push(LocalExcFact::unknown());
        }
    }
    let fn_name = loop {
        let cand = format!("__mimoid_thunk_{}", *b.thunk_counter);
        *b.thunk_counter += 1;
        if b.existing_fn_names.get(&cand).is_none() {
            b.existing_fn_names.intern(&cand);
            break cand;
        }
    };
    b.lifted_thunks.push(LiftedThunk {
        func: CoreFunc {
            name: fn_name.clone(),
            is_pub: false,
            params: vec!["__thunk_self".to_owned()],
            param_types: vec![ValType::HeapPtr],
            ret_type: expr_result_val_type(value),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: crate::frontend_ir::InlineHint::None,
            purity: crate::mcore::infer_expr_purity(value),
            body: value.clone(),
        },
        captures,
        cap_exc_facts,
        parent_is_reachable: b.is_reachable_func,
        parent_in_checked_context: b.in_checked_context,
    });
    (fn_name, cap_names, cap_regs)
}

fn emit_alloc_blackhole_thunk(
    b: &mut FuncBuilder<'_>,
    value: &CoreExpr,
    env: &BTreeMap<String, VReg>,
    immortal: bool,
) -> VReg {
    let (val_throws, val_fact) = b.exc_expr_may_throw_and_fact(value, env);
    let empty_extra = BTreeSet::new();
    let (fn_name, _cap_names, cap_regs) = outline_blackhole_thunk(b, value, env, &empty_extra);
    let thunk_reg = b.fresh_vreg();
    b.set_seed_type(thunk_reg, ValType::HeapPtr);
    if !val_throws {
        b.set_exc_fact(
            thunk_reg,
            LocalExcFact::non_throwing_thunk(val_fact.closure_target),
        );
    }
    b.emit(SsaInst::AllocThunk {
        dst: thunk_reg,
        func: fn_name,
        captures: cap_regs,
        result_traced: thunk_result_traced(value),
    });
    if immortal {
        b.emit(SsaInst::MakeImmortal { obj: thunk_reg });
    }
    thunk_reg
}

fn lower_let_thunk_binding(
    b: &mut FuncBuilder<'_>,
    name: &str,
    cycle_mode: crate::mcore::CycleMode,
    value: &CoreExpr,
    env: &BTreeMap<String, VReg>,
    reuse_token: &mut Option<(VReg, usize)>,
) -> Result<BTreeMap<String, VReg>, LowerError> {
    if occurs_in(name, value) {
        if let Some(next_env) = try_lower_cyclic_thunk(b, name, value, env)? {
            return Ok(next_env);
        }
        if cycle_mode == crate::mcore::CycleMode::StrictCycleError {
            return Err(LowerError::new(format!(
                "unbound variable '{name}' in cyclic binding"
            )));
        }
        let zero = b.fresh_vreg();
        b.emit(SsaInst::ConstInt { dst: zero, val: 0 });
        let thunk_cell = b.fresh_vreg();
        b.set_seed_type(thunk_cell, ValType::HeapPtr);
        let mut next_env = env.clone();
        next_env.insert(name.to_owned(), thunk_cell);
        let empty_extra = BTreeSet::new();
        let (fn_name, _cap_names, cap_regs) =
            outline_blackhole_thunk(b, value, &next_env, &empty_extra);
        let placeholders = vec![zero; cap_regs.len()];
        b.emit(SsaInst::AllocThunk {
            dst: thunk_cell,
            func: fn_name,
            captures: placeholders,
            result_traced: thunk_result_traced(value),
        });
        b.emit(SsaInst::MakeImmortal { obj: thunk_cell });
        for (idx, reg) in cap_regs.into_iter().enumerate() {
            b.emit(SsaInst::StoreField {
                obj: thunk_cell,
                byte_offset: 24 + idx * 8,
                val: reg,
            });
        }
        return Ok(next_env);
    }

    if cycle_mode == crate::mcore::CycleMode::Blackhole && !is_direct_whnf_non_computed(value) {
        let thunk_reg = emit_alloc_blackhole_thunk(b, value, env, false);
        let mut next_env = env.clone();
        next_env.insert(name.to_owned(), thunk_reg);
        return Ok(next_env);
    }

    let val_tok = take_matching_reuse(reuse_token, value);
    let v_reg = lower_val_expr(b, value, env, val_tok)?;
    let mut next_env = env.clone();
    next_env.insert(name.to_owned(), v_reg);
    Ok(next_env)
}

fn tarjan_sccs(adj: &[Vec<usize>]) -> Vec<Vec<usize>> {
    struct State {
        index: usize,
        indices: Vec<Option<usize>>,
        lowlink: Vec<usize>,
        on_stack: Vec<bool>,
        stack: Vec<usize>,
        sccs: Vec<Vec<usize>>,
    }
    fn strongconnect(v: usize, adj: &[Vec<usize>], st: &mut State) {
        st.indices[v] = Some(st.index);
        st.lowlink[v] = st.index;
        st.index += 1;
        st.stack.push(v);
        st.on_stack[v] = true;
        for &w in &adj[v] {
            if st.indices[w].is_none() {
                strongconnect(w, adj, st);
                if st.lowlink[w] < st.lowlink[v] {
                    st.lowlink[v] = st.lowlink[w];
                }
            } else if st.on_stack[w]
                && let Some(idx_w) = st.indices[w]
                && idx_w < st.lowlink[v]
            {
                st.lowlink[v] = idx_w;
            }
        }
        if Some(st.lowlink[v]) == st.indices[v] {
            let mut scc = Vec::new();
            while let Some(w) = st.stack.pop() {
                st.on_stack[w] = false;
                scc.push(w);
                if w == v {
                    break;
                }
            }
            st.sccs.push(scc);
        }
    }
    let n = adj.len();
    let mut st = State {
        index: 0,
        indices: vec![None; n],
        lowlink: vec![0; n],
        on_stack: vec![false; n],
        stack: Vec::new(),
        sccs: Vec::new(),
    };
    for v in 0..n {
        if st.indices[v].is_none() {
            strongconnect(v, adj, &mut st);
        }
    }
    st.sccs
}

#[derive(Clone)]
enum CyclicClosureShape {
    Closure {
        func: String,
        captures: Vec<CoreExpr>,
    },
    NewtypeClosure {
        tag: u32,
        ctor_name: String,
        func: String,
        captures: Vec<CoreExpr>,
    },
}

fn unwrap_trivial_core_expr(mut expr: &CoreExpr) -> &CoreExpr {
    loop {
        match expr {
            CoreExpr::Force(inner) | CoreExpr::Assume { body: inner, .. } => expr = inner,
            CoreExpr::Let {
                name, value, body, ..
            } if matches!(body.as_ref(), CoreExpr::Var(v) if v == name) => {
                let mut fv = BTreeSet::new();
                crate::mcore::collect_free_vars(value, &mut fv);
                if !fv.contains(name) {
                    expr = value;
                } else {
                    return expr;
                }
            }
            CoreExpr::LetRec { bindings, body }
                if bindings.len() == 1
                    && matches!(body.as_ref(), CoreExpr::Var(v) if v == &bindings[0].name) =>
            {
                let mut fv = BTreeSet::new();
                crate::mcore::collect_free_vars(&bindings[0].value, &mut fv);
                if !fv.contains(&bindings[0].name) {
                    expr = &bindings[0].value;
                } else {
                    return expr;
                }
            }
            _ => return expr,
        }
    }
}

fn unwrap_forced_var(expr: &CoreExpr) -> Option<(&str, bool)> {
    match expr {
        CoreExpr::Var(v) => Some((v.as_str(), false)),
        CoreExpr::Force(inner) => match unwrap_trivial_core_expr(inner) {
            CoreExpr::Var(v) => Some((v.as_str(), true)),
            _ => None,
        },
        _ => None,
    }
}

fn extract_cyclic_closure_shape(expr: &CoreExpr) -> Option<CyclicClosureShape> {
    match unwrap_trivial_core_expr(expr) {
        CoreExpr::Closure { func, captures } => Some(CyclicClosureShape::Closure {
            func: func.clone(),
            captures: captures.clone(),
        }),
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } if fields.len() == 1 => match unwrap_trivial_core_expr(&fields[0]) {
            CoreExpr::Closure { func, captures } => Some(CyclicClosureShape::NewtypeClosure {
                tag: *tag,
                ctor_name: ctor_name.clone(),
                func: func.clone(),
                captures: captures.clone(),
            }),
            _ => None,
        },
        CoreExpr::Let {
            name, value, body, ..
        } => {
            let CoreExpr::Closure { func, captures } = unwrap_trivial_core_expr(value) else {
                return None;
            };
            let CoreExpr::MakeCon {
                tag,
                ctor_name,
                fields,
            } = unwrap_trivial_core_expr(body)
            else {
                return None;
            };
            if fields.len() == 1
                && matches!(unwrap_trivial_core_expr(&fields[0]), CoreExpr::Var(v) if v == name)
            {
                Some(CyclicClosureShape::NewtypeClosure {
                    tag: *tag,
                    ctor_name: ctor_name.clone(),
                    func: func.clone(),
                    captures: captures.clone(),
                })
            } else {
                None
            }
        }
        _ => None,
    }
}

fn shift_param_index_set(
    set: &BTreeSet<usize>,
    orig_cap_count: usize,
    new_cap_count: usize,
) -> BTreeSet<usize> {
    set.iter()
        .filter(|&&i| i >= orig_cap_count)
        .map(|&i| i - orig_cap_count + new_cap_count)
        .collect()
}

fn break_cyclic_closure_letrecs_in_expr(
    expr: CoreExpr,
    func_map: &mut BTreeMap<String, CoreFunc>,
    new_funcs: &mut Vec<CoreFunc>,
    counter: &mut usize,
    changed: &mut bool,
) -> CoreExpr {
    let expr = crate::mcore::map_expr_children(expr, &mut |child| {
        break_cyclic_closure_letrecs_in_expr(child, func_map, new_funcs, counter, changed)
    });
    let CoreExpr::LetRec { mut bindings, body } = expr else {
        return expr;
    };
    if bindings.is_empty() {
        return CoreExpr::LetRec { bindings, body };
    }
    let mut name_to_idx = BTreeMap::new();
    for (idx, bind) in bindings.iter().enumerate() {
        if bind.name.is_empty() || name_to_idx.insert(bind.name.clone(), idx).is_some() {
            return CoreExpr::LetRec { bindings, body };
        }
    }
    let mut adj = vec![Vec::new(); bindings.len()];
    for (idx, bind) in bindings.iter().enumerate() {
        let mut fv = BTreeSet::new();
        crate::mcore::collect_free_vars(&bind.value, &mut fv);
        for v in &fv {
            if let Some(&dep) = name_to_idx.get(v) {
                adj[idx].push(dep);
            }
        }
    }
    let sccs = tarjan_sccs(&adj);
    for scc in sccs {
        let is_cyclic = scc.len() > 1 || adj[scc[0]].contains(&scc[0]);
        if !is_cyclic {
            continue;
        }
        let scc_names: BTreeSet<String> = scc.iter().map(|&i| bindings[i].name.clone()).collect();
        let mut shapes: Vec<(usize, CyclicClosureShape)> = Vec::with_capacity(scc.len());
        let mut all_match = true;
        for &idx in &scc {
            if let Some(shape) = extract_cyclic_closure_shape(&bindings[idx].value) {
                let (fn_name, cap_len) = match &shape {
                    CyclicClosureShape::Closure { func, captures }
                    | CyclicClosureShape::NewtypeClosure { func, captures, .. } => {
                        (func.as_str(), captures.len())
                    }
                };
                if func_map
                    .get(fn_name)
                    .is_some_and(|f| f.params.len() >= cap_len)
                {
                    shapes.push((idx, shape));
                } else {
                    all_match = false;
                    break;
                }
            } else {
                all_match = false;
                break;
            }
        }
        if !all_match {
            continue;
        }

        let mut shared_ext_caps: Vec<CoreExpr> = Vec::new();
        let mut shared_ext_types: Vec<ValType> = Vec::new();
        let mut valid_caps = true;
        for (_, shape) in &shapes {
            let (fn_name, captures) = match shape {
                CyclicClosureShape::Closure { func, captures }
                | CyclicClosureShape::NewtypeClosure { func, captures, .. } => (func, captures),
            };
            let orig_fn = &func_map[fn_name];
            for (cidx, cap) in captures.iter().enumerate() {
                let mut fv = BTreeSet::new();
                crate::mcore::collect_free_vars(cap, &mut fv);
                if fv.iter().any(|v| scc_names.contains(v)) {
                    if let Some((target, _)) = unwrap_forced_var(cap)
                        && scc_names.contains(target)
                    {
                        continue;
                    }
                    valid_caps = false;
                    break;
                }
                if !shared_ext_caps.iter().any(|e| e == cap) {
                    shared_ext_caps.push(cap.clone());
                    let ty = orig_fn
                        .param_types
                        .get(cidx)
                        .copied()
                        .unwrap_or_else(|| expr_result_val_type(cap));
                    shared_ext_types.push(ty);
                }
            }
            if !valid_caps {
                break;
            }
        }
        if !valid_caps {
            continue;
        }

        let group_id = *counter;
        *counter += 1;
        let env_param_names: Vec<String> = (0..shared_ext_caps.len())
            .map(|i| format!("__acyc_env_{group_id}_{i}"))
            .collect();
        let env_param_vars: Vec<CoreExpr> = env_param_names
            .iter()
            .map(|n| CoreExpr::Var(n.clone()))
            .collect();

        let mut new_fn_names: BTreeMap<String, String> = BTreeMap::new();
        for (idx, shape) in &shapes {
            let orig_fn_name = match shape {
                CyclicClosureShape::Closure { func, .. }
                | CyclicClosureShape::NewtypeClosure { func, .. } => func,
            };
            let fresh_name = format!("{orig_fn_name}__acyc_{group_id}_{idx}");
            new_fn_names.insert(bindings[*idx].name.clone(), fresh_name);
        }

        for (idx, shape) in &shapes {
            let (orig_fn_name, orig_captures) = match shape {
                CyclicClosureShape::Closure { func, captures }
                | CyclicClosureShape::NewtypeClosure { func, captures, .. } => (func, captures),
            };
            let orig_fn = func_map[orig_fn_name].clone();
            let orig_cap_count = orig_captures.len();
            let new_cap_count = env_param_names.len();

            let mut new_params = env_param_names.clone();
            new_params.extend(orig_fn.params.iter().skip(orig_cap_count).cloned());
            let mut new_param_types = shared_ext_types.clone();
            new_param_types.extend(orig_fn.param_types.iter().skip(orig_cap_count).copied());

            let mut let_wraps: Vec<(String, CoreExpr)> = Vec::new();
            for (cidx, cap) in orig_captures.iter().enumerate() {
                let Some(orig_param) = orig_fn.params.get(cidx) else {
                    continue;
                };
                if let Some((target, was_forced)) = unwrap_forced_var(cap)
                    && let Some(&target_idx) = name_to_idx.get(target)
                    && let Some((_, target_shape)) = shapes.iter().find(|(i, _)| *i == target_idx)
                {
                    let target_fn = new_fn_names[target].clone();
                    let rebuilt = match target_shape {
                        CyclicClosureShape::Closure { .. } => CoreExpr::Closure {
                            func: target_fn,
                            captures: env_param_vars.clone(),
                        },
                        CyclicClosureShape::NewtypeClosure { tag, ctor_name, .. } => {
                            CoreExpr::MakeCon {
                                tag: *tag,
                                ctor_name: ctor_name.clone(),
                                fields: vec![CoreExpr::Closure {
                                    func: target_fn,
                                    captures: env_param_vars.clone(),
                                }],
                            }
                        }
                    };
                    let rhs = if was_forced {
                        CoreExpr::Force(Box::new(rebuilt))
                    } else {
                        rebuilt
                    };
                    let_wraps.push((orig_param.clone(), rhs));
                } else if let Some(ext_pos) = shared_ext_caps.iter().position(|e| e == cap) {
                    let_wraps.push((
                        orig_param.clone(),
                        CoreExpr::Var(env_param_names[ext_pos].clone()),
                    ));
                }
            }

            let mut new_body = orig_fn.body;
            for (pname, rhs) in let_wraps.into_iter().rev() {
                new_body = CoreExpr::Let {
                    name: pname,
                    value: Box::new(rhs),
                    body: Box::new(new_body),
                    purity: Purity::TotalPure,
                };
            }

            let fresh_name = new_fn_names[&bindings[*idx].name].clone();
            let new_fn = CoreFunc {
                name: fresh_name.clone(),
                is_pub: false,
                params: new_params,
                param_types: new_param_types,
                ret_type: orig_fn.ret_type,
                erased_params: shift_param_index_set(
                    &orig_fn.erased_params,
                    orig_cap_count,
                    new_cap_count,
                ),
                unique_params: shift_param_index_set(
                    &orig_fn.unique_params,
                    orig_cap_count,
                    new_cap_count,
                ),
                constraints: orig_fn.constraints,
                assumes: orig_fn.assumes,
                inline_hint: orig_fn.inline_hint,
                purity: orig_fn.purity,
                body: new_body,
            };
            func_map.insert(fresh_name, new_fn.clone());
            new_funcs.push(new_fn);

            let new_rhs = match shape {
                CyclicClosureShape::Closure { .. } => CoreExpr::Closure {
                    func: new_fn_names[&bindings[*idx].name].clone(),
                    captures: shared_ext_caps.clone(),
                },
                CyclicClosureShape::NewtypeClosure { tag, ctor_name, .. } => CoreExpr::MakeCon {
                    tag: *tag,
                    ctor_name: ctor_name.clone(),
                    fields: vec![CoreExpr::Closure {
                        func: new_fn_names[&bindings[*idx].name].clone(),
                        captures: shared_ext_caps.clone(),
                    }],
                },
            };
            bindings[*idx].value = new_rhs;
        }
        *changed = true;
    }

    CoreExpr::LetRec { bindings, body }
}

fn break_cyclic_closure_letrecs(core: &CoreProgram) -> std::borrow::Cow<'_, CoreProgram> {
    let mut func_map: BTreeMap<String, CoreFunc> = core
        .funcs
        .iter()
        .map(|f| (f.name.clone(), f.clone()))
        .collect();
    let mut new_funcs: Vec<CoreFunc> = Vec::new();
    let mut counter = 0usize;
    let mut changed = false;
    let mut updated_funcs: Vec<CoreFunc> = Vec::with_capacity(core.funcs.len());
    for f in &core.funcs {
        let mut f_cloned = f.clone();
        let body = std::mem::replace(&mut f_cloned.body, CoreExpr::UnitLit);
        f_cloned.body = break_cyclic_closure_letrecs_in_expr(
            body,
            &mut func_map,
            &mut new_funcs,
            &mut counter,
            &mut changed,
        );
        updated_funcs.push(f_cloned);
    }
    if !changed {
        return std::borrow::Cow::Borrowed(core);
    }
    updated_funcs.extend(new_funcs);
    let mut out = core.clone();
    out.funcs = updated_funcs;
    std::borrow::Cow::Owned(out)
}

fn lower_letrec_bindings(
    b: &mut FuncBuilder<'_>,
    bindings: &[crate::mcore::CoreRecBinding],
    env: &BTreeMap<String, VReg>,
) -> Result<BTreeMap<String, VReg>, LowerError> {
    if bindings.is_empty() {
        return Ok(env.clone());
    }
    let mut name_to_idx = BTreeMap::new();
    for (idx, bind) in bindings.iter().enumerate() {
        if bind.name.is_empty() {
            return Err(LowerError::new("empty binding name in LetRec"));
        }
        if name_to_idx.insert(bind.name.as_str(), idx).is_some() {
            return Err(LowerError::new(format!(
                "duplicate binding '{}' in LetRec",
                bind.name
            )));
        }
    }
    let mut adj = vec![Vec::new(); bindings.len()];
    let mut fvs = Vec::with_capacity(bindings.len());
    for (idx, bind) in bindings.iter().enumerate() {
        let mut fv = BTreeSet::new();
        crate::mcore::collect_free_vars(&bind.value, &mut fv);
        for v in &fv {
            if let Some(&dep) = name_to_idx.get(v.as_str()) {
                adj[idx].push(dep);
            }
        }
        fvs.push(fv);
    }

    let sccs = tarjan_sccs(&adj);
    let mut cur_env = env.clone();

    for scc in sccs {
        let is_cyclic = scc.len() > 1 || adj[scc[0]].contains(&scc[0]);
        if !is_cyclic {
            let bind = &bindings[scc[0]];
            let mut no_reuse = None;
            cur_env = lower_let_thunk_binding(
                b,
                &bind.name,
                bind.cycle_mode,
                &bind.value,
                &cur_env,
                &mut no_reuse,
            )?;
            continue;
        }

        let scc_names: BTreeSet<&str> = scc.iter().map(|&i| bindings[i].name.as_str()).collect();
        enum PatchSlot<'a> {
            Con {
                cell: VReg,
                fields: &'a [CoreExpr],
            },
            Closure {
                cell: VReg,
                captures: &'a [CoreExpr],
            },
            Thunk {
                cell: VReg,
                cap_names: Vec<String>,
            },
        }
        let zero = b.fresh_vreg();
        b.emit(SsaInst::ConstInt { dst: zero, val: 0 });
        let mut slots = Vec::with_capacity(scc.len());

        for &idx in &scc {
            let bind = &bindings[idx];
            match &bind.value {
                CoreExpr::MakeCon {
                    tag,
                    ctor_name,
                    fields,
                } if con_fields_safe_for_direct_patch(fields, &scc_names) => {
                    let cell = b.fresh_vreg();
                    b.set_seed_type(cell, ValType::HeapPtr);
                    b.set_exc_fact(cell, LocalExcFact::whnf());
                    if let Some(info) = b.ctors.get(ctor_name) {
                        b.alloc_ctor_fields.insert(cell, info.field_types.clone());
                    }
                    b.emit(SsaInst::AllocCon {
                        dst: cell,
                        tag: *tag,
                        fields: vec![zero; fields.len()],
                        is_local: false,
                    });
                    b.emit(SsaInst::MakeImmortal { obj: cell });
                    cur_env.insert(bind.name.clone(), cell);
                    slots.push(PatchSlot::Con { cell, fields });
                }
                CoreExpr::Closure { func, captures } => {
                    let cell = b.fresh_vreg();
                    b.set_seed_type(cell, ValType::HeapPtr);
                    b.set_exc_fact(cell, LocalExcFact::closure(func.clone()));
                    b.emit(SsaInst::MakeClosure {
                        dst: cell,
                        func: func.clone(),
                        captures: vec![zero; captures.len()],
                    });
                    b.emit(SsaInst::MakeImmortal { obj: cell });
                    cur_env.insert(bind.name.clone(), cell);
                    slots.push(PatchSlot::Closure { cell, captures });
                }
                other => {
                    if bind.cycle_mode == crate::mcore::CycleMode::StrictCycleError {
                        return Err(LowerError::new(format!(
                            "unbound variable '{}' in strict cyclic LetRec",
                            bind.name
                        )));
                    }
                    let cell = b.fresh_vreg();
                    b.set_seed_type(cell, ValType::HeapPtr);
                    let (fn_name, cap_names, _cap_regs) =
                        outline_blackhole_thunk(b, other, &cur_env, &scc_names);
                    b.emit(SsaInst::AllocThunk {
                        dst: cell,
                        func: fn_name,
                        captures: vec![zero; cap_names.len()],
                        result_traced: thunk_result_traced(other),
                    });
                    b.emit(SsaInst::MakeImmortal { obj: cell });
                    cur_env.insert(bind.name.clone(), cell);
                    slots.push(PatchSlot::Thunk { cell, cap_names });
                }
            }
        }

        for slot in slots {
            match slot {
                PatchSlot::Con { cell, fields } => {
                    for (fidx, fexpr) in fields.iter().enumerate() {
                        let reg = lower_val_expr(b, fexpr, &cur_env, None)?;
                        b.emit(SsaInst::StoreField {
                            obj: cell,
                            byte_offset: 16 + fidx * 8,
                            val: reg,
                        });
                    }
                }
                PatchSlot::Closure { cell, captures } => {
                    for (cidx, cexpr) in captures.iter().enumerate() {
                        let reg = lower_val_expr(b, cexpr, &cur_env, None)?;
                        b.emit(SsaInst::StoreField {
                            obj: cell,
                            byte_offset: 32 + cidx * 8,
                            val: reg,
                        });
                    }
                }
                PatchSlot::Thunk { cell, cap_names } => {
                    for (cidx, cname) in cap_names.iter().enumerate() {
                        let reg = cur_env[cname];
                        b.emit(SsaInst::StoreField {
                            obj: cell,
                            byte_offset: 24 + cidx * 8,
                            val: reg,
                        });
                    }
                }
            }
        }
    }

    Ok(cur_env)
}

fn maybe_emit_reuse(
    b: &mut FuncBuilder<'_>,
    scrut_reg: VReg,
    arity: usize,
    body: &CoreExpr,
    dups: &[VReg],
) -> Option<(VReg, usize)> {
    if arity > 0 && contains_matching_alloc(body, arity) {
        let tok = b.fresh_vreg();
        b.emit(SsaInst::DropReuse {
            dst_token: tok,
            src: scrut_reg,
            arity,
        });
        if !dups.is_empty() {
            let zero = b.fresh_vreg();
            let is_shared = b.fresh_vreg();
            b.emit(SsaInst::ConstInt { dst: zero, val: 0 });
            b.emit(SsaInst::BinOp {
                dst: is_shared,
                op: PrimOp::Eq,
                lhs: tok,
                rhs: zero,
            });
            let dup_bb = b.new_block(Vec::new());
            let cont_bb = b.new_block(Vec::new());
            b.set_term(SsaTerm::CondBr {
                cond: is_shared,
                then_target: dup_bb,
                then_args: Vec::new(),
                else_target: cont_bb,
                else_args: Vec::new(),
            });
            b.cur_bb = dup_bb;
            for &f_reg in dups {
                b.emit(SsaInst::Dup { src: f_reg });
            }
            b.set_term(SsaTerm::Br {
                target: cont_bb,
                args: Vec::new(),
            });
            b.cur_bb = cont_bb;
        }
        Some((tok, arity))
    } else {
        None
    }
}

fn contains_matching_alloc(expr: &CoreExpr, arity: usize) -> bool {
    match expr {
        CoreExpr::MakeCon { fields, .. } => fields.len() <= arity && !fields.is_empty(),
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            contains_matching_alloc(value, arity) || contains_matching_alloc(body, arity)
        }
        CoreExpr::Force(inner) | CoreExpr::Assume { body: inner, .. } => {
            contains_matching_alloc(inner, arity)
        }
        CoreExpr::If {
            then_br, else_br, ..
        } => contains_matching_alloc(then_br, arity) || contains_matching_alloc(else_br, arity),
        CoreExpr::App { args, .. } | CoreExpr::CallClosure { args, .. } => {
            args.iter().any(|a| contains_matching_alloc(a, arity))
        }
        _ => false,
    }
}

fn lower_val_expr(
    b: &mut FuncBuilder<'_>,
    expr: &CoreExpr,
    env: &BTreeMap<String, VReg>,
    reuse_token: Option<(VReg, usize)>,
) -> Result<VReg, LowerError> {
    match expr {
        CoreExpr::Var(name) => {
            if let Some(&r) = env.get(name) {
                Ok(r)
            } else if b.fn_env.is_zero_arity(name) {
                let dst = b.fresh_vreg();
                b.emit(SsaInst::Call {
                    dst,
                    func: name.clone(),
                    args: Vec::new(),
                });
                if b.exc_should_check_func(name) {
                    emit_exc_unwind_check(b);
                }
                Ok(dst)
            } else if b.fn_env.arity(name).is_some_and(|a| a > 0) {
                let dst = b.fresh_vreg();
                b.set_exc_fact(dst, LocalExcFact::closure(name.clone()));
                b.emit(SsaInst::MakeClosure {
                    dst,
                    func: name.clone(),
                    captures: Vec::new(),
                });
                Ok(dst)
            } else {
                Err(LowerError::new(format!("unbound variable '{name}'")))
            }
        }
        CoreExpr::IntLit(v) => {
            let dst = b.fresh_vreg();
            b.set_exc_fact(dst, LocalExcFact::whnf());
            b.emit(SsaInst::ConstInt { dst, val: *v });
            Ok(dst)
        }
        CoreExpr::BoolLit(v) => {
            let dst = b.fresh_vreg();
            b.set_exc_fact(dst, LocalExcFact::whnf());
            b.emit(SsaInst::ConstBool { dst, val: *v });
            Ok(dst)
        }
        CoreExpr::StrLit(s) => {
            let dst = b.fresh_vreg();
            b.set_exc_fact(dst, LocalExcFact::whnf());
            b.emit(SsaInst::ConstStr {
                dst,
                text: s.clone(),
            });
            Ok(dst)
        }
        CoreExpr::HostOpaqueLit { type_tag, handle } => {
            let dst = b.fresh_vreg();
            b.set_seed_type(dst, ValType::HostOpaque);
            b.set_exc_fact(dst, LocalExcFact::whnf());
            b.emit(SsaInst::HostOpaqueLit {
                dst,
                type_tag: type_tag.clone(),
                handle: *handle,
            });
            Ok(dst)
        }
        CoreExpr::BigIntLit { neg, words } => {
            if words.len() > 64 {
                return Err(LowerError::new(format!(
                    "BigIntLit words length {} exceeds limit 64 (< 2^4096)",
                    words.len()
                )));
            }
            let dst = b.fresh_vreg();
            b.set_seed_type(dst, ValType::SmallInt);
            b.set_exc_fact(dst, LocalExcFact::whnf());
            b.emit(SsaInst::BigIntLit {
                dst,
                neg: *neg,
                words: words.clone(),
            });
            Ok(dst)
        }
        CoreExpr::FloatLit(bits) => {
            let dst = b.fresh_vreg();
            b.set_seed_type(dst, ValType::Float64);
            b.set_exc_fact(dst, LocalExcFact::whnf());
            b.emit(SsaInst::ConstFloat { dst, bits: *bits });
            Ok(dst)
        }
        CoreExpr::UnitLit | CoreExpr::Erased => {
            let dst = b.fresh_vreg();
            b.set_exc_fact(dst, LocalExcFact::whnf());
            b.emit(SsaInst::ConstInt { dst, val: 0 });
            Ok(dst)
        }
        CoreExpr::Force(inner) => {
            let src = lower_val_expr(b, inner, env, reuse_token)?;
            let src_fact = b.exc_fact(src).clone();
            let may_throw = b.exc_force_may_throw(src);
            let dst = b.fresh_vreg();
            let dst_fact = if let Some(target) = src_fact.closure_target {
                LocalExcFact::closure(target)
            } else if src_fact.whnf {
                LocalExcFact::whnf()
            } else {
                LocalExcFact::unknown()
            };
            b.set_exc_fact(dst, dst_fact);
            b.emit(SsaInst::Force { dst, src });
            let root = b.forced_from.get(&src).copied().unwrap_or(src);
            b.forced_from.insert(dst, root);
            if may_throw {
                emit_exc_unwind_check(b);
            }
            Ok(dst)
        }
        CoreExpr::Assume { body: inner, .. } => lower_val_expr(b, inner, env, reuse_token),
        CoreExpr::Let {
            name, value, body, ..
        } => {
            let mut rt = reuse_token;
            let val_tok = take_matching_reuse(&mut rt, value);
            let v_reg = lower_val_expr(b, value, env, val_tok)?;
            let mut next_env = env.clone();
            next_env.insert(name.clone(), v_reg);
            lower_val_expr(b, body, &next_env, rt)
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            let mut rt = reuse_token;
            let next_env = lower_let_thunk_binding(b, name, *cycle_mode, value, env, &mut rt)?;
            lower_val_expr(b, body, &next_env, rt)
        }
        CoreExpr::LetRec { bindings, body } => {
            let next_env = lower_letrec_bindings(b, bindings, env)?;
            lower_val_expr(b, body, &next_env, reuse_token)
        }
        CoreExpr::Prim { op, args } => {
            if matches!(
                op,
                PrimOp::Neg
                    | PrimOp::BitNot
                    | PrimOp::FNeg
                    | PrimOp::FSqrt
                    | PrimOp::FAbs
                    | PrimOp::IntToFloat
                    | PrimOp::FloatToInt
                    | PrimOp::FRound32
                    | PrimOp::StrLen
                    | PrimOp::CharToStr
                    | PrimOp::IntToStr
                    | PrimOp::RefNew
                    | PrimOp::RefGet
                    | PrimOp::ArrayLen
                    | PrimOp::BytesNew
                    | PrimOp::BytesLen
                    | PrimOp::ExactIsSmall
                    | PrimOp::ExactSmallVal
                    | PrimOp::ExactFromSmall
            ) {
                if args.len() != 1 {
                    return Err(LowerError::new("unary prim expects 1 arg"));
                }
                let a = lower_val_expr(b, &args[0], env, None)?;
                let dst = b.fresh_vreg();
                b.set_exc_fact(dst, LocalExcFact::whnf());
                b.emit(SsaInst::UnOp {
                    dst,
                    op: *op,
                    arg: a,
                });
                return Ok(dst);
            }
            if *op == PrimOp::BytesCopy {
                if args.len() != 5 {
                    return Err(LowerError::new("BytesCopy expects 5 args"));
                }
                let dst_bytes = lower_val_expr(b, &args[0], env, None)?;
                let dst_off = lower_val_expr(b, &args[1], env, None)?;
                let src_bytes = lower_val_expr(b, &args[2], env, None)?;
                let src_off = lower_val_expr(b, &args[3], env, None)?;
                let len = lower_val_expr(b, &args[4], env, None)?;
                let dst = b.fresh_vreg();
                b.set_exc_fact(dst, LocalExcFact::whnf());
                b.emit(SsaInst::BytesCopy {
                    dst,
                    dst_bytes,
                    dst_off,
                    src_bytes,
                    src_off,
                    len,
                });
                return Ok(dst);
            }
            if *op == PrimOp::BytesFill {
                if args.len() != 4 {
                    return Err(LowerError::new("BytesFill expects 4 args"));
                }
                let dst_bytes = lower_val_expr(b, &args[0], env, None)?;
                let off = lower_val_expr(b, &args[1], env, None)?;
                let len = lower_val_expr(b, &args[2], env, None)?;
                let byte_val = lower_val_expr(b, &args[3], env, None)?;
                let dst = b.fresh_vreg();
                b.set_exc_fact(dst, LocalExcFact::whnf());
                b.emit(SsaInst::BytesFill {
                    dst,
                    dst_bytes,
                    off,
                    len,
                    byte_val,
                });
                return Ok(dst);
            }
            if matches!(
                op,
                PrimOp::StrSlice | PrimOp::ArraySet | PrimOp::BytesSet | PrimOp::BytesSetU32
            ) {
                if args.len() != 3 {
                    return Err(LowerError::new("ternary prim expects 3 args"));
                }
                let arg0 = lower_val_expr(b, &args[0], env, None)?;
                let arg1 = lower_val_expr(b, &args[1], env, None)?;
                let arg2 = lower_val_expr(b, &args[2], env, None)?;
                let dst = b.fresh_vreg();
                b.set_exc_fact(dst, LocalExcFact::whnf());
                b.emit(SsaInst::TriOp {
                    dst,
                    op: *op,
                    arg0,
                    arg1,
                    arg2,
                });
                return Ok(dst);
            }
            if args.len() != 2 {
                return Err(LowerError::new("binary prim expects 2 args"));
            }
            let lhs = lower_val_expr(b, &args[0], env, None)?;
            let rhs = lower_val_expr(b, &args[1], env, None)?;
            let dst = b.fresh_vreg();
            b.set_exc_fact(dst, LocalExcFact::whnf());
            b.emit(SsaInst::BinOp {
                dst,
                op: *op,
                lhs,
                rhs,
            });
            Ok(dst)
        }
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => {
            let mut fregs = Vec::with_capacity(fields.len());
            for f in fields {
                fregs.push(lower_val_expr(b, f, env, None)?);
            }
            let dst = b.fresh_vreg();
            b.set_exc_fact(dst, LocalExcFact::whnf());
            if let Some(info) = b.ctors.get(ctor_name) {
                b.alloc_ctor_fields.insert(dst, info.field_types.clone());
            }
            if let Some((tok, max_arity)) = reuse_token
                && fregs.len() <= max_arity
                && !fregs.is_empty()
            {
                b.stats.reuse_allocs += 1;
                b.emit(SsaInst::AllocReuse {
                    dst,
                    token: tok,
                    tag: *tag,
                    fields: fregs,
                    guaranteed_unique: false,
                });
                return Ok(dst);
            }
            b.emit(SsaInst::AllocCon {
                dst,
                tag: *tag,
                fields: fregs,
                is_local: false,
            });
            Ok(dst)
        }
        CoreExpr::App { func, args, .. } => {
            let mut rt = reuse_token;
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                let tok = take_matching_reuse(&mut rt, a);
                arg_regs.push(lower_val_expr(b, a, env, tok)?);
            }
            let dst = b.fresh_vreg();
            b.emit(SsaInst::Call {
                dst,
                func: func.clone(),
                args: arg_regs,
            });
            if b.exc_should_check_func(func) {
                emit_exc_unwind_check(b);
            }
            Ok(dst)
        }
        CoreExpr::BuiltinCall { name, args } => {
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                arg_regs.push(lower_val_expr(b, a, env, None)?);
            }
            let dst = b.fresh_vreg();
            b.emit(SsaInst::Builtin {
                dst,
                name: name.clone(),
                args: arg_regs,
            });
            if b.in_checked_context {
                emit_exc_unwind_check(b);
            }
            Ok(dst)
        }
        CoreExpr::Closure { func, captures } => {
            let mut cap_regs = Vec::with_capacity(captures.len());
            for c in captures {
                cap_regs.push(lower_val_expr(b, c, env, None)?);
            }
            let dst = b.fresh_vreg();
            b.set_exc_fact(dst, LocalExcFact::closure(func.clone()));
            b.emit(SsaInst::MakeClosure {
                dst,
                func: func.clone(),
                captures: cap_regs,
            });
            Ok(dst)
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            let mut rt = reuse_token;
            let c_reg = lower_val_expr(b, closure, env, None)?;
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                let tok = take_matching_reuse(&mut rt, a);
                arg_regs.push(lower_val_expr(b, a, env, tok)?);
            }
            let dst = b.fresh_vreg();
            b.emit(SsaInst::ApplyClosure {
                dst,
                closure: c_reg,
                args: arg_regs,
            });
            if b.exc_call_closure_may_throw(c_reg) {
                emit_exc_unwind_check(b);
            }
            Ok(dst)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let c_reg = lower_val_expr(b, cond, env, None)?;
            let res_reg = b.fresh_vreg();
            let then_bb = b.new_block(Vec::new());
            let else_bb = b.new_block(Vec::new());
            let join_bb = b.new_block(vec![res_reg]);

            b.set_term(SsaTerm::CondBr {
                cond: c_reg,
                then_target: then_bb,
                then_args: Vec::new(),
                else_target: else_bb,
                else_args: Vec::new(),
            });

            b.cur_bb = then_bb;
            let t_reg = lower_val_expr(b, then_br, env, reuse_token)?;
            b.set_term(SsaTerm::Br {
                target: join_bb,
                args: vec![t_reg],
            });

            b.cur_bb = else_bb;
            let e_reg = lower_val_expr(b, else_br, env, reuse_token)?;
            b.set_term(SsaTerm::Br {
                target: join_bb,
                args: vec![e_reg],
            });

            let merged = b.exc_fact(t_reg).merge(b.exc_fact(e_reg));
            b.set_exc_fact(res_reg, merged);
            b.cur_bb = join_bb;
            Ok(res_reg)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let s_reg = lower_val_expr(b, scrutinee, env, None)?;
            let tag_reg = b.fresh_vreg();
            b.emit(SsaInst::LoadTag {
                dst: tag_reg,
                src: s_reg,
            });
            let res_reg = b.fresh_vreg();
            let join_bb = b.new_block(vec![res_reg]);
            let mut cur_bb = b.cur_bb;

            let mut merged_fact: Option<LocalExcFact> = None;
            for alt in alts {
                let alt_bb = b.new_block(Vec::new());
                let next_bb = b.new_block(Vec::new());
                let expected_tag = b.fresh_vreg();
                let cond_reg = b.fresh_vreg();
                b.cur_bb = cur_bb;
                b.emit(SsaInst::ConstInt {
                    dst: expected_tag,
                    val: alt.tag as i64,
                });
                b.emit(SsaInst::BinOp {
                    dst: cond_reg,
                    op: PrimOp::Eq,
                    lhs: tag_reg,
                    rhs: expected_tag,
                });
                b.set_term(SsaTerm::CondBr {
                    cond: cond_reg,
                    then_target: alt_bb,
                    then_args: Vec::new(),
                    else_target: next_bb,
                    else_args: Vec::new(),
                });

                b.cur_bb = alt_bb;
                let mut alt_env = env.clone();
                let ctor_fields = b.ctors.get(&alt.ctor_name).map(|c| &c.field_types);
                let loaded_fields: Vec<VReg> = alt
                    .bindings
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, binding)| {
                        let f_reg = b.fresh_vreg();
                        let field_ty = ctor_fields
                            .and_then(|ft| ft.get(idx))
                            .copied()
                            .unwrap_or(ValType::Unknown);
                        b.set_seed_type(f_reg, field_ty);
                        b.emit(SsaInst::LoadField {
                            dst: f_reg,
                            src: s_reg,
                            index: idx,
                        });
                        b.field_from.insert(f_reg, s_reg);
                        alt_env.insert(binding.clone(), f_reg);
                        occurs_in(binding, &alt.body).then_some(f_reg)
                    })
                    .collect();
                let scrut_reused = is_scrutinee_reused(
                    s_reg,
                    env,
                    &alt.bindings,
                    &alt.body,
                    &b.forced_from,
                    &b.field_from,
                );
                let reuse = if scrut_reused || alt.tag == crate::mcore::TAG_EVIDENCE_VEC {
                    None
                } else {
                    maybe_emit_reuse(b, s_reg, alt.bindings.len(), &alt.body, &loaded_fields)
                };
                let val = lower_val_expr(b, &alt.body, &alt_env, reuse)?;
                let v_fact = b.exc_fact(val).clone();
                merged_fact = Some(match merged_fact {
                    Some(m) => m.merge(&v_fact),
                    None => v_fact,
                });
                b.set_term(SsaTerm::Br {
                    target: join_bb,
                    args: vec![val],
                });
                cur_bb = next_bb;
            }

            b.cur_bb = cur_bb;
            let def_val = if let Some(d) = default {
                lower_val_expr(b, d, env, reuse_token)?
            } else {
                let z = b.fresh_vreg();
                b.set_exc_fact(z, LocalExcFact::whnf());
                b.emit(SsaInst::ConstInt { dst: z, val: 0 });
                z
            };
            let d_fact = b.exc_fact(def_val).clone();
            merged_fact = Some(match merged_fact {
                Some(m) => m.merge(&d_fact),
                None => d_fact,
            });
            b.set_exc_fact(res_reg, merged_fact.unwrap_or_else(LocalExcFact::unknown));
            b.set_term(SsaTerm::Br {
                target: join_bb,
                args: vec![def_val],
            });
            b.cur_bb = join_bb;
            Ok(res_reg)
        }
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            let mut j_regs = Vec::with_capacity(params.len());
            let mut j_env = env.clone();
            for p in params {
                let r = b.fresh_vreg();
                j_regs.push(r);
                j_env.insert(p.clone(), r);
            }
            let j_bb = b.new_block(j_regs);
            let res_reg = b.fresh_vreg();
            let after_bb = b.new_block(vec![res_reg]);
            b.joins.insert(name.clone(), j_bb);

            let saved = b.cur_bb;
            b.cur_bb = j_bb;
            let j_val = lower_val_expr(b, body, &j_env, None)?;
            b.set_term(SsaTerm::Br {
                target: after_bb,
                args: vec![j_val],
            });

            b.cur_bb = saved;
            let c_val = lower_val_expr(b, cont, env, reuse_token)?;
            b.set_term(SsaTerm::Br {
                target: after_bb,
                args: vec![c_val],
            });

            b.cur_bb = after_bb;
            Ok(res_reg)
        }
        CoreExpr::Jump { name, args } => {
            let Some(j_bb) = b.joins.get(name).copied() else {
                return Err(LowerError::new(format!("unknown join point '{name}'")));
            };
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                arg_regs.push(lower_val_expr(b, a, env, None)?);
            }
            b.set_term(SsaTerm::Br {
                target: j_bb,
                args: arg_regs,
            });
            let dead_bb = b.new_block(Vec::new());
            b.cur_bb = dead_bb;
            Ok(b.fresh_vreg())
        }
        CoreExpr::HostCall { eff, op, args } => {
            let decl = find_host_effect(b.host_effects, eff.as_deref(), op).ok_or_else(|| {
                LowerError::new(format!(
                    "undeclared host effect operation '{op}' in '{}'",
                    b.func_name
                ))
            })?;
            if args.len() != decl.params.len() {
                return Err(LowerError::new(format!(
                    "host effect '{op}' expected {} argument(s), got {}",
                    decl.params.len(),
                    args.len()
                )));
            }
            let mut arg_regs = Vec::with_capacity(args.len());
            for a in args {
                arg_regs.push(lower_val_expr(b, a, env, None)?);
            }
            let dst = b.fresh_vreg();
            b.set_seed_type(dst, decl.ret);
            b.emit(SsaInst::HostCall {
                dst,
                eff: decl.eff.clone(),
                op: decl.op.clone(),
                import_module: decl.import_module.clone(),
                import_name: decl.import_name.clone(),
                args: arg_regs,
                arg_types: decl.params.clone(),
                ret_type: decl.ret,
                purity: decl.purity,
                metered: decl.metered,
            });
            if b.in_checked_context {
                emit_exc_unwind_check(b);
            }
            Ok(dst)
        }
        CoreExpr::Perform { op, .. } => Err(LowerError::new(format!(
            "unhandled algebraic effect operation '{op}' in '{}'",
            b.func_name
        ))),
        CoreExpr::Handle { .. } | CoreExpr::Resume(_) => Err(LowerError::new(
            "unlowered algebraic effect handle/resume reached mSSA",
        )),
        CoreExpr::While { cond, body } => {
            let hdr_bb = b.new_block(Vec::new());
            let body_bb = b.new_block(Vec::new());
            let exit_bb = b.new_block(Vec::new());
            b.set_term(SsaTerm::Br {
                target: hdr_bb,
                args: Vec::new(),
            });

            b.cur_bb = hdr_bb;
            let cond_v = lower_val_expr(b, cond, env, None)?;
            b.set_term(SsaTerm::CondBr {
                cond: cond_v,
                then_target: body_bb,
                then_args: Vec::new(),
                else_target: exit_bb,
                else_args: Vec::new(),
            });

            b.cur_bb = body_bb;
            let _ = lower_val_expr(b, body, env, None)?;
            b.set_term(SsaTerm::Br {
                target: hdr_bb,
                args: Vec::new(),
            });

            b.cur_bb = exit_bb;
            let unit = b.fresh_vreg();
            b.set_exc_fact(unit, LocalExcFact::whnf());
            b.emit(SsaInst::ConstInt { dst: unit, val: 0 });
            Ok(unit)
        }
        CoreExpr::Throw(inner) => {
            let exc_reg = lower_val_expr(b, inner, env, None)?;
            if !b.is_reachable_func {
                b.set_term(SsaTerm::Trap);
            } else {
                b.emit(SsaInst::ExcThrow { val: exc_reg });
                if let Some(&catch_bb) = b.catch_stack.last() {
                    b.set_term(SsaTerm::Br {
                        target: catch_bb,
                        args: Vec::new(),
                    });
                } else {
                    let z = b.fresh_vreg();
                    b.emit(SsaInst::ConstInt { dst: z, val: 0 });
                    b.set_term(SsaTerm::Return { val: z });
                }
            }
            let dead_bb = b.new_block(Vec::new());
            b.cur_bb = dead_bb;
            Ok(b.fresh_vreg())
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            if !b.exc_expr_may_throw(body, env) {
                return lower_val_expr(b, body, env, reuse_token);
            }
            let catch_bb = b.new_block(Vec::new());
            let res_reg = b.fresh_vreg();
            let join_bb = b.new_block(vec![res_reg]);
            b.catch_stack.push(catch_bb);
            let try_val = lower_val_expr(b, body, env, None)?;
            b.catch_stack.pop();
            b.set_term(SsaTerm::Br {
                target: join_bb,
                args: vec![try_val],
            });

            b.cur_bb = catch_bb;
            let exc_reg = b.fresh_vreg();
            b.emit(SsaInst::ExcTake { dst: exc_reg });
            let mut h_env = env.clone();
            h_env.insert(catch_var.clone(), exc_reg);
            let h_val = lower_val_expr(b, handler, &h_env, reuse_token)?;
            b.set_term(SsaTerm::Br {
                target: join_bb,
                args: vec![h_val],
            });

            let merged = b.exc_fact(try_val).merge(b.exc_fact(h_val));
            b.set_exc_fact(res_reg, merged);
            b.cur_bb = join_bb;
            Ok(res_reg)
        }
        CoreExpr::RecordMake { .. } | CoreExpr::RecordGet { .. } | CoreExpr::RecordSet { .. } => {
            Err(LowerError::new(
                "unlowered record expression reached mSSA lowering",
            ))
        }
    }
}

fn emit_exc_unwind_check(b: &mut FuncBuilder<'_>) {
    let flag = b.fresh_vreg();
    b.set_seed_type(flag, ValType::Scalar);
    b.emit(SsaInst::ExcCheck { dst: flag });
    let exc_bb = b.new_block(Vec::new());
    let ok_bb = b.new_block(Vec::new());
    b.set_term(SsaTerm::CondBr {
        cond: flag,
        then_target: exc_bb,
        then_args: Vec::new(),
        else_target: ok_bb,
        else_args: Vec::new(),
    });
    b.cur_bb = exc_bb;
    if let Some(&catch_bb) = b.catch_stack.last() {
        b.set_term(SsaTerm::Br {
            target: catch_bb,
            args: Vec::new(),
        });
    } else {
        let zero = b.fresh_vreg();
        b.emit(SsaInst::ConstInt { dst: zero, val: 0 });
        b.set_term(SsaTerm::Return { val: zero });
    }
    b.cur_bb = ok_bb;
}

fn if_convert_diamonds(func: &mut SsaFunc, stats: &mut OptimizationStats) {
    for bb_idx in 0..func.blocks.len() {
        let SsaTerm::CondBr {
            cond,
            then_target,
            then_args,
            else_target,
            else_args,
        } = func.blocks[bb_idx].term.clone()
        else {
            continue;
        };
        if !then_args.is_empty() || !else_args.is_empty() || then_target == else_target {
            continue;
        }
        let then_bb = &func.blocks[then_target];
        let else_bb = &func.blocks[else_target];
        let (
            SsaTerm::Br {
                target: jt1,
                args: ja1,
            },
            SsaTerm::Br {
                target: jt2,
                args: ja2,
            },
        ) = (&then_bb.term, &else_bb.term)
        else {
            continue;
        };
        if jt1 != jt2 || ja1.len() != 1 || ja2.len() != 1 {
            continue;
        }
        if !is_pure_inline_block(&then_bb.insts) || !is_pure_inline_block(&else_bb.insts) {
            continue;
        }
        let then_insts = then_bb.insts.clone();
        let else_insts = else_bb.insts.clone();
        let then_val = ja1[0];
        let else_val = ja2[0];
        let join_target = *jt1;
        let dst = func.num_vregs;
        func.num_vregs += 1;
        func.vreg_types.push(ValType::Unknown);

        let cur = &mut func.blocks[bb_idx];
        cur.insts.extend(then_insts);
        cur.insts.extend(else_insts);
        cur.insts.push(SsaInst::Select {
            dst,
            cond,
            then_val,
            else_val,
        });
        cur.term = SsaTerm::Br {
            target: join_target,
            args: vec![dst],
        };
        stats.branches_eliminated += 1;
    }
}

fn is_pure_inline_block(insts: &[SsaInst]) -> bool {
    insts.len() <= 2 && insts.iter().all(is_pure_hoistable_inst)
}

fn term_targets(term: &SsaTerm) -> Vec<BlockId> {
    match term {
        SsaTerm::Br { target, .. } => vec![*target],
        SsaTerm::CondBr {
            then_target,
            else_target,
            ..
        } => vec![*then_target, *else_target],
        _ => Vec::new(),
    }
}

fn compute_reachable_blocks(blocks: &[SsaBlock]) -> Vec<bool> {
    let mut reachable = vec![false; blocks.len()];
    if blocks.is_empty() {
        return reachable;
    }
    let mut stack = vec![0usize];
    reachable[0] = true;
    while let Some(bb_idx) = stack.pop() {
        for next in term_targets(&blocks[bb_idx].term) {
            if next < blocks.len() && !reachable[next] {
                reachable[next] = true;
                stack.push(next);
            }
        }
    }
    reachable
}

fn is_pure_hoistable_inst(inst: &SsaInst) -> bool {
    match inst {
        SsaInst::ConstInt { .. }
        | SsaInst::ConstBool { .. }
        | SsaInst::ConstTaggedInt { .. }
        | SsaInst::TagImm63 { .. }
        | SsaInst::UntagImm63 { .. }
        | SsaInst::Select { .. }
        | SsaInst::Copy { .. } => true,
        SsaInst::UnOp { op, .. } => matches!(
            op,
            PrimOp::Neg
                | PrimOp::BitNot
                | PrimOp::FNeg
                | PrimOp::FSqrt
                | PrimOp::FAbs
                | PrimOp::IntToFloat
                | PrimOp::FloatToInt
                | PrimOp::FRound32
                | PrimOp::StrLen
        ),
        SsaInst::TriOp { .. } => false,
        SsaInst::BinOp { op, .. } => matches!(
            op,
            PrimOp::Add
                | PrimOp::Sub
                | PrimOp::Mul
                | PrimOp::Eq
                | PrimOp::Ne
                | PrimOp::Lt
                | PrimOp::Le
                | PrimOp::Gt
                | PrimOp::Ge
        ),
        _ => false,
    }
}

fn inst_dst_mut(inst: &mut SsaInst) -> Option<&mut VReg> {
    match inst {
        SsaInst::ConstInt { dst, .. }
        | SsaInst::ConstBool { dst, .. }
        | SsaInst::ConstStr { dst, .. }
        | SsaInst::HostOpaqueLit { dst, .. }
        | SsaInst::BigIntLit { dst, .. }
        | SsaInst::ConstFloat { dst, .. }
        | SsaInst::TriOp { dst, .. }
        | SsaInst::BytesCopy { dst, .. }
        | SsaInst::BytesFill { dst, .. }
        | SsaInst::BinOp { dst, .. }
        | SsaInst::UnOp { dst, .. }
        | SsaInst::Select { dst, .. }
        | SsaInst::AllocCon { dst, .. }
        | SsaInst::DropReuse { dst_token: dst, .. }
        | SsaInst::AllocReuse { dst, .. }
        | SsaInst::LoadTag { dst, .. }
        | SsaInst::LoadField { dst, .. }
        | SsaInst::Call { dst, .. }
        | SsaInst::MakeClosure { dst, .. }
        | SsaInst::MakeBounceClosure { dst, .. }
        | SsaInst::AllocThunk { dst, .. }
        | SsaInst::Force { dst, .. }
        | SsaInst::ClosureFlags { dst, .. }
        | SsaInst::ApplyClosure { dst, .. }
        | SsaInst::ApplyClosureStep { dst, .. }
        | SsaInst::ApplyBounce { dst, .. }
        | SsaInst::Builtin { dst, .. }
        | SsaInst::HostCall { dst, .. }
        | SsaInst::Copy { dst, .. }
        | SsaInst::BoxInt { dst, .. }
        | SsaInst::BoxF64 { dst, .. }
        | SsaInst::UnboxInt { dst, .. }
        | SsaInst::UnboxF64 { dst, .. }
        | SsaInst::DecodeBits { dst, .. }
        | SsaInst::ConstTaggedInt { dst, .. }
        | SsaInst::TagImm63 { dst, .. }
        | SsaInst::UntagImm63 { dst, .. }
        | SsaInst::SimdSplat { dst, .. }
        | SsaInst::SimdIota { dst, .. }
        | SsaInst::SimdLoad { dst, .. }
        | SsaInst::SimdBinOp { dst, .. }
        | SsaInst::SimdReduce { dst, .. }
        | SsaInst::SimdExtractLane { dst, .. }
        | SsaInst::ExcCheck { dst }
        | SsaInst::ExcTake { dst } => Some(dst),
        SsaInst::Dup { .. }
        | SsaInst::Drop { .. }
        | SsaInst::StoreField { .. }
        | SsaInst::MakeImmortal { .. }
        | SsaInst::SimdStore { .. }
        | SsaInst::ExcThrow { .. } => None,
    }
}

fn inst_dst(inst: &SsaInst) -> Option<VReg> {
    match inst {
        SsaInst::ConstInt { dst, .. }
        | SsaInst::ConstBool { dst, .. }
        | SsaInst::ConstStr { dst, .. }
        | SsaInst::HostOpaqueLit { dst, .. }
        | SsaInst::BigIntLit { dst, .. }
        | SsaInst::ConstFloat { dst, .. }
        | SsaInst::TriOp { dst, .. }
        | SsaInst::BytesCopy { dst, .. }
        | SsaInst::BytesFill { dst, .. }
        | SsaInst::BinOp { dst, .. }
        | SsaInst::UnOp { dst, .. }
        | SsaInst::Select { dst, .. }
        | SsaInst::AllocCon { dst, .. }
        | SsaInst::DropReuse { dst_token: dst, .. }
        | SsaInst::AllocReuse { dst, .. }
        | SsaInst::LoadTag { dst, .. }
        | SsaInst::LoadField { dst, .. }
        | SsaInst::Call { dst, .. }
        | SsaInst::MakeClosure { dst, .. }
        | SsaInst::MakeBounceClosure { dst, .. }
        | SsaInst::AllocThunk { dst, .. }
        | SsaInst::Force { dst, .. }
        | SsaInst::ClosureFlags { dst, .. }
        | SsaInst::ApplyClosure { dst, .. }
        | SsaInst::ApplyClosureStep { dst, .. }
        | SsaInst::ApplyBounce { dst, .. }
        | SsaInst::Builtin { dst, .. }
        | SsaInst::HostCall { dst, .. }
        | SsaInst::Copy { dst, .. }
        | SsaInst::BoxInt { dst, .. }
        | SsaInst::BoxF64 { dst, .. }
        | SsaInst::UnboxInt { dst, .. }
        | SsaInst::UnboxF64 { dst, .. }
        | SsaInst::DecodeBits { dst, .. }
        | SsaInst::ConstTaggedInt { dst, .. }
        | SsaInst::TagImm63 { dst, .. }
        | SsaInst::UntagImm63 { dst, .. }
        | SsaInst::SimdSplat { dst, .. }
        | SsaInst::SimdIota { dst, .. }
        | SsaInst::SimdLoad { dst, .. }
        | SsaInst::SimdBinOp { dst, .. }
        | SsaInst::SimdReduce { dst, .. }
        | SsaInst::SimdExtractLane { dst, .. }
        | SsaInst::ExcCheck { dst }
        | SsaInst::ExcTake { dst } => Some(*dst),
        SsaInst::Dup { .. }
        | SsaInst::Drop { .. }
        | SsaInst::StoreField { .. }
        | SsaInst::MakeImmortal { .. }
        | SsaInst::SimdStore { .. }
        | SsaInst::ExcThrow { .. } => None,
    }
}

pub(crate) fn for_each_inst_input<F: FnMut(VReg)>(inst: &SsaInst, mut f: F) {
    match inst {
        SsaInst::ConstInt { .. }
        | SsaInst::ConstBool { .. }
        | SsaInst::ConstStr { .. }
        | SsaInst::HostOpaqueLit { .. }
        | SsaInst::BigIntLit { .. }
        | SsaInst::ConstFloat { .. }
        | SsaInst::ConstTaggedInt { .. }
        | SsaInst::ExcCheck { .. }
        | SsaInst::ExcTake { .. } => {}
        SsaInst::TriOp {
            arg0, arg1, arg2, ..
        } => {
            f(*arg0);
            f(*arg1);
            f(*arg2);
        }
        SsaInst::BytesCopy {
            dst_bytes,
            dst_off,
            src_bytes,
            src_off,
            len,
            ..
        } => {
            f(*dst_bytes);
            f(*dst_off);
            f(*src_bytes);
            f(*src_off);
            f(*len);
        }
        SsaInst::BytesFill {
            dst_bytes,
            off,
            len,
            byte_val,
            ..
        } => {
            f(*dst_bytes);
            f(*off);
            f(*len);
            f(*byte_val);
        }
        SsaInst::UnOp { arg, .. }
        | SsaInst::DropReuse { src: arg, .. }
        | SsaInst::Dup { src: arg }
        | SsaInst::Drop { src: arg }
        | SsaInst::LoadTag { src: arg, .. }
        | SsaInst::LoadField { src: arg, .. }
        | SsaInst::ClosureFlags { closure: arg, .. }
        | SsaInst::ApplyBounce { bounce: arg, .. }
        | SsaInst::Force { src: arg, .. }
        | SsaInst::ExcThrow { val: arg }
        | SsaInst::Copy { src: arg, .. }
        | SsaInst::BoxInt { src: arg, .. }
        | SsaInst::BoxF64 { src: arg, .. }
        | SsaInst::UnboxInt { src: arg, .. }
        | SsaInst::UnboxF64 { src: arg, .. }
        | SsaInst::DecodeBits { src: arg, .. }
        | SsaInst::TagImm63 { src: arg, .. }
        | SsaInst::UntagImm63 { src: arg, .. }
        | SsaInst::SimdSplat { scalar: arg, .. }
        | SsaInst::SimdReduce { vec: arg, .. }
        | SsaInst::SimdExtractLane { vec: arg, .. } => f(*arg),
        SsaInst::AllocThunk { captures, .. } => {
            for c in captures {
                f(*c);
            }
        }
        SsaInst::BinOp { lhs, rhs, .. } | SsaInst::SimdBinOp { lhs, rhs, .. } => {
            f(*lhs);
            f(*rhs);
        }
        SsaInst::SimdLoad {
            base_ptr, index, ..
        } => {
            f(*base_ptr);
            f(*index);
        }
        SsaInst::SimdStore {
            base_ptr,
            index,
            val,
            ..
        } => {
            f(*base_ptr);
            f(*index);
            f(*val);
        }
        SsaInst::StoreField { obj, val, .. } => {
            f(*obj);
            f(*val);
        }
        SsaInst::MakeImmortal { obj } => f(*obj),
        SsaInst::Select {
            cond,
            then_val,
            else_val,
            ..
        } => {
            f(*cond);
            f(*then_val);
            f(*else_val);
        }
        SsaInst::AllocCon { fields, .. }
        | SsaInst::Call { args: fields, .. }
        | SsaInst::MakeClosure {
            captures: fields, ..
        }
        | SsaInst::MakeBounceClosure {
            captures: fields, ..
        }
        | SsaInst::Builtin { args: fields, .. }
        | SsaInst::HostCall { args: fields, .. } => {
            for &v in fields {
                f(v);
            }
        }
        SsaInst::AllocReuse { token, fields, .. } => {
            f(*token);
            for &v in fields {
                f(v);
            }
        }
        SsaInst::ApplyClosure { closure, args, .. }
        | SsaInst::ApplyClosureStep { closure, args, .. } => {
            f(*closure);
            for &v in args {
                f(v);
            }
        }
        SsaInst::SimdIota { .. } => {}
    }
}

fn rewrite_inst_uses_with<F: FnMut(&mut VReg)>(inst: &mut SsaInst, mut sub: F) {
    match inst {
        SsaInst::ConstInt { .. }
        | SsaInst::ConstBool { .. }
        | SsaInst::ConstStr { .. }
        | SsaInst::HostOpaqueLit { .. }
        | SsaInst::BigIntLit { .. }
        | SsaInst::ConstFloat { .. }
        | SsaInst::ConstTaggedInt { .. }
        | SsaInst::ExcCheck { .. }
        | SsaInst::ExcTake { .. } => {}
        SsaInst::TriOp {
            arg0, arg1, arg2, ..
        } => {
            sub(arg0);
            sub(arg1);
            sub(arg2);
        }
        SsaInst::BytesCopy {
            dst_bytes,
            dst_off,
            src_bytes,
            src_off,
            len,
            ..
        } => {
            sub(dst_bytes);
            sub(dst_off);
            sub(src_bytes);
            sub(src_off);
            sub(len);
        }
        SsaInst::BytesFill {
            dst_bytes,
            off,
            len,
            byte_val,
            ..
        } => {
            sub(dst_bytes);
            sub(off);
            sub(len);
            sub(byte_val);
        }
        SsaInst::UnOp { arg, .. }
        | SsaInst::DropReuse { src: arg, .. }
        | SsaInst::Dup { src: arg }
        | SsaInst::Drop { src: arg }
        | SsaInst::LoadTag { src: arg, .. }
        | SsaInst::LoadField { src: arg, .. }
        | SsaInst::ClosureFlags { closure: arg, .. }
        | SsaInst::ApplyBounce { bounce: arg, .. }
        | SsaInst::Force { src: arg, .. }
        | SsaInst::ExcThrow { val: arg }
        | SsaInst::Copy { src: arg, .. }
        | SsaInst::BoxInt { src: arg, .. }
        | SsaInst::BoxF64 { src: arg, .. }
        | SsaInst::UnboxInt { src: arg, .. }
        | SsaInst::UnboxF64 { src: arg, .. }
        | SsaInst::DecodeBits { src: arg, .. }
        | SsaInst::TagImm63 { src: arg, .. }
        | SsaInst::UntagImm63 { src: arg, .. }
        | SsaInst::SimdSplat { scalar: arg, .. }
        | SsaInst::SimdReduce { vec: arg, .. }
        | SsaInst::SimdExtractLane { vec: arg, .. } => sub(arg),
        SsaInst::AllocThunk { captures, .. } => {
            for c in captures.iter_mut() {
                sub(c);
            }
        }
        SsaInst::BinOp { lhs, rhs, .. } | SsaInst::SimdBinOp { lhs, rhs, .. } => {
            sub(lhs);
            sub(rhs);
        }
        SsaInst::SimdLoad {
            base_ptr, index, ..
        } => {
            sub(base_ptr);
            sub(index);
        }
        SsaInst::SimdStore {
            base_ptr,
            index,
            val,
            ..
        } => {
            sub(base_ptr);
            sub(index);
            sub(val);
        }
        SsaInst::StoreField { obj, val, .. } => {
            sub(obj);
            sub(val);
        }
        SsaInst::MakeImmortal { obj } => sub(obj),
        SsaInst::Select {
            cond,
            then_val,
            else_val,
            ..
        } => {
            sub(cond);
            sub(then_val);
            sub(else_val);
        }
        SsaInst::AllocCon { fields, .. }
        | SsaInst::Call { args: fields, .. }
        | SsaInst::MakeClosure {
            captures: fields, ..
        }
        | SsaInst::MakeBounceClosure {
            captures: fields, ..
        }
        | SsaInst::Builtin { args: fields, .. }
        | SsaInst::HostCall { args: fields, .. } => fields.iter_mut().for_each(sub),
        SsaInst::AllocReuse { token, fields, .. } => {
            sub(token);
            fields.iter_mut().for_each(sub);
        }
        SsaInst::ApplyClosure { closure, args, .. }
        | SsaInst::ApplyClosureStep { closure, args, .. } => {
            sub(closure);
            args.iter_mut().for_each(sub);
        }
        SsaInst::SimdIota { .. } => {}
    }
}

fn rewrite_inst_uses(inst: &mut SsaInst, map: &BTreeMap<VReg, VReg>) {
    rewrite_inst_uses_with(inst, |r| {
        if let Some(&nr) = map.get(r) {
            *r = nr;
        }
    });
}

fn rewrite_term_uses_with<F: FnMut(&mut VReg)>(term: &mut SsaTerm, mut sub: F) {
    match term {
        SsaTerm::Return { val } => sub(val),
        SsaTerm::TailCall { args, .. } | SsaTerm::Br { args, .. } => {
            args.iter_mut().for_each(sub);
        }
        SsaTerm::TailApplyClosure { closure, args } => {
            sub(closure);
            args.iter_mut().for_each(sub);
        }
        SsaTerm::CondBr {
            cond,
            then_args,
            else_args,
            ..
        } => {
            sub(cond);
            then_args.iter_mut().for_each(&mut sub);
            else_args.iter_mut().for_each(sub);
        }
        SsaTerm::Trap => {}
    }
}

fn rewrite_term_uses(term: &mut SsaTerm, map: &BTreeMap<VReg, VReg>) {
    rewrite_term_uses_with(term, |r| {
        if let Some(&nr) = map.get(r) {
            *r = nr;
        }
    });
}

pub fn licm_ssa(func: &mut SsaFunc, stats: &mut OptimizationStats) {
    if func.blocks.len() < 2 {
        return;
    }
    let SsaTerm::Br {
        target: 1,
        args: entry_args,
    } = func.blocks[0].term.clone()
    else {
        return;
    };
    let hdr_params = func.blocks[1].params.clone();
    if entry_args.len() != hdr_params.len() {
        return;
    }
    let reachable = compute_reachable_blocks(&func.blocks);
    let has_backedge = func
        .blocks
        .iter()
        .enumerate()
        .skip(1)
        .any(|(idx, b)| reachable[idx] && term_targets(&b.term).contains(&1));
    if !has_backedge {
        return;
    }

    let mut param_is_inv = vec![true; hdr_params.len()];
    for (idx, bb) in func.blocks.iter().enumerate().skip(1) {
        if !reachable[idx] {
            continue;
        }
        match &bb.term {
            SsaTerm::Br { target: 1, args } => {
                for (i, &p) in hdr_params.iter().enumerate() {
                    if args.get(i).copied() != Some(p) {
                        param_is_inv[i] = false;
                    }
                }
            }
            SsaTerm::CondBr {
                then_target,
                then_args,
                else_target,
                else_args,
                ..
            } => {
                if *then_target == 1 {
                    for (i, &p) in hdr_params.iter().enumerate() {
                        if then_args.get(i).copied() != Some(p) {
                            param_is_inv[i] = false;
                        }
                    }
                }
                if *else_target == 1 {
                    for (i, &p) in hdr_params.iter().enumerate() {
                        if else_args.get(i).copied() != Some(p) {
                            param_is_inv[i] = false;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let mut inv_vregs: BTreeSet<VReg> = BTreeSet::new();
    for &p in &func.params {
        inv_vregs.insert(p);
    }
    for inst in &func.blocks[0].insts {
        if let Some(d) = inst_dst(inst) {
            inv_vregs.insert(d);
        }
    }
    let mut subst: BTreeMap<VReg, VReg> = BTreeMap::new();
    for (i, &p) in hdr_params.iter().enumerate() {
        if param_is_inv[i] {
            subst.insert(p, entry_args[i]);
            inv_vregs.insert(entry_args[i]);
        }
    }

    let mut changed = true;
    while changed {
        changed = false;
        for bb_idx in 1..func.blocks.len() {
            if !reachable[bb_idx] {
                continue;
            }
            let mut hoisted = Vec::new();
            let mut remaining = Vec::with_capacity(func.blocks[bb_idx].insts.len());
            for inst in std::mem::take(&mut func.blocks[bb_idx].insts) {
                let mut all_inv = is_pure_hoistable_inst(&inst);
                if all_inv {
                    for_each_inst_input(&inst, |r| {
                        if !inv_vregs.contains(subst.get(&r).unwrap_or(&r)) {
                            all_inv = false;
                        }
                    });
                }
                if all_inv {
                    let mut h = inst;
                    rewrite_inst_uses(&mut h, &subst);
                    if let Some(d) = inst_dst(&h) {
                        inv_vregs.insert(d);
                    }
                    hoisted.push(h);
                    stats.licm_hoisted += 1;
                    changed = true;
                } else {
                    remaining.push(inst);
                }
            }
            func.blocks[0].insts.extend(hoisted);
            func.blocks[bb_idx].insts = remaining;
        }
    }
    if !subst.is_empty() {
        for (idx, bb) in func.blocks.iter_mut().enumerate() {
            if !reachable[idx] {
                continue;
            }
            for inst in &mut bb.insts {
                rewrite_inst_uses(inst, &subst);
            }
            rewrite_term_uses(&mut bb.term, &subst);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ExprKey {
    ConstInt(i64),
    ConstBool(bool),
    UnOp(u8, VReg),
    BinOp(u8, VReg, VReg),
    Select(VReg, VReg, VReg),
}

const fn prim_code(op: PrimOp) -> u8 {
    match op {
        PrimOp::Add => 1,
        PrimOp::Sub => 2,
        PrimOp::Mul => 3,
        PrimOp::Div => 4,
        PrimOp::Mod => 5,
        PrimOp::Neg => 6,
        PrimOp::Eq => 7,
        PrimOp::Ne => 8,
        PrimOp::Lt => 9,
        PrimOp::Le => 10,
        PrimOp::Gt => 11,
        PrimOp::Ge => 12,
        PrimOp::Append => 13,
        PrimOp::StrEq => 14,
        PrimOp::BitAnd => 15,
        PrimOp::BitOr => 16,
        PrimOp::BitXor => 17,
        PrimOp::BitNot => 18,
        PrimOp::Shl => 19,
        PrimOp::AShr => 20,
        PrimOp::LShr => 21,
        PrimOp::UDiv => 22,
        PrimOp::UMod => 23,
        PrimOp::ULt => 24,
        PrimOp::ULe => 25,
        PrimOp::UGt => 26,
        PrimOp::UGe => 27,
        PrimOp::FAdd => 28,
        PrimOp::FSub => 29,
        PrimOp::FMul => 30,
        PrimOp::FDiv => 31,
        PrimOp::FNeg => 32,
        PrimOp::FSqrt => 33,
        PrimOp::FAbs => 34,
        PrimOp::FEq => 35,
        PrimOp::FNe => 36,
        PrimOp::FLt => 37,
        PrimOp::FLe => 38,
        PrimOp::FGt => 39,
        PrimOp::FGe => 40,
        PrimOp::IntToFloat => 41,
        PrimOp::FloatToInt => 42,
        PrimOp::FRound32 => 43,
        PrimOp::StrLen => 44,
        PrimOp::StrByteAt => 45,
        PrimOp::CharToStr => 46,
        PrimOp::IntToStr => 47,
        PrimOp::StrSlice => 48,
        PrimOp::RefNew => 49,
        PrimOp::RefGet => 50,
        PrimOp::RefSet => 51,
        PrimOp::ArrayNew => 52,
        PrimOp::ArrayLen => 53,
        PrimOp::ArrayGet => 54,
        PrimOp::ArraySet => 55,
        PrimOp::BytesNew => 56,
        PrimOp::BytesLen => 57,
        PrimOp::BytesGet => 58,
        PrimOp::BytesSet => 59,
        PrimOp::ExactIsSmall => 60,
        PrimOp::ExactSmallVal => 61,
        PrimOp::ExactFromSmall => 62,
        PrimOp::BytesCopy => 63,
        PrimOp::BytesGetU32 => 64,
        PrimOp::BytesSetU32 => 65,
        PrimOp::BytesFill => 66,
    }
}

#[derive(Clone, Copy)]
enum PuritySource<'a> {
    Map(&'a BTreeMap<String, Purity>),
    Env(&'a SsaFuncEnv),
}

impl PuritySource<'_> {
    #[inline]
    fn is_total_pure(self, name: &str) -> bool {
        match self {
            Self::Map(m) => m.get(name) == Some(&Purity::TotalPure),
            Self::Env(e) => e.purity(name) == Some(Purity::TotalPure),
        }
    }
}

#[inline]
fn resolve_reg_vec(replacements: &[VReg], mut r: VReg) -> VReg {
    let mut steps = 0;
    while r < replacements.len() {
        let next = replacements[r];
        if next == usize::MAX || next == r || steps > replacements.len() {
            break;
        }
        r = next;
        steps += 1;
    }
    r
}

#[inline]
fn record_rep(replacements: &mut Vec<VReg>, has_rep: &mut bool, dst: VReg, val: VReg) {
    if dst >= replacements.len() {
        replacements.resize(dst + 1, usize::MAX);
    }
    replacements[dst] = val;
    *has_rep = true;
}

pub fn cse_ssa(
    func: &mut SsaFunc,
    func_purities: &BTreeMap<String, Purity>,
    stats: &mut OptimizationStats,
) {
    cse_ssa_impl(func, PuritySource::Map(func_purities), stats);
}

fn cse_ssa_impl(
    func: &mut SsaFunc,
    func_purities: PuritySource<'_>,
    stats: &mut OptimizationStats,
) {
    let reachable = compute_reachable_blocks(&func.blocks);
    let num_vregs = func.num_vregs;
    let multi_block = func.blocks.len() > 1;
    let mut global_map: BTreeMap<ExprKey, VReg> = BTreeMap::new();
    let mut global_consts: Vec<Option<i64>> = Vec::new();
    let mut global_bools: Vec<Option<bool>> = Vec::new();
    let mut replacements: Vec<VReg> = vec![usize::MAX; num_vregs];
    let mut has_replacements = false;

    for bb_idx in 0..func.blocks.len() {
        if !reachable[bb_idx] {
            continue;
        }
        let mut local_map = if bb_idx == 0 {
            BTreeMap::new()
        } else {
            global_map.clone()
        };
        let mut local_consts = if bb_idx == 0 {
            vec![None; num_vregs]
        } else {
            global_consts.clone()
        };
        let mut local_bools = if bb_idx == 0 {
            vec![None; num_vregs]
        } else {
            global_bools.clone()
        };
        let mut new_insts = Vec::with_capacity(func.blocks[bb_idx].insts.len());
        let mut local_calls: BTreeMap<(String, Vec<VReg>), (VReg, usize)> = BTreeMap::new();
        let mut dup_inserts: Vec<(usize, VReg)> = Vec::new();

        for mut inst in std::mem::take(&mut func.blocks[bb_idx].insts) {
            if has_replacements {
                rewrite_inst_uses_with(&mut inst, |r| {
                    if *r < replacements.len() && replacements[*r] != usize::MAX {
                        *r = replacements[*r];
                    }
                });
            }
            match &inst {
                SsaInst::Copy { dst, src } => {
                    let root = resolve_reg_vec(&replacements, *src);
                    record_rep(&mut replacements, &mut has_replacements, *dst, root);
                    stats.cse_eliminated += 1;
                    continue;
                }
                SsaInst::ConstInt { dst, val } => {
                    let key = ExprKey::ConstInt(*val);
                    if let Some(&existing) = local_map.get(&key) {
                        record_rep(&mut replacements, &mut has_replacements, *dst, existing);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    local_map.insert(key, *dst);
                    if *dst >= local_consts.len() {
                        local_consts.resize(*dst + 1, None);
                    }
                    local_consts[*dst] = Some(*val);
                }
                SsaInst::ConstBool { dst, val } => {
                    let key = ExprKey::ConstBool(*val);
                    if let Some(&existing) = local_map.get(&key) {
                        record_rep(&mut replacements, &mut has_replacements, *dst, existing);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    local_map.insert(key, *dst);
                    if *dst >= local_bools.len() {
                        local_bools.resize(*dst + 1, None);
                    }
                    local_bools[*dst] = Some(*val);
                }
                SsaInst::BinOp { dst, op, lhs, rhs }
                    if is_pure_hoistable_inst(&inst)
                        || matches!(
                            op,
                            PrimOp::BitAnd
                                | PrimOp::BitOr
                                | PrimOp::BitXor
                                | PrimOp::Shl
                                | PrimOp::AShr
                                | PrimOp::LShr
                                | PrimOp::ULt
                                | PrimOp::ULe
                                | PrimOp::UGt
                                | PrimOp::UGe
                                | PrimOp::Div
                                | PrimOp::Mod
                                | PrimOp::UDiv
                                | PrimOp::UMod
                        ) =>
                {
                    let involves_small_int = func.vreg_types.get(*lhs).copied()
                        == Some(ValType::SmallInt)
                        || func.vreg_types.get(*rhs).copied() == Some(ValType::SmallInt)
                        || func.vreg_types.get(*dst).copied() == Some(ValType::SmallInt);
                    if !involves_small_int
                        && let (Some(cl), Some(cr)) = (
                            local_consts.get(*lhs).copied().flatten(),
                            local_consts.get(*rhs).copied().flatten(),
                        )
                    {
                        if let Some(bval) = eval_const_int_cmp(*op, cl, cr) {
                            stats.cse_eliminated += 1;
                            let key = ExprKey::ConstBool(bval);
                            if let Some(&existing) = local_map.get(&key) {
                                record_rep(
                                    &mut replacements,
                                    &mut has_replacements,
                                    *dst,
                                    existing,
                                );
                                continue;
                            }
                            local_map.insert(key, *dst);
                            if *dst >= local_bools.len() {
                                local_bools.resize(*dst + 1, None);
                            }
                            local_bools[*dst] = Some(bval);
                            new_insts.push(SsaInst::ConstBool {
                                dst: *dst,
                                val: bval,
                            });
                            continue;
                        }
                        if let Some(fv) = eval_const_int_arith(*op, cl, cr) {
                            stats.cse_eliminated += 1;
                            let key = ExprKey::ConstInt(fv);
                            if let Some(&existing) = local_map.get(&key) {
                                record_rep(
                                    &mut replacements,
                                    &mut has_replacements,
                                    *dst,
                                    existing,
                                );
                                continue;
                            }
                            local_map.insert(key, *dst);
                            if *dst >= local_consts.len() {
                                local_consts.resize(*dst + 1, None);
                            }
                            local_consts[*dst] = Some(fv);
                            new_insts.push(SsaInst::ConstInt { dst: *dst, val: fv });
                            continue;
                        }
                    }
                    if is_pure_hoistable_inst(&inst) {
                        let (mut l, mut r) = (*lhs, *rhs);
                        if matches!(
                            op,
                            PrimOp::Add
                                | PrimOp::Mul
                                | PrimOp::Eq
                                | PrimOp::Ne
                                | PrimOp::BitAnd
                                | PrimOp::BitOr
                                | PrimOp::BitXor
                        ) && l > r
                        {
                            std::mem::swap(&mut l, &mut r);
                        }
                        let key = ExprKey::BinOp(prim_code(*op), l, r);
                        if let Some(&existing) = local_map.get(&key) {
                            record_rep(&mut replacements, &mut has_replacements, *dst, existing);
                            stats.cse_eliminated += 1;
                            continue;
                        }
                        local_map.insert(key, *dst);
                    }
                }
                SsaInst::UnOp { dst, op, arg } if matches!(op, PrimOp::Neg | PrimOp::BitNot) => {
                    let involves_small_int = func.vreg_types.get(*arg).copied()
                        == Some(ValType::SmallInt)
                        || func.vreg_types.get(*dst).copied() == Some(ValType::SmallInt);
                    if !involves_small_int
                        && let Some(c) = local_consts.get(*arg).copied().flatten()
                    {
                        let fv = match op {
                            PrimOp::Neg => c.wrapping_neg(),
                            PrimOp::BitNot => !c,
                            _ => unreachable!(),
                        };
                        stats.cse_eliminated += 1;
                        let key = ExprKey::ConstInt(fv);
                        if let Some(&existing) = local_map.get(&key) {
                            record_rep(&mut replacements, &mut has_replacements, *dst, existing);
                            continue;
                        }
                        local_map.insert(key, *dst);
                        if *dst >= local_consts.len() {
                            local_consts.resize(*dst + 1, None);
                        }
                        local_consts[*dst] = Some(fv);
                        new_insts.push(SsaInst::ConstInt { dst: *dst, val: fv });
                        continue;
                    }
                    let key = ExprKey::UnOp(prim_code(*op), *arg);
                    if let Some(&existing) = local_map.get(&key) {
                        record_rep(&mut replacements, &mut has_replacements, *dst, existing);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    local_map.insert(key, *dst);
                }
                SsaInst::Select {
                    dst,
                    cond,
                    then_val,
                    else_val,
                } => {
                    if let Some(b) = local_bools.get(*cond).copied().flatten() {
                        let chosen = if b { *then_val } else { *else_val };
                        let root = resolve_reg_vec(&replacements, chosen);
                        record_rep(&mut replacements, &mut has_replacements, *dst, root);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    if then_val == else_val {
                        let root = resolve_reg_vec(&replacements, *then_val);
                        record_rep(&mut replacements, &mut has_replacements, *dst, root);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    let key = ExprKey::Select(*cond, *then_val, *else_val);
                    if let Some(&existing) = local_map.get(&key) {
                        record_rep(&mut replacements, &mut has_replacements, *dst, existing);
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    local_map.insert(key, *dst);
                }
                SsaInst::Call {
                    dst,
                    func: callee,
                    args,
                } if func_purities.is_total_pure(callee) => {
                    let key = (callee.clone(), args.clone());
                    if let Some(&(existing, def_pos)) = local_calls.get(&key) {
                        record_rep(&mut replacements, &mut has_replacements, *dst, existing);
                        dup_inserts.push((def_pos, existing));
                        stats.cse_eliminated += 1;
                        continue;
                    }
                    local_calls.insert(key, (*dst, new_insts.len()));
                }
                _ => {}
            }
            new_insts.push(inst);
        }
        dup_inserts.sort_by_key(|a| std::cmp::Reverse(a.0));
        for (def_pos, src) in dup_inserts {
            new_insts.insert(def_pos + 1, SsaInst::Dup { src });
        }
        func.blocks[bb_idx].insts = new_insts;
        if has_replacements {
            rewrite_term_uses_with(&mut func.blocks[bb_idx].term, |r| {
                if *r < replacements.len() && replacements[*r] != usize::MAX {
                    *r = replacements[*r];
                }
            });
        }
        if bb_idx == 0 && multi_block {
            global_map = local_map;
            global_consts = local_consts;
            global_bools = local_bools;
        }
    }
    if has_replacements {
        let mut resolved = vec![usize::MAX; replacements.len()];
        for (k, &v) in replacements.iter().enumerate() {
            if v != usize::MAX {
                resolved[k] = resolve_reg_vec(&replacements, k);
            }
        }
        for (idx, bb) in func.blocks.iter_mut().enumerate() {
            if !reachable[idx] {
                continue;
            }
            for inst in &mut bb.insts {
                rewrite_inst_uses_with(inst, |r| {
                    if *r < resolved.len() && resolved[*r] != usize::MAX {
                        *r = resolved[*r];
                    }
                });
            }
            rewrite_term_uses_with(&mut bb.term, |r| {
                if *r < resolved.len() && resolved[*r] != usize::MAX {
                    *r = resolved[*r];
                }
            });
        }
    }
}

const fn eval_const_int_cmp(op: PrimOp, cl: i64, cr: i64) -> Option<bool> {
    match op {
        PrimOp::Eq => Some(cl == cr),
        PrimOp::Ne => Some(cl != cr),
        PrimOp::Lt => Some(cl < cr),
        PrimOp::Le => Some(cl <= cr),
        PrimOp::Gt => Some(cl > cr),
        PrimOp::Ge => Some(cl >= cr),
        PrimOp::ULt => Some((cl as u64) < (cr as u64)),
        PrimOp::ULe => Some((cl as u64) <= (cr as u64)),
        PrimOp::UGt => Some((cl as u64) > (cr as u64)),
        PrimOp::UGe => Some((cl as u64) >= (cr as u64)),
        _ => None,
    }
}

const fn eval_const_int_arith(op: PrimOp, cl: i64, cr: i64) -> Option<i64> {
    match op {
        PrimOp::Add => Some(cl.wrapping_add(cr)),
        PrimOp::Sub => Some(cl.wrapping_sub(cr)),
        PrimOp::Mul => Some(cl.wrapping_mul(cr)),
        PrimOp::BitAnd => Some(cl & cr),
        PrimOp::BitOr => Some(cl | cr),
        PrimOp::BitXor => Some(cl ^ cr),
        PrimOp::Shl => Some(cl.wrapping_shl((cr as u32) & 63)),
        PrimOp::AShr => Some(cl.wrapping_shr((cr as u32) & 63)),
        PrimOp::LShr => Some(((cl as u64).wrapping_shr((cr as u32) & 63)) as i64),
        PrimOp::Div if cr != 0 && !(cl == i64::MIN && cr == -1) => Some(cl / cr),
        PrimOp::Mod if cr != 0 && !(cl == i64::MIN && cr == -1) => Some(cl % cr),
        PrimOp::UDiv if cr != 0 => Some(((cl as u64) / (cr as u64)) as i64),
        PrimOp::UMod if cr != 0 => Some(((cl as u64) % (cr as u64)) as i64),
        _ => None,
    }
}

fn term_inputs(term: &SsaTerm) -> Vec<VReg> {
    match term {
        SsaTerm::Return { val } => vec![*val],
        SsaTerm::TailCall { args, .. } | SsaTerm::Br { args, .. } => args.clone(),
        SsaTerm::TailApplyClosure { closure, args } => {
            let mut u = Vec::with_capacity(1 + args.len());
            u.push(*closure);
            u.extend_from_slice(args);
            u
        }
        SsaTerm::CondBr {
            cond,
            then_args,
            else_args,
            ..
        } => {
            let mut u = Vec::with_capacity(1 + then_args.len() + else_args.len());
            u.push(*cond);
            u.extend_from_slice(then_args);
            u.extend_from_slice(else_args);
            u
        }
        SsaTerm::Trap => Vec::new(),
    }
}

const fn is_pure_dce_inst(inst: &SsaInst) -> bool {
    match inst {
        SsaInst::ConstInt { .. }
        | SsaInst::ConstBool { .. }
        | SsaInst::ConstFloat { .. }
        | SsaInst::Copy { .. }
        | SsaInst::BoxInt { .. }
        | SsaInst::BoxF64 { .. }
        | SsaInst::UnboxInt { .. }
        | SsaInst::UnboxF64 { .. }
        | SsaInst::DecodeBits { .. }
        | SsaInst::ConstTaggedInt { .. }
        | SsaInst::TagImm63 { .. }
        | SsaInst::UntagImm63 { .. }
        | SsaInst::SimdSplat { .. }
        | SsaInst::SimdIota { .. }
        | SsaInst::SimdLoad { .. }
        | SsaInst::SimdBinOp { .. }
        | SsaInst::SimdReduce { .. }
        | SsaInst::SimdExtractLane { .. }
        | SsaInst::Select { .. }
        | SsaInst::LoadTag { .. }
        | SsaInst::LoadField { .. }
        | SsaInst::ClosureFlags { .. } => true,
        SsaInst::UnOp { op, .. } => matches!(
            op,
            PrimOp::Neg
                | PrimOp::BitNot
                | PrimOp::FNeg
                | PrimOp::FSqrt
                | PrimOp::FAbs
                | PrimOp::IntToFloat
                | PrimOp::FloatToInt
                | PrimOp::FRound32
                | PrimOp::StrLen
        ),
        SsaInst::BinOp { op, .. } => matches!(
            op,
            PrimOp::Add
                | PrimOp::Sub
                | PrimOp::Mul
                | PrimOp::Eq
                | PrimOp::Ne
                | PrimOp::Lt
                | PrimOp::Le
                | PrimOp::Gt
                | PrimOp::Ge
                | PrimOp::BitAnd
                | PrimOp::BitOr
                | PrimOp::BitXor
                | PrimOp::Shl
                | PrimOp::AShr
                | PrimOp::LShr
                | PrimOp::ULt
                | PrimOp::ULe
                | PrimOp::UGt
                | PrimOp::UGe
                | PrimOp::FAdd
                | PrimOp::FSub
                | PrimOp::FMul
                | PrimOp::FDiv
                | PrimOp::FEq
                | PrimOp::FNe
                | PrimOp::FLt
                | PrimOp::FLe
                | PrimOp::FGt
                | PrimOp::FGe
                | PrimOp::StrEq
        ),
        _ => false,
    }
}

/// Iteratively eliminates pure SSA instructions whose destination registers have zero uses.
pub fn dce_ssa(func: &mut SsaFunc) -> bool {
    let n = func.num_vregs;
    if n == 0 {
        return false;
    }
    let mut any_changed = false;
    loop {
        let uses = dce::use_counts(func);
        let mut changed = false;
        for bb in &mut func.blocks {
            let before = bb.insts.len();
            bb.insts.retain(|inst| {
                !(is_pure_dce_inst(inst) && inst_dst(inst).is_some_and(|d| d < n && uses[d] == 0))
            });
            if bb.insts.len() != before {
                changed = true;
            }
        }
        if !changed {
            break;
        }
        any_changed = true;
    }
    any_changed
}

fn prune_loop_block_args(func: &mut SsaFunc) -> bool {
    let mut any_changed = false;
    let reachable = compute_reachable_blocks(&func.blocks);

    // 1. Self-tail loop header invariant parameter elimination (`bb0 -> bb1`).
    if func.blocks.len() >= 2
        && let SsaTerm::Br {
            target: 1,
            args: entry_args,
        } = func.blocks[0].term.clone()
        && !func.blocks[1].params.is_empty()
        && entry_args.len() == func.blocks[1].params.len()
        && func
            .blocks
            .iter()
            .enumerate()
            .skip(1)
            .any(|(idx, b)| reachable[idx] && term_targets(&b.term).contains(&1))
    {
        let hdr_params = func.blocks[1].params.clone();
        let mut defined_outside: BTreeSet<VReg> = func.params.iter().copied().collect();
        defined_outside.extend(func.blocks[0].params.iter().copied());
        for inst in &func.blocks[0].insts {
            if let Some(d) = inst_dst(inst) {
                defined_outside.insert(d);
            }
        }
        let mut defined_inside: BTreeSet<VReg> = BTreeSet::new();
        for bb in func.blocks.iter().skip(1) {
            defined_inside.extend(bb.params.iter().copied());
            for inst in &bb.insts {
                if let Some(d) = inst_dst(inst) {
                    defined_inside.insert(d);
                }
            }
        }

        let mut param_is_inv: Vec<bool> = entry_args
            .iter()
            .map(|ea| defined_outside.contains(ea) && !defined_inside.contains(ea))
            .collect();

        for (idx, bb) in func.blocks.iter().enumerate().skip(1) {
            if !reachable[idx] {
                continue;
            }
            let check_edge = |args: &[VReg], flags: &mut [bool]| {
                for (i, &p) in hdr_params.iter().enumerate() {
                    let arg = args.get(i).copied();
                    if arg != Some(p) && arg != Some(entry_args[i]) {
                        flags[i] = false;
                    }
                }
            };
            match &bb.term {
                SsaTerm::Br { target: 1, args } => check_edge(args, &mut param_is_inv),
                SsaTerm::CondBr {
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                    ..
                } => {
                    if *then_target == 1 {
                        check_edge(then_args, &mut param_is_inv);
                    }
                    if *else_target == 1 {
                        check_edge(else_args, &mut param_is_inv);
                    }
                }
                _ => {}
            }
        }

        let mut subst: BTreeMap<VReg, VReg> = BTreeMap::new();
        for (i, &p) in hdr_params.iter().enumerate() {
            if param_is_inv[i] && p != entry_args[i] {
                subst.insert(p, entry_args[i]);
            }
        }
        if !subst.is_empty() {
            for bb in &mut func.blocks {
                for inst in &mut bb.insts {
                    rewrite_inst_uses(inst, &subst);
                }
                rewrite_term_uses(&mut bb.term, &subst);
            }
        }
        if param_is_inv.iter().any(|&f| f) {
            let keep: Vec<bool> = param_is_inv.iter().map(|&inv| !inv).collect();
            remove_block_params_by_mask(func, 1, &keep);
            any_changed = true;
        }
    }

    // 2. Unused block parameter elimination for any block `bb_id >= 1` whose params are never read.
    for bb_id in 1..func.blocks.len() {
        let params = func.blocks[bb_id].params.clone();
        if params.is_empty() {
            continue;
        }
        let mut used = vec![false; func.num_vregs];
        for bb in &func.blocks {
            for inst in &bb.insts {
                for_each_inst_input(inst, |u| {
                    if u < used.len() {
                        used[u] = true;
                    }
                });
            }
            let mark_edge = |target: BlockId, args: &[VReg], used: &mut [bool]| {
                for (i, &a) in args.iter().enumerate() {
                    let is_self_passthrough = target == bb_id && params.get(i).copied() == Some(a);
                    if !is_self_passthrough && a < used.len() {
                        used[a] = true;
                    }
                }
            };
            match &bb.term {
                SsaTerm::Return { val } => {
                    if *val < used.len() {
                        used[*val] = true;
                    }
                }
                SsaTerm::TailCall { args, .. } => {
                    for &a in args {
                        if a < used.len() {
                            used[a] = true;
                        }
                    }
                }
                SsaTerm::TailApplyClosure { closure, args } => {
                    if *closure < used.len() {
                        used[*closure] = true;
                    }
                    for &a in args {
                        if a < used.len() {
                            used[a] = true;
                        }
                    }
                }
                SsaTerm::Br { target, args } => mark_edge(*target, args, &mut used),
                SsaTerm::CondBr {
                    cond,
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                } => {
                    if *cond < used.len() {
                        used[*cond] = true;
                    }
                    mark_edge(*then_target, then_args, &mut used);
                    mark_edge(*else_target, else_args, &mut used);
                }
                SsaTerm::Trap => {}
            }
        }
        let keep: Vec<bool> = params.iter().map(|&p| p < used.len() && used[p]).collect();
        if keep.iter().any(|&k| !k) {
            remove_block_params_by_mask(func, bb_id, &keep);
            any_changed = true;
        }
    }

    any_changed
}

fn remove_block_params_by_mask(func: &mut SsaFunc, target_bb: BlockId, keep: &[bool]) {
    let orig_len = keep.len();
    let filter_vec = |vec: &mut Vec<VReg>| {
        if vec.len() == orig_len {
            let mut idx = 0usize;
            vec.retain(|_| {
                let k = keep[idx];
                idx += 1;
                k
            });
        }
    };
    filter_vec(&mut func.blocks[target_bb].params);
    for bb in &mut func.blocks {
        match &mut bb.term {
            SsaTerm::Br { target, args } if *target == target_bb => filter_vec(args),
            SsaTerm::CondBr {
                then_target,
                then_args,
                else_target,
                else_args,
                ..
            } => {
                if *then_target == target_bb {
                    filter_vec(then_args);
                }
                if *else_target == target_bb {
                    filter_vec(else_args);
                }
            }
            _ => {}
        }
    }
}

fn compact_vregs(func: &mut SsaFunc, ctor_fields: &mut BTreeMap<VReg, Vec<ValType>>) {
    let live = collect_live_vregs(func);
    if live.iter().all(|&b| b) {
        return;
    }
    let mut map: BTreeMap<VReg, VReg> = BTreeMap::new();
    let mut new_types = Vec::new();
    let mut next_id = 0usize;
    for (v, &is_live) in live.iter().enumerate() {
        if is_live {
            map.insert(v, next_id);
            new_types.push(func.vreg_types.get(v).copied().unwrap_or(ValType::Unknown));
            next_id += 1;
        }
    }
    for r in &mut func.params {
        if let Some(&nr) = map.get(r) {
            *r = nr;
        }
    }
    for bb in &mut func.blocks {
        for r in &mut bb.params {
            if let Some(&nr) = map.get(r) {
                *r = nr;
            }
        }
        for inst in &mut bb.insts {
            if let Some(d) = inst_dst_mut(inst)
                && let Some(&nr) = map.get(d)
            {
                *d = nr;
            }
            rewrite_inst_uses(inst, &map);
        }
        rewrite_term_uses(&mut bb.term, &map);
    }
    func.num_vregs = next_id;
    func.vreg_types = new_types;
    let old_cf = std::mem::take(ctor_fields);
    for (v, fts) in old_cf {
        if let Some(&nv) = map.get(&v) {
            ctor_fields.insert(nv, fts);
        }
    }
}

fn prune_loop_block_args_and_dce(
    func: &mut SsaFunc,
    ctor_fields: &mut BTreeMap<VReg, Vec<ValType>>,
    worklist_dce: bool,
) {
    loop {
        let mut changed = if worklist_dce {
            dce::eliminate_with_worklist(func)
        } else {
            dce_ssa(func)
        };
        changed |= prune_loop_block_args(func);
        if !changed {
            break;
        }
    }
    compact_vregs(func, ctor_fields);
}

fn alloc_scalar_vreg(func: &mut SsaFunc) -> VReg {
    let r = func.num_vregs;
    func.num_vregs += 1;
    if func.vreg_types.len() < func.num_vregs {
        func.vreg_types.resize(func.num_vregs, ValType::Scalar);
    } else {
        func.vreg_types[r] = ValType::Scalar;
    }
    r
}

#[derive(Clone, Copy)]
enum SmallIntSource<'a> {
    Set(&'a BTreeSet<String>),
    Env(&'a SsaFuncEnv),
}

impl SmallIntSource<'_> {
    #[inline]
    fn contains(self, name: &str) -> bool {
        match self {
            Self::Set(s) => s.contains(name),
            Self::Env(e) => e.is_small_int(name),
        }
    }
}

fn compute_small_int_taint(func: &SsaFunc, small_int_funcs: SmallIntSource<'_>) -> Vec<bool> {
    let n = func.num_vregs;
    let mut tainted = vec![false; n];
    for (r, &ty) in func.vreg_types.iter().enumerate() {
        if r < n && ty == ValType::SmallInt {
            tainted[r] = true;
        }
    }
    for bb in &func.blocks {
        for inst in &bb.insts {
            match inst {
                SsaInst::BigIntLit { dst, .. } if *dst < n => tainted[*dst] = true,
                SsaInst::Call {
                    dst, func: callee, ..
                } if *dst < n && small_int_funcs.contains(callee) => {
                    tainted[*dst] = true;
                }
                _ => {}
            }
        }
    }
    loop {
        let mut changed = false;
        let mark = |t: &mut [bool], r: VReg, ch: &mut bool| {
            if r < t.len() && !t[r] {
                t[r] = true;
                *ch = true;
            }
        };
        for bb in &func.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::BinOp {
                        dst,
                        op: PrimOp::Add | PrimOp::Sub | PrimOp::Mul,
                        lhs,
                        rhs,
                    } if (*lhs < n && tainted[*lhs])
                        || (*rhs < n && tainted[*rhs])
                        || (*dst < n && tainted[*dst]) =>
                    {
                        mark(&mut tainted, *dst, &mut changed);
                    }
                    SsaInst::UnOp {
                        dst,
                        op: PrimOp::Neg,
                        arg,
                    } if *arg < n && tainted[*arg] => {
                        mark(&mut tainted, *dst, &mut changed);
                    }
                    SsaInst::Copy { dst, src } if *src < n && tainted[*src] => {
                        mark(&mut tainted, *dst, &mut changed);
                    }
                    SsaInst::Select {
                        dst,
                        then_val,
                        else_val,
                        ..
                    } if (*then_val < n && tainted[*then_val])
                        || (*else_val < n && tainted[*else_val]) =>
                    {
                        mark(&mut tainted, *dst, &mut changed);
                    }
                    _ => {}
                }
            }
            let mut propagate_edge = |target: BlockId, args: &[VReg]| {
                if let Some(tbb) = func.blocks.get(target) {
                    for (&p, &a) in tbb.params.iter().zip(args.iter()) {
                        if a < n && tainted[a] {
                            mark(&mut tainted, p, &mut changed);
                        }
                    }
                }
            };
            match &bb.term {
                SsaTerm::Br { target, args } => propagate_edge(*target, args),
                SsaTerm::CondBr {
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                    ..
                } => {
                    propagate_edge(*then_target, then_args);
                    propagate_edge(*else_target, else_args);
                }
                _ => {}
            }
        }
        if !changed {
            break;
        }
    }
    tainted
}

/// Reassociates 64-bit wrapping integer `Add`/`Sub` chains, folding constants, canceling
/// opposite-sign terms, and hoisting combined loop-invariant subexpressions out of loops.
/// Excludes `ValType::SmallInt` and `Float64` (`FAdd`/`FSub`).
pub fn reassociate_int_ops(
    func: &mut SsaFunc,
    small_int_funcs: &BTreeSet<String>,
    stats: &mut OptimizationStats,
) {
    reassociate_int_ops_impl(func, SmallIntSource::Set(small_int_funcs), stats);
}

fn reassociate_int_ops_impl(
    func: &mut SsaFunc,
    small_int_funcs: SmallIntSource<'_>,
    stats: &mut OptimizationStats,
) {
    let n = func.num_vregs;
    if n == 0 || func.blocks.is_empty() {
        return;
    }
    let tainted_small_int = compute_small_int_taint(func, small_int_funcs);
    let non_wrapping: Vec<bool> = (0..n)
        .map(|r| {
            tainted_small_int.get(r).copied() == Some(true)
                || func.vreg_types.get(r).copied() == Some(ValType::Float64)
        })
        .collect();
    let is_safe_add_sub = |inst: &SsaInst| -> Option<(VReg, PrimOp, VReg, VReg)> {
        if let SsaInst::BinOp {
            dst,
            op: op @ (PrimOp::Add | PrimOp::Sub),
            lhs,
            rhs,
        } = inst
        {
            let is_bad = |r: VReg| non_wrapping.get(r).copied() == Some(true);
            if !is_bad(*dst) && !is_bad(*lhs) && !is_bad(*rhs) {
                return Some((*dst, *op, *lhs, *rhs));
            }
        }
        None
    };

    let reachable = compute_reachable_blocks(&func.blocks);
    let mut def_counts = vec![0usize; n];
    let mut use_counts = vec![0usize; n];
    for &p in &func.params {
        if p < n {
            def_counts[p] += 1;
        }
    }
    for bb in &func.blocks {
        for &p in &bb.params {
            if p < n {
                def_counts[p] += 1;
            }
        }
        for inst in &bb.insts {
            if let Some(d) = inst_dst(inst)
                && d < n
            {
                def_counts[d] += 1;
            }
            for_each_inst_input(inst, |u| {
                if u < n {
                    use_counts[u] += 1;
                }
            });
        }
        for u in term_inputs(&bb.term) {
            if u < n {
                use_counts[u] += 1;
            }
        }
    }

    let is_loop_with_preheader = func.blocks.len() >= 2
        && matches!(func.blocks[0].term, SsaTerm::Br { target: 1, .. })
        && func
            .blocks
            .iter()
            .enumerate()
            .skip(1)
            .any(|(idx, b)| reachable[idx] && term_targets(&b.term).contains(&1));

    let mut inv_vregs: BTreeSet<VReg> = BTreeSet::new();
    let mut bb0_consts: BTreeMap<VReg, i64> = BTreeMap::new();
    for &p in &func.params {
        inv_vregs.insert(p);
    }
    for inst in &func.blocks[0].insts {
        if let Some(d) = inst_dst(inst) {
            inv_vregs.insert(d);
            if let SsaInst::ConstInt { dst, val } = inst
                && def_counts.get(*dst).copied() == Some(1)
            {
                bb0_consts.insert(*dst, *val);
            }
        }
    }

    let mut hoisted_to_bb0: Vec<SsaInst> = Vec::new();
    let bb_count = func.blocks.len();
    for bb_idx in 0..bb_count {
        if !reachable[bb_idx] {
            continue;
        }
        let insts_snapshot = func.blocks[bb_idx].insts.clone();
        let mut local_defs: BTreeMap<VReg, (usize, PrimOp, VReg, VReg)> = BTreeMap::new();
        let mut local_consts = if bb_idx == 0 {
            BTreeMap::new()
        } else {
            bb0_consts.clone()
        };
        let mut interior_nodes: BTreeSet<VReg> = BTreeSet::new();

        for (i_idx, inst) in insts_snapshot.iter().enumerate() {
            if let SsaInst::ConstInt { dst, val } = inst
                && def_counts.get(*dst).copied() == Some(1)
            {
                local_consts.insert(*dst, *val);
            }
            if let Some((dst, op, lhs, rhs)) = is_safe_add_sub(inst) {
                local_defs.insert(dst, (i_idx, op, lhs, rhs));
            }
        }
        // Mark interior nodes whose sole use is another safe Add/Sub in this same block.
        for inst in &insts_snapshot {
            if let Some((_dst, _op, lhs, rhs)) = is_safe_add_sub(inst) {
                for child in [lhs, rhs] {
                    if child < n && use_counts[child] == 1 && local_defs.contains_key(&child) {
                        interior_nodes.insert(child);
                    }
                }
            }
        }

        let mut new_insts = Vec::with_capacity(insts_snapshot.len());
        for (i_idx, inst) in insts_snapshot.into_iter().enumerate() {
            let Some((dst, op, lhs, rhs)) = is_safe_add_sub(&inst) else {
                new_insts.push(inst);
                continue;
            };
            if interior_nodes.contains(&dst) {
                new_insts.push(inst);
                continue;
            }

            // Flatten maximal Add/Sub tree rooted at `inst`.
            let mut const_sum = 0i64;
            let mut const_leaves = 0usize;
            let mut raw_terms: Vec<(bool, VReg)> = Vec::new();
            let mut stack: Vec<(bool, VReg, usize)> = Vec::new();
            match op {
                PrimOp::Add => {
                    stack.push((true, rhs, 0));
                    stack.push((true, lhs, 0));
                }
                PrimOp::Sub => {
                    stack.push((false, rhs, 0));
                    stack.push((true, lhs, 0));
                }
                _ => unreachable!(),
            }
            while let Some((sign, r, depth)) = stack.pop() {
                if let Some(&c) = local_consts.get(&r) {
                    const_sum = if sign {
                        const_sum.wrapping_add(c)
                    } else {
                        const_sum.wrapping_sub(c)
                    };
                    const_leaves += 1;
                } else if depth < 64
                    && r != dst
                    && r < n
                    && use_counts[r] == 1
                    && let Some(&(def_i, inner_op, il, ir)) = local_defs.get(&r)
                    && def_i < i_idx
                {
                    match inner_op {
                        PrimOp::Add => {
                            stack.push((sign, ir, depth + 1));
                            stack.push((sign, il, depth + 1));
                        }
                        PrimOp::Sub => {
                            stack.push((!sign, ir, depth + 1));
                            stack.push((sign, il, depth + 1));
                        }
                        _ => unreachable!(),
                    }
                } else {
                    raw_terms.push((sign, r));
                }
            }

            // Cancel opposite-sign pairs `(true, r)` and `(false, r)`.
            let mut pos_counts: BTreeMap<VReg, usize> = BTreeMap::new();
            let mut neg_counts: BTreeMap<VReg, usize> = BTreeMap::new();
            for &(sign, r) in &raw_terms {
                if sign {
                    *pos_counts.entry(r).or_insert(0) += 1;
                } else {
                    *neg_counts.entry(r).or_insert(0) += 1;
                }
            }
            let mut canceled = 0usize;
            let mut cancel_pos: BTreeMap<VReg, usize> = BTreeMap::new();
            let mut cancel_neg: BTreeMap<VReg, usize> = BTreeMap::new();
            for (r, &pc) in &pos_counts {
                if let Some(&nc) = neg_counts.get(r) {
                    let c = pc.min(nc);
                    if c > 0 {
                        canceled += c;
                        cancel_pos.insert(*r, c);
                        cancel_neg.insert(*r, c);
                    }
                }
            }
            let mut terms: Vec<(bool, VReg)> = Vec::new();
            for (sign, r) in raw_terms {
                let map = if sign {
                    &mut cancel_pos
                } else {
                    &mut cancel_neg
                };
                if let Some(cnt) = map.get_mut(&r)
                    && *cnt > 0
                {
                    *cnt -= 1;
                    continue;
                }
                terms.push((sign, r));
            }

            let mut hoisted_inv = false;
            let mut var_terms: Vec<(bool, VReg)> = Vec::new();
            if is_loop_with_preheader && bb_idx >= 1 {
                let mut inv_terms: Vec<(bool, VReg)> = Vec::new();
                for (sign, r) in terms {
                    if inv_vregs.contains(&r) {
                        inv_terms.push((sign, r));
                    } else {
                        var_terms.push((sign, r));
                    }
                }
                if inv_terms.len() >= 2
                    || (!inv_terms.is_empty() && const_sum != 0)
                    || (inv_terms.len() == 1 && var_terms.is_empty())
                {
                    hoisted_inv = true;
                    let target_vec = &mut hoisted_to_bb0;
                    if let Some(pos_idx) = inv_terms.iter().position(|&(s, _)| s) {
                        let (_, mut acc) = inv_terms.remove(pos_idx);
                        for (s, r) in inv_terms {
                            let next = alloc_scalar_vreg(func);
                            inv_vregs.insert(next);
                            target_vec.push(SsaInst::BinOp {
                                dst: next,
                                op: if s { PrimOp::Add } else { PrimOp::Sub },
                                lhs: acc,
                                rhs: r,
                            });
                            acc = next;
                        }
                        if const_sum != 0 {
                            let c_reg = alloc_scalar_vreg(func);
                            inv_vregs.insert(c_reg);
                            let (sub_op, c_val) = if const_sum < 0 && const_sum != i64::MIN {
                                (PrimOp::Sub, -const_sum)
                            } else {
                                (PrimOp::Add, const_sum)
                            };
                            target_vec.push(SsaInst::ConstInt {
                                dst: c_reg,
                                val: c_val,
                            });
                            let next = alloc_scalar_vreg(func);
                            inv_vregs.insert(next);
                            target_vec.push(SsaInst::BinOp {
                                dst: next,
                                op: sub_op,
                                lhs: acc,
                                rhs: c_reg,
                            });
                            acc = next;
                            const_sum = 0;
                        }
                        var_terms.push((true, acc));
                    } else {
                        // All inv_terms have negative sign.
                        let mut neg_acc = inv_terms[0].1;
                        for &(_, r) in inv_terms.iter().skip(1) {
                            let next = alloc_scalar_vreg(func);
                            inv_vregs.insert(next);
                            target_vec.push(SsaInst::BinOp {
                                dst: next,
                                op: PrimOp::Add,
                                lhs: neg_acc,
                                rhs: r,
                            });
                            neg_acc = next;
                        }
                        if const_sum != 0 {
                            let c_reg = alloc_scalar_vreg(func);
                            inv_vregs.insert(c_reg);
                            target_vec.push(SsaInst::ConstInt {
                                dst: c_reg,
                                val: const_sum,
                            });
                            let next = alloc_scalar_vreg(func);
                            inv_vregs.insert(next);
                            target_vec.push(SsaInst::BinOp {
                                dst: next,
                                op: PrimOp::Sub,
                                lhs: c_reg,
                                rhs: neg_acc,
                            });
                            const_sum = 0;
                            var_terms.push((true, next));
                        } else {
                            var_terms.push((false, neg_acc));
                        }
                    }
                } else {
                    // Restore original terms when not hoisting
                    for item in inv_terms {
                        var_terms.push(item);
                    }
                }
            } else {
                var_terms = terms;
            }

            let simplified = hoisted_inv
                || canceled > 0
                || const_leaves >= 2
                || (const_leaves == 1 && const_sum == 0);
            if !simplified {
                new_insts.push(inst);
                continue;
            }

            stats.cse_eliminated += 1;
            emit_linear_int_chain(func, &mut new_insts, dst, var_terms, const_sum);
        }
        func.blocks[bb_idx].insts = new_insts;
    }

    if !hoisted_to_bb0.is_empty() {
        func.blocks[0].insts.extend(hoisted_to_bb0);
    }
}

fn emit_linear_int_chain(
    func: &mut SsaFunc,
    out: &mut Vec<SsaInst>,
    dst: VReg,
    mut terms: Vec<(bool, VReg)>,
    mut const_sum: i64,
) {
    if terms.is_empty() {
        out.push(SsaInst::ConstInt {
            dst,
            val: const_sum,
        });
        return;
    }
    if terms.len() == 1 && terms[0].0 && const_sum == 0 {
        out.push(SsaInst::Copy {
            dst,
            src: terms[0].1,
        });
        return;
    }
    let mut acc = if let Some(pos_idx) = terms.iter().position(|&(s, _)| s) {
        terms.remove(pos_idx).1
    } else {
        let c_reg = if terms.is_empty() {
            dst
        } else {
            alloc_scalar_vreg(func)
        };
        out.push(SsaInst::ConstInt {
            dst: c_reg,
            val: const_sum,
        });
        const_sum = 0;
        c_reg
    };

    let has_tail_const = const_sum != 0;
    let total_steps = terms.len() + usize::from(has_tail_const);
    let mut step = 0usize;
    for (sign, r) in terms {
        step += 1;
        let out_dst = if step == total_steps {
            dst
        } else {
            alloc_scalar_vreg(func)
        };
        out.push(SsaInst::BinOp {
            dst: out_dst,
            op: if sign { PrimOp::Add } else { PrimOp::Sub },
            lhs: acc,
            rhs: r,
        });
        acc = out_dst;
    }
    if has_tail_const {
        let c_reg = alloc_scalar_vreg(func);
        let (op, val) = if const_sum < 0 && const_sum != i64::MIN {
            (PrimOp::Sub, -const_sum)
        } else {
            (PrimOp::Add, const_sum)
        };
        out.push(SsaInst::ConstInt { dst: c_reg, val });
        out.push(SsaInst::BinOp {
            dst,
            op,
            lhs: acc,
            rhs: c_reg,
        });
    }
}

pub fn lower_trampolines(
    program: &mut SsaProgram,
    target: TargetTriple,
    tail_mode: TailCallMode,
    metering_active: bool,
    stats: &mut OptimizationStats,
) {
    let mut fn_syms = SymTable::with_capacity(program.funcs.len());
    for f in &program.funcs {
        fn_syms.intern(&f.name);
    }
    let fn_count = fn_syms.len();
    let mut participants = BitSet::with_bits(fn_count);

    for f in &program.funcs {
        let mut is_seed = f.name.ends_with("__cps") || f.name.starts_with("__tramp_k_");
        if !is_seed {
            let keep_native_tail_apply =
                target.is_native() && !metering_active && !is_raw_val_type(f.ret_type);
            for bb in &f.blocks {
                match &bb.term {
                    SsaTerm::TailApplyClosure { .. } if !keep_native_tail_apply => {
                        is_seed = true;
                        break;
                    }
                    SsaTerm::TailCall { args, .. }
                        if is_unoptimizable_tail_call(args.len(), target, tail_mode) =>
                    {
                        is_seed = true;
                        break;
                    }
                    _ => {}
                }
            }
        }
        if is_seed && let Some(id) = fn_syms.get(&f.name) {
            participants.insert(id.as_usize());
        }
    }

    if participants.is_empty() {
        return;
    }

    // Forward propagate through TailCall targets, plus any TailCall SCC containing a participant.
    loop {
        let mut added = false;
        for f in &program.funcs {
            let Some(fid) = fn_syms.get(&f.name) else {
                continue;
            };
            if !participants.contains(fid.as_usize()) {
                continue;
            }
            for bb in &f.blocks {
                if let SsaTerm::TailCall { func: callee, .. } = &bb.term
                    && let Some(cid) = fn_syms.get(callee)
                    && participants.insert(cid.as_usize())
                {
                    added = true;
                }
            }
        }
        // If a function outside `participants` tail-calls a participant AND is reachable from a participant
        // via normal TailCall propagation above, it's already covered. Still check mutual cycles:
        if !added {
            break;
        }
    }

    let mut needed_apply_arities: BTreeSet<usize> = BTreeSet::new();
    let mut step_funcs: Vec<SsaFunc> = Vec::new();
    let has_exc = program.funcs.iter().any(|pf| {
        pf.blocks.iter().any(|b| {
            b.insts.iter().any(|i| {
                matches!(
                    i,
                    SsaInst::ExcThrow { .. } | SsaInst::ExcCheck { .. } | SsaInst::ExcTake { .. }
                )
            })
        })
    });

    let all_borrowed: Vec<BTreeSet<usize>> = program
        .funcs
        .iter()
        .map(|f| f.borrowed_params.clone())
        .collect();

    for f in &mut program.funcs {
        let is_participant = fn_syms
            .get(&f.name)
            .is_some_and(|id| participants.contains(id.as_usize()));
        if !is_participant {
            // Non-participant tail-calling a participant calls the driver wrapper cleanly.
            let mut extra_vregs = f.num_vregs;
            for bb in &mut f.blocks {
                if let SsaTerm::TailCall { func: callee, args } = &bb.term
                    && let Some(cid) = fn_syms.get(callee)
                    && participants.contains(cid.as_usize())
                {
                    let dst = extra_vregs;
                    extra_vregs += 1;
                    let callee = callee.clone();
                    let args = args.clone();
                    bb.insts.push(SsaInst::Call {
                        dst,
                        func: callee,
                        args,
                    });
                    bb.term = SsaTerm::Return { val: dst };
                }
            }
            f.num_vregs = extra_vregs;
            continue;
        }

        let step_name = format!("{}__tramp_step", f.name);
        let mut step = f.clone();
        step.name = step_name.clone();
        step.is_pub = false;
        step.returns_bounce = true;
        step.step_func = None;
        step.ret_type = ValType::HeapPtr;
        step.purity = if f.purity > Purity::PartialPure {
            f.purity
        } else {
            Purity::PartialPure
        };

        let borrowed_vregs: BTreeSet<VReg> = f
            .borrowed_params
            .iter()
            .filter_map(|&pi| f.params.get(pi).copied())
            .collect();

        for bb in &mut step.blocks {
            match std::mem::replace(&mut bb.term, SsaTerm::Trap) {
                SsaTerm::Return { val } => {
                    let stored = if is_raw_val_type(f.ret_type) {
                        let b = step.num_vregs;
                        step.num_vregs += 1;
                        if f.ret_type == ValType::Float64 {
                            bb.insts.push(SsaInst::BoxF64 { dst: b, src: val });
                        } else {
                            bb.insts.push(SsaInst::BoxInt { dst: b, src: val });
                        }
                        b
                    } else {
                        val
                    };
                    let dst = step.num_vregs;
                    step.num_vregs += 1;
                    bb.insts.push(SsaInst::AllocCon {
                        dst,
                        tag: TAG_TRAMP_DONE,
                        fields: vec![stored],
                        is_local: false,
                    });
                    bb.term = SsaTerm::Return { val: dst };
                }
                SsaTerm::TailCall { func: callee, args } => {
                    if let Some(cid) = fn_syms.get(&callee)
                        && participants.contains(cid.as_usize())
                    {
                        let callee_borrowed = &all_borrowed[cid.as_usize()];
                        let any_owned_arg: BTreeSet<VReg> = args
                            .iter()
                            .enumerate()
                            .filter(|(idx, _)| !callee_borrowed.contains(idx))
                            .map(|(_, &a)| a)
                            .collect();
                        let mut seen_in_cap = BTreeSet::new();
                        for (idx, &a) in args.iter().enumerate() {
                            let need_dup = if !callee_borrowed.contains(&idx) {
                                true
                            } else {
                                borrowed_vregs.contains(&a)
                                    || any_owned_arg.contains(&a)
                                    || !seen_in_cap.insert(a)
                            };
                            if need_dup
                                && step
                                    .vreg_types
                                    .get(a)
                                    .copied()
                                    .is_none_or(ValType::may_be_heap_ptr)
                            {
                                bb.insts.push(SsaInst::Dup { src: a });
                            }
                        }
                        let more = step.num_vregs;
                        step.num_vregs += 1;
                        bb.insts.push(SsaInst::MakeBounceClosure {
                            dst: more,
                            func: format!("{callee}__tramp_step"),
                            captures: args,
                        });
                        bb.term = SsaTerm::Return { val: more };
                    } else {
                        let res = step.num_vregs;
                        step.num_vregs += 1;
                        bb.insts.push(SsaInst::Call {
                            dst: res,
                            func: callee,
                            args,
                        });
                        let stored = if is_raw_val_type(f.ret_type) {
                            let b = step.num_vregs;
                            step.num_vregs += 1;
                            if f.ret_type == ValType::Float64 {
                                bb.insts.push(SsaInst::BoxF64 { dst: b, src: res });
                            } else {
                                bb.insts.push(SsaInst::BoxInt { dst: b, src: res });
                            }
                            b
                        } else {
                            res
                        };
                        let done = step.num_vregs;
                        step.num_vregs += 1;
                        bb.insts.push(SsaInst::AllocCon {
                            dst: done,
                            tag: TAG_TRAMP_DONE,
                            fields: vec![stored],
                            is_local: false,
                        });
                        bb.term = SsaTerm::Return { val: done };
                    }
                }
                SsaTerm::TailApplyClosure { closure, args } => {
                    if args.is_empty() {
                        let done = step.num_vregs;
                        step.num_vregs += 1;
                        bb.insts.push(SsaInst::AllocCon {
                            dst: done,
                            tag: TAG_TRAMP_DONE,
                            fields: vec![closure],
                            is_local: false,
                        });
                        bb.term = SsaTerm::Return { val: done };
                    } else {
                        let arity = args.len();
                        needed_apply_arities.insert(arity);
                        let mut captures = Vec::with_capacity(1 + arity);
                        captures.push(closure);
                        captures.extend(args);
                        let mut seen_in_cap = BTreeSet::new();
                        for &c in &captures {
                            if (borrowed_vregs.contains(&c) || !seen_in_cap.insert(c))
                                && step
                                    .vreg_types
                                    .get(c)
                                    .copied()
                                    .is_none_or(ValType::may_be_heap_ptr)
                            {
                                bb.insts.push(SsaInst::Dup { src: c });
                            }
                        }
                        let more = step.num_vregs;
                        step.num_vregs += 1;
                        bb.insts.push(SsaInst::MakeBounceClosure {
                            dst: more,
                            func: format!("__tramp_apply_step_{arity}"),
                            captures,
                        });
                        bb.term = SsaTerm::Return { val: more };
                    }
                }
                other => {
                    bb.term = other;
                }
            }
        }
        step.vreg_types.resize(step.num_vregs, ValType::Unknown);
        step_funcs.push(step);

        // Replace original function with the trampoline driver loop returning unwrapped values.
        let orig_params = f.params.clone();
        let orig_param_types: Vec<ValType> = orig_params
            .iter()
            .map(|r| f.vreg_types.get(*r).copied().unwrap_or(ValType::Unknown))
            .collect();
        let mut next_vreg = orig_params.iter().copied().max().map_or(0, |m| m + 1);
        let init_b = next_vreg;
        let loop_b = next_vreg + 1;
        let tag_v = next_vreg + 2;
        let more_tag_v = next_vreg + 3;
        let is_more_v = next_vreg + 4;
        let next_b = next_vreg + 5;
        let res_v = next_vreg + 6;
        next_vreg += 7;

        let next_step_bb = if has_exc { 4 } else { 1 };
        let bb0 = SsaBlock {
            id: 0,
            params: Vec::new(),
            insts: vec![SsaInst::Call {
                dst: init_b,
                func: step_name.clone(),
                args: orig_params,
            }],
            term: SsaTerm::Br {
                target: 1,
                args: vec![init_b],
            },
        };
        let bb1 = if has_exc {
            let exc_v = next_vreg;
            next_vreg += 1;
            SsaBlock {
                id: 1,
                params: vec![loop_b],
                insts: vec![SsaInst::ExcCheck { dst: exc_v }],
                term: SsaTerm::CondBr {
                    cond: exc_v,
                    then_target: 5,
                    then_args: Vec::new(),
                    else_target: next_step_bb,
                    else_args: Vec::new(),
                },
            }
        } else {
            SsaBlock {
                id: 1,
                params: vec![loop_b],
                insts: vec![
                    SsaInst::LoadTag {
                        dst: tag_v,
                        src: loop_b,
                    },
                    SsaInst::ConstInt {
                        dst: more_tag_v,
                        val: i64::from(TAG_TRAMP_MORE),
                    },
                    SsaInst::BinOp {
                        dst: is_more_v,
                        op: PrimOp::Eq,
                        lhs: tag_v,
                        rhs: more_tag_v,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: is_more_v,
                    then_target: 2,
                    then_args: Vec::new(),
                    else_target: 3,
                    else_args: Vec::new(),
                },
            }
        };
        let bb2 = SsaBlock {
            id: 2,
            params: Vec::new(),
            insts: vec![
                SsaInst::ApplyBounce {
                    dst: next_b,
                    bounce: loop_b,
                },
                SsaInst::Drop { src: loop_b },
            ],
            term: SsaTerm::Br {
                target: 1,
                args: vec![next_b],
            },
        };
        let mut bb3_insts = vec![
            SsaInst::LoadField {
                dst: res_v,
                src: loop_b,
                index: 0,
            },
            SsaInst::Drop { src: loop_b },
        ];
        let mut unboxed_res_opt: Option<VReg> = None;
        let bb3_ret = if is_raw_val_type(f.ret_type) {
            let u = next_vreg;
            next_vreg += 1;
            unboxed_res_opt = Some(u);
            if f.ret_type == ValType::Float64 {
                bb3_insts.push(SsaInst::UnboxF64 { dst: u, src: res_v });
            } else {
                bb3_insts.push(SsaInst::UnboxInt { dst: u, src: res_v });
            }
            u
        } else {
            res_v
        };
        let bb3 = SsaBlock {
            id: 3,
            params: Vec::new(),
            insts: bb3_insts,
            term: SsaTerm::Return { val: bb3_ret },
        };

        f.borrowed_params = BTreeSet::new();
        f.returns_bounce = false;
        f.step_func = Some(step_name);
        let mut un_zero_opt: Option<(VReg, ValType)> = None;
        if has_exc {
            let un_zero = next_vreg;
            next_vreg += 1;
            let (zero_inst, zero_ty) = if f.ret_type == ValType::Float64 {
                (
                    SsaInst::ConstFloat {
                        dst: un_zero,
                        bits: 0,
                    },
                    ValType::Float64,
                )
            } else {
                (
                    SsaInst::ConstInt {
                        dst: un_zero,
                        val: 0,
                    },
                    ValType::Scalar,
                )
            };
            un_zero_opt = Some((un_zero, zero_ty));
            let mut bb5_insts = vec![zero_inst];
            let bb5_ret = if is_raw_val_type(f.ret_type) {
                un_zero
            } else {
                let boxed_zero = next_vreg;
                next_vreg += 1;
                bb5_insts.push(SsaInst::BoxInt {
                    dst: boxed_zero,
                    src: un_zero,
                });
                boxed_zero
            };
            let bb4 = SsaBlock {
                id: 4,
                params: Vec::new(),
                insts: vec![
                    SsaInst::LoadTag {
                        dst: tag_v,
                        src: loop_b,
                    },
                    SsaInst::ConstInt {
                        dst: more_tag_v,
                        val: i64::from(TAG_TRAMP_MORE),
                    },
                    SsaInst::BinOp {
                        dst: is_more_v,
                        op: PrimOp::Eq,
                        lhs: tag_v,
                        rhs: more_tag_v,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: is_more_v,
                    then_target: 2,
                    then_args: Vec::new(),
                    else_target: 3,
                    else_args: Vec::new(),
                },
            };
            let bb5 = SsaBlock {
                id: 5,
                params: Vec::new(),
                insts: bb5_insts,
                term: SsaTerm::Return { val: bb5_ret },
            };
            f.blocks = vec![bb0, bb1, bb2, bb3, bb4, bb5];
        } else {
            f.blocks = vec![bb0, bb1, bb2, bb3];
        }
        f.num_vregs = next_vreg;
        f.vreg_types = vec![ValType::Unknown; next_vreg];
        for (idx, r) in f.params.iter().enumerate() {
            if *r < f.vreg_types.len() {
                f.vreg_types[*r] = orig_param_types
                    .get(idx)
                    .copied()
                    .unwrap_or(ValType::Unknown);
            }
        }
        f.vreg_types[init_b] = ValType::HeapPtr;
        f.vreg_types[loop_b] = ValType::HeapPtr;
        f.vreg_types[next_b] = ValType::HeapPtr;
        f.vreg_types[res_v] = ValType::Unknown;
        if let Some(u) = unboxed_res_opt {
            f.vreg_types[u] = f.ret_type;
        }
        if let Some((uz, zty)) = un_zero_opt {
            f.vreg_types[uz] = zty;
        }
        stats.rc_drops_emitted += 2;
        stats.trampolines_lowered += 1;
    }

    program.funcs.extend(step_funcs);

    for arity in needed_apply_arities {
        let params: Vec<VReg> = (0..=arity).collect();
        let arg_vregs: Vec<VReg> = (1..=arity).collect();
        let mut next_vreg = 1 + arity;
        let flags_v = next_vreg;
        let neg1_v = next_vreg + 1;
        let is_step_v = next_vreg + 2;
        let oneshot_thresh = next_vreg + 3;
        let is_oneshot = next_vreg + 4;
        next_vreg += 5;

        let bb0 = SsaBlock {
            id: 0,
            params: Vec::new(),
            insts: vec![
                SsaInst::ClosureFlags {
                    dst: flags_v,
                    closure: 0,
                },
                SsaInst::ConstInt {
                    dst: neg1_v,
                    val: -1,
                },
                SsaInst::BinOp {
                    dst: is_step_v,
                    op: PrimOp::Gt,
                    lhs: flags_v,
                    rhs: neg1_v,
                },
            ],
            term: SsaTerm::CondBr {
                cond: is_step_v,
                then_target: 1,
                then_args: Vec::new(),
                else_target: 2,
                else_args: Vec::new(),
            },
        };

        let step_res = next_vreg;
        next_vreg += 1;
        let bb1 = SsaBlock {
            id: 1,
            params: Vec::new(),
            insts: vec![
                SsaInst::ApplyClosureStep {
                    dst: step_res,
                    closure: 0,
                    args: arg_vregs.clone(),
                },
                SsaInst::ConstInt {
                    dst: oneshot_thresh,
                    val: 0x4000_0000,
                },
                SsaInst::BinOp {
                    dst: is_oneshot,
                    op: PrimOp::Ge,
                    lhs: flags_v,
                    rhs: oneshot_thresh,
                },
            ],
            term: SsaTerm::CondBr {
                cond: is_oneshot,
                then_target: 3,
                then_args: Vec::new(),
                else_target: 4,
                else_args: Vec::new(),
            },
        };

        let val_res = next_vreg;
        let done_res = next_vreg + 1;
        next_vreg += 2;
        let bb2 = SsaBlock {
            id: 2,
            params: Vec::new(),
            insts: vec![
                SsaInst::ApplyClosure {
                    dst: val_res,
                    closure: 0,
                    args: arg_vregs,
                },
                SsaInst::AllocCon {
                    dst: done_res,
                    tag: TAG_TRAMP_DONE,
                    fields: vec![val_res],
                    is_local: false,
                },
            ],
            term: SsaTerm::Return { val: done_res },
        };

        let bb3 = SsaBlock {
            id: 3,
            params: Vec::new(),
            insts: Vec::new(),
            term: SsaTerm::Return { val: step_res },
        };

        let bb4 = SsaBlock {
            id: 4,
            params: Vec::new(),
            insts: Vec::new(),
            term: SsaTerm::Return { val: step_res },
        };

        let mut vt = vec![ValType::Unknown; next_vreg];
        if !vt.is_empty() {
            vt[0] = ValType::HeapPtr;
        }
        vt[flags_v] = ValType::Scalar;
        vt[neg1_v] = ValType::Scalar;
        vt[is_step_v] = ValType::Scalar;
        vt[oneshot_thresh] = ValType::Scalar;
        vt[is_oneshot] = ValType::Scalar;
        vt[step_res] = ValType::HeapPtr;
        vt[done_res] = ValType::HeapPtr;
        program.funcs.push(SsaFunc {
            name: format!("__tramp_apply_step_{arity}"),
            is_pub: false,
            params,
            borrowed_params: (0..arity).collect(),
            unique_params: BTreeSet::new(),
            returns_bounce: true,
            step_func: None,
            blocks: vec![bb0, bb1, bb2, bb3, bb4],
            num_vregs: next_vreg,
            vreg_types: vt,
            ret_type: ValType::HeapPtr,
            purity: Purity::PartialPure,
        });
    }

    let empty_seeds = BTreeMap::new();
    let _ = infer_vreg_types_impl(program, &empty_seeds, stats, false);
    debug_assert!(
        verify_uniform_representation(program).is_ok(),
        "ADR 0053/0067 mSSA verification failed after trampolines: {:?}",
        verify_uniform_representation(program)
    );
}

fn collect_live_vregs(func: &SsaFunc) -> Vec<bool> {
    let n = func.num_vregs;
    let mut live = vec![false; n];
    let mark = |live: &mut [bool], v: VReg| {
        if v < live.len() {
            live[v] = true;
        }
    };
    for &p in &func.params {
        mark(&mut live, p);
    }
    for bb in &func.blocks {
        for &p in &bb.params {
            mark(&mut live, p);
        }
        for inst in &bb.insts {
            if let Some(d) = inst_dst(inst) {
                mark(&mut live, d);
            }
            for_each_inst_input(inst, |u| {
                mark(&mut live, u);
            });
        }
        for u in term_inputs(&bb.term) {
            mark(&mut live, u);
        }
    }
    live
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosedCtorFieldKind {
    Uniform,
    RawScalar,
    Exact(ValType),
}

impl ClosedCtorFieldKind {
    #[must_use]
    pub const fn exact_val_type(self) -> Option<ValType> {
        match self {
            Self::Uniform => None,
            Self::RawScalar => Some(ValType::Scalar),
            Self::Exact(ty) => Some(ty),
        }
    }
}

/// Maps constructor `tag` to per-field representation kind.
pub type CtorFieldLayoutMap = BTreeMap<u32, Vec<ClosedCtorFieldKind>>;

fn infer_local_vreg_scalar_map(
    func: &SsaFunc,
    alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
) -> Vec<ValType> {
    let mut types: Vec<ValType> = (0..func.num_vregs)
        .map(|v| func.vreg_types.get(v).copied().unwrap_or(ValType::Unknown))
        .collect();
    for bb in &func.blocks {
        for inst in &bb.insts {
            let inferred = match inst {
                SsaInst::ConstInt { dst, .. }
                | SsaInst::ConstBool { dst, .. }
                | SsaInst::LoadTag { dst, .. }
                | SsaInst::ClosureFlags { dst, .. }
                | SsaInst::DropReuse { dst_token: dst, .. }
                | SsaInst::ExcCheck { dst }
                | SsaInst::UnboxInt { dst, .. }
                | SsaInst::UntagImm63 { dst, .. }
                | SsaInst::DecodeBits { dst, .. } => Some((*dst, ValType::Scalar)),
                SsaInst::ConstTaggedInt { dst, .. } | SsaInst::TagImm63 { dst, .. } => {
                    Some((*dst, ValType::TaggedImm63))
                }
                SsaInst::ConstFloat { dst, .. } | SsaInst::UnboxF64 { dst, .. } => {
                    Some((*dst, ValType::Float64))
                }
                SsaInst::BigIntLit { dst, .. } => Some((*dst, ValType::SmallInt)),
                SsaInst::HostOpaqueLit { dst, .. } => Some((*dst, ValType::HostOpaque)),
                SsaInst::AllocCon { dst, .. }
                | SsaInst::AllocReuse { dst, .. }
                | SsaInst::MakeClosure { dst, .. }
                | SsaInst::MakeBounceClosure { dst, .. }
                | SsaInst::AllocThunk { dst, .. }
                | SsaInst::ConstStr { dst, .. } => Some((*dst, ValType::HeapPtr)),
                SsaInst::Copy { dst, src } => {
                    Some((*dst, types.get(*src).copied().unwrap_or(ValType::Unknown)))
                }
                SsaInst::LoadField { dst, src, index } => alloc_ctor_fields
                    .get(&(func.name.clone(), *src))
                    .and_then(|fts| fts.get(*index).copied())
                    .filter(|t| *t != ValType::Unknown)
                    .map(|t| (*dst, t)),
                SsaInst::UnOp { dst, op, arg } => {
                    let aty = types.get(*arg).copied().unwrap_or(ValType::Unknown);
                    let ty = match op {
                        PrimOp::CharToStr | PrimOp::IntToStr | PrimOp::RefNew => ValType::HeapPtr,
                        PrimOp::BytesNew => ValType::Bytes,
                        PrimOp::RefGet => ValType::Unknown,
                        PrimOp::FNeg
                        | PrimOp::FSqrt
                        | PrimOp::FAbs
                        | PrimOp::IntToFloat
                        | PrimOp::FRound32 => ValType::Float64,
                        PrimOp::ExactFromSmall => ValType::SmallInt,
                        PrimOp::BitNot
                        | PrimOp::FloatToInt
                        | PrimOp::StrLen
                        | PrimOp::ArrayLen
                        | PrimOp::BytesLen
                        | PrimOp::ExactIsSmall
                        | PrimOp::ExactSmallVal => ValType::Scalar,
                        _ if aty == ValType::SmallInt || func.ret_type == ValType::SmallInt => {
                            ValType::SmallInt
                        }
                        _ => ValType::Scalar,
                    };
                    Some((*dst, ty))
                }
                SsaInst::BinOp { dst, op, lhs, rhs } => {
                    let lty = types.get(*lhs).copied().unwrap_or(ValType::Unknown);
                    let rty = types.get(*rhs).copied().unwrap_or(ValType::Unknown);
                    let ty = if matches!(op, PrimOp::Append | PrimOp::ArrayNew) {
                        ValType::HeapPtr
                    } else if *op == PrimOp::ArrayGet {
                        ValType::Unknown
                    } else if matches!(
                        op,
                        PrimOp::FAdd | PrimOp::FSub | PrimOp::FMul | PrimOp::FDiv
                    ) {
                        ValType::Float64
                    } else if lty == ValType::SmallInt || rty == ValType::SmallInt {
                        if matches!(
                            op,
                            PrimOp::Eq
                                | PrimOp::Ne
                                | PrimOp::Lt
                                | PrimOp::Le
                                | PrimOp::Gt
                                | PrimOp::Ge
                                | PrimOp::ULt
                                | PrimOp::ULe
                                | PrimOp::UGt
                                | PrimOp::UGe
                                | PrimOp::StrEq
                                | PrimOp::BitAnd
                                | PrimOp::BitOr
                                | PrimOp::BitXor
                                | PrimOp::Shl
                                | PrimOp::AShr
                                | PrimOp::LShr
                                | PrimOp::UDiv
                                | PrimOp::UMod
                                | PrimOp::StrByteAt
                                | PrimOp::RefSet
                                | PrimOp::BytesGet
                                | PrimOp::BytesGetU32
                        ) {
                            ValType::Scalar
                        } else {
                            ValType::SmallInt
                        }
                    } else {
                        ValType::Scalar
                    };
                    Some((*dst, ty))
                }
                _ => None,
            };
            if let Some((dst, ty)) = inferred
                && dst < types.len()
                && types[dst] == ValType::Unknown
                && ty != ValType::Unknown
            {
                types[dst] = ty;
            }
        }
    }
    types
}

/// Analyzes closed monomorphic constructors whose fields never escape external boundaries.
pub fn analyze_closed_ctor_fields(program: &SsaProgram) -> CtorFieldLayoutMap {
    analyze_closed_ctor_fields_with_seeds(program, &BTreeMap::new())
}

fn analyze_closed_ctor_fields_with_seeds(
    program: &SsaProgram,
    alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
) -> CtorFieldLayoutMap {
    let fn_count = program.funcs.len();
    let mut fn_idx_by_name: BTreeMap<&str, usize> = BTreeMap::new();
    for (fi, f) in program.funcs.iter().enumerate() {
        fn_idx_by_name.insert(f.name.as_str(), fi);
    }

    // 1. Track which constructor tags may flow into each (func_idx, vreg), and which vregs
    //    may originate from a public function's non-raw parameter.
    let mut tags_of: Vec<Vec<BTreeSet<u32>>> = program
        .funcs
        .iter()
        .map(|f| vec![BTreeSet::new(); f.num_vregs])
        .collect();
    let mut from_pub_param: Vec<Vec<bool>> = program
        .funcs
        .iter()
        .map(|f| vec![false; f.num_vregs])
        .collect();
    let mut escaping_tags: BTreeSet<u32> = BTreeSet::new();

    for (fi, f) in program.funcs.iter().enumerate() {
        if f.is_pub {
            for &p in &f.params {
                let pty = f.vreg_types.get(p).copied().unwrap_or(ValType::Unknown);
                if !is_raw_val_type(pty) && p < f.num_vregs {
                    from_pub_param[fi][p] = true;
                }
            }
        }
        for bb in &f.blocks {
            for inst in &bb.insts {
                if let SsaInst::AllocCon { dst, tag, .. } | SsaInst::AllocReuse { dst, tag, .. } =
                    inst
                    && *dst < f.num_vregs
                {
                    tags_of[fi][*dst].insert(*tag);
                }
            }
        }
    }

    // Precompute tag comparison checks: LoadTag { dst: tag_v, src } + BinOp(Eq, tag_v, const_tag)
    let mut tag_checks_per_fn: Vec<Vec<(VReg, u32)>> = vec![Vec::new(); fn_count];
    for (fi, f) in program.funcs.iter().enumerate() {
        let mut load_tag_src: BTreeMap<VReg, VReg> = BTreeMap::new();
        let mut const_ints: BTreeMap<VReg, i64> = BTreeMap::new();
        for bb in &f.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::LoadTag { dst, src } => {
                        load_tag_src.insert(*dst, *src);
                    }
                    SsaInst::ConstInt { dst, val } => {
                        const_ints.insert(*dst, *val);
                    }
                    _ => {}
                }
            }
        }
        for bb in &f.blocks {
            for inst in &bb.insts {
                if let SsaInst::BinOp {
                    op: PrimOp::Eq,
                    lhs,
                    rhs,
                    ..
                } = inst
                {
                    if let (Some(&src), Some(&tag_val)) =
                        (load_tag_src.get(lhs), const_ints.get(rhs))
                        && let Ok(tag_u32) = u32::try_from(tag_val)
                    {
                        tag_checks_per_fn[fi].push((src, tag_u32));
                    } else if let (Some(&src), Some(&tag_val)) =
                        (load_tag_src.get(rhs), const_ints.get(lhs))
                        && let Ok(tag_u32) = u32::try_from(tag_val)
                    {
                        tag_checks_per_fn[fi].push((src, tag_u32));
                    }
                }
            }
        }
    }

    // Fixed-point propagation of tags_of and from_pub_param
    let mut changed = true;
    while changed {
        changed = false;
        for (fi, f) in program.funcs.iter().enumerate() {
            let mut propagate_edge = |src_fi: usize, src_v: VReg, dst_fi: usize, dst_v: VReg| {
                if src_v >= tags_of[src_fi].len() || dst_v >= tags_of[dst_fi].len() {
                    return;
                }
                if src_fi == dst_fi && src_v == dst_v {
                    return;
                }
                let src_tags = tags_of[src_fi][src_v].clone();
                for t in src_tags {
                    if tags_of[dst_fi][dst_v].insert(t) {
                        changed = true;
                    }
                }
                if from_pub_param[src_fi][src_v] && !from_pub_param[dst_fi][dst_v] {
                    from_pub_param[dst_fi][dst_v] = true;
                    changed = true;
                }
            };

            for bb in &f.blocks {
                for inst in &bb.insts {
                    match inst {
                        SsaInst::Copy { dst, src } | SsaInst::Force { dst, src } => {
                            propagate_edge(fi, *src, fi, *dst);
                        }
                        SsaInst::Select {
                            dst,
                            then_val,
                            else_val,
                            ..
                        } => {
                            propagate_edge(fi, *then_val, fi, *dst);
                            propagate_edge(fi, *else_val, fi, *dst);
                        }
                        SsaInst::AllocCon { dst, fields, .. }
                        | SsaInst::AllocReuse { dst, fields, .. } => {
                            for &fv in fields {
                                propagate_edge(fi, fv, fi, *dst);
                            }
                        }
                        SsaInst::Call {
                            dst,
                            func: callee,
                            args,
                        } => {
                            if let Some(&cfi) = fn_idx_by_name.get(callee.as_str()) {
                                for (idx, &arg) in args.iter().enumerate() {
                                    if let Some(&cp) = program.funcs[cfi].params.get(idx) {
                                        propagate_edge(fi, arg, cfi, cp);
                                    }
                                }
                                for cbb in &program.funcs[cfi].blocks {
                                    if let SsaTerm::Return { val } = cbb.term {
                                        propagate_edge(cfi, val, fi, *dst);
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                match &bb.term {
                    SsaTerm::Br { target, args } => {
                        if let Some(tbb) = f.blocks.get(*target) {
                            for (idx, &a) in args.iter().enumerate() {
                                if let Some(&tp) = tbb.params.get(idx) {
                                    propagate_edge(fi, a, fi, tp);
                                }
                            }
                        }
                    }
                    SsaTerm::CondBr {
                        then_target,
                        then_args,
                        else_target,
                        else_args,
                        ..
                    } => {
                        if let Some(tbb) = f.blocks.get(*then_target) {
                            for (idx, &a) in then_args.iter().enumerate() {
                                if let Some(&tp) = tbb.params.get(idx) {
                                    propagate_edge(fi, a, fi, tp);
                                }
                            }
                        }
                        if let Some(ebb) = f.blocks.get(*else_target) {
                            for (idx, &a) in else_args.iter().enumerate() {
                                if let Some(&ep) = ebb.params.get(idx) {
                                    propagate_edge(fi, a, fi, ep);
                                }
                            }
                        }
                    }
                    SsaTerm::TailCall {
                        func: callee, args, ..
                    } => {
                        if let Some(&cfi) = fn_idx_by_name.get(callee.as_str()) {
                            for (idx, &arg) in args.iter().enumerate() {
                                if let Some(&cp) = program.funcs[cfi].params.get(idx) {
                                    propagate_edge(fi, arg, cfi, cp);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // 2. Collect escaping constructor tags.
    for (fi, f) in program.funcs.iter().enumerate() {
        for &(src, tag) in &tag_checks_per_fn[fi] {
            if src < from_pub_param[fi].len() && from_pub_param[fi][src] {
                escaping_tags.insert(tag);
            }
        }
        for bb in &f.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::MakeClosure { captures, .. }
                    | SsaInst::MakeBounceClosure { captures, .. }
                    | SsaInst::AllocThunk { captures, .. } => {
                        for &c in captures {
                            if c < tags_of[fi].len() {
                                escaping_tags.extend(tags_of[fi][c].iter().copied());
                            }
                        }
                    }
                    SsaInst::HostCall { args, .. } => {
                        for &a in args {
                            if a < tags_of[fi].len() {
                                escaping_tags.extend(tags_of[fi][a].iter().copied());
                            }
                        }
                    }
                    SsaInst::MakeImmortal { obj } | SsaInst::ExcThrow { val: obj } => {
                        if *obj < tags_of[fi].len() {
                            escaping_tags.extend(tags_of[fi][*obj].iter().copied());
                        }
                    }
                    SsaInst::StoreField { val, .. } => {
                        if *val < tags_of[fi].len() {
                            escaping_tags.extend(tags_of[fi][*val].iter().copied());
                        }
                    }
                    SsaInst::BinOp {
                        op: PrimOp::RefSet,
                        rhs,
                        ..
                    } => {
                        if *rhs < tags_of[fi].len() {
                            escaping_tags.extend(tags_of[fi][*rhs].iter().copied());
                        }
                    }
                    SsaInst::UnOp {
                        op: PrimOp::RefNew,
                        arg,
                        ..
                    } => {
                        if *arg < tags_of[fi].len() {
                            escaping_tags.extend(tags_of[fi][*arg].iter().copied());
                        }
                    }
                    SsaInst::TriOp {
                        op: PrimOp::ArraySet,
                        arg2,
                        ..
                    } if *arg2 < tags_of[fi].len() => {
                        escaping_tags.extend(tags_of[fi][*arg2].iter().copied());
                    }
                    _ => {}
                }
            }
            if f.is_pub
                && let SsaTerm::Return { val } = bb.term
                && val < tags_of[fi].len()
            {
                escaping_tags.extend(tags_of[fi][val].iter().copied());
            }
        }
    }

    // 3. Aggregate exact field types across all AllocCon / AllocReuse sites per tag.
    let mut ctor_info_by_tag: BTreeMap<u32, &CtorInfo> = BTreeMap::new();
    for info in program.ctors.values() {
        ctor_info_by_tag.insert(info.tag, info);
    }

    let mut field_kinds_acc: BTreeMap<u32, Vec<Option<ValType>>> = BTreeMap::new();
    for f in &program.funcs {
        let local_types = infer_local_vreg_scalar_map(f, alloc_ctor_fields);
        for bb in &f.blocks {
            for inst in &bb.insts {
                if let SsaInst::AllocCon {
                    dst, tag, fields, ..
                }
                | SsaInst::AllocReuse {
                    dst, tag, fields, ..
                } = inst
                {
                    let seeded = alloc_ctor_fields.get(&(f.name.clone(), *dst));
                    let entry = field_kinds_acc
                        .entry(*tag)
                        .or_insert_with(|| vec![None; fields.len()]);
                    if entry.len() < fields.len() {
                        entry.resize(fields.len(), Some(ValType::Unknown));
                    }
                    for (idx, &fv) in fields.iter().enumerate() {
                        let inferred_ty = local_types.get(fv).copied().unwrap_or(ValType::Unknown);
                        let seed_ty = seeded
                            .and_then(|s| s.get(idx).copied())
                            .unwrap_or(ValType::Unknown);
                        let site_ty = if inferred_ty != ValType::Unknown {
                            inferred_ty
                        } else {
                            seed_ty
                        };
                        let declared_ty = ctor_info_by_tag
                            .get(tag)
                            .and_then(|c| c.field_types.get(idx).copied())
                            .unwrap_or(ValType::Unknown);
                        let merged_site =
                            if declared_ty != ValType::Unknown && site_ty != declared_ty {
                                ValType::Unknown
                            } else {
                                site_ty
                            };
                        entry[idx] = join_val_type(entry[idx], Some(merged_site));
                    }
                }
            }
        }
    }

    let mut layout = CtorFieldLayoutMap::new();
    for (tag, acc_tys) in field_kinds_acc {
        let escaped = escaping_tags.contains(&tag);
        let kinds = acc_tys
            .into_iter()
            .map(|ty| {
                if escaped {
                    ClosedCtorFieldKind::Uniform
                } else {
                    match ty {
                        Some(ValType::Scalar) => ClosedCtorFieldKind::RawScalar,
                        Some(ValType::Unknown) | None => ClosedCtorFieldKind::Uniform,
                        Some(exact) => ClosedCtorFieldKind::Exact(exact),
                    }
                }
            })
            .collect();
        layout.insert(tag, kinds);
    }
    layout
}

fn analyze_closed_ctor_fields_for_subset(
    program: &SsaProgram,
    func_indices: &[usize],
    alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
) -> CtorFieldLayoutMap {
    let subset_funcs: Vec<SsaFunc> = func_indices
        .iter()
        .map(|&fi| program.funcs[fi].clone())
        .collect();
    let sub_prog = SsaProgram {
        funcs: subset_funcs,
        ctors: BTreeMap::new(),
        host_effects: program.host_effects.clone(),
        reachable_ctors: None,
    };
    analyze_closed_ctor_fields_with_seeds(&sub_prog, alloc_ctor_fields)
}

fn analyze_closed_ctor_fields_per_fn_with_seeds(
    program: &SsaProgram,
    alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
) -> Vec<CtorFieldLayoutMap> {
    let global = analyze_closed_ctor_fields_with_seeds(program, alloc_ctor_fields);
    let mut tag_ctor_counts: BTreeMap<u32, usize> = BTreeMap::new();
    for info in program.ctors.values() {
        *tag_ctor_counts.entry(info.tag).or_insert(0) += 1;
    }
    let has_colliding_tags = tag_ctor_counts.values().any(|&c| c > 1);
    if !has_colliding_tags || program.funcs.is_empty() {
        return vec![global; program.funcs.len()];
    }

    let n = program.funcs.len();
    let mut fn_idx_by_name: BTreeMap<&str, usize> = BTreeMap::new();
    for (fi, f) in program.funcs.iter().enumerate() {
        fn_idx_by_name.insert(f.name.as_str(), fi);
    }
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (fi, f) in program.funcs.iter().enumerate() {
        let mut add_edge = |callee: &str| {
            if let Some(&cfi) = fn_idx_by_name.get(callee) {
                adj[fi].push(cfi);
                adj[cfi].push(fi);
            }
        };
        for bb in &f.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::Call { func: c, .. }
                    | SsaInst::MakeClosure { func: c, .. }
                    | SsaInst::MakeBounceClosure { func: c, .. }
                    | SsaInst::AllocThunk { func: c, .. } => add_edge(c),
                    _ => {}
                }
            }
            if let SsaTerm::TailCall { func: c, .. } = &bb.term {
                add_edge(c);
            }
        }
    }

    let mut comp_id = vec![usize::MAX; n];
    let mut comp_layouts: Vec<CtorFieldLayoutMap> = Vec::new();
    for start in 0..n {
        if comp_id[start] != usize::MAX {
            continue;
        }
        let cid = comp_layouts.len();
        let mut stack = vec![start];
        let mut members = Vec::new();
        comp_id[start] = cid;
        while let Some(u) = stack.pop() {
            members.push(u);
            for &v in &adj[u] {
                if comp_id[v] == usize::MAX {
                    comp_id[v] = cid;
                    stack.push(v);
                }
            }
        }
        let mut sub_layout =
            analyze_closed_ctor_fields_for_subset(program, &members, alloc_ctor_fields);
        for (tag, kinds) in &global {
            if tag_ctor_counts.get(tag).copied().unwrap_or(0) <= 1 {
                sub_layout.insert(*tag, kinds.clone());
            }
        }
        comp_layouts.push(sub_layout);
    }

    (0..n).map(|fi| comp_layouts[comp_id[fi]].clone()).collect()
}

fn compute_known_tags_per_bb(func: &SsaFunc) -> Vec<BTreeMap<VReg, u32>> {
    let num_bbs = func.blocks.len();
    let mut known_tags: Vec<BTreeMap<VReg, u32>> = vec![BTreeMap::new(); num_bbs];
    let mut load_tag_src: BTreeMap<VReg, VReg> = BTreeMap::new();
    let mut const_ints: BTreeMap<VReg, i64> = BTreeMap::new();
    let mut eq_tag_cond: BTreeMap<VReg, (VReg, u32)> = BTreeMap::new();

    for bb in &func.blocks {
        for inst in &bb.insts {
            match inst {
                SsaInst::LoadTag { dst, src } => {
                    load_tag_src.insert(*dst, *src);
                }
                SsaInst::ConstInt { dst, val } => {
                    const_ints.insert(*dst, *val);
                }
                _ => {}
            }
        }
    }
    for bb in &func.blocks {
        for inst in &bb.insts {
            if let SsaInst::BinOp {
                dst,
                op: PrimOp::Eq,
                lhs,
                rhs,
            } = inst
            {
                if let (Some(&src), Some(&tag_val)) = (load_tag_src.get(lhs), const_ints.get(rhs))
                    && let Ok(tag_u32) = u32::try_from(tag_val)
                {
                    eq_tag_cond.insert(*dst, (src, tag_u32));
                } else if let (Some(&src), Some(&tag_val)) =
                    (load_tag_src.get(rhs), const_ints.get(lhs))
                    && let Ok(tag_u32) = u32::try_from(tag_val)
                {
                    eq_tag_cond.insert(*dst, (src, tag_u32));
                }
            }
        }
    }

    let mut pred_count = vec![0usize; num_bbs];
    for bb in &func.blocks {
        for target in term_targets(&bb.term) {
            if target < num_bbs {
                pred_count[target] += 1;
            }
        }
    }

    for (bi, bb) in func.blocks.iter().enumerate() {
        for inst in &bb.insts {
            match inst {
                SsaInst::AllocCon { dst, tag, .. } | SsaInst::AllocReuse { dst, tag, .. } => {
                    known_tags[bi].insert(*dst, *tag);
                }
                SsaInst::Copy { dst, src } => {
                    if let Some(&tag) = known_tags[bi].get(src) {
                        known_tags[bi].insert(*dst, tag);
                    }
                }
                _ => {}
            }
        }
        if let SsaTerm::CondBr {
            cond, then_target, ..
        } = bb.term
            && let Some(&(src, tag)) = eq_tag_cond.get(&cond)
            && then_target < num_bbs
            && pred_count[then_target] == 1
        {
            known_tags[then_target].insert(src, tag);
        }
    }

    known_tags
}

pub fn infer_vreg_types(program: &mut SsaProgram, stats: &mut OptimizationStats) {
    let empty_seeds = BTreeMap::new();
    let _ = infer_vreg_types_impl(program, &empty_seeds, stats, true);
}

/// Runs HLIR type inference and closed-constructor analysis exactly once, returning the
/// layout summary for reuse by LLIR boxing lowering (root ADR 0149 I2).
pub fn infer_vreg_types_with_analysis(
    program: &mut SsaProgram,
    alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
    stats: &mut OptimizationStats,
) -> HlirTypeAnalysis {
    infer_vreg_types_impl(program, alloc_ctor_fields, stats, true)
}

fn infer_vreg_types_impl(
    program: &mut SsaProgram,
    alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
    stats: &mut OptimizationStats,
    use_ctor_layout: bool,
) -> HlirTypeAnalysis {
    let (ctor_layouts, closed_ctor_analysis_runs) = if use_ctor_layout {
        (
            analyze_closed_ctor_fields_per_fn_with_seeds(program, alloc_ctor_fields),
            1,
        )
    } else {
        (vec![CtorFieldLayoutMap::new(); program.funcs.len()], 0)
    };
    let mut fn_syms = SymTable::with_capacity(program.funcs.len());
    let mut func_ids = Vec::with_capacity(program.funcs.len());
    let mut func_ret_types = Vec::with_capacity(program.funcs.len());
    let mut func_param_types: Vec<Vec<ValType>> = Vec::with_capacity(program.funcs.len());
    for f in &program.funcs {
        let id = fn_syms.intern(&f.name);
        let idx = id.as_usize();
        func_ids.push(idx);
        let pts: Vec<ValType> = f
            .params
            .iter()
            .map(|r| f.vreg_types.get(*r).copied().unwrap_or(ValType::Unknown))
            .collect();
        if idx < func_ret_types.len() {
            func_ret_types[idx] = f.ret_type;
            func_param_types[idx] = pts;
        } else {
            func_ret_types.push(f.ret_type);
            func_param_types.push(pts);
        }
    }
    let fn_count = fn_syms.len();
    let mut closure_captured = BitSet::with_bits(fn_count);
    let mut thunk_target_fns = BitSet::with_bits(fn_count);
    for f in &program.funcs {
        for bb in &f.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::MakeClosure { func, .. } | SsaInst::MakeBounceClosure { func, .. } => {
                        if let Some(id) = fn_syms.get(func) {
                            closure_captured.insert(id.as_usize());
                        }
                    }
                    SsaInst::AllocThunk { func, .. } => {
                        if let Some(id) = fn_syms.get(func) {
                            closure_captured.insert(id.as_usize());
                            thunk_target_fns.insert(id.as_usize());
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let _ = &thunk_target_fns;

    // Identify locally-closed closure functions: every MakeClosure referencing `fid`
    // flows strictly to ApplyClosure / TailApplyClosure callees and never escapes.
    let mut closure_escapes = BitSet::with_bits(fn_count);
    let mut all_closure_origins: Vec<Vec<ValOrigin>> = Vec::with_capacity(program.funcs.len());
    for f in &program.funcs {
        let mut origins = vec![ValOrigin::None; f.num_vregs];
        for bb in &f.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::MakeClosure { dst, func, .. } => {
                        if let Some(id) = fn_syms.get(func) {
                            origins[*dst] = ValOrigin::One(id.as_usize());
                        }
                    }
                    SsaInst::MakeBounceClosure { func, .. } => {
                        if let Some(id) = fn_syms.get(func) {
                            closure_escapes.insert(id.as_usize());
                        }
                    }
                    _ => {}
                }
            }
        }
        // Simple forward propagation for Copy/Select/block args.
        let mut o_changed = true;
        while o_changed {
            o_changed = false;
            for bb in &f.blocks {
                for inst in &bb.insts {
                    match inst {
                        SsaInst::Copy { dst, src } => {
                            let next = ValOrigin::join(origins[*dst], origins[*src]);
                            if next != origins[*dst] {
                                origins[*dst] = next;
                                o_changed = true;
                            }
                        }
                        SsaInst::Select {
                            dst,
                            then_val,
                            else_val,
                            ..
                        } => {
                            let j = ValOrigin::join(origins[*then_val], origins[*else_val]);
                            let next = ValOrigin::join(origins[*dst], j);
                            if next != origins[*dst] {
                                origins[*dst] = next;
                                o_changed = true;
                            }
                        }
                        _ => {}
                    }
                }
                match &bb.term {
                    SsaTerm::Br { target, args } => {
                        if let Some(tbb) = f.blocks.get(*target) {
                            for (&p, &a) in tbb.params.iter().zip(args.iter()) {
                                let next = ValOrigin::join(origins[p], origins[a]);
                                if next != origins[p] {
                                    origins[p] = next;
                                    o_changed = true;
                                }
                            }
                        }
                    }
                    SsaTerm::CondBr {
                        then_target,
                        then_args,
                        else_target,
                        else_args,
                        ..
                    } => {
                        for (target, args) in [(then_target, then_args), (else_target, else_args)] {
                            if let Some(tbb) = f.blocks.get(*target) {
                                for (&p, &a) in tbb.params.iter().zip(args.iter()) {
                                    let next = ValOrigin::join(origins[p], origins[a]);
                                    if next != origins[p] {
                                        origins[p] = next;
                                        o_changed = true;
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let mark_escape = |v: VReg, origins: &[ValOrigin], esc: &mut BitSet| {
            if let Some(ValOrigin::One(id)) = origins.get(v).copied() {
                esc.insert(id);
            }
        };
        for bb in &f.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::Copy { .. }
                    | SsaInst::Select { .. }
                    | SsaInst::MakeClosure { .. }
                    | SsaInst::Dup { .. }
                    | SsaInst::Drop { .. }
                    | SsaInst::ApplyClosure { .. } => {
                        if let SsaInst::ApplyClosure { args, .. } = inst {
                            for &a in args {
                                mark_escape(a, &origins, &mut closure_escapes);
                            }
                        }
                    }
                    other => {
                        for_each_inst_input(other, |r| {
                            mark_escape(r, &origins, &mut closure_escapes);
                        });
                    }
                }
            }
            match &bb.term {
                SsaTerm::Return { val } => mark_escape(*val, &origins, &mut closure_escapes),
                SsaTerm::TailCall { args, .. } => {
                    for &a in args {
                        mark_escape(a, &origins, &mut closure_escapes);
                    }
                }
                SsaTerm::TailApplyClosure { args, .. } => {
                    for &a in args {
                        mark_escape(a, &origins, &mut closure_escapes);
                    }
                }
                SsaTerm::Br { .. } | SsaTerm::CondBr { .. } | SsaTerm::Trap => {}
            }
        }
        all_closure_origins.push(origins);
    }

    let reachable_per_func: Vec<Vec<bool>> = program
        .funcs
        .iter()
        .map(|f| compute_reachable_blocks(&f.blocks))
        .collect();
    let mut incoming_set = BitSet::with_bits(fn_count);
    let mut incoming_args: Vec<Vec<Option<ValType>>> = vec![Vec::new(); fn_count];

    let max_iters = program.funcs.len() * 2 + 4;
    for _ in 0..max_iters {
        let mut changed = false;
        for (fi, func) in program.funcs.iter_mut().enumerate() {
            let fid = func_ids[fi];
            let pts = &func_param_types[fid];
            for (idx, &r) in func.params.iter().enumerate() {
                if r < func.vreg_types.len()
                    && func.vreg_types[r] == ValType::Unknown
                    && let Some(&pt) = pts.get(idx)
                    && pt != ValType::Unknown
                {
                    func.vreg_types[r] = pt;
                }
            }
            infer_func_vreg_types(
                func,
                &fn_syms,
                &func_ret_types,
                use_ctor_layout.then_some(&ctor_layouts[fi]),
                alloc_ctor_fields,
            );

            if !func.is_pub && func.ret_type == ValType::Unknown {
                let reachable = &reachable_per_func[fi];
                let mut ret_acc: Option<ValType> = None;
                for (bi, bb) in func.blocks.iter().enumerate() {
                    if !reachable[bi] {
                        continue;
                    }
                    match &bb.term {
                        SsaTerm::Return { val } => {
                            let ty = func
                                .vreg_types
                                .get(*val)
                                .copied()
                                .unwrap_or(ValType::Unknown);
                            ret_acc = join_val_type(ret_acc, Some(ty));
                        }
                        SsaTerm::TailCall { func: callee, .. } => {
                            if callee != &func.name {
                                let ty = fn_syms
                                    .get(callee)
                                    .map_or(ValType::Unknown, |id| func_ret_types[id.as_usize()]);
                                ret_acc = join_val_type(ret_acc, Some(ty));
                            }
                        }
                        SsaTerm::TailApplyClosure { closure, .. } => {
                            let ty = all_closure_origins
                                .get(fi)
                                .and_then(|o| o.get(*closure).copied())
                                .and_then(|orig| match orig {
                                    ValOrigin::One(cid) => {
                                        let rt = func_ret_types[cid];
                                        if is_raw_val_type(rt) {
                                            Some(ValType::Unknown)
                                        } else {
                                            Some(rt)
                                        }
                                    }
                                    _ => None,
                                })
                                .unwrap_or(ValType::Unknown);
                            ret_acc = join_val_type(ret_acc, Some(ty));
                        }
                        _ => {}
                    }
                }
                if let Some(inferred_ret) = ret_acc
                    && inferred_ret != ValType::Unknown
                    && func_ret_types[fid] != inferred_ret
                {
                    func_ret_types[fid] = inferred_ret;
                    changed = true;
                }
            }
        }

        // Propagate direct Call / TailCall and locally-closed ApplyClosure argument types.
        incoming_set.clear();
        for (fi, func) in program.funcs.iter().enumerate() {
            let reachable = &reachable_per_func[fi];
            let origins = &all_closure_origins[fi];
            for (bi, bb) in func.blocks.iter().enumerate() {
                if !reachable[bi] {
                    continue;
                }
                let mut record_call_id = |idx: usize, args: &[VReg]| {
                    if incoming_set.insert(idx) {
                        incoming_args[idx].clear();
                        incoming_args[idx].resize(args.len(), None);
                    } else if incoming_args[idx].len() != args.len() {
                        return;
                    }
                    let entry = &mut incoming_args[idx];
                    for (i, &a) in args.iter().enumerate() {
                        let ty = func.vreg_types.get(a).copied().unwrap_or(ValType::Unknown);
                        entry[i] = join_val_type(entry[i], Some(ty));
                    }
                };
                for inst in &bb.insts {
                    match inst {
                        SsaInst::Call {
                            func: callee, args, ..
                        } => {
                            if let Some(cid) = fn_syms.get(callee) {
                                record_call_id(cid.as_usize(), args);
                            }
                        }
                        SsaInst::ApplyClosure { closure, args, .. } => {
                            if let Some(ValOrigin::One(cid)) = origins.get(*closure).copied()
                                && !closure_escapes.contains(cid)
                            {
                                record_call_id(cid, args);
                            }
                        }
                        _ => {}
                    }
                }
                match &bb.term {
                    SsaTerm::TailCall { func: callee, args } => {
                        if let Some(cid) = fn_syms.get(callee) {
                            record_call_id(cid.as_usize(), args);
                        }
                    }
                    SsaTerm::TailApplyClosure { closure, args } => {
                        if let Some(ValOrigin::One(cid)) = origins.get(*closure).copied()
                            && !closure_escapes.contains(cid)
                        {
                            record_call_id(cid, args);
                        }
                    }
                    _ => {}
                }
            }
        }
        for (fi, func) in program.funcs.iter().enumerate() {
            let fid = func_ids[fi];
            let is_locally_closed_closure = closure_captured.contains(fid)
                && !closure_escapes.contains(fid)
                && !thunk_target_fns.contains(fid);
            if func.is_pub
                || func.name == "main"
                || (closure_captured.contains(fid) && !is_locally_closed_closure)
            {
                continue;
            }
            if incoming_set.contains(fid) {
                let callees_args = &incoming_args[fid];
                let pts = &mut func_param_types[fid];
                for (i, &inc) in callees_args.iter().enumerate() {
                    if let Some(ty) = inc
                        && ty != ValType::Unknown
                        && (!is_locally_closed_closure || !is_raw_val_type(ty))
                        && pts.get(i).copied() == Some(ValType::Unknown)
                    {
                        pts[i] = ty;
                        changed = true;
                    }
                }
            }
        }

        if !changed {
            break;
        }
    }

    for (fi, func) in program.funcs.iter_mut().enumerate() {
        let inferred_ret = func_ret_types[func_ids[fi]];
        if func.ret_type == ValType::Unknown && inferred_ret != ValType::Unknown {
            func.ret_type = inferred_ret;
        }
    }

    stats.scalar_vregs = 0;
    stats.heap_ptr_vregs = 0;
    stats.small_int_vregs = 0;
    stats.unknown_vregs = 0;
    for func in &mut program.funcs {
        for bb in &mut func.blocks {
            bb.insts.retain(|inst| {
                if let SsaInst::Dup { src } | SsaInst::Drop { src } = inst
                    && func.vreg_types.get(*src) == Some(&ValType::Scalar)
                {
                    stats.rc_scalar_skipped += 1;
                    false
                } else {
                    true
                }
            });
        }
        let live_vregs = collect_live_vregs(func);
        for (v, ty) in func.vreg_types.iter().enumerate() {
            if !live_vregs.get(v).copied().unwrap_or(false) {
                continue;
            }
            match ty {
                ValType::Scalar
                | ValType::Float64
                | ValType::TaggedImm63
                | ValType::Simd128
                | ValType::Simd256 => stats.scalar_vregs += 1,
                ValType::HeapPtr | ValType::HostOpaque | ValType::Bytes => {
                    stats.heap_ptr_vregs += 1
                }
                ValType::SmallInt => stats.small_int_vregs += 1,
                ValType::Unknown => stats.unknown_vregs += 1,
            }
        }
    }

    HlirTypeAnalysis {
        ctor_layouts,
        closed_ctor_analysis_runs,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValOrigin {
    None,
    One(usize),
    NonTarget,
    Mixed,
}

impl ValOrigin {
    const fn join(a: Self, b: Self) -> Self {
        match (a, b) {
            (Self::None, x) | (x, Self::None) => x,
            (Self::One(x), Self::One(y)) if x == y => Self::One(x),
            (Self::NonTarget, Self::NonTarget) => Self::NonTarget,
            _ => Self::Mixed,
        }
    }
}

fn join_val_type(cur: Option<ValType>, incoming: Option<ValType>) -> Option<ValType> {
    match (cur, incoming) {
        (None, other) => other,
        (other, None) => other,
        (Some(a), Some(b)) => {
            if a == b {
                Some(a)
            } else {
                Some(ValType::Unknown)
            }
        }
    }
}

fn update_vreg_type(types: &mut [Option<ValType>], reg: VReg, incoming: Option<ValType>) -> bool {
    let Some(slot) = types.get_mut(reg) else {
        return false;
    };
    let next = join_val_type(*slot, incoming);
    if next != *slot {
        *slot = next;
        true
    } else {
        false
    }
}

fn infer_func_vreg_types(
    func: &mut SsaFunc,
    fn_syms: &SymTable,
    func_ret_types: &[ValType],
    ctor_layout: Option<&CtorFieldLayoutMap>,
    alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
) {
    let n = func.num_vregs;
    let mut types: Vec<Option<ValType>> = vec![None; n];
    let mut thunk_origins: Vec<ValOrigin> = vec![ValOrigin::None; n];
    let mut closure_origins: Vec<ValOrigin> = vec![ValOrigin::None; n];
    let known_tags = compute_known_tags_per_bb(func);

    for &r in &func.params {
        if r < n {
            let pty = func.vreg_types.get(r).copied().unwrap_or(ValType::Unknown);
            update_vreg_type(&mut types, r, Some(pty));
            thunk_origins[r] = ValOrigin::Mixed;
            closure_origins[r] = ValOrigin::Mixed;
        }
    }

    loop {
        let mut changed = false;
        for (bi, bb) in func.blocks.iter().enumerate() {
            let bb_tags = &known_tags[bi];
            for inst in &bb.insts {
                match inst {
                    SsaInst::ConstInt { dst, .. }
                    | SsaInst::ConstBool { dst, .. }
                    | SsaInst::LoadTag { dst, .. }
                    | SsaInst::ClosureFlags { dst, .. }
                    | SsaInst::DropReuse { dst_token: dst, .. }
                    | SsaInst::ExcCheck { dst } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Scalar));
                    }
                    SsaInst::ExcTake { dst } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Unknown));
                    }
                    SsaInst::UnOp { dst, op, arg } => {
                        let a_ty = types.get(*arg).copied().flatten();
                        let ty = match op {
                            PrimOp::CharToStr | PrimOp::IntToStr | PrimOp::RefNew => {
                                ValType::HeapPtr
                            }
                            PrimOp::BytesNew => ValType::Bytes,
                            PrimOp::RefGet => ValType::Unknown,
                            PrimOp::FNeg
                            | PrimOp::FSqrt
                            | PrimOp::FAbs
                            | PrimOp::IntToFloat
                            | PrimOp::FRound32 => ValType::Float64,
                            PrimOp::BitNot
                            | PrimOp::FloatToInt
                            | PrimOp::StrLen
                            | PrimOp::ArrayLen
                            | PrimOp::BytesLen
                            | PrimOp::ExactIsSmall
                            | PrimOp::ExactSmallVal => ValType::Scalar,
                            PrimOp::ExactFromSmall => ValType::SmallInt,
                            _ => {
                                if a_ty == Some(ValType::SmallInt)
                                    || func.ret_type == ValType::SmallInt
                                {
                                    ValType::SmallInt
                                } else {
                                    ValType::Scalar
                                }
                            }
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::BinOp { dst, op, lhs, rhs } => {
                        let l_ty = types.get(*lhs).copied().flatten();
                        let r_ty = types.get(*rhs).copied().flatten();
                        let is_cmp = matches!(
                            op,
                            PrimOp::Eq
                                | PrimOp::Ne
                                | PrimOp::Lt
                                | PrimOp::Le
                                | PrimOp::Gt
                                | PrimOp::Ge
                                | PrimOp::ULt
                                | PrimOp::ULe
                                | PrimOp::UGt
                                | PrimOp::UGe
                                | PrimOp::FEq
                                | PrimOp::FNe
                                | PrimOp::FLt
                                | PrimOp::FLe
                                | PrimOp::FGt
                                | PrimOp::FGe
                                | PrimOp::StrEq
                        );
                        let is_small =
                            l_ty == Some(ValType::SmallInt) || r_ty == Some(ValType::SmallInt);
                        let ty = if matches!(op, PrimOp::Append | PrimOp::ArrayNew) {
                            ValType::HeapPtr
                        } else if *op == PrimOp::ArrayGet {
                            ValType::Unknown
                        } else if matches!(
                            op,
                            PrimOp::FAdd | PrimOp::FSub | PrimOp::FMul | PrimOp::FDiv
                        ) {
                            ValType::Float64
                        } else if !is_cmp
                            && !matches!(
                                op,
                                PrimOp::BitAnd
                                    | PrimOp::BitOr
                                    | PrimOp::BitXor
                                    | PrimOp::Shl
                                    | PrimOp::AShr
                                    | PrimOp::LShr
                                    | PrimOp::UDiv
                                    | PrimOp::UMod
                                    | PrimOp::StrByteAt
                                    | PrimOp::RefSet
                                    | PrimOp::BytesGet
                                    | PrimOp::BytesGetU32
                            )
                            && is_small
                        {
                            ValType::SmallInt
                        } else {
                            ValType::Scalar
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::ConstFloat { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Float64));
                    }
                    SsaInst::TriOp { dst, op, .. } => {
                        let ty = match op {
                            PrimOp::StrSlice => ValType::HeapPtr,
                            _ => ValType::Scalar,
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::BytesCopy { dst, .. } | SsaInst::BytesFill { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Scalar));
                    }
                    SsaInst::HostOpaqueLit { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::HostOpaque));
                    }
                    SsaInst::BigIntLit { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::SmallInt));
                    }
                    SsaInst::HostCall { dst, ret_type, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(*ret_type));
                    }
                    SsaInst::AllocCon { dst, .. }
                    | SsaInst::AllocReuse { dst, .. }
                    | SsaInst::MakeBounceClosure { dst, .. }
                    | SsaInst::ConstStr { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::HeapPtr));
                        if let Some(slot) = thunk_origins.get_mut(*dst) {
                            let next = ValOrigin::join(*slot, ValOrigin::NonTarget);
                            if next != *slot {
                                *slot = next;
                                changed = true;
                            }
                        }
                    }
                    SsaInst::MakeClosure {
                        dst, func: callee, ..
                    } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::HeapPtr));
                        if let Some(slot) = thunk_origins.get_mut(*dst) {
                            let next = ValOrigin::join(*slot, ValOrigin::NonTarget);
                            if next != *slot {
                                *slot = next;
                                changed = true;
                            }
                        }
                        let orig = fn_syms
                            .get(callee)
                            .map_or(ValOrigin::Mixed, |id| ValOrigin::One(id.as_usize()));
                        if let Some(slot) = closure_origins.get_mut(*dst) {
                            let next = ValOrigin::join(*slot, orig);
                            if next != *slot {
                                *slot = next;
                                changed = true;
                            }
                        }
                    }
                    SsaInst::AllocThunk {
                        dst, func: callee, ..
                    } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::HeapPtr));
                        let orig = fn_syms
                            .get(callee)
                            .map_or(ValOrigin::Mixed, |id| ValOrigin::One(id.as_usize()));
                        if let Some(slot) = thunk_origins.get_mut(*dst) {
                            let next = ValOrigin::join(*slot, orig);
                            if next != *slot {
                                *slot = next;
                                changed = true;
                            }
                        }
                    }
                    SsaInst::Force { dst, src } => {
                        let incoming = match types.get(*src).copied().flatten() {
                            Some(ty) if is_raw_val_type(ty) => Some(ty),
                            Some(
                                ty @ (ValType::Bytes
                                | ValType::HostOpaque
                                | ValType::TaggedImm63
                                | ValType::SmallInt),
                            ) => Some(ty),
                            Some(_) | None => match thunk_origins.get(*src).copied() {
                                Some(ValOrigin::NonTarget) => Some(ValType::HeapPtr),
                                Some(ValOrigin::One(fid)) => {
                                    let rt = func_ret_types[fid];
                                    if is_raw_val_type(rt) {
                                        Some(ValType::Unknown)
                                    } else {
                                        Some(rt)
                                    }
                                }
                                _ => types.get(*src).copied().flatten().map(|_| ValType::Unknown),
                            },
                        };
                        changed |= update_vreg_type(&mut types, *dst, incoming);
                    }
                    SsaInst::Builtin { dst, name, .. } => {
                        let ty = match name.as_str() {
                            "List.range" | "List.reverse" => ValType::HeapPtr,
                            "List.length" | "List.isEmpty" | "String.length" => ValType::Scalar,
                            _ => ValType::Unknown,
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::Call {
                        dst, func: callee, ..
                    } => {
                        let ty = fn_syms
                            .get(callee)
                            .map_or(ValType::Unknown, |id| func_ret_types[id.as_usize()]);
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::LoadField { dst, src, index } => {
                        let ty = if let Some(layout) = ctor_layout {
                            if let Some(&tag) = bb_tags.get(src) {
                                if let Some(kinds) = layout.get(&tag) {
                                    kinds
                                        .get(*index)
                                        .and_then(|k| k.exact_val_type())
                                        .unwrap_or(ValType::Unknown)
                                } else {
                                    alloc_ctor_fields
                                        .get(&(func.name.clone(), *src))
                                        .and_then(|fts| fts.get(*index).copied())
                                        .unwrap_or(ValType::Unknown)
                                }
                            } else {
                                ValType::Unknown
                            }
                        } else {
                            func.vreg_types
                                .get(*dst)
                                .copied()
                                .unwrap_or(ValType::Unknown)
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::BoxInt { dst, .. } | SsaInst::BoxF64 { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Unknown));
                    }
                    SsaInst::ConstTaggedInt { dst, .. } | SsaInst::TagImm63 { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::TaggedImm63));
                    }
                    SsaInst::UnboxInt { dst, .. }
                    | SsaInst::UntagImm63 { dst, .. }
                    | SsaInst::DecodeBits { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Scalar));
                    }
                    SsaInst::UnboxF64 { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::Float64));
                    }
                    SsaInst::SimdSplat { dst, width, .. }
                    | SsaInst::SimdIota { dst, width, .. }
                    | SsaInst::SimdLoad { dst, width, .. }
                    | SsaInst::SimdBinOp { dst, width, .. } => {
                        let ty = match width {
                            SimdWidth::W128 => ValType::Simd128,
                            SimdWidth::W256 => ValType::Simd256,
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::SimdReduce { dst, elem, .. }
                    | SsaInst::SimdExtractLane { dst, elem, .. } => {
                        let ty = match elem {
                            SimdElem::F64 => ValType::Float64,
                            _ => ValType::Scalar,
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::SimdStore { .. } => {}
                    SsaInst::ApplyClosure { dst, closure, .. } => {
                        let ty = match closure_origins.get(*closure).copied() {
                            Some(ValOrigin::One(cid)) => {
                                let rt = func_ret_types[cid];
                                if is_raw_val_type(rt) {
                                    ValType::Unknown
                                } else {
                                    rt
                                }
                            }
                            _ => ValType::Unknown,
                        };
                        changed |= update_vreg_type(&mut types, *dst, Some(ty));
                    }
                    SsaInst::ApplyClosureStep { dst, .. } | SsaInst::ApplyBounce { dst, .. } => {
                        changed |= update_vreg_type(&mut types, *dst, Some(ValType::HeapPtr));
                    }
                    SsaInst::Copy { dst, src } => {
                        let incoming = types.get(*src).copied().flatten();
                        changed |= update_vreg_type(&mut types, *dst, incoming);
                        if let Some(&s_t) = thunk_origins.get(*src)
                            && let Some(d_t) = thunk_origins.get_mut(*dst)
                        {
                            let next = ValOrigin::join(*d_t, s_t);
                            if next != *d_t {
                                *d_t = next;
                                changed = true;
                            }
                        }
                        if let Some(&s_c) = closure_origins.get(*src)
                            && let Some(d_c) = closure_origins.get_mut(*dst)
                        {
                            let next = ValOrigin::join(*d_c, s_c);
                            if next != *d_c {
                                *d_c = next;
                                changed = true;
                            }
                        }
                    }
                    SsaInst::Select {
                        dst,
                        then_val,
                        else_val,
                        ..
                    } => {
                        let t_ty = types.get(*then_val).copied().flatten();
                        let e_ty = types.get(*else_val).copied().flatten();
                        let joined = join_val_type(t_ty, e_ty);
                        changed |= update_vreg_type(&mut types, *dst, joined);
                        if let (Some(&ta), Some(&ea)) =
                            (thunk_origins.get(*then_val), thunk_origins.get(*else_val))
                            && let Some(slot) = thunk_origins.get_mut(*dst)
                        {
                            let next = ValOrigin::join(*slot, ValOrigin::join(ta, ea));
                            if next != *slot {
                                *slot = next;
                                changed = true;
                            }
                        }
                        if let (Some(&ta), Some(&ea)) = (
                            closure_origins.get(*then_val),
                            closure_origins.get(*else_val),
                        ) && let Some(slot) = closure_origins.get_mut(*dst)
                        {
                            let next = ValOrigin::join(*slot, ValOrigin::join(ta, ea));
                            if next != *slot {
                                *slot = next;
                                changed = true;
                            }
                        }
                    }
                    SsaInst::Dup { .. }
                    | SsaInst::Drop { .. }
                    | SsaInst::StoreField { .. }
                    | SsaInst::MakeImmortal { .. }
                    | SsaInst::ExcThrow { .. } => {}
                }
            }
            match &bb.term {
                SsaTerm::Br { target, args } => {
                    if let Some(target_bb) = func.blocks.get(*target) {
                        for (&p, &a) in target_bb.params.iter().zip(args.iter()) {
                            let incoming = types.get(a).copied().flatten();
                            changed |= update_vreg_type(&mut types, p, incoming);
                            if let Some(&st) = thunk_origins.get(a)
                                && let Some(dt) = thunk_origins.get_mut(p)
                            {
                                let next = ValOrigin::join(*dt, st);
                                if next != *dt {
                                    *dt = next;
                                    changed = true;
                                }
                            }
                            if let Some(&sc) = closure_origins.get(a)
                                && let Some(dc) = closure_origins.get_mut(p)
                            {
                                let next = ValOrigin::join(*dc, sc);
                                if next != *dc {
                                    *dc = next;
                                    changed = true;
                                }
                            }
                        }
                    }
                }
                SsaTerm::CondBr {
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                    ..
                } => {
                    if let Some(target_bb) = func.blocks.get(*then_target) {
                        for (&p, &a) in target_bb.params.iter().zip(then_args.iter()) {
                            let incoming = types.get(a).copied().flatten();
                            changed |= update_vreg_type(&mut types, p, incoming);
                            if let Some(&st) = thunk_origins.get(a)
                                && let Some(dt) = thunk_origins.get_mut(p)
                            {
                                let next = ValOrigin::join(*dt, st);
                                if next != *dt {
                                    *dt = next;
                                    changed = true;
                                }
                            }
                            if let Some(&sc) = closure_origins.get(a)
                                && let Some(dc) = closure_origins.get_mut(p)
                            {
                                let next = ValOrigin::join(*dc, sc);
                                if next != *dc {
                                    *dc = next;
                                    changed = true;
                                }
                            }
                        }
                    }
                    if let Some(target_bb) = func.blocks.get(*else_target) {
                        for (&p, &a) in target_bb.params.iter().zip(else_args.iter()) {
                            let incoming = types.get(a).copied().flatten();
                            changed |= update_vreg_type(&mut types, p, incoming);
                            if let Some(&st) = thunk_origins.get(a)
                                && let Some(dt) = thunk_origins.get_mut(p)
                            {
                                let next = ValOrigin::join(*dt, st);
                                if next != *dt {
                                    *dt = next;
                                    changed = true;
                                }
                            }
                            if let Some(&sc) = closure_origins.get(a)
                                && let Some(dc) = closure_origins.get_mut(p)
                            {
                                let next = ValOrigin::join(*dc, sc);
                                if next != *dc {
                                    *dc = next;
                                    changed = true;
                                }
                            }
                        }
                    }
                }
                SsaTerm::TailCall { .. }
                | SsaTerm::TailApplyClosure { .. }
                | SsaTerm::Return { .. }
                | SsaTerm::Trap => {}
            }
        }
        if !changed {
            break;
        }
    }

    func.vreg_types = types
        .into_iter()
        .map(|t| t.unwrap_or(ValType::Unknown))
        .collect();
}

fn find_host_effect<'a>(
    host_effects: &'a [CoreHostEffect],
    eff: Option<&str>,
    op: &str,
) -> Option<&'a CoreHostEffect> {
    if let Some(e) = eff
        && let Some(found) = host_effects
            .iter()
            .find(|h| h.eff.as_deref() == Some(e) && h.op == op)
    {
        return Some(found);
    }
    host_effects.iter().find(|h| h.op == op)
}

fn is_unoptimizable_tail_call(
    arg_count: usize,
    target: TargetTriple,
    tail_mode: TailCallMode,
) -> bool {
    match target {
        TargetTriple::Wasm32UnknownUnknown
        | TargetTriple::Wasm32Wasip1
        | TargetTriple::Wasm32Wasip2 => tail_mode == TailCallMode::PlainCall,
        TargetTriple::Aarch64AppleDarwin | TargetTriple::Aarch64UnknownLinuxGnu => arg_count > 8,
        TargetTriple::X86_64UnknownLinuxGnu | TargetTriple::X86_64UnknownLinuxMusl => arg_count > 6,
        TargetTriple::X86_64PcWindowsGnu | TargetTriple::X86_64PcWindowsMsvc => arg_count > 4,
    }
}

const fn is_raw_val_type(ty: ValType) -> bool {
    matches!(
        ty,
        ValType::Scalar | ValType::Float64 | ValType::Simd128 | ValType::Simd256
    )
}

const fn is_int_cmp_prim(op: PrimOp) -> bool {
    matches!(
        op,
        PrimOp::Eq
            | PrimOp::Ne
            | PrimOp::Lt
            | PrimOp::Le
            | PrimOp::Gt
            | PrimOp::Ge
            | PrimOp::ULt
            | PrimOp::ULe
            | PrimOp::UGt
            | PrimOp::UGe
    )
}

const fn is_smallint_binop_types(
    op: PrimOp,
    lhs_ty: ValType,
    rhs_ty: ValType,
    dst_ty: ValType,
) -> bool {
    matches!(
        op,
        PrimOp::Add
            | PrimOp::Sub
            | PrimOp::Mul
            | PrimOp::Eq
            | PrimOp::Ne
            | PrimOp::Lt
            | PrimOp::Le
            | PrimOp::Gt
            | PrimOp::Ge
    ) && (matches!(lhs_ty, ValType::SmallInt)
        || matches!(rhs_ty, ValType::SmallInt)
        || matches!(dst_ty, ValType::SmallInt))
}

fn ensure_uniform_vreg(
    v: VReg,
    vreg_types: &mut Vec<ValType>,
    num_vregs: &mut usize,
    out_insts: &mut Vec<SsaInst>,
) -> VReg {
    let ty = vreg_types.get(v).copied().unwrap_or(ValType::Unknown);
    match ty {
        ValType::Scalar => {
            let dst = *num_vregs;
            *num_vregs += 1;
            vreg_types.push(ValType::Unknown);
            out_insts.push(SsaInst::BoxInt { dst, src: v });
            dst
        }
        ValType::Float64 => {
            let dst = *num_vregs;
            *num_vregs += 1;
            vreg_types.push(ValType::Unknown);
            out_insts.push(SsaInst::BoxF64 { dst, src: v });
            dst
        }
        _ => v,
    }
}

fn ensure_raw_vreg(
    v: VReg,
    expected: ValType,
    vreg_types: &mut Vec<ValType>,
    num_vregs: &mut usize,
    out_insts: &mut Vec<SsaInst>,
) -> VReg {
    let ty = vreg_types.get(v).copied().unwrap_or(ValType::Unknown);
    if ty == expected {
        return v;
    }
    match expected {
        ValType::Scalar => {
            if ty == ValType::Float64 {
                return v;
            }
            let dst = *num_vregs;
            *num_vregs += 1;
            vreg_types.push(ValType::Scalar);
            if ty == ValType::TaggedImm63 {
                out_insts.push(SsaInst::UntagImm63 { dst, src: v });
            } else {
                out_insts.push(SsaInst::UnboxInt { dst, src: v });
            }
            dst
        }
        ValType::Float64 => {
            if ty == ValType::Scalar {
                return v;
            }
            let dst = *num_vregs;
            *num_vregs += 1;
            vreg_types.push(ValType::Float64);
            out_insts.push(SsaInst::UnboxF64 { dst, src: v });
            dst
        }
        _ => v,
    }
}

fn ensure_decode_bits_vreg(
    v: VReg,
    vreg_types: &mut Vec<ValType>,
    num_vregs: &mut usize,
    out_insts: &mut Vec<SsaInst>,
) -> VReg {
    let ty = vreg_types.get(v).copied().unwrap_or(ValType::Unknown);
    if is_raw_val_type(ty) {
        return v;
    }
    let dst = *num_vregs;
    *num_vregs += 1;
    vreg_types.push(ValType::Scalar);
    if ty == ValType::TaggedImm63 {
        out_insts.push(SsaInst::UntagImm63 { dst, src: v });
    } else {
        out_insts.push(SsaInst::DecodeBits { dst, src: v });
    }
    dst
}

#[inline]
const fn fits_signed_i63(val: i64) -> bool {
    ((val << 1) >> 1) == val
}

/// Promotes `BoxInt` of 63-bit constants and statically bounded signed 63-bit integers
/// to branchless `ConstTaggedInt` / `TagImm63` with `ValType::TaggedImm63` (root ADR 0149 I4).
fn promote_i63_box_ints(func: &mut SsaFunc) {
    let n = func.num_vregs;
    let mut const_i64: Vec<Option<i64>> = vec![None; n];
    let mut proven_i63: Vec<bool> = vec![false; n];

    // Forward fixed-point over blocks.
    let mut changed = true;
    while changed {
        changed = false;
        for bb in &func.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::ConstInt { dst, val } => {
                        if *dst < n && const_i64[*dst] != Some(*val) {
                            const_i64[*dst] = Some(*val);
                            changed = true;
                        }
                        if *dst < n && fits_signed_i63(*val) && !proven_i63[*dst] {
                            proven_i63[*dst] = true;
                            changed = true;
                        }
                    }
                    SsaInst::ConstBool { dst, .. }
                    | SsaInst::LoadTag { dst, .. }
                    | SsaInst::ClosureFlags { dst, .. }
                    | SsaInst::ExcCheck { dst } => {
                        if *dst < n && !proven_i63[*dst] {
                            proven_i63[*dst] = true;
                            changed = true;
                        }
                    }
                    SsaInst::UnOp {
                        dst,
                        op:
                            PrimOp::StrLen | PrimOp::ArrayLen | PrimOp::BytesLen | PrimOp::ExactIsSmall,
                        ..
                    } => {
                        if *dst < n && !proven_i63[*dst] {
                            proven_i63[*dst] = true;
                            changed = true;
                        }
                    }
                    SsaInst::BinOp { dst, op, .. }
                        if is_int_cmp_prim(*op)
                            || matches!(
                                op,
                                PrimOp::FEq
                                    | PrimOp::FNe
                                    | PrimOp::FLt
                                    | PrimOp::FLe
                                    | PrimOp::FGt
                                    | PrimOp::FGe
                                    | PrimOp::StrEq
                                    | PrimOp::StrByteAt
                                    | PrimOp::BytesGet
                                    | PrimOp::BytesGetU32
                            ) =>
                    {
                        if *dst < n && !proven_i63[*dst] {
                            proven_i63[*dst] = true;
                            changed = true;
                        }
                    }
                    SsaInst::Copy { dst, src } => {
                        if *dst < n && *src < n {
                            if const_i64[*src].is_some() && const_i64[*dst].is_none() {
                                const_i64[*dst] = const_i64[*src];
                                changed = true;
                            }
                            if proven_i63[*src] && !proven_i63[*dst] {
                                proven_i63[*dst] = true;
                                changed = true;
                            }
                        }
                    }
                    SsaInst::Select {
                        dst,
                        then_val,
                        else_val,
                        ..
                    } if *dst < n
                        && *then_val < n
                        && *else_val < n
                        && proven_i63[*then_val]
                        && proven_i63[*else_val]
                        && !proven_i63[*dst] =>
                    {
                        proven_i63[*dst] = true;
                        changed = true;
                    }
                    _ => {}
                }
            }
        }
    }

    for bb in &mut func.blocks {
        for inst in &mut bb.insts {
            match inst {
                SsaInst::BoxInt { dst, src } => {
                    let d = *dst;
                    let s = *src;
                    if let Some(c) = const_i64.get(s).copied().flatten()
                        && fits_signed_i63(c)
                    {
                        *inst = SsaInst::ConstTaggedInt {
                            dst: d,
                            raw_bits: (c << 1) | 1,
                        };
                        if let Some(slot) = func.vreg_types.get_mut(d) {
                            *slot = ValType::TaggedImm63;
                        }
                    } else if proven_i63.get(s).copied().unwrap_or(false) {
                        *inst = SsaInst::TagImm63 { dst: d, src: s };
                        if let Some(slot) = func.vreg_types.get_mut(d) {
                            *slot = ValType::TaggedImm63;
                        }
                    }
                }
                SsaInst::DecodeBits { dst, src } | SsaInst::UnboxInt { dst, src }
                    if func.vreg_types.get(*src).copied() == Some(ValType::TaggedImm63) =>
                {
                    *inst = SsaInst::UntagImm63 {
                        dst: *dst,
                        src: *src,
                    };
                }
                _ => {}
            }
        }
    }
}

fn build_closure_wrapper(
    wrap_name: String,
    target_name: &str,
    param_types: &[ValType],
    ret_type: ValType,
    purity: Purity,
) -> SsaFunc {
    let arity = param_types.len();
    let mut params = Vec::with_capacity(arity);
    let mut vreg_types = Vec::with_capacity(arity * 2 + 2);
    for i in 0..arity {
        params.push(i);
        vreg_types.push(ValType::Unknown);
    }
    let mut next_vreg = arity;
    let mut insts = Vec::new();
    let mut call_args = Vec::with_capacity(arity);
    for (i, &pty) in param_types.iter().enumerate() {
        let arg = match pty {
            ValType::Scalar => {
                let u = next_vreg;
                next_vreg += 1;
                vreg_types.push(ValType::Scalar);
                insts.push(SsaInst::UnboxInt { dst: u, src: i });
                u
            }
            ValType::Float64 => {
                let u = next_vreg;
                next_vreg += 1;
                vreg_types.push(ValType::Float64);
                insts.push(SsaInst::UnboxF64 { dst: u, src: i });
                u
            }
            _ => i,
        };
        call_args.push(arg);
    }
    let term = if matches!(ret_type, ValType::Scalar | ValType::Float64) {
        let call_dst = next_vreg;
        next_vreg += 1;
        vreg_types.push(ret_type);
        insts.push(SsaInst::Call {
            dst: call_dst,
            func: target_name.to_owned(),
            args: call_args,
        });
        let b = next_vreg;
        next_vreg += 1;
        vreg_types.push(ValType::Unknown);
        if ret_type == ValType::Scalar {
            insts.push(SsaInst::BoxInt {
                dst: b,
                src: call_dst,
            });
        } else {
            insts.push(SsaInst::BoxF64 {
                dst: b,
                src: call_dst,
            });
        }
        SsaTerm::Return { val: b }
    } else {
        SsaTerm::TailCall {
            func: target_name.to_owned(),
            args: call_args,
        }
    };
    SsaFunc {
        name: wrap_name,
        is_pub: false,
        params,
        borrowed_params: (0..arity).collect(),
        unique_params: BTreeSet::new(),
        returns_bounce: false,
        step_func: None,
        blocks: vec![SsaBlock {
            id: 0,
            params: Vec::new(),
            insts,
            term,
        }],
        num_vregs: next_vreg,
        vreg_types,
        ret_type: ValType::Unknown,
        purity,
    }
}

/// Inserts `BoxInt`, `BoxF64`, `UnboxInt`, `UnboxF64`, `DecodeBits`, `ConstTaggedInt`,
/// `TagImm63`, and `UntagImm63` per ADR 0053, ADR 0067, and root ADR 0149.
pub fn insert_uniform_boxing(
    program: &mut SsaProgram,
    alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
    stats: &mut OptimizationStats,
) {
    let ctor_layouts = analyze_closed_ctor_fields_per_fn_with_seeds(program, alloc_ctor_fields);
    insert_uniform_boxing_with_layouts(program, alloc_ctor_fields, &ctor_layouts, stats);
}

/// Inserts uniform boxing and tagged-immediate ops reusing precomputed `ctor_layouts` (root ADR 0149 I2).
pub fn insert_uniform_boxing_with_layouts(
    program: &mut SsaProgram,
    _alloc_ctor_fields: &BTreeMap<(String, VReg), Vec<ValType>>,
    ctor_layouts: &[CtorFieldLayoutMap],
    stats: &mut OptimizationStats,
) {
    let mut fn_sigs: BTreeMap<String, (Vec<ValType>, ValType, Purity)> = BTreeMap::new();
    for f in &program.funcs {
        let ptypes: Vec<ValType> = f
            .params
            .iter()
            .map(|&p| f.vreg_types.get(p).copied().unwrap_or(ValType::Unknown))
            .collect();
        fn_sigs.insert(f.name.clone(), (ptypes, f.ret_type, f.purity));
    }

    let mut existing_names: BTreeSet<String> =
        program.funcs.iter().map(|f| f.name.clone()).collect();
    let mut wrapper_names: BTreeMap<String, String> = BTreeMap::new();
    let mut new_wrappers: Vec<SsaFunc> = Vec::new();

    for (fi, f) in program.funcs.iter_mut().enumerate() {
        let ctor_layout = &ctor_layouts[fi];
        let fn_ret_type = f.ret_type;
        let mut vreg_types = f.vreg_types.clone();
        if vreg_types.len() < f.num_vregs {
            vreg_types.resize(f.num_vregs, ValType::Unknown);
        }
        let mut num_vregs = f.num_vregs;

        let bb_param_types: Vec<Vec<ValType>> = f
            .blocks
            .iter()
            .map(|bb| {
                bb.params
                    .iter()
                    .map(|&p| vreg_types.get(p).copied().unwrap_or(ValType::Unknown))
                    .collect()
            })
            .collect();

        for bb in &mut f.blocks {
            let old_insts = std::mem::take(&mut bb.insts);
            let mut new_insts = Vec::with_capacity(old_insts.len());

            for mut inst in old_insts {
                match &mut inst {
                    SsaInst::Dup { src } | SsaInst::Drop { src } => {
                        let ty = vreg_types.get(*src).copied().unwrap_or(ValType::Unknown);
                        if is_raw_val_type(ty) {
                            continue;
                        }
                    }
                    SsaInst::Force { dst, src } => {
                        let ty = vreg_types.get(*src).copied().unwrap_or(ValType::Unknown);
                        if is_raw_val_type(ty) {
                            let d = *dst;
                            let s = *src;
                            new_insts.push(SsaInst::Copy { dst: d, src: s });
                            continue;
                        }
                    }
                    SsaInst::AllocCon { tag, fields, .. }
                    | SsaInst::AllocReuse { tag, fields, .. } => {
                        let field_kinds = ctor_layout.get(tag);
                        for (idx, field) in fields.iter_mut().enumerate() {
                            match field_kinds.and_then(|k| k.get(idx)) {
                                Some(ClosedCtorFieldKind::RawScalar) => {
                                    *field = ensure_raw_vreg(
                                        *field,
                                        ValType::Scalar,
                                        &mut vreg_types,
                                        &mut num_vregs,
                                        &mut new_insts,
                                    );
                                }
                                Some(ClosedCtorFieldKind::Exact(ValType::Float64)) => {
                                    *field = ensure_raw_vreg(
                                        *field,
                                        ValType::Float64,
                                        &mut vreg_types,
                                        &mut num_vregs,
                                        &mut new_insts,
                                    );
                                }
                                _ => {
                                    *field = ensure_uniform_vreg(
                                        *field,
                                        &mut vreg_types,
                                        &mut num_vregs,
                                        &mut new_insts,
                                    );
                                }
                            }
                        }
                    }
                    SsaInst::StoreField { val, .. } => {
                        *val = ensure_uniform_vreg(
                            *val,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                    }
                    SsaInst::UnOp { dst, op, arg } => {
                        let dst_ty = vreg_types.get(*dst).copied().unwrap_or(ValType::Unknown);
                        let arg_ty = vreg_types.get(*arg).copied().unwrap_or(ValType::Unknown);
                        match op {
                            PrimOp::ExactIsSmall | PrimOp::ExactSmallVal => {}
                            PrimOp::ExactFromSmall => {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    ValType::Scalar,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                            PrimOp::Neg => {
                                if arg_ty != ValType::SmallInt && dst_ty != ValType::SmallInt {
                                    *arg = ensure_raw_vreg(
                                        *arg,
                                        ValType::Scalar,
                                        &mut vreg_types,
                                        &mut num_vregs,
                                        &mut new_insts,
                                    );
                                }
                            }
                            PrimOp::FNeg
                            | PrimOp::FSqrt
                            | PrimOp::FAbs
                            | PrimOp::FloatToInt
                            | PrimOp::FRound32 => {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    ValType::Float64,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                            PrimOp::BitNot
                            | PrimOp::IntToFloat
                            | PrimOp::CharToStr
                            | PrimOp::IntToStr
                            | PrimOp::BytesNew => {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    ValType::Scalar,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                            PrimOp::RefNew => {
                                *arg = ensure_uniform_vreg(
                                    *arg,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                            PrimOp::StrLen
                            | PrimOp::ArrayLen
                            | PrimOp::BytesLen
                            | PrimOp::RefGet => {}
                            _ => {}
                        }
                    }
                    SsaInst::BinOp { dst, op, lhs, rhs } => {
                        let dst_ty = vreg_types.get(*dst).copied().unwrap_or(ValType::Unknown);
                        let lhs_ty = vreg_types.get(*lhs).copied().unwrap_or(ValType::Unknown);
                        let rhs_ty = vreg_types.get(*rhs).copied().unwrap_or(ValType::Unknown);
                        if is_smallint_binop_types(*op, lhs_ty, rhs_ty, dst_ty) {
                            // SmallInt ops take uniform (SmallInt / Unknown) operands directly.
                        } else if is_int_cmp_prim(*op) {
                            *lhs = ensure_decode_bits_vreg(
                                *lhs,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                            *rhs = ensure_decode_bits_vreg(
                                *rhs,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        } else if matches!(
                            op,
                            PrimOp::FAdd
                                | PrimOp::FSub
                                | PrimOp::FMul
                                | PrimOp::FDiv
                                | PrimOp::FEq
                                | PrimOp::FNe
                                | PrimOp::FLt
                                | PrimOp::FLe
                                | PrimOp::FGt
                                | PrimOp::FGe
                        ) {
                            *lhs = ensure_raw_vreg(
                                *lhs,
                                ValType::Float64,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                            *rhs = ensure_raw_vreg(
                                *rhs,
                                ValType::Float64,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        } else if matches!(op, PrimOp::Append | PrimOp::StrEq) {
                            // Pointer operands.
                        } else if matches!(
                            op,
                            PrimOp::StrByteAt
                                | PrimOp::ArrayGet
                                | PrimOp::BytesGet
                                | PrimOp::BytesGetU32
                        ) {
                            *rhs = ensure_raw_vreg(
                                *rhs,
                                ValType::Scalar,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        } else if *op == PrimOp::RefSet {
                            *rhs = ensure_uniform_vreg(
                                *rhs,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        } else if *op == PrimOp::ArrayNew {
                            *lhs = ensure_raw_vreg(
                                *lhs,
                                ValType::Scalar,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                            *rhs = ensure_uniform_vreg(
                                *rhs,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        } else {
                            *lhs = ensure_raw_vreg(
                                *lhs,
                                ValType::Scalar,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                            *rhs = ensure_raw_vreg(
                                *rhs,
                                ValType::Scalar,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        }
                    }
                    SsaInst::BytesCopy {
                        dst_off,
                        src_off,
                        len,
                        ..
                    } => {
                        *dst_off = ensure_raw_vreg(
                            *dst_off,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                        *src_off = ensure_raw_vreg(
                            *src_off,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                        *len = ensure_raw_vreg(
                            *len,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                    }
                    SsaInst::BytesFill {
                        off, len, byte_val, ..
                    } => {
                        *off = ensure_raw_vreg(
                            *off,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                        *len = ensure_raw_vreg(
                            *len,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                        *byte_val = ensure_raw_vreg(
                            *byte_val,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                    }
                    SsaInst::TriOp { op, arg1, arg2, .. } => {
                        *arg1 = ensure_raw_vreg(
                            *arg1,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                        match op {
                            PrimOp::ArraySet => {
                                *arg2 = ensure_uniform_vreg(
                                    *arg2,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                            PrimOp::StrSlice | PrimOp::BytesSet | PrimOp::BytesSetU32 => {
                                *arg2 = ensure_raw_vreg(
                                    *arg2,
                                    ValType::Scalar,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                            _ => {}
                        }
                    }
                    SsaInst::Select {
                        dst,
                        cond,
                        then_val,
                        else_val,
                    } => {
                        *cond = ensure_raw_vreg(
                            *cond,
                            ValType::Scalar,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                        let dst_ty = vreg_types.get(*dst).copied().unwrap_or(ValType::Unknown);
                        if is_raw_val_type(dst_ty) {
                            *then_val = ensure_raw_vreg(
                                *then_val,
                                dst_ty,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                            *else_val = ensure_raw_vreg(
                                *else_val,
                                dst_ty,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        } else {
                            *then_val = ensure_uniform_vreg(
                                *then_val,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                            *else_val = ensure_uniform_vreg(
                                *else_val,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        }
                    }
                    SsaInst::ExcThrow { val } => {
                        *val = ensure_uniform_vreg(
                            *val,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                    }
                    SsaInst::Call { func, args, .. } => {
                        if let Some((ptypes, _, _)) = fn_sigs.get(func) {
                            for (i, arg) in args.iter_mut().enumerate() {
                                let pty = ptypes.get(i).copied().unwrap_or(ValType::Unknown);
                                if is_raw_val_type(pty) {
                                    *arg = ensure_raw_vreg(
                                        *arg,
                                        pty,
                                        &mut vreg_types,
                                        &mut num_vregs,
                                        &mut new_insts,
                                    );
                                } else {
                                    *arg = ensure_uniform_vreg(
                                        *arg,
                                        &mut vreg_types,
                                        &mut num_vregs,
                                        &mut new_insts,
                                    );
                                }
                            }
                        } else {
                            for arg in args.iter_mut() {
                                *arg = ensure_uniform_vreg(
                                    *arg,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                        }
                    }
                    SsaInst::MakeClosure { func, captures, .. }
                    | SsaInst::AllocThunk { func, captures, .. } => {
                        for cap in captures.iter_mut() {
                            *cap = ensure_uniform_vreg(
                                *cap,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        }
                        if let Some((ptypes, rtype, purity)) = fn_sigs.get(func).cloned()
                            && (ptypes.iter().any(|t| is_raw_val_type(*t))
                                || is_raw_val_type(rtype))
                        {
                            let wrap_name = wrapper_names
                                .entry(func.clone())
                                .or_insert_with(|| {
                                    let base = if func.starts_with("__mimoid_thunk_") {
                                        format!("__mimoid_thunk_wrap_{func}")
                                    } else {
                                        format!("__wrap_{func}")
                                    };
                                    let mut cand = base.clone();
                                    let mut idx = 0usize;
                                    while existing_names.contains(&cand) {
                                        idx += 1;
                                        cand = format!("{base}_{idx}");
                                    }
                                    existing_names.insert(cand.clone());
                                    new_wrappers.push(build_closure_wrapper(
                                        cand.clone(),
                                        func,
                                        &ptypes,
                                        rtype,
                                        purity,
                                    ));
                                    cand
                                })
                                .clone();
                            *func = wrap_name;
                        }
                    }
                    SsaInst::ApplyClosure { args, .. } => {
                        for arg in args.iter_mut() {
                            *arg = ensure_uniform_vreg(
                                *arg,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        }
                    }
                    SsaInst::Builtin { name, args, .. } => {
                        if name == "List.range" {
                            for arg in args.iter_mut() {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    ValType::Scalar,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                        }
                    }
                    SsaInst::HostCall {
                        args, arg_types, ..
                    } => {
                        for (i, arg) in args.iter_mut().enumerate() {
                            let ty = arg_types.get(i).copied().unwrap_or(ValType::Unknown);
                            if is_raw_val_type(ty) {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    ty,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            } else {
                                *arg = ensure_uniform_vreg(
                                    *arg,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                        }
                    }
                    SsaInst::Copy { dst, src } => {
                        let dst_ty = vreg_types.get(*dst).copied().unwrap_or(ValType::Unknown);
                        if is_raw_val_type(dst_ty) {
                            *src = ensure_raw_vreg(
                                *src,
                                dst_ty,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        } else {
                            *src = ensure_uniform_vreg(
                                *src,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        }
                    }
                    _ => {}
                }
                new_insts.push(inst);
            }

            match &mut bb.term {
                SsaTerm::Br { target, args } => {
                    if let Some(ptypes) = bb_param_types.get(*target) {
                        for (i, arg) in args.iter_mut().enumerate() {
                            let pty = ptypes.get(i).copied().unwrap_or(ValType::Unknown);
                            if is_raw_val_type(pty) {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    pty,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            } else {
                                *arg = ensure_uniform_vreg(
                                    *arg,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                        }
                    }
                }
                SsaTerm::CondBr {
                    cond,
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                } => {
                    *cond = ensure_raw_vreg(
                        *cond,
                        ValType::Scalar,
                        &mut vreg_types,
                        &mut num_vregs,
                        &mut new_insts,
                    );
                    if let Some(ptypes) = bb_param_types.get(*then_target) {
                        for (i, arg) in then_args.iter_mut().enumerate() {
                            let pty = ptypes.get(i).copied().unwrap_or(ValType::Unknown);
                            if is_raw_val_type(pty) {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    pty,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            } else {
                                *arg = ensure_uniform_vreg(
                                    *arg,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                        }
                    }
                    if let Some(ptypes) = bb_param_types.get(*else_target) {
                        for (i, arg) in else_args.iter_mut().enumerate() {
                            let pty = ptypes.get(i).copied().unwrap_or(ValType::Unknown);
                            if is_raw_val_type(pty) {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    pty,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            } else {
                                *arg = ensure_uniform_vreg(
                                    *arg,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                        }
                    }
                }
                SsaTerm::TailCall { func, args } => {
                    let callee_ret = if let Some((ptypes, rtype, _)) = fn_sigs.get(func) {
                        for (i, arg) in args.iter_mut().enumerate() {
                            let pty = ptypes.get(i).copied().unwrap_or(ValType::Unknown);
                            if is_raw_val_type(pty) {
                                *arg = ensure_raw_vreg(
                                    *arg,
                                    pty,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            } else {
                                *arg = ensure_uniform_vreg(
                                    *arg,
                                    &mut vreg_types,
                                    &mut num_vregs,
                                    &mut new_insts,
                                );
                            }
                        }
                        *rtype
                    } else {
                        for arg in args.iter_mut() {
                            *arg = ensure_uniform_vreg(
                                *arg,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            );
                        }
                        ValType::Unknown
                    };
                    if is_raw_val_type(fn_ret_type) != is_raw_val_type(callee_ret) {
                        let call_dst = num_vregs;
                        num_vregs += 1;
                        vreg_types.push(callee_ret);
                        let call_func = std::mem::take(func);
                        let call_args = std::mem::take(args);
                        new_insts.push(SsaInst::Call {
                            dst: call_dst,
                            func: call_func,
                            args: call_args,
                        });
                        let ret_val = if is_raw_val_type(fn_ret_type) {
                            ensure_raw_vreg(
                                call_dst,
                                fn_ret_type,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            )
                        } else {
                            ensure_uniform_vreg(
                                call_dst,
                                &mut vreg_types,
                                &mut num_vregs,
                                &mut new_insts,
                            )
                        };
                        bb.term = SsaTerm::Return { val: ret_val };
                    }
                }
                SsaTerm::TailApplyClosure { closure: _, args } => {
                    for arg in args.iter_mut() {
                        *arg = ensure_uniform_vreg(
                            *arg,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                    }
                }
                SsaTerm::Return { val } => {
                    if is_raw_val_type(fn_ret_type) {
                        *val = ensure_raw_vreg(
                            *val,
                            fn_ret_type,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                    } else {
                        *val = ensure_uniform_vreg(
                            *val,
                            &mut vreg_types,
                            &mut num_vregs,
                            &mut new_insts,
                        );
                    }
                }
                SsaTerm::Trap => {}
            }

            bb.insts = new_insts;
        }

        f.num_vregs = num_vregs;
        f.vreg_types = vreg_types;
        promote_i63_box_ints(f);
    }

    program.funcs.extend(new_wrappers);

    stats.scalar_vregs = 0;
    stats.heap_ptr_vregs = 0;
    stats.small_int_vregs = 0;
    stats.unknown_vregs = 0;
    for func in &program.funcs {
        let live_vregs = collect_live_vregs(func);
        for (v, ty) in func.vreg_types.iter().enumerate() {
            if !live_vregs.get(v).copied().unwrap_or(false) {
                continue;
            }
            match ty {
                ValType::Scalar
                | ValType::Float64
                | ValType::TaggedImm63
                | ValType::Simd128
                | ValType::Simd256 => stats.scalar_vregs += 1,
                ValType::HeapPtr | ValType::HostOpaque | ValType::Bytes => {
                    stats.heap_ptr_vregs += 1
                }
                ValType::SmallInt => stats.small_int_vregs += 1,
                ValType::Unknown => stats.unknown_vregs += 1,
            }
        }
    }
}

/// Verifies ADR 0053 I3 and ADR 0067 I3/I4: raw/uniform representation discipline on mSSA.
pub fn verify_uniform_representation(program: &SsaProgram) -> Result<(), String> {
    let mut fn_sigs: BTreeMap<&str, (Vec<ValType>, ValType)> = BTreeMap::new();
    for f in &program.funcs {
        let ptypes: Vec<ValType> = f
            .params
            .iter()
            .map(|&p| f.vreg_types.get(p).copied().unwrap_or(ValType::Unknown))
            .collect();
        fn_sigs.insert(f.name.as_str(), (ptypes, f.ret_type));
    }

    for f in &program.funcs {
        let ty_of =
            |v: VReg| -> ValType { f.vreg_types.get(v).copied().unwrap_or(ValType::Unknown) };
        let is_tramp_helper = f.name.starts_with("__tramp_");
        let reachable = compute_reachable_blocks(&f.blocks);
        for (bi, bb) in f.blocks.iter().enumerate() {
            if !reachable[bi] {
                continue;
            }
            for inst in &bb.insts {
                match inst {
                    SsaInst::BoxInt { dst, src } => {
                        if ty_of(*src) != ValType::Scalar || is_raw_val_type(ty_of(*dst)) {
                            return Err(format!("{}: invalid BoxInt types", f.name));
                        }
                    }
                    SsaInst::BoxF64 { dst, src } => {
                        if ty_of(*src) != ValType::Float64 || is_raw_val_type(ty_of(*dst)) {
                            return Err(format!("{}: invalid BoxF64 types", f.name));
                        }
                    }
                    SsaInst::UnboxInt { dst, src } | SsaInst::DecodeBits { dst, src } => {
                        if is_raw_val_type(ty_of(*src)) || ty_of(*dst) != ValType::Scalar {
                            return Err(format!("{}: invalid UnboxInt/DecodeBits types", f.name));
                        }
                    }
                    SsaInst::UnboxF64 { dst, src } => {
                        if is_raw_val_type(ty_of(*src)) || ty_of(*dst) != ValType::Float64 {
                            return Err(format!("{}: invalid UnboxF64 types", f.name));
                        }
                    }
                    SsaInst::ConstTaggedInt { dst, raw_bits } => {
                        if ty_of(*dst) != ValType::TaggedImm63 || (*raw_bits & 1) != 1 {
                            return Err(format!("{}: invalid ConstTaggedInt", f.name));
                        }
                    }
                    SsaInst::TagImm63 { dst, src } => {
                        if ty_of(*src) != ValType::Scalar || ty_of(*dst) != ValType::TaggedImm63 {
                            return Err(format!("{}: invalid TagImm63 types", f.name));
                        }
                    }
                    SsaInst::UntagImm63 { dst, src } => {
                        if ty_of(*src) != ValType::TaggedImm63 || ty_of(*dst) != ValType::Scalar {
                            return Err(format!("{}: invalid UntagImm63 types", f.name));
                        }
                    }
                    SsaInst::SimdSplat { dst, width, .. }
                    | SsaInst::SimdIota { dst, width, .. }
                    | SsaInst::SimdLoad { dst, width, .. }
                    | SsaInst::SimdBinOp { dst, width, .. } => {
                        let expected = match width {
                            SimdWidth::W128 => ValType::Simd128,
                            SimdWidth::W256 => ValType::Simd256,
                        };
                        if ty_of(*dst) != expected {
                            return Err(format!("{}: invalid Simd dst type", f.name));
                        }
                    }
                    SsaInst::SimdReduce { dst, elem, vec, .. }
                    | SsaInst::SimdExtractLane { dst, elem, vec, .. } => {
                        if !matches!(ty_of(*vec), ValType::Simd128 | ValType::Simd256) {
                            return Err(format!(
                                "{}: SimdReduce/ExtractLane requires Simd vec",
                                f.name
                            ));
                        }
                        let expected_dst = match elem {
                            SimdElem::F64 => ValType::Float64,
                            _ => ValType::Scalar,
                        };
                        if ty_of(*dst) != expected_dst {
                            return Err(format!(
                                "{}: invalid SimdReduce/ExtractLane dst type",
                                f.name
                            ));
                        }
                    }
                    SsaInst::UnOp { dst, op, arg } => {
                        let aty = ty_of(*arg);
                        let dty = ty_of(*dst);
                        match op {
                            PrimOp::ExactIsSmall | PrimOp::ExactSmallVal => {
                                if is_raw_val_type(aty) || dty != ValType::Scalar {
                                    return Err(format!(
                                        "{}: ExactIsSmall/ExactSmallVal requires uniform arg and Scalar dst",
                                        f.name
                                    ));
                                }
                            }
                            PrimOp::ExactFromSmall => {
                                if aty != ValType::Scalar || dty != ValType::SmallInt {
                                    return Err(format!(
                                        "{}: ExactFromSmall requires Scalar arg and SmallInt dst",
                                        f.name
                                    ));
                                }
                            }
                            PrimOp::Neg => {
                                if dty == ValType::SmallInt {
                                    if is_raw_val_type(aty) {
                                        return Err(format!(
                                            "{}: SmallInt Neg received raw arg",
                                            f.name
                                        ));
                                    }
                                } else if !is_raw_val_type(aty) {
                                    return Err(format!(
                                        "{}: Scalar Neg received uniform arg",
                                        f.name
                                    ));
                                }
                            }
                            PrimOp::RefNew if is_raw_val_type(aty) => {
                                return Err(format!("{}: RefNew received raw arg", f.name));
                            }
                            _ => {}
                        }
                    }
                    SsaInst::BinOp { dst, op, lhs, rhs } => {
                        let lty = ty_of(*lhs);
                        let rty = ty_of(*rhs);
                        let dty = ty_of(*dst);
                        if is_smallint_binop_types(*op, lty, rty, dty) {
                            if is_raw_val_type(lty) || is_raw_val_type(rty) {
                                return Err(format!(
                                    "{}: SmallInt BinOp {op:?} received raw arg",
                                    f.name
                                ));
                            }
                        } else if is_int_cmp_prim(*op) {
                            if !is_raw_val_type(lty) || !is_raw_val_type(rty) {
                                return Err(format!(
                                    "{}: int comparison {op:?} received uniform arg",
                                    f.name
                                ));
                            }
                        } else if *op == PrimOp::RefSet {
                            if is_raw_val_type(rty) {
                                return Err(format!("{}: RefSet received raw val", f.name));
                            }
                        } else if *op == PrimOp::ArrayNew
                            && (lty != ValType::Scalar || is_raw_val_type(rty))
                        {
                            return Err(format!("{}: ArrayNew type mismatch", f.name));
                        }
                    }
                    SsaInst::TriOp {
                        op: PrimOp::ArraySet,
                        arg1,
                        arg2,
                        ..
                    } => {
                        if ty_of(*arg1) != ValType::Scalar || is_raw_val_type(ty_of(*arg2)) {
                            return Err(format!("{}: ArraySet type mismatch", f.name));
                        }
                    }
                    SsaInst::ExcThrow { val } => {
                        if is_raw_val_type(ty_of(*val)) {
                            return Err(format!("{}: ExcThrow received raw val", f.name));
                        }
                    }
                    SsaInst::MakeClosure { captures, .. }
                    | SsaInst::AllocThunk { captures, .. } => {
                        if captures.iter().any(|c| is_raw_val_type(ty_of(*c))) {
                            return Err(format!("{}: closure/thunk received raw capture", f.name));
                        }
                    }
                    SsaInst::ApplyClosure { args, .. } => {
                        if args.iter().any(|a| is_raw_val_type(ty_of(*a))) {
                            return Err(format!("{}: ApplyClosure received raw arg", f.name));
                        }
                    }
                    SsaInst::Dup { src } | SsaInst::Drop { src } => {
                        if is_raw_val_type(ty_of(*src)) {
                            return Err(format!("{}: Dup/Drop on raw vreg", f.name));
                        }
                    }
                    SsaInst::Call {
                        func: callee, args, ..
                    } if !is_tramp_helper => {
                        if let Some((ptypes, _)) = fn_sigs.get(callee.as_str()) {
                            for (i, a) in args.iter().enumerate() {
                                let pty = ptypes.get(i).copied().unwrap_or(ValType::Unknown);
                                if is_raw_val_type(pty) != is_raw_val_type(ty_of(*a)) {
                                    return Err(format!(
                                        "{}: Call to {callee} arg {i} mismatch",
                                        f.name
                                    ));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            if !is_tramp_helper {
                match &bb.term {
                    SsaTerm::CondBr { cond, .. } => {
                        if ty_of(*cond) != ValType::Scalar {
                            return Err(format!("{}: CondBr cond is not Scalar", f.name));
                        }
                    }
                    SsaTerm::TailApplyClosure { args, .. } => {
                        if args.iter().any(|a| is_raw_val_type(ty_of(*a))) {
                            return Err(format!("{}: TailApplyClosure received raw arg", f.name));
                        }
                    }
                    SsaTerm::Return { val }
                        if is_raw_val_type(f.ret_type) != is_raw_val_type(ty_of(*val)) =>
                    {
                        return Err(format!("{}: Return type mismatch", f.name));
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

fn is_rc_managed_type(ty: ValType) -> bool {
    matches!(
        ty,
        ValType::HeapPtr | ValType::Bytes | ValType::HostOpaque | ValType::Unknown
    )
}

fn collect_immortal_vregs(func: &SsaFunc) -> BTreeSet<VReg> {
    let mut immortal = BTreeSet::new();
    for bb in &func.blocks {
        for inst in &bb.insts {
            if let SsaInst::MakeImmortal { obj } = inst {
                immortal.insert(*obj);
            }
        }
    }
    if immortal.is_empty() {
        return immortal;
    }
    let mut changed = true;
    while changed {
        changed = false;
        for bb in &func.blocks {
            for inst in &bb.insts {
                if let SsaInst::Copy { dst, src } = inst
                    && immortal.contains(src)
                    && immortal.insert(*dst)
                {
                    changed = true;
                }
            }
        }
    }
    immortal
}

fn compute_reused_in_block(func: &SsaFunc) -> Vec<BTreeSet<VReg>> {
    func.blocks
        .iter()
        .map(|bb| {
            bb.insts
                .iter()
                .filter_map(|inst| match inst {
                    SsaInst::DropReuse { src, .. } => Some(*src),
                    _ => None,
                })
                .collect()
        })
        .collect()
}

/// Expands `TailCall` to a non-pub callee that borrows any RC-managed owned argument,
/// and `TailApplyClosure` with RC-managed inputs, into non-tail calls + `Return` so
/// the caller can drop the owned values after the call completes.
fn is_trampoline_candidate_func(func: &SsaFunc) -> bool {
    func.name.ends_with("__cps") || func.name.starts_with("__tramp_k_")
}

fn is_empty_capture_tail_closure_vreg(
    func: &SsaFunc,
    root: VReg,
    tail_apply_fns: &BTreeSet<String>,
) -> bool {
    let mut visited = BTreeSet::new();
    let mut stack = vec![root];
    let mut saw_make_closure = false;
    while let Some(v) = stack.pop() {
        if !visited.insert(v) {
            continue;
        }
        let mut found_def = false;
        for bb in &func.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::Copy { dst, src } if *dst == v => {
                        stack.push(*src);
                        found_def = true;
                    }
                    SsaInst::Select {
                        dst,
                        then_val,
                        else_val,
                        ..
                    } if *dst == v => {
                        stack.push(*then_val);
                        stack.push(*else_val);
                        found_def = true;
                    }
                    SsaInst::MakeClosure {
                        dst,
                        func: target,
                        captures,
                    } if *dst == v => {
                        let base_target = target.strip_prefix("__wrap_").unwrap_or(target.as_str());
                        if !captures.is_empty() || !tail_apply_fns.contains(base_target) {
                            return false;
                        }
                        saw_make_closure = true;
                        found_def = true;
                    }
                    _ => {}
                }
            }
            for (bi, succ_bb) in func.blocks.iter().enumerate() {
                if let Some(pos) = succ_bb.params.iter().position(|&p| p == v) {
                    found_def = true;
                    for pred_bb in &func.blocks {
                        match &pred_bb.term {
                            SsaTerm::Br { target, args } if *target == bi => {
                                if let Some(&a) = args.get(pos) {
                                    stack.push(a);
                                }
                            }
                            SsaTerm::CondBr {
                                then_target,
                                then_args,
                                else_target,
                                else_args,
                                ..
                            } => {
                                if *then_target == bi
                                    && let Some(&a) = then_args.get(pos)
                                {
                                    stack.push(a);
                                }
                                if *else_target == bi
                                    && let Some(&a) = else_args.get(pos)
                                {
                                    stack.push(a);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        if !found_def {
            return false;
        }
    }
    saw_make_closure
}

fn is_empty_capture_tail_closure_loop(
    func: &SsaFunc,
    closure: VReg,
    args: &[VReg],
    vreg_types: &[ValType],
    tail_apply_fns: &BTreeSet<String>,
) -> bool {
    let mut saw_loop_clo = is_empty_capture_tail_closure_vreg(func, closure, tail_apply_fns);
    if !saw_loop_clo && !func.params.contains(&closure) {
        return false;
    }
    for &a in args {
        if matches!(
            vreg_types.get(a).copied(),
            Some(ValType::HeapPtr | ValType::Bytes | ValType::HostOpaque)
        ) {
            if is_empty_capture_tail_closure_vreg(func, a, tail_apply_fns) {
                saw_loop_clo = true;
            } else {
                return false;
            }
        }
    }
    saw_loop_clo
}

fn expand_non_transferring_tail_calls(
    func: &mut SsaFunc,
    func_borrowed: &BTreeMap<String, BTreeSet<usize>>,
    pub_fns: &BTreeSet<String>,
    trampoline_candidates: &BTreeSet<String>,
    tail_call_graph: &BTreeMap<String, BTreeSet<String>>,
    tail_apply_fns: &BTreeSet<String>,
    immortal: &BTreeSet<VReg>,
) {
    if trampoline_candidates.contains(func.name.as_str()) {
        return;
    }
    let reaches_caller = |callee: &str| -> bool {
        let mut visited = BTreeSet::new();
        let mut stack = vec![callee.to_owned()];
        while let Some(cur) = stack.pop() {
            if cur == func.name {
                return true;
            }
            if visited.insert(cur.clone())
                && let Some(nexts) = tail_call_graph.get(&cur)
            {
                for n in nexts {
                    stack.push(n.clone());
                }
            }
        }
        false
    };
    let borrowed_params_vregs: BTreeSet<VReg> = func
        .borrowed_params
        .iter()
        .filter_map(|&pi| func.params.get(pi).copied())
        .collect();
    let tail_apply_loop_blocks: Vec<bool> = func
        .blocks
        .iter()
        .map(|bb| {
            if let SsaTerm::TailApplyClosure { closure, args } = &bb.term {
                is_empty_capture_tail_closure_loop(
                    func,
                    *closure,
                    args,
                    &func.vreg_types,
                    tail_apply_fns,
                )
            } else {
                false
            }
        })
        .collect();
    let mut next_vreg = func.num_vregs;
    let mut new_vreg_types = std::mem::take(&mut func.vreg_types);
    for (bi, bb) in func.blocks.iter_mut().enumerate() {
        let should_expand = match &bb.term {
            SsaTerm::TailCall { func: callee, args } => {
                let callee_pub = pub_fns.contains(callee.as_str());
                if callee_pub
                    || callee == &func.name
                    || trampoline_candidates.contains(callee.as_str())
                    || reaches_caller(callee)
                {
                    false
                } else if let Some(c_borrowed) = func_borrowed.get(callee.as_str()) {
                    args.iter().enumerate().any(|(idx, &a)| {
                        c_borrowed.contains(&idx)
                            && new_vreg_types
                                .get(a)
                                .copied()
                                .is_some_and(is_rc_managed_type)
                            && !immortal.contains(&a)
                            && !borrowed_params_vregs.contains(&a)
                    })
                } else {
                    false
                }
            }
            SsaTerm::TailApplyClosure { closure, args } => {
                if tail_apply_loop_blocks[bi] {
                    false
                } else {
                    let is_owned_tracked = |v: VReg| -> bool {
                        new_vreg_types
                            .get(v)
                            .copied()
                            .is_some_and(is_rc_managed_type)
                            && !immortal.contains(&v)
                            && !borrowed_params_vregs.contains(&v)
                    };
                    args.len() >= 2
                        || is_owned_tracked(*closure)
                        || args.iter().any(|&a| is_owned_tracked(a))
                }
            }
            _ => false,
        };
        if !should_expand {
            continue;
        }
        let dst = next_vreg;
        next_vreg += 1;
        let term = std::mem::replace(&mut bb.term, SsaTerm::Return { val: dst });
        match term {
            SsaTerm::TailCall { func: callee, args } => {
                new_vreg_types.push(func.ret_type);
                bb.insts.push(SsaInst::Call {
                    dst,
                    func: callee,
                    args,
                });
            }
            SsaTerm::TailApplyClosure { closure, args } => {
                if func.ret_type == ValType::Scalar {
                    new_vreg_types.push(ValType::Unknown);
                    let unboxed = next_vreg;
                    next_vreg += 1;
                    new_vreg_types.push(ValType::Scalar);
                    bb.insts.push(SsaInst::ApplyClosure { dst, closure, args });
                    bb.insts.push(SsaInst::UnboxInt {
                        dst: unboxed,
                        src: dst,
                    });
                    bb.term = SsaTerm::Return { val: unboxed };
                } else {
                    new_vreg_types.push(func.ret_type);
                    bb.insts.push(SsaInst::ApplyClosure { dst, closure, args });
                }
            }
            _ => {
                new_vreg_types.push(func.ret_type);
            }
        }
    }
    func.num_vregs = next_vreg;
    func.vreg_types = new_vreg_types;
}

fn perceus_inst_consuming_args(
    inst: &SsaInst,
    func_borrowed: &BTreeMap<String, BTreeSet<usize>>,
) -> Vec<VReg> {
    match inst {
        SsaInst::AllocCon { fields, .. }
        | SsaInst::MakeClosure {
            captures: fields, ..
        }
        | SsaInst::MakeBounceClosure {
            captures: fields, ..
        } => fields.clone(),
        SsaInst::AllocReuse { token, fields, .. } => {
            let mut out = fields.clone();
            out.push(*token);
            out
        }
        SsaInst::DropReuse { src, .. } => vec![*src],
        SsaInst::StoreField { val, .. } => vec![*val],
        SsaInst::AllocThunk { captures, .. } => captures.clone(),
        SsaInst::ExcThrow { val } => vec![*val],
        SsaInst::Call { func, args, .. } => {
            if let Some(borrowed) = func_borrowed.get(func.as_str()) {
                args.iter()
                    .enumerate()
                    .filter(|(idx, _)| !borrowed.contains(idx))
                    .map(|(_, &a)| a)
                    .collect()
            } else {
                args.clone()
            }
        }
        _ => Vec::new(),
    }
}

/// Cancels adjacent `Dup { src: r }` followed by `Drop { src: r }` pairs in a block.
fn cancel_adjacent_dup_drop(insts: &mut Vec<SsaInst>) {
    let mut out = Vec::with_capacity(insts.len());
    for inst in insts.drain(..) {
        if let (Some(SsaInst::Dup { src: a }), SsaInst::Drop { src: b }) = (out.last(), &inst)
            && a == b
        {
            out.pop();
            continue;
        }
        out.push(inst);
    }
    *insts = out;
}

struct RcPassContext<'a> {
    func_borrowed: &'a BTreeMap<String, BTreeSet<usize>>,
    pub_fns: &'a BTreeSet<String>,
    trampoline_candidates: &'a BTreeSet<String>,
    tail_call_graph: &'a BTreeMap<String, BTreeSet<String>>,
    tail_apply_fns: &'a BTreeSet<String>,
}

fn insert_perceus_rc_in_func(
    func: &mut SsaFunc,
    ctx: &RcPassContext<'_>,
    reuse_sites: BTreeMap<VReg, ReuseSiteInfo>,
    stats: &mut OptimizationStats,
) {
    let func_borrowed = ctx.func_borrowed;
    let pub_fns = ctx.pub_fns;
    let trampoline_candidates = ctx.trampoline_candidates;
    let tail_call_graph = ctx.tail_call_graph;
    let tail_apply_fns = ctx.tail_apply_fns;
    let immortal = collect_immortal_vregs(func);
    expand_non_transferring_tail_calls(
        func,
        func_borrowed,
        pub_fns,
        trampoline_candidates,
        tail_call_graph,
        tail_apply_fns,
        &immortal,
    );

    let borrowed_vregs: BitSet = {
        let mut bs = BitSet::with_bits(func.num_vregs);
        for &pi in &func.borrowed_params {
            if let Some(&p) = func.params.get(pi) {
                bs.insert(p);
            }
        }
        bs
    };
    let entry_owned_params: Vec<VReg> = func
        .params
        .iter()
        .enumerate()
        .filter(|(pi, _)| !func.borrowed_params.contains(pi))
        .map(|(_, &p)| p)
        .collect();
    let vreg_types = &func.vreg_types;
    let is_tracked = |v: VReg| -> bool {
        vreg_types.get(v).copied().is_some_and(is_rc_managed_type) && !immortal.contains(&v)
    };
    let check_tracked = |v: VReg, stats: &mut OptimizationStats| -> bool {
        if immortal.contains(&v) {
            return false;
        }
        match vreg_types.get(v).copied() {
            Some(ty) if is_rc_managed_type(ty) => true,
            Some(_) => {
                stats.rc_scalar_skipped += 1;
                false
            }
            None => false,
        }
    };

    let (live_in, live_out) = compute_liveness_bitset(func);
    let reused_in_block = compute_reused_in_block(func);

    let n_orig = func.blocks.len();
    let nbits = func.num_vregs;
    let mut preds: Vec<Vec<BlockId>> = vec![Vec::new(); n_orig];
    for (bi, bb) in func.blocks.iter().enumerate() {
        for succ in term_targets(&bb.term) {
            if succ < n_orig {
                preds[succ].push(bi);
            }
        }
    }

    let mut prepends: Vec<Vec<SsaInst>> = vec![Vec::new(); n_orig];
    let mut new_blocks: Vec<SsaBlock> = Vec::new();
    let mut next_block_id = n_orig;

    for bi in 0..n_orig {
        let bb = &func.blocks[bi];
        let (live_after_entry, live_after_inst) = live_after_inst_bitset(bb, &live_out[bi], nbits);

        if bi == 0 {
            for &p in &entry_owned_params {
                if check_tracked(p, stats) && !live_after_entry.contains(p) {
                    prepends[bi].push(SsaInst::Drop { src: p });
                    stats.rc_drops_emitted += 1;
                }
            }
        }
        for &p in &bb.params {
            if check_tracked(p, stats) && !live_after_entry.contains(p) {
                prepends[bi].push(SsaInst::Drop { src: p });
                stats.rc_drops_emitted += 1;
            }
        }

        let mut new_insts = Vec::with_capacity(bb.insts.len());
        let mut pre_dups: BTreeMap<VReg, usize> = BTreeMap::new();
        for (i, inst) in bb.insts.iter().enumerate() {
            if let SsaInst::Dup { src } = inst {
                *pre_dups.entry(*src).or_insert(0) += 1;
                new_insts.push(inst.clone());
                continue;
            }
            if let SsaInst::Drop { .. } = inst {
                pre_dups.clear();
                new_insts.push(inst.clone());
                continue;
            }

            let la = &live_after_inst[i];
            let mut moved_inputs: BTreeSet<VReg> = BTreeSet::new();
            let mut emit_before: Vec<SsaInst> = Vec::new();
            let mut emit_after: Vec<SsaInst> = Vec::new();

            if let SsaInst::Copy { dst, src } = inst {
                if is_tracked(*dst) && la.contains(*dst) {
                    if is_tracked(*src) && !borrowed_vregs.contains(*src) && !la.contains(*src) {
                        moved_inputs.insert(*src);
                    } else {
                        emit_after.push(SsaInst::Dup { src: *dst });
                    }
                }
            } else {
                let consuming = perceus_inst_consuming_args(inst, func_borrowed);
                let mut consume_counts: BTreeMap<VReg, usize> = BTreeMap::new();
                for &r in &consuming {
                    if check_tracked(r, stats) {
                        *consume_counts.entry(r).or_insert(0) += 1;
                    }
                }
                for (r, count) in consume_counts {
                    let can_move_one = !borrowed_vregs.contains(r) && !la.contains(r);
                    let dups_needed = if can_move_one {
                        moved_inputs.insert(r);
                        count - 1
                    } else {
                        count
                    };
                    let existing = pre_dups.get(&r).copied().unwrap_or(0);
                    for _ in existing..dups_needed {
                        emit_before.push(SsaInst::Dup { src: r });
                    }
                }

                if let Some(dst) = inst_dst(inst)
                    && check_tracked(dst, stats)
                {
                    match inst {
                        SsaInst::LoadField { src, .. } => {
                            if la.contains(dst) && !reused_in_block[bi].contains(src) {
                                emit_after.push(SsaInst::Dup { src: dst });
                            }
                        }
                        SsaInst::Select { .. } => {
                            if la.contains(dst) {
                                emit_after.push(SsaInst::Dup { src: dst });
                            }
                        }
                        _ => {
                            if !la.contains(dst) {
                                emit_after.push(SsaInst::Drop { src: dst });
                                stats.rc_drops_emitted += 1;
                            }
                        }
                    }
                }
            }

            let mut seen_borrow = BTreeSet::new();
            for_each_inst_input(inst, |r| {
                if check_tracked(r, stats)
                    && seen_borrow.insert(r)
                    && !borrowed_vregs.contains(r)
                    && !la.contains(r)
                    && !moved_inputs.contains(&r)
                {
                    emit_after.push(SsaInst::Drop { src: r });
                    stats.rc_drops_emitted += 1;
                }
            });

            pre_dups.clear();
            new_insts.extend(emit_before);
            new_insts.push(inst.clone());
            new_insts.extend(emit_after);
        }
        cancel_adjacent_dup_drop(&mut new_insts);

        let mut live_before_term = BitSet::with_bits(nbits);
        live_before_term.copy_from(&live_out[bi]);
        for r in term_inputs(&bb.term) {
            live_before_term.insert(r);
        }
        let mut new_term = bb.term.clone();
        match &mut new_term {
            SsaTerm::Return { val } => {
                if check_tracked(*val, stats) && borrowed_vregs.contains(*val) {
                    new_insts.push(SsaInst::Dup { src: *val });
                }
            }
            SsaTerm::TailCall { func: callee, args } => {
                let callee_borrowed = func_borrowed.get(callee.as_str());
                let mut counts: BTreeMap<VReg, usize> = BTreeMap::new();
                for (idx, &a) in args.iter().enumerate() {
                    if callee_borrowed.is_none_or(|b| !b.contains(&idx)) && check_tracked(a, stats)
                    {
                        *counts.entry(a).or_insert(0) += 1;
                    }
                }
                let mut moved = BTreeSet::new();
                for (r, count) in counts {
                    let can_move_one = !borrowed_vregs.contains(r);
                    let dups_needed = if can_move_one {
                        moved.insert(r);
                        count - 1
                    } else {
                        count
                    };
                    for _ in 0..dups_needed {
                        new_insts.push(SsaInst::Dup { src: r });
                    }
                }
                for v in live_before_term.iter() {
                    if is_tracked(v) && !borrowed_vregs.contains(v) && !moved.contains(&v) {
                        new_insts.push(SsaInst::Drop { src: v });
                        stats.rc_drops_emitted += 1;
                    }
                }
            }
            SsaTerm::Br { target, args } => {
                let succ_live = live_in.get(*target);
                let mut counts: BTreeMap<VReg, usize> = BTreeMap::new();
                for &a in args.iter() {
                    if check_tracked(a, stats) {
                        *counts.entry(a).or_insert(0) += 1;
                    }
                }
                let mut moved = BTreeSet::new();
                for (r, count) in counts {
                    let can_move_one =
                        !borrowed_vregs.contains(r) && succ_live.is_none_or(|s| !s.contains(r));
                    let dups_needed = if can_move_one {
                        moved.insert(r);
                        count - 1
                    } else {
                        count
                    };
                    for _ in 0..dups_needed {
                        new_insts.push(SsaInst::Dup { src: r });
                    }
                }
                for v in live_before_term.iter() {
                    if is_tracked(v)
                        && !borrowed_vregs.contains(v)
                        && succ_live.is_none_or(|s| !s.contains(v))
                        && !moved.contains(&v)
                    {
                        new_insts.push(SsaInst::Drop { src: v });
                        stats.rc_drops_emitted += 1;
                    }
                }
            }
            SsaTerm::CondBr {
                then_target,
                then_args,
                else_target,
                else_args,
                ..
            } => {
                let mut plan_edge = |target: BlockId, args: &[VReg]| -> Vec<SsaInst> {
                    let succ_live = live_in.get(target);
                    let mut ops = Vec::new();
                    let mut counts: BTreeMap<VReg, usize> = BTreeMap::new();
                    for &a in args {
                        if check_tracked(a, stats) {
                            *counts.entry(a).or_insert(0) += 1;
                        }
                    }
                    let mut moved = BTreeSet::new();
                    for (r, count) in counts {
                        let can_move_one =
                            !borrowed_vregs.contains(r) && succ_live.is_none_or(|s| !s.contains(r));
                        let dups_needed = if can_move_one {
                            moved.insert(r);
                            count - 1
                        } else {
                            count
                        };
                        for _ in 0..dups_needed {
                            ops.push(SsaInst::Dup { src: r });
                        }
                    }
                    for v in live_before_term.iter() {
                        if is_tracked(v)
                            && !borrowed_vregs.contains(v)
                            && succ_live.is_none_or(|s| !s.contains(v))
                            && !moved.contains(&v)
                        {
                            ops.push(SsaInst::Drop { src: v });
                            stats.rc_drops_emitted += 1;
                        }
                    }
                    ops
                };

                let then_ops = plan_edge(*then_target, then_args);
                let else_ops = plan_edge(*else_target, else_args);

                if !then_ops.is_empty() {
                    if *then_target < n_orig
                        && *then_target != 0
                        && preds[*then_target].len() == 1
                        && *then_target != *else_target
                    {
                        prepends[*then_target].extend(then_ops);
                    } else {
                        let edge_id = next_block_id;
                        next_block_id += 1;
                        let orig_target = *then_target;
                        let orig_args = std::mem::take(then_args);
                        *then_target = edge_id;
                        new_blocks.push(SsaBlock {
                            id: edge_id,
                            params: Vec::new(),
                            insts: then_ops,
                            term: SsaTerm::Br {
                                target: orig_target,
                                args: orig_args,
                            },
                        });
                    }
                }
                if !else_ops.is_empty() {
                    if *else_target < n_orig
                        && *else_target != 0
                        && preds[*else_target].len() == 1
                        && *else_target != *then_target
                    {
                        prepends[*else_target].extend(else_ops);
                    } else {
                        let edge_id = next_block_id;
                        next_block_id += 1;
                        let orig_target = *else_target;
                        let orig_args = std::mem::take(else_args);
                        *else_target = edge_id;
                        new_blocks.push(SsaBlock {
                            id: edge_id,
                            params: Vec::new(),
                            insts: else_ops,
                            term: SsaTerm::Br {
                                target: orig_target,
                                args: orig_args,
                            },
                        });
                    }
                }
            }
            _ => {}
        }

        let bb_mut = &mut func.blocks[bi];
        bb_mut.insts = new_insts;
        bb_mut.term = new_term;
    }

    for (bi, ops) in prepends.into_iter().enumerate() {
        if !ops.is_empty() {
            let old = std::mem::take(&mut func.blocks[bi].insts);
            let mut merged = ops;
            merged.extend(old);
            func.blocks[bi].insts = merged;
        }
    }
    func.blocks.extend(new_blocks);

    // Finalize reuse sites AFTER liveness and RC emission so compensating Drops for unused
    // RC fields are never double-dropped on the rc > 1 fallback edge, and branchless
    // AllocReuse never triggers premature Drop(scrut) or Dup(LoadField).
    finalize_reuse_sites(func, reuse_sites, stats);
}

fn collect_zero_vregs(func: &SsaFunc) -> BTreeSet<VReg> {
    let mut zeros = BTreeSet::new();
    for bb in &func.blocks {
        for inst in &bb.insts {
            if let SsaInst::ConstInt { dst, val: 0 } = inst {
                zeros.insert(*dst);
            }
        }
    }
    zeros
}

fn find_eq_zero_idx_in_block(
    bb: &SsaBlock,
    tok: VReg,
    zero_vregs: &BTreeSet<VReg>,
) -> Option<(usize, VReg)> {
    for (i, inst) in bb.insts.iter().enumerate() {
        if let SsaInst::BinOp {
            dst,
            op: PrimOp::Eq,
            lhs,
            rhs,
        } = inst
            && ((*lhs == tok && zero_vregs.contains(rhs))
                || (*rhs == tok && zero_vregs.contains(lhs)))
        {
            return Some((i, *dst));
        }
    }
    None
}

fn finalize_reuse_sites(
    func: &mut SsaFunc,
    reuse_sites: BTreeMap<VReg, ReuseSiteInfo>,
    stats: &mut OptimizationStats,
) {
    if reuse_sites.is_empty() {
        return;
    }
    let zero_vregs = collect_zero_vregs(func);
    for (tok, site) in reuse_sites {
        let mut loc = None;
        'find: for (bi, bb) in func.blocks.iter().enumerate() {
            for (ii, inst) in bb.insts.iter().enumerate() {
                if let SsaInst::DropReuse { dst_token, .. } = inst
                    && *dst_token == tok
                {
                    loc = Some((bi, ii));
                    break 'find;
                }
            }
        }
        let Some((bb_idx, pos)) = loc else {
            continue;
        };

        if site.guaranteed_unique {
            // Replace DropReuse with Drop of every unused RC-managed field before AllocReuse.
            let mut drop_insts: Vec<SsaInst> = Vec::with_capacity(site.unused_rc_fields.len());
            for &f in &site.unused_rc_fields {
                drop_insts.push(SsaInst::Drop { src: f });
                stats.rc_drops_emitted += 1;
            }
            let eq_info = find_eq_zero_idx_in_block(&func.blocks[bb_idx], tok, &zero_vregs);
            let mut bypass_eq_idx = None;
            let mut bypass_target = None;
            if let Some((eq_idx, eq_dst)) = eq_info
                && let SsaTerm::CondBr {
                    cond,
                    else_target,
                    else_args,
                    ..
                } = &func.blocks[bb_idx].term
                && *cond == eq_dst
                && else_args.is_empty()
            {
                let mut used_elsewhere = false;
                for (obi, obb) in func.blocks.iter().enumerate() {
                    for (oii, oinst) in obb.insts.iter().enumerate() {
                        if obi == bb_idx && oii == eq_idx {
                            continue;
                        }
                        for_each_inst_input(oinst, |r| {
                            if r == eq_dst {
                                used_elsewhere = true;
                            }
                        });
                    }
                    if obi != bb_idx {
                        for r in term_inputs(&obb.term) {
                            if r == eq_dst {
                                used_elsewhere = true;
                            }
                        }
                    }
                }
                if !used_elsewhere {
                    bypass_eq_idx = Some(eq_idx);
                    bypass_target = Some(*else_target);
                }
            }
            let old_insts = std::mem::take(&mut func.blocks[bb_idx].insts);
            let mut new_insts = Vec::with_capacity(old_insts.len() + drop_insts.len());
            for (i, inst) in old_insts.into_iter().enumerate() {
                if i == pos {
                    new_insts.extend(drop_insts.iter().cloned());
                    continue;
                }
                if Some(i) == bypass_eq_idx {
                    continue;
                }
                new_insts.push(inst);
            }
            func.blocks[bb_idx].insts = new_insts;
            if let Some(target) = bypass_target {
                func.blocks[bb_idx].term = SsaTerm::Br {
                    target,
                    args: Vec::new(),
                };
            }
            for bb in &mut func.blocks {
                for inst in &mut bb.insts {
                    if let SsaInst::AllocReuse {
                        token,
                        guaranteed_unique,
                        ..
                    } = inst
                        && *token == tok
                    {
                        *token = site.scrut_reg;
                        *guaranteed_unique = true;
                        stats.branchless_reuse_allocs += 1;
                    }
                }
            }
        } else if !site.unused_rc_fields.is_empty() {
            let eq_info = find_eq_zero_idx_in_block(&func.blocks[bb_idx], tok, &zero_vregs);
            let drop_insts: Vec<SsaInst> = site
                .unused_rc_fields
                .iter()
                .map(|&f| {
                    stats.rc_drops_emitted += 1;
                    SsaInst::Drop { src: f }
                })
                .collect();
            let has_matching_cond = eq_info.is_some_and(|(_, eq_dst)| {
                matches!(&func.blocks[bb_idx].term, SsaTerm::CondBr { cond, .. } if *cond == eq_dst)
            });
            if has_matching_cond {
                let drop_id = func.blocks.len();
                let (orig_else_target, orig_else_args) = match &mut func.blocks[bb_idx].term {
                    SsaTerm::CondBr {
                        else_target,
                        else_args,
                        ..
                    } => {
                        let t = *else_target;
                        let a = std::mem::take(else_args);
                        *else_target = drop_id;
                        (t, a)
                    }
                    _ => unreachable!(),
                };
                func.blocks.push(SsaBlock {
                    id: drop_id,
                    params: Vec::new(),
                    insts: drop_insts,
                    term: SsaTerm::Br {
                        target: orig_else_target,
                        args: orig_else_args,
                    },
                });
            } else {
                let rest = func.blocks[bb_idx].insts.split_off(pos + 1);
                let orig_term = std::mem::replace(&mut func.blocks[bb_idx].term, SsaTerm::Trap);
                let drop_id = func.blocks.len();
                let rest_id = drop_id + 1;
                let zero = func.num_vregs;
                func.num_vregs += 1;
                func.vreg_types.push(ValType::Scalar);
                let is_unique = func.num_vregs;
                func.num_vregs += 1;
                func.vreg_types.push(ValType::Scalar);
                func.blocks[bb_idx]
                    .insts
                    .push(SsaInst::ConstInt { dst: zero, val: 0 });
                func.blocks[bb_idx].insts.push(SsaInst::BinOp {
                    dst: is_unique,
                    op: PrimOp::Ne,
                    lhs: tok,
                    rhs: zero,
                });
                func.blocks[bb_idx].term = SsaTerm::CondBr {
                    cond: is_unique,
                    then_target: drop_id,
                    then_args: Vec::new(),
                    else_target: rest_id,
                    else_args: Vec::new(),
                };
                func.blocks.push(SsaBlock {
                    id: drop_id,
                    params: Vec::new(),
                    insts: drop_insts,
                    term: SsaTerm::Br {
                        target: rest_id,
                        args: Vec::new(),
                    },
                });
                func.blocks.push(SsaBlock {
                    id: rest_id,
                    params: Vec::new(),
                    insts: rest,
                    term: orig_term,
                });
            }
        }
    }
}

fn vreg_aliases(blocks: &[SsaBlock], reg: VReg) -> BTreeSet<VReg> {
    let mut visited = BTreeSet::new();
    let mut worklist = vec![reg];
    while let Some(v) = worklist.pop() {
        if !visited.insert(v) {
            continue;
        }
        for b in blocks {
            for inst in &b.insts {
                if let SsaInst::Copy { dst, src } = inst
                    && *src == v
                {
                    worklist.push(*dst);
                }
            }
            let mut forward = |target: BlockId, args: &[VReg]| {
                if let Some(tb) = blocks.get(target) {
                    for (idx, &a) in args.iter().enumerate() {
                        if a == v
                            && let Some(&param) = tb.params.get(idx)
                        {
                            worklist.push(param);
                        }
                    }
                }
            };
            match &b.term {
                SsaTerm::Br { target, args } => forward(*target, args),
                SsaTerm::CondBr {
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                    ..
                } => {
                    forward(*then_target, then_args);
                    forward(*else_target, else_args);
                }
                _ => {}
            }
        }
    }
    visited
}

/// Unified whole-program ownership and borrowing fixpoint analysis (root ADR 0146).
/// Replaces the separate `insert_shared_dups`, `propagate_owned_params`, and `TailCall`
/// unborrowing loops with a single monotonic fixpoint over typed mSSA.
pub fn analyze_ownership_and_borrowing(
    program: &mut SsaProgram,
) -> BTreeMap<String, OwnershipSummary> {
    let pub_fns: BTreeSet<String> = program
        .funcs
        .iter()
        .filter(|f| f.is_pub && f.name != "main")
        .map(|f| f.name.clone())
        .collect();
    let trampoline_candidates: BTreeSet<String> = program
        .funcs
        .iter()
        .filter(|f| is_trampoline_candidate_func(f))
        .map(|f| f.name.clone())
        .collect();
    let mut indirect_targets: BTreeSet<String> = BTreeSet::new();
    for func in &program.funcs {
        for b in &func.blocks {
            for inst in &b.insts {
                if let SsaInst::MakeClosure { func: target, .. }
                | SsaInst::MakeBounceClosure { func: target, .. } = inst
                {
                    indirect_targets.insert(target.clone());
                }
            }
        }
    }
    let tail_call_graph: BTreeMap<String, BTreeSet<String>> = program
        .funcs
        .iter()
        .map(|f| {
            let callees = f
                .blocks
                .iter()
                .filter_map(|bb| match &bb.term {
                    SsaTerm::TailCall { func, .. } => Some(func.clone()),
                    _ => None,
                })
                .collect();
            (f.name.clone(), callees)
        })
        .collect();
    let immortal_map: BTreeMap<String, BTreeSet<VReg>> = program
        .funcs
        .iter()
        .map(|f| (f.name.clone(), collect_immortal_vregs(f)))
        .collect();

    // Initialize borrowed_params cleanly from reuse + ABI boundary rules.
    for func in &mut program.funcs {
        if indirect_targets.contains(&func.name) {
            func.borrowed_params = (0..func.params.len()).collect();
        } else if func.is_pub && func.name != "main" {
            func.borrowed_params = func
                .params
                .iter()
                .copied()
                .enumerate()
                .filter(|&(_, p)| {
                    !is_vreg_reused(&func.blocks, p)
                        && func.vreg_types.get(p) != Some(&ValType::Bytes)
                })
                .map(|(pi, _)| pi)
                .collect();
        } else {
            func.borrowed_params = func
                .params
                .iter()
                .copied()
                .enumerate()
                .filter(|&(_, p)| !is_vreg_reused(&func.blocks, p))
                .map(|(pi, _)| pi)
                .collect();
        }
    }

    let mut borrowed_map: BTreeMap<String, BTreeSet<usize>> = program
        .funcs
        .iter()
        .map(|f| (f.name.clone(), f.borrowed_params.clone()))
        .collect();

    let reaches = |from: &str, target: &str| -> bool {
        let mut visited = BTreeSet::new();
        let mut stack = vec![from.to_owned()];
        while let Some(cur) = stack.pop() {
            if cur == target {
                return true;
            }
            if visited.insert(cur.clone())
                && let Some(nexts) = tail_call_graph.get(&cur)
            {
                for n in nexts {
                    stack.push(n.clone());
                }
            }
        }
        false
    };

    // Single monotonic fixpoint: escape propagation + non-expanded TailCall ownership transfer.
    let mut changed = true;
    while changed {
        changed = false;
        let mut remove_borrowed: Vec<(String, usize)> = Vec::new();
        for func in &program.funcs {
            let is_ind = indirect_targets.contains(&func.name);
            let is_pub_entry = pub_fns.contains(&func.name);

            if !is_ind && !is_pub_entry {
                for &pi in &func.borrowed_params {
                    let Some(&param_vreg) = func.params.get(pi) else {
                        continue;
                    };
                    let aliases = vreg_aliases(&func.blocks, param_vreg);
                    let mut escapes = false;
                    'blocks: for b in &func.blocks {
                        for inst in &b.insts {
                            match inst {
                                SsaInst::AllocCon { fields, .. }
                                | SsaInst::MakeClosure {
                                    captures: fields, ..
                                }
                                | SsaInst::MakeBounceClosure {
                                    captures: fields, ..
                                } => {
                                    if fields.iter().any(|f| aliases.contains(f)) {
                                        escapes = true;
                                        break 'blocks;
                                    }
                                }
                                SsaInst::AllocReuse { token, fields, .. } => {
                                    if aliases.contains(token)
                                        || fields.iter().any(|f| aliases.contains(f))
                                    {
                                        escapes = true;
                                        break 'blocks;
                                    }
                                }
                                SsaInst::DropReuse { src, .. } => {
                                    if aliases.contains(src) {
                                        escapes = true;
                                        break 'blocks;
                                    }
                                }
                                SsaInst::AllocThunk { captures, .. } => {
                                    if captures.iter().any(|c| aliases.contains(c)) {
                                        escapes = true;
                                        break 'blocks;
                                    }
                                }
                                SsaInst::StoreField { val, .. } | SsaInst::ExcThrow { val } => {
                                    if aliases.contains(val) {
                                        escapes = true;
                                        break 'blocks;
                                    }
                                }
                                SsaInst::Call {
                                    func: callee, args, ..
                                } => {
                                    let cb = borrowed_map.get(callee.as_str());
                                    for (ai, a) in args.iter().enumerate() {
                                        if aliases.contains(a)
                                            && cb.is_none_or(|b| !b.contains(&ai))
                                        {
                                            escapes = true;
                                            break 'blocks;
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        match &b.term {
                            SsaTerm::Return { val } => {
                                if aliases.contains(val) {
                                    escapes = true;
                                    break 'blocks;
                                }
                            }
                            SsaTerm::TailCall { func: callee, args } => {
                                let cb = borrowed_map.get(callee.as_str());
                                for (ai, a) in args.iter().enumerate() {
                                    if aliases.contains(a) && cb.is_none_or(|b| !b.contains(&ai)) {
                                        escapes = true;
                                        break 'blocks;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    if escapes {
                        remove_borrowed.push((func.name.clone(), pi));
                    }
                }
            }

            // Non-expanded TailCall cannot drop owned arguments in the caller after the call,
            // so the callee must accept those positions as owned (unless indirect closure target).
            let immortal = immortal_map.get(&func.name);
            let caller_borrowed_vregs: BTreeSet<VReg> = func
                .borrowed_params
                .iter()
                .filter_map(|&pi| func.params.get(pi).copied())
                .collect();
            for bb in &func.blocks {
                if let SsaTerm::TailCall { func: callee, args } = &bb.term {
                    if indirect_targets.contains(callee.as_str()) {
                        continue;
                    }
                    let will_expand = !pub_fns.contains(callee.as_str())
                        && callee != &func.name
                        && !trampoline_candidates.contains(func.name.as_str())
                        && !trampoline_candidates.contains(callee.as_str())
                        && !reaches(callee, &func.name);
                    if !will_expand {
                        for (idx, &a) in args.iter().enumerate() {
                            if func
                                .vreg_types
                                .get(a)
                                .copied()
                                .is_some_and(is_rc_managed_type)
                                && immortal.is_none_or(|im| !im.contains(&a))
                                && !caller_borrowed_vregs.contains(&a)
                            {
                                remove_borrowed.push((callee.clone(), idx));
                            }
                        }
                    }
                }
            }
        }

        for (target_name, idx) in remove_borrowed {
            if let Some(target_fn) = program.funcs.iter_mut().find(|f| f.name == target_name)
                && target_fn.borrowed_params.remove(&idx)
            {
                borrowed_map.insert(target_name, target_fn.borrowed_params.clone());
                changed = true;
            }
        }
    }

    program
        .funcs
        .iter()
        .map(|f| {
            let borrowed_params = f.borrowed_params.clone();
            let unique_params: BTreeSet<usize> = f
                .unique_params
                .iter()
                .copied()
                .filter(|pi| !borrowed_params.contains(pi))
                .collect();
            let consumed_params: BTreeSet<usize> = (0..f.params.len())
                .filter(|pi| !borrowed_params.contains(pi))
                .collect();
            (
                f.name.clone(),
                OwnershipSummary {
                    borrowed_params,
                    unique_params,
                    consumed_params,
                },
            )
        })
        .collect()
}

/// Inserts general Perceus `Dup` and `Drop` instructions across all RC-managed values
/// (`HeapPtr`, `Bytes`, `HostOpaque`, `Unknown`) using the unified ownership summary and
/// reuse plans (root ADR 0104, ADR 0146).
fn insert_perceus_rc(
    program: &mut SsaProgram,
    ownership: &BTreeMap<String, OwnershipSummary>,
    mut reuse_plans: BTreeMap<String, BTreeMap<VReg, ReuseSiteInfo>>,
    stats: &mut OptimizationStats,
) {
    let pub_fns: BTreeSet<String> = program
        .funcs
        .iter()
        .filter(|f| f.is_pub && f.name != "main")
        .map(|f| f.name.clone())
        .collect();
    let trampoline_candidates: BTreeSet<String> = program
        .funcs
        .iter()
        .filter(|f| is_trampoline_candidate_func(f))
        .map(|f| f.name.clone())
        .collect();
    let tail_call_graph: BTreeMap<String, BTreeSet<String>> = program
        .funcs
        .iter()
        .map(|f| {
            let callees = f
                .blocks
                .iter()
                .filter_map(|bb| match &bb.term {
                    SsaTerm::TailCall { func, .. } => Some(func.clone()),
                    _ => None,
                })
                .collect();
            (f.name.clone(), callees)
        })
        .collect();
    let func_borrowed: BTreeMap<String, BTreeSet<usize>> = ownership
        .iter()
        .map(|(name, summary)| (name.clone(), summary.borrowed_params.clone()))
        .collect();
    let tail_apply_fns: BTreeSet<String> = program
        .funcs
        .iter()
        .filter(|f| {
            f.blocks
                .iter()
                .any(|bb| matches!(bb.term, SsaTerm::TailApplyClosure { .. }))
        })
        .map(|f| f.name.clone())
        .collect();

    let ctx = RcPassContext {
        func_borrowed: &func_borrowed,
        pub_fns: &pub_fns,
        trampoline_candidates: &trampoline_candidates,
        tail_call_graph: &tail_call_graph,
        tail_apply_fns: &tail_apply_fns,
    };
    for func in &mut program.funcs {
        let sites = reuse_plans.remove(&func.name).unwrap_or_default();
        insert_perceus_rc_in_func(func, &ctx, sites, stats);
    }
}

/// Computes backward liveness (`live_in[bb]`, `live_out[bb]`) using compact `BitSet`s.
fn compute_liveness_bitset(func: &SsaFunc) -> (Vec<BitSet>, Vec<BitSet>) {
    let n = func.blocks.len();
    let nbits = func.num_vregs;
    let mut live_in = vec![BitSet::with_bits(nbits); n];
    let mut live_out = vec![BitSet::with_bits(nbits); n];
    let mut out_set = BitSet::with_bits(nbits);
    let mut cur = BitSet::with_bits(nbits);
    let mut changed = true;
    while changed {
        changed = false;
        for bb_idx in (0..n).rev() {
            let bb = &func.blocks[bb_idx];
            out_set.clear();
            for succ in term_targets(&bb.term) {
                if let Some(s_in) = live_in.get(succ) {
                    out_set.union_with(s_in);
                }
            }
            cur.copy_from(&out_set);
            for r in term_inputs(&bb.term) {
                cur.insert(r);
            }
            for inst in bb.insts.iter().rev() {
                if let Some(dst) = inst_dst(inst) {
                    cur.remove(dst);
                }
                for_each_inst_input(inst, |r| {
                    cur.insert(r);
                });
            }
            for &p in &bb.params {
                cur.remove(p);
            }
            if out_set != live_out[bb_idx] || cur != live_in[bb_idx] {
                live_out[bb_idx].copy_from(&out_set);
                live_in[bb_idx].copy_from(&cur);
                changed = true;
            }
        }
    }
    (live_in, live_out)
}

fn live_after_inst_bitset(bb: &SsaBlock, live_out: &BitSet, nbits: usize) -> (BitSet, Vec<BitSet>) {
    let mut live_after_inst = vec![BitSet::new(); bb.insts.len()];
    let mut live = BitSet::with_bits(nbits);
    live.copy_from(live_out);
    for r in term_inputs(&bb.term) {
        live.insert(r);
    }
    for i in (0..bb.insts.len()).rev() {
        live_after_inst[i].copy_from(&live);
        if let Some(dst) = inst_dst(&bb.insts[i]) {
            live.remove(dst);
        }
        for_each_inst_input(&bb.insts[i], |r| {
            live.insert(r);
        });
    }
    (live, live_after_inst)
}

fn step_uniqueness_inst(
    inst: &SsaInst,
    unique: &mut BitSet,
    immortal: &BitSet,
    borrowed_vregs: &BitSet,
    live_after: Option<&BitSet>,
) {
    match inst {
        SsaInst::AllocCon { dst, fields, .. } => {
            for &r in fields {
                unique.remove(r);
            }
            if !immortal.contains(*dst) {
                unique.insert(*dst);
            }
        }
        SsaInst::AllocReuse {
            dst, token, fields, ..
        } => {
            unique.remove(*token);
            for &r in fields {
                unique.remove(r);
            }
            if !immortal.contains(*dst) {
                unique.insert(*dst);
            }
        }
        SsaInst::LoadTag { dst, .. } => {
            unique.remove(*dst);
        }
        SsaInst::LoadField { dst, .. } => {
            unique.remove(*dst);
        }
        SsaInst::Dup { src } | SsaInst::MakeImmortal { obj: src } => {
            unique.remove(*src);
        }
        SsaInst::Drop { src } | SsaInst::DropReuse { src, .. } => {
            unique.remove(*src);
        }
        SsaInst::Copy { dst, src } => {
            let was_unique = unique.remove(*src);
            let src_still_live = live_after.is_some_and(|la| la.contains(*src));
            if was_unique && !borrowed_vregs.contains(*src) && !src_still_live {
                unique.insert(*dst);
            } else {
                unique.remove(*dst);
            }
        }
        other => {
            for_each_inst_input(other, |r| {
                unique.remove(r);
            });
            if let Some(dst) = inst_dst(other) {
                unique.remove(dst);
            }
        }
    }
}

/// Legacy entry point retained for callers running standalone uniqueness analysis (ADR 0092, ADR 0146).
pub fn analyze_uniqueness_and_branchless_reuse(
    program: &mut SsaProgram,
    stats: &mut OptimizationStats,
) {
    let ownership = analyze_ownership_and_borrowing(program);
    let mut plans = plan_reuse_and_uniqueness(program, &ownership, true, stats);
    for func in &mut program.funcs {
        let sites = plans.remove(&func.name).unwrap_or_default();
        finalize_reuse_sites(func, sites, stats);
    }
}

/// Validates `DropReuse` safety, computes `fallback_dup_fields` / `unused_rc_fields`,
/// downgrades unsafe reuse sites to `AllocCon`, and runs forward uniqueness analysis
/// (before any `Dup` insertion!) to determine `guaranteed_unique` (root ADR 0092, ADR 0146).
pub fn plan_reuse_and_uniqueness(
    program: &mut SsaProgram,
    ownership: &BTreeMap<String, OwnershipSummary>,
    optimize: bool,
    _stats: &mut OptimizationStats,
) -> BTreeMap<String, BTreeMap<VReg, ReuseSiteInfo>> {
    let mut plans: BTreeMap<String, BTreeMap<VReg, ReuseSiteInfo>> = BTreeMap::new();

    for func in &mut program.funcs {
        let n = func.blocks.len();
        if n == 0 {
            continue;
        }
        let nbits = func.num_vregs;
        let mut immortal = BitSet::with_bits(nbits);
        for bb in &func.blocks {
            for inst in &bb.insts {
                if let SsaInst::MakeImmortal { obj } = inst {
                    immortal.insert(*obj);
                }
            }
        }
        let summary = ownership.get(&func.name);
        let mut borrowed_vregs = BitSet::with_bits(nbits);
        if let Some(sum) = summary {
            for &pi in &sum.borrowed_params {
                if let Some(&p) = func.params.get(pi) {
                    borrowed_vregs.insert(p);
                }
            }
        } else {
            for &pi in &func.borrowed_params {
                if let Some(&p) = func.params.get(pi) {
                    borrowed_vregs.insert(p);
                }
            }
        }

        let mut preds_simple: Vec<Vec<BlockId>> = vec![Vec::new(); n];
        for bb in &func.blocks {
            for succ in term_targets(&bb.term) {
                if succ < n {
                    preds_simple[succ].push(bb.id);
                }
            }
        }

        let mut load_field_from: BTreeMap<VReg, VReg> = BTreeMap::new();
        for bb in &func.blocks {
            for inst in &bb.insts {
                if let SsaInst::LoadField { dst, src, .. } = inst {
                    load_field_from.insert(*dst, *src);
                }
            }
        }

        // Synthesize LoadField for any field slot `0..arity` of a DropReuse whose LoadField was
        // already removed by DCE, so unused RC-managed fields are never leaked when `rc == 1`.
        let mut synth_inserts: Vec<(BlockId, usize, Vec<SsaInst>)> = Vec::new();
        for bi in 0..n {
            let bb = &func.blocks[bi];
            for (ii, inst) in bb.insts.iter().enumerate() {
                let SsaInst::DropReuse { src, arity, .. } = inst else {
                    continue;
                };
                if *arity == 0 {
                    continue;
                }
                let mut present_indices = BTreeSet::new();
                for prev in &bb.insts[..ii] {
                    if let SsaInst::LoadField {
                        src: f_src, index, ..
                    } = prev
                        && f_src == src
                    {
                        present_indices.insert(*index);
                    }
                }
                let mut missing = Vec::new();
                for idx in 0..*arity {
                    if !present_indices.contains(&idx) {
                        let f_vreg = func.num_vregs;
                        func.num_vregs += 1;
                        func.vreg_types.push(ValType::Unknown);
                        load_field_from.insert(f_vreg, *src);
                        missing.push(SsaInst::LoadField {
                            dst: f_vreg,
                            src: *src,
                            index: idx,
                        });
                    }
                }
                if !missing.is_empty() {
                    synth_inserts.push((bi, ii, missing));
                }
            }
        }
        if !synth_inserts.is_empty() {
            // Insert from back to front per block so earlier indices stay valid.
            synth_inserts.sort_by_key(|(bi, ii, _)| (*bi, std::cmp::Reverse(*ii)));
            for (bi, ii, missing) in synth_inserts {
                let bb = &mut func.blocks[bi];
                let tail = bb.insts.split_off(ii);
                bb.insts.extend(missing);
                bb.insts.extend(tail);
            }
        }
        let nbits = func.num_vregs;
        immortal.ensure_bits(nbits);
        borrowed_vregs.ensure_bits(nbits);

        // First discover every DropReuse site and any matching (eq_idx, dup_bb, cont_bb).
        #[derive(Clone)]
        struct RawSite {
            bb_idx: BlockId,
            inst_idx: usize,
            tok: VReg,
            src: VReg,
            eq_idx: Option<usize>,
            dup_bb: Option<BlockId>,
            cont_bb: Option<BlockId>,
        }
        let zero_vregs = collect_zero_vregs(func);
        let mut raw_sites: Vec<RawSite> = Vec::new();
        for bi in 0..n {
            let bb = &func.blocks[bi];
            for (ii, inst) in bb.insts.iter().enumerate() {
                let SsaInst::DropReuse { dst_token, src, .. } = inst else {
                    continue;
                };
                let mut eq_idx = None;
                let mut dup_bb = None;
                let mut cont_bb = None;
                if let Some((e_idx, e_dst)) = find_eq_zero_idx_in_block(bb, *dst_token, &zero_vregs)
                    && let SsaTerm::CondBr {
                        cond,
                        then_target,
                        then_args,
                        else_target,
                        else_args,
                    } = &bb.term
                    && *cond == e_dst
                    && then_args.is_empty()
                    && else_args.is_empty()
                    && *then_target < n
                    && *else_target < n
                    && *then_target != *else_target
                    && preds_simple[*then_target].len() == 1
                {
                    let tb = &func.blocks[*then_target];
                    let only_dups = tb.params.is_empty()
                        && tb.insts.iter().all(|i| matches!(i, SsaInst::Dup { .. }))
                        && matches!(&tb.term, SsaTerm::Br { target, args } if *target == *else_target && args.is_empty());
                    if only_dups {
                        eq_idx = Some(e_idx);
                        dup_bb = Some(*then_target);
                        cont_bb = Some(*else_target);
                    }
                }
                raw_sites.push(RawSite {
                    bb_idx: bi,
                    inst_idx: ii,
                    tok: *dst_token,
                    src: *src,
                    eq_idx,
                    dup_bb,
                    cont_bb,
                });
            }
        }

        if raw_sites.is_empty() {
            continue;
        }

        // Clear stale Dups emitted by lower_func inside matched dup_bbs before computing liveness,
        // so dead fields DCE'd during SSA optimization are not kept artificially live.
        for rs in &raw_sites {
            if let Some(dbb) = rs.dup_bb {
                func.blocks[dbb].insts.clear();
            }
        }

        let (live_in, live_out) = compute_liveness_bitset(func);

        let mut drop_reuse_to_remove: BTreeSet<(BlockId, usize)> = BTreeSet::new();
        let mut eq_to_remove: BTreeSet<(BlockId, usize)> = BTreeSet::new();
        let mut bypass_cond: BTreeMap<BlockId, BlockId> = BTreeMap::new();
        let mut downgraded_tokens: BTreeSet<VReg> = BTreeSet::new();
        let mut func_sites: BTreeMap<VReg, ReuseSiteInfo> = BTreeMap::new();

        let is_tracked = |ty_slice: &[ValType], v: VReg| -> bool {
            ty_slice.get(v).copied().is_some_and(is_rc_managed_type) && !immortal.contains(v)
        };

        for rs in &raw_sites {
            let bb = &func.blocks[rs.bb_idx];
            let (_, live_after_inst) = live_after_inst_bitset(bb, &live_out[rs.bb_idx], nbits);

            // Collect RC-managed fields loaded directly from `rs.src` before `DropReuse`.
            let mut loaded_fields: Vec<(usize, VReg)> = Vec::new();
            let mut copy_from_loaded_src = false;
            let mut copy_sources_loaded: BTreeSet<VReg> = BTreeSet::new();
            for (ii, inst) in bb.insts[..rs.inst_idx].iter().enumerate() {
                if let SsaInst::LoadField { dst, src, .. } = inst {
                    copy_sources_loaded.insert(*src);
                    if *src == rs.src && is_tracked(&func.vreg_types, *dst) {
                        loaded_fields.push((ii, *dst));
                    }
                }
                if let SsaInst::Copy { dst, src } = inst
                    && *dst == rs.src
                    && copy_sources_loaded.contains(src)
                {
                    copy_from_loaded_src = true;
                }
            }
            // Verify no loaded field was consumed or touched between its LoadField and DropReuse.
            let mut field_touched_before_reuse = false;
            for &(lf_idx, f_vreg) in &loaded_fields {
                for inst in &bb.insts[(lf_idx + 1)..rs.inst_idx] {
                    for_each_inst_input(inst, |r| {
                        if r == f_vreg {
                            field_touched_before_reuse = true;
                        }
                    });
                }
            }
            // Verify `rs.tok` is only used by its matching eq-zero check and AllocReuse token slots.
            let mut tok_escapes = false;
            for (obi, obb) in func.blocks.iter().enumerate() {
                for (oii, oinst) in obb.insts.iter().enumerate() {
                    if obi == rs.bb_idx && oii == rs.inst_idx {
                        continue;
                    }
                    if obi == rs.bb_idx && Some(oii) == rs.eq_idx {
                        continue;
                    }
                    match oinst {
                        SsaInst::AllocReuse { token, fields, .. } => {
                            if fields.contains(&rs.tok) {
                                tok_escapes = true;
                            }
                            let _ = token;
                        }
                        other => {
                            for_each_inst_input(other, |r| {
                                if r == rs.tok {
                                    tok_escapes = true;
                                }
                            });
                        }
                    }
                }
                for r in term_inputs(&obb.term) {
                    if r == rs.tok {
                        tok_escapes = true;
                    }
                }
            }

            let src_tracked = is_tracked(&func.vreg_types, rs.src);
            let src_borrowed = borrowed_vregs.contains(rs.src);
            let src_live_after = live_after_inst[rs.inst_idx].contains(rs.src);

            let live_at_use = if let Some(cont_bb) = rs.cont_bb {
                &live_in[cont_bb]
            } else {
                &live_after_inst[rs.inst_idx]
            };

            let mut fallback_dup_fields = Vec::new();
            let mut unused_rc_fields = Vec::new();
            for &(_, f_vreg) in &loaded_fields {
                if live_at_use.contains(f_vreg) {
                    fallback_dup_fields.push(f_vreg);
                } else {
                    unused_rc_fields.push(f_vreg);
                }
            }

            let missing_dup_bb = !fallback_dup_fields.is_empty() && rs.dup_bb.is_none();
            let unsafe_reuse = !src_tracked
                || src_borrowed
                || src_live_after
                || copy_from_loaded_src
                || field_touched_before_reuse
                || tok_escapes
                || missing_dup_bb;

            if unsafe_reuse {
                drop_reuse_to_remove.insert((rs.bb_idx, rs.inst_idx));
                if let (Some(e_idx), Some(cont_bb)) = (rs.eq_idx, rs.cont_bb) {
                    eq_to_remove.insert((rs.bb_idx, e_idx));
                    bypass_cond.insert(rs.bb_idx, cont_bb);
                }
                downgraded_tokens.insert(rs.tok);
            } else {
                func_sites.insert(
                    rs.tok,
                    ReuseSiteInfo {
                        drop_reuse_bb: rs.bb_idx,
                        drop_reuse_inst: rs.inst_idx,
                        scrut_reg: rs.src,
                        parent_scrut: load_field_from.get(&rs.src).copied(),
                        fallback_dup_fields,
                        unused_rc_fields,
                        guaranteed_unique: false,
                    },
                );
            }
        }

        // Re-populate dup_bbs of valid reuse sites with exact fallback_dup_fields.
        for rs in &raw_sites {
            if let (Some(dbb), Some(site)) = (rs.dup_bb, func_sites.get(&rs.tok)) {
                func.blocks[dbb].insts = site
                    .fallback_dup_fields
                    .iter()
                    .map(|&f| SsaInst::Dup { src: f })
                    .collect();
            }
        }

        // Apply downgrades (remove unsafe DropReuse, bypass its CondBr, rewrite AllocReuse -> AllocCon).
        if !downgraded_tokens.is_empty() {
            for (bi, bb) in func.blocks.iter_mut().enumerate() {
                let old = std::mem::take(&mut bb.insts);
                let mut new_insts = Vec::with_capacity(old.len());
                for (ii, inst) in old.into_iter().enumerate() {
                    if drop_reuse_to_remove.contains(&(bi, ii)) || eq_to_remove.contains(&(bi, ii))
                    {
                        continue;
                    }
                    match inst {
                        SsaInst::AllocReuse {
                            dst,
                            token,
                            tag,
                            fields,
                            ..
                        } if downgraded_tokens.contains(&token) => {
                            new_insts.push(SsaInst::AllocCon {
                                dst,
                                tag,
                                fields,
                                is_local: false,
                            });
                        }
                        other => new_insts.push(other),
                    }
                }
                bb.insts = new_insts;
                if let Some(&target) = bypass_cond.get(&bi) {
                    bb.term = SsaTerm::Br {
                        target,
                        args: Vec::new(),
                    };
                }
            }
        }

        if func_sites.is_empty() {
            continue;
        }

        // Forward dataflow uniqueness analysis (runs BEFORE insert_perceus_rc inserts any Dup!).
        if optimize {
            let (live_in_opt, live_out_opt) = compute_liveness_bitset(func);
            let mut preds: Vec<Vec<(BlockId, Vec<VReg>)>> = vec![Vec::new(); n];
            for bb in &func.blocks {
                match &bb.term {
                    SsaTerm::Br { target, args } => {
                        if *target < n {
                            preds[*target].push((bb.id, args.clone()));
                        }
                    }
                    SsaTerm::CondBr {
                        then_target,
                        then_args,
                        else_target,
                        else_args,
                        ..
                    } => {
                        if *then_target < n {
                            preds[*then_target].push((bb.id, then_args.clone()));
                        }
                        if *else_target < n {
                            preds[*else_target].push((bb.id, else_args.clone()));
                        }
                    }
                    _ => {}
                }
            }

            let mut unique_in: Vec<Option<BitSet>> = vec![None; n];
            let mut unique_out: Vec<Option<BitSet>> = vec![None; n];
            let mut entry_set = BitSet::with_bits(nbits);
            let entry_unique = summary
                .map(|s| &s.unique_params)
                .unwrap_or(&func.unique_params);
            for &idx in entry_unique {
                if let Some(&r) = func.params.get(idx)
                    && !immortal.contains(r)
                    && !borrowed_vregs.contains(r)
                {
                    entry_set.insert(r);
                }
            }
            unique_in[0] = Some(entry_set);

            let mut meet = BitSet::with_bits(nbits);
            let mut edge_set = BitSet::with_bits(nbits);
            let mut cur = BitSet::with_bits(nbits);
            let mut changed = true;
            while changed {
                changed = false;
                for bb_idx in 0..n {
                    if bb_idx > 0 {
                        let mut has_meet = false;
                        for (pred_id, args) in &preds[bb_idx] {
                            let Some(pred_out) = &unique_out[*pred_id] else {
                                continue;
                            };
                            edge_set.copy_from(pred_out);
                            let succ_live = &live_in_opt[bb_idx];
                            for (pi, &param) in func.blocks[bb_idx].params.iter().enumerate() {
                                edge_set.remove(param);
                                if let Some(&arg) = args.get(pi)
                                    && pred_out.contains(arg)
                                    && !borrowed_vregs.contains(arg)
                                    && !succ_live.contains(arg)
                                    && args.iter().filter(|&&a| a == arg).count() == 1
                                {
                                    edge_set.insert(param);
                                }
                            }
                            if !has_meet {
                                meet.copy_from(&edge_set);
                                has_meet = true;
                            } else {
                                meet.intersect_with(&edge_set);
                            }
                        }
                        if has_meet && unique_in[bb_idx].as_ref() != Some(&meet) {
                            match &mut unique_in[bb_idx] {
                                Some(slot) => slot.copy_from(&meet),
                                slot @ None => *slot = Some(meet.clone()),
                            }
                            changed = true;
                        }
                    }
                    let Some(in_set) = &unique_in[bb_idx] else {
                        continue;
                    };
                    let (_, live_after_bb) =
                        live_after_inst_bitset(&func.blocks[bb_idx], &live_out_opt[bb_idx], nbits);
                    cur.copy_from(in_set);
                    for (ii, inst) in func.blocks[bb_idx].insts.iter().enumerate() {
                        step_uniqueness_inst(
                            inst,
                            &mut cur,
                            &immortal,
                            &borrowed_vregs,
                            Some(&live_after_bb[ii]),
                        );
                    }
                    if unique_out[bb_idx].as_ref() != Some(&cur) {
                        match &mut unique_out[bb_idx] {
                            Some(slot) => slot.copy_from(&cur),
                            slot @ None => *slot = Some(cur.clone()),
                        }
                        changed = true;
                    }
                }
            }

            // Mark safe ReuseSiteInfo entries guaranteed_unique when static uniqueness holds
            // (never for LoadField-derived scrutinees without deep uniqueness proof).
            for bb_idx in 0..n {
                let Some(in_set) = &unique_in[bb_idx] else {
                    continue;
                };
                let bb = &func.blocks[bb_idx];
                let (_, live_after_bb) = live_after_inst_bitset(bb, &live_out_opt[bb_idx], nbits);
                cur.copy_from(in_set);
                for (ii, inst) in bb.insts.iter().enumerate() {
                    if let SsaInst::DropReuse { dst_token, src, .. } = inst
                        && cur.contains(*src)
                        && !live_after_bb[ii].contains(*src)
                        && let Some(site) = func_sites.get_mut(dst_token)
                        && site.parent_scrut.is_none()
                    {
                        site.guaranteed_unique = true;
                    }
                    step_uniqueness_inst(
                        inst,
                        &mut cur,
                        &immortal,
                        &borrowed_vregs,
                        Some(&live_after_bb[ii]),
                    );
                }
            }
        }

        plans.insert(func.name.clone(), func_sites);
    }

    plans
}

fn compute_idom_rpo(func: &SsaFunc) -> Vec<usize> {
    let n = func.blocks.len();
    if n == 0 {
        return Vec::new();
    }
    let mut visited = vec![false; n];
    let mut postorder = Vec::with_capacity(n);
    let mut stack: Vec<(usize, usize)> = vec![(0, 0)];
    let succs: Vec<Vec<usize>> = func
        .blocks
        .iter()
        .map(|bb| term_targets(&bb.term))
        .collect();
    visited[0] = true;
    while let Some((u, idx)) = stack.last_mut() {
        let u_val = *u;
        if *idx < succs[u_val].len() {
            let v = succs[u_val][*idx];
            *idx += 1;
            if v < n && !visited[v] {
                visited[v] = true;
                stack.push((v, 0));
            }
        } else {
            postorder.push(u_val);
            stack.pop();
        }
    }
    postorder.reverse();
    let rpo = postorder;
    let mut rpo_idx = vec![usize::MAX; n];
    for (pos, &b) in rpo.iter().enumerate() {
        rpo_idx[b] = pos;
    }

    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (u, u_succs) in succs.iter().enumerate() {
        if rpo_idx[u] == usize::MAX {
            continue;
        }
        for &v in u_succs {
            if v < n && rpo_idx[v] != usize::MAX {
                preds[v].push(u);
            }
        }
    }

    let mut idom = vec![usize::MAX; n];
    idom[0] = 0;

    let intersect = |mut b1: usize, mut b2: usize, idom: &[usize], rpo_idx: &[usize]| -> usize {
        while b1 != b2 {
            while rpo_idx[b1] > rpo_idx[b2] {
                b1 = idom[b1];
            }
            while rpo_idx[b2] > rpo_idx[b1] {
                b2 = idom[b2];
            }
        }
        b1
    };

    let mut changed = true;
    while changed {
        changed = false;
        for &b in &rpo {
            if b == 0 {
                continue;
            }
            let mut new_idom = usize::MAX;
            for &p in &preds[b] {
                if idom[p] != usize::MAX {
                    new_idom = if new_idom == usize::MAX {
                        p
                    } else {
                        intersect(p, new_idom, &idom, &rpo_idx)
                    };
                }
            }
            if new_idom != usize::MAX && idom[b] != new_idom {
                idom[b] = new_idom;
                changed = true;
            }
        }
    }
    idom
}

fn dominates(idom: &[usize], a: BlockId, mut b: BlockId) -> bool {
    if a >= idom.len() || b >= idom.len() || idom[a] == usize::MAX || idom[b] == usize::MAX {
        return false;
    }
    loop {
        if a == b {
            return true;
        }
        let parent = idom[b];
        if parent == b || parent == usize::MAX {
            return false;
        }
        b = parent;
    }
}

fn compute_escaped_vregs_into(
    func: &SsaFunc,
    func_index_by_name: &SymTable,
    non_escaping_params: &[BitSet],
    escaped_out: &mut BitSet,
) {
    escaped_out.clear();
    escaped_out.ensure_bits(func.num_vregs);
    let idom = compute_idom_rpo(func);

    // Seed escaping uses from terminators and non-propagating instructions.
    for bb in &func.blocks {
        match &bb.term {
            SsaTerm::Return { val } => {
                escaped_out.insert(*val);
            }
            SsaTerm::TailCall { args, .. } => {
                for &a in args {
                    escaped_out.insert(a);
                }
            }
            SsaTerm::TailApplyClosure { closure, args } => {
                escaped_out.insert(*closure);
                for &a in args {
                    escaped_out.insert(a);
                }
            }
            SsaTerm::Br { target, args } => {
                if dominates(&idom, *target, bb.id) {
                    for &a in args {
                        escaped_out.insert(a);
                    }
                }
            }
            SsaTerm::CondBr {
                then_target,
                then_args,
                else_target,
                else_args,
                ..
            } => {
                if dominates(&idom, *then_target, bb.id) {
                    for &a in then_args {
                        escaped_out.insert(a);
                    }
                }
                if dominates(&idom, *else_target, bb.id) {
                    for &a in else_args {
                        escaped_out.insert(a);
                    }
                }
            }
            SsaTerm::Trap => {}
        }

        for inst in &bb.insts {
            match inst {
                SsaInst::StoreField { val, .. } => {
                    escaped_out.insert(*val);
                }
                SsaInst::UnOp { op, arg, .. } if *op == PrimOp::RefNew => {
                    escaped_out.insert(*arg);
                }
                SsaInst::BinOp { op, lhs, rhs, .. } => match op {
                    PrimOp::RefSet | PrimOp::ArrayNew => {
                        escaped_out.insert(*rhs);
                    }
                    PrimOp::Append => {
                        escaped_out.insert(*lhs);
                        escaped_out.insert(*rhs);
                    }
                    _ => {}
                },
                SsaInst::TriOp { op, arg2, .. } if *op == PrimOp::ArraySet => {
                    escaped_out.insert(*arg2);
                }
                SsaInst::Call {
                    func: callee, args, ..
                } => {
                    let non_esc = func_index_by_name
                        .get(callee)
                        .and_then(|id| non_escaping_params.get(id.0 as usize));
                    for (idx, &a) in args.iter().enumerate() {
                        if !non_esc.is_some_and(|s| s.contains(idx)) {
                            escaped_out.insert(a);
                        }
                    }
                }
                SsaInst::ApplyClosure { closure, args, .. }
                | SsaInst::ApplyClosureStep { closure, args, .. } => {
                    escaped_out.insert(*closure);
                    for &a in args {
                        escaped_out.insert(a);
                    }
                }
                SsaInst::ApplyBounce { bounce, .. } => {
                    escaped_out.insert(*bounce);
                }
                SsaInst::Builtin { args, .. } | SsaInst::HostCall { args, .. } => {
                    for &a in args {
                        escaped_out.insert(a);
                    }
                }
                SsaInst::ExcThrow { val } => {
                    escaped_out.insert(*val);
                }
                SsaInst::MakeImmortal { obj } => {
                    escaped_out.insert(*obj);
                }
                SsaInst::DropReuse { src, .. } => {
                    escaped_out.insert(*src);
                }
                _ => {}
            }
        }
    }

    // Propagate escape backwards through constructors, closures, copies, forces, selects, and block args.
    let mut changed = true;
    while changed {
        changed = false;
        for bb in &func.blocks {
            match &bb.term {
                SsaTerm::Br { target, args } => {
                    if let Some(t_bb) = func.blocks.get(*target) {
                        for (pi, &p) in t_bb.params.iter().enumerate() {
                            if escaped_out.contains(p)
                                && let Some(&a) = args.get(pi)
                                && escaped_out.insert(a)
                            {
                                changed = true;
                            }
                        }
                    }
                }
                SsaTerm::CondBr {
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                    ..
                } => {
                    for (target, args) in [(then_target, then_args), (else_target, else_args)] {
                        if let Some(t_bb) = func.blocks.get(*target) {
                            for (pi, &p) in t_bb.params.iter().enumerate() {
                                if escaped_out.contains(p)
                                    && let Some(&a) = args.get(pi)
                                    && escaped_out.insert(a)
                                {
                                    changed = true;
                                }
                            }
                        }
                    }
                }
                _ => {}
            }

            for inst in &bb.insts {
                match inst {
                    SsaInst::AllocCon { dst, fields, .. }
                    | SsaInst::AllocReuse { dst, fields, .. } => {
                        if escaped_out.contains(*dst) {
                            for &f in fields {
                                if escaped_out.insert(f) {
                                    changed = true;
                                }
                            }
                        }
                    }
                    SsaInst::MakeClosure { dst, captures, .. }
                    | SsaInst::MakeBounceClosure { dst, captures, .. }
                    | SsaInst::AllocThunk { dst, captures, .. } => {
                        if escaped_out.contains(*dst) {
                            for &c in captures {
                                if escaped_out.insert(c) {
                                    changed = true;
                                }
                            }
                        }
                    }
                    SsaInst::Copy { dst, src } | SsaInst::Force { dst, src } => {
                        if escaped_out.contains(*dst) && escaped_out.insert(*src) {
                            changed = true;
                        }
                    }
                    SsaInst::LoadField { dst, src, .. }
                        if func
                            .vreg_types
                            .get(*dst)
                            .is_none_or(|t| t.may_be_heap_ptr()) =>
                    {
                        if escaped_out.contains(*dst) && escaped_out.insert(*src) {
                            changed = true;
                        }
                    }
                    SsaInst::Select {
                        dst,
                        then_val,
                        else_val,
                        ..
                    } if escaped_out.contains(*dst) => {
                        if escaped_out.insert(*then_val) {
                            changed = true;
                        }
                        if escaped_out.insert(*else_val) {
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Conservative inter-procedural non-escape summary + intra-procedural stack/local `AllocCon` (ADR 0092).
pub fn analyze_local_allocs(program: &mut SsaProgram, stats: &mut OptimizationStats) {
    let mut func_index_by_name = SymTable::with_capacity(program.funcs.len());
    let mut non_escaping_params: Vec<BitSet> = Vec::with_capacity(program.funcs.len());
    for f in &program.funcs {
        let id = func_index_by_name.intern(&f.name).0 as usize;
        if id == non_escaping_params.len() {
            let mut bs = BitSet::with_bits(f.params.len());
            for idx in 0..f.params.len() {
                bs.insert(idx);
            }
            non_escaping_params.push(bs);
        } else {
            let bs = &mut non_escaping_params[id];
            bs.clear();
            bs.ensure_bits(f.params.len());
            for idx in 0..f.params.len() {
                bs.insert(idx);
            }
        }
    }

    let mut escaped = BitSet::new();
    loop {
        let mut shrunk = false;
        for func in &program.funcs {
            compute_escaped_vregs_into(
                func,
                &func_index_by_name,
                &non_escaping_params,
                &mut escaped,
            );
            if let Some(id) = func_index_by_name.get(&func.name)
                && let Some(set) = non_escaping_params.get_mut(id.0 as usize)
            {
                for (idx, &p) in func.params.iter().enumerate() {
                    if set.contains(idx) && escaped.contains(p) {
                        set.remove(idx);
                        shrunk = true;
                    }
                }
            }
        }
        if !shrunk {
            break;
        }
    }

    let mut local_regs = BitSet::new();
    for func in &mut program.funcs {
        compute_escaped_vregs_into(
            func,
            &func_index_by_name,
            &non_escaping_params,
            &mut escaped,
        );

        let immortal = collect_immortal_vregs(func);
        let borrowed_vregs: BTreeSet<VReg> = func
            .borrowed_params
            .iter()
            .filter_map(|&pi| func.params.get(pi).copied())
            .collect();
        let vreg_types = &func.vreg_types;
        let mut local_con_owned_fields: BTreeMap<VReg, Vec<VReg>> = BTreeMap::new();
        local_regs.clear();
        local_regs.ensure_bits(func.num_vregs);
        for bb in &mut func.blocks {
            for inst in &mut bb.insts {
                if let SsaInst::AllocCon {
                    dst,
                    fields,
                    is_local,
                    ..
                } = inst
                    && !escaped.contains(*dst)
                {
                    *is_local = true;
                    local_regs.insert(*dst);
                    stats.local_allocs += 1;
                    let owned_fields: Vec<VReg> = fields
                        .iter()
                        .copied()
                        .filter(|f| {
                            matches!(
                                vreg_types.get(*f).copied(),
                                Some(ValType::HeapPtr | ValType::Bytes | ValType::HostOpaque)
                            ) && !borrowed_vregs.contains(f)
                                && !immortal.contains(f)
                        })
                        .collect();
                    if !owned_fields.is_empty() {
                        local_con_owned_fields.insert(*dst, owned_fields);
                    }
                }
            }
        }
        if !local_regs.is_empty() {
            // Propagate local_regs through Copy so Dup/Drop on copies are also omitted.
            let mut cp_changed = true;
            while cp_changed {
                cp_changed = false;
                for bb in &func.blocks {
                    for inst in &bb.insts {
                        match inst {
                            SsaInst::Copy { dst, src }
                                if local_regs.contains(*src) && local_regs.insert(*dst) =>
                            {
                                if let Some(fs) = local_con_owned_fields.get(src).cloned() {
                                    local_con_owned_fields.insert(*dst, fs);
                                }
                                cp_changed = true;
                            }
                            SsaInst::LoadField { dst, src, .. }
                                if local_regs.contains(*src)
                                    && !escaped.contains(*dst)
                                    && local_regs.insert(*dst) =>
                            {
                                cp_changed = true;
                            }
                            _ => {}
                        }
                    }
                }
            }
            for bb in &mut func.blocks {
                let mut new_insts = Vec::with_capacity(bb.insts.len());
                for inst in bb.insts.drain(..) {
                    match &inst {
                        SsaInst::Dup { src } if local_regs.contains(*src) => {}
                        SsaInst::Drop { src } if local_regs.contains(*src) => {
                            if let Some(fields) = local_con_owned_fields.get(src) {
                                for &f in fields {
                                    new_insts.push(SsaInst::Drop { src: f });
                                }
                            }
                        }
                        _ => new_insts.push(inst),
                    }
                }
                bb.insts = new_insts;
            }
        }
    }
}

/// Vectorizes pure single-header `bb0 -> bb1 -> body -> bb1` array/bytes loops (ADR 0098).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IvDirection {
    UpByOne,   // iv_next = iv + 1
    DownByOne, // iv_next = iv - 1
}

#[derive(Debug, Clone)]
struct ScalarLoopPlan {
    iv_param_idx: usize,
    iv_dir: IvDirection,
    trip_count_vreg: VReg,
    uses_iv_in_reduction: bool,
}

pub fn vectorize_loops_ssa(func: &mut SsaFunc, width: SimdWidth, _stats: &mut OptimizationStats) {
    if func.blocks.len() < 3 || func.ret_type == ValType::SmallInt {
        return;
    }
    if func.vreg_types.contains(&ValType::SmallInt) {
        return;
    }
    let SsaTerm::Br {
        target: 1,
        args: entry_args,
    } = func.blocks[0].term.clone()
    else {
        return;
    };
    let hdr_params = func.blocks[1].params.clone();
    if entry_args.len() != hdr_params.len() || hdr_params.is_empty() {
        return;
    }
    let SsaTerm::CondBr {
        cond,
        then_target,
        then_args,
        else_target,
        else_args,
    } = func.blocks[1].term.clone()
    else {
        return;
    };
    if !then_args.is_empty() || !else_args.is_empty() {
        return;
    }
    let (body_bb, exit_bb, continue_on_then) = if then_target > 1
        && then_target < func.blocks.len()
        && matches!(func.blocks[then_target].term, SsaTerm::Br { target: 1, .. })
    {
        (then_target, else_target, true)
    } else if else_target > 1
        && else_target < func.blocks.len()
        && matches!(func.blocks[else_target].term, SsaTerm::Br { target: 1, .. })
    {
        (else_target, then_target, false)
    } else {
        return;
    };
    if body_bb == exit_bb {
        return;
    }
    let SsaTerm::Br {
        target: 1,
        args: back_args,
    } = func.blocks[body_bb].term.clone()
    else {
        return;
    };
    if back_args.len() != hdr_params.len() {
        return;
    }
    // Ensure single backedge to bb1.
    for (idx, bb) in func.blocks.iter().enumerate().skip(1) {
        if idx != body_bb && term_targets(&bb.term).contains(&1) {
            return;
        }
    }

    // Collect constants defined in bb0, bb1, body_bb.
    let mut const_ints: BTreeMap<VReg, i64> = BTreeMap::new();
    for bb_idx in [0, 1, body_bb] {
        for inst in &func.blocks[bb_idx].insts {
            if let SsaInst::ConstInt { dst, val } = inst {
                const_ints.insert(*dst, *val);
            }
        }
    }

    // Identify induction condition in bb1:
    // - UpByOne: `iv < limit` (continue_on_then == true)
    // - DownByOne: `iv == 0` (continue_on_then == false) or `iv > 0` (continue_on_then == true)
    let Some((iv, limit, iv_dir)) = func.blocks[1].insts.iter().rev().find_map(|inst| {
        if let SsaInst::BinOp { dst, op, lhs, rhs } = inst
            && *dst == cond
        {
            match (op, continue_on_then) {
                (PrimOp::Lt, true) if hdr_params.contains(lhs) => {
                    Some((*lhs, *rhs, IvDirection::UpByOne))
                }
                (PrimOp::Eq, false) => {
                    if hdr_params.contains(lhs) && const_ints.get(rhs) == Some(&0) {
                        Some((*lhs, *rhs, IvDirection::DownByOne))
                    } else if hdr_params.contains(rhs) && const_ints.get(lhs) == Some(&0) {
                        Some((*rhs, *lhs, IvDirection::DownByOne))
                    } else {
                        None
                    }
                }
                (PrimOp::Gt, true)
                    if hdr_params.contains(lhs) && const_ints.get(rhs) == Some(&0) =>
                {
                    Some((*lhs, *rhs, IvDirection::DownByOne))
                }
                _ => None,
            }
        } else {
            None
        }
    }) else {
        return;
    };

    // Check loop-carried parameters: invariant, induction variable (+1 / -1), or reduction.
    let mut iv_idx = None;
    let mut is_inv_param = vec![false; hdr_params.len()];
    let mut red_params: Vec<(usize, SimdReduceKind, PrimOp, VReg)> = Vec::new();
    let mut iv_next_vreg = None;

    for (i, &hp) in hdr_params.iter().enumerate() {
        let ba = back_args[i];
        if ba == hp {
            is_inv_param[i] = true;
            continue;
        }
        if hp == iv {
            let found_step = func.blocks[body_bb].insts.iter().find_map(|inst| {
                if let SsaInst::BinOp { dst, op, lhs, rhs } = inst
                    && *dst == ba
                {
                    match (iv_dir, op) {
                        (IvDirection::UpByOne, PrimOp::Add) => {
                            if *lhs == iv && const_ints.get(rhs) == Some(&1) {
                                return Some(*dst);
                            }
                            if *rhs == iv && const_ints.get(lhs) == Some(&1) {
                                return Some(*dst);
                            }
                        }
                        (IvDirection::DownByOne, PrimOp::Sub)
                            if *lhs == iv && const_ints.get(rhs) == Some(&1) =>
                        {
                            return Some(*dst);
                        }
                        _ => {}
                    }
                }
                None
            });
            if let Some(next_v) = found_step {
                iv_idx = Some(i);
                iv_next_vreg = Some(next_v);
                continue;
            }
            return;
        }
        // Check reduction accumulator: acc_next = op(acc, val) or op(val, acc).
        let found_red = func.blocks[body_bb].insts.iter().find_map(|inst| {
            if let SsaInst::BinOp { dst, op, lhs, rhs } = inst
                && *dst == ba
            {
                let rk = match op {
                    PrimOp::Add => SimdReduceKind::Add,
                    PrimOp::BitAnd => SimdReduceKind::BitAnd,
                    PrimOp::BitOr => SimdReduceKind::BitOr,
                    PrimOp::BitXor => SimdReduceKind::BitXor,
                    _ => return None,
                };
                if *lhs == hp && *rhs != hp {
                    return Some((rk, *op, *rhs));
                }
                if *rhs == hp && *lhs != hp {
                    return Some((rk, *op, *lhs));
                }
            }
            None
        });
        if let Some((rk, pop, rhs_val)) = found_red {
            red_params.push((i, rk, pop, rhs_val));
        } else {
            return;
        }
    }

    let (Some(iv_idx), Some(iv_next_vreg)) = (iv_idx, iv_next_vreg) else {
        return;
    };

    // Check `limit` is loop-invariant (or constant 0 for DownByOne).
    let mut inv_vregs: BTreeSet<VReg> = BTreeSet::new();
    for &p in &func.params {
        inv_vregs.insert(p);
    }
    for inst in &func.blocks[0].insts {
        if let Some(d) = inst_dst(inst) {
            inv_vregs.insert(d);
        }
    }
    for (i, &hp) in hdr_params.iter().enumerate() {
        if is_inv_param[i] {
            inv_vregs.insert(hp);
        }
    }
    if iv_dir == IvDirection::UpByOne && !inv_vregs.contains(&limit) {
        return;
    }

    // Check all instructions in bb1 and body_bb are safe and determine element type.
    let mut has_mem_op = false;
    let mut uses_iv_in_reduction = false;
    let mut read_arrays: Vec<(VReg, bool)> = Vec::new(); // (arr, is_bytes)
    let mut write_arrays: Vec<(VReg, bool)> = Vec::new();
    let mut elem_kind: Option<SimdElem> = None;

    for bb_idx in [1, body_bb] {
        for inst in &func.blocks[bb_idx].insts {
            match inst {
                SsaInst::ConstInt { .. }
                | SsaInst::ConstBool { .. }
                | SsaInst::Copy { .. }
                | SsaInst::Dup { .. }
                | SsaInst::Drop { .. } => {}
                SsaInst::BinOp { op, lhs, rhs, .. } => match op {
                    PrimOp::ArrayGet | PrimOp::BytesGet => {
                        if iv_dir != IvDirection::UpByOne || !inv_vregs.contains(lhs) || *rhs != iv
                        {
                            return;
                        }
                        let is_bytes = *op == PrimOp::BytesGet;
                        let e = if is_bytes {
                            SimdElem::I8
                        } else {
                            SimdElem::I64
                        };
                        if let Some(prev) = elem_kind
                            && prev != e
                        {
                            return;
                        }
                        elem_kind = Some(e);
                        has_mem_op = true;
                        read_arrays.push((*lhs, is_bytes));
                    }
                    PrimOp::Add
                    | PrimOp::Sub
                    | PrimOp::Mul
                    | PrimOp::BitAnd
                    | PrimOp::BitOr
                    | PrimOp::BitXor => {
                        if elem_kind == Some(SimdElem::F64) {
                            return;
                        }
                        if bb_idx == body_bb
                            && inst_dst(inst) != Some(iv_next_vreg)
                            && (*lhs == iv || *rhs == iv)
                        {
                            uses_iv_in_reduction = true;
                        }
                    }
                    PrimOp::Lt | PrimOp::Eq | PrimOp::Gt if bb_idx == 1 => {}
                    _ => return,
                },
                SsaInst::TriOp { op, arg0, arg1, .. }
                    if matches!(op, PrimOp::ArraySet | PrimOp::BytesSet) =>
                {
                    if iv_dir != IvDirection::UpByOne || !inv_vregs.contains(arg0) || *arg1 != iv {
                        return;
                    }
                    let is_bytes = *op == PrimOp::BytesSet;
                    let e = if is_bytes {
                        SimdElem::I8
                    } else {
                        SimdElem::I64
                    };
                    if let Some(prev) = elem_kind
                        && prev != e
                    {
                        return;
                    }
                    elem_kind = Some(e);
                    has_mem_op = true;
                    write_arrays.push((*arg0, is_bytes));
                }
                _ => return,
            }
        }
    }

    if has_mem_op && uses_iv_in_reduction {
        return;
    }
    if !has_mem_op && red_params.is_empty() {
        return;
    }
    let elem = elem_kind.unwrap_or(SimdElem::I64);
    let lanes: i64 = match (width, elem) {
        (SimdWidth::W128, SimdElem::I64 | SimdElem::F64) => 2,
        (SimdWidth::W128, SimdElem::I32) => 4,
        (SimdWidth::W128, SimdElem::I8) => 16,
        (SimdWidth::W256, SimdElem::I64 | SimdElem::F64) => 4,
        (SimdWidth::W256, SimdElem::I32) => 8,
        (SimdWidth::W256, SimdElem::I8) => 32,
    };

    // Ensure reduction accumulators are only used in their own update and not read/written elsewhere.
    let red_dsts: BTreeSet<VReg> = red_params.iter().map(|&(idx, ..)| back_args[idx]).collect();
    let red_hp_set: BTreeSet<VReg> = red_params
        .iter()
        .map(|&(idx, ..)| hdr_params[idx])
        .collect();
    for inst in &func.blocks[1].insts {
        let mut uses_red = false;
        for_each_inst_input(inst, |u| {
            if red_hp_set.contains(&u) {
                uses_red = true;
            }
        });
        if uses_red {
            return;
        }
    }
    for inst in &func.blocks[body_bb].insts {
        let is_red_update = inst_dst(inst).is_some_and(|d| red_dsts.contains(&d));
        if !is_red_update {
            let mut uses_red = false;
            for_each_inst_input(inst, |u| {
                if red_hp_set.contains(&u) {
                    uses_red = true;
                }
            });
            if uses_red {
                return;
            }
        }
    }

    // Allocate helper for fresh VRegs.
    let mut next_vreg = func.num_vregs;
    let mut fresh = || {
        let v = next_vreg;
        next_vreg += 1;
        v
    };

    // 1. Preheader (bb0): bounds checks + non-overlap checks.
    let mut cond_regs: Vec<VReg> = Vec::new();
    let zero_v = fresh();
    func.blocks[0].insts.push(SsaInst::ConstInt {
        dst: zero_v,
        val: 0,
    });
    let iv_nonneg = fresh();
    func.blocks[0].insts.push(SsaInst::BinOp {
        dst: iv_nonneg,
        op: PrimOp::Ge,
        lhs: entry_args[iv_idx],
        rhs: zero_v,
    });
    cond_regs.push(iv_nonneg);

    let mut seen_arrs: BTreeSet<(VReg, bool)> = BTreeSet::new();
    for &(arr, is_bytes) in read_arrays.iter().chain(write_arrays.iter()) {
        if !seen_arrs.insert((arr, is_bytes)) {
            continue;
        }
        let len_v = fresh();
        func.blocks[0].insts.push(SsaInst::UnOp {
            dst: len_v,
            op: if is_bytes {
                PrimOp::BytesLen
            } else {
                PrimOp::ArrayLen
            },
            arg: arr,
        });
        let ok_v = fresh();
        func.blocks[0].insts.push(SsaInst::BinOp {
            dst: ok_v,
            op: PrimOp::Le,
            lhs: limit,
            rhs: len_v,
        });
        cond_regs.push(ok_v);
    }

    for &(w_arr, _) in &write_arrays {
        for &(r_arr, _) in &read_arrays {
            let ne_v = fresh();
            func.blocks[0].insts.push(SsaInst::BinOp {
                dst: ne_v,
                op: PrimOp::Ne,
                lhs: w_arr,
                rhs: r_arr,
            });
            cond_regs.push(ne_v);
        }
    }

    let vec_limit = if let Some(pos) = hdr_params.iter().position(|&h| h == limit) {
        entry_args[pos]
    } else {
        limit
    };
    let scalar_plan = if !has_mem_op {
        let trip_count_vreg = match iv_dir {
            IvDirection::UpByOne => {
                let tc = fresh();
                func.blocks[0].insts.push(SsaInst::BinOp {
                    dst: tc,
                    op: PrimOp::Sub,
                    lhs: vec_limit,
                    rhs: entry_args[iv_idx],
                });
                tc
            }
            IvDirection::DownByOne => entry_args[iv_idx],
        };
        let lanes_c = fresh();
        func.blocks[0].insts.push(SsaInst::ConstInt {
            dst: lanes_c,
            val: lanes,
        });
        let enough_iters = fresh();
        func.blocks[0].insts.push(SsaInst::BinOp {
            dst: enough_iters,
            op: PrimOp::Ge,
            lhs: trip_count_vreg,
            rhs: lanes_c,
        });
        cond_regs.push(enough_iters);
        Some(ScalarLoopPlan {
            iv_param_idx: iv_idx,
            iv_dir,
            trip_count_vreg,
            uses_iv_in_reduction,
        })
    } else {
        None
    };
    let _ = scalar_plan.as_ref().map(|p| {
        (
            p.iv_param_idx,
            p.iv_dir,
            p.trip_count_vreg,
            p.uses_iv_in_reduction,
        )
    });

    let mut can_vec = cond_regs[0];
    for &c in &cond_regs[1..] {
        let combined = fresh();
        func.blocks[0].insts.push(SsaInst::BinOp {
            dst: combined,
            op: PrimOp::BitAnd,
            lhs: can_vec,
            rhs: c,
        });
        can_vec = combined;
    }

    let bb_vec_pre_id = func.blocks.len();
    let bb_vec_hdr_id = bb_vec_pre_id + 1;
    let bb_vec_body_id = bb_vec_pre_id + 2;
    let bb_vec_exit_id = bb_vec_pre_id + 3;

    // Update bb0 terminator: if can_vec -> bb_vec_pre else -> bb1 (scalar fallback).
    func.blocks[0].term = SsaTerm::CondBr {
        cond: can_vec,
        then_target: bb_vec_pre_id,
        then_args: Vec::new(),
        else_target: 1,
        else_args: entry_args.clone(),
    };

    // 2. bb_vec_pre: initialize vector reduction accumulators (and vec_iv if used in reduction).
    let mut pre_insts = Vec::new();
    let mut vec_acc_inits = Vec::new();
    for &(_, rk, _, _) in &red_params {
        let id_scalar = fresh();
        pre_insts.push(SsaInst::ConstInt {
            dst: id_scalar,
            val: match rk {
                SimdReduceKind::BitAnd => -1,
                _ => 0,
            },
        });
        let vec_init = fresh();
        pre_insts.push(SsaInst::SimdSplat {
            dst: vec_init,
            width,
            elem,
            scalar: id_scalar,
        });
        vec_acc_inits.push(vec_init);
    }
    let mut pre_args = vec![entry_args[iv_idx]];
    pre_args.extend(vec_acc_inits);
    if uses_iv_in_reduction {
        let splat_iv0 = fresh();
        pre_insts.push(SsaInst::SimdSplat {
            dst: splat_iv0,
            width,
            elem,
            scalar: entry_args[iv_idx],
        });
        let iota = fresh();
        pre_insts.push(SsaInst::SimdIota {
            dst: iota,
            width,
            elem,
        });
        let vec_iv_init = fresh();
        pre_insts.push(SsaInst::SimdBinOp {
            dst: vec_iv_init,
            width,
            elem,
            op: match iv_dir {
                IvDirection::UpByOne => SimdBinOpKind::Add,
                IvDirection::DownByOne => SimdBinOpKind::Sub,
            },
            lhs: splat_iv0,
            rhs: iota,
        });
        pre_args.push(vec_iv_init);
    }
    let bb_vec_pre = SsaBlock {
        id: bb_vec_pre_id,
        params: Vec::new(),
        insts: pre_insts,
        term: SsaTerm::Br {
            target: bb_vec_hdr_id,
            args: pre_args,
        },
    };

    // 3. bb_vec_hdr(iv_vec, vec_acc..., [vec_iv]): check remaining >= W.
    let iv_vec = fresh();
    let mut hdr_vec_params = vec![iv_vec];
    let mut vec_acc_params = Vec::new();
    for _ in &red_params {
        let vp = fresh();
        hdr_vec_params.push(vp);
        vec_acc_params.push(vp);
    }
    let vec_iv_param = if uses_iv_in_reduction {
        let viv = fresh();
        hdr_vec_params.push(viv);
        Some(viv)
    } else {
        None
    };
    let w_const = fresh();
    let iv_step = fresh();
    let has_vec = fresh();
    let (hdr_insts, iv_next_hdr) = match iv_dir {
        IvDirection::UpByOne => (
            vec![
                SsaInst::ConstInt {
                    dst: w_const,
                    val: lanes,
                },
                SsaInst::BinOp {
                    dst: iv_step,
                    op: PrimOp::Add,
                    lhs: iv_vec,
                    rhs: w_const,
                },
                SsaInst::BinOp {
                    dst: has_vec,
                    op: PrimOp::Le,
                    lhs: iv_step,
                    rhs: vec_limit,
                },
            ],
            iv_step,
        ),
        IvDirection::DownByOne => (
            vec![
                SsaInst::ConstInt {
                    dst: w_const,
                    val: lanes,
                },
                SsaInst::BinOp {
                    dst: iv_step,
                    op: PrimOp::Sub,
                    lhs: iv_vec,
                    rhs: w_const,
                },
                SsaInst::BinOp {
                    dst: has_vec,
                    op: PrimOp::Ge,
                    lhs: iv_vec,
                    rhs: w_const,
                },
            ],
            iv_step,
        ),
    };
    let bb_vec_hdr = SsaBlock {
        id: bb_vec_hdr_id,
        params: hdr_vec_params,
        insts: hdr_insts,
        term: SsaTerm::CondBr {
            cond: has_vec,
            then_target: bb_vec_body_id,
            then_args: Vec::new(),
            else_target: bb_vec_exit_id,
            else_args: Vec::new(),
        },
    };

    // 4. bb_vec_body: vectorize instructions of body_bb.
    // Map scalar vregs to vector vregs inside bb_vec_body.
    let mut vec_insts = Vec::new();
    let mut s2v: BTreeMap<VReg, VReg> = BTreeMap::new();
    let mut inv_scalar_map: BTreeMap<VReg, VReg> = BTreeMap::new();
    for (i, &hp) in hdr_params.iter().enumerate() {
        if is_inv_param[i] {
            inv_scalar_map.insert(hp, entry_args[i]);
        }
    }
    for (ri, &(param_idx, _, _, _)) in red_params.iter().enumerate() {
        s2v.insert(hdr_params[param_idx], vec_acc_params[ri]);
    }
    if let Some(viv) = vec_iv_param {
        s2v.insert(iv, viv);
    }

    let get_or_splat = |v: VReg,
                        s2v: &mut BTreeMap<VReg, VReg>,
                        vec_insts: &mut Vec<SsaInst>,
                        fresh: &mut dyn FnMut() -> VReg|
     -> VReg {
        if let Some(&vv) = s2v.get(&v) {
            return vv;
        }
        let sv = inv_scalar_map.get(&v).copied().unwrap_or(v);
        let vv = fresh();
        vec_insts.push(SsaInst::SimdSplat {
            dst: vv,
            width,
            elem,
            scalar: sv,
        });
        s2v.insert(v, vv);
        vv
    };

    let body_insts = func.blocks[body_bb].insts.clone();
    for inst in &body_insts {
        match inst {
            SsaInst::ConstInt { dst, val } => {
                let sc = fresh();
                vec_insts.push(SsaInst::ConstInt { dst: sc, val: *val });
                let vv = fresh();
                vec_insts.push(SsaInst::SimdSplat {
                    dst: vv,
                    width,
                    elem,
                    scalar: sc,
                });
                s2v.insert(*dst, vv);
            }
            SsaInst::Copy { dst, src } => {
                let vv = get_or_splat(*src, &mut s2v, &mut vec_insts, &mut fresh);
                s2v.insert(*dst, vv);
            }
            SsaInst::Dup { .. } | SsaInst::Drop { .. } => {}
            SsaInst::BinOp { dst, op, lhs, rhs } => {
                if *dst == iv_next_vreg {
                    continue;
                }
                match op {
                    PrimOp::ArrayGet | PrimOp::BytesGet => {
                        let base = inv_scalar_map.get(lhs).copied().unwrap_or(*lhs);
                        let vv = fresh();
                        vec_insts.push(SsaInst::SimdLoad {
                            dst: vv,
                            width,
                            elem,
                            base_ptr: base,
                            index: iv_vec,
                            header_bytes: 16,
                        });
                        s2v.insert(*dst, vv);
                    }
                    PrimOp::Add
                    | PrimOp::Sub
                    | PrimOp::Mul
                    | PrimOp::BitAnd
                    | PrimOp::BitOr
                    | PrimOp::BitXor => {
                        let vl = get_or_splat(*lhs, &mut s2v, &mut vec_insts, &mut fresh);
                        let vr = get_or_splat(*rhs, &mut s2v, &mut vec_insts, &mut fresh);
                        let sop = match op {
                            PrimOp::Add => SimdBinOpKind::Add,
                            PrimOp::Sub => SimdBinOpKind::Sub,
                            PrimOp::Mul => SimdBinOpKind::Mul,
                            PrimOp::BitAnd => SimdBinOpKind::BitAnd,
                            PrimOp::BitOr => SimdBinOpKind::BitOr,
                            PrimOp::BitXor => SimdBinOpKind::BitXor,
                            _ => unreachable!(),
                        };
                        let vv = fresh();
                        vec_insts.push(SsaInst::SimdBinOp {
                            dst: vv,
                            width,
                            elem,
                            op: sop,
                            lhs: vl,
                            rhs: vr,
                        });
                        s2v.insert(*dst, vv);
                    }
                    _ => {}
                }
            }
            SsaInst::TriOp {
                op: PrimOp::ArraySet | PrimOp::BytesSet,
                arg0,
                arg2,
                ..
            } => {
                let base = inv_scalar_map.get(arg0).copied().unwrap_or(*arg0);
                let vv = get_or_splat(*arg2, &mut s2v, &mut vec_insts, &mut fresh);
                vec_insts.push(SsaInst::SimdStore {
                    width,
                    elem,
                    base_ptr: base,
                    index: iv_vec,
                    header_bytes: 16,
                    val: vv,
                });
            }
            _ => {}
        }
    }

    let mut back_vec_args = vec![iv_next_hdr];
    for &(param_idx, ..) in &red_params {
        let next_v = s2v
            .get(&back_args[param_idx])
            .copied()
            .unwrap_or(vec_acc_params[0]);
        back_vec_args.push(next_v);
    }
    if let Some(viv) = vec_iv_param {
        let w_splat = fresh();
        vec_insts.push(SsaInst::SimdSplat {
            dst: w_splat,
            width,
            elem,
            scalar: w_const,
        });
        let vec_iv_next = fresh();
        vec_insts.push(SsaInst::SimdBinOp {
            dst: vec_iv_next,
            width,
            elem,
            op: match iv_dir {
                IvDirection::UpByOne => SimdBinOpKind::Add,
                IvDirection::DownByOne => SimdBinOpKind::Sub,
            },
            lhs: viv,
            rhs: w_splat,
        });
        back_vec_args.push(vec_iv_next);
    }
    let bb_vec_body = SsaBlock {
        id: bb_vec_body_id,
        params: Vec::new(),
        insts: vec_insts,
        term: SsaTerm::Br {
            target: bb_vec_hdr_id,
            args: back_vec_args,
        },
    };

    // 5. bb_vec_exit: reduce vector accumulators and branch to scalar epilogue (bb1).
    let mut exit_insts = Vec::new();
    let mut epilogue_args = entry_args.clone();
    epilogue_args[iv_idx] = iv_vec;
    for (ri, &(param_idx, rk, pop, _)) in red_params.iter().enumerate() {
        let reduced = fresh();
        exit_insts.push(SsaInst::SimdReduce {
            dst: reduced,
            width,
            elem,
            op: rk,
            vec: vec_acc_params[ri],
        });
        let merged = fresh();
        exit_insts.push(SsaInst::BinOp {
            dst: merged,
            op: pop,
            lhs: entry_args[param_idx],
            rhs: reduced,
        });
        epilogue_args[param_idx] = merged;
    }
    let bb_vec_exit = SsaBlock {
        id: bb_vec_exit_id,
        params: Vec::new(),
        insts: exit_insts,
        term: SsaTerm::Br {
            target: 1,
            args: epilogue_args,
        },
    };

    func.blocks.push(bb_vec_pre);
    func.blocks.push(bb_vec_hdr);
    func.blocks.push(bb_vec_body);
    func.blocks.push(bb_vec_exit);
    func.num_vregs = next_vreg;
}

/// Returns `true` if `program` contains any mutable reference, array, or byte-array ops.
#[must_use]
pub fn program_has_mut_ops(program: &SsaProgram) -> bool {
    program.funcs.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.insts.iter().any(|i| {
                matches!(
                    i,
                    SsaInst::UnOp {
                        op: PrimOp::RefNew
                            | PrimOp::RefGet
                            | PrimOp::ArrayLen
                            | PrimOp::BytesNew
                            | PrimOp::BytesLen,
                        ..
                    } | SsaInst::BinOp {
                        op: PrimOp::RefSet
                            | PrimOp::ArrayNew
                            | PrimOp::ArrayGet
                            | PrimOp::BytesGet
                            | PrimOp::BytesGetU32,
                        ..
                    } | SsaInst::TriOp {
                        op: PrimOp::ArraySet | PrimOp::BytesSet | PrimOp::BytesSetU32,
                        ..
                    } | SsaInst::BytesCopy { .. }
                        | SsaInst::BytesFill { .. }
                )
            })
        })
    })
}

/// Returns `true` if `program` contains any exception instructions.
#[must_use]
pub fn program_has_exceptions(program: &SsaProgram) -> bool {
    program.funcs.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.insts.iter().any(|i| {
                matches!(
                    i,
                    SsaInst::ExcThrow { .. } | SsaInst::ExcCheck { .. } | SsaInst::ExcTake { .. }
                )
            })
        })
    })
}

#[cfg(test)]
mod adr0105_tests {
    use super::*;

    fn collect_inputs(inst: &SsaInst) -> Vec<VReg> {
        let mut out = Vec::new();
        for_each_inst_input(inst, |r| out.push(r));
        out
    }

    #[test]
    fn adr0105_i2_for_each_inst_input_matches_legacy_order() {
        assert_eq!(
            collect_inputs(&SsaInst::ConstInt { dst: 0, val: 42 }),
            Vec::<VReg>::new()
        );
        assert_eq!(
            collect_inputs(&SsaInst::UnOp {
                dst: 1,
                op: PrimOp::Neg,
                arg: 7,
            }),
            vec![7]
        );
        assert_eq!(
            collect_inputs(&SsaInst::BinOp {
                dst: 2,
                op: PrimOp::Add,
                lhs: 3,
                rhs: 4,
            }),
            vec![3, 4]
        );
        assert_eq!(
            collect_inputs(&SsaInst::TriOp {
                dst: 5,
                op: PrimOp::ArraySet,
                arg0: 10,
                arg1: 11,
                arg2: 12,
            }),
            vec![10, 11, 12]
        );
        assert_eq!(
            collect_inputs(&SsaInst::Select {
                dst: 6,
                cond: 1,
                then_val: 2,
                else_val: 3,
            }),
            vec![1, 2, 3]
        );
        assert_eq!(
            collect_inputs(&SsaInst::AllocReuse {
                dst: 8,
                token: 99,
                tag: 1,
                fields: vec![],
                guaranteed_unique: false,
            }),
            vec![99]
        );
        assert_eq!(
            collect_inputs(&SsaInst::AllocReuse {
                dst: 8,
                token: 99,
                tag: 1,
                fields: vec![10, 20, 30, 40, 50],
                guaranteed_unique: true,
            }),
            vec![99, 10, 20, 30, 40, 50]
        );
        assert_eq!(
            collect_inputs(&SsaInst::ApplyClosure {
                dst: 9,
                closure: 55,
                args: vec![1, 2, 3],
            }),
            vec![55, 1, 2, 3]
        );
    }
}
