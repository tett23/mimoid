use super::*;
use crate::MeteringMode;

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
    /// Runtime origin table copied from the `CoreProgram` (ADR 0161).
    pub origins: Vec<crate::mcore::RuntimeOrigin>,
    /// Lifted thunk functions created from `BlackholeAt(o)` and their origin `o` (ADR 0161).
    pub thunk_origins: BTreeMap<String, crate::mcore::OriginId>,
    /// CAFs whose references lower to `CafRef` + `Force` (ADR 0162).
    pub cafs: Vec<crate::mcore::CafDecl>,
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
    /// `lhs` holds 64-bit lanes and `rhs` 8-bit lanes: adds the zero-extended bytes at the
    /// position of each 64-bit lane to that lane.
    AddBytes,
    /// Arithmetic right shift of each 64-bit lane of `lhs` by one, turning tagged immediates into
    /// integers. `rhs` repeats `lhs`.
    Untag63,
    /// Sets the sign of each 64-bit lane when bit 0 of `lhs` is set and the sign of `rhs` is clear.
    ImmOk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdReduceKind {
    Add,
    BitAnd,
    BitOr,
    BitXor,
    /// `1` when bit 0 of every 64-bit lane is set, else `0`.
    AllOdd,
    /// `1` when the sign bit of every 64-bit lane is set, else `0`.
    AllNegative,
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
    /// Places the address of the global thunk cell of CAF `caf` in `dst` without changing
    /// reference counts (ADR 0162).
    CafRef {
        dst: VReg,
        caf: String,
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
    /// Makes the cell of a recursive binding a candidate of the cycle collection (ADR 0209).
    MakeCyclic {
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
    /// Yields a child thunk and continuation function from a split thunk (root ADR 0160).
    /// On `!is_mt`, records yield state for `__mimoid_force` and sets `dst` to a tagged `0`.
    /// On `is_mt`, forces `child` and sets `dst` to `cont_func(thunk_self, forced_child)`
    /// (a tagged `0` when forcing raised an error).
    ThunkYield {
        dst: VReg,
        thunk_self: VReg,
        child: VReg,
        cont_func: String,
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
    /// The value of a tagged immediate. For any other word this is half of its address, which is
    /// larger than an array can be long and differs between two objects.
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
    /// Stops the program with a typed runtime failure; has no successor (root ADR 0163).
    RuntimeFail {
        code: RuntimeFailure,
    },
}

/// Kind of failure carried by [`SsaTerm::RuntimeFail`] (root ADR 0163, 0170).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeFailure {
    /// `__match_fail`: runtime error value 7.
    MatchFail,
    /// `__assume_fail`: runtime error value 8.
    AssumeFail,
    /// Exact arithmetic without the memory for its result: runtime error value 4.
    HeapLimit,
    /// `__numeric_overflow` and exact arithmetic beyond the limit: runtime error value 6.
    NumericOverflow,
    /// `__division_by_zero`: runtime error value 10.
    DivisionByZero,
    /// `__integer_out_of_range`: runtime error value 11.
    IntegerOutOfRange,
    /// `__fixed_width_overflow`: runtime error value 12.
    FixedWidthOverflow,
    /// `__invalid_char`: runtime error value 13 (root ADR 0191).
    InvalidChar,
}

impl RuntimeFailure {
    /// Runtime error value stored in the error word (`DATA_OFF_ERR` / `GL_ERROR`).
    #[must_use]
    pub const fn error_code(self) -> u32 {
        match self {
            Self::MatchFail => 7,
            Self::AssumeFail => 8,
            Self::HeapLimit => 4,
            Self::NumericOverflow => 6,
            Self::DivisionByZero => 10,
            Self::IntegerOutOfRange => 11,
            Self::FixedWidthOverflow => 12,
            Self::InvalidChar => 13,
        }
    }

    /// Message executables write to fd 2 before exiting with status 70.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::MatchFail => "mimoid: runtime error 7: match failure\n",
            Self::AssumeFail => "mimoid: runtime error 8: assumption failed\n",
            Self::HeapLimit => "mimoid: runtime error 4: out of memory\n",
            Self::NumericOverflow => "mimoid: runtime error 6: numeric overflow\n",
            Self::DivisionByZero => "mimoid: runtime error 10: division by zero\n",
            Self::IntegerOutOfRange => "mimoid: runtime error 11: integer out of 64-bit range\n",
            Self::FixedWidthOverflow => "mimoid: runtime error 12: fixed-width integer overflow\n",
            Self::InvalidChar => {
                "mimoid: runtime error 13: character is not a Unicode scalar value\n"
            }
        }
    }

    /// Every failure kind, in error-value order.
    pub const ALL: [Self; 8] = [
        Self::HeapLimit,
        Self::NumericOverflow,
        Self::MatchFail,
        Self::AssumeFail,
        Self::DivisionByZero,
        Self::IntegerOutOfRange,
        Self::FixedWidthOverflow,
        Self::InvalidChar,
    ];
}

