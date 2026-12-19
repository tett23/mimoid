use crate::builtins::{CtorInfo, ValType};
pub use crate::frontend_ir::InlineHint;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Purity {
    TotalPure,
    PartialPure,
    ReadOnlyEffect,
    MutOrHostEffect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CycleMode {
    StrictCycleError,
    Blackhole,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HandlerKind {
    TailResumptive,
    Abortive,
    GeneralCont,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Neg,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Append,
    StrEq,
    BitAnd,
    BitOr,
    BitXor,
    BitNot,
    Shl,
    AShr,
    LShr,
    UDiv,
    UMod,
    ULt,
    ULe,
    UGt,
    UGe,
    FAdd,
    FSub,
    FMul,
    FDiv,
    FNeg,
    FSqrt,
    FAbs,
    FEq,
    FNe,
    FLt,
    FLe,
    FGt,
    FGe,
    IntToFloat,
    FloatToInt,
    FRound32,
    StrLen,
    StrByteAt,
    CharToStr,
    IntToStr,
    StrSlice,
    RefNew,
    RefGet,
    RefSet,
    ArrayNew,
    ArrayLen,
    ArrayGet,
    ArraySet,
    BytesNew,
    BytesLen,
    BytesGet,
    BytesSet,
    BytesCopy,
    BytesGetU32,
    BytesSetU32,
    BytesFill,
    ExactIsSmall,
    ExactSmallVal,
    ExactFromSmall,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstraintPred {
    GtZero(String),
    GeZero(String),
    NeZero(String),
}

crate::define_expr_node! {
    /// Core expression AST sharing the 33-variant body of [`crate::define_expr_node!`]
    /// with `u64` float bit patterns and resolved `Purity`.
    ///
    /// NOTE (root ADR 0150): identifier parameter `id` currently remains `String` pending
    /// the dedicated `SymId` migration PR across `mcore`/`mssa` and integration tests.
    #[derive(Debug, Clone, PartialEq)]
    pub enum CoreExpr {
        id: String,
        float: u64,
        let_purity: Purity,
        rec_binding: CoreRecBinding,
        alt: CoreAlt,
        handler: CoreHandler,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CoreRecBinding {
    pub name: String,
    pub cycle_mode: CycleMode,
    pub value: CoreExpr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CoreAlt {
    pub tag: u32,
    pub ctor_name: String,
    pub bindings: Vec<String>,
    pub body: CoreExpr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CoreHandler {
    pub op: String,
    pub params: Vec<String>,
    pub kind: HandlerKind,
    pub body: CoreExpr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CoreFunc {
    pub name: String,
    pub is_pub: bool,
    pub params: Vec<String>,
    pub param_types: Vec<ValType>,
    pub ret_type: ValType,
    pub erased_params: BTreeSet<usize>,
    pub unique_params: BTreeSet<usize>,
    pub constraints: Vec<String>,
    pub assumes: Vec<ConstraintPred>,
    pub inline_hint: InlineHint,
    pub purity: Purity,
    pub body: CoreExpr,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OptimizationStats {
    pub dicts_eliminated: usize,
    pub erased_dependent_args: usize,
    pub tail_resumptive_handlers: usize,
    pub general_cont_handlers: usize,
    pub branches_eliminated: usize,
    pub reuse_allocs: usize,
    pub loops_lowered: usize,
    pub tail_calls_emitted: usize,
    pub thunks_strictified: usize,
    pub inlined_calls: usize,
    pub thunks_sunk: usize,
    pub licm_hoisted: usize,
    pub cse_eliminated: usize,
    pub cps_functions_converted: usize,
    pub trampolines_lowered: usize,
    pub scalar_vregs: usize,
    pub heap_ptr_vregs: usize,
    pub small_int_vregs: usize,
    pub unknown_vregs: usize,
    pub rc_drops_emitted: usize,
    pub rc_scalar_skipped: usize,
    pub branchless_reuse_allocs: usize,
    pub local_allocs: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreHostEffect {
    pub eff: Option<String>,
    pub op: String,
    pub params: Vec<ValType>,
    pub ret: ValType,
    pub purity: Purity,
    pub import_module: Option<String>,
    pub import_name: Option<String>,
    pub metered: bool,
}

#[derive(Debug, Clone)]
pub struct CoreProgram {
    pub funcs: Vec<CoreFunc>,
    pub ctors: BTreeMap<String, CtorInfo>,
    pub host_effects: Vec<CoreHostEffect>,
}

impl fmt::Display for CoreProgram {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for func in &self.funcs {
            writeln!(
                f,
                "fn {}({}) [purity={:?}, pub={}] =",
                func.name,
                func.params.join(", "),
                func.purity,
                func.is_pub
            )?;
            writeln!(f, "  {:?}", func.body)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LowerError {
    pub message: String,
}

impl LowerError {
    pub fn new(msg: impl Into<String>) -> Self {
        Self {
            message: msg.into(),
        }
    }
}

impl fmt::Display for LowerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LowerError {}

/// Infers the shallow `ValType` of a `CoreExpr` without full SSA dataflow.
#[must_use]
pub(crate) fn expr_result_val_type(expr: &CoreExpr) -> ValType {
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
            PrimOp::Append
            | PrimOp::CharToStr
            | PrimOp::IntToStr
            | PrimOp::StrSlice
            | PrimOp::RefNew
            | PrimOp::ArrayNew => ValType::HeapPtr,
            PrimOp::BytesNew => ValType::Bytes,
            PrimOp::RefGet | PrimOp::ArrayGet => ValType::Unknown,
            PrimOp::FAdd
            | PrimOp::FSub
            | PrimOp::FMul
            | PrimOp::FDiv
            | PrimOp::FNeg
            | PrimOp::FSqrt
            | PrimOp::FAbs
            | PrimOp::IntToFloat
            | PrimOp::FRound32 => ValType::Float64,
            _ => ValType::Scalar,
        },
        CoreExpr::Assume { body, .. } => expr_result_val_type(body),
        CoreExpr::Let { body, .. }
        | CoreExpr::LetThunk { body, .. }
        | CoreExpr::LetRec { body, .. } => expr_result_val_type(body),
        _ => ValType::Unknown,
    }
}
