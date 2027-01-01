use crate::builtins::{CtorInfo, ValType};
pub use crate::frontend_ir::InlineHint;
use crate::sym::{SymId, SymIdMap, SymTable};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Purity {
    TotalPure,
    PartialPure,
    ReadOnlyEffect,
    MutOrHostEffect,
}

/// Index into the runtime origin table `origins` (ADR 0161).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OriginId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CycleMode {
    StrictCycleError,
    Blackhole,
    /// Evaluated like `Blackhole`; reports `origins[id]` when a cycle is detected (ADR 0161).
    BlackholeAt(OriginId),
}

impl CycleMode {
    /// True for `Blackhole` and `BlackholeAt` (ADR 0161).
    #[must_use]
    pub const fn is_blackhole(self) -> bool {
        matches!(self, Self::Blackhole | Self::BlackholeAt(_))
    }

    /// The origin attached by `BlackholeAt`, if any (ADR 0161).
    #[must_use]
    pub const fn origin(self) -> Option<OriginId> {
        match self {
            Self::BlackholeAt(o) => Some(o),
            Self::StrictCycleError | Self::Blackhole => None,
        }
    }
}

/// Frontend-supplied runtime diagnostic for one origin (ADR 0161).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeOrigin {
    /// Text written verbatim to fd 2 by executables when a cycle is detected, including any trailing newline.
    pub cyclic_message: String,
}

/// A top-level zero-argument function evaluated once through a global thunk cell (ADR 0162).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CafDecl {
    pub func: String,
    /// Origin reported on a cycle (ADR 0161). `None` uses the default message.
    pub origin: Option<OriginId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HandlerKind {
    TailResumptive,
    Abortive,
    GeneralCont,
    /// The last clause parameter receives the deep resumption as a closure.
    CaptureCont,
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
    /// The bits of a binary64 value as a 64-bit integer (root ADR 0181).
    FloatToBits,
    /// The binary64 value of 64 bits (root ADR 0181).
    BitsToFloat,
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
    /// Takes a reference to an array and gives one to an array with the same elements that nothing
    /// else refers to: the same array, or a copy when it is shared (root ADR 0316).
    ArrayUnshare,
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
    /// The operations below are only for the exact-integer library (root ADR 0185). They have no
    /// binary tag, and a frontend may not use them. The high word of the unsigned 128-bit product.
    UMulHi,
    /// The number of words of a box; 0 for null.
    ExactLen,
    /// `1` for a negative box.
    ExactNeg,
    /// A word of a box. The index is not checked.
    ExactWord,
    /// A new box of the given number of words, which are not set; null without the memory.
    ExactNew,
    /// Sets a word of a box that nothing else refers to. The index is not checked.
    ExactSetWord,
    /// Makes an exact integer of the first words of a box and a sign.
    ExactFinish,
    /// Makes a string of the first bytes of a box.
    ExactToStr,
    /// Whether a box is null.
    ExactIsNull,
    /// Whether the error value is set. The operand only gives the place in the order.
    ExactFailed,
    /// The number of arguments that a closure still takes. Only the lowering of effects uses it,
    /// and it has no binary tag.
    ClosureArity,
}

/// Whether an integer operation wraps at 64 bits or is exact (root ADR 0471). The frontend that
/// knows the types sets it, and the lowering to mSSA stops when the operation it chose differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum IntKind {
    /// The operation is on 64-bit integers, modulo `2^64`.
    Wrap64,
    /// The operation is on exact integers.
    Exact,
    /// The kind is not known. Nothing is checked.
    #[default]
    Unresolved,
}

impl IntKind {
    /// The kind of an operation that takes the place of both an operation of kind `self` and one
    /// of kind `other`, or `None` when no operation can.
    #[must_use]
    pub const fn join(self, other: Self) -> Option<Self> {
        match (self, other) {
            (kind, Self::Unresolved) | (Self::Unresolved, kind) => Some(kind),
            (Self::Wrap64, Self::Wrap64) => Some(Self::Wrap64),
            (Self::Exact, Self::Exact) => Some(Self::Exact),
            (Self::Wrap64, Self::Exact) | (Self::Exact, Self::Wrap64) => None,
        }
    }
}