/// Low-level representation SSA aliases (root ADR 0149).
pub type LlirProgram = SsaProgram;
pub type LlirFunc = SsaFunc;
pub type LlirBlock = SsaBlock;
pub type LlirInst = SsaInst;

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

/// Returns the maximum number of block arguments across all basic blocks in `func`.
#[must_use]
pub fn max_block_arg_count(func: &SsaFunc) -> usize {
    func.blocks
        .iter()
        .map(|b| b.params.len())
        .max()
        .unwrap_or(0)
}

/// Returns the fuel that leaving each block costs under fuel accounting.
///
/// A vector iteration may span a block that checks the lanes and one that stores them, and only
/// the first needs vector instructions. Both, and the exit they lead to, charge for every lane,
/// so that a vector loop never costs less than the scalar loop (ADR 0098 I5).
#[must_use]
pub fn block_edge_fuel(func: &SsaFunc, metering: MeteringMode) -> Vec<u64> {
    let own: Vec<usize> = func.blocks.iter().map(simd_block_lane_cost).collect();
    let mut lanes = own.clone();
    for (from, bb) in func.blocks.iter().enumerate() {
        let mut raise = |to: BlockId| lanes[to] = lanes[to].max(own[from]);
        match &bb.term {
            SsaTerm::Br { target, .. } => raise(*target),
            SsaTerm::CondBr {
                then_target,
                else_target,
                ..
            } => {
                raise(*then_target);
                raise(*else_target);
            }
            _ => {}
        }
    }
    func.blocks
        .iter()
        .zip(lanes)
        .map(|(bb, lanes)| {
            let insts = if metering == MeteringMode::Exact {
                bb.insts.len().max(1)
            } else {
                1
            };
            (insts * lanes) as u64
        })
        .collect()
}

/// Returns the SIMD lane count for the first vector operation in `bb`, or `1` if scalar.
#[must_use]
pub fn simd_block_lane_cost(bb: &SsaBlock) -> usize {
    for inst in &bb.insts {
        match inst {
            SsaInst::SimdLoad { width, elem, .. }
            | SsaInst::SimdStore { width, elem, .. }
            | SsaInst::SimdBinOp { width, elem, .. }
            | SsaInst::SimdSplat { width, elem, .. }
            | SsaInst::SimdIota { width, elem, .. } => {
                return match (width, elem) {
                    (SimdWidth::W128, SimdElem::I64 | SimdElem::F64) => 2,
                    (SimdWidth::W128, SimdElem::I32) => 4,
                    (SimdWidth::W128, SimdElem::I8) => 16,
                    (SimdWidth::W256, SimdElem::I64 | SimdElem::F64) => 4,
                    (SimdWidth::W256, SimdElem::I32) => 8,
                    (SimdWidth::W256, SimdElem::I8) => 32,
                };
            }
            _ => {}
        }
    }
    1
}