impl PrimOp {
    /// Whether the operation is on 64-bit or on exact integers, so that an [`IntKind`] says which.
    #[must_use]
    pub const fn has_int_kind(self) -> bool {
        matches!(
            self,
            Self::Add
                | Self::Sub
                | Self::Mul
                | Self::Neg
                | Self::Eq
                | Self::Ne
                | Self::Lt
                | Self::Le
                | Self::Gt
                | Self::Ge
        )
    }

    /// Returns `true` for an operation whose result is always a raw 64-bit integer, a boolean,
    /// or a byte, never an exact integer (root ADR 0170). `Add`, `Sub`, `Mul`, and `Neg` follow
    /// their operands and are not listed.
    #[must_use]
    pub const fn returns_raw_int(self) -> bool {
        matches!(
            self,
            Self::Div
                | Self::Mod
                | Self::UDiv
                | Self::UMod
                | Self::Eq
                | Self::Ne
                | Self::Lt
                | Self::Le
                | Self::Gt
                | Self::Ge
                | Self::ULt
                | Self::ULe
                | Self::UGt
                | Self::UGe
                | Self::StrEq
                | Self::BitAnd
                | Self::BitOr
                | Self::BitXor
                | Self::BitNot
                | Self::Shl
                | Self::AShr
                | Self::LShr
                | Self::FEq
                | Self::FNe
                | Self::FLt
                | Self::FLe
                | Self::FGt
                | Self::FGe
                | Self::FloatToInt
                | Self::FloatToBits
                | Self::StrLen
                | Self::StrByteAt
                | Self::ArrayLen
                | Self::BytesLen
                | Self::BytesGet
                | Self::BytesGetU32
                | Self::ExactIsSmall
                | Self::ExactSmallVal
                | Self::ClosureArity
                | Self::UMulHi
                | Self::ExactLen
                | Self::ExactNeg
                | Self::ExactWord
                | Self::ExactIsNull
                | Self::ExactFailed
        )
    }

    /// Whether only the exact-integer library may use the operation (root ADR 0185).
    #[must_use]
    pub const fn is_exact_library_only(self) -> bool {
        matches!(
            self,
            Self::UMulHi
                | Self::ExactLen
                | Self::ExactNeg
                | Self::ExactWord
                | Self::ExactNew
                | Self::ExactSetWord
                | Self::ExactFinish
                | Self::ExactToStr
                | Self::ExactIsNull
                | Self::ExactFailed
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstraintPred {
    GtZero(String),
    GeZero(String),
    NeZero(String),
}

crate::define_expr_node! {
    /// Core expression AST sharing the 33-variant body of [`crate::define_expr_node!`]
    /// with interned [`SymId`] identifiers, `u64` float bit patterns, and resolved [`Purity`]
    /// (root ADR 0150).
    #[derive(Debug, Clone, PartialEq)]
    pub enum CoreExpr {
        id: SymId,
        float: u64,
        let_purity: Purity,
        rec_binding: CoreRecBinding,
        alt: CoreAlt,
        handler: CoreHandler,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CoreRecBinding {
    pub name: SymId,
    pub cycle_mode: CycleMode,
    pub value: CoreExpr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CoreAlt {
    pub tag: u32,
    pub ctor_name: SymId,
    pub bindings: Vec<SymId>,
    pub body: CoreExpr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CoreHandler {
    pub op: SymId,
    pub effect_match: Option<crate::frontend_ir::EffectKeyMatchExpr<CoreExpr>>,
    pub params: Vec<SymId>,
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

#[derive(Debug, Clone, Default)]
pub struct CoreProgram {
    pub syms: SymTable,
    pub funcs: Vec<CoreFunc>,
    pub func_by_sym: SymIdMap<usize>,
    pub ctors: SymIdMap<CtorInfo>,
    pub host_effects: Vec<CoreHostEffect>,
    /// Runtime origin table (ADR 0161).
    pub origins: Vec<RuntimeOrigin>,
    /// Functions evaluated as CAFs (ADR 0162).
    pub cafs: Vec<CafDecl>,
}

impl CoreProgram {
    /// Creates an empty `CoreProgram`.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            syms: SymTable::new(),
            funcs: Vec::new(),
            func_by_sym: SymIdMap::new(),
            ctors: SymIdMap::new(),
            host_effects: Vec::new(),
            origins: Vec::new(),
            cafs: Vec::new(),
        }
    }

    /// Creates an empty `CoreProgram` seeded with an existing [`SymTable`].
    #[must_use]
    pub fn with_syms(syms: SymTable) -> Self {
        Self {
            syms,
            funcs: Vec::new(),
            func_by_sym: SymIdMap::new(),
            ctors: SymIdMap::new(),
            host_effects: Vec::new(),
            origins: Vec::new(),
            cafs: Vec::new(),
        }
    }

    /// Builds a `CoreProgram` from parts, populating `func_by_sym` and `ctors` side tables.
    #[must_use]
    pub fn from_parts(
        mut syms: SymTable,
        funcs: Vec<CoreFunc>,
        ctors: impl IntoIterator<Item = (String, CtorInfo)>,
        host_effects: Vec<CoreHostEffect>,
    ) -> Self {
        let mut func_by_sym = SymIdMap::with_capacity(funcs.len());
        for (idx, f) in funcs.iter().enumerate() {
            let id = syms.intern(&f.name);
            func_by_sym.insert(id, idx);
        }
        let mut ctor_map = SymIdMap::new();
        for (name, info) in ctors {
            let id = syms.intern_owned(name);
            ctor_map.insert(id, info);
        }
        Self {
            syms,
            funcs,
            func_by_sym,
            ctors: ctor_map,
            host_effects,
            origins: Vec::new(),
            cafs: Vec::new(),
        }
    }

    /// Interns `name` in `self.syms` and returns its [`SymId`].
    #[inline]
    pub fn intern(&mut self, name: &str) -> SymId {
        self.syms.intern(name)
    }

    /// Resolves `id` back to its identifier string slice.
    #[inline]
    #[must_use]
    pub fn resolve(&self, id: SymId) -> &str {
        self.syms.resolve(id)
    }

    /// Appends `func` and records its index in `func_by_sym`.
    pub fn add_func(&mut self, func: CoreFunc) -> usize {
        let idx = self.funcs.len();
        let id = self.syms.intern(&func.name);
        self.func_by_sym.insert(id, idx);
        self.funcs.push(func);
        idx
    }

    /// Rebuilds `func_by_sym` from `self.funcs` after insertions, removals, or renames.
    pub fn rebuild_func_index(&mut self) {
        self.func_by_sym.clear();
        for (idx, f) in self.funcs.iter().enumerate() {
            let id = self.syms.intern(&f.name);
            self.func_by_sym.insert(id, idx);
        }
    }

    /// Returns the function index for `id` in O(1).
    #[inline]
    #[must_use]
    pub fn func_index_by_sym(&self, id: SymId) -> Option<usize> {
        self.func_by_sym.get(id).copied()
    }

    /// Returns the function referenced by `id` in O(1).
    #[inline]
    #[must_use]
    pub fn func_by_sym(&self, id: SymId) -> Option<&CoreFunc> {
        self.func_by_sym
            .get(id)
            .and_then(|&idx| self.funcs.get(idx))
    }

    /// Returns the function index for `name`.
    #[inline]
    #[must_use]
    pub fn func_index_by_name(&self, name: &str) -> Option<usize> {
        self.syms
            .get(name)
            .and_then(|id| self.func_by_sym.get(id).copied())
    }

    /// Inserts or replaces constructor metadata for `name`.
    pub fn insert_ctor(&mut self, name: &str, info: CtorInfo) -> Option<CtorInfo> {
        let id = self.syms.intern(name);
        self.ctors.insert(id, info)
    }

    /// Looks up constructor metadata by interned [`SymId`].
    #[inline]
    #[must_use]
    pub fn ctor_by_sym(&self, id: SymId) -> Option<&CtorInfo> {
        self.ctors.get(id)
    }

    /// Looks up constructor metadata by string name.
    #[inline]
    #[must_use]
    pub fn ctor_by_name(&self, name: &str) -> Option<&CtorInfo> {
        self.syms.get(name).and_then(|id| self.ctors.get(id))
    }

    /// Materializes `ctors` as a `BTreeMap<String, CtorInfo>` for string-keyed consumers.
    #[must_use]
    pub fn ctor_map_named(&self) -> BTreeMap<String, CtorInfo> {
        self.ctors
            .iter()
            .map(|(id, info)| (self.syms.resolve(id).to_owned(), info.clone()))
            .collect()
    }
}

fn fmt_core_expr_list(
    f: &mut fmt::Formatter<'_>,
    exprs: &[CoreExpr],
    syms: &SymTable,
) -> fmt::Result {
    for (i, e) in exprs.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        fmt_core_expr(f, e, syms)?;
    }
    Ok(())
}

/// Formats a [`CoreExpr`] with resolved identifier names from `syms`.
/// Formats a `CoreExpr` in Rust Debug-style syntax with all `SymId` identifiers resolved.
pub fn fmt_core_expr(f: &mut fmt::Formatter<'_>, expr: &CoreExpr, syms: &SymTable) -> fmt::Result {
    match expr {
        CoreExpr::Var(id) => write!(f, "Var({:?})", syms.resolve(*id)),
        CoreExpr::IntLit(n) => write!(f, "IntLit({n})"),
        CoreExpr::BoolLit(b) => write!(f, "BoolLit({b})"),
        CoreExpr::StrLit(s) => write!(f, "StrLit({s:?})"),
        CoreExpr::HostOpaqueLit { type_tag, handle } => {
            write!(
                f,
                "HostOpaqueLit {{ type_tag: {type_tag:?}, handle: {handle} }}"
            )
        }
        CoreExpr::BigIntLit { neg, words } => {
            write!(f, "BigIntLit {{ neg: {neg}, words: {words:?} }}")
        }
        CoreExpr::FloatLit(bits) => write!(f, "FloatLit({bits})"),
        CoreExpr::UnitLit => f.write_str("UnitLit"),
        CoreExpr::Erased => f.write_str("Erased"),
        CoreExpr::MakeEffectWitness { arg } => write!(f, "MakeEffectWitness({arg:?})"),
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            write!(f, "Let {{ name: {:?}, value: ", syms.resolve(*name))?;
            fmt_core_expr(f, value, syms)?;
            f.write_str(", body: ")?;
            fmt_core_expr(f, body, syms)?;
            write!(f, ", purity: {purity:?} }}")
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            write!(
                f,
                "LetThunk {{ name: {:?}, cycle_mode: {cycle_mode:?}, value: ",
                syms.resolve(*name)
            )?;
            fmt_core_expr(f, value, syms)?;
            f.write_str(", body: ")?;
            fmt_core_expr(f, body, syms)?;
            f.write_str(" }")
        }
        CoreExpr::LetRec { bindings, body } => {
            f.write_str("LetRec { bindings: [")?;
            for (i, b) in bindings.iter().enumerate() {
                if i > 0 {
                    f.write_str(", ")?;
                }
                write!(
                    f,
                    "CoreRecBinding {{ name: {:?}, cycle_mode: {:?}, value: ",
                    syms.resolve(b.name),
                    b.cycle_mode
                )?;
                fmt_core_expr(f, &b.value, syms)?;
                f.write_str(" }")?;
            }
            f.write_str("], body: ")?;
            fmt_core_expr(f, body, syms)?;
            f.write_str(" }")
        }
        CoreExpr::Force(e) => {
            f.write_str("Force(")?;
            fmt_core_expr(f, e, syms)?;
            f.write_str(")")
        }
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            write!(f, "Join {{ name: {:?}, params: [", syms.resolve(*name))?;
            for (i, p) in params.iter().enumerate() {
                if i > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{:?}", syms.resolve(*p))?;
            }
            f.write_str("], body: ")?;
            fmt_core_expr(f, body, syms)?;
            f.write_str(", cont: ")?;
            fmt_core_expr(f, cont, syms)?;
            f.write_str(" }")
        }
        CoreExpr::Jump { name, args } => {
            write!(f, "Jump {{ name: {:?}, args: [", syms.resolve(*name))?;
            fmt_core_expr_list(f, args, syms)?;
            f.write_str("] }")
        }
        CoreExpr::Prim { op, kind, args } => {
            write!(f, "Prim {{ op: {op:?}, ")?;
            if *kind != IntKind::Unresolved {
                write!(f, "kind: {kind:?}, ")?;
            }
            f.write_str("args: [")?;
            fmt_core_expr_list(f, args, syms)?;
            f.write_str("] }")
        }
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => {
            write!(
                f,
                "MakeCon {{ tag: {tag}, ctor_name: {:?}, fields: [",
                syms.resolve(*ctor_name)
            )?;
            fmt_core_expr_list(f, fields, syms)?;
            f.write_str("] }")
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            f.write_str("Case { scrutinee: ")?;
            fmt_core_expr(f, scrutinee, syms)?;
            f.write_str(", alts: [")?;
            for (i, a) in alts.iter().enumerate() {
                if i > 0 {
                    f.write_str(", ")?;
                }
                write!(
                    f,
                    "CoreAlt {{ tag: {}, ctor_name: {:?}, bindings: [",
                    a.tag,
                    syms.resolve(a.ctor_name)
                )?;
                for (bi, b) in a.bindings.iter().enumerate() {
                    if bi > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{:?}", syms.resolve(*b))?;
                }
                f.write_str("], body: ")?;
                fmt_core_expr(f, &a.body, syms)?;
                f.write_str(" }")?;
            }
            f.write_str("], default: ")?;
            match default {
                Some(d) => {
                    f.write_str("Some(")?;
                    fmt_core_expr(f, d, syms)?;
                    f.write_str(")")?;
                }
                None => f.write_str("None")?,
            }
            f.write_str(" }")
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            f.write_str("If { cond: ")?;
            fmt_core_expr(f, cond, syms)?;
            f.write_str(", then_br: ")?;
            fmt_core_expr(f, then_br, syms)?;
            f.write_str(", else_br: ")?;
            fmt_core_expr(f, else_br, syms)?;
            f.write_str(" }")
        }
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            write!(f, "App {{ func: {:?}, args: [", syms.resolve(*func))?;
            fmt_core_expr_list(f, args, syms)?;
            write!(f, "], is_tail: {is_tail} }}")
        }
        CoreExpr::BuiltinCall { name, args } => {
            write!(f, "BuiltinCall {{ name: {:?}, args: [", syms.resolve(*name))?;
            fmt_core_expr_list(f, args, syms)?;
            f.write_str("] }")
        }
        CoreExpr::Closure { func, captures } => {
            write!(f, "Closure {{ func: {:?}, captures: [", syms.resolve(*func))?;
            fmt_core_expr_list(f, captures, syms)?;
            f.write_str("] }")
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            f.write_str("CallClosure { closure: ")?;
            fmt_core_expr(f, closure, syms)?;
            f.write_str(", args: [")?;
            fmt_core_expr_list(f, args, syms)?;
            write!(f, "], is_tail: {is_tail} }}")
        }
        CoreExpr::HostCall { eff, op, args } => {
            write!(
                f,
                "HostCall {{ eff: {:?}, op: {:?}, args: [",
                eff.map(|e| syms.resolve(e)),
                syms.resolve(*op)
            )?;
            fmt_core_expr_list(f, args, syms)?;
            f.write_str("] }")
        }
        CoreExpr::Perform {
            eff,
            op,
            effect_key,
            args,
        } => {
            write!(
                f,
                "Perform {{ eff: {:?}, op: {:?}, effect_key: {:?}, args: [",
                eff.map(|e| syms.resolve(e)),
                syms.resolve(*op),
                effect_key
            )?;
            fmt_core_expr_list(f, args, syms)?;
            f.write_str("] }")
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            f.write_str("Handle { body: ")?;
            fmt_core_expr(f, body, syms)?;
            f.write_str(", handlers: [")?;
            for (i, h) in handlers.iter().enumerate() {
                if i > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "CoreHandler {{ op: {:?}, params: [", syms.resolve(h.op))?;
                for (pi, p) in h.params.iter().enumerate() {
                    if pi > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{:?}", syms.resolve(*p))?;
                }
                write!(f, "], kind: {:?}, body: ", h.kind)?;
                fmt_core_expr(f, &h.body, syms)?;
                f.write_str(" }")?;
            }
            f.write_str("], ret: ")?;
            match ret {
                Some((v, rb)) => {
                    write!(f, "Some(({:?}, ", syms.resolve(*v))?;
                    fmt_core_expr(f, rb, syms)?;
                    f.write_str("))")?;
                }
                None => f.write_str("None")?,
            }
            f.write_str(" }")
        }
        CoreExpr::Resume(e) => {
            f.write_str("Resume(")?;
            fmt_core_expr(f, e, syms)?;
            f.write_str(")")
        }
        CoreExpr::Assume { pred, body } => {
            write!(f, "Assume {{ pred: {pred:?}, body: ")?;
            fmt_core_expr(f, body, syms)?;
            f.write_str(" }")
        }
        CoreExpr::While { cond, body } => {
            f.write_str("While { cond: ")?;
            fmt_core_expr(f, cond, syms)?;
            f.write_str(", body: ")?;
            fmt_core_expr(f, body, syms)?;
            f.write_str(" }")
        }
        CoreExpr::Throw(e) => {
            f.write_str("Throw(")?;
            fmt_core_expr(f, e, syms)?;
            f.write_str(")")
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            f.write_str("TryCatch { body: ")?;
            fmt_core_expr(f, body, syms)?;
            write!(f, ", catch_var: {:?}, handler: ", syms.resolve(*catch_var))?;
            fmt_core_expr(f, handler, syms)?;
            f.write_str(" }")
        }
        CoreExpr::RecordMake { fields } => {
            f.write_str("RecordMake { fields: [")?;
            for (i, (l, v)) in fields.iter().enumerate() {
                if i > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "({:?}, ", syms.resolve(*l))?;
                fmt_core_expr(f, v, syms)?;
                f.write_str(")")?;
            }
            f.write_str("] }")
        }
        CoreExpr::RecordGet { record, label } => {
            f.write_str("RecordGet { record: ")?;
            fmt_core_expr(f, record, syms)?;
            write!(f, ", label: {:?} }}", syms.resolve(*label))
        }
        CoreExpr::RecordSet {
            record,
            label,
            value,
        } => {
            f.write_str("RecordSet { record: ")?;
            fmt_core_expr(f, record, syms)?;
            write!(f, ", label: {:?}, value: ", syms.resolve(*label))?;
            fmt_core_expr(f, value, syms)?;
            f.write_str(" }")
        }
    }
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
            f.write_str("  ")?;
            fmt_core_expr(f, &func.body, &self.syms)?;
            writeln!(f)?;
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
        CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased
        | CoreExpr::MakeEffectWitness { .. } => ValType::Scalar,
        CoreExpr::FloatLit(_) => ValType::Float64,
        CoreExpr::BigIntLit { .. } => ValType::SmallInt,
        CoreExpr::HostOpaqueLit { .. } => ValType::HostOpaque,
        CoreExpr::StrLit(_) | CoreExpr::MakeCon { .. } | CoreExpr::Closure { .. } => {
            ValType::HeapPtr
        }
        CoreExpr::Prim { op, args, .. } => match op {
            // These work on exact integers when an operand is one. The dataflow finds out about
            // an operand whose type does not show here.
            PrimOp::Add | PrimOp::Sub | PrimOp::Mul | PrimOp::Neg => args
                .iter()
                .map(expr_result_val_type)
                .fold(ValType::Scalar, |acc, ty| match (acc, ty) {
                    (ValType::SmallInt, _) | (_, ValType::SmallInt) => ValType::SmallInt,
                    (ValType::Scalar, ValType::Scalar) => ValType::Scalar,
                    _ => ValType::Unknown,
                }),
            PrimOp::ExactFromSmall => ValType::SmallInt,
            PrimOp::Append
            | PrimOp::CharToStr
            | PrimOp::IntToStr
            | PrimOp::StrSlice
            | PrimOp::RefNew
            | PrimOp::ArrayNew
            | PrimOp::ArrayUnshare => ValType::HeapPtr,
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
            | PrimOp::FRound32
            | PrimOp::BitsToFloat => ValType::Float64,
            _ => ValType::Scalar,
        },
        CoreExpr::Assume { body, .. } => expr_result_val_type(body),
        CoreExpr::Let { body, .. }
        | CoreExpr::LetThunk { body, .. }
        | CoreExpr::LetRec { body, .. } => expr_result_val_type(body),
        _ => ValType::Unknown,
    }
}

/// The variable `name` that takes the place of `operand` when a pass moves the operand out of an
/// expression. A frontend marks an exact operand with `x + 0`. That mark moves with the operand,
/// possibly into another function, so the variable gets a mark of its own (root ADR 0185).
#[must_use]
pub(crate) fn variable_for_operand(operand: &CoreExpr, name: SymId) -> CoreExpr {
    let var = CoreExpr::Var(name);
    if expr_result_val_type(operand) != ValType::SmallInt {
        return var;
    }
    let zero = CoreExpr::BigIntLit {
        neg: false,
        words: vec![0],
    };
    CoreExpr::Prim {
        op: PrimOp::Add,
        kind: IntKind::Unresolved,
        args: vec![var, zero],
    }
}
