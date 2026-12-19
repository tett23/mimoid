use crate::builtins::{CtorInfo, ValType};
pub use crate::frontend_ir::InlineHint;
use crate::profiler::{PassTimingUs, measure_slot_us};
use crate::sym::{BitSet, RefSymTable, SymId, SymMap, SymTable};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::rc::Rc;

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

#[derive(Debug, Clone, PartialEq)]
pub enum CoreExpr {
    Var(String),
    IntLit(i64),
    BoolLit(bool),
    StrLit(String),
    HostOpaqueLit {
        type_tag: String,
        handle: u64,
    },
    BigIntLit {
        neg: bool,
        words: Vec<u64>,
    },
    FloatLit(u64),
    UnitLit,
    Erased,
    Let {
        name: String,
        value: Box<CoreExpr>,
        body: Box<CoreExpr>,
        purity: Purity,
    },
    LetThunk {
        name: String,
        cycle_mode: CycleMode,
        value: Box<CoreExpr>,
        body: Box<CoreExpr>,
    },
    LetRec {
        bindings: Vec<CoreRecBinding>,
        body: Box<CoreExpr>,
    },
    Force(Box<CoreExpr>),
    Join {
        name: String,
        params: Vec<String>,
        body: Box<CoreExpr>,
        cont: Box<CoreExpr>,
    },
    Jump {
        name: String,
        args: Vec<CoreExpr>,
    },
    Prim {
        op: PrimOp,
        args: Vec<CoreExpr>,
    },
    MakeCon {
        tag: u32,
        ctor_name: String,
        fields: Vec<CoreExpr>,
    },
    Case {
        scrutinee: Box<CoreExpr>,
        alts: Vec<CoreAlt>,
        default: Option<Box<CoreExpr>>,
    },
    If {
        cond: Box<CoreExpr>,
        then_br: Box<CoreExpr>,
        else_br: Box<CoreExpr>,
    },
    App {
        func: String,
        args: Vec<CoreExpr>,
        is_tail: bool,
    },
    BuiltinCall {
        name: String,
        args: Vec<CoreExpr>,
    },
    Closure {
        func: String,
        captures: Vec<CoreExpr>,
    },
    CallClosure {
        closure: Box<CoreExpr>,
        args: Vec<CoreExpr>,
        is_tail: bool,
    },
    HostCall {
        eff: Option<String>,
        op: String,
        args: Vec<CoreExpr>,
    },
    Perform {
        eff: Option<String>,
        op: String,
        args: Vec<CoreExpr>,
    },
    Handle {
        body: Box<CoreExpr>,
        handlers: Vec<CoreHandler>,
        ret: Option<(String, Box<CoreExpr>)>,
    },
    Resume(Box<CoreExpr>),
    Assume {
        pred: ConstraintPred,
        body: Box<CoreExpr>,
    },
    While {
        cond: Box<CoreExpr>,
        body: Box<CoreExpr>,
    },
    Throw(Box<CoreExpr>),
    TryCatch {
        body: Box<CoreExpr>,
        catch_var: String,
        handler: Box<CoreExpr>,
    },
    RecordMake {
        fields: Vec<(String, CoreExpr)>,
    },
    RecordGet {
        record: Box<CoreExpr>,
        label: String,
    },
    RecordSet {
        record: Box<CoreExpr>,
        label: String,
        value: Box<CoreExpr>,
    },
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

pub fn optimize_core_program(
    program: CoreProgram,
    optimize: bool,
) -> (CoreProgram, OptimizationStats) {
    optimize_core_program_profiled(program, optimize, None)
}

/// Optimizes a `CoreProgram`, optionally recording per-subpass timings when `timings` is `Some`.
pub fn optimize_core_program_profiled(
    mut program: CoreProgram,
    optimize: bool,
    mut timings: Option<&mut PassTimingUs>,
) -> (CoreProgram, OptimizationStats) {
    let mut fresh = 0usize;
    let mut stats = OptimizationStats::default();
    if optimize {
        run_phase1_passes(&mut program, &mut fresh, &mut stats, timings.as_deref_mut());
        measure_slot_us(
            timings
                .as_deref_mut()
                .map(|t| &mut t.prune_unreachable_funcs_us),
            || prune_unreachable_funcs(&mut program),
        );
    } else {
        measure_slot_us(
            timings
                .as_deref_mut()
                .map(|t| &mut t.lower_algebraic_effects_us),
            || lower_algebraic_effects(&mut program, &mut fresh, &mut stats),
        );
    }
    lower_records(&mut program, &mut fresh);
    mark_tail_positions(&mut program);
    measure_slot_us(
        timings
            .as_deref_mut()
            .map(|t| &mut t.rewrite_non_tail_recursion_us),
        || rewrite_non_tail_recursion(&mut program, &mut fresh, &mut stats),
    );
    if optimize {
        measure_slot_us(timings.map(|t| &mut t.prune_unreachable_funcs_us), || {
            prune_unreachable_funcs(&mut program)
        });
    }
    (program, stats)
}

/// Returns `true` if `name` is a compiler/runtime-internal constructor name
/// (such as `__EffDone`, `__EffYield`, or `__EffArgs`) that
/// must never be exposed in `AbiManifest.ctors`.
#[must_use]
pub fn is_internal_ctor_name(name: &str) -> bool {
    name.starts_with("__")
}

/// Collects all non-internal constructor names referenced by `MakeCon` or
/// `Case` (`CoreAlt`) expressions across `program.funcs`.
#[must_use]
pub fn collect_reachable_ctors(program: &CoreProgram) -> BTreeSet<String> {
    let mut ctors = BTreeSet::new();
    for func in &program.funcs {
        collect_expr_ctors_iter(&func.body, &mut ctors);
    }
    ctors
}

fn collect_expr_ctors_iter<'a>(root: &'a CoreExpr, out: &mut BTreeSet<String>) {
    let mut stack: Vec<&'a CoreExpr> = vec![root];
    while let Some(expr) = stack.pop() {
        match expr {
            CoreExpr::MakeCon {
                ctor_name, fields, ..
            } => {
                if !is_internal_ctor_name(ctor_name) {
                    out.insert(ctor_name.clone());
                }
                stack.extend(fields);
            }
            CoreExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                stack.push(scrutinee);
                for a in alts {
                    if !is_internal_ctor_name(&a.ctor_name) {
                        out.insert(a.ctor_name.clone());
                    }
                    stack.push(&a.body);
                }
                if let Some(d) = default {
                    stack.push(d);
                }
            }
            CoreExpr::Let { value, body, .. }
            | CoreExpr::LetThunk { value, body, .. }
            | CoreExpr::Join {
                body, cont: value, ..
            } => {
                stack.push(value);
                stack.push(body);
            }
            CoreExpr::LetRec { bindings, body } => {
                for b in bindings {
                    stack.push(&b.value);
                }
                stack.push(body);
            }
            CoreExpr::Force(e)
            | CoreExpr::Resume(e)
            | CoreExpr::Throw(e)
            | CoreExpr::Assume { body: e, .. } => stack.push(e),
            CoreExpr::While { cond, body } => {
                stack.push(cond);
                stack.push(body);
            }
            CoreExpr::TryCatch { body, handler, .. } => {
                stack.push(body);
                stack.push(handler);
            }
            CoreExpr::RecordMake { fields } => {
                for (_, v) in fields {
                    stack.push(v);
                }
            }
            CoreExpr::RecordGet { record, .. } => stack.push(record),
            CoreExpr::RecordSet { record, value, .. } => {
                stack.push(record);
                stack.push(value);
            }
            CoreExpr::Prim { args, .. }
            | CoreExpr::App { args, .. }
            | CoreExpr::BuiltinCall { args, .. }
            | CoreExpr::Closure { captures: args, .. }
            | CoreExpr::HostCall { args, .. }
            | CoreExpr::Perform { args, .. }
            | CoreExpr::Jump { args, .. } => stack.extend(args),
            CoreExpr::CallClosure { closure, args, .. } => {
                stack.push(closure);
                stack.extend(args);
            }
            CoreExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push(cond);
                stack.push(then_br);
                stack.push(else_br);
            }
            CoreExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                stack.push(body);
                for h in handlers {
                    stack.push(&h.body);
                }
                if let Some((_, r)) = ret {
                    stack.push(r);
                }
            }
            CoreExpr::Var(_)
            | CoreExpr::IntLit(_)
            | CoreExpr::BoolLit(_)
            | CoreExpr::StrLit(_)
            | CoreExpr::HostOpaqueLit { .. }
            | CoreExpr::BigIntLit { .. }
            | CoreExpr::FloatLit(_)
            | CoreExpr::UnitLit
            | CoreExpr::Erased => {}
        }
    }
}

fn prune_unreachable_funcs(program: &mut CoreProgram) {
    if program.funcs.is_empty() {
        return;
    }
    let mut known = RefSymTable::with_capacity(program.funcs.len());
    let mut name_to_idx = Vec::with_capacity(program.funcs.len());
    for (i, f) in program.funcs.iter().enumerate() {
        let id = known.intern(&f.name);
        let idx = id.as_usize();
        if idx < name_to_idx.len() {
            name_to_idx[idx] = i;
        } else {
            name_to_idx.push(i);
        }
    }
    let mut reachable = vec![false; program.funcs.len()];
    let mut queue = std::collections::VecDeque::new();
    for (idx, f) in program.funcs.iter().enumerate() {
        if f.is_pub || f.name == "main" || f.name == "mimoid_entry" {
            reachable[idx] = true;
            queue.push_back(idx);
        }
    }
    if queue.is_empty() {
        return;
    }
    if queue.len() == program.funcs.len() {
        return;
    }
    let mut stack: Vec<&CoreExpr> = Vec::with_capacity(64);
    while let Some(idx) = queue.pop_front() {
        collect_func_refs_iter(
            &program.funcs[idx].body,
            &known,
            &name_to_idx,
            &mut stack,
            &mut reachable,
            &mut queue,
        );
    }
    let mut keep_iter = reachable.into_iter();
    program.funcs.retain(|_| keep_iter.next().unwrap_or(false));
}

fn collect_func_refs_iter<'a>(
    root: &'a CoreExpr,
    known: &RefSymTable<'_>,
    name_to_idx: &[usize],
    stack: &mut Vec<&'a CoreExpr>,
    reachable: &mut [bool],
    queue: &mut std::collections::VecDeque<usize>,
) {
    stack.clear();
    stack.push(root);
    while let Some(expr) = stack.pop() {
        match expr {
            CoreExpr::Var(name) => {
                if let Some(id) = known.get(name) {
                    let idx = name_to_idx[id.as_usize()];
                    if !reachable[idx] {
                        reachable[idx] = true;
                        queue.push_back(idx);
                    }
                }
            }
            CoreExpr::App { func, args, .. } => {
                if let Some(id) = known.get(func) {
                    let idx = name_to_idx[id.as_usize()];
                    if !reachable[idx] {
                        reachable[idx] = true;
                        queue.push_back(idx);
                    }
                }
                stack.extend(args);
            }
            CoreExpr::Closure { func, captures } => {
                if let Some(id) = known.get(func) {
                    let idx = name_to_idx[id.as_usize()];
                    if !reachable[idx] {
                        reachable[idx] = true;
                        queue.push_back(idx);
                    }
                }
                stack.extend(captures);
            }
            CoreExpr::Let { value, body, .. }
            | CoreExpr::LetThunk { value, body, .. }
            | CoreExpr::Join {
                body, cont: value, ..
            } => {
                stack.push(value);
                stack.push(body);
            }
            CoreExpr::LetRec { bindings, body } => {
                for b in bindings {
                    stack.push(&b.value);
                }
                stack.push(body);
            }
            CoreExpr::Force(e)
            | CoreExpr::Resume(e)
            | CoreExpr::Throw(e)
            | CoreExpr::Assume { body: e, .. } => stack.push(e),
            CoreExpr::While { cond, body } => {
                stack.push(cond);
                stack.push(body);
            }
            CoreExpr::TryCatch { body, handler, .. } => {
                stack.push(body);
                stack.push(handler);
            }
            CoreExpr::RecordMake { fields } => {
                for (_, v) in fields {
                    stack.push(v);
                }
            }
            CoreExpr::RecordGet { record, .. } => stack.push(record),
            CoreExpr::RecordSet { record, value, .. } => {
                stack.push(record);
                stack.push(value);
            }
            CoreExpr::Prim { args, .. }
            | CoreExpr::BuiltinCall { args, .. }
            | CoreExpr::MakeCon { fields: args, .. }
            | CoreExpr::HostCall { args, .. }
            | CoreExpr::Perform { args, .. }
            | CoreExpr::Jump { args, .. } => stack.extend(args),
            CoreExpr::CallClosure { closure, args, .. } => {
                stack.push(closure);
                stack.extend(args);
            }
            CoreExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push(cond);
                stack.push(then_br);
                stack.push(else_br);
            }
            CoreExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                stack.push(scrutinee);
                for a in alts {
                    stack.push(&a.body);
                }
                if let Some(d) = default {
                    stack.push(d);
                }
            }
            CoreExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                stack.push(body);
                for h in handlers {
                    stack.push(&h.body);
                }
                if let Some((_, r)) = ret {
                    stack.push(r);
                }
            }
            CoreExpr::IntLit(_)
            | CoreExpr::BoolLit(_)
            | CoreExpr::StrLit(_)
            | CoreExpr::HostOpaqueLit { .. }
            | CoreExpr::BigIntLit { .. }
            | CoreExpr::FloatLit(_)
            | CoreExpr::UnitLit
            | CoreExpr::Erased => {}
        }
    }
}

pub fn classify_handler_body(body: &CoreExpr) -> HandlerKind {
    let count = count_resumes(body);
    if count == 0 {
        HandlerKind::Abortive
    } else if count == 1 && matches!(body, CoreExpr::Resume(_)) {
        HandlerKind::TailResumptive
    } else {
        HandlerKind::GeneralCont
    }
}

fn count_resumes(expr: &CoreExpr) -> usize {
    match expr {
        CoreExpr::Resume(e) => 1 + count_resumes(e),
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => count_resumes(value) + count_resumes(body),
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .map(|b| count_resumes(&b.value))
                .sum::<usize>()
                + count_resumes(body)
        }
        CoreExpr::Force(e) | CoreExpr::Assume { body: e, .. } => count_resumes(e),
        CoreExpr::Throw(e) => count_resumes(e),
        CoreExpr::While { cond, body } => count_resumes(cond) + count_resumes(body),
        CoreExpr::TryCatch { body, handler, .. } => count_resumes(body) + count_resumes(handler),
        CoreExpr::Prim { args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => args.iter().map(count_resumes).sum(),
        CoreExpr::CallClosure { closure, args, .. } => {
            count_resumes(closure) + args.iter().map(count_resumes).sum::<usize>()
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => count_resumes(cond) + count_resumes(then_br).max(count_resumes(else_br)),
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            count_resumes(scrutinee)
                + alts
                    .iter()
                    .map(|a| count_resumes(&a.body))
                    .chain(default.as_ref().map(|d| count_resumes(d)))
                    .max()
                    .unwrap_or(0)
        }
        CoreExpr::Handle { body, ret, .. } => {
            count_resumes(body) + ret.as_ref().map_or(0, |(_, r)| count_resumes(r))
        }
        _ => 0,
    }
}

pub fn infer_expr_purity(expr: &CoreExpr) -> Purity {
    infer_expr_purity_with_funcs(expr, None)
}

fn infer_expr_purity_with_funcs(
    expr: &CoreExpr,
    ctx: Option<(&RefSymTable<'_>, &[Purity], &BitSet)>,
) -> Purity {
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
        | CoreExpr::Closure { .. } => Purity::TotalPure,
        CoreExpr::Prim { op, args } => {
            let mut p = if matches!(
                op,
                PrimOp::RefNew
                    | PrimOp::RefGet
                    | PrimOp::RefSet
                    | PrimOp::ArrayNew
                    | PrimOp::ArrayGet
                    | PrimOp::ArraySet
                    | PrimOp::BytesNew
                    | PrimOp::BytesGet
                    | PrimOp::BytesSet
                    | PrimOp::BytesCopy
                    | PrimOp::BytesGetU32
                    | PrimOp::BytesSetU32
                    | PrimOp::BytesFill
            ) {
                Purity::MutOrHostEffect
            } else if matches!(op, PrimOp::Div | PrimOp::Mod | PrimOp::UDiv | PrimOp::UMod) {
                Purity::PartialPure
            } else {
                Purity::TotalPure
            };
            for a in args {
                p = p.max(infer_expr_purity_with_funcs(a, ctx));
            }
            p
        }
        CoreExpr::Let { value, body, .. } => {
            infer_expr_purity_with_funcs(value, ctx).max(infer_expr_purity_with_funcs(body, ctx))
        }
        CoreExpr::LetThunk { value, body, .. } => Purity::PartialPure
            .max(infer_expr_purity_with_funcs(value, ctx))
            .max(infer_expr_purity_with_funcs(body, ctx)),
        CoreExpr::LetRec { bindings, body } => {
            let mut p = Purity::PartialPure;
            for b in bindings {
                p = p.max(infer_expr_purity_with_funcs(&b.value, ctx));
            }
            p.max(infer_expr_purity_with_funcs(body, ctx))
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) => infer_expr_purity_with_funcs(e, ctx),
        CoreExpr::While { .. } | CoreExpr::Throw(_) | CoreExpr::TryCatch { .. } => {
            Purity::MutOrHostEffect
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => infer_expr_purity_with_funcs(cond, ctx)
            .max(infer_expr_purity_with_funcs(then_br, ctx))
            .max(infer_expr_purity_with_funcs(else_br, ctx)),
        CoreExpr::MakeCon { fields, .. } | CoreExpr::BuiltinCall { args: fields, .. } => {
            fields.iter().fold(Purity::TotalPure, |acc, f| {
                acc.max(infer_expr_purity_with_funcs(f, ctx))
            })
        }
        CoreExpr::RecordMake { fields } => fields.iter().fold(Purity::TotalPure, |acc, (_, f)| {
            acc.max(infer_expr_purity_with_funcs(f, ctx))
        }),
        CoreExpr::RecordGet { record, .. } => infer_expr_purity_with_funcs(record, ctx),
        CoreExpr::RecordSet { record, value, .. } => {
            infer_expr_purity_with_funcs(record, ctx).max(infer_expr_purity_with_funcs(value, ctx))
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let mut p = infer_expr_purity_with_funcs(scrutinee, ctx);
            for a in alts {
                p = p.max(infer_expr_purity_with_funcs(&a.body, ctx));
            }
            if let Some(d) = default {
                p = p.max(infer_expr_purity_with_funcs(d, ctx));
            }
            p
        }
        CoreExpr::App { func, args, .. } => {
            let mut p = args.iter().fold(Purity::TotalPure, |acc, a| {
                acc.max(infer_expr_purity_with_funcs(a, ctx))
            });
            let callee_p = if let Some((syms, purities, non_rec_funcs)) = ctx
                && let Some(id) = syms.get(func)
            {
                let idx = id.as_usize();
                if non_rec_funcs.contains(idx) && purities[idx] == Purity::TotalPure {
                    Purity::TotalPure
                } else {
                    Purity::PartialPure.max(purities[idx])
                }
            } else {
                Purity::PartialPure
            };
            p = p.max(callee_p);
            p
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            let mut p = Purity::PartialPure.max(infer_expr_purity_with_funcs(closure, ctx));
            for a in args {
                p = p.max(infer_expr_purity_with_funcs(a, ctx));
            }
            p
        }
        CoreExpr::HostCall { .. } | CoreExpr::Perform { .. } => Purity::MutOrHostEffect,
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut p = infer_expr_purity_with_funcs(body, ctx);
            for h in handlers {
                p = p.max(infer_expr_purity_with_funcs(&h.body, ctx));
            }
            if let Some((_, r)) = ret {
                p = p.max(infer_expr_purity_with_funcs(r, ctx));
            }
            p
        }
        CoreExpr::Join { body, cont, .. } => {
            infer_expr_purity_with_funcs(body, ctx).max(infer_expr_purity_with_funcs(cont, ctx))
        }
        CoreExpr::Jump { args, .. } => args.iter().fold(Purity::TotalPure, |acc, a| {
            acc.max(infer_expr_purity_with_funcs(a, ctx))
        }),
        CoreExpr::Assume { body, .. } => infer_expr_purity_with_funcs(body, ctx),
    }
}

fn propagate_interprocedural_purity(program: &mut CoreProgram) {
    if program.funcs.is_empty() {
        return;
    }
    let mut fn_syms = RefSymTable::with_capacity(program.funcs.len());
    for f in &program.funcs {
        fn_syms.intern(&f.name);
    }
    let n = fn_syms.len();
    let mut adj = vec![Vec::new(); n];
    let mut purities = vec![Purity::TotalPure; n];
    let mut seen_edges = BitSet::with_bits(n);
    let mut func_ids = Vec::with_capacity(program.funcs.len());
    for f in &program.funcs {
        let id = fn_syms.get(&f.name).expect("interned").as_usize();
        func_ids.push(id);
        seen_edges.clear();
        adj[id].clear();
        collect_app_target_ids(&f.body, &fn_syms, &mut seen_edges, &mut adj[id]);
        purities[id] = infer_expr_purity(&f.body);
    }

    let mut non_rec_funcs = BitSet::with_bits(n);
    let mut visited = BitSet::with_bits(n);
    let mut stack = Vec::with_capacity(16);
    for &id in &func_ids {
        if !is_recursive_in_graph_id(id, &adj, &mut visited, &mut stack) {
            non_rec_funcs.insert(id);
        }
    }

    loop {
        let mut changed = false;
        for (idx, f) in program.funcs.iter().enumerate() {
            let id = func_ids[idx];
            let next_p =
                infer_expr_purity_with_funcs(&f.body, Some((&fn_syms, &purities, &non_rec_funcs)));
            if purities[id] != next_p {
                purities[id] = next_p;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    drop(fn_syms);

    for (idx, f) in program.funcs.iter_mut().enumerate() {
        f.purity = purities[func_ids[idx]];
    }
}

fn collect_func_arities(program: &CoreProgram) -> SymMap<usize> {
    let mut map = SymMap::with_capacity(program.funcs.len());
    for f in &program.funcs {
        map.insert(&f.name, f.params.len());
    }
    map
}

fn run_phase1_passes(
    program: &mut CoreProgram,
    fresh: &mut usize,
    stats: &mut OptimizationStats,
    mut timings: Option<&mut PassTimingUs>,
) {
    measure_slot_us(
        timings
            .as_deref_mut()
            .map(|t| &mut t.specialize_typeclasses_us),
        || specialize_typeclasses(program, stats),
    );
    measure_slot_us(
        timings
            .as_deref_mut()
            .map(|t| &mut t.lower_algebraic_effects_us),
        || lower_algebraic_effects(program, fresh, stats),
    );

    measure_slot_us(
        timings.as_deref_mut().map(|t| &mut t.thunk_transforms_us),
        || {
            for func in &mut program.funcs {
                func.body = sink_conditional_thunks(
                    std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                    stats,
                );
            }
            let strict_params = compute_strict_params(program);
            for func in &mut program.funcs {
                func.body = strictify_thunks_with_demand(
                    std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                    &strict_params,
                    stats,
                );
            }
        },
    );

    let func_arities = collect_func_arities(program);
    let mut erased_map: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for func in &mut program.funcs {
        let mut ctx = SimplifyCtx::new(fresh, stats);
        let mut scope = SimplifyScope::new(&func.params, &func_arities, &mut ctx.vars);
        measure_slot_us(
            timings.as_deref_mut().map(|t| &mut t.simplify_core_us),
            || {
                func.body = simplify_core(
                    std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                    &mut scope,
                    &mut ctx,
                );
            },
        );
        measure_slot_us(
            timings
                .as_deref_mut()
                .map(|t| &mut t.erase_dependent_args_us),
            || {
                erase_unused_dependent_params(func, stats);
                if !func.erased_params.is_empty() {
                    erased_map.insert(func.name.clone(), func.erased_params.clone());
                }
            },
        );
        func.purity = infer_expr_purity(&func.body);
    }
    if !erased_map.is_empty() {
        measure_slot_us(
            timings
                .as_deref_mut()
                .map(|t| &mut t.erase_dependent_args_us),
            || {
                let orig_sigs: BTreeMap<String, (Vec<String>, Vec<ValType>, ValType)> = program
                    .funcs
                    .iter()
                    .filter(|f| erased_map.contains_key(&f.name))
                    .map(|f| {
                        (
                            f.name.clone(),
                            (f.params.clone(), f.param_types.clone(), f.ret_type),
                        )
                    })
                    .collect();
                let mut closure_wrappers: Vec<CoreFunc> = Vec::new();
                for func in &mut program.funcs {
                    if let Some(erased) = erased_map.get(&func.name) {
                        let mut new_params = Vec::new();
                        let mut new_param_types = Vec::new();
                        let mut old_to_new: Vec<Option<usize>> =
                            Vec::with_capacity(func.params.len());
                        for (i, p) in func.params.iter().enumerate() {
                            if !erased.contains(&i) {
                                old_to_new.push(Some(new_params.len()));
                                new_params.push(p.clone());
                                new_param_types.push(
                                    func.param_types.get(i).copied().unwrap_or(ValType::Unknown),
                                );
                            } else {
                                old_to_new.push(None);
                            }
                        }
                        func.params = new_params;
                        func.param_types = new_param_types;
                        func.unique_params = func
                            .unique_params
                            .iter()
                            .filter_map(|&idx| old_to_new.get(idx).and_then(|m| *m))
                            .collect();
                        func.erased_params.clear();
                    }
                    func.body = strip_erased_call_args(
                        std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                        &erased_map,
                        &orig_sigs,
                        fresh,
                        &mut closure_wrappers,
                    );
                }
                program.funcs.extend(closure_wrappers);
            },
        );
    }

    measure_slot_us(timings.map(|t| &mut t.simplify_core_us), || {
        let initial_total_nodes: usize =
            program.funcs.iter().map(|f| expr_node_count(&f.body)).sum();
        let mut remaining_growth = (initial_total_nodes / 2).max(4096);
        for _ in 0..4 {
            let mut budget = InlineBudget::for_total_nodes(initial_total_nodes);
            budget.max_program_growth_nodes = remaining_growth;
            let (inlined, grown) = inline_small_funcs_budget_tracked(program, fresh, stats, budget);
            remaining_growth = remaining_growth.saturating_sub(grown);
            let func_arities = collect_func_arities(program);
            let mut simplified = false;
            for func in &mut program.funcs {
                let mut ctx = SimplifyCtx::new(fresh, stats);
                let mut scope = SimplifyScope::new(&func.params, &func_arities, &mut ctx.vars);
                func.body = simplify_core(
                    std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                    &mut scope,
                    &mut ctx,
                );
                if ctx.changed {
                    simplified = true;
                }
                func.purity = infer_expr_purity(&func.body);
            }
            if !inlined && !simplified {
                break;
            }
        }

        // Re-run conditional thunk sinking and demand-based strictification after inlining,
        // followed by a final simplify_core pass to fold newly exposed Force/dead bindings.
        for func in &mut program.funcs {
            func.body = sink_conditional_thunks(
                std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                stats,
            );
        }
        let strict_params = compute_strict_params(program);
        for func in &mut program.funcs {
            func.body = strictify_thunks_with_demand(
                std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                &strict_params,
                stats,
            );
        }
        let func_arities = collect_func_arities(program);
        for func in &mut program.funcs {
            let mut ctx = SimplifyCtx::new(fresh, stats);
            let mut scope = SimplifyScope::new(&func.params, &func_arities, &mut ctx.vars);
            func.body = simplify_core(
                std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                &mut scope,
                &mut ctx,
            );
            func.purity = infer_expr_purity(&func.body);
        }

        propagate_interprocedural_purity(program);
    });
}

fn strip_erased_call_args(
    expr: CoreExpr,
    erased_map: &BTreeMap<String, BTreeSet<usize>>,
    orig_sigs: &BTreeMap<String, (Vec<String>, Vec<ValType>, ValType)>,
    fresh: &mut usize,
    wrappers: &mut Vec<CoreFunc>,
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            if let Some(erased) = erased_map.get(&func) {
                let filtered = args
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, a)| if erased.contains(&i) { None } else { Some(a) })
                    .collect();
                CoreExpr::App {
                    func,
                    args: filtered,
                    is_tail,
                }
            } else {
                CoreExpr::App {
                    func,
                    args,
                    is_tail,
                }
            }
        }
        CoreExpr::Closure { func, captures } => {
            if let Some(erased) = erased_map.get(&func) {
                let cap_len = captures.len();
                let filtered_captures: Vec<CoreExpr> = captures
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, c)| if erased.contains(&i) { None } else { Some(c) })
                    .collect();
                let has_uncaptured_erased = erased.iter().any(|&i| i >= cap_len);
                if has_uncaptured_erased
                    && let Some((orig_params, orig_ptypes, ret_type)) = orig_sigs.get(&func)
                {
                    let id = *fresh;
                    *fresh += 1;
                    let wrap_name = format!("__erased_clo_wrap_{func}_{id}");
                    let mut wrap_params = Vec::new();
                    let mut wrap_ptypes = Vec::new();
                    let mut call_args = Vec::new();
                    for (i, p) in orig_params.iter().enumerate() {
                        let pty = orig_ptypes.get(i).copied().unwrap_or(ValType::Unknown);
                        if i < cap_len {
                            if !erased.contains(&i) {
                                let wp = format!("__ewc_{id}_{i}_{p}");
                                wrap_params.push(wp.clone());
                                wrap_ptypes.push(pty);
                                call_args.push(CoreExpr::Var(wp));
                            }
                        } else {
                            let wp = format!("__ewa_{id}_{i}_{p}");
                            wrap_params.push(wp.clone());
                            wrap_ptypes.push(pty);
                            if !erased.contains(&i) {
                                call_args.push(CoreExpr::Var(wp));
                            }
                        }
                    }
                    let body = CoreExpr::App {
                        func: func.clone(),
                        args: call_args,
                        is_tail: true,
                    };
                    let purity = infer_expr_purity(&body);
                    wrappers.push(CoreFunc {
                        name: wrap_name.clone(),
                        is_pub: false,
                        params: wrap_params,
                        param_types: wrap_ptypes,
                        ret_type: *ret_type,
                        erased_params: BTreeSet::new(),
                        unique_params: BTreeSet::new(),
                        constraints: Vec::new(),
                        assumes: Vec::new(),
                        inline_hint: InlineHint::None,
                        purity,
                        body,
                    });
                    return CoreExpr::Closure {
                        func: wrap_name,
                        captures: filtered_captures,
                    };
                }
                CoreExpr::Closure {
                    func,
                    captures: filtered_captures,
                }
            } else {
                CoreExpr::Closure { func, captures }
            }
        }
        other => other,
    })
}

fn specialize_typeclasses(program: &mut CoreProgram, stats: &mut OptimizationStats) {
    let instance_methods: BTreeMap<String, String> = program
        .funcs
        .iter()
        .filter_map(|f| {
            let parts: Vec<&str> = f.name.split('$').collect();
            if parts.len() == 3 {
                Some((parts[2].to_owned(), f.name.clone()))
            } else {
                None
            }
        })
        .collect();

    if instance_methods.is_empty() {
        return;
    }

    let constrained_names: BTreeSet<String> = program
        .funcs
        .iter()
        .filter(|f| !f.constraints.is_empty())
        .map(|f| f.name.clone())
        .collect();

    let mut new_specs = Vec::new();
    for cname in &constrained_names {
        if let Some(orig) = program.funcs.iter().find(|f| &f.name == cname) {
            let mut spec = orig.clone();
            spec.name = format!("{cname}__spec_Int");
            spec.constraints.clear();
            spec.body = rewrite_method_calls(spec.body, &instance_methods);
            stats.dicts_eliminated += 1;
            new_specs.push(spec);
        }
    }

    for func in &mut program.funcs {
        let body = std::mem::replace(&mut func.body, CoreExpr::UnitLit);
        let body = if constrained_names.is_empty() {
            body
        } else {
            rewrite_constrained_calls(body, &constrained_names)
        };
        func.body = rewrite_method_calls(body, &instance_methods);
    }

    program
        .funcs
        .retain(|f| !constrained_names.contains(&f.name));
    program.funcs.extend(new_specs);
}

fn rewrite_method_calls(expr: CoreExpr, methods: &BTreeMap<String, String>) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            let target = methods.get(&func).cloned().unwrap_or(func);
            CoreExpr::App {
                func: target,
                args,
                is_tail,
            }
        }
        other => other,
    })
}

fn rewrite_constrained_calls(expr: CoreExpr, constrained: &BTreeSet<String>) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::App {
            func,
            args,
            is_tail,
        } if constrained.contains(&func) => CoreExpr::App {
            func: format!("{func}__spec_Int"),
            args,
            is_tail,
        },
        other => other,
    })
}

const TAG_EFF_DONE: u32 = 0x4546_444E;
const TAG_EFF_YIELD: u32 = 0x4546_594C;
const TAG_EFF_ARGS: u32 = 0x4546_4152;
pub const TAG_EVIDENCE_VEC: u32 = 0x4556_5643;

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
struct EvidenceSlot {
    op_name: String,
    slot_index: usize,
    is_tail_resumptive: bool,
}

struct EffectProgramInfo {
    fn_syms: SymTable,
    eff_ops: Vec<BTreeSet<String>>,
    tr_op_arities: BTreeMap<String, usize>,
    tail_resumptive_funcs: BitSet,
    bounce_funcs: BitSet,
    op_ids: BTreeMap<String, i64>,
    fn_bounce_closures: BitSet,
    evidence_slots: Vec<EvidenceSlot>,
    op_to_slot: BTreeMap<String, usize>,
}

impl EffectProgramInfo {
    #[inline]
    fn is_tr(&self, name: &str) -> bool {
        self.fn_syms
            .get(name)
            .is_some_and(|id| self.tail_resumptive_funcs.contains(id.as_usize()))
    }

    #[inline]
    fn is_bounce(&self, name: &str) -> bool {
        self.fn_syms
            .get(name)
            .is_some_and(|id| self.bounce_funcs.contains(id.as_usize()))
    }

    #[inline]
    fn has_bounce_closures(&self, name: &str) -> bool {
        self.fn_syms
            .get(name)
            .is_some_and(|id| self.fn_bounce_closures.contains(id.as_usize()))
    }

    #[inline]
    fn ops(&self, name: &str) -> Option<&BTreeSet<String>> {
        self.fn_syms.get(name).and_then(|id| {
            let s = &self.eff_ops[id.as_usize()];
            if s.is_empty() { None } else { Some(s) }
        })
    }
}

/// Returns `true` if any function body in `program` contains a `CoreExpr::Handle`.
#[must_use]
pub fn program_has_effects(program: &CoreProgram) -> bool {
    let mut stack: Vec<&CoreExpr> = Vec::with_capacity(64);
    for f in &program.funcs {
        stack.clear();
        stack.push(&f.body);
        while let Some(expr) = stack.pop() {
            match expr {
                CoreExpr::Handle { .. } => return true,
                CoreExpr::Let { value, body, .. }
                | CoreExpr::LetThunk { value, body, .. }
                | CoreExpr::Join {
                    body, cont: value, ..
                } => {
                    stack.push(value);
                    stack.push(body);
                }
                CoreExpr::LetRec { bindings, body } => {
                    for b in bindings {
                        stack.push(&b.value);
                    }
                    stack.push(body);
                }
                CoreExpr::Force(e)
                | CoreExpr::Resume(e)
                | CoreExpr::Throw(e)
                | CoreExpr::Assume { body: e, .. } => stack.push(e),
                CoreExpr::While { cond, body } => {
                    stack.push(cond);
                    stack.push(body);
                }
                CoreExpr::TryCatch { body, handler, .. } => {
                    stack.push(body);
                    stack.push(handler);
                }
                CoreExpr::RecordMake { fields } => {
                    for (_, v) in fields {
                        stack.push(v);
                    }
                }
                CoreExpr::RecordGet { record, .. } => stack.push(record),
                CoreExpr::RecordSet { record, value, .. } => {
                    stack.push(record);
                    stack.push(value);
                }
                CoreExpr::Prim { args, .. }
                | CoreExpr::App { args, .. }
                | CoreExpr::BuiltinCall { args, .. }
                | CoreExpr::MakeCon { fields: args, .. }
                | CoreExpr::Closure { captures: args, .. }
                | CoreExpr::HostCall { args, .. }
                | CoreExpr::Perform { args, .. }
                | CoreExpr::Jump { args, .. } => stack.extend(args),
                CoreExpr::CallClosure { closure, args, .. } => {
                    stack.push(closure);
                    stack.extend(args);
                }
                CoreExpr::If {
                    cond,
                    then_br,
                    else_br,
                } => {
                    stack.push(cond);
                    stack.push(then_br);
                    stack.push(else_br);
                }
                CoreExpr::Case {
                    scrutinee,
                    alts,
                    default,
                } => {
                    stack.push(scrutinee);
                    for a in alts {
                        stack.push(&a.body);
                    }
                    if let Some(d) = default {
                        stack.push(d);
                    }
                }
                CoreExpr::Var(_)
                | CoreExpr::IntLit(_)
                | CoreExpr::BoolLit(_)
                | CoreExpr::StrLit(_)
                | CoreExpr::HostOpaqueLit { .. }
                | CoreExpr::BigIntLit { .. }
                | CoreExpr::FloatLit(_)
                | CoreExpr::UnitLit
                | CoreExpr::Erased => {}
            }
        }
    }
    false
}

fn lower_algebraic_effects(
    program: &mut CoreProgram,
    fresh: &mut usize,
    stats: &mut OptimizationStats,
) {
    if !program_has_effects(program) {
        return;
    }
    let info = analyze_program_effects(program);
    let mut lifted = Vec::new();
    let mut top_fns: BTreeSet<String> = program.funcs.iter().map(|f| f.name.clone()).collect();

    if !info.tail_resumptive_funcs.is_empty() {
        lower_tail_resumptive_cross_fn(program, &info, fresh, &mut lifted, &mut top_fns, stats);
    }

    let mut needs_eff_runtime = !info.bounce_funcs.is_empty();
    let mut bounce_returning_funcs: BTreeSet<String> = info
        .bounce_funcs
        .iter()
        .map(|id| info.fn_syms.resolve(SymId(id as u32)).to_owned())
        .collect();
    let mut handle_dispatch_funcs = BTreeSet::new();
    let mut func_ops: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (idx, ops) in info.eff_ops.iter().enumerate() {
        if !ops.is_empty() {
            func_ops.insert(
                info.fn_syms.resolve(SymId(idx as u32)).to_owned(),
                ops.clone(),
            );
        }
    }

    for func in &mut program.funcs {
        let in_bounce_fn = info.is_bounce(&func.name);
        let fn_has_bounce_closures = info.has_bounce_closures(&func.name);
        if !info.bounce_funcs.is_empty() {
            let allowed = info.ops(&func.name).cloned().unwrap_or_default();
            func.body = mark_uncaught_effect_calls(
                std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                &allowed,
                &info,
            );
        }
        let mut used_bounce = false;
        let outer_ops = BTreeSet::new();
        func.body = lower_handles_in_expr(
            std::mem::replace(&mut func.body, CoreExpr::UnitLit),
            &info,
            in_bounce_fn,
            fn_has_bounce_closures,
            &outer_ops,
            &mut func_ops,
            fresh,
            &mut lifted,
            &mut top_fns,
            &mut bounce_returning_funcs,
            &mut handle_dispatch_funcs,
            &mut used_bounce,
            stats,
        );
        if used_bounce {
            needs_eff_runtime = true;
        }
    }

    if needs_eff_runtime {
        ensure_eff_runtime_helpers(&mut lifted, &mut program.ctors);
        for f in &lifted {
            top_fns.insert(f.name.clone());
        }
        let mut transformed_lifted = Vec::new();
        for func in &mut program.funcs {
            if info.is_bounce(&func.name) {
                func.ret_type = ValType::HeapPtr;
                let mut bctx = BounceCtx {
                    bounce_funcs: &mut bounce_returning_funcs,
                    handle_dispatch_funcs: &handle_dispatch_funcs,
                    op_ids: &info.op_ids,
                    has_bounce_closures: info.has_bounce_closures(&func.name),
                    top_fns: &mut top_fns,
                };
                func.body = bounce_transform_expr(
                    std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                    &mut bctx,
                    fresh,
                    &mut transformed_lifted,
                );
            }
        }
        lifted.extend(transformed_lifted);
    }

    program.funcs.extend(lifted);
}

fn is_single_shot_tr_handler(h: &CoreHandler) -> bool {
    h.kind == HandlerKind::TailResumptive && matches!(h.body, CoreExpr::Resume(_))
}

fn is_valid_single_shot_handle(handlers: &[CoreHandler]) -> bool {
    !handlers.iter().any(|h| count_resumes(&h.body) > 1)
}

fn is_scalar_non_closure_expr(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased => true,
        CoreExpr::Prim { op, .. } => !matches!(op, PrimOp::ArrayGet | PrimOp::RefGet),
        _ => false,
    }
}

fn collect_local_closure_flow(
    expr: &CoreExpr,
    var_clo: &mut BTreeMap<String, String>,
    non_callee_vars: &mut BTreeSet<String>,
    bare_escaping: &mut BTreeSet<String>,
    all_local: &mut BTreeSet<String>,
) {
    match expr {
        CoreExpr::Closure { func, captures } => {
            all_local.insert(func.clone());
            bare_escaping.insert(func.clone());
            for c in captures {
                collect_local_closure_flow(c, var_clo, non_callee_vars, bare_escaping, all_local);
            }
        }
        CoreExpr::Var(v) => {
            non_callee_vars.insert(v.clone());
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            match closure.as_ref() {
                CoreExpr::Var(_) => {}
                CoreExpr::Closure { func, captures } => {
                    all_local.insert(func.clone());
                    for c in captures {
                        collect_local_closure_flow(
                            c,
                            var_clo,
                            non_callee_vars,
                            bare_escaping,
                            all_local,
                        );
                    }
                }
                other => collect_local_closure_flow(
                    other,
                    var_clo,
                    non_callee_vars,
                    bare_escaping,
                    all_local,
                ),
            }
            for a in args {
                collect_local_closure_flow(a, var_clo, non_callee_vars, bare_escaping, all_local);
            }
        }
        CoreExpr::Let {
            name, value, body, ..
        } => {
            if let CoreExpr::Closure { func, captures } = value.as_ref() {
                all_local.insert(func.clone());
                var_clo.insert(name.clone(), func.clone());
                for c in captures {
                    collect_local_closure_flow(
                        c,
                        var_clo,
                        non_callee_vars,
                        bare_escaping,
                        all_local,
                    );
                }
            } else {
                collect_local_closure_flow(
                    value,
                    var_clo,
                    non_callee_vars,
                    bare_escaping,
                    all_local,
                );
            }
            collect_local_closure_flow(body, var_clo, non_callee_vars, bare_escaping, all_local);
        }
        CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            collect_local_closure_flow(value, var_clo, non_callee_vars, bare_escaping, all_local);
            collect_local_closure_flow(body, var_clo, non_callee_vars, bare_escaping, all_local);
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                if let CoreExpr::Closure { func, captures } = &b.value {
                    all_local.insert(func.clone());
                    var_clo.insert(b.name.clone(), func.clone());
                    for c in captures {
                        collect_local_closure_flow(
                            c,
                            var_clo,
                            non_callee_vars,
                            bare_escaping,
                            all_local,
                        );
                    }
                } else {
                    collect_local_closure_flow(
                        &b.value,
                        var_clo,
                        non_callee_vars,
                        bare_escaping,
                        all_local,
                    );
                }
            }
            collect_local_closure_flow(body, var_clo, non_callee_vars, bare_escaping, all_local);
        }
        CoreExpr::App { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                collect_local_closure_flow(a, var_clo, non_callee_vars, bare_escaping, all_local);
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            collect_local_closure_flow(cond, var_clo, non_callee_vars, bare_escaping, all_local);
            collect_local_closure_flow(then_br, var_clo, non_callee_vars, bare_escaping, all_local);
            collect_local_closure_flow(else_br, var_clo, non_callee_vars, bare_escaping, all_local);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_local_closure_flow(
                scrutinee,
                var_clo,
                non_callee_vars,
                bare_escaping,
                all_local,
            );
            for a in alts {
                collect_local_closure_flow(
                    &a.body,
                    var_clo,
                    non_callee_vars,
                    bare_escaping,
                    all_local,
                );
            }
            if let Some(d) = default {
                collect_local_closure_flow(d, var_clo, non_callee_vars, bare_escaping, all_local);
            }
        }
        CoreExpr::While { cond, body } => {
            collect_local_closure_flow(cond, var_clo, non_callee_vars, bare_escaping, all_local);
            collect_local_closure_flow(body, var_clo, non_callee_vars, bare_escaping, all_local);
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            collect_local_closure_flow(body, var_clo, non_callee_vars, bare_escaping, all_local);
            collect_local_closure_flow(handler, var_clo, non_callee_vars, bare_escaping, all_local);
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_local_closure_flow(body, var_clo, non_callee_vars, bare_escaping, all_local);
            for h in handlers {
                collect_local_closure_flow(
                    &h.body,
                    var_clo,
                    non_callee_vars,
                    bare_escaping,
                    all_local,
                );
            }
            if let Some((_, r)) = ret {
                collect_local_closure_flow(r, var_clo, non_callee_vars, bare_escaping, all_local);
            }
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Assume { body: e, .. }
        | CoreExpr::Throw(e) => {
            collect_local_closure_flow(e, var_clo, non_callee_vars, bare_escaping, all_local);
        }
        _ => {}
    }
}

fn build_closure_call_edge(
    callee: &str,
    args: &[CoreExpr],
    fn_syms: &SymTable,
) -> Option<ClosureCallEdge> {
    let cid = fn_syms.get(callee)?.as_usize();
    let mut direct_clos = Vec::new();
    let mut has_opaque_arg = false;
    for a in args {
        if let CoreExpr::Closure { func, .. } = a {
            if let Some(tid) = fn_syms.get(func) {
                direct_clos.push(tid.as_usize());
            }
        } else if !is_scalar_non_closure_expr(a) {
            has_opaque_arg = true;
        }
    }
    Some(ClosureCallEdge {
        cid,
        direct_clos,
        has_opaque_arg,
    })
}

fn collect_call_edges_for_closures(
    expr: &CoreExpr,
    fn_syms: &SymTable,
    edges: &mut Vec<ClosureCallEdge>,
) {
    match expr {
        CoreExpr::App { func, args, .. } => {
            if let Some(edge) = build_closure_call_edge(func, args, fn_syms) {
                edges.push(edge);
            }
            for a in args {
                collect_call_edges_for_closures(a, fn_syms, edges);
            }
        }
        CoreExpr::Closure { func, captures } => {
            if let Some(edge) = build_closure_call_edge(func, captures, fn_syms) {
                edges.push(edge);
            }
            for c in captures {
                collect_call_edges_for_closures(c, fn_syms, edges);
            }
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            collect_call_edges_for_closures(value, fn_syms, edges);
            collect_call_edges_for_closures(body, fn_syms, edges);
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                collect_call_edges_for_closures(&b.value, fn_syms, edges);
            }
            collect_call_edges_for_closures(body, fn_syms, edges);
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Assume { body: e, .. }
        | CoreExpr::Throw(e) => collect_call_edges_for_closures(e, fn_syms, edges),
        CoreExpr::While { cond, body } => {
            collect_call_edges_for_closures(cond, fn_syms, edges);
            collect_call_edges_for_closures(body, fn_syms, edges);
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            collect_call_edges_for_closures(body, fn_syms, edges);
            collect_call_edges_for_closures(handler, fn_syms, edges);
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                collect_call_edges_for_closures(a, fn_syms, edges);
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            collect_call_edges_for_closures(closure, fn_syms, edges);
            for a in args {
                collect_call_edges_for_closures(a, fn_syms, edges);
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            collect_call_edges_for_closures(cond, fn_syms, edges);
            collect_call_edges_for_closures(then_br, fn_syms, edges);
            collect_call_edges_for_closures(else_br, fn_syms, edges);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_call_edges_for_closures(scrutinee, fn_syms, edges);
            for a in alts {
                collect_call_edges_for_closures(&a.body, fn_syms, edges);
            }
            if let Some(d) = default {
                collect_call_edges_for_closures(d, fn_syms, edges);
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_call_edges_for_closures(body, fn_syms, edges);
            for h in handlers {
                collect_call_edges_for_closures(&h.body, fn_syms, edges);
            }
            if let Some((_, r)) = ret {
                collect_call_edges_for_closures(r, fn_syms, edges);
            }
        }
        _ => {}
    }
}

#[derive(Debug, Clone)]
struct ClosureCallEdge {
    cid: usize,
    direct_clos: Vec<usize>,
    has_opaque_arg: bool,
}

fn compute_fn_closure_targets(program: &CoreProgram, fn_syms: &SymTable) -> Vec<BitSet> {
    compute_fn_closure_targets_with_metrics(program, fn_syms).0
}

fn compute_fn_closure_targets_with_metrics(
    program: &CoreProgram,
    fn_syms: &SymTable,
) -> (Vec<BitSet>, usize, usize) {
    let n = fn_syms.len();
    let mut env_closures = vec![BitSet::with_bits(n); n];
    let mut flow_closures = vec![BitSet::with_bits(n); n];
    let mut ret_closures = vec![BitSet::with_bits(n); n];
    let mut fn_calls: Vec<Vec<ClosureCallEdge>> = vec![Vec::new(); n];
    let mut body_can_return_closure = vec![false; n];

    for f in &program.funcs {
        let fid = fn_syms.get(&f.name).expect("interned").as_usize();
        body_can_return_closure[fid] = !is_scalar_non_closure_expr(&f.body);

        let mut var_clo = BTreeMap::new();
        let mut non_callee_vars = BTreeSet::new();
        let mut bare_escaping = BTreeSet::new();
        let mut all_local = BTreeSet::new();
        collect_local_closure_flow(
            &f.body,
            &mut var_clo,
            &mut non_callee_vars,
            &mut bare_escaping,
            &mut all_local,
        );
        let mut escaping = bare_escaping;
        for (v, t) in var_clo {
            if non_callee_vars.contains(&v) {
                escaping.insert(t);
            }
        }
        for t in &all_local {
            if let Some(tid) = fn_syms.get(t) {
                env_closures[fid].insert(tid.as_usize());
            }
        }
        for t in &escaping {
            if let Some(tid) = fn_syms.get(t) {
                flow_closures[fid].insert(tid.as_usize());
                ret_closures[fid].insert(tid.as_usize());
            }
        }

        let mut edges = Vec::new();
        collect_call_edges_for_closures(&f.body, fn_syms, &mut edges);
        fn_calls[fid] = edges;
    }

    let mut callers_of: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (fid, calls) in fn_calls.iter().enumerate() {
        for edge in calls {
            if callers_of[edge.cid].last() != Some(&fid) {
                callers_of[edge.cid].push(fid);
            }
        }
    }

    let mut ret_dependents: Vec<BitSet> = vec![BitSet::new(); n];
    let mut queue = VecDeque::new();
    let mut in_queue = BitSet::with_bits(n);
    let enqueue = |node: usize, queue: &mut VecDeque<usize>, in_queue: &mut BitSet| {
        if in_queue.insert(node) {
            queue.push_back(node);
        }
    };

    for fid in 0..n {
        if !fn_calls[fid].is_empty()
            || !env_closures[fid].is_empty()
            || !flow_closures[fid].is_empty()
            || !ret_closures[fid].is_empty()
        {
            enqueue(fid, &mut queue, &mut in_queue);
        }
    }

    let mut tmp_set = BitSet::with_bits(n);
    let mut t_ret_union = BitSet::with_bits(n);
    let mut pops = 0usize;
    let mut t_ret_union_merges = 0usize;

    while let Some(fid) = queue.pop_front() {
        in_queue.remove(fid);
        pops += 1;

        let mut fid_env_or_flow_changed = false;
        let mut fid_ret_changed = false;
        let caller_flow_nonempty = !flow_closures[fid].is_empty();

        for edge in &fn_calls[fid] {
            let cid = edge.cid;
            let mut cid_changed = false;
            for &tid in &edge.direct_clos {
                cid_changed |= env_closures[cid].insert(tid);
                cid_changed |= flow_closures[cid].insert(tid);
            }
            if edge.has_opaque_arg && caller_flow_nonempty {
                tmp_set.copy_from(&flow_closures[fid]);
                cid_changed |= env_closures[cid].union_with(&tmp_set);
                cid_changed |= flow_closures[cid].union_with(&tmp_set);
            }
            if cid_changed {
                enqueue(cid, &mut queue, &mut in_queue);
            }
            if !ret_closures[cid].is_empty() {
                tmp_set.copy_from(&ret_closures[cid]);
                fid_env_or_flow_changed |= env_closures[fid].union_with(&tmp_set);
                fid_env_or_flow_changed |= flow_closures[fid].union_with(&tmp_set);
                if body_can_return_closure[fid] {
                    fid_ret_changed |= ret_closures[fid].union_with(&tmp_set);
                }
            }
        }

        if !env_closures[fid].is_empty() {
            let mut has_non_empty_ret = false;
            for tid in env_closures[fid].iter() {
                ret_dependents[tid].insert(fid);
                if !ret_closures[tid].is_empty() {
                    if !has_non_empty_ret {
                        t_ret_union.clear();
                        has_non_empty_ret = true;
                    }
                    t_ret_union.union_with(&ret_closures[tid]);
                }
            }
            if has_non_empty_ret {
                t_ret_union_merges += 1;
                fid_env_or_flow_changed |= env_closures[fid].union_with(&t_ret_union);
                fid_env_or_flow_changed |= flow_closures[fid].union_with(&t_ret_union);
            }
        }

        if fid_env_or_flow_changed || fid_ret_changed {
            enqueue(fid, &mut queue, &mut in_queue);
        }
        if fid_ret_changed {
            for &caller in &callers_of[fid] {
                enqueue(caller, &mut queue, &mut in_queue);
            }
            for dep in ret_dependents[fid].iter() {
                enqueue(dep, &mut queue, &mut in_queue);
            }
        }
    }

    (env_closures, pops, t_ret_union_merges)
}

struct EffectSetTable {
    op_syms: SymTable,
    can_perform: Vec<BitSet>, // fid -> BitSet<OpId>
    reachable: Vec<BitSet>,   // fid -> BitSet<OpId>
    eff_ops: Vec<BitSet>,     // fid -> BitSet<OpId>
}

impl EffectSetTable {
    fn new(n_funcs: usize) -> Self {
        Self {
            op_syms: SymTable::new(),
            can_perform: vec![BitSet::new(); n_funcs],
            reachable: vec![BitSet::new(); n_funcs],
            eff_ops: vec![BitSet::new(); n_funcs],
        }
    }

    #[inline]
    fn bitset_to_names(&self, bs: &BitSet) -> BTreeSet<String> {
        bs.iter()
            .map(|id| self.op_syms.resolve(SymId(id as u32)).to_owned())
            .collect()
    }
}

fn intern_all_effect_ops(program: &CoreProgram, op_syms: &mut SymTable) {
    let mut stack: Vec<&CoreExpr> = Vec::with_capacity(64);
    for f in &program.funcs {
        stack.push(&f.body);
        while let Some(expr) = stack.pop() {
            match expr {
                CoreExpr::Perform { op, args, .. } => {
                    op_syms.intern(op);
                    stack.extend(args);
                }
                CoreExpr::Handle {
                    body,
                    handlers,
                    ret,
                } => {
                    stack.push(body);
                    for h in handlers {
                        op_syms.intern(&h.op);
                        stack.push(&h.body);
                    }
                    if let Some((_, r)) = ret {
                        stack.push(r);
                    }
                }
                CoreExpr::Let { value, body, .. }
                | CoreExpr::LetThunk { value, body, .. }
                | CoreExpr::Join {
                    body, cont: value, ..
                }
                | CoreExpr::While { cond: value, body }
                | CoreExpr::TryCatch {
                    body: value,
                    handler: body,
                    ..
                } => {
                    stack.push(value);
                    stack.push(body);
                }
                CoreExpr::LetRec { bindings, body } => {
                    for b in bindings {
                        stack.push(&b.value);
                    }
                    stack.push(body);
                }
                CoreExpr::Force(e)
                | CoreExpr::Resume(e)
                | CoreExpr::Throw(e)
                | CoreExpr::Assume { body: e, .. }
                | CoreExpr::RecordGet { record: e, .. } => stack.push(e),
                CoreExpr::RecordMake { fields } => {
                    for (_, v) in fields {
                        stack.push(v);
                    }
                }
                CoreExpr::RecordSet { record, value, .. } => {
                    stack.push(record);
                    stack.push(value);
                }
                CoreExpr::Prim { args, .. }
                | CoreExpr::App { args, .. }
                | CoreExpr::BuiltinCall { args, .. }
                | CoreExpr::MakeCon { fields: args, .. }
                | CoreExpr::Closure { captures: args, .. }
                | CoreExpr::HostCall { args, .. }
                | CoreExpr::Jump { args, .. } => stack.extend(args),
                CoreExpr::CallClosure { closure, args, .. } => {
                    stack.push(closure);
                    stack.extend(args);
                }
                CoreExpr::If {
                    cond,
                    then_br,
                    else_br,
                } => {
                    stack.push(cond);
                    stack.push(then_br);
                    stack.push(else_br);
                }
                CoreExpr::Case {
                    scrutinee,
                    alts,
                    default,
                } => {
                    stack.push(scrutinee);
                    for a in alts {
                        stack.push(&a.body);
                    }
                    if let Some(d) = default {
                        stack.push(d);
                    }
                }
                CoreExpr::Var(_)
                | CoreExpr::IntLit(_)
                | CoreExpr::BoolLit(_)
                | CoreExpr::StrLit(_)
                | CoreExpr::HostOpaqueLit { .. }
                | CoreExpr::BigIntLit { .. }
                | CoreExpr::FloatLit(_)
                | CoreExpr::UnitLit
                | CoreExpr::Erased => {}
            }
        }
    }
}

fn fill_closure_ops_for_targets(targets: &BitSet, can_perform: &[BitSet], out: &mut BitSet) {
    out.clear();
    for tid in targets.iter() {
        out.union_with(&can_perform[tid]);
    }
}

fn analyze_program_effects(program: &CoreProgram) -> EffectProgramInfo {
    let mut fn_syms = SymTable::with_capacity(program.funcs.len());
    let mut func_ids = Vec::with_capacity(program.funcs.len());
    for f in &program.funcs {
        func_ids.push(fn_syms.intern(&f.name).as_usize());
    }
    let n = fn_syms.len();
    let fn_closure_targets = compute_fn_closure_targets(program, &fn_syms);

    let mut sets = EffectSetTable::new(n);
    intern_all_effect_ops(program, &mut sets.op_syms);
    let n_ops = sets.op_syms.len();
    let mut closure_ops = BitSet::with_bits(n_ops);
    let mut next_ops = BitSet::with_bits(n_ops);
    let mut scratch: Vec<BitSet> = Vec::new();

    loop {
        let mut changed = false;
        for (fi, f) in program.funcs.iter().enumerate() {
            let fid = func_ids[fi];
            fill_closure_ops_for_targets(
                &fn_closure_targets[fid],
                &sets.can_perform,
                &mut closure_ops,
            );
            next_ops.clear();
            uncaught_ops_in_expr(
                &f.body,
                &sets.op_syms,
                FuncOps::Indexed(&fn_syms, &sets.can_perform),
                &closure_ops,
                &mut next_ops,
                &mut scratch,
            );
            if sets.can_perform[fid] != next_ops {
                sets.can_perform[fid].copy_from(&next_ops);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let mut op_kind_masks = vec![0u8; n_ops];
    let mut op_arities: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n_ops];
    let mut all_handled_ops = BitSet::with_bits(n_ops);
    let empty_caught = BitSet::with_bits(n_ops);
    let mut caught_scratch = Vec::new();

    for (fi, f) in program.funcs.iter().enumerate() {
        let fid = func_ids[fi];
        let fn_targets = &fn_closure_targets[fid];
        fill_closure_ops_for_targets(fn_targets, &sets.can_perform, &mut closure_ops);
        collect_handle_reachability(
            &f.body,
            &empty_caught,
            &fn_syms,
            &sets.op_syms,
            &sets.can_perform,
            fn_targets,
            &closure_ops,
            &mut sets.reachable,
            &mut op_kind_masks,
            &mut op_arities,
            &mut all_handled_ops,
            &mut caught_scratch,
        );
    }

    let mut caller_reach = BitSet::with_bits(n_ops);
    let mut reach_scratch = Vec::new();
    // Propagate handled op reachability across callees inside effectful functions.
    loop {
        let mut changed = false;
        for (fi, f) in program.funcs.iter().enumerate() {
            let fid = func_ids[fi];
            if sets.reachable[fid].is_empty() {
                continue;
            }
            caller_reach.copy_from(&sets.reachable[fid]);
            let fn_targets = &fn_closure_targets[fid];
            fill_closure_ops_for_targets(fn_targets, &sets.can_perform, &mut closure_ops);
            changed |= propagate_reachability_in_expr(
                &f.body,
                &caller_reach,
                &fn_syms,
                &sets.op_syms,
                &sets.can_perform,
                fn_targets,
                &closure_ops,
                &mut sets.reachable,
                &mut reach_scratch,
            );
        }
        if !changed {
            break;
        }
    }

    for &fid in &func_ids {
        if sets.can_perform[fid].is_empty() || sets.reachable[fid].is_empty() {
            continue;
        }
        sets.eff_ops[fid].copy_from(&sets.can_perform[fid]);
        sets.eff_ops[fid].intersect_with(&sets.reachable[fid]);
    }

    let mut bounce_funcs = BitSet::with_bits(n);
    for (fid, ops) in sets.eff_ops.iter().enumerate() {
        if ops.is_empty() {
            continue;
        }
        let needs_bounce = ops.iter().any(|op_id| {
            let has_non_tr = (op_kind_masks[op_id] & OP_KIND_NON_TR_BIT) != 0;
            has_non_tr || op_arities[op_id].len() > 1
        });
        if needs_bounce {
            bounce_funcs.insert(fid);
        }
    }

    loop {
        let mut changed = false;
        for (fi, f) in program.funcs.iter().enumerate() {
            let fid = func_ids[fi];
            let has_bounce_closures = fn_closure_targets[fid]
                .iter()
                .any(|t| bounce_funcs.contains(t));
            if !sets.eff_ops[fid].is_empty()
                && !bounce_funcs.contains(fid)
                && expr_calls_bounce_uncaught(
                    &f.body,
                    &empty_caught,
                    &fn_syms,
                    &sets.op_syms,
                    &bounce_funcs,
                    &sets.eff_ops,
                    has_bounce_closures,
                    &mut caught_scratch,
                )
            {
                bounce_funcs.insert(fid);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let mut fn_bounce_closures = BitSet::with_bits(n);
    for (fid, targets) in fn_closure_targets.iter().enumerate() {
        if targets.iter().any(|t| bounce_funcs.contains(t)) {
            fn_bounce_closures.insert(fid);
        }
    }
    let mut tail_resumptive_funcs = BitSet::with_bits(n);
    for (fid, ops) in sets.eff_ops.iter().enumerate() {
        if !ops.is_empty() && !bounce_funcs.contains(fid) {
            tail_resumptive_funcs.insert(fid);
        }
    }

    // Sort handled op names lexicographically to preserve legacy evidence slot & op_id ordering.
    let mut sorted_handled: Vec<(String, usize)> = all_handled_ops
        .iter()
        .map(|op_id| (sets.op_syms.resolve(SymId(op_id as u32)).to_owned(), op_id))
        .collect();
    sorted_handled.sort_by(|a, b| a.0.cmp(&b.0));

    let mut evidence_slots = Vec::with_capacity(sorted_handled.len());
    let mut op_to_slot = BTreeMap::new();
    let mut op_ids = BTreeMap::new();
    for (slot_index, (op_name, op_id)) in sorted_handled.into_iter().enumerate() {
        let is_tail_resumptive =
            (op_kind_masks[op_id] & OP_KIND_NON_TR_BIT) == 0 && op_arities[op_id].len() <= 1;
        evidence_slots.push(EvidenceSlot {
            op_name: op_name.clone(),
            slot_index,
            is_tail_resumptive,
        });
        op_to_slot.insert(op_name.clone(), slot_index);
        op_ids.insert(op_name, slot_index as i64);
    }

    let tr_op_arities: BTreeMap<String, usize> = op_arities
        .into_iter()
        .enumerate()
        .filter_map(|(op_id, arities)| {
            if arities.len() == 1 {
                let name = sets.op_syms.resolve(SymId(op_id as u32)).to_owned();
                arities.into_iter().next().map(|arity| (name, arity))
            } else {
                None
            }
        })
        .collect();

    let eff_ops: Vec<BTreeSet<String>> = sets
        .eff_ops
        .iter()
        .map(|bs| sets.bitset_to_names(bs))
        .collect();

    EffectProgramInfo {
        fn_syms,
        eff_ops,
        tr_op_arities,
        tail_resumptive_funcs,
        bounce_funcs,
        op_ids,
        fn_bounce_closures,
        evidence_slots,
        op_to_slot,
    }
}

const OP_KIND_NON_TR_BIT: u8 = 1 << 0;

#[derive(Clone, Copy)]
enum FuncOps<'a> {
    Map(&'a BTreeMap<String, BitSet>),
    Indexed(&'a SymTable, &'a [BitSet]),
}

impl<'a> FuncOps<'a> {
    #[inline]
    fn get(self, name: &str) -> Option<&'a BitSet> {
        match self {
            Self::Map(m) => m.get(name),
            Self::Indexed(syms, ops) => syms.get(name).map(|id| &ops[id.as_usize()]),
        }
    }
}

fn uncaught_ops_in_expr_names(
    expr: &CoreExpr,
    func_ops: &BTreeMap<String, BTreeSet<String>>,
    closure_ops: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut op_syms = SymTable::new();
    let mut fn_ops_bs = BTreeMap::new();
    for (fname, ops) in func_ops {
        let mut bs = BitSet::new();
        for op in ops {
            bs.insert(op_syms.intern(op).as_usize());
        }
        fn_ops_bs.insert(fname.clone(), bs);
    }
    let mut clos_bs = BitSet::new();
    for op in closure_ops {
        clos_bs.insert(op_syms.intern(op).as_usize());
    }
    let mut out = BitSet::new();
    let mut scratch = Vec::new();
    uncaught_ops_in_expr(
        expr,
        &op_syms,
        FuncOps::Map(&fn_ops_bs),
        &clos_bs,
        &mut out,
        &mut scratch,
    );
    out.iter()
        .filter(|&id| id < op_syms.len())
        .map(|id| op_syms.resolve(SymId(id as u32)).to_owned())
        .collect()
}

fn uncaught_ops_in_expr(
    expr: &CoreExpr,
    op_syms: &SymTable,
    func_ops: FuncOps<'_>,
    closure_ops: &BitSet,
    out: &mut BitSet,
    scratch: &mut Vec<BitSet>,
) {
    match expr {
        CoreExpr::Perform { op, args, .. } => {
            if let Some(id) = op_syms.get(op) {
                out.insert(id.as_usize());
            }
            for a in args {
                uncaught_ops_in_expr(a, op_syms, func_ops, closure_ops, out, scratch);
            }
        }
        CoreExpr::App { func, args, .. } => {
            if let Some(ops) = func_ops.get(func) {
                out.union_with(ops);
            }
            for a in args {
                uncaught_ops_in_expr(a, op_syms, func_ops, closure_ops, out, scratch);
            }
        }
        CoreExpr::Closure { captures, .. } => {
            for c in captures {
                uncaught_ops_in_expr(c, op_syms, func_ops, closure_ops, out, scratch);
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            uncaught_ops_in_expr(closure, op_syms, func_ops, closure_ops, out, scratch);
            for a in args {
                uncaught_ops_in_expr(a, op_syms, func_ops, closure_ops, out, scratch);
            }
            out.union_with(closure_ops);
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            if is_valid_single_shot_handle(handlers) {
                let mut body_ops = scratch.pop().unwrap_or_default();
                body_ops.clear();
                uncaught_ops_in_expr(body, op_syms, func_ops, closure_ops, &mut body_ops, scratch);
                for h in handlers {
                    if let Some(id) = op_syms.get(&h.op) {
                        body_ops.remove(id.as_usize());
                    }
                    uncaught_ops_in_expr(&h.body, op_syms, func_ops, closure_ops, out, scratch);
                }
                out.union_with(&body_ops);
                scratch.push(body_ops);
                if let Some((_, r)) = ret {
                    uncaught_ops_in_expr(r, op_syms, func_ops, closure_ops, out, scratch);
                }
            }
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            uncaught_ops_in_expr(value, op_syms, func_ops, closure_ops, out, scratch);
            uncaught_ops_in_expr(body, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                uncaught_ops_in_expr(&b.value, op_syms, func_ops, closure_ops, out, scratch);
            }
            uncaught_ops_in_expr(body, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            uncaught_ops_in_expr(e, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::Throw(e) => {
            uncaught_ops_in_expr(e, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::While { cond, body } => {
            uncaught_ops_in_expr(cond, op_syms, func_ops, closure_ops, out, scratch);
            uncaught_ops_in_expr(body, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            uncaught_ops_in_expr(body, op_syms, func_ops, closure_ops, out, scratch);
            uncaught_ops_in_expr(handler, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                uncaught_ops_in_expr(a, op_syms, func_ops, closure_ops, out, scratch);
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            uncaught_ops_in_expr(cond, op_syms, func_ops, closure_ops, out, scratch);
            uncaught_ops_in_expr(then_br, op_syms, func_ops, closure_ops, out, scratch);
            uncaught_ops_in_expr(else_br, op_syms, func_ops, closure_ops, out, scratch);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            uncaught_ops_in_expr(scrutinee, op_syms, func_ops, closure_ops, out, scratch);
            for a in alts {
                uncaught_ops_in_expr(&a.body, op_syms, func_ops, closure_ops, out, scratch);
            }
            if let Some(d) = default {
                uncaught_ops_in_expr(d, op_syms, func_ops, closure_ops, out, scratch);
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_handle_reachability(
    expr: &CoreExpr,
    caught: &BitSet,
    fn_syms: &SymTable,
    op_syms: &SymTable,
    can_perform: &[BitSet],
    closure_targets: &BitSet,
    closure_ops: &BitSet,
    reachable: &mut [BitSet],
    op_kind_masks: &mut [u8],
    op_arities: &mut [BTreeSet<usize>],
    all_handled_ops: &mut BitSet,
    caught_scratch: &mut Vec<BitSet>,
) {
    match expr {
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            if !is_valid_single_shot_handle(handlers) {
                return;
            }
            let mut inner_caught = caught_scratch.pop().unwrap_or_default();
            inner_caught.copy_from(caught);
            for h in handlers {
                if let Some(op_id) = op_syms.get(&h.op).map(|id| id.as_usize()) {
                    all_handled_ops.insert(op_id);
                    inner_caught.insert(op_id);
                    let eff_kind = if is_single_shot_tr_handler(h) {
                        op_arities[op_id].insert(h.params.len());
                        HandlerKind::TailResumptive
                    } else {
                        h.kind
                    };
                    if eff_kind != HandlerKind::TailResumptive {
                        op_kind_masks[op_id] |= OP_KIND_NON_TR_BIT;
                    }
                }
                collect_handle_reachability(
                    &h.body,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
            collect_handle_reachability(
                body,
                &inner_caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
            caught_scratch.push(inner_caught);
            if let Some((_, r)) = ret {
                collect_handle_reachability(
                    r,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
        }
        CoreExpr::App { func, args, .. }
        | CoreExpr::Closure {
            func,
            captures: args,
        } => {
            if let Some(fid) = fn_syms.get(func) {
                let fidx = fid.as_usize();
                for op_id in can_perform[fidx].iter() {
                    if caught.contains(op_id) {
                        reachable[fidx].insert(op_id);
                    }
                }
            }
            for a in args {
                collect_handle_reachability(
                    a,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            for target in closure_targets.iter() {
                for op_id in can_perform[target].iter() {
                    if caught.contains(op_id) && closure_ops.contains(op_id) {
                        reachable[target].insert(op_id);
                    }
                }
            }
            collect_handle_reachability(
                closure,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
            for a in args {
                collect_handle_reachability(
                    a,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            collect_handle_reachability(
                value,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
            collect_handle_reachability(
                body,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                collect_handle_reachability(
                    &b.value,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
            collect_handle_reachability(
                body,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            collect_handle_reachability(
                e,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
        }
        CoreExpr::Throw(e) => {
            collect_handle_reachability(
                e,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
        }
        CoreExpr::While { cond, body } => {
            collect_handle_reachability(
                cond,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
            collect_handle_reachability(
                body,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            collect_handle_reachability(
                body,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
            collect_handle_reachability(
                handler,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                collect_handle_reachability(
                    a,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            for sub in [cond, then_br, else_br] {
                collect_handle_reachability(
                    sub,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_handle_reachability(
                scrutinee,
                caught,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                op_kind_masks,
                op_arities,
                all_handled_ops,
                caught_scratch,
            );
            for a in alts {
                collect_handle_reachability(
                    &a.body,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
            if let Some(d) = default {
                collect_handle_reachability(
                    d,
                    caught,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    op_kind_masks,
                    op_arities,
                    all_handled_ops,
                    caught_scratch,
                );
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn propagate_reachability_in_expr(
    expr: &CoreExpr,
    caller_reach: &BitSet,
    fn_syms: &SymTable,
    op_syms: &SymTable,
    can_perform: &[BitSet],
    closure_targets: &BitSet,
    closure_ops: &BitSet,
    reachable: &mut [BitSet],
    reach_scratch: &mut Vec<BitSet>,
) -> bool {
    let mut changed = false;
    match expr {
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            if !is_valid_single_shot_handle(handlers) {
                return false;
            }
            let mut inner_reach = reach_scratch.pop().unwrap_or_default();
            inner_reach.copy_from(caller_reach);
            for h in handlers {
                if let Some(op_id) = op_syms.get(&h.op) {
                    inner_reach.remove(op_id.as_usize());
                }
                changed |= propagate_reachability_in_expr(
                    &h.body,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
            changed |= propagate_reachability_in_expr(
                body,
                &inner_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
            reach_scratch.push(inner_reach);
            if let Some((_, r)) = ret {
                changed |= propagate_reachability_in_expr(
                    r,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
        }
        CoreExpr::App { func, args, .. }
        | CoreExpr::Closure {
            func,
            captures: args,
        } => {
            if let Some(fid) = fn_syms.get(func) {
                let fidx = fid.as_usize();
                for op_id in can_perform[fidx].iter() {
                    if caller_reach.contains(op_id) {
                        changed |= reachable[fidx].insert(op_id);
                    }
                }
            }
            for a in args {
                changed |= propagate_reachability_in_expr(
                    a,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            for target in closure_targets.iter() {
                for op_id in can_perform[target].iter() {
                    if caller_reach.contains(op_id) && closure_ops.contains(op_id) {
                        changed |= reachable[target].insert(op_id);
                    }
                }
            }
            changed |= propagate_reachability_in_expr(
                closure,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
            for a in args {
                changed |= propagate_reachability_in_expr(
                    a,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            changed |= propagate_reachability_in_expr(
                value,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
            changed |= propagate_reachability_in_expr(
                body,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                changed |= propagate_reachability_in_expr(
                    &b.value,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
            changed |= propagate_reachability_in_expr(
                body,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            changed |= propagate_reachability_in_expr(
                e,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
        }
        CoreExpr::Throw(e) => {
            changed |= propagate_reachability_in_expr(
                e,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
        }
        CoreExpr::While { cond, body } => {
            changed |= propagate_reachability_in_expr(
                cond,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
            changed |= propagate_reachability_in_expr(
                body,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            changed |= propagate_reachability_in_expr(
                body,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
            changed |= propagate_reachability_in_expr(
                handler,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                changed |= propagate_reachability_in_expr(
                    a,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            for sub in [cond, then_br, else_br] {
                changed |= propagate_reachability_in_expr(
                    sub,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            changed |= propagate_reachability_in_expr(
                scrutinee,
                caller_reach,
                fn_syms,
                op_syms,
                can_perform,
                closure_targets,
                closure_ops,
                reachable,
                reach_scratch,
            );
            for a in alts {
                changed |= propagate_reachability_in_expr(
                    &a.body,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
            if let Some(d) = default {
                changed |= propagate_reachability_in_expr(
                    d,
                    caller_reach,
                    fn_syms,
                    op_syms,
                    can_perform,
                    closure_targets,
                    closure_ops,
                    reachable,
                    reach_scratch,
                );
            }
        }
        _ => {}
    }
    changed
}

#[allow(clippy::too_many_arguments)]
fn expr_calls_bounce_uncaught(
    expr: &CoreExpr,
    caught: &BitSet,
    fn_syms: &SymTable,
    op_syms: &SymTable,
    bounce_funcs: &BitSet,
    eff_ops: &[BitSet],
    has_bounce_closures: bool,
    caught_scratch: &mut Vec<BitSet>,
) -> bool {
    match expr {
        CoreExpr::App { func, args, .. } => {
            (fn_syms.get(func).is_some_and(|id| {
                let fid = id.as_usize();
                bounce_funcs.contains(fid)
                    && !eff_ops[fid].is_empty()
                    && !eff_ops[fid].is_subset(caught)
            })) || args.iter().any(|a| {
                expr_calls_bounce_uncaught(
                    a,
                    caught,
                    fn_syms,
                    op_syms,
                    bounce_funcs,
                    eff_ops,
                    has_bounce_closures,
                    caught_scratch,
                )
            })
        }
        CoreExpr::Closure { func, captures } => {
            (fn_syms.get(func).is_some_and(|id| {
                let fid = id.as_usize();
                bounce_funcs.contains(fid)
                    && !eff_ops[fid].is_empty()
                    && !eff_ops[fid].is_subset(caught)
            })) || captures.iter().any(|c| {
                expr_calls_bounce_uncaught(
                    c,
                    caught,
                    fn_syms,
                    op_syms,
                    bounce_funcs,
                    eff_ops,
                    has_bounce_closures,
                    caught_scratch,
                )
            })
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            has_bounce_closures
                || expr_calls_bounce_uncaught(
                    closure,
                    caught,
                    fn_syms,
                    op_syms,
                    bounce_funcs,
                    eff_ops,
                    has_bounce_closures,
                    caught_scratch,
                )
                || args.iter().any(|a| {
                    expr_calls_bounce_uncaught(
                        a,
                        caught,
                        fn_syms,
                        op_syms,
                        bounce_funcs,
                        eff_ops,
                        has_bounce_closures,
                        caught_scratch,
                    )
                })
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut inner = caught_scratch.pop().unwrap_or_default();
            inner.copy_from(caught);
            for h in handlers {
                if let Some(op_id) = op_syms.get(&h.op) {
                    inner.insert(op_id.as_usize());
                }
                if expr_calls_bounce_uncaught(
                    &h.body,
                    caught,
                    fn_syms,
                    op_syms,
                    bounce_funcs,
                    eff_ops,
                    has_bounce_closures,
                    caught_scratch,
                ) {
                    caught_scratch.push(inner);
                    return true;
                }
            }
            if let Some((_, r)) = ret
                && expr_calls_bounce_uncaught(
                    r,
                    caught,
                    fn_syms,
                    op_syms,
                    bounce_funcs,
                    eff_ops,
                    has_bounce_closures,
                    caught_scratch,
                )
            {
                caught_scratch.push(inner);
                return true;
            }
            let res = expr_calls_bounce_uncaught(
                body,
                &inner,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            );
            caught_scratch.push(inner);
            res
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            expr_calls_bounce_uncaught(
                value,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || expr_calls_bounce_uncaught(
                body,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            )
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| {
                expr_calls_bounce_uncaught(
                    &b.value,
                    caught,
                    fn_syms,
                    op_syms,
                    bounce_funcs,
                    eff_ops,
                    has_bounce_closures,
                    caught_scratch,
                )
            }) || expr_calls_bounce_uncaught(
                body,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            )
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            expr_calls_bounce_uncaught(
                e,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            )
        }
        CoreExpr::Throw(e) => expr_calls_bounce_uncaught(
            e,
            caught,
            fn_syms,
            op_syms,
            bounce_funcs,
            eff_ops,
            has_bounce_closures,
            caught_scratch,
        ),
        CoreExpr::While { cond, body } => {
            expr_calls_bounce_uncaught(
                cond,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || expr_calls_bounce_uncaught(
                body,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            )
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            expr_calls_bounce_uncaught(
                body,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || expr_calls_bounce_uncaught(
                handler,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            )
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => args.iter().any(|a| {
            expr_calls_bounce_uncaught(
                a,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            )
        }),
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            expr_calls_bounce_uncaught(
                cond,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || expr_calls_bounce_uncaught(
                then_br,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || expr_calls_bounce_uncaught(
                else_br,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            )
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            expr_calls_bounce_uncaught(
                scrutinee,
                caught,
                fn_syms,
                op_syms,
                bounce_funcs,
                eff_ops,
                has_bounce_closures,
                caught_scratch,
            ) || alts.iter().any(|a| {
                expr_calls_bounce_uncaught(
                    &a.body,
                    caught,
                    fn_syms,
                    op_syms,
                    bounce_funcs,
                    eff_ops,
                    has_bounce_closures,
                    caught_scratch,
                )
            }) || default.as_deref().is_some_and(|d| {
                expr_calls_bounce_uncaught(
                    d,
                    caught,
                    fn_syms,
                    op_syms,
                    bounce_funcs,
                    eff_ops,
                    has_bounce_closures,
                    caught_scratch,
                )
            })
        }
        _ => false,
    }
}

#[derive(Clone)]
struct EvidenceEnv {
    ev_vec: Option<String>,
    active_ops: BTreeMap<String, usize>,
}

fn ensure_evidence_vec_ctor(ctors: &mut BTreeMap<String, CtorInfo>, slot_count: usize) {
    if slot_count == 0 {
        return;
    }
    let field_names: Vec<String> = (0..slot_count).map(|i| format!("slot_{i}")).collect();
    let field_name_refs: Vec<&str> = field_names.iter().map(String::as_str).collect();
    let field_types = vec![ValType::Unknown; slot_count];
    crate::builtins::insert_ctor(
        ctors,
        None,
        "__EvidenceVec",
        TAG_EVIDENCE_VEC,
        &field_name_refs,
        &field_types,
    );
}

fn lower_tail_resumptive_cross_fn(
    program: &mut CoreProgram,
    info: &EffectProgramInfo,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
    stats: &mut OptimizationStats,
) {
    ensure_evidence_vec_ctor(&mut program.ctors, info.evidence_slots.len());

    for func in &mut program.funcs {
        if info.ops(&func.name).is_none() || !info.is_tr(&func.name) {
            continue;
        }
        let mut new_params = vec!["__ev_vec".to_owned()];
        let mut new_types = vec![ValType::HeapPtr];
        new_params.append(&mut func.params);
        new_types.append(&mut func.param_types);
        func.params = new_params;
        func.param_types = new_types;
        if !func.erased_params.is_empty() {
            func.erased_params = func.erased_params.iter().map(|i| i + 1).collect();
        }
        if !func.unique_params.is_empty() {
            func.unique_params = func.unique_params.iter().map(|i| i + 1).collect();
        }
    }

    for func in &mut program.funcs {
        let mut active_ops = BTreeMap::new();
        let ev_vec = if info.is_tr(&func.name)
            && let Some(ops) = info.ops(&func.name)
        {
            for op in ops {
                let param_len = info.tr_op_arities.get(op).copied().unwrap_or(0);
                active_ops.insert(op.clone(), param_len);
            }
            Some("__ev_vec".to_owned())
        } else {
            None
        };
        let ev_env = EvidenceEnv { ev_vec, active_ops };
        func.body = rewrite_tr_evidence(
            std::mem::replace(&mut func.body, CoreExpr::UnitLit),
            &ev_env,
            info,
            fresh,
            lifted,
            top_fns,
            stats,
        );
    }
}

fn build_evidence_vector_binding(
    outer_vec: Option<&str>,
    ev_vec_var: String,
    overrides: &BTreeMap<usize, CoreExpr>,
    slot_count: usize,
    body: CoreExpr,
    fresh: &mut usize,
) -> CoreExpr {
    if let Some(outer_name) = outer_vec {
        let outer_bindings: Vec<String> = (0..slot_count)
            .map(|_| {
                let id = *fresh;
                *fresh += 1;
                format!("__ev_outer_{id}")
            })
            .collect();
        let fields: Vec<CoreExpr> = (0..slot_count)
            .map(|idx| {
                overrides
                    .get(&idx)
                    .cloned()
                    .unwrap_or_else(|| CoreExpr::Var(outer_bindings[idx].clone()))
            })
            .collect();
        let let_vec = CoreExpr::Let {
            name: ev_vec_var,
            value: Box::new(CoreExpr::MakeCon {
                tag: TAG_EVIDENCE_VEC,
                ctor_name: "__EvidenceVec".to_owned(),
                fields,
            }),
            body: Box::new(body),
            purity: Purity::TotalPure,
        };
        CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Var(outer_name.to_owned())),
            alts: vec![CoreAlt {
                tag: TAG_EVIDENCE_VEC,
                ctor_name: "__EvidenceVec".to_owned(),
                bindings: outer_bindings,
                body: let_vec,
            }],
            default: None,
        }
    } else {
        let fields: Vec<CoreExpr> = (0..slot_count)
            .map(|idx| overrides.get(&idx).cloned().unwrap_or(CoreExpr::IntLit(0)))
            .collect();
        CoreExpr::Let {
            name: ev_vec_var,
            value: Box::new(CoreExpr::MakeCon {
                tag: TAG_EVIDENCE_VEC,
                ctor_name: "__EvidenceVec".to_owned(),
                fields,
            }),
            body: Box::new(body),
            purity: Purity::TotalPure,
        }
    }
}

fn rewrite_tr_evidence(
    expr: CoreExpr,
    ev_env: &EvidenceEnv,
    info: &EffectProgramInfo,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
    stats: &mut OptimizationStats,
) -> CoreExpr {
    match expr {
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            if !is_valid_single_shot_handle(&handlers) {
                return CoreExpr::Handle {
                    body,
                    handlers,
                    ret,
                };
            }
            let rewritten_handlers: Vec<CoreHandler> = handlers
                .into_iter()
                .map(|h| CoreHandler {
                    op: h.op,
                    params: h.params,
                    kind: h.kind,
                    body: rewrite_tr_evidence(h.body, ev_env, info, fresh, lifted, top_fns, stats),
                })
                .collect();
            let rewritten_ret = ret.map(|(v, b)| {
                (
                    v,
                    Box::new(rewrite_tr_evidence(
                        *b, ev_env, info, fresh, lifted, top_fns, stats,
                    )),
                )
            });

            let calls_tr =
                expr_calls_any_in_bitset(&body, &info.fn_syms, &info.tail_resumptive_funcs);
            if !calls_tr {
                let mut shadowed_env = ev_env.clone();
                for h in &rewritten_handlers {
                    shadowed_env.active_ops.remove(&h.op);
                }
                let rewritten_body =
                    rewrite_tr_evidence(*body, &shadowed_env, info, fresh, lifted, top_fns, stats);
                return CoreExpr::Handle {
                    body: Box::new(rewritten_body),
                    handlers: rewritten_handlers,
                    ret: rewritten_ret,
                };
            }

            let mut overrides = BTreeMap::new();
            let mut inner_env = ev_env.clone();
            let ev_vec_id = *fresh;
            *fresh += 1;
            let ev_vec_var = format!("__ev_vec_{ev_vec_id}");
            inner_env.ev_vec = Some(ev_vec_var.clone());

            for h in &rewritten_handlers {
                if is_single_shot_tr_handler(h) {
                    let ev_clo = lift_tr_evidence_closure(h, fresh, lifted, top_fns);
                    if let Some(&slot_idx) = info.op_to_slot.get(&h.op) {
                        overrides.insert(slot_idx, ev_clo);
                    }
                    inner_env.active_ops.insert(h.op.clone(), h.params.len());
                } else {
                    inner_env.active_ops.remove(&h.op);
                }
            }
            let rewritten_body =
                rewrite_tr_evidence(*body, &inner_env, info, fresh, lifted, top_fns, stats);
            let mut wrapped_body = build_evidence_vector_binding(
                ev_env.ev_vec.as_deref(),
                ev_vec_var,
                &overrides,
                info.evidence_slots.len(),
                rewritten_body,
                fresh,
            );

            let all_tr = rewritten_handlers.iter().all(is_single_shot_tr_handler);
            let calls_bounce =
                expr_calls_any_in_bitset(&wrapped_body, &info.fn_syms, &info.bounce_funcs);
            if all_tr && !calls_bounce {
                stats.tail_resumptive_handlers += 1;
                wrapped_body = inline_tail_resumptive(wrapped_body, &rewritten_handlers, fresh);
                return wrap_ret(wrapped_body, rewritten_ret);
            }
            CoreExpr::Handle {
                body: Box::new(wrapped_body),
                handlers: rewritten_handlers,
                ret: rewritten_ret,
            }
        }
        CoreExpr::Perform { eff, op, args } => {
            let new_args: Vec<CoreExpr> = args
                .into_iter()
                .map(|a| rewrite_tr_evidence(a, ev_env, info, fresh, lifted, top_fns, stats))
                .collect();
            if let Some(&param_len) = ev_env.active_ops.get(&op)
                && let Some(ev_vec_var) = &ev_env.ev_vec
                && let Some(&slot_idx) = info.op_to_slot.get(&op)
            {
                lower_tr_evidence_perform_slot(
                    eff, op, new_args, ev_vec_var, slot_idx, param_len, fresh,
                )
            } else {
                CoreExpr::Perform {
                    eff,
                    op,
                    args: new_args,
                }
            }
        }
        CoreExpr::App {
            func,
            args,
            is_tail,
        } if info.is_tr(&func) => {
            let new_args: Vec<CoreExpr> = args
                .into_iter()
                .map(|a| rewrite_tr_evidence(a, ev_env, info, fresh, lifted, top_fns, stats))
                .collect();
            let needed = info.ops(&func).expect("tr func has ops");
            if let Some(missing) = needed
                .iter()
                .find(|op| !ev_env.active_ops.contains_key(*op))
            {
                return CoreExpr::Perform {
                    eff: None,
                    op: missing.clone(),
                    args: Vec::new(),
                };
            }
            let ev_vec_var = ev_env
                .ev_vec
                .as_ref()
                .expect("active_ops non-empty implies ev_vec");
            let mut full_args = Vec::with_capacity(1 + new_args.len());
            full_args.push(CoreExpr::Var(ev_vec_var.clone()));
            full_args.extend(new_args);
            CoreExpr::App {
                func,
                args: full_args,
                is_tail,
            }
        }
        CoreExpr::Closure { func, captures } if info.is_tr(&func) => {
            let new_caps: Vec<CoreExpr> = captures
                .into_iter()
                .map(|c| rewrite_tr_evidence(c, ev_env, info, fresh, lifted, top_fns, stats))
                .collect();
            let needed = info.ops(&func).expect("tr func has ops");
            if let Some(missing) = needed
                .iter()
                .find(|op| !ev_env.active_ops.contains_key(*op))
            {
                return CoreExpr::Perform {
                    eff: None,
                    op: missing.clone(),
                    args: Vec::new(),
                };
            }
            let ev_vec_var = ev_env
                .ev_vec
                .as_ref()
                .expect("active_ops non-empty implies ev_vec");
            let mut full_caps = Vec::with_capacity(1 + new_caps.len());
            full_caps.push(CoreExpr::Var(ev_vec_var.clone()));
            full_caps.extend(new_caps);
            CoreExpr::Closure {
                func,
                captures: full_caps,
            }
        }
        other => map_expr_children(other, &mut |child| {
            rewrite_tr_evidence(child, ev_env, info, fresh, lifted, top_fns, stats)
        }),
    }
}

fn lower_tr_evidence_perform_slot(
    eff: Option<String>,
    op: String,
    args: Vec<CoreExpr>,
    ev_vec_var: &str,
    slot_idx: usize,
    param_len: usize,
    fresh: &mut usize,
) -> CoreExpr {
    if args.len() < param_len {
        return CoreExpr::Perform { eff, op, args };
    }
    let mut bindings = Vec::with_capacity(slot_idx + 1);
    for _ in 0..slot_idx {
        let id = *fresh;
        *fresh += 1;
        bindings.push(format!("__ev_unused_{id}"));
    }
    let clo_id = *fresh;
    *fresh += 1;
    let clo_var = format!("__ev_clo_{clo_id}");
    bindings.push(clo_var.clone());

    let call = lower_tr_evidence_perform(eff, op, args, CoreExpr::Var(clo_var), param_len, fresh);
    CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Var(ev_vec_var.to_owned())),
        alts: vec![CoreAlt {
            tag: TAG_EVIDENCE_VEC,
            ctor_name: "__EvidenceVec".to_owned(),
            bindings,
            body: call,
        }],
        default: None,
    }
}

fn lower_tr_evidence_perform(
    eff: Option<String>,
    op: String,
    args: Vec<CoreExpr>,
    ev_clo: CoreExpr,
    param_len: usize,
    fresh: &mut usize,
) -> CoreExpr {
    if args.len() < param_len {
        return CoreExpr::Perform { eff, op, args };
    }
    if param_len == 0 {
        if args.is_empty() {
            return CoreExpr::CallClosure {
                closure: Box::new(ev_clo),
                args: vec![CoreExpr::UnitLit],
                is_tail: false,
            };
        }
        if args.len() == 1 {
            return CoreExpr::CallClosure {
                closure: Box::new(ev_clo),
                args,
                is_tail: false,
            };
        }
        let mut out = CoreExpr::CallClosure {
            closure: Box::new(ev_clo),
            args: vec![CoreExpr::UnitLit],
            is_tail: false,
        };
        for a in args.into_iter().rev() {
            let id = *fresh;
            *fresh += 1;
            out = CoreExpr::Let {
                name: format!("__tr_unused_{id}"),
                value: Box::new(a),
                body: Box::new(out),
                purity: Purity::TotalPure,
            };
        }
        return out;
    }
    if args.len() == param_len {
        return CoreExpr::CallClosure {
            closure: Box::new(ev_clo),
            args,
            is_tail: false,
        };
    }
    let mut bindings = Vec::with_capacity(args.len());
    let mut head_vars = Vec::with_capacity(param_len);
    for (idx, a) in args.into_iter().enumerate() {
        let id = *fresh;
        *fresh += 1;
        if idx < param_len {
            let v = format!("__tr_arg_{id}");
            head_vars.push(CoreExpr::Var(v.clone()));
            bindings.push((v, a));
        } else {
            bindings.push((format!("__tr_unused_{id}"), a));
        }
    }
    let mut out = CoreExpr::CallClosure {
        closure: Box::new(ev_clo),
        args: head_vars,
        is_tail: false,
    };
    for (name, val) in bindings.into_iter().rev() {
        out = CoreExpr::Let {
            name,
            value: Box::new(val),
            body: Box::new(out),
            purity: Purity::TotalPure,
        };
    }
    out
}

fn lift_tr_evidence_closure(
    h: &CoreHandler,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) -> CoreExpr {
    let CoreExpr::Resume(val) = &h.body else {
        unreachable!("lift_tr_evidence_closure called on non-TailResumptive handler");
    };
    let mut fv = BTreeSet::new();
    collect_free_vars(val, &mut fv);
    for p in &h.params {
        fv.remove(p);
    }
    for tf in top_fns.iter() {
        fv.remove(tf);
    }
    let captures: Vec<String> = fv.into_iter().collect();

    let id = *fresh;
    *fresh += 1;
    let fn_name = format!("__ev_h_{id}");
    let mut params = captures.clone();
    if h.params.is_empty() {
        params.push(format!("__ev_unit_{id}"));
    } else {
        params.extend(h.params.iter().cloned());
    }
    let param_types = vec![ValType::Unknown; params.len()];
    let body = (**val).clone();
    top_fns.insert(fn_name.clone());
    lifted.push(CoreFunc {
        name: fn_name.clone(),
        is_pub: false,
        params,
        param_types,
        ret_type: ValType::Unknown,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: infer_expr_purity(&body),
        body,
    });
    CoreExpr::Closure {
        func: fn_name,
        captures: captures.into_iter().map(CoreExpr::Var).collect(),
    }
}

fn expr_calls_any_in_bitset(root: &CoreExpr, fn_syms: &SymTable, targets: &BitSet) -> bool {
    if targets.is_empty() {
        return false;
    }
    let mut stack: Vec<&CoreExpr> = vec![root];
    while let Some(expr) = stack.pop() {
        match expr {
            CoreExpr::App { func, args, .. } => {
                if let Some(id) = fn_syms.get(func)
                    && targets.contains(id.as_usize())
                {
                    return true;
                }
                stack.extend(args);
            }
            CoreExpr::Closure { func, captures } => {
                if let Some(id) = fn_syms.get(func)
                    && targets.contains(id.as_usize())
                {
                    return true;
                }
                stack.extend(captures);
            }
            CoreExpr::Let { value, body, .. }
            | CoreExpr::LetThunk { value, body, .. }
            | CoreExpr::Join {
                body, cont: value, ..
            } => {
                stack.push(value);
                stack.push(body);
            }
            CoreExpr::LetRec { bindings, body } => {
                for b in bindings {
                    stack.push(&b.value);
                }
                stack.push(body);
            }
            CoreExpr::Force(e)
            | CoreExpr::Resume(e)
            | CoreExpr::Assume { body: e, .. }
            | CoreExpr::Throw(e) => stack.push(e),
            CoreExpr::While { cond, body } => {
                stack.push(cond);
                stack.push(body);
            }
            CoreExpr::TryCatch { body, handler, .. } => {
                stack.push(body);
                stack.push(handler);
            }
            CoreExpr::Prim { args, .. }
            | CoreExpr::MakeCon { fields: args, .. }
            | CoreExpr::BuiltinCall { args, .. }
            | CoreExpr::HostCall { args, .. }
            | CoreExpr::Perform { args, .. }
            | CoreExpr::Jump { args, .. } => stack.extend(args),
            CoreExpr::CallClosure { closure, args, .. } => {
                stack.push(closure);
                stack.extend(args);
            }
            CoreExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push(cond);
                stack.push(then_br);
                stack.push(else_br);
            }
            CoreExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                stack.push(scrutinee);
                for a in alts {
                    stack.push(&a.body);
                }
                if let Some(d) = default {
                    stack.push(d);
                }
            }
            CoreExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                stack.push(body);
                for h in handlers {
                    stack.push(&h.body);
                }
                if let Some((_, r)) = ret {
                    stack.push(r);
                }
            }
            _ => {}
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn emit_bounce_handle_for_outer(
    body: CoreExpr,
    handlers: &[CoreHandler],
    ret: Option<(String, Box<CoreExpr>)>,
    in_bounce_fn: bool,
    fn_has_bounce_closures: bool,
    handled_ops: &BTreeSet<String>,
    outer_ops: &BTreeSet<String>,
    func_ops: &mut BTreeMap<String, BTreeSet<String>>,
    info: &EffectProgramInfo,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
    bounce_returning_funcs: &mut BTreeSet<String>,
    handle_dispatch_funcs: &mut BTreeSet<String>,
) -> CoreExpr {
    let empty_closures = BTreeSet::new();
    let closure_ops = if fn_has_bounce_closures {
        outer_ops
    } else {
        &empty_closures
    };
    let mut remaining = uncaught_ops_in_expr_names(&body, func_ops, closure_ops);
    for op in handled_ops {
        remaining.remove(op);
    }
    for h in handlers {
        remaining.extend(uncaught_ops_in_expr_names(&h.body, func_ops, closure_ops));
    }
    if let Some((_, r)) = &ret {
        remaining.extend(uncaught_ops_in_expr_names(r, func_ops, closure_ops));
    }
    let emit_bounce = in_bounce_fn || !remaining.is_disjoint(outer_ops);
    let lowered = lower_handle_on_bounce(
        body,
        handlers,
        ret,
        emit_bounce,
        fn_has_bounce_closures,
        info,
        fresh,
        lifted,
        top_fns,
        bounce_returning_funcs,
        handle_dispatch_funcs,
    );
    if emit_bounce && let CoreExpr::App { ref func, .. } = lowered {
        func_ops.insert(func.clone(), remaining);
    }
    lowered
}

#[allow(clippy::too_many_arguments)]
fn lower_handles_in_expr(
    expr: CoreExpr,
    info: &EffectProgramInfo,
    in_bounce_fn: bool,
    fn_has_bounce_closures: bool,
    outer_ops: &BTreeSet<String>,
    func_ops: &mut BTreeMap<String, BTreeSet<String>>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
    bounce_returning_funcs: &mut BTreeSet<String>,
    handle_dispatch_funcs: &mut BTreeSet<String>,
    used_bounce: &mut bool,
    stats: &mut OptimizationStats,
) -> CoreExpr {
    match expr {
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            if !is_valid_single_shot_handle(&handlers) {
                return CoreExpr::Handle {
                    body,
                    handlers,
                    ret,
                };
            }
            let mut next_outer = outer_ops.clone();
            for h in &handlers {
                next_outer.insert(h.op.clone());
            }
            let body = Box::new(lower_handles_in_expr(
                *body,
                info,
                in_bounce_fn,
                fn_has_bounce_closures,
                &next_outer,
                func_ops,
                fresh,
                lifted,
                top_fns,
                bounce_returning_funcs,
                handle_dispatch_funcs,
                used_bounce,
                stats,
            ));
            let handlers: Vec<CoreHandler> = handlers
                .into_iter()
                .map(|h| CoreHandler {
                    op: h.op,
                    params: h.params,
                    kind: h.kind,
                    body: lower_handles_in_expr(
                        h.body,
                        info,
                        in_bounce_fn,
                        fn_has_bounce_closures,
                        outer_ops,
                        func_ops,
                        fresh,
                        lifted,
                        top_fns,
                        bounce_returning_funcs,
                        handle_dispatch_funcs,
                        used_bounce,
                        stats,
                    ),
                })
                .collect();
            let ret = ret.map(|(v, r)| {
                (
                    v,
                    Box::new(lower_handles_in_expr(
                        *r,
                        info,
                        in_bounce_fn,
                        fn_has_bounce_closures,
                        outer_ops,
                        func_ops,
                        fresh,
                        lifted,
                        top_fns,
                        bounce_returning_funcs,
                        handle_dispatch_funcs,
                        used_bounce,
                        stats,
                    )),
                )
            });

            let handled_ops: BTreeSet<String> = handlers.iter().map(|h| h.op.clone()).collect();
            let needs_bounce =
                expr_calls_bounce_any(&body, bounce_returning_funcs, fn_has_bounce_closures)
                    || (in_bounce_fn && contains_uncaught_perform(&body, &handled_ops));
            if needs_bounce {
                *used_bounce = true;
                stats.general_cont_handlers += 1;
                return emit_bounce_handle_for_outer(
                    *body,
                    &handlers,
                    ret,
                    in_bounce_fn,
                    fn_has_bounce_closures,
                    &handled_ops,
                    outer_ops,
                    func_ops,
                    info,
                    fresh,
                    lifted,
                    top_fns,
                    bounce_returning_funcs,
                    handle_dispatch_funcs,
                );
            }
            if handlers.iter().all(is_single_shot_tr_handler) {
                stats.tail_resumptive_handlers += 1;
                let res = inline_tail_resumptive(*body, &handlers, fresh);
                wrap_ret(res, ret)
            } else {
                stats.general_cont_handlers += 1;
                let tr_only: Vec<CoreHandler> = handlers
                    .iter()
                    .filter(|h| is_single_shot_tr_handler(h))
                    .cloned()
                    .collect();
                let pre_inlined = if tr_only.is_empty() {
                    *body
                } else {
                    inline_tail_resumptive(*body, &tr_only, fresh)
                };
                if has_nonlinear_handled_perform(&pre_inlined, &handled_ops) {
                    *used_bounce = true;
                    return emit_bounce_handle_for_outer(
                        pre_inlined,
                        &handlers,
                        ret,
                        in_bounce_fn,
                        fn_has_bounce_closures,
                        &handled_ops,
                        outer_ops,
                        func_ops,
                        info,
                        fresh,
                        lifted,
                        top_fns,
                        bounce_returning_funcs,
                        handle_dispatch_funcs,
                    );
                }
                lower_general_handle(pre_inlined, &handlers, ret, fresh, lifted, top_fns)
            }
        }
        other => map_expr_children(other, &mut |child| {
            lower_handles_in_expr(
                child,
                info,
                in_bounce_fn,
                fn_has_bounce_closures,
                outer_ops,
                func_ops,
                fresh,
                lifted,
                top_fns,
                bounce_returning_funcs,
                handle_dispatch_funcs,
                used_bounce,
                stats,
            )
        }),
    }
}

fn contains_handled_perform(expr: &CoreExpr, handled_ops: &BTreeSet<String>) -> bool {
    match expr {
        CoreExpr::Perform { op, args, .. } => {
            handled_ops.contains(op)
                || args
                    .iter()
                    .any(|a| contains_handled_perform(a, handled_ops))
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            contains_handled_perform(value, handled_ops)
                || contains_handled_perform(body, handled_ops)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| contains_handled_perform(&b.value, handled_ops))
                || contains_handled_perform(body, handled_ops)
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Assume { body: e, .. }
        | CoreExpr::Throw(e) => contains_handled_perform(e, handled_ops),
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| contains_handled_perform(a, handled_ops)),
        CoreExpr::CallClosure { closure, args, .. } => {
            contains_handled_perform(closure, handled_ops)
                || args
                    .iter()
                    .any(|a| contains_handled_perform(a, handled_ops))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_handled_perform(cond, handled_ops)
                || contains_handled_perform(then_br, handled_ops)
                || contains_handled_perform(else_br, handled_ops)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_handled_perform(scrutinee, handled_ops)
                || alts
                    .iter()
                    .any(|a| contains_handled_perform(&a.body, handled_ops))
                || default
                    .as_deref()
                    .is_some_and(|d| contains_handled_perform(d, handled_ops))
        }
        CoreExpr::While { cond, body } => {
            contains_handled_perform(cond, handled_ops)
                || contains_handled_perform(body, handled_ops)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_handled_perform(body, handled_ops)
                || contains_handled_perform(handler, handled_ops)
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut rem = handled_ops.clone();
            for h in handlers {
                rem.remove(&h.op);
            }
            (!rem.is_empty() && contains_handled_perform(body, &rem))
                || handlers
                    .iter()
                    .any(|h| contains_handled_perform(&h.body, handled_ops))
                || ret
                    .as_ref()
                    .is_some_and(|(_, r)| contains_handled_perform(r, handled_ops))
        }
        _ => false,
    }
}

fn has_nonlinear_handled_perform(expr: &CoreExpr, handled_ops: &BTreeSet<String>) -> bool {
    match expr {
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_handled_perform(body, handled_ops)
                || contains_handled_perform(handler, handled_ops)
        }
        CoreExpr::While { cond, body } => {
            contains_handled_perform(cond, handled_ops)
                || contains_handled_perform(body, handled_ops)
        }
        CoreExpr::Throw(e) => contains_handled_perform(e, handled_ops),
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| contains_handled_perform(&b.value, handled_ops))
                || has_nonlinear_handled_perform(body, handled_ops)
        }
        CoreExpr::Join { body, cont, .. } => {
            contains_handled_perform(body, handled_ops)
                || contains_handled_perform(cont, handled_ops)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            has_nonlinear_handled_perform(cond, handled_ops)
                || contains_handled_perform(then_br, handled_ops)
                || contains_handled_perform(else_br, handled_ops)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            has_nonlinear_handled_perform(scrutinee, handled_ops)
                || alts
                    .iter()
                    .any(|a| contains_handled_perform(&a.body, handled_ops))
                || default
                    .as_deref()
                    .is_some_and(|d| contains_handled_perform(d, handled_ops))
        }
        CoreExpr::Let { value, body, .. } => {
            has_nonlinear_handled_perform(value, handled_ops)
                || has_nonlinear_handled_perform(body, handled_ops)
                || (!is_trivial_pure_for_let(value) && contains_handled_perform(body, handled_ops))
        }
        CoreExpr::LetThunk { value, body, .. } => {
            contains_handled_perform(value, handled_ops)
                || has_nonlinear_handled_perform(body, handled_ops)
        }
        CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| has_nonlinear_handled_perform(a, handled_ops)),
        CoreExpr::CallClosure { closure, args, .. } => {
            has_nonlinear_handled_perform(closure, handled_ops)
                || args
                    .iter()
                    .any(|a| has_nonlinear_handled_perform(a, handled_ops))
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            has_nonlinear_handled_perform(e, handled_ops)
        }
        _ => false,
    }
}

fn wrap_ret(expr: CoreExpr, ret: Option<(String, Box<CoreExpr>)>) -> CoreExpr {
    match ret {
        Some((rvar, rbody)) => CoreExpr::Let {
            name: rvar,
            value: Box::new(expr),
            body: rbody,
            purity: Purity::TotalPure,
        },
        None => expr,
    }
}

fn inline_tail_resumptive(expr: CoreExpr, handlers: &[CoreHandler], fresh: &mut usize) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::Perform { eff, op, args } => {
            if let Some(h) = handlers.iter().find(|h| h.op == op)
                && let CoreExpr::Resume(val) = &h.body
                && h.params.len() <= args.len()
            {
                let mut out = (**val).clone();
                let mut avoid = BTreeSet::new();
                for a in &args {
                    collect_free_vars(a, &mut avoid);
                }
                let mut renamed_params = Vec::with_capacity(h.params.len());
                for p in &h.params {
                    if avoid.contains(p) {
                        let id = *fresh;
                        *fresh += 1;
                        let np = format!("{p}__tr_{id}");
                        out = rename_var_in_expr(out, p, &np);
                        renamed_params.push(np);
                    } else {
                        renamed_params.push(p.clone());
                    }
                }
                let mut bindings = Vec::with_capacity(args.len());
                for (idx, a) in args.into_iter().enumerate() {
                    if let Some(p) = renamed_params.get(idx) {
                        bindings.push((p.clone(), a));
                    } else {
                        let id = *fresh;
                        *fresh += 1;
                        bindings.push((format!("__tr_unused_{id}"), a));
                    }
                }
                for (name, val_expr) in bindings.into_iter().rev() {
                    out = CoreExpr::Let {
                        name,
                        value: Box::new(val_expr),
                        body: Box::new(out),
                        purity: Purity::TotalPure,
                    };
                }
                return out;
            }
            CoreExpr::Perform { eff, op, args }
        }
        other => other,
    })
}

fn contains_any_perform(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::HostCall { args, .. } => args.iter().any(has_control_ops),
        CoreExpr::Perform { .. } => true,
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => contains_any_perform(value) || contains_any_perform(body),
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| contains_any_perform(&b.value)) || contains_any_perform(body)
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            contains_any_perform(e)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. } => args.iter().any(contains_any_perform),
        CoreExpr::CallClosure { closure, args, .. } => {
            contains_any_perform(closure) || args.iter().any(contains_any_perform)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_any_perform(cond)
                || contains_any_perform(then_br)
                || contains_any_perform(else_br)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_any_perform(scrutinee)
                || alts.iter().any(|a| contains_any_perform(&a.body))
                || default.as_deref().is_some_and(contains_any_perform)
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            contains_any_perform(body)
                || handlers.iter().any(|h| contains_any_perform(&h.body))
                || ret.as_ref().is_some_and(|(_, r)| contains_any_perform(r))
        }
        CoreExpr::Throw(e) => contains_any_perform(e),
        CoreExpr::While { cond, body } => contains_any_perform(cond) || contains_any_perform(body),
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_any_perform(body) || contains_any_perform(handler)
        }
        _ => false,
    }
}

fn contains_uncaught_perform(expr: &CoreExpr, caught: &BTreeSet<String>) -> bool {
    match expr {
        CoreExpr::Perform { op, args, .. } => {
            !caught.contains(op) || args.iter().any(|a| contains_uncaught_perform(a, caught))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut inner = caught.clone();
            for h in handlers {
                inner.insert(h.op.clone());
                if contains_uncaught_perform(&h.body, caught) {
                    return true;
                }
            }
            contains_uncaught_perform(body, &inner)
                || ret
                    .as_ref()
                    .is_some_and(|(_, r)| contains_uncaught_perform(r, caught))
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => contains_uncaught_perform(value, caught) || contains_uncaught_perform(body, caught),
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| contains_uncaught_perform(&b.value, caught))
                || contains_uncaught_perform(body, caught)
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            contains_uncaught_perform(e, caught)
        }
        CoreExpr::Throw(e) => contains_uncaught_perform(e, caught),
        CoreExpr::While { cond, body } => {
            contains_uncaught_perform(cond, caught) || contains_uncaught_perform(body, caught)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_uncaught_perform(body, caught) || contains_uncaught_perform(handler, caught)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. } => args.iter().any(|a| contains_uncaught_perform(a, caught)),
        CoreExpr::CallClosure { closure, args, .. } => {
            contains_uncaught_perform(closure, caught)
                || args.iter().any(|a| contains_uncaught_perform(a, caught))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_uncaught_perform(cond, caught)
                || contains_uncaught_perform(then_br, caught)
                || contains_uncaught_perform(else_br, caught)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_uncaught_perform(scrutinee, caught)
                || alts
                    .iter()
                    .any(|a| contains_uncaught_perform(&a.body, caught))
                || default
                    .as_deref()
                    .is_some_and(|d| contains_uncaught_perform(d, caught))
        }
        _ => false,
    }
}

fn rename_var_in_expr(expr: CoreExpr, old: &str, new: &str) -> CoreExpr {
    if old == new {
        return expr;
    }
    match expr {
        CoreExpr::Var(v) => {
            if v == old {
                CoreExpr::Var(new.to_owned())
            } else {
                CoreExpr::Var(v)
            }
        }
        CoreExpr::Assume { pred, body } => {
            let new_pred = match pred {
                ConstraintPred::GtZero(v) => {
                    ConstraintPred::GtZero(if v == old { new.to_owned() } else { v })
                }
                ConstraintPred::GeZero(v) => {
                    ConstraintPred::GeZero(if v == old { new.to_owned() } else { v })
                }
                ConstraintPred::NeZero(v) => {
                    ConstraintPred::NeZero(if v == old { new.to_owned() } else { v })
                }
            };
            CoreExpr::Assume {
                pred: new_pred,
                body: Box::new(rename_var_in_expr(*body, old, new)),
            }
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            let new_val = rename_var_in_expr(*value, old, new);
            let new_body = if name == old {
                *body
            } else {
                rename_var_in_expr(*body, old, new)
            };
            CoreExpr::Let {
                name,
                value: Box::new(new_val),
                body: Box::new(new_body),
                purity,
            }
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            if name == old {
                CoreExpr::LetThunk {
                    name,
                    cycle_mode,
                    value,
                    body,
                }
            } else {
                CoreExpr::LetThunk {
                    name,
                    cycle_mode,
                    value: Box::new(rename_var_in_expr(*value, old, new)),
                    body: Box::new(rename_var_in_expr(*body, old, new)),
                }
            }
        }
        CoreExpr::LetRec { bindings, body } => {
            if bindings.iter().any(|b| b.name == old) {
                CoreExpr::LetRec { bindings, body }
            } else {
                CoreExpr::LetRec {
                    bindings: bindings
                        .into_iter()
                        .map(|b| CoreRecBinding {
                            name: b.name,
                            cycle_mode: b.cycle_mode,
                            value: rename_var_in_expr(b.value, old, new),
                        })
                        .collect(),
                    body: Box::new(rename_var_in_expr(*body, old, new)),
                }
            }
        }
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            let new_body = if params.iter().any(|p| p == old) {
                *body
            } else {
                rename_var_in_expr(*body, old, new)
            };
            CoreExpr::Join {
                name,
                params,
                body: Box::new(new_body),
                cont: Box::new(rename_var_in_expr(*cont, old, new)),
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let new_s = rename_var_in_expr(*scrutinee, old, new);
            let new_alts = alts
                .into_iter()
                .map(|a| {
                    let nb = if a.bindings.iter().any(|b| b == old) {
                        a.body
                    } else {
                        rename_var_in_expr(a.body, old, new)
                    };
                    CoreAlt {
                        tag: a.tag,
                        ctor_name: a.ctor_name,
                        bindings: a.bindings,
                        body: nb,
                    }
                })
                .collect();
            let new_def = default.map(|d| Box::new(rename_var_in_expr(*d, old, new)));
            CoreExpr::Case {
                scrutinee: Box::new(new_s),
                alts: new_alts,
                default: new_def,
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => CoreExpr::Handle {
            body: Box::new(rename_var_in_expr(*body, old, new)),
            handlers: handlers
                .into_iter()
                .map(|h| {
                    let nb = if h.params.iter().any(|p| p == old) {
                        h.body
                    } else {
                        rename_var_in_expr(h.body, old, new)
                    };
                    CoreHandler {
                        op: h.op,
                        params: h.params,
                        kind: h.kind,
                        body: nb,
                    }
                })
                .collect(),
            ret: ret.map(|(v, b)| {
                let nb = if v == old {
                    *b
                } else {
                    rename_var_in_expr(*b, old, new)
                };
                (v, Box::new(nb))
            }),
        },
        CoreExpr::While { cond, body } => CoreExpr::While {
            cond: Box::new(rename_var_in_expr(*cond, old, new)),
            body: Box::new(rename_var_in_expr(*body, old, new)),
        },
        CoreExpr::Throw(e) => CoreExpr::Throw(Box::new(rename_var_in_expr(*e, old, new))),
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let new_body = rename_var_in_expr(*body, old, new);
            let new_handler = if catch_var == old {
                *handler
            } else {
                rename_var_in_expr(*handler, old, new)
            };
            CoreExpr::TryCatch {
                body: Box::new(new_body),
                catch_var,
                handler: Box::new(new_handler),
            }
        }
        other => map_expr_children(other, &mut |c| rename_var_in_expr(c, old, new)),
    }
}

fn collect_handlers_and_ret_free_vars(
    handlers: &[CoreHandler],
    ret: &Option<(String, Box<CoreExpr>)>,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for h in handlers {
        let mut hfv = BTreeSet::new();
        collect_free_vars(&h.body, &mut hfv);
        for p in &h.params {
            hfv.remove(p);
        }
        out.extend(hfv);
    }
    if let Some((v, rb)) = ret {
        let mut rfv = BTreeSet::new();
        collect_free_vars(rb, &mut rfv);
        rfv.remove(v);
        out.extend(rfv);
    }
    out
}

fn bind_handler_params(
    params: &[String],
    args: Vec<CoreExpr>,
    mut body: CoreExpr,
    avoid_vars: &BTreeSet<String>,
    fresh: &mut usize,
) -> CoreExpr {
    let mut renamed_params = Vec::with_capacity(params.len());
    for p in params {
        if avoid_vars.contains(p) {
            let id = *fresh;
            *fresh += 1;
            let np = format!("{p}__hp_{id}");
            body = rename_var_in_expr(body, p, &np);
            renamed_params.push(np);
        } else {
            renamed_params.push(p.clone());
        }
    }
    let mut pairs: Vec<(String, CoreExpr)> = Vec::with_capacity(args.len());
    for (idx, a) in args.into_iter().enumerate() {
        if let Some(p) = renamed_params.get(idx) {
            pairs.push((p.clone(), a));
        } else {
            let id = *fresh;
            *fresh += 1;
            pairs.push((format!("_hunused_{id}"), a));
        }
    }
    for (p, a) in pairs.into_iter().rev() {
        let pur = infer_expr_purity(&a);
        body = CoreExpr::Let {
            name: p,
            value: Box::new(a),
            body: Box::new(body),
            purity: pur,
        };
    }
    body
}

fn prepare_for_branch_dist(
    handlers: &[CoreHandler],
    ret: Option<(String, Box<CoreExpr>)>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) -> (Vec<CoreHandler>, Option<(String, Box<CoreExpr>)>) {
    let lifted_ret = match ret {
        Some((rvar, rbody))
            if !matches!(&*rbody, CoreExpr::Var(v) if v == &rvar)
                && expr_node_count(&rbody) > 2 =>
        {
            let id = *fresh;
            *fresh += 1;
            let mut fv = BTreeSet::new();
            collect_free_vars(&rbody, &mut fv);
            fv.remove(&rvar);
            for tf in top_fns.iter() {
                fv.remove(tf);
            }
            let caps: Vec<String> = fv.into_iter().collect();
            let ret_fn = format!("_kret_{id}");
            let mut params = caps.clone();
            params.push(rvar);
            let param_types = vec![ValType::Unknown; params.len()];
            top_fns.insert(ret_fn.clone());
            lifted.push(CoreFunc {
                name: ret_fn.clone(),
                is_pub: false,
                params,
                param_types,
                ret_type: ValType::Unknown,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: infer_expr_purity(&rbody),
                body: *rbody,
            });
            let arg_var = format!("_krv_{id}");
            let mut call_args: Vec<CoreExpr> = caps.into_iter().map(CoreExpr::Var).collect();
            call_args.push(CoreExpr::Var(arg_var.clone()));
            Some((
                arg_var,
                Box::new(CoreExpr::App {
                    func: ret_fn,
                    args: call_args,
                    is_tail: false,
                }),
            ))
        }
        other => other,
    };

    let mut out_handlers = Vec::with_capacity(handlers.len());
    for h in handlers {
        if count_resumes(&h.body) == 0 && expr_node_count(&h.body) > 16 {
            let id = *fresh;
            *fresh += 1;
            let mut fv = BTreeSet::new();
            collect_free_vars(&h.body, &mut fv);
            for p in &h.params {
                fv.remove(p);
            }
            for tf in top_fns.iter() {
                fv.remove(tf);
            }
            let caps: Vec<String> = fv.into_iter().collect();
            let h_fn = format!("_habort_{id}");
            let mut params = caps.clone();
            params.extend(h.params.iter().cloned());
            let param_types = vec![ValType::Unknown; params.len()];
            top_fns.insert(h_fn.clone());
            lifted.push(CoreFunc {
                name: h_fn.clone(),
                is_pub: false,
                params,
                param_types,
                ret_type: ValType::Unknown,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: infer_expr_purity(&h.body),
                body: h.body.clone(),
            });
            let mut call_args: Vec<CoreExpr> = caps.into_iter().map(CoreExpr::Var).collect();
            call_args.extend(h.params.iter().cloned().map(CoreExpr::Var));
            out_handlers.push(CoreHandler {
                op: h.op.clone(),
                params: h.params.clone(),
                kind: h.kind,
                body: CoreExpr::App {
                    func: h_fn,
                    args: call_args,
                    is_tail: false,
                },
            });
        } else {
            out_handlers.push(h.clone());
        }
    }

    (out_handlers, lifted_ret)
}

fn push_let_into_branch_expr(
    name: &str,
    value: CoreExpr,
    inner: CoreExpr,
    purity: Purity,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) -> CoreExpr {
    let cont_fn_call = if matches!(&inner, CoreExpr::Var(v) if v == name) {
        None
    } else {
        let id = *fresh;
        *fresh += 1;
        let mut fv = BTreeSet::new();
        collect_free_vars(&inner, &mut fv);
        fv.remove(name);
        for tf in top_fns.iter() {
            fv.remove(tf);
        }
        let caps: Vec<String> = fv.into_iter().collect();
        let fn_name = format!("_klet_{id}");
        let mut params = caps.clone();
        params.push(name.to_owned());
        let param_types = vec![ValType::Unknown; params.len()];
        top_fns.insert(fn_name.clone());
        lifted.push(CoreFunc {
            name: fn_name.clone(),
            is_pub: false,
            params,
            param_types,
            ret_type: ValType::Unknown,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: infer_expr_purity(&inner),
            body: inner,
        });
        let mut call_args: Vec<CoreExpr> = caps.into_iter().map(CoreExpr::Var).collect();
        call_args.push(CoreExpr::Var(name.to_owned()));
        Some(CoreExpr::App {
            func: fn_name,
            args: call_args,
            is_tail: false,
        })
    };

    let wrap_arm = |arm: CoreExpr| -> CoreExpr {
        match &cont_fn_call {
            None => arm,
            Some(call_expr) => CoreExpr::Let {
                name: name.to_owned(),
                value: Box::new(arm),
                body: Box::new(call_expr.clone()),
                purity,
            },
        }
    };

    match value {
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => CoreExpr::If {
            cond,
            then_br: Box::new(wrap_arm(*then_br)),
            else_br: Box::new(wrap_arm(*else_br)),
        },
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let avoid = match &cont_fn_call {
                Some(c) => {
                    let mut fv = BTreeSet::new();
                    collect_free_vars(c, &mut fv);
                    fv.remove(name);
                    fv
                }
                None => BTreeSet::new(),
            };
            let new_alts = alts
                .into_iter()
                .map(|mut a| {
                    for b in &mut a.bindings {
                        if avoid.contains(b.as_str()) {
                            let id = *fresh;
                            *fresh += 1;
                            let nb = format!("{b}__hl_{id}");
                            a.body = rename_var_in_expr(a.body, b, &nb);
                            *b = nb;
                        }
                    }
                    CoreAlt {
                        tag: a.tag,
                        ctor_name: a.ctor_name,
                        bindings: a.bindings,
                        body: wrap_arm(a.body),
                    }
                })
                .collect();
            let new_def = default.map(|d| Box::new(wrap_arm(*d)));
            CoreExpr::Case {
                scrutinee,
                alts: new_alts,
                default: new_def,
            }
        }
        other => CoreExpr::Let {
            name: name.to_owned(),
            value: Box::new(other),
            body: Box::new(cont_fn_call.unwrap_or_else(|| CoreExpr::Var(name.to_owned()))),
            purity,
        },
    }
}

fn lower_general_handle(
    mut body: CoreExpr,
    handlers: &[CoreHandler],
    ret: Option<(String, Box<CoreExpr>)>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) -> CoreExpr {
    if !is_valid_single_shot_handle(handlers) {
        return CoreExpr::Handle {
            body: Box::new(body),
            handlers: handlers.to_vec(),
            ret,
        };
    }

    if contains_join(&body) {
        let mut scope = BTreeSet::new();
        collect_free_vars(&body, &mut scope);
        let mut joins_lifted = Vec::new();
        body = lift_joins_for_cps(body, &mut scope, fresh, &mut joins_lifted);
        for jf in &joins_lifted {
            top_fns.insert(jf.name.clone());
        }
        lifted.extend(joins_lifted);
    }

    if !contains_any_perform(&body) {
        return wrap_ret(body, ret);
    }

    match body {
        CoreExpr::Assume { pred, body: inner } => CoreExpr::Assume {
            pred,
            body: Box::new(lower_general_handle(
                *inner, handlers, ret, fresh, lifted, top_fns,
            )),
        },
        CoreExpr::Let {
            name,
            value,
            body: inner,
            purity,
        } => {
            if !contains_any_perform(&value) {
                let avoid = collect_handlers_and_ret_free_vars(handlers, &ret);
                let (out_name, out_inner) = if avoid.contains(&name) {
                    let id = *fresh;
                    *fresh += 1;
                    let nn = format!("{name}__hf_{id}");
                    let renamed = rename_var_in_expr(*inner, &name, &nn);
                    (nn, renamed)
                } else {
                    (name, *inner)
                };
                return CoreExpr::Let {
                    name: out_name,
                    value,
                    body: Box::new(lower_general_handle(
                        out_inner, handlers, ret, fresh, lifted, top_fns,
                    )),
                    purity,
                };
            }
            match *value {
                CoreExpr::Let {
                    name: n2,
                    value: v2,
                    body: b2,
                    purity: p2,
                } => {
                    let mut inner_fv = BTreeSet::new();
                    collect_free_vars(&inner, &mut inner_fv);
                    let (n2_out, b2_out) = if n2 == name || inner_fv.contains(&n2) {
                        let id = *fresh;
                        *fresh += 1;
                        let nn = format!("{n2}__ha_{id}");
                        let rb2 = rename_var_in_expr(*b2, &n2, &nn);
                        (nn, rb2)
                    } else {
                        (n2, *b2)
                    };
                    let reassociated = CoreExpr::Let {
                        name: n2_out,
                        value: v2,
                        body: Box::new(CoreExpr::Let {
                            name,
                            value: Box::new(b2_out),
                            body: inner,
                            purity,
                        }),
                        purity: p2,
                    };
                    lower_general_handle(reassociated, handlers, ret, fresh, lifted, top_fns)
                }
                CoreExpr::Assume {
                    pred,
                    body: v_inner,
                } => {
                    let reassociated = CoreExpr::Assume {
                        pred,
                        body: Box::new(CoreExpr::Let {
                            name,
                            value: v_inner,
                            body: inner,
                            purity,
                        }),
                    };
                    lower_general_handle(reassociated, handlers, ret, fresh, lifted, top_fns)
                }
                val @ (CoreExpr::If { .. } | CoreExpr::Case { .. })
                    if split_first_perform(&val, "_probe").is_none() =>
                {
                    let pushed = push_let_into_branch_expr(
                        &name, val, *inner, purity, fresh, lifted, top_fns,
                    );
                    lower_general_handle(pushed, handlers, ret, fresh, lifted, top_fns)
                }
                val => {
                    let rebuilt = CoreExpr::Let {
                        name,
                        value: Box::new(val),
                        body: inner,
                        purity,
                    };
                    lower_general_handle_split(rebuilt, handlers, ret, fresh, lifted, top_fns)
                }
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            if contains_any_perform(&cond) {
                if split_first_perform(&cond, "_probe").is_none() {
                    let id = *fresh;
                    *fresh += 1;
                    let cv = format!("_hcond_{id}");
                    let lifted_if = CoreExpr::Let {
                        name: cv.clone(),
                        value: cond,
                        body: Box::new(CoreExpr::If {
                            cond: Box::new(CoreExpr::Var(cv)),
                            then_br,
                            else_br,
                        }),
                        purity: Purity::MutOrHostEffect,
                    };
                    return lower_general_handle(lifted_if, handlers, ret, fresh, lifted, top_fns);
                }
                return lower_general_handle_split(
                    CoreExpr::If {
                        cond,
                        then_br,
                        else_br,
                    },
                    handlers,
                    ret,
                    fresh,
                    lifted,
                    top_fns,
                );
            }
            let (h_owned, ret_tmpl) =
                prepare_for_branch_dist(handlers, ret, fresh, lifted, top_fns);
            CoreExpr::If {
                cond,
                then_br: Box::new(lower_general_handle(
                    *then_br,
                    &h_owned,
                    ret_tmpl.clone(),
                    fresh,
                    lifted,
                    top_fns,
                )),
                else_br: Box::new(lower_general_handle(
                    *else_br, &h_owned, ret_tmpl, fresh, lifted, top_fns,
                )),
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            if contains_any_perform(&scrutinee) {
                if split_first_perform(&scrutinee, "_probe").is_none() {
                    let id = *fresh;
                    *fresh += 1;
                    let sv = format!("_hscrut_{id}");
                    let lifted_case = CoreExpr::Let {
                        name: sv.clone(),
                        value: scrutinee,
                        body: Box::new(CoreExpr::Case {
                            scrutinee: Box::new(CoreExpr::Var(sv)),
                            alts,
                            default,
                        }),
                        purity: Purity::MutOrHostEffect,
                    };
                    return lower_general_handle(
                        lifted_case,
                        handlers,
                        ret,
                        fresh,
                        lifted,
                        top_fns,
                    );
                }
                return lower_general_handle_split(
                    CoreExpr::Case {
                        scrutinee,
                        alts,
                        default,
                    },
                    handlers,
                    ret,
                    fresh,
                    lifted,
                    top_fns,
                );
            }
            let (h_owned, ret_tmpl) =
                prepare_for_branch_dist(handlers, ret, fresh, lifted, top_fns);
            let avoid = collect_handlers_and_ret_free_vars(&h_owned, &ret_tmpl);
            let new_alts = alts
                .into_iter()
                .map(|mut alt| {
                    for b in &mut alt.bindings {
                        if avoid.contains(b.as_str()) {
                            let id = *fresh;
                            *fresh += 1;
                            let nb = format!("{b}__hc_{id}");
                            alt.body = rename_var_in_expr(alt.body, b, &nb);
                            *b = nb;
                        }
                    }
                    CoreAlt {
                        tag: alt.tag,
                        ctor_name: alt.ctor_name,
                        bindings: alt.bindings,
                        body: lower_general_handle(
                            alt.body,
                            &h_owned,
                            ret_tmpl.clone(),
                            fresh,
                            lifted,
                            top_fns,
                        ),
                    }
                })
                .collect();
            let new_def = default.map(|d| {
                Box::new(lower_general_handle(
                    *d, &h_owned, ret_tmpl, fresh, lifted, top_fns,
                ))
            });
            CoreExpr::Case {
                scrutinee,
                alts: new_alts,
                default: new_def,
            }
        }
        other => lower_general_handle_split(other, handlers, ret, fresh, lifted, top_fns),
    }
}

fn lower_general_handle_split(
    body: CoreExpr,
    handlers: &[CoreHandler],
    ret: Option<(String, Box<CoreExpr>)>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
) -> CoreExpr {
    let id = *fresh;
    *fresh += 1;
    let k_param = format!("_karg_{id}");
    let Some((eff, op, args, cont_body)) = split_first_perform(&body, &k_param) else {
        return match lift_first_nested_effect_subexpr(body, fresh) {
            Ok(normalized) => {
                lower_general_handle(normalized, handlers, ret, fresh, lifted, top_fns)
            }
            Err(orig_body) => wrap_ret(orig_body, ret),
        };
    };

    let Some(h) = handlers.iter().find(|h| h.op == op) else {
        return CoreExpr::Let {
            name: k_param,
            value: Box::new(CoreExpr::Perform { eff, op, args }),
            body: Box::new(lower_general_handle(
                cont_body, handlers, ret, fresh, lifted, top_fns,
            )),
            purity: Purity::MutOrHostEffect,
        };
    };

    if count_resumes(&h.body) == 0 {
        return bind_handler_params(&h.params, args, h.body.clone(), &BTreeSet::new(), fresh);
    }

    let cont_final = lower_general_handle(cont_body, handlers, ret, fresh, lifted, top_fns);

    let mut free_vars = BTreeSet::new();
    collect_free_vars(&cont_final, &mut free_vars);
    free_vars.remove(&k_param);
    for tf in top_fns.iter() {
        free_vars.remove(tf);
    }
    let captures: Vec<String> = free_vars.into_iter().collect();

    let cont_fn_name = format!("_kcont_{id}");
    let mut cont_params = captures.clone();
    cont_params.push(k_param);
    let cont_param_types = vec![ValType::Unknown; cont_params.len()];
    top_fns.insert(cont_fn_name.clone());
    lifted.push(CoreFunc {
        name: cont_fn_name.clone(),
        is_pub: false,
        params: cont_params,
        param_types: cont_param_types,
        ret_type: ValType::Unknown,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: infer_expr_purity(&cont_final),
        body: cont_final,
    });

    let cap_set: BTreeSet<String> = captures.iter().cloned().collect();
    let cap_exprs: Vec<CoreExpr> = captures.into_iter().map(CoreExpr::Var).collect();
    let h_body = replace_resume_with_cont(h.body.clone(), &cont_fn_name, &cap_exprs);
    bind_handler_params(&h.params, args, h_body, &cap_set, fresh)
}

fn lift_first_nested_effect_subexpr(
    expr: CoreExpr,
    fresh: &mut usize,
) -> Result<CoreExpr, CoreExpr> {
    fn pull_sub(sub: &CoreExpr) -> bool {
        contains_any_perform(sub) && split_first_perform(sub, "_probe").is_none()
    }
    fn wrap_let(
        sub: CoreExpr,
        fresh: &mut usize,
        rebuild: impl FnOnce(CoreExpr) -> CoreExpr,
    ) -> CoreExpr {
        let id = *fresh;
        *fresh += 1;
        let v = format!("_hsub_{id}");
        CoreExpr::Let {
            name: v.clone(),
            value: Box::new(sub),
            body: Box::new(rebuild(CoreExpr::Var(v))),
            purity: Purity::MutOrHostEffect,
        }
    }
    fn pull_from_vec(
        mut items: Vec<CoreExpr>,
        fresh: &mut usize,
        rebuild: impl FnOnce(Vec<CoreExpr>) -> CoreExpr,
    ) -> Result<CoreExpr, CoreExpr> {
        let Some(pos) = items.iter().position(pull_sub) else {
            return Err(rebuild(items));
        };
        let id = *fresh;
        *fresh += 1;
        let v = format!("_hsub_{id}");
        let sub = std::mem::replace(&mut items[pos], CoreExpr::Var(v.clone()));
        Ok(CoreExpr::Let {
            name: v,
            value: Box::new(sub),
            body: Box::new(rebuild(items)),
            purity: Purity::MutOrHostEffect,
        })
    }

    match expr {
        CoreExpr::HostCall { eff, op, args } => {
            pull_from_vec(args, fresh, |a| CoreExpr::HostCall { eff, op, args: a })
        }
        CoreExpr::Perform { eff, op, args } => {
            pull_from_vec(args, fresh, |a| CoreExpr::Perform { eff, op, args: a })
        }
        CoreExpr::Prim { op, args } => {
            pull_from_vec(args, fresh, |a| CoreExpr::Prim { op, args: a })
        }
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => pull_from_vec(fields, fresh, |f| CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields: f,
        }),
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => pull_from_vec(args, fresh, |a| CoreExpr::App {
            func,
            args: a,
            is_tail,
        }),
        CoreExpr::BuiltinCall { name, args } => {
            pull_from_vec(args, fresh, |a| CoreExpr::BuiltinCall { name, args: a })
        }
        CoreExpr::Closure { func, captures } => {
            pull_from_vec(captures, fresh, |c| CoreExpr::Closure { func, captures: c })
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            if pull_sub(&closure) {
                Ok(wrap_let(*closure, fresh, |c| CoreExpr::CallClosure {
                    closure: Box::new(c),
                    args,
                    is_tail,
                }))
            } else {
                pull_from_vec(args, fresh, |a| CoreExpr::CallClosure {
                    closure,
                    args: a,
                    is_tail,
                })
            }
        }
        CoreExpr::Force(inner) => {
            if contains_any_perform(&inner) {
                Ok(wrap_let(*inner, fresh, |c| CoreExpr::Force(Box::new(c))))
            } else {
                Err(CoreExpr::Force(inner))
            }
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => match lift_first_nested_effect_subexpr(*value, fresh) {
            Ok(new_val) => Ok(CoreExpr::Let {
                name,
                value: Box::new(new_val),
                body,
                purity,
            }),
            Err(orig_val) => Err(CoreExpr::Let {
                name,
                value: Box::new(orig_val),
                body,
                purity,
            }),
        },
        other => Err(other),
    }
}

type SplitPerform = (Option<String>, String, Vec<CoreExpr>, CoreExpr);

fn split_perform_in_vec(items: &[CoreExpr], hole_var: &str) -> Option<(usize, SplitPerform)> {
    for (idx, item) in items.iter().enumerate() {
        if let Some(res) = split_first_perform(item, hole_var) {
            return Some((idx, res));
        }
    }
    None
}

fn is_trivial_pure_for_let(expr: &CoreExpr) -> bool {
    matches!(
        expr,
        CoreExpr::Var(_)
            | CoreExpr::IntLit(_)
            | CoreExpr::BoolLit(_)
            | CoreExpr::StrLit(_)
            | CoreExpr::HostOpaqueLit { .. }
            | CoreExpr::BigIntLit { .. }
            | CoreExpr::UnitLit
            | CoreExpr::Erased
    )
}

fn split_first_perform(expr: &CoreExpr, hole_var: &str) -> Option<SplitPerform> {
    match expr {
        CoreExpr::HostCall { eff, op, args } => {
            let (idx, (ieff, iop, iargs, new_a)) = split_perform_in_vec(args, hole_var)?;
            let mut new_args = args.clone();
            new_args[idx] = new_a;
            Some((
                ieff,
                iop,
                iargs,
                CoreExpr::HostCall {
                    eff: eff.clone(),
                    op: op.clone(),
                    args: new_args,
                },
            ))
        }
        CoreExpr::Perform { eff, op, args } => {
            if let Some((idx, (ieff, iop, iargs, new_a))) = split_perform_in_vec(args, hole_var) {
                let mut new_args = args.clone();
                new_args[idx] = new_a;
                return Some((
                    ieff,
                    iop,
                    iargs,
                    CoreExpr::Perform {
                        eff: eff.clone(),
                        op: op.clone(),
                        args: new_args,
                    },
                ));
            }
            Some((
                eff.clone(),
                op.clone(),
                args.clone(),
                CoreExpr::Var(hole_var.to_owned()),
            ))
        }
        CoreExpr::Prim { op, args } => {
            let (idx, (eff, pop, pargs, new_a)) = split_perform_in_vec(args, hole_var)?;
            let mut new_args = args.clone();
            new_args[idx] = new_a;
            Some((
                eff,
                pop,
                pargs,
                CoreExpr::Prim {
                    op: *op,
                    args: new_args,
                },
            ))
        }
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => {
            let (idx, (eff, pop, pargs, new_f)) = split_perform_in_vec(fields, hole_var)?;
            let mut new_fields = fields.clone();
            new_fields[idx] = new_f;
            Some((
                eff,
                pop,
                pargs,
                CoreExpr::MakeCon {
                    tag: *tag,
                    ctor_name: ctor_name.clone(),
                    fields: new_fields,
                },
            ))
        }
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            let (idx, (eff, pop, pargs, new_a)) = split_perform_in_vec(args, hole_var)?;
            let mut new_args = args.clone();
            new_args[idx] = new_a;
            Some((
                eff,
                pop,
                pargs,
                CoreExpr::App {
                    func: func.clone(),
                    args: new_args,
                    is_tail: *is_tail,
                },
            ))
        }
        CoreExpr::BuiltinCall { name, args } => {
            let (idx, (eff, pop, pargs, new_a)) = split_perform_in_vec(args, hole_var)?;
            let mut new_args = args.clone();
            new_args[idx] = new_a;
            Some((
                eff,
                pop,
                pargs,
                CoreExpr::BuiltinCall {
                    name: name.clone(),
                    args: new_args,
                },
            ))
        }
        CoreExpr::Closure { func, captures } => {
            let (idx, (eff, pop, pargs, new_c)) = split_perform_in_vec(captures, hole_var)?;
            let mut new_caps = captures.clone();
            new_caps[idx] = new_c;
            Some((
                eff,
                pop,
                pargs,
                CoreExpr::Closure {
                    func: func.clone(),
                    captures: new_caps,
                },
            ))
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            if let Some((eff, pop, pargs, new_c)) = split_first_perform(closure, hole_var) {
                return Some((
                    eff,
                    pop,
                    pargs,
                    CoreExpr::CallClosure {
                        closure: Box::new(new_c),
                        args: args.clone(),
                        is_tail: *is_tail,
                    },
                ));
            }
            let (idx, (eff, pop, pargs, new_a)) = split_perform_in_vec(args, hole_var)?;
            let mut new_args = args.clone();
            new_args[idx] = new_a;
            Some((
                eff,
                pop,
                pargs,
                CoreExpr::CallClosure {
                    closure: closure.clone(),
                    args: new_args,
                    is_tail: *is_tail,
                },
            ))
        }
        CoreExpr::Force(inner) => {
            let (eff, pop, pargs, new_i) = split_first_perform(inner, hole_var)?;
            Some((eff, pop, pargs, CoreExpr::Force(Box::new(new_i))))
        }
        CoreExpr::Assume { pred, body } => {
            let (eff, pop, pargs, new_b) = split_first_perform(body, hole_var)?;
            Some((
                eff,
                pop,
                pargs,
                CoreExpr::Assume {
                    pred: pred.clone(),
                    body: Box::new(new_b),
                },
            ))
        }
        CoreExpr::Resume(inner) => {
            let (eff, pop, pargs, new_i) = split_first_perform(inner, hole_var)?;
            Some((eff, pop, pargs, CoreExpr::Resume(Box::new(new_i))))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let (eff, op, args, new_cond) = split_first_perform(cond, hole_var)?;
            Some((
                eff,
                op,
                args,
                CoreExpr::If {
                    cond: Box::new(new_cond),
                    then_br: then_br.clone(),
                    else_br: else_br.clone(),
                },
            ))
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let (eff, op, args, new_s) = split_first_perform(scrutinee, hole_var)?;
            Some((
                eff,
                op,
                args,
                CoreExpr::Case {
                    scrutinee: Box::new(new_s),
                    alts: alts.clone(),
                    default: default.clone(),
                },
            ))
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            if let Some((eff, op, args, new_val)) = split_first_perform(value, hole_var) {
                return Some((
                    eff,
                    op,
                    args,
                    CoreExpr::Let {
                        name: name.clone(),
                        value: Box::new(new_val),
                        body: body.clone(),
                        purity: *purity,
                    },
                ));
            }
            if !contains_any_perform(value) && is_trivial_pure_for_let(value) {
                let (eff, op, args, new_body) = split_first_perform(body, hole_var)?;
                return Some((
                    eff,
                    op,
                    args,
                    CoreExpr::Let {
                        name: name.clone(),
                        value: value.clone(),
                        body: Box::new(new_body),
                        purity: *purity,
                    },
                ));
            }
            None
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            let (eff, op, args, new_body) = split_first_perform(body, hole_var)?;
            Some((
                eff,
                op,
                args,
                CoreExpr::LetThunk {
                    name: name.clone(),
                    cycle_mode: *cycle_mode,
                    value: value.clone(),
                    body: Box::new(new_body),
                },
            ))
        }
        _ => None,
    }
}

fn replace_resume_with_cont(expr: CoreExpr, cont_fn: &str, captures: &[CoreExpr]) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::Resume(arg) => {
            let mut call_args = captures.to_vec();
            call_args.push(*arg);
            CoreExpr::App {
                func: cont_fn.to_owned(),
                args: call_args,
                is_tail: false,
            }
        }
        other => other,
    })
}

fn ensure_eff_runtime_helpers(lifted: &mut Vec<CoreFunc>, ctors: &mut BTreeMap<String, CtorInfo>) {
    crate::builtins::insert_ctor(
        ctors,
        None,
        "__EffDone",
        TAG_EFF_DONE,
        &["val"],
        &[ValType::Unknown],
    );
    crate::builtins::insert_ctor(
        ctors,
        None,
        "__EffYield",
        TAG_EFF_YIELD,
        &["op_id", "args", "cont"],
        &[ValType::Scalar, ValType::Unknown, ValType::HeapPtr],
    );

    if !lifted.iter().any(|f| f.name == "__eff_id") {
        lifted.push(CoreFunc {
            name: "__eff_id".to_owned(),
            is_pub: false,
            params: vec!["__eff_v".to_owned()],
            param_types: vec![ValType::Unknown],
            ret_type: ValType::HeapPtr,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: Purity::TotalPure,
            body: CoreExpr::MakeCon {
                tag: TAG_EFF_DONE,
                ctor_name: "__EffDone".to_owned(),
                fields: vec![CoreExpr::Var("__eff_v".to_owned())],
            },
        });
    }

    if !lifted.iter().any(|f| f.name == "__eff_bind") {
        let bind_body = CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Var("__eff_b".to_owned())),
            alts: vec![
                CoreAlt {
                    tag: TAG_EFF_DONE,
                    ctor_name: "__EffDone".to_owned(),
                    bindings: vec!["__eff_val".to_owned()],
                    body: CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Var("__eff_k".to_owned())),
                        args: vec![CoreExpr::Var("__eff_val".to_owned())],
                        is_tail: true,
                    },
                },
                CoreAlt {
                    tag: TAG_EFF_YIELD,
                    ctor_name: "__EffYield".to_owned(),
                    bindings: vec![
                        "__eff_op".to_owned(),
                        "__eff_args".to_owned(),
                        "__eff_kin".to_owned(),
                    ],
                    body: CoreExpr::MakeCon {
                        tag: TAG_EFF_YIELD,
                        ctor_name: "__EffYield".to_owned(),
                        fields: vec![
                            CoreExpr::Var("__eff_op".to_owned()),
                            CoreExpr::Var("__eff_args".to_owned()),
                            CoreExpr::Closure {
                                func: "__eff_compose".to_owned(),
                                captures: vec![
                                    CoreExpr::Var("__eff_kin".to_owned()),
                                    CoreExpr::Var("__eff_k".to_owned()),
                                ],
                            },
                        ],
                    },
                },
            ],
            default: None,
        };
        lifted.push(CoreFunc {
            name: "__eff_bind".to_owned(),
            is_pub: false,
            params: vec!["__eff_b".to_owned(), "__eff_k".to_owned()],
            param_types: vec![ValType::HeapPtr, ValType::HeapPtr],
            ret_type: ValType::HeapPtr,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: Purity::PartialPure,
            body: bind_body,
        });
    }

    if !lifted.iter().any(|f| f.name == "__eff_compose") {
        let comp_body = CoreExpr::Let {
            name: "__eff_next".to_owned(),
            value: Box::new(CoreExpr::CallClosure {
                closure: Box::new(CoreExpr::Var("__eff_kin".to_owned())),
                args: vec![CoreExpr::Var("__eff_rv".to_owned())],
                is_tail: false,
            }),
            body: Box::new(CoreExpr::App {
                func: "__eff_bind".to_owned(),
                args: vec![
                    CoreExpr::Var("__eff_next".to_owned()),
                    CoreExpr::Var("__eff_k".to_owned()),
                ],
                is_tail: true,
            }),
            purity: Purity::PartialPure,
        };
        lifted.push(CoreFunc {
            name: "__eff_compose".to_owned(),
            is_pub: false,
            params: vec![
                "__eff_kin".to_owned(),
                "__eff_k".to_owned(),
                "__eff_rv".to_owned(),
            ],
            param_types: vec![ValType::HeapPtr, ValType::HeapPtr, ValType::Unknown],
            ret_type: ValType::HeapPtr,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: Purity::PartialPure,
            body: comp_body,
        });
    }
}

fn expr_needs_bounce(
    expr: &CoreExpr,
    bounce_funcs: &BTreeSet<String>,
    has_bounce_closures: bool,
) -> bool {
    match expr {
        CoreExpr::HostCall { args, .. } => args.iter().any(has_control_ops),
        CoreExpr::Perform { .. } => true,
        CoreExpr::App { func, args, .. } => {
            bounce_funcs.contains(func)
                || args
                    .iter()
                    .any(|a| expr_needs_bounce(a, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            has_bounce_closures
                || expr_needs_bounce(closure, bounce_funcs, has_bounce_closures)
                || args
                    .iter()
                    .any(|a| expr_needs_bounce(a, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            expr_needs_bounce(value, bounce_funcs, has_bounce_closures)
                || expr_needs_bounce(body, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| expr_needs_bounce(&b.value, bounce_funcs, has_bounce_closures))
                || expr_needs_bounce(body, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            expr_needs_bounce(e, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| expr_needs_bounce(a, bounce_funcs, has_bounce_closures)),
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            expr_needs_bounce(cond, bounce_funcs, has_bounce_closures)
                || expr_needs_bounce(then_br, bounce_funcs, has_bounce_closures)
                || expr_needs_bounce(else_br, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            expr_needs_bounce(scrutinee, bounce_funcs, has_bounce_closures)
                || alts
                    .iter()
                    .any(|a| expr_needs_bounce(&a.body, bounce_funcs, has_bounce_closures))
                || default
                    .as_deref()
                    .is_some_and(|d| expr_needs_bounce(d, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            expr_needs_bounce(body, bounce_funcs, has_bounce_closures)
                || handlers
                    .iter()
                    .any(|h| expr_needs_bounce(&h.body, bounce_funcs, has_bounce_closures))
                || ret
                    .as_ref()
                    .is_some_and(|(_, r)| expr_needs_bounce(r, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::Throw(e) => expr_needs_bounce(e, bounce_funcs, has_bounce_closures),
        CoreExpr::While { cond, body } => {
            expr_needs_bounce(cond, bounce_funcs, has_bounce_closures)
                || expr_needs_bounce(body, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            expr_needs_bounce(body, bounce_funcs, has_bounce_closures)
                || expr_needs_bounce(handler, bounce_funcs, has_bounce_closures)
        }
        _ => false,
    }
}

struct BounceCtx<'a> {
    bounce_funcs: &'a mut BTreeSet<String>,
    handle_dispatch_funcs: &'a BTreeSet<String>,
    op_ids: &'a BTreeMap<String, i64>,
    has_bounce_closures: bool,
    top_fns: &'a mut BTreeSet<String>,
}

fn bounce_transform_expr(
    expr: CoreExpr,
    ctx: &mut BounceCtx<'_>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
) -> CoreExpr {
    if !expr_needs_bounce(&expr, ctx.bounce_funcs, ctx.has_bounce_closures) {
        return CoreExpr::MakeCon {
            tag: TAG_EFF_DONE,
            ctor_name: "__EffDone".to_owned(),
            fields: vec![expr],
        };
    }

    match expr {
        CoreExpr::Assume { pred, body } => CoreExpr::Assume {
            pred,
            body: Box::new(bounce_transform_expr(*body, ctx, fresh, lifted)),
        },
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            if !expr_needs_bounce(&value, ctx.bounce_funcs, ctx.has_bounce_closures) {
                CoreExpr::Let {
                    name,
                    value,
                    body: Box::new(bounce_transform_expr(*body, ctx, fresh, lifted)),
                    purity,
                }
            } else {
                let lhs = bounce_transform_expr(*value, ctx, fresh, lifted);
                bind_bounce(lhs, name, *body, ctx, fresh, lifted)
            }
        }
        CoreExpr::LetRec { bindings, body } => CoreExpr::LetRec {
            bindings: bindings
                .into_iter()
                .map(|b| CoreRecBinding {
                    name: b.name,
                    cycle_mode: b.cycle_mode,
                    value: bounce_transform_expr(b.value, ctx, fresh, lifted),
                })
                .collect(),
            body: Box::new(bounce_transform_expr(*body, ctx, fresh, lifted)),
        },
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            if !expr_needs_bounce(&value, ctx.bounce_funcs, ctx.has_bounce_closures) {
                CoreExpr::LetThunk {
                    name,
                    cycle_mode,
                    value,
                    body: Box::new(bounce_transform_expr(*body, ctx, fresh, lifted)),
                }
            } else {
                let lhs = bounce_transform_expr(*value, ctx, fresh, lifted);
                bind_bounce(lhs, name, *body, ctx, fresh, lifted)
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            if !expr_needs_bounce(&cond, ctx.bounce_funcs, ctx.has_bounce_closures) {
                CoreExpr::If {
                    cond,
                    then_br: Box::new(bounce_transform_expr(*then_br, ctx, fresh, lifted)),
                    else_br: Box::new(bounce_transform_expr(*else_br, ctx, fresh, lifted)),
                }
            } else {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                let lhs = bounce_transform_expr(*cond, ctx, fresh, lifted);
                bind_bounce(
                    lhs,
                    hole.clone(),
                    CoreExpr::If {
                        cond: Box::new(CoreExpr::Var(hole)),
                        then_br,
                        else_br,
                    },
                    ctx,
                    fresh,
                    lifted,
                )
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            if !expr_needs_bounce(&scrutinee, ctx.bounce_funcs, ctx.has_bounce_closures) {
                CoreExpr::Case {
                    scrutinee,
                    alts: alts
                        .into_iter()
                        .map(|a| CoreAlt {
                            tag: a.tag,
                            ctor_name: a.ctor_name,
                            bindings: a.bindings,
                            body: bounce_transform_expr(a.body, ctx, fresh, lifted),
                        })
                        .collect(),
                    default: default
                        .map(|d| Box::new(bounce_transform_expr(*d, ctx, fresh, lifted))),
                }
            } else {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                let lhs = bounce_transform_expr(*scrutinee, ctx, fresh, lifted);
                bind_bounce(
                    lhs,
                    hole.clone(),
                    CoreExpr::Case {
                        scrutinee: Box::new(CoreExpr::Var(hole)),
                        alts,
                        default,
                    },
                    ctx,
                    fresh,
                    lifted,
                )
            }
        }
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => CoreExpr::Join {
            name,
            params,
            body: Box::new(bounce_transform_expr(*body, ctx, fresh, lifted)),
            cont: Box::new(bounce_transform_expr(*cont, ctx, fresh, lifted)),
        },
        CoreExpr::HostCall { eff, op, args } => {
            if let Some(pos) = args
                .iter()
                .position(|a| expr_needs_bounce(a, ctx.bounce_funcs, ctx.has_bounce_closures))
            {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                let mut new_args = args;
                let sub = std::mem::replace(&mut new_args[pos], CoreExpr::Var(hole.clone()));
                let lhs = bounce_transform_expr(sub, ctx, fresh, lifted);
                return bind_bounce(
                    lhs,
                    hole,
                    CoreExpr::HostCall {
                        eff,
                        op,
                        args: new_args,
                    },
                    ctx,
                    fresh,
                    lifted,
                );
            }
            CoreExpr::HostCall {
                eff,
                op,
                args: args
                    .into_iter()
                    .map(|a| bounce_transform_expr(a, ctx, fresh, lifted))
                    .collect(),
            }
        }
        CoreExpr::Perform { eff, op, args } => {
            if let Some(pos) = args
                .iter()
                .position(|a| expr_needs_bounce(a, ctx.bounce_funcs, ctx.has_bounce_closures))
            {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                let mut new_args = args;
                let sub = std::mem::replace(&mut new_args[pos], CoreExpr::Var(hole.clone()));
                let lhs = bounce_transform_expr(sub, ctx, fresh, lifted);
                return bind_bounce(
                    lhs,
                    hole,
                    CoreExpr::Perform {
                        eff,
                        op,
                        args: new_args,
                    },
                    ctx,
                    fresh,
                    lifted,
                );
            }
            let Some(&op_id) = ctx.op_ids.get(&op) else {
                return CoreExpr::Perform { eff, op, args };
            };
            let args_pack = match args.len() {
                0 => CoreExpr::IntLit(0),
                1 => args.into_iter().next().unwrap_or(CoreExpr::IntLit(0)),
                _ => CoreExpr::MakeCon {
                    tag: TAG_EFF_ARGS,
                    ctor_name: "__EffArgs".to_owned(),
                    fields: args,
                },
            };
            CoreExpr::MakeCon {
                tag: TAG_EFF_YIELD,
                ctor_name: "__EffYield".to_owned(),
                fields: vec![
                    CoreExpr::IntLit(op_id),
                    args_pack,
                    CoreExpr::Closure {
                        func: "__eff_id".to_owned(),
                        captures: Vec::new(),
                    },
                ],
            }
        }
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            if ctx.handle_dispatch_funcs.contains(&func) {
                return if ctx.bounce_funcs.contains(&func) {
                    CoreExpr::App {
                        func,
                        args,
                        is_tail,
                    }
                } else {
                    CoreExpr::MakeCon {
                        tag: TAG_EFF_DONE,
                        ctor_name: "__EffDone".to_owned(),
                        fields: vec![CoreExpr::App {
                            func,
                            args,
                            is_tail,
                        }],
                    }
                };
            }
            if let Some(pos) = args
                .iter()
                .position(|a| expr_needs_bounce(a, ctx.bounce_funcs, ctx.has_bounce_closures))
            {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                let mut new_args = args;
                let sub = std::mem::replace(&mut new_args[pos], CoreExpr::Var(hole.clone()));
                let lhs = bounce_transform_expr(sub, ctx, fresh, lifted);
                return bind_bounce(
                    lhs,
                    hole,
                    CoreExpr::App {
                        func,
                        args: new_args,
                        is_tail,
                    },
                    ctx,
                    fresh,
                    lifted,
                );
            }
            if ctx.bounce_funcs.contains(&func) {
                CoreExpr::App {
                    func,
                    args,
                    is_tail,
                }
            } else {
                CoreExpr::MakeCon {
                    tag: TAG_EFF_DONE,
                    ctor_name: "__EffDone".to_owned(),
                    fields: vec![CoreExpr::App {
                        func,
                        args,
                        is_tail,
                    }],
                }
            }
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            if expr_needs_bounce(&closure, ctx.bounce_funcs, ctx.has_bounce_closures) {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                let lhs = bounce_transform_expr(*closure, ctx, fresh, lifted);
                return bind_bounce(
                    lhs,
                    hole.clone(),
                    CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Var(hole)),
                        args,
                        is_tail,
                    },
                    ctx,
                    fresh,
                    lifted,
                );
            }
            if let Some(pos) = args
                .iter()
                .position(|a| expr_needs_bounce(a, ctx.bounce_funcs, ctx.has_bounce_closures))
            {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                let mut new_args = args;
                let sub = std::mem::replace(&mut new_args[pos], CoreExpr::Var(hole.clone()));
                let lhs = bounce_transform_expr(sub, ctx, fresh, lifted);
                return bind_bounce(
                    lhs,
                    hole,
                    CoreExpr::CallClosure {
                        closure,
                        args: new_args,
                        is_tail,
                    },
                    ctx,
                    fresh,
                    lifted,
                );
            }
            if ctx.has_bounce_closures {
                CoreExpr::CallClosure {
                    closure,
                    args,
                    is_tail,
                }
            } else {
                CoreExpr::MakeCon {
                    tag: TAG_EFF_DONE,
                    ctor_name: "__EffDone".to_owned(),
                    fields: vec![CoreExpr::CallClosure {
                        closure,
                        args,
                        is_tail,
                    }],
                }
            }
        }
        CoreExpr::Throw(e) => {
            let id = *fresh;
            *fresh += 1;
            let hole = format!("__eff_h_{id}");
            let lhs = bounce_transform_expr(*e, ctx, fresh, lifted);
            bind_bounce(
                lhs,
                hole.clone(),
                CoreExpr::Throw(Box::new(CoreExpr::Var(hole))),
                ctx,
                fresh,
                lifted,
            )
        }
        CoreExpr::While { cond, body } => {
            let mut fv = BTreeSet::new();
            collect_free_vars(&cond, &mut fv);
            collect_free_vars(&body, &mut fv);
            for tf in ctx.top_fns.iter() {
                fv.remove(tf);
            }
            let caps: Vec<String> = fv.into_iter().collect();
            let cap_exprs: Vec<CoreExpr> = caps.iter().cloned().map(CoreExpr::Var).collect();

            let id = *fresh;
            *fresh += 1;
            let while_fn = format!("__eff_while_{id}");
            ctx.bounce_funcs.insert(while_fn.clone());
            ctx.top_fns.insert(while_fn.clone());

            let loop_raw = CoreExpr::If {
                cond,
                then_br: Box::new(CoreExpr::Let {
                    name: format!("__eff_wu_{id}"),
                    value: body,
                    body: Box::new(CoreExpr::App {
                        func: while_fn.clone(),
                        args: cap_exprs.clone(),
                        is_tail: true,
                    }),
                    purity: Purity::PartialPure,
                }),
                else_br: Box::new(CoreExpr::UnitLit),
            };
            let loop_bounce = bounce_transform_expr(loop_raw, ctx, fresh, lifted);
            let param_types = vec![ValType::Unknown; caps.len()];
            lifted.push(CoreFunc {
                name: while_fn.clone(),
                is_pub: false,
                params: caps,
                param_types,
                ret_type: ValType::HeapPtr,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: infer_expr_purity(&loop_bounce),
                body: loop_bounce,
            });
            CoreExpr::App {
                func: while_fn,
                args: cap_exprs,
                is_tail: false,
            }
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let body_bounce = bounce_transform_expr(*body, ctx, fresh, lifted);
            let handler_bounce = bounce_transform_expr(*handler, ctx, fresh, lifted);
            let mut fv = BTreeSet::new();
            collect_free_vars(&handler_bounce, &mut fv);
            fv.remove(&catch_var);
            for tf in ctx.top_fns.iter() {
                fv.remove(tf);
            }
            let caps: Vec<String> = fv.into_iter().collect();
            let cap_exprs: Vec<CoreExpr> = caps.iter().cloned().map(CoreExpr::Var).collect();

            let id = *fresh;
            *fresh += 1;
            let guard_fn = format!("__eff_try_guard_{id}");
            let cont_fn = format!("__eff_try_cont_{id}");
            ctx.top_fns.insert(guard_fn.clone());
            ctx.top_fns.insert(cont_fn.clone());

            let b_var = format!("__eff_tb_{id}");
            let dv = format!("__eff_td_{id}");
            let opv = format!("__eff_top_{id}");
            let argv = format!("__eff_targs_{id}");
            let kinv = format!("__eff_tkin_{id}");
            let rvv = format!("__eff_trv_{id}");

            let mut cont_caps = cap_exprs.clone();
            cont_caps.push(CoreExpr::Var(kinv.clone()));

            let guard_body = CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Var(b_var.clone())),
                alts: vec![
                    CoreAlt {
                        tag: TAG_EFF_DONE,
                        ctor_name: "__EffDone".to_owned(),
                        bindings: vec![dv.clone()],
                        body: CoreExpr::MakeCon {
                            tag: TAG_EFF_DONE,
                            ctor_name: "__EffDone".to_owned(),
                            fields: vec![CoreExpr::Var(dv)],
                        },
                    },
                    CoreAlt {
                        tag: TAG_EFF_YIELD,
                        ctor_name: "__EffYield".to_owned(),
                        bindings: vec![opv.clone(), argv.clone(), kinv.clone()],
                        body: CoreExpr::MakeCon {
                            tag: TAG_EFF_YIELD,
                            ctor_name: "__EffYield".to_owned(),
                            fields: vec![
                                CoreExpr::Var(opv),
                                CoreExpr::Var(argv),
                                CoreExpr::Closure {
                                    func: cont_fn.clone(),
                                    captures: cont_caps,
                                },
                            ],
                        },
                    },
                ],
                default: None,
            };
            let mut guard_params = caps.clone();
            guard_params.push(b_var);
            let mut guard_param_types = vec![ValType::Unknown; guard_params.len()];
            if let Some(last) = guard_param_types.last_mut() {
                *last = ValType::HeapPtr;
            }
            lifted.push(CoreFunc {
                name: guard_fn.clone(),
                is_pub: false,
                params: guard_params,
                param_types: guard_param_types,
                ret_type: ValType::HeapPtr,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: infer_expr_purity(&guard_body),
                body: guard_body,
            });

            let mut cont_call_args = cap_exprs.clone();
            cont_call_args.push(CoreExpr::TryCatch {
                body: Box::new(CoreExpr::CallClosure {
                    closure: Box::new(CoreExpr::Var(kinv.clone())),
                    args: vec![CoreExpr::Var(rvv.clone())],
                    is_tail: false,
                }),
                catch_var: catch_var.clone(),
                handler: Box::new(handler_bounce.clone()),
            });
            let cont_body = CoreExpr::App {
                func: guard_fn.clone(),
                args: cont_call_args,
                is_tail: true,
            };
            let mut cont_params = caps;
            cont_params.push(kinv);
            cont_params.push(rvv);
            let cont_param_types = vec![ValType::Unknown; cont_params.len()];
            lifted.push(CoreFunc {
                name: cont_fn,
                is_pub: false,
                params: cont_params,
                param_types: cont_param_types,
                ret_type: ValType::HeapPtr,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: infer_expr_purity(&cont_body),
                body: cont_body,
            });

            let mut init_args = cap_exprs;
            init_args.push(CoreExpr::TryCatch {
                body: Box::new(body_bounce),
                catch_var,
                handler: Box::new(handler_bounce),
            });
            CoreExpr::App {
                func: guard_fn,
                args: init_args,
                is_tail: false,
            }
        }
        other => {
            match split_first_bounce_subexpr(
                other,
                ctx.bounce_funcs,
                ctx.has_bounce_closures,
                fresh,
            ) {
                Ok((sub, (hole, residual_expr))) => {
                    let lhs = bounce_transform_expr(sub, ctx, fresh, lifted);
                    bind_bounce(lhs, hole, residual_expr, ctx, fresh, lifted)
                }
                Err(unsplit) => CoreExpr::MakeCon {
                    tag: TAG_EFF_DONE,
                    ctor_name: "__EffDone".to_owned(),
                    fields: vec![unsplit],
                },
            }
        }
    }
}

fn split_first_bounce_subexpr(
    expr: CoreExpr,
    bounce_funcs: &BTreeSet<String>,
    has_bounce_closures: bool,
    fresh: &mut usize,
) -> Result<(CoreExpr, (String, CoreExpr)), CoreExpr> {
    let pick = |items: Vec<CoreExpr>,
                rebuild: &dyn Fn(Vec<CoreExpr>) -> CoreExpr,
                fresh: &mut usize|
     -> Result<(CoreExpr, (String, CoreExpr)), CoreExpr> {
        let Some(pos) = items
            .iter()
            .position(|a| expr_needs_bounce(a, bounce_funcs, has_bounce_closures))
        else {
            return Err(rebuild(items));
        };
        let id = *fresh;
        *fresh += 1;
        let hole = format!("__eff_h_{id}");
        let mut new_items = items;
        let sub = std::mem::replace(&mut new_items[pos], CoreExpr::Var(hole.clone()));
        Ok((sub, (hole, rebuild(new_items))))
    };

    match expr {
        CoreExpr::Prim { op, args } => pick(args, &|a| CoreExpr::Prim { op, args: a }, fresh),
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => pick(
            fields,
            &|f| CoreExpr::MakeCon {
                tag,
                ctor_name: ctor_name.clone(),
                fields: f,
            },
            fresh,
        ),
        CoreExpr::BuiltinCall { name, args } => pick(
            args,
            &|a| CoreExpr::BuiltinCall {
                name: name.clone(),
                args: a,
            },
            fresh,
        ),
        CoreExpr::Closure { func, captures } => pick(
            captures,
            &|c| CoreExpr::Closure {
                func: func.clone(),
                captures: c,
            },
            fresh,
        ),
        CoreExpr::Jump { name, args } => pick(
            args,
            &|a| CoreExpr::Jump {
                name: name.clone(),
                args: a,
            },
            fresh,
        ),
        CoreExpr::Force(inner) => {
            if expr_needs_bounce(&inner, bounce_funcs, has_bounce_closures) {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                Ok((
                    *inner,
                    (hole.clone(), CoreExpr::Force(Box::new(CoreExpr::Var(hole)))),
                ))
            } else {
                Err(CoreExpr::Force(inner))
            }
        }
        CoreExpr::Resume(inner) => {
            if expr_needs_bounce(&inner, bounce_funcs, has_bounce_closures) {
                let id = *fresh;
                *fresh += 1;
                let hole = format!("__eff_h_{id}");
                Ok((
                    *inner,
                    (
                        hole.clone(),
                        CoreExpr::Resume(Box::new(CoreExpr::Var(hole))),
                    ),
                ))
            } else {
                Err(CoreExpr::Resume(inner))
            }
        }
        other => Err(other),
    }
}

fn bind_bounce(
    lhs_bounce: CoreExpr,
    var: String,
    rhs: CoreExpr,
    ctx: &mut BounceCtx<'_>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
) -> CoreExpr {
    let rhs_bounce = bounce_transform_expr(rhs, ctx, fresh, lifted);
    let mut fv = BTreeSet::new();
    collect_free_vars(&rhs_bounce, &mut fv);
    fv.remove(&var);
    for tf in ctx.top_fns.iter() {
        fv.remove(tf);
    }
    let caps: Vec<String> = fv.into_iter().collect();

    let id = *fresh;
    *fresh += 1;
    let k_fn = format!("__eff_k_{id}");
    let mut params = caps.clone();
    params.push(var);
    let param_types = vec![ValType::Unknown; params.len()];
    lifted.push(CoreFunc {
        name: k_fn.clone(),
        is_pub: false,
        params,
        param_types,
        ret_type: ValType::HeapPtr,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: infer_expr_purity(&rhs_bounce),
        body: rhs_bounce,
    });

    let k_clo = CoreExpr::Closure {
        func: k_fn,
        captures: caps.into_iter().map(CoreExpr::Var).collect(),
    };
    CoreExpr::App {
        func: "__eff_bind".to_owned(),
        args: vec![lhs_bounce, k_clo],
        is_tail: false,
    }
}

#[allow(clippy::too_many_arguments)]
fn lower_handle_on_bounce(
    body: CoreExpr,
    handlers: &[CoreHandler],
    ret: Option<(String, Box<CoreExpr>)>,
    returns_bounce: bool,
    has_bounce_closures: bool,
    info: &EffectProgramInfo,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    top_fns: &mut BTreeSet<String>,
    bounce_returning_funcs: &mut BTreeSet<String>,
    handle_dispatch_funcs: &mut BTreeSet<String>,
) -> CoreExpr {
    let id = *fresh;
    *fresh += 1;
    let handle_fn = format!("__eff_handle_{id}");
    top_fns.insert(handle_fn.clone());
    handle_dispatch_funcs.insert(handle_fn.clone());
    if returns_bounce {
        bounce_returning_funcs.insert(handle_fn.clone());
    }

    let body_bounce = {
        let mut bctx = BounceCtx {
            bounce_funcs: bounce_returning_funcs,
            handle_dispatch_funcs,
            op_ids: &info.op_ids,
            has_bounce_closures,
            top_fns,
        };
        bounce_transform_expr(body, &mut bctx, fresh, lifted)
    };

    let mut fv = collect_handlers_and_ret_free_vars(handlers, &ret);
    for tf in top_fns.iter() {
        fv.remove(tf);
    }
    let caps: Vec<String> = fv.into_iter().collect();
    let cap_set: BTreeSet<String> = caps.iter().cloned().collect();
    let cap_exprs: Vec<CoreExpr> = caps.iter().cloned().map(CoreExpr::Var).collect();

    let bounce_var = format!("__eff_hb_{id}");
    let done_var = format!("__eff_hd_{id}");
    let op_var = format!("__eff_hop_{id}");
    let args_var = format!("__eff_hargs_{id}");
    let k_var = format!("__eff_hk_{id}");

    let done_raw = wrap_ret(CoreExpr::Var(done_var.clone()), ret);
    let done_branch = if returns_bounce {
        let mut bctx = BounceCtx {
            bounce_funcs: bounce_returning_funcs,
            handle_dispatch_funcs,
            op_ids: &info.op_ids,
            has_bounce_closures,
            top_fns,
        };
        bounce_transform_expr(done_raw, &mut bctx, fresh, lifted)
    } else {
        done_raw
    };

    let mut yield_branch = if returns_bounce {
        let rid = *fresh;
        *fresh += 1;
        let rehandle_fn = format!("__eff_rehandle_{rid}");
        let rk = format!("__eff_rk_{rid}");
        let rv = format!("__eff_rv_{rid}");
        let mut rparams = caps.clone();
        rparams.push(rk.clone());
        rparams.push(rv.clone());
        let mut rcall_args = cap_exprs.clone();
        rcall_args.push(CoreExpr::CallClosure {
            closure: Box::new(CoreExpr::Var(rk)),
            args: vec![CoreExpr::Var(rv)],
            is_tail: false,
        });
        let rbody = CoreExpr::App {
            func: handle_fn.clone(),
            args: rcall_args,
            is_tail: true,
        };
        let rparam_types = vec![ValType::Unknown; rparams.len()];
        top_fns.insert(rehandle_fn.clone());
        lifted.push(CoreFunc {
            name: rehandle_fn.clone(),
            is_pub: false,
            params: rparams,
            param_types: rparam_types,
            ret_type: ValType::HeapPtr,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: Purity::PartialPure,
            body: rbody,
        });
        let mut rcaps = cap_exprs.clone();
        rcaps.push(CoreExpr::Var(k_var.clone()));
        CoreExpr::MakeCon {
            tag: TAG_EFF_YIELD,
            ctor_name: "__EffYield".to_owned(),
            fields: vec![
                CoreExpr::Var(op_var.clone()),
                CoreExpr::Var(args_var.clone()),
                CoreExpr::Closure {
                    func: rehandle_fn,
                    captures: rcaps,
                },
            ],
        }
    } else {
        CoreExpr::IntLit(0)
    };

    for h in handlers.iter().rev() {
        let Some(&target_op_id) = info.op_ids.get(&h.op) else {
            continue;
        };
        let mut h_body = replace_resume_with_handle(
            h.body.clone(),
            &handle_fn,
            &cap_exprs,
            &k_var,
            !returns_bounce && matches!(h.body, CoreExpr::Resume(_)),
        );
        if returns_bounce {
            let mut bctx = BounceCtx {
                bounce_funcs: bounce_returning_funcs,
                handle_dispatch_funcs,
                op_ids: &info.op_ids,
                has_bounce_closures,
                top_fns,
            };
            h_body = bounce_transform_expr(h_body, &mut bctx, fresh, lifted);
        }

        let mut renamed_params = Vec::with_capacity(h.params.len());
        for p in &h.params {
            if cap_set.contains(p) {
                let pid = *fresh;
                *fresh += 1;
                let np = format!("{p}__bh_{pid}");
                h_body = rename_var_in_expr(h_body, p, &np);
                renamed_params.push(np);
            } else {
                renamed_params.push(p.clone());
            }
        }

        let unpacked_arm = match renamed_params.len() {
            0 => h_body,
            1 => CoreExpr::Let {
                name: renamed_params[0].clone(),
                value: Box::new(CoreExpr::Var(args_var.clone())),
                body: Box::new(h_body),
                purity: Purity::TotalPure,
            },
            _ => CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Var(args_var.clone())),
                alts: vec![CoreAlt {
                    tag: TAG_EFF_ARGS,
                    ctor_name: "__EffArgs".to_owned(),
                    bindings: renamed_params,
                    body: h_body,
                }],
                default: None,
            },
        };

        yield_branch = CoreExpr::If {
            cond: Box::new(CoreExpr::Prim {
                op: PrimOp::Eq,
                args: vec![
                    CoreExpr::Var(op_var.clone()),
                    CoreExpr::IntLit(target_op_id),
                ],
            }),
            then_br: Box::new(unpacked_arm),
            else_br: Box::new(yield_branch),
        };
    }

    let handle_body = CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Var(bounce_var.clone())),
        alts: vec![
            CoreAlt {
                tag: TAG_EFF_DONE,
                ctor_name: "__EffDone".to_owned(),
                bindings: vec![done_var],
                body: done_branch,
            },
            CoreAlt {
                tag: TAG_EFF_YIELD,
                ctor_name: "__EffYield".to_owned(),
                bindings: vec![op_var, args_var, k_var],
                body: yield_branch,
            },
        ],
        default: None,
    };

    let mut params = caps;
    params.push(bounce_var);
    let mut param_types = vec![ValType::Unknown; params.len()];
    if let Some(last) = param_types.last_mut() {
        *last = ValType::HeapPtr;
    }
    lifted.push(CoreFunc {
        name: handle_fn.clone(),
        is_pub: false,
        params,
        param_types,
        ret_type: if returns_bounce {
            ValType::HeapPtr
        } else {
            ValType::Unknown
        },
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: infer_expr_purity(&handle_body),
        body: handle_body,
    });

    let mut call_args = cap_exprs;
    call_args.push(body_bounce);
    CoreExpr::App {
        func: handle_fn,
        args: call_args,
        is_tail: false,
    }
}

fn replace_resume_with_handle(
    expr: CoreExpr,
    handle_fn: &str,
    captures: &[CoreExpr],
    k_var: &str,
    allow_tail: bool,
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::Resume(arg) => {
            let mut call_args = captures.to_vec();
            call_args.push(CoreExpr::CallClosure {
                closure: Box::new(CoreExpr::Var(k_var.to_owned())),
                args: vec![*arg],
                is_tail: false,
            });
            CoreExpr::App {
                func: handle_fn.to_owned(),
                args: call_args,
                is_tail: allow_tail,
            }
        }
        other => other,
    })
}

fn expr_calls_bounce_any(
    expr: &CoreExpr,
    bounce_funcs: &BTreeSet<String>,
    has_bounce_closures: bool,
) -> bool {
    match expr {
        CoreExpr::App { func, args, .. } => {
            bounce_funcs.contains(func)
                || args
                    .iter()
                    .any(|a| expr_calls_bounce_any(a, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::Closure { func, captures } => {
            bounce_funcs.contains(func)
                || captures
                    .iter()
                    .any(|c| expr_calls_bounce_any(c, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            has_bounce_closures
                || expr_calls_bounce_any(closure, bounce_funcs, has_bounce_closures)
                || args
                    .iter()
                    .any(|a| expr_calls_bounce_any(a, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => {
            expr_calls_bounce_any(value, bounce_funcs, has_bounce_closures)
                || expr_calls_bounce_any(body, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| expr_calls_bounce_any(&b.value, bounce_funcs, has_bounce_closures))
                || expr_calls_bounce_any(body, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            expr_calls_bounce_any(e, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Throw(e) => expr_calls_bounce_any(e, bounce_funcs, has_bounce_closures),
        CoreExpr::While { cond, body } => {
            expr_calls_bounce_any(cond, bounce_funcs, has_bounce_closures)
                || expr_calls_bounce_any(body, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            expr_calls_bounce_any(body, bounce_funcs, has_bounce_closures)
                || expr_calls_bounce_any(handler, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| expr_calls_bounce_any(a, bounce_funcs, has_bounce_closures)),
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            expr_calls_bounce_any(cond, bounce_funcs, has_bounce_closures)
                || expr_calls_bounce_any(then_br, bounce_funcs, has_bounce_closures)
                || expr_calls_bounce_any(else_br, bounce_funcs, has_bounce_closures)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            expr_calls_bounce_any(scrutinee, bounce_funcs, has_bounce_closures)
                || alts
                    .iter()
                    .any(|a| expr_calls_bounce_any(&a.body, bounce_funcs, has_bounce_closures))
                || default
                    .as_deref()
                    .is_some_and(|d| expr_calls_bounce_any(d, bounce_funcs, has_bounce_closures))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            expr_calls_bounce_any(body, bounce_funcs, has_bounce_closures)
                || handlers
                    .iter()
                    .any(|h| expr_calls_bounce_any(&h.body, bounce_funcs, has_bounce_closures))
                || ret.as_ref().is_some_and(|(_, r)| {
                    expr_calls_bounce_any(r, bounce_funcs, has_bounce_closures)
                })
        }
        _ => false,
    }
}

fn mark_uncaught_effect_calls(
    expr: CoreExpr,
    caught: &BTreeSet<String>,
    info: &EffectProgramInfo,
) -> CoreExpr {
    match expr {
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut inner = caught.clone();
            let new_handlers: Vec<CoreHandler> = handlers
                .into_iter()
                .map(|h| {
                    inner.insert(h.op.clone());
                    CoreHandler {
                        op: h.op,
                        params: h.params,
                        kind: h.kind,
                        body: mark_uncaught_effect_calls(h.body, caught, info),
                    }
                })
                .collect();
            let new_body = Box::new(mark_uncaught_effect_calls(*body, &inner, info));
            let new_ret =
                ret.map(|(v, b)| (v, Box::new(mark_uncaught_effect_calls(*b, caught, info))));
            CoreExpr::Handle {
                body: new_body,
                handlers: new_handlers,
                ret: new_ret,
            }
        }
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            if info.is_bounce(&func)
                && let Some(missing) = info
                    .ops(&func)
                    .and_then(|ops| ops.iter().find(|op| !caught.contains(*op)))
            {
                return CoreExpr::Perform {
                    eff: None,
                    op: missing.clone(),
                    args: Vec::new(),
                };
            }
            CoreExpr::App {
                func,
                args: args
                    .into_iter()
                    .map(|a| mark_uncaught_effect_calls(a, caught, info))
                    .collect(),
                is_tail,
            }
        }
        other => map_expr_children(other, &mut |child| {
            mark_uncaught_effect_calls(child, caught, info)
        }),
    }
}

pub fn collect_free_vars(expr: &CoreExpr, out: &mut BTreeSet<String>) {
    match expr {
        CoreExpr::Var(v) => {
            out.insert(v.clone());
        }
        CoreExpr::Let {
            name, value, body, ..
        }
        | CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            collect_free_vars(value, out);
            let mut inner = BTreeSet::new();
            collect_free_vars(body, &mut inner);
            inner.remove(name);
            out.extend(inner);
        }
        CoreExpr::LetRec { bindings, body } => {
            let mut inner = BTreeSet::new();
            for b in bindings {
                collect_free_vars(&b.value, &mut inner);
            }
            collect_free_vars(body, &mut inner);
            for b in bindings {
                inner.remove(&b.name);
            }
            out.extend(inner);
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                collect_free_vars(a, out);
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            collect_free_vars(cond, out);
            collect_free_vars(then_br, out);
            collect_free_vars(else_br, out);
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            collect_free_vars(e, out);
        }
        CoreExpr::RecordMake { fields } => {
            for (_, v) in fields {
                collect_free_vars(v, out);
            }
        }
        CoreExpr::RecordGet { record, .. } => {
            collect_free_vars(record, out);
        }
        CoreExpr::RecordSet { record, value, .. } => {
            collect_free_vars(record, out);
            collect_free_vars(value, out);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_free_vars(scrutinee, out);
            for alt in alts {
                let mut afv = BTreeSet::new();
                collect_free_vars(&alt.body, &mut afv);
                for b in &alt.bindings {
                    afv.remove(b);
                }
                out.extend(afv);
            }
            if let Some(d) = default {
                collect_free_vars(d, out);
            }
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            let mut bfv = BTreeSet::new();
            collect_free_vars(body, &mut bfv);
            for p in params {
                bfv.remove(p);
            }
            out.extend(bfv);
            collect_free_vars(cont, out);
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            collect_free_vars(closure, out);
            for a in args {
                collect_free_vars(a, out);
            }
        }
        CoreExpr::Closure { captures, .. } => {
            for c in captures {
                collect_free_vars(c, out);
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_free_vars(body, out);
            for h in handlers {
                let mut hfv = BTreeSet::new();
                collect_free_vars(&h.body, &mut hfv);
                for p in &h.params {
                    hfv.remove(p);
                }
                out.extend(hfv);
            }
            if let Some((var, ret_body)) = ret {
                let mut rfv = BTreeSet::new();
                collect_free_vars(ret_body, &mut rfv);
                rfv.remove(var);
                out.extend(rfv);
            }
        }
        CoreExpr::Throw(e) => collect_free_vars(e, out),
        CoreExpr::While { cond, body } => {
            collect_free_vars(cond, out);
            collect_free_vars(body, out);
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            collect_free_vars(body, out);
            let mut hfv = BTreeSet::new();
            collect_free_vars(handler, &mut hfv);
            hfv.remove(catch_var);
            out.extend(hfv);
        }
        CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased => {}
    }
}

pub fn collect_free_vars_and_calls(
    expr: &CoreExpr,
    fv: &mut BTreeSet<String>,
    calls: &mut BTreeSet<String>,
) {
    collect_free_vars(expr, fv);
    collect_app_targets(expr, calls);
}

fn collect_app_targets(expr: &CoreExpr, calls: &mut BTreeSet<String>) {
    match expr {
        CoreExpr::App { func, args, .. } => {
            calls.insert(func.clone());
            for a in args {
                collect_app_targets(a, calls);
            }
        }
        CoreExpr::Closure { func, captures } => {
            calls.insert(func.clone());
            for c in captures {
                collect_app_targets(c, calls);
            }
        }
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            collect_app_targets(value, calls);
            collect_app_targets(body, calls);
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                collect_app_targets(&b.value, calls);
            }
            collect_app_targets(body, calls);
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                collect_app_targets(a, calls);
            }
        }
        CoreExpr::MakeCon { fields, .. } => {
            for a in fields {
                collect_app_targets(a, calls);
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            collect_app_targets(cond, calls);
            collect_app_targets(then_br, calls);
            collect_app_targets(else_br, calls);
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            collect_app_targets(e, calls);
        }
        CoreExpr::Throw(e) => collect_app_targets(e, calls),
        CoreExpr::While { cond, body } => {
            collect_app_targets(cond, calls);
            collect_app_targets(body, calls);
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            collect_app_targets(body, calls);
            collect_app_targets(handler, calls);
        }
        CoreExpr::RecordMake { fields } => {
            for (_, v) in fields {
                collect_app_targets(v, calls);
            }
        }
        CoreExpr::RecordGet { record, .. } => {
            collect_app_targets(record, calls);
        }
        CoreExpr::RecordSet { record, value, .. } => {
            collect_app_targets(record, calls);
            collect_app_targets(value, calls);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_app_targets(scrutinee, calls);
            for alt in alts {
                collect_app_targets(&alt.body, calls);
            }
            if let Some(d) = default {
                collect_app_targets(d, calls);
            }
        }
        CoreExpr::Join { body, cont, .. } => {
            collect_app_targets(body, calls);
            collect_app_targets(cont, calls);
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            collect_app_targets(closure, calls);
            for a in args {
                collect_app_targets(a, calls);
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_app_targets(body, calls);
            for h in handlers {
                collect_app_targets(&h.body, calls);
            }
            if let Some((_, ret_body)) = ret {
                collect_app_targets(ret_body, calls);
            }
        }
        CoreExpr::Var(_)
        | CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased => {}
    }
}

fn collect_app_target_ids(
    root: &CoreExpr,
    fn_syms: &RefSymTable<'_>,
    seen: &mut BitSet,
    out: &mut Vec<SymId>,
) {
    let mut stack: Vec<&CoreExpr> = vec![root];
    while let Some(expr) = stack.pop() {
        match expr {
            CoreExpr::App { func, args, .. } => {
                if let Some(id) = fn_syms.get(func)
                    && seen.insert(id.as_usize())
                {
                    out.push(id);
                }
                stack.extend(args);
            }
            CoreExpr::Closure { func, captures } => {
                if let Some(id) = fn_syms.get(func)
                    && seen.insert(id.as_usize())
                {
                    out.push(id);
                }
                stack.extend(captures);
            }
            CoreExpr::Let { value, body, .. }
            | CoreExpr::LetThunk { value, body, .. }
            | CoreExpr::Join {
                body, cont: value, ..
            } => {
                stack.push(value);
                stack.push(body);
            }
            CoreExpr::LetRec { bindings, body } => {
                for b in bindings {
                    stack.push(&b.value);
                }
                stack.push(body);
            }
            CoreExpr::Prim { args, .. }
            | CoreExpr::BuiltinCall { args, .. }
            | CoreExpr::HostCall { args, .. }
            | CoreExpr::Perform { args, .. }
            | CoreExpr::Jump { args, .. }
            | CoreExpr::MakeCon { fields: args, .. } => stack.extend(args),
            CoreExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push(cond);
                stack.push(then_br);
                stack.push(else_br);
            }
            CoreExpr::Force(e)
            | CoreExpr::Resume(e)
            | CoreExpr::Assume { body: e, .. }
            | CoreExpr::Throw(e) => stack.push(e),
            CoreExpr::While { cond, body } => {
                stack.push(cond);
                stack.push(body);
            }
            CoreExpr::TryCatch { body, handler, .. } => {
                stack.push(body);
                stack.push(handler);
            }
            CoreExpr::RecordMake { fields } => {
                for (_, v) in fields {
                    stack.push(v);
                }
            }
            CoreExpr::RecordGet { record, .. } => stack.push(record),
            CoreExpr::RecordSet { record, value, .. } => {
                stack.push(record);
                stack.push(value);
            }
            CoreExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                stack.push(scrutinee);
                for alt in alts {
                    stack.push(&alt.body);
                }
                if let Some(d) = default {
                    stack.push(d);
                }
            }
            CoreExpr::CallClosure { closure, args, .. } => {
                stack.push(closure);
                stack.extend(args);
            }
            CoreExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                stack.push(body);
                for h in handlers {
                    stack.push(&h.body);
                }
                if let Some((_, ret_body)) = ret {
                    stack.push(ret_body);
                }
            }
            CoreExpr::Var(_)
            | CoreExpr::IntLit(_)
            | CoreExpr::BoolLit(_)
            | CoreExpr::StrLit(_)
            | CoreExpr::HostOpaqueLit { .. }
            | CoreExpr::BigIntLit { .. }
            | CoreExpr::FloatLit(_)
            | CoreExpr::UnitLit
            | CoreExpr::Erased => {}
        }
    }
}

fn is_recursive_in_graph_id(
    start: usize,
    adj: &[Vec<SymId>],
    visited: &mut BitSet,
    stack: &mut Vec<usize>,
) -> bool {
    visited.clear();
    stack.clear();
    for &n in &adj[start] {
        stack.push(n.as_usize());
    }
    while let Some(cur) = stack.pop() {
        if cur == start {
            return true;
        }
        if visited.insert(cur) {
            for &n in &adj[cur] {
                stack.push(n.as_usize());
            }
        }
    }
    false
}

fn expr_node_count(expr: &CoreExpr) -> usize {
    match expr {
        CoreExpr::Var(_)
        | CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased => 1,
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            1 + expr_node_count(e)
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => 1 + expr_node_count(value) + expr_node_count(body),
        CoreExpr::LetRec { bindings, body } => {
            1 + bindings
                .iter()
                .map(|b| expr_node_count(&b.value))
                .sum::<usize>()
                + expr_node_count(body)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => 1 + args.iter().map(expr_node_count).sum::<usize>(),
        CoreExpr::CallClosure { closure, args, .. } => {
            1 + expr_node_count(closure) + args.iter().map(expr_node_count).sum::<usize>()
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => 1 + expr_node_count(cond) + expr_node_count(then_br) + expr_node_count(else_br),
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            1 + expr_node_count(scrutinee)
                + alts
                    .iter()
                    .map(|a| 1 + expr_node_count(&a.body))
                    .sum::<usize>()
                + default.as_deref().map_or(0, expr_node_count)
        }
        CoreExpr::Handle { .. } => 100,
        CoreExpr::While { cond, body } => 1 + expr_node_count(cond) + expr_node_count(body),
        CoreExpr::Throw(e) => 1 + expr_node_count(e),
        CoreExpr::RecordMake { fields } => {
            1 + fields
                .iter()
                .map(|(_, v)| expr_node_count(v))
                .sum::<usize>()
        }
        CoreExpr::RecordGet { record, .. } => 1 + expr_node_count(record),
        CoreExpr::RecordSet { record, value, .. } => {
            1 + expr_node_count(record) + expr_node_count(value)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            1 + expr_node_count(body) + expr_node_count(handler)
        }
    }
}

fn has_control_ops(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::HostCall { args, .. } => args.iter().any(has_control_ops),
        CoreExpr::Perform { .. }
        | CoreExpr::Handle { .. }
        | CoreExpr::Resume(_)
        | CoreExpr::Join { .. }
        | CoreExpr::Jump { .. }
        | CoreExpr::While { .. }
        | CoreExpr::Throw(_)
        | CoreExpr::TryCatch { .. } => true,
        CoreExpr::Force(e) | CoreExpr::Assume { body: e, .. } => has_control_ops(e),
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            has_control_ops(value) || has_control_ops(body)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| has_control_ops(&b.value)) || has_control_ops(body)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. } => args.iter().any(has_control_ops),
        CoreExpr::CallClosure { closure, args, .. } => {
            has_control_ops(closure) || args.iter().any(has_control_ops)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => has_control_ops(cond) || has_control_ops(then_br) || has_control_ops(else_br),
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            has_control_ops(scrutinee)
                || alts.iter().any(|a| has_control_ops(&a.body))
                || default.as_deref().is_some_and(has_control_ops)
        }
        _ => false,
    }
}

fn rename_bound_vars(
    expr: CoreExpr,
    renames: &mut BTreeMap<String, String>,
    fresh: &mut usize,
) -> CoreExpr {
    match expr {
        CoreExpr::Var(n) => CoreExpr::Var(renames.get(&n).cloned().unwrap_or(n)),
        CoreExpr::Assume { pred, body } => {
            let new_pred = match pred {
                ConstraintPred::GtZero(v) => {
                    ConstraintPred::GtZero(renames.get(&v).cloned().unwrap_or(v))
                }
                ConstraintPred::GeZero(v) => {
                    ConstraintPred::GeZero(renames.get(&v).cloned().unwrap_or(v))
                }
                ConstraintPred::NeZero(v) => {
                    ConstraintPred::NeZero(renames.get(&v).cloned().unwrap_or(v))
                }
            };
            CoreExpr::Assume {
                pred: new_pred,
                body: Box::new(rename_bound_vars(*body, renames, fresh)),
            }
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            let new_val = rename_bound_vars(*value, renames, fresh);
            let old = renames.get(&name).cloned();
            *fresh += 1;
            let new_name = format!("{name}__inl{}", *fresh);
            renames.insert(name.clone(), new_name.clone());
            let new_body = rename_bound_vars(*body, renames, fresh);
            if let Some(prev) = old {
                renames.insert(name, prev);
            } else {
                renames.remove(&name);
            }
            CoreExpr::Let {
                name: new_name,
                value: Box::new(new_val),
                body: Box::new(new_body),
                purity,
            }
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            let old = renames.get(&name).cloned();
            *fresh += 1;
            let new_name = format!("{name}__inl{}", *fresh);
            renames.insert(name.clone(), new_name.clone());
            let new_val = rename_bound_vars(*value, renames, fresh);
            let new_body = rename_bound_vars(*body, renames, fresh);
            if let Some(prev) = old {
                renames.insert(name, prev);
            } else {
                renames.remove(&name);
            }
            CoreExpr::LetThunk {
                name: new_name,
                cycle_mode,
                value: Box::new(new_val),
                body: Box::new(new_body),
            }
        }
        CoreExpr::LetRec { bindings, body } => {
            let mut saved = Vec::with_capacity(bindings.len());
            let mut new_names = Vec::with_capacity(bindings.len());
            for b in &bindings {
                saved.push((b.name.clone(), renames.get(&b.name).cloned()));
                *fresh += 1;
                let nn = format!("{}__inl{}", b.name, *fresh);
                renames.insert(b.name.clone(), nn.clone());
                new_names.push(nn);
            }
            let new_bindings = bindings
                .into_iter()
                .zip(new_names)
                .map(|(b, nn)| CoreRecBinding {
                    name: nn,
                    cycle_mode: b.cycle_mode,
                    value: rename_bound_vars(b.value, renames, fresh),
                })
                .collect();
            let new_body = rename_bound_vars(*body, renames, fresh);
            for (orig, prev) in saved {
                if let Some(p) = prev {
                    renames.insert(orig, p);
                } else {
                    renames.remove(&orig);
                }
            }
            CoreExpr::LetRec {
                bindings: new_bindings,
                body: Box::new(new_body),
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let new_scrut = rename_bound_vars(*scrutinee, renames, fresh);
            let mut new_alts = Vec::with_capacity(alts.len());
            for a in alts {
                let mut saved = Vec::with_capacity(a.bindings.len());
                let mut new_bindings = Vec::with_capacity(a.bindings.len());
                for b in a.bindings {
                    saved.push((b.clone(), renames.get(&b).cloned()));
                    *fresh += 1;
                    let nb = format!("{b}__inl{}", *fresh);
                    renames.insert(b, nb.clone());
                    new_bindings.push(nb);
                }
                let nb = rename_bound_vars(a.body, renames, fresh);
                for (b, prev) in saved {
                    if let Some(p) = prev {
                        renames.insert(b, p);
                    } else {
                        renames.remove(&b);
                    }
                }
                new_alts.push(CoreAlt {
                    tag: a.tag,
                    ctor_name: a.ctor_name,
                    bindings: new_bindings,
                    body: nb,
                });
            }
            let new_def = default.map(|d| Box::new(rename_bound_vars(*d, renames, fresh)));
            CoreExpr::Case {
                scrutinee: Box::new(new_scrut),
                alts: new_alts,
                default: new_def,
            }
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let new_body = rename_bound_vars(*body, renames, fresh);
            let old = renames.get(&catch_var).cloned();
            *fresh += 1;
            let new_cv = format!("{catch_var}__inl{}", *fresh);
            renames.insert(catch_var.clone(), new_cv.clone());
            let new_handler = rename_bound_vars(*handler, renames, fresh);
            if let Some(prev) = old {
                renames.insert(catch_var, prev);
            } else {
                renames.remove(&catch_var);
            }
            CoreExpr::TryCatch {
                body: Box::new(new_body),
                catch_var: new_cv,
                handler: Box::new(new_handler),
            }
        }
        other => map_expr_children(other, &mut |c| rename_bound_vars(c, renames, fresh)),
    }
}

fn propagate_tail_flag(expr: CoreExpr, allow_tail: bool) -> CoreExpr {
    if allow_tail {
        return expr;
    }
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::App { func, args, .. } => CoreExpr::App {
            func,
            args,
            is_tail: false,
        },
        CoreExpr::CallClosure { closure, args, .. } => CoreExpr::CallClosure {
            closure,
            args,
            is_tail: false,
        },
        other => other,
    })
}

fn expr_produces_unboxed_con(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::MakeCon { ctor_name, .. } => {
            ctor_name.starts_with("_UTuple") || ctor_name.starts_with("_USum")
        }
        CoreExpr::Let { body, .. }
        | CoreExpr::LetThunk { body, .. }
        | CoreExpr::LetRec { body, .. }
        | CoreExpr::Assume { body, .. } => expr_produces_unboxed_con(body),
        CoreExpr::If {
            then_br, else_br, ..
        } => expr_produces_unboxed_con(then_br) || expr_produces_unboxed_con(else_br),
        CoreExpr::Case { alts, default, .. } => {
            alts.iter().any(|a| expr_produces_unboxed_con(&a.body))
                || default.as_deref().is_some_and(expr_produces_unboxed_con)
        }
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Demand {
    Absent,
    Lazy,
    Strict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InlineBudget {
    pub default_max_nodes: usize,
    pub inlinable_max_nodes: usize,
    pub always_max_nodes: usize,
    pub multi_use_max_calls: usize,
    pub callsite_cost_budget: usize,
    pub caller_max_nodes: usize,
    pub max_program_growth_nodes: usize,
}

impl InlineBudget {
    pub const DEFAULT_MAX_NODES: usize = 32;
    pub const INLINABLE_MAX_NODES: usize = 128;
    pub const ALWAYS_MAX_NODES: usize = 256;
    pub const MULTI_USE_MAX_CALLS: usize = 8;
    pub const CALLSITE_COST_BUDGET: usize = 128;
    pub const CALLER_MAX_NODES: usize = 2048;

    #[must_use]
    pub fn for_total_nodes(initial_total_nodes: usize) -> Self {
        Self {
            default_max_nodes: Self::DEFAULT_MAX_NODES,
            inlinable_max_nodes: Self::INLINABLE_MAX_NODES,
            always_max_nodes: Self::ALWAYS_MAX_NODES,
            multi_use_max_calls: Self::MULTI_USE_MAX_CALLS,
            callsite_cost_budget: Self::CALLSITE_COST_BUDGET,
            caller_max_nodes: Self::CALLER_MAX_NODES,
            max_program_growth_nodes: (initial_total_nodes / 2).max(4096),
        }
    }
}

fn count_static_fn_refs(expr: &CoreExpr, fn_syms: &RefSymTable<'_>, counts: &mut [usize]) {
    let mut stack = Vec::with_capacity(64);
    stack.push(expr);
    while let Some(cur) = stack.pop() {
        match cur {
            CoreExpr::App { func, args, .. } => {
                if let Some(id) = fn_syms.get(func) {
                    counts[id.as_usize()] = counts[id.as_usize()].saturating_add(1);
                }
                stack.extend(args);
            }
            CoreExpr::Closure { func, captures } => {
                if let Some(id) = fn_syms.get(func) {
                    counts[id.as_usize()] = counts[id.as_usize()].saturating_add(1);
                }
                stack.extend(captures);
            }
            CoreExpr::CallClosure { closure, args, .. } => {
                match closure.as_ref() {
                    CoreExpr::Var(func) => {
                        if let Some(id) = fn_syms.get(func) {
                            counts[id.as_usize()] = counts[id.as_usize()].saturating_add(1);
                        }
                    }
                    CoreExpr::Force(inner) => {
                        if let CoreExpr::Var(func) = inner.as_ref()
                            && let Some(id) = fn_syms.get(func)
                        {
                            counts[id.as_usize()] = counts[id.as_usize()].saturating_add(1);
                        } else {
                            stack.push(inner);
                        }
                    }
                    other => stack.push(other),
                }
                stack.extend(args);
            }
            CoreExpr::Let { value, body, .. }
            | CoreExpr::LetThunk { value, body, .. }
            | CoreExpr::Join {
                body, cont: value, ..
            } => {
                stack.push(value);
                stack.push(body);
            }
            CoreExpr::LetRec { bindings, body } => {
                for b in bindings {
                    stack.push(&b.value);
                }
                stack.push(body);
            }
            CoreExpr::Force(e)
            | CoreExpr::Resume(e)
            | CoreExpr::Assume { body: e, .. }
            | CoreExpr::Throw(e)
            | CoreExpr::RecordGet { record: e, .. } => {
                stack.push(e);
            }
            CoreExpr::While { cond, body } => {
                stack.push(cond);
                stack.push(body);
            }
            CoreExpr::TryCatch { body, handler, .. } => {
                stack.push(body);
                stack.push(handler);
            }
            CoreExpr::RecordMake { fields } => {
                for (_, v) in fields {
                    stack.push(v);
                }
            }
            CoreExpr::RecordSet { record, value, .. } => {
                stack.push(record);
                stack.push(value);
            }
            CoreExpr::Prim { args, .. }
            | CoreExpr::MakeCon { fields: args, .. }
            | CoreExpr::BuiltinCall { args, .. }
            | CoreExpr::Jump { args, .. }
            | CoreExpr::HostCall { args, .. }
            | CoreExpr::Perform { args, .. } => {
                stack.extend(args);
            }
            CoreExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push(cond);
                stack.push(then_br);
                stack.push(else_br);
            }
            CoreExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                stack.push(scrutinee);
                for alt in alts {
                    stack.push(&alt.body);
                }
                if let Some(d) = default {
                    stack.push(d);
                }
            }
            CoreExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                stack.push(body);
                for h in handlers {
                    stack.push(&h.body);
                }
                if let Some((_, ret_body)) = ret {
                    stack.push(ret_body);
                }
            }
            CoreExpr::Var(_)
            | CoreExpr::IntLit(_)
            | CoreExpr::BoolLit(_)
            | CoreExpr::StrLit(_)
            | CoreExpr::HostOpaqueLit { .. }
            | CoreExpr::BigIntLit { .. }
            | CoreExpr::FloatLit(_)
            | CoreExpr::UnitLit
            | CoreExpr::Erased => {}
        }
    }
}

#[derive(Clone)]
struct InlineCandidate {
    params: Vec<String>,
    body: CoreExpr,
    nodes: usize,
    is_always: bool,
    is_single_use: bool,
}

pub fn inline_small_funcs(
    program: &mut CoreProgram,
    fresh: &mut usize,
    stats: &mut OptimizationStats,
) -> bool {
    let initial_total_nodes: usize = program.funcs.iter().map(|f| expr_node_count(&f.body)).sum();
    let budget = InlineBudget::for_total_nodes(initial_total_nodes);
    inline_small_funcs_with_budget(program, fresh, stats, budget)
}

pub fn inline_small_funcs_with_budget(
    program: &mut CoreProgram,
    fresh: &mut usize,
    stats: &mut OptimizationStats,
    budget: InlineBudget,
) -> bool {
    inline_small_funcs_budget_tracked(program, fresh, stats, budget).0
}

fn inline_small_funcs_budget_tracked(
    program: &mut CoreProgram,
    fresh: &mut usize,
    stats: &mut OptimizationStats,
    budget: InlineBudget,
) -> (bool, usize) {
    if program.funcs.is_empty() {
        return (false, 0);
    }
    let mut fn_syms = RefSymTable::with_capacity(program.funcs.len());
    for f in &program.funcs {
        fn_syms.intern(&f.name);
    }
    let n = fn_syms.len();
    let mut adj = vec![Vec::new(); n];
    let mut seen_edges = BitSet::with_bits(n);
    let mut call_counts = vec![0usize; n];
    for f in &program.funcs {
        let id = fn_syms.get(&f.name).expect("interned").as_usize();
        seen_edges.clear();
        adj[id].clear();
        collect_app_target_ids(&f.body, &fn_syms, &mut seen_edges, &mut adj[id]);
        count_static_fn_refs(&f.body, &fn_syms, &mut call_counts);
    }

    let mut non_rec_candidates: SymMap<InlineCandidate> = SymMap::new();
    let mut visited = BitSet::with_bits(n);
    let mut stack = Vec::with_capacity(16);
    for f in &program.funcs {
        let id = fn_syms.get(&f.name).expect("interned").as_usize();
        if f.name == "main"
            || f.params.is_empty()
            || f.inline_hint == InlineHint::Never
            || is_recursive_in_graph_id(id, &adj, &mut visited, &mut stack)
        {
            continue;
        }
        let mut max_nodes = match f.inline_hint {
            InlineHint::Always => budget.always_max_nodes,
            InlineHint::Inlinable => budget.inlinable_max_nodes,
            InlineHint::None => budget.default_max_nodes,
            InlineHint::Never => continue,
        };
        if f.inline_hint == InlineHint::None && expr_produces_unboxed_con(&f.body) {
            max_nodes = max_nodes.max(budget.inlinable_max_nodes);
        }
        let purity_ok = match f.inline_hint {
            InlineHint::Always => f.purity <= Purity::MutOrHostEffect,
            InlineHint::Inlinable | InlineHint::None => f.purity <= Purity::PartialPure,
            InlineHint::Never => false,
        };
        let nodes = expr_node_count(&f.body);
        if !purity_ok || nodes > max_nodes || has_control_ops(&f.body) {
            continue;
        }
        let count = call_counts[id];
        let is_always = f.inline_hint == InlineHint::Always;
        let is_single_use = count == 1;
        if count == 0 {
            continue;
        }
        if !is_always && !is_single_use {
            if count > budget.multi_use_max_calls {
                continue;
            }
            if nodes > 16 && count.saturating_mul(nodes) > budget.callsite_cost_budget {
                continue;
            }
        }
        non_rec_candidates.insert(
            &f.name,
            InlineCandidate {
                params: f.params.clone(),
                body: f.body.clone(),
                nodes,
                is_always,
                is_single_use,
            },
        );
    }
    if non_rec_candidates.is_empty() {
        return (false, 0);
    }

    let instantiate_inline = |ps: Vec<String>,
                              tmpl: CoreExpr,
                              args: Vec<CoreExpr>,
                              is_tail: bool,
                              fresh: &mut usize,
                              stats: &mut OptimizationStats|
     -> CoreExpr {
        let mut renames = BTreeMap::new();
        let mut bound_names = Vec::with_capacity(ps.len());
        for p in &ps {
            *fresh += 1;
            let np = format!("{p}__inl{}", *fresh);
            renames.insert(p.clone(), np.clone());
            bound_names.push(np);
        }
        let mut inlined = rename_bound_vars(tmpl, &mut renames, fresh);
        inlined = propagate_tail_flag(inlined, is_tail);
        for (pname, arg) in bound_names.into_iter().zip(args).rev() {
            let pur = infer_expr_purity(&arg);
            inlined = CoreExpr::Let {
                name: pname,
                value: Box::new(arg),
                body: Box::new(inlined),
                purity: pur,
            };
        }
        stats.inlined_calls += 1;
        inlined
    };

    let mut changed = false;
    let mut added_nodes = 0usize;
    for f in &mut program.funcs {
        let fn_name = f.name.clone();
        let caller_nodes = expr_node_count(&f.body);
        let caller_too_big = caller_nodes > budget.caller_max_nodes;
        let new_body = rewrite_bottom_up(
            std::mem::replace(&mut f.body, CoreExpr::UnitLit),
            &mut |e| match e {
                CoreExpr::App {
                    func,
                    args,
                    is_tail,
                } if func != fn_name => {
                    if let Some(cand) = non_rec_candidates.get(&func)
                        && cand.params.len() == args.len()
                        && (!caller_too_big || cand.is_always || cand.is_single_use)
                    {
                        let delta = cand.nodes.saturating_add(args.len()).saturating_sub(1);
                        if added_nodes.saturating_add(delta) <= budget.max_program_growth_nodes {
                            let ps = cand.params.clone();
                            let tmpl = cand.body.clone();
                            added_nodes = added_nodes.saturating_add(delta);
                            changed = true;
                            return instantiate_inline(ps, tmpl, args, is_tail, fresh, stats);
                        }
                    }
                    CoreExpr::App {
                        func,
                        args,
                        is_tail,
                    }
                }
                CoreExpr::CallClosure {
                    closure,
                    args,
                    is_tail,
                } => {
                    let target = match closure.as_ref() {
                        CoreExpr::Closure { func, captures } => {
                            Some((func, captures.as_slice(), 2usize))
                        }
                        CoreExpr::Force(inner) => match inner.as_ref() {
                            CoreExpr::Closure { func, captures } => {
                                Some((func, captures.as_slice(), 3usize))
                            }
                            CoreExpr::Var(func) => Some((func, &[][..], 3usize)),
                            _ => None,
                        },
                        CoreExpr::Var(func) => Some((func, &[][..], 2usize)),
                        _ => None,
                    };
                    if let Some((func, captures, overhead)) = target
                        && func != &fn_name
                        && let Some(cand) = non_rec_candidates.get(func)
                        && cand.params.len() == captures.len() + args.len()
                        && (!caller_too_big || cand.is_always || cand.is_single_use)
                    {
                        let total_args = captures.len() + args.len();
                        let delta = cand
                            .nodes
                            .saturating_add(total_args)
                            .saturating_sub(overhead);
                        if added_nodes.saturating_add(delta) <= budget.max_program_growth_nodes {
                            let ps = cand.params.clone();
                            let tmpl = cand.body.clone();
                            let mut full_args = captures.to_vec();
                            full_args.extend(args);
                            added_nodes = added_nodes.saturating_add(delta);
                            changed = true;
                            return instantiate_inline(ps, tmpl, full_args, is_tail, fresh, stats);
                        }
                    }
                    CoreExpr::CallClosure {
                        closure,
                        args,
                        is_tail,
                    }
                }
                other => other,
            },
        );
        f.body = new_body;
    }
    (changed, added_nodes)
}

fn occurs_in_expr(target: &str, expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::Var(v) => v == target,
        CoreExpr::Let {
            name, value, body, ..
        }
        | CoreExpr::LetThunk {
            name, value, body, ..
        } => occurs_in_expr(target, value) || (name != target && occurs_in_expr(target, body)),
        CoreExpr::LetRec { bindings, body } => {
            if bindings.iter().any(|b| b.name == target) {
                return false;
            }
            bindings.iter().any(|b| occurs_in_expr(target, &b.value))
                || occurs_in_expr(target, body)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. }
        | CoreExpr::Closure { captures: args, .. } => {
            args.iter().any(|a| occurs_in_expr(target, a))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            occurs_in_expr(target, cond)
                || occurs_in_expr(target, then_br)
                || occurs_in_expr(target, else_br)
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Assume { body: e, .. }
        | CoreExpr::Throw(e) => occurs_in_expr(target, e),
        CoreExpr::While { cond, body } => {
            occurs_in_expr(target, cond) || occurs_in_expr(target, body)
        }
        CoreExpr::RecordMake { fields } => fields.iter().any(|(_, v)| occurs_in_expr(target, v)),
        CoreExpr::RecordGet { record, .. } => occurs_in_expr(target, record),
        CoreExpr::RecordSet { record, value, .. } => {
            occurs_in_expr(target, record) || occurs_in_expr(target, value)
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            occurs_in_expr(target, body) || (catch_var != target && occurs_in_expr(target, handler))
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            occurs_in_expr(target, scrutinee)
                || alts.iter().any(|alt| {
                    !alt.bindings.iter().any(|b| b == target) && occurs_in_expr(target, &alt.body)
                })
                || default
                    .as_deref()
                    .is_some_and(|d| occurs_in_expr(target, d))
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            (!params.iter().any(|p| p == target) && occurs_in_expr(target, body))
                || occurs_in_expr(target, cont)
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            occurs_in_expr(target, closure) || args.iter().any(|a| occurs_in_expr(target, a))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            occurs_in_expr(target, body)
                || handlers.iter().any(|h| {
                    !h.params.iter().any(|p| p == target) && occurs_in_expr(target, &h.body)
                })
                || ret
                    .as_ref()
                    .is_some_and(|(v, b)| v != target && occurs_in_expr(target, b))
        }
        CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased => false,
    }
}

enum SinkResult {
    Sunk(CoreExpr),
    Unchanged(CoreExpr, CoreExpr),
}

pub fn sink_conditional_thunks(expr: CoreExpr, stats: &mut OptimizationStats) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => match sink_single_thunk(&name, cycle_mode, *value, *body, stats) {
            SinkResult::Sunk(sunk) => sunk,
            SinkResult::Unchanged(value, body) => CoreExpr::LetThunk {
                name,
                cycle_mode,
                value: Box::new(value),
                body: Box::new(body),
            },
        },
        other => other,
    })
}

fn sink_single_thunk(
    name: &str,
    cycle_mode: CycleMode,
    value: CoreExpr,
    body: CoreExpr,
    stats: &mut OptimizationStats,
) -> SinkResult {
    let mut fv = BTreeSet::new();
    collect_free_vars(&value, &mut fv);
    if fv.contains(name) || infer_expr_purity(&value) > Purity::PartialPure {
        return SinkResult::Unchanged(value, body);
    }
    sink_single_thunk_inner(name, cycle_mode, value, body, &fv, stats)
}

fn sink_single_thunk_inner(
    name: &str,
    cycle_mode: CycleMode,
    value: CoreExpr,
    body: CoreExpr,
    fv: &BTreeSet<String>,
    stats: &mut OptimizationStats,
) -> SinkResult {
    match body {
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let in_c = occurs_in_expr(name, &cond);
            let in_t = occurs_in_expr(name, &then_br);
            let in_e = occurs_in_expr(name, &else_br);
            if !in_c && in_t && !in_e {
                stats.thunks_sunk += 1;
                let new_then =
                    match sink_single_thunk_inner(name, cycle_mode, value, *then_br, fv, stats) {
                        SinkResult::Sunk(sunk) => sunk,
                        SinkResult::Unchanged(value, then_br) => CoreExpr::LetThunk {
                            name: name.to_owned(),
                            cycle_mode,
                            value: Box::new(value),
                            body: Box::new(then_br),
                        },
                    };
                return SinkResult::Sunk(CoreExpr::If {
                    cond,
                    then_br: Box::new(new_then),
                    else_br,
                });
            }
            if !in_c && !in_t && in_e {
                stats.thunks_sunk += 1;
                let new_else =
                    match sink_single_thunk_inner(name, cycle_mode, value, *else_br, fv, stats) {
                        SinkResult::Sunk(sunk) => sunk,
                        SinkResult::Unchanged(value, else_br) => CoreExpr::LetThunk {
                            name: name.to_owned(),
                            cycle_mode,
                            value: Box::new(value),
                            body: Box::new(else_br),
                        },
                    };
                return SinkResult::Sunk(CoreExpr::If {
                    cond,
                    then_br,
                    else_br: Box::new(new_else),
                });
            }
            if !in_c && !in_t && !in_e {
                return SinkResult::Sunk(CoreExpr::If {
                    cond,
                    then_br,
                    else_br,
                });
            }
            SinkResult::Unchanged(
                value,
                CoreExpr::If {
                    cond,
                    then_br,
                    else_br,
                },
            )
        }
        CoreExpr::Case {
            scrutinee,
            mut alts,
            mut default,
        } => {
            if !occurs_in_expr(name, &scrutinee) {
                let alt_uses: Vec<bool> = alts
                    .iter()
                    .map(|a| !a.bindings.iter().any(|b| b == name) && occurs_in_expr(name, &a.body))
                    .collect();
                let def_uses = default.as_deref().is_some_and(|d| occurs_in_expr(name, d));
                let use_count = alt_uses.iter().filter(|&&u| u).count() + usize::from(def_uses);
                if use_count == 0 {
                    return SinkResult::Sunk(CoreExpr::Case {
                        scrutinee,
                        alts,
                        default,
                    });
                }
                if use_count == 1 {
                    if def_uses {
                        if let Some(d) = default.take() {
                            stats.thunks_sunk += 1;
                            let new_d = match sink_single_thunk_inner(
                                name, cycle_mode, value, *d, fv, stats,
                            ) {
                                SinkResult::Sunk(sunk) => sunk,
                                SinkResult::Unchanged(value, d) => CoreExpr::LetThunk {
                                    name: name.to_owned(),
                                    cycle_mode,
                                    value: Box::new(value),
                                    body: Box::new(d),
                                },
                            };
                            return SinkResult::Sunk(CoreExpr::Case {
                                scrutinee,
                                alts,
                                default: Some(Box::new(new_d)),
                            });
                        }
                    } else if let Some(idx) = alt_uses.iter().position(|&u| u) {
                        let conflicts = alts[idx]
                            .bindings
                            .iter()
                            .any(|b| b == name || fv.contains(b));
                        if !conflicts {
                            stats.thunks_sunk += 1;
                            let old_body =
                                std::mem::replace(&mut alts[idx].body, CoreExpr::UnitLit);
                            let new_body = match sink_single_thunk_inner(
                                name, cycle_mode, value, old_body, fv, stats,
                            ) {
                                SinkResult::Sunk(sunk) => sunk,
                                SinkResult::Unchanged(value, old_body) => CoreExpr::LetThunk {
                                    name: name.to_owned(),
                                    cycle_mode,
                                    value: Box::new(value),
                                    body: Box::new(old_body),
                                },
                            };
                            alts[idx].body = new_body;
                            return SinkResult::Sunk(CoreExpr::Case {
                                scrutinee,
                                alts,
                                default,
                            });
                        }
                    }
                }
            }
            SinkResult::Unchanged(
                value,
                CoreExpr::Case {
                    scrutinee,
                    alts,
                    default,
                },
            )
        }
        CoreExpr::Let {
            name: b,
            value: bv,
            body: inner,
            purity,
        } => {
            if b != name
                && purity <= Purity::PartialPure
                && !occurs_in_expr(name, &bv)
                && !fv.contains(&b)
            {
                return match sink_single_thunk_inner(name, cycle_mode, value, *inner, fv, stats) {
                    SinkResult::Sunk(new_inner) => SinkResult::Sunk(CoreExpr::Let {
                        name: b,
                        value: bv,
                        body: Box::new(new_inner),
                        purity,
                    }),
                    SinkResult::Unchanged(value, orig_inner) => SinkResult::Unchanged(
                        value,
                        CoreExpr::Let {
                            name: b,
                            value: bv,
                            body: Box::new(orig_inner),
                            purity,
                        },
                    ),
                };
            }
            SinkResult::Unchanged(
                value,
                CoreExpr::Let {
                    name: b,
                    value: bv,
                    body: inner,
                    purity,
                },
            )
        }
        CoreExpr::LetThunk {
            name: b,
            cycle_mode: b_mode,
            value: bv,
            body: inner,
        } => {
            if b != name
                && infer_expr_purity(&bv) <= Purity::PartialPure
                && !occurs_in_expr(name, &bv)
                && !fv.contains(&b)
            {
                return match sink_single_thunk_inner(name, cycle_mode, value, *inner, fv, stats) {
                    SinkResult::Sunk(new_inner) => SinkResult::Sunk(CoreExpr::LetThunk {
                        name: b,
                        cycle_mode: b_mode,
                        value: bv,
                        body: Box::new(new_inner),
                    }),
                    SinkResult::Unchanged(value, orig_inner) => SinkResult::Unchanged(
                        value,
                        CoreExpr::LetThunk {
                            name: b,
                            cycle_mode: b_mode,
                            value: bv,
                            body: Box::new(orig_inner),
                        },
                    ),
                };
            }
            SinkResult::Unchanged(
                value,
                CoreExpr::LetThunk {
                    name: b,
                    cycle_mode: b_mode,
                    value: bv,
                    body: inner,
                },
            )
        }
        CoreExpr::LetRec {
            bindings,
            body: inner,
        } => {
            let can_cross = !bindings.iter().any(|b| {
                b.name == name
                    || fv.contains(&b.name)
                    || occurs_in_expr(name, &b.value)
                    || infer_expr_purity(&b.value) > Purity::PartialPure
            });
            if can_cross {
                return match sink_single_thunk_inner(name, cycle_mode, value, *inner, fv, stats) {
                    SinkResult::Sunk(new_inner) => SinkResult::Sunk(CoreExpr::LetRec {
                        bindings,
                        body: Box::new(new_inner),
                    }),
                    SinkResult::Unchanged(value, orig_inner) => SinkResult::Unchanged(
                        value,
                        CoreExpr::LetRec {
                            bindings,
                            body: Box::new(orig_inner),
                        },
                    ),
                };
            }
            SinkResult::Unchanged(
                value,
                CoreExpr::LetRec {
                    bindings,
                    body: inner,
                },
            )
        }
        CoreExpr::Join {
            name: jname,
            params,
            body: jbody,
            cont,
        } => {
            if !occurs_in_expr(name, &jbody) {
                return match sink_single_thunk_inner(name, cycle_mode, value, *cont, fv, stats) {
                    SinkResult::Sunk(new_cont) => SinkResult::Sunk(CoreExpr::Join {
                        name: jname,
                        params,
                        body: jbody,
                        cont: Box::new(new_cont),
                    }),
                    SinkResult::Unchanged(value, orig_cont) => SinkResult::Unchanged(
                        value,
                        CoreExpr::Join {
                            name: jname,
                            params,
                            body: jbody,
                            cont: Box::new(orig_cont),
                        },
                    ),
                };
            }
            SinkResult::Unchanged(
                value,
                CoreExpr::Join {
                    name: jname,
                    params,
                    body: jbody,
                    cont,
                },
            )
        }
        other => SinkResult::Unchanged(value, other),
    }
}

fn join_branch_demand(a: Demand, b: Demand) -> Demand {
    match (a, b) {
        (Demand::Absent, Demand::Absent) => Demand::Absent,
        (Demand::Strict, Demand::Strict) => Demand::Strict,
        _ => Demand::Lazy,
    }
}

fn seq_demand(before: Demand, before_may_effect: bool, after: Demand) -> Demand {
    match (before, after) {
        (Demand::Strict, _) => Demand::Strict,
        (Demand::Lazy, Demand::Strict) if !before_may_effect => Demand::Strict,
        (Demand::Absent, Demand::Strict) if !before_may_effect => Demand::Strict,
        (Demand::Absent, Demand::Absent) => Demand::Absent,
        _ => Demand::Lazy,
    }
}

fn prim_arg_is_strict(op: PrimOp, arg_idx: usize) -> bool {
    match op {
        PrimOp::RefNew => false,
        PrimOp::RefSet => arg_idx == 0,
        PrimOp::ArrayNew => arg_idx == 0,
        PrimOp::ArraySet => arg_idx < 2,
        _ => true,
    }
}

fn expr_may_effect_or_force(expr: &CoreExpr) -> bool {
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
        | CoreExpr::Closure { .. } => false,
        CoreExpr::Force(_)
        | CoreExpr::HostCall { .. }
        | CoreExpr::Perform { .. }
        | CoreExpr::Throw(_)
        | CoreExpr::TryCatch { .. }
        | CoreExpr::Handle { .. }
        | CoreExpr::While { .. }
        | CoreExpr::BuiltinCall { .. }
        | CoreExpr::Resume(_)
        | CoreExpr::Jump { .. }
        | CoreExpr::Join { .. }
        | CoreExpr::CallClosure { .. }
        | CoreExpr::App { .. } => true,
        CoreExpr::Prim { op, args } => {
            matches!(
                op,
                PrimOp::Div
                    | PrimOp::Mod
                    | PrimOp::UDiv
                    | PrimOp::UMod
                    | PrimOp::RefNew
                    | PrimOp::RefGet
                    | PrimOp::RefSet
                    | PrimOp::ArrayNew
                    | PrimOp::ArrayGet
                    | PrimOp::ArraySet
                    | PrimOp::BytesNew
                    | PrimOp::BytesGet
                    | PrimOp::BytesSet
                    | PrimOp::BytesCopy
                    | PrimOp::BytesGetU32
                    | PrimOp::BytesSetU32
                    | PrimOp::BytesFill
            ) || args.iter().any(expr_may_effect_or_force)
        }
        CoreExpr::MakeCon { fields, .. } => fields.iter().any(expr_may_effect_or_force),
        CoreExpr::Let { value, body, .. } => {
            expr_may_effect_or_force(value) || expr_may_effect_or_force(body)
        }
        CoreExpr::LetThunk { body, .. } | CoreExpr::LetRec { body, .. } => {
            expr_may_effect_or_force(body)
        }
        CoreExpr::Assume { body, .. } | CoreExpr::RecordGet { record: body, .. } => {
            expr_may_effect_or_force(body)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            expr_may_effect_or_force(cond)
                || expr_may_effect_or_force(then_br)
                || expr_may_effect_or_force(else_br)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            expr_may_effect_or_force(scrutinee)
                || alts.iter().any(|a| expr_may_effect_or_force(&a.body))
                || default.as_deref().is_some_and(expr_may_effect_or_force)
        }
        CoreExpr::RecordMake { fields } => fields.iter().any(|(_, v)| expr_may_effect_or_force(v)),
        CoreExpr::RecordSet { record, value, .. } => {
            expr_may_effect_or_force(record) || expr_may_effect_or_force(value)
        }
    }
}

fn is_terminating_small_pure(expr: &CoreExpr) -> bool {
    !expr_may_effect_or_force(expr)
        && infer_expr_purity(expr) == Purity::TotalPure
        && expr_node_count(expr) <= 8
}

fn demand_of_var(target: &str, expr: &CoreExpr, strict_params: &SymMap<BitSet>) -> Demand {
    match expr {
        CoreExpr::Var(v) => {
            if v == target {
                Demand::Lazy
            } else {
                Demand::Absent
            }
        }
        CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased => Demand::Absent,
        CoreExpr::Force(inner) => match inner.as_ref() {
            CoreExpr::Var(v) if v == target => Demand::Strict,
            other => demand_of_var(target, other, strict_params),
        },
        CoreExpr::Prim { op, args } => {
            let mut acc = Demand::Absent;
            let mut seen_eff = false;
            for (i, a) in args.iter().enumerate() {
                let d =
                    if prim_arg_is_strict(*op, i) && matches!(a, CoreExpr::Var(v) if v == target) {
                        Demand::Strict
                    } else {
                        demand_of_var(target, a, strict_params)
                    };
                acc = seq_demand(acc, seen_eff, d);
                seen_eff |= expr_may_effect_or_force(a);
            }
            acc
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let cond_d = if matches!(cond.as_ref(), CoreExpr::Var(v) if v == target) {
                Demand::Strict
            } else {
                demand_of_var(target, cond, strict_params)
            };
            if cond_d == Demand::Strict {
                return Demand::Strict;
            }
            let br_d = join_branch_demand(
                demand_of_var(target, then_br, strict_params),
                demand_of_var(target, else_br, strict_params),
            );
            seq_demand(cond_d, expr_may_effect_or_force(cond), br_d)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let scrut_d = if matches!(scrutinee.as_ref(), CoreExpr::Var(v) if v == target) {
                Demand::Strict
            } else {
                demand_of_var(target, scrutinee, strict_params)
            };
            if scrut_d == Demand::Strict {
                return Demand::Strict;
            }
            let mut br_d: Option<Demand> = None;
            for alt in alts {
                let ad = if alt.bindings.iter().any(|b| b == target) {
                    Demand::Absent
                } else {
                    demand_of_var(target, &alt.body, strict_params)
                };
                br_d = Some(br_d.map_or(ad, |prev| join_branch_demand(prev, ad)));
            }
            if let Some(d) = default {
                let dd = demand_of_var(target, d, strict_params);
                br_d = Some(br_d.map_or(dd, |prev| join_branch_demand(prev, dd)));
            }
            let br_d = br_d.unwrap_or(Demand::Absent);
            seq_demand(scrut_d, expr_may_effect_or_force(scrutinee), br_d)
        }
        CoreExpr::Let {
            name, value, body, ..
        } => {
            let val_d = demand_of_var(target, value, strict_params);
            if val_d == Demand::Strict {
                return Demand::Strict;
            }
            let body_d = if name == target {
                Demand::Absent
            } else {
                demand_of_var(target, body, strict_params)
            };
            seq_demand(val_d, expr_may_effect_or_force(value), body_d)
        }
        CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            let val_d = if occurs_in_expr(target, value) {
                Demand::Lazy
            } else {
                Demand::Absent
            };
            let body_d = if name == target {
                Demand::Absent
            } else {
                demand_of_var(target, body, strict_params)
            };
            seq_demand(val_d, false, body_d)
        }
        CoreExpr::LetRec { bindings, body } => {
            if bindings.iter().any(|b| b.name == target) {
                return Demand::Absent;
            }
            let val_d = if bindings.iter().any(|b| occurs_in_expr(target, &b.value)) {
                Demand::Lazy
            } else {
                Demand::Absent
            };
            let body_d = demand_of_var(target, body, strict_params);
            seq_demand(val_d, false, body_d)
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            let cont_d = demand_of_var(target, cont, strict_params);
            let body_used = !params.iter().any(|p| p == target) && occurs_in_expr(target, body);
            if cont_d == Demand::Strict && !body_used {
                Demand::Strict
            } else if cont_d != Demand::Absent || body_used {
                Demand::Lazy
            } else {
                Demand::Absent
            }
        }
        CoreExpr::Jump { args, .. } => {
            if args.iter().any(|a| occurs_in_expr(target, a)) {
                Demand::Lazy
            } else {
                Demand::Absent
            }
        }
        CoreExpr::App { func, args, .. } => {
            let mask = strict_params.get(func);
            let mut acc = Demand::Absent;
            let mut seen_eff = false;
            for (i, a) in args.iter().enumerate() {
                let d = if mask.is_some_and(|m| m.contains(i))
                    && matches!(a, CoreExpr::Var(v) if v == target)
                {
                    Demand::Strict
                } else {
                    demand_of_var(target, a, strict_params)
                };
                acc = seq_demand(acc, seen_eff, d);
                seen_eff |= expr_may_effect_or_force(a);
            }
            acc
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            let mut acc = demand_of_var(target, closure, strict_params);
            let mut seen_eff = expr_may_effect_or_force(closure);
            for a in args {
                let d = demand_of_var(target, a, strict_params);
                acc = seq_demand(acc, seen_eff, d);
                seen_eff |= expr_may_effect_or_force(a);
            }
            acc
        }
        CoreExpr::Closure { captures, .. } => {
            if captures.iter().any(|c| occurs_in_expr(target, c)) {
                Demand::Lazy
            } else {
                Demand::Absent
            }
        }
        CoreExpr::MakeCon { fields, .. } => {
            let mut acc = Demand::Absent;
            let mut seen_eff = false;
            for f in fields {
                let d = demand_of_var(target, f, strict_params);
                acc = seq_demand(acc, seen_eff, d);
                seen_eff |= expr_may_effect_or_force(f);
            }
            acc
        }
        CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => {
            let mut acc = Demand::Absent;
            let mut seen_eff = false;
            for a in args {
                let d = demand_of_var(target, a, strict_params);
                acc = seq_demand(acc, seen_eff, d);
                seen_eff |= expr_may_effect_or_force(a);
            }
            acc
        }
        CoreExpr::Handle { .. }
        | CoreExpr::TryCatch { .. }
        | CoreExpr::Throw(_)
        | CoreExpr::Resume(_) => {
            if occurs_in_expr(target, expr) {
                Demand::Lazy
            } else {
                Demand::Absent
            }
        }
        CoreExpr::Assume { body, .. } | CoreExpr::RecordGet { record: body, .. } => {
            demand_of_var(target, body, strict_params)
        }
        CoreExpr::While { cond, body } => {
            let cd = demand_of_var(target, cond, strict_params);
            if cd == Demand::Strict {
                Demand::Strict
            } else if cd != Demand::Absent || occurs_in_expr(target, body) {
                Demand::Lazy
            } else {
                Demand::Absent
            }
        }
        CoreExpr::RecordMake { fields } => {
            let mut acc = Demand::Absent;
            let mut seen_eff = false;
            for (_, v) in fields {
                let d = demand_of_var(target, v, strict_params);
                acc = seq_demand(acc, seen_eff, d);
                seen_eff |= expr_may_effect_or_force(v);
            }
            acc
        }
        CoreExpr::RecordSet { record, value, .. } => {
            let rd = demand_of_var(target, record, strict_params);
            let vd = demand_of_var(target, value, strict_params);
            seq_demand(rd, expr_may_effect_or_force(record), vd)
        }
    }
}

fn compute_strict_params(program: &CoreProgram) -> SymMap<BitSet> {
    let mut map: SymMap<BitSet> = SymMap::with_capacity(program.funcs.len());
    for f in &program.funcs {
        if f.purity <= Purity::PartialPure && !f.params.is_empty() {
            map.insert(&f.name, BitSet::with_bits(f.params.len()));
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for f in &program.funcs {
            if f.purity > Purity::PartialPure || f.params.is_empty() {
                continue;
            }
            for (idx, param) in f.params.iter().enumerate() {
                let already = map.get(&f.name).is_some_and(|bs| bs.contains(idx));
                if already {
                    continue;
                }
                if demand_of_var(param, &f.body, &map) == Demand::Strict {
                    let bs = map.get_mut(&f.name).expect("inserted above");
                    bs.insert(idx);
                    changed = true;
                }
            }
        }
    }
    map
}

pub fn strictify_thunks(expr: CoreExpr, stats: &mut OptimizationStats) -> CoreExpr {
    strictify_thunks_with_demand(expr, &SymMap::new(), stats)
}

fn strictify_thunks_with_demand(
    expr: CoreExpr,
    strict_params: &SymMap<BitSet>,
    stats: &mut OptimizationStats,
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::LetThunk {
            name,
            value,
            body,
            cycle_mode,
        } => {
            let mut fv = BTreeSet::new();
            collect_free_vars(&value, &mut fv);
            let val_purity = infer_expr_purity(&value);
            let mode_ok = matches!(
                cycle_mode,
                CycleMode::StrictCycleError | CycleMode::Blackhole
            );
            let demand_strict = demand_of_var(&name, &body, strict_params) == Demand::Strict;
            let safe_pure = is_terminating_small_pure(&value);
            if mode_ok
                && !fv.contains(&name)
                && val_purity <= Purity::PartialPure
                && (demand_strict || safe_pure)
            {
                stats.thunks_strictified += 1;
                let unforced_body = unforce_var(&name, *body);
                CoreExpr::Let {
                    name,
                    value,
                    body: Box::new(unforced_body),
                    purity: val_purity,
                }
            } else {
                CoreExpr::LetThunk {
                    name,
                    cycle_mode,
                    value,
                    body,
                }
            }
        }
        other => other,
    })
}

fn unforce_var(target: &str, expr: CoreExpr) -> CoreExpr {
    match expr {
        CoreExpr::Force(inner) => {
            let rewritten = unforce_var(target, *inner);
            match rewritten {
                CoreExpr::Var(ref n) if n == target => rewritten,
                other => CoreExpr::Force(Box::new(other)),
            }
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            let new_val = Box::new(unforce_var(target, *value));
            let new_body = if name == target {
                body
            } else {
                Box::new(unforce_var(target, *body))
            };
            CoreExpr::Let {
                name,
                value: new_val,
                body: new_body,
                purity,
            }
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            let new_val = Box::new(unforce_var(target, *value));
            let new_body = if name == target {
                body
            } else {
                Box::new(unforce_var(target, *body))
            };
            CoreExpr::LetThunk {
                name,
                cycle_mode,
                value: new_val,
                body: new_body,
            }
        }
        CoreExpr::LetRec { bindings, body } => {
            if bindings.iter().any(|b| b.name == target) {
                CoreExpr::LetRec { bindings, body }
            } else {
                CoreExpr::LetRec {
                    bindings: bindings
                        .into_iter()
                        .map(|b| CoreRecBinding {
                            name: b.name,
                            cycle_mode: b.cycle_mode,
                            value: unforce_var(target, b.value),
                        })
                        .collect(),
                    body: Box::new(unforce_var(target, *body)),
                }
            }
        }
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            let new_body = if params.iter().any(|p| p == target) {
                body
            } else {
                Box::new(unforce_var(target, *body))
            };
            let new_cont = Box::new(unforce_var(target, *cont));
            CoreExpr::Join {
                name,
                params,
                body: new_body,
                cont: new_cont,
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let new_scrut = Box::new(unforce_var(target, *scrutinee));
            let new_alts = alts
                .into_iter()
                .map(|a| {
                    let body = if a.bindings.iter().any(|b| b == target) {
                        a.body
                    } else {
                        unforce_var(target, a.body)
                    };
                    CoreAlt {
                        tag: a.tag,
                        ctor_name: a.ctor_name,
                        bindings: a.bindings,
                        body,
                    }
                })
                .collect();
            let new_def = default.map(|d| Box::new(unforce_var(target, *d)));
            CoreExpr::Case {
                scrutinee: new_scrut,
                alts: new_alts,
                default: new_def,
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let new_body = Box::new(unforce_var(target, *body));
            let new_handlers = handlers
                .into_iter()
                .map(|h| {
                    let body = if h.params.iter().any(|p| p == target) {
                        h.body
                    } else {
                        unforce_var(target, h.body)
                    };
                    CoreHandler {
                        op: h.op,
                        params: h.params,
                        kind: h.kind,
                        body,
                    }
                })
                .collect();
            let new_ret = ret.map(|(v, b)| {
                let nb = if v == target {
                    b
                } else {
                    Box::new(unforce_var(target, *b))
                };
                (v, nb)
            });
            CoreExpr::Handle {
                body: new_body,
                handlers: new_handlers,
                ret: new_ret,
            }
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let new_body = Box::new(unforce_var(target, *body));
            let new_handler = if catch_var == target {
                handler
            } else {
                Box::new(unforce_var(target, *handler))
            };
            CoreExpr::TryCatch {
                body: new_body,
                catch_var,
                handler: new_handler,
            }
        }
        other => map_expr_children(other, &mut |child| unforce_var(target, child)),
    }
}

const CASE_OF_CASE_CONT_LIMIT: usize = 64;
const CASE_OF_CASE_SCRUT_LIMIT: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IntFact {
    gt_zero: bool,
    ge_zero: bool,
    ne_zero: bool,
    const_val: Option<i64>,
}

struct SimplifyCtx<'a> {
    vars: SymTable,
    consumed_linear: BitSet,
    fresh: &'a mut usize,
    stats: &'a mut OptimizationStats,
    changed: bool,
}

impl<'a> SimplifyCtx<'a> {
    fn new(fresh: &'a mut usize, stats: &'a mut OptimizationStats) -> Self {
        Self {
            vars: SymTable::new(),
            consumed_linear: BitSet::new(),
            fresh,
            stats,
            changed: false,
        }
    }
}

type ClosureScopeMap = Rc<BTreeMap<SymId, (String, Vec<CoreExpr>)>>;
type CtorScopeMap = Rc<BTreeMap<SymId, (u32, String, Vec<CoreExpr>)>>;

#[derive(Debug, Clone)]
struct SimplifyScope<'a> {
    func_arities: &'a SymMap<usize>,
    local_vars: Rc<BitSet>,
    facts: Option<Rc<BTreeMap<SymId, IntFact>>>,
    copy_subst: Option<Rc<BTreeMap<SymId, SymId>>>,
    closures: Option<ClosureScopeMap>,
    ctors: Option<CtorScopeMap>,
    linear_scruts: Option<Rc<BTreeMap<SymId, CoreExpr>>>,
    whnf_vars: Option<Rc<BitSet>>,
}

impl<'a> SimplifyScope<'a> {
    fn new(params: &[String], func_arities: &'a SymMap<usize>, vars: &mut SymTable) -> Self {
        let mut local_vars = BitSet::with_bits(params.len());
        for p in params {
            let id = vars.intern(p);
            local_vars.insert(id.as_usize());
        }
        Self {
            func_arities,
            local_vars: Rc::new(local_vars),
            facts: None,
            copy_subst: None,
            closures: None,
            ctors: None,
            linear_scruts: None,
            whnf_vars: None,
        }
    }

    #[inline]
    fn resolve_var_id(&self, name: &str, vars: &mut SymTable) -> SymId {
        let id = vars.intern(name);
        if let Some(ref subst) = self.copy_subst
            && let Some(&target_id) = subst.get(&id)
        {
            return target_id;
        }
        id
    }

    #[inline]
    fn resolve_var<'b>(&self, name: &'b str, vars: &'b SymTable) -> &'b str {
        let Some(ref subst) = self.copy_subst else {
            return name;
        };
        let Some(id) = vars.get(name) else {
            return name;
        };
        subst
            .get(&id)
            .map_or(name, |&target_id| vars.resolve(target_id))
    }

    #[inline]
    fn without_linear(&self) -> Self {
        Self {
            func_arities: self.func_arities,
            local_vars: Rc::clone(&self.local_vars),
            facts: self.facts.clone(),
            copy_subst: self.copy_subst.clone(),
            closures: self.closures.clone(),
            ctors: self.ctors.clone(),
            linear_scruts: None,
            whnf_vars: self.whnf_vars.clone(),
        }
    }

    fn bind_local(&mut self, id: SymId) {
        if !self.local_vars.contains(id.as_usize()) {
            Rc::make_mut(&mut self.local_vars).insert(id.as_usize());
        }
    }

    fn invalidate_var(&mut self, bound: SymId, bound_name: &str) {
        if let Some(ref rc) = self.facts
            && rc.contains_key(&bound)
        {
            let m = Rc::make_mut(self.facts.as_mut().unwrap());
            m.remove(&bound);
            if m.is_empty() {
                self.facts = None;
            }
        }
        if let Some(ref rc) = self.copy_subst
            && (rc.contains_key(&bound) || rc.values().any(|&target| target == bound))
        {
            let m = Rc::make_mut(self.copy_subst.as_mut().unwrap());
            m.remove(&bound);
            m.retain(|_, &mut target| target != bound);
            if m.is_empty() {
                self.copy_subst = None;
            }
        }
        if let Some(ref rc) = self.closures
            && (rc.contains_key(&bound)
                || rc
                    .values()
                    .any(|(_, caps)| caps.iter().any(|c| occurs_in_expr(bound_name, c))))
        {
            let m = Rc::make_mut(self.closures.as_mut().unwrap());
            m.remove(&bound);
            m.retain(|_, (_, caps)| !caps.iter().any(|c| occurs_in_expr(bound_name, c)));
            if m.is_empty() {
                self.closures = None;
            }
        }
        if let Some(ref rc) = self.ctors
            && (rc.contains_key(&bound)
                || rc
                    .values()
                    .any(|(_, _, fields)| fields.iter().any(|f| occurs_in_expr(bound_name, f))))
        {
            let m = Rc::make_mut(self.ctors.as_mut().unwrap());
            m.remove(&bound);
            m.retain(|_, (_, _, fields)| !fields.iter().any(|f| occurs_in_expr(bound_name, f)));
            if m.is_empty() {
                self.ctors = None;
            }
        }
        if let Some(ref rc) = self.linear_scruts
            && (rc.contains_key(&bound) || rc.values().any(|expr| occurs_in_expr(bound_name, expr)))
        {
            let m = Rc::make_mut(self.linear_scruts.as_mut().unwrap());
            m.remove(&bound);
            m.retain(|_, expr| !occurs_in_expr(bound_name, expr));
            if m.is_empty() {
                self.linear_scruts = None;
            }
        }
        if let Some(ref rc) = self.whnf_vars
            && rc.contains(bound.as_usize())
        {
            let bs = Rc::make_mut(self.whnf_vars.as_mut().unwrap());
            bs.remove(bound.as_usize());
            if bs.is_empty() {
                self.whnf_vars = None;
            }
        }
    }
}

fn is_prim_whnf(op: PrimOp) -> bool {
    !matches!(op, PrimOp::RefGet | PrimOp::ArrayGet)
}

fn is_whnf_expr(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::MakeCon { .. }
        | CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::FloatLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::UnitLit
        | CoreExpr::Erased
        | CoreExpr::Closure { .. }
        | CoreExpr::Force(_) => true,
        CoreExpr::Prim { op, .. } => is_prim_whnf(*op),
        _ => false,
    }
}

fn is_pure_demote_whnf(expr: &CoreExpr) -> bool {
    !matches!(expr, CoreExpr::Force(_))
        && is_whnf_expr(expr)
        && infer_expr_purity(expr) == Purity::TotalPure
}

fn is_atomic_pure(expr: &CoreExpr) -> bool {
    matches!(
        expr,
        CoreExpr::Var(_)
            | CoreExpr::IntLit(_)
            | CoreExpr::BoolLit(_)
            | CoreExpr::StrLit(_)
            | CoreExpr::HostOpaqueLit { .. }
            | CoreExpr::BigIntLit { .. }
            | CoreExpr::UnitLit
            | CoreExpr::Erased
    )
}

fn contains_builtin_call(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::BuiltinCall { .. } => true,
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            contains_builtin_call(e)
        }
        CoreExpr::Throw(e) => contains_builtin_call(e),
        CoreExpr::While { cond, body } => {
            contains_builtin_call(cond) || contains_builtin_call(body)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_builtin_call(body) || contains_builtin_call(handler)
        }
        CoreExpr::RecordMake { fields } => fields.iter().any(|(_, v)| contains_builtin_call(v)),
        CoreExpr::RecordGet { record, .. } => contains_builtin_call(record),
        CoreExpr::RecordSet { record, value, .. } => {
            contains_builtin_call(record) || contains_builtin_call(value)
        }
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            contains_builtin_call(value) || contains_builtin_call(body)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| contains_builtin_call(&b.value)) || contains_builtin_call(body)
        }
        CoreExpr::Join { body, cont, .. } => {
            contains_builtin_call(body) || contains_builtin_call(cont)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => args.iter().any(contains_builtin_call),
        CoreExpr::CallClosure { closure, args, .. } => {
            contains_builtin_call(closure) || args.iter().any(contains_builtin_call)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_builtin_call(cond)
                || contains_builtin_call(then_br)
                || contains_builtin_call(else_br)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_builtin_call(scrutinee)
                || alts.iter().any(|a| contains_builtin_call(&a.body))
                || default.as_deref().is_some_and(contains_builtin_call)
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            contains_builtin_call(body)
                || handlers.iter().any(|h| contains_builtin_call(&h.body))
                || ret.as_ref().is_some_and(|(_, b)| contains_builtin_call(b))
        }
        CoreExpr::Var(_)
        | CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased => false,
    }
}

fn count_var_uses(target: &str, expr: &CoreExpr) -> usize {
    match expr {
        CoreExpr::Var(v) => usize::from(v == target),
        CoreExpr::Let {
            name, value, body, ..
        } => {
            count_var_uses(target, value)
                + if name == target {
                    0
                } else {
                    count_var_uses(target, body)
                }
        }
        CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            if name == target {
                0
            } else {
                count_var_uses(target, value) + count_var_uses(target, body)
            }
        }
        CoreExpr::LetRec { bindings, body } => {
            if bindings.iter().any(|b| b.name == target) {
                0
            } else {
                bindings
                    .iter()
                    .map(|b| count_var_uses(target, &b.value))
                    .sum::<usize>()
                    + count_var_uses(target, body)
            }
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) => count_var_uses(target, e),
        CoreExpr::Throw(e) => count_var_uses(target, e),
        CoreExpr::While { cond, body } => {
            count_var_uses(target, cond) + count_var_uses(target, body)
        }
        CoreExpr::RecordMake { fields } => {
            fields.iter().map(|(_, v)| count_var_uses(target, v)).sum()
        }
        CoreExpr::RecordGet { record, .. } => count_var_uses(target, record),
        CoreExpr::RecordSet { record, value, .. } => {
            count_var_uses(target, record) + count_var_uses(target, value)
        }
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let h_uses = if catch_var == target {
                0
            } else {
                count_var_uses(target, handler)
            };
            count_var_uses(target, body) + h_uses
        }
        CoreExpr::Assume { pred, body } => {
            let pred_hit = match pred {
                ConstraintPred::GtZero(v)
                | ConstraintPred::GeZero(v)
                | ConstraintPred::NeZero(v) => usize::from(v == target),
            };
            pred_hit + count_var_uses(target, body)
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            let body_uses = if params.iter().any(|p| p == target) {
                0
            } else {
                count_var_uses(target, body)
            };
            body_uses + count_var_uses(target, cont)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => args.iter().map(|a| count_var_uses(target, a)).sum(),
        CoreExpr::CallClosure { closure, args, .. } => {
            count_var_uses(target, closure)
                + args
                    .iter()
                    .map(|a| count_var_uses(target, a))
                    .sum::<usize>()
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            count_var_uses(target, cond)
                + count_var_uses(target, then_br)
                + count_var_uses(target, else_br)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let alt_uses: usize = alts
                .iter()
                .map(|a| {
                    if a.bindings.iter().any(|b| b == target) {
                        0
                    } else {
                        count_var_uses(target, &a.body)
                    }
                })
                .sum();
            count_var_uses(target, scrutinee)
                + alt_uses
                + default.as_deref().map_or(0, |d| count_var_uses(target, d))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let h_uses: usize = handlers
                .iter()
                .map(|h| {
                    if h.params.iter().any(|p| p == target) {
                        0
                    } else {
                        count_var_uses(target, &h.body)
                    }
                })
                .sum();
            let r_uses = ret.as_ref().map_or(0, |(v, b)| {
                if v == target {
                    0
                } else {
                    count_var_uses(target, b)
                }
            });
            count_var_uses(target, body) + h_uses + r_uses
        }
        CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased => 0,
    }
}

fn extract_non_atomic_exprs(
    exprs: Vec<CoreExpr>,
    prefix: &str,
    fresh: &mut usize,
) -> (Vec<(String, CoreExpr, Purity)>, Vec<CoreExpr>) {
    let mut lets = Vec::new();
    let mut atomics = Vec::with_capacity(exprs.len());
    for expr in exprs {
        if is_atomic_pure(&expr) {
            atomics.push(expr);
        } else {
            *fresh += 1;
            let name = format!("{prefix}__s{}", *fresh);
            let purity = infer_expr_purity(&expr);
            lets.push((name.clone(), expr, purity));
            atomics.push(CoreExpr::Var(name));
        }
    }
    (lets, atomics)
}

fn wrap_lets(lets: Vec<(String, CoreExpr, Purity)>, mut body: CoreExpr) -> CoreExpr {
    for (name, value, purity) in lets.into_iter().rev() {
        body = CoreExpr::Let {
            name,
            value: Box::new(value),
            body: Box::new(body),
            purity,
        };
    }
    body
}

fn expr_produces_makecon(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::MakeCon { .. } => true,
        CoreExpr::Let { body, .. } | CoreExpr::Assume { body, .. } => expr_produces_makecon(body),
        CoreExpr::If {
            then_br, else_br, ..
        } => expr_produces_makecon(then_br) && expr_produces_makecon(else_br),
        CoreExpr::Case { alts, default, .. } => {
            !alts.is_empty()
                && alts.iter().all(|a| expr_produces_makecon(&a.body))
                && default.as_deref().is_none_or(expr_produces_makecon)
        }
        _ => false,
    }
}

fn case_cont_node_count(alts: &[CoreAlt], default: Option<&CoreExpr>) -> usize {
    alts.iter()
        .map(|a| 1 + expr_node_count(&a.body))
        .sum::<usize>()
        + default.map_or(0, expr_node_count)
}

fn collect_case_cont_free_vars(alts: &[CoreAlt], default: Option<&CoreExpr>) -> BTreeSet<String> {
    let mut fv = BTreeSet::new();
    for alt in alts {
        let mut afv = BTreeSet::new();
        collect_free_vars(&alt.body, &mut afv);
        for b in &alt.bindings {
            afv.remove(b);
        }
        fv.extend(afv);
    }
    if let Some(d) = default {
        collect_free_vars(d, &mut fv);
    }
    fv
}

fn rename_single_var(expr: CoreExpr, old: &str, new_name: &str, fresh: &mut usize) -> CoreExpr {
    let mut renames = BTreeMap::new();
    renames.insert(old.to_owned(), new_name.to_owned());
    rename_bound_vars(expr, &mut renames, fresh)
}

fn simplify_call_closure(
    closure: CoreExpr,
    args: Vec<CoreExpr>,
    is_tail: bool,
    scope: &SimplifyScope<'_>,
    ctx: &mut SimplifyCtx<'_>,
) -> CoreExpr {
    if let CoreExpr::Let {
        name,
        value,
        body,
        purity,
    } = closure
    {
        let (name, body) = if args.iter().any(|a| occurs_in_expr(&name, a)) {
            *ctx.fresh += 1;
            let nn = format!("{name}__s{}", *ctx.fresh);
            let renamed = rename_single_var(*body, &name, &nn, ctx.fresh);
            (nn, renamed)
        } else {
            (name, *body)
        };
        let mut inner_scope = scope.without_linear();
        let name_id = ctx.vars.intern(&name);
        inner_scope.invalidate_var(name_id, &name);
        inner_scope.bind_local(name_id);
        ctx.changed = true;
        return CoreExpr::Let {
            name,
            value,
            body: Box::new(simplify_call_closure(
                body,
                args,
                is_tail,
                &inner_scope,
                ctx,
            )),
            purity,
        };
    }

    let resolved = match &closure {
        CoreExpr::Closure { func, captures } => Some((func.clone(), captures.clone())),
        CoreExpr::Var(v) => {
            let from_scope = scope
                .closures
                .as_ref()
                .and_then(|m| ctx.vars.get(v).and_then(|id| m.get(&id)))
                .cloned();
            from_scope.or_else(|| {
                let is_local = ctx
                    .vars
                    .get(v)
                    .is_some_and(|id| scope.local_vars.contains(id.as_usize()));
                if !is_local && scope.func_arities.get(v).is_some_and(|&a| a > 0) {
                    Some((v.clone(), Vec::new()))
                } else {
                    None
                }
            })
        }
        _ => None,
    };

    if let Some((func, captures)) = resolved
        && let Some(&arity) = scope.func_arities.get(&func)
    {
        let total = captures.len() + args.len();
        if total == arity {
            ctx.changed = true;
            let mut all_args = captures;
            all_args.extend(args);
            return CoreExpr::App {
                func,
                args: all_args,
                is_tail,
            };
        }
        if total < arity {
            ctx.changed = true;
            let mut all_caps = captures;
            all_caps.extend(args);
            let (pre_lets, atomic_caps) = extract_non_atomic_exprs(all_caps, "cap", ctx.fresh);
            return wrap_lets(
                pre_lets,
                CoreExpr::Closure {
                    func,
                    captures: atomic_caps,
                },
            );
        }
        if arity > captures.len() {
            ctx.changed = true;
            let split = arity - captures.len();
            let mut iter = args.into_iter();
            let mut first_args = captures;
            first_args.extend(iter.by_ref().take(split));
            let rest_args: Vec<CoreExpr> = iter.collect();
            return CoreExpr::CallClosure {
                closure: Box::new(CoreExpr::App {
                    func,
                    args: first_args,
                    is_tail: false,
                }),
                args: rest_args,
                is_tail,
            };
        }
    }

    CoreExpr::CallClosure {
        closure: Box::new(closure),
        args,
        is_tail,
    }
}

fn fold_case_with_ctor(
    tag: u32,
    fields: Vec<CoreExpr>,
    alts: Vec<CoreAlt>,
    default: Option<Box<CoreExpr>>,
    scope: &mut SimplifyScope<'_>,
    ctx: &mut SimplifyCtx<'_>,
) -> Option<CoreExpr> {
    if let Some(alt) = alts
        .into_iter()
        .find(|a| a.tag == tag && a.bindings.len() == fields.len())
    {
        ctx.changed = true;
        ctx.stats.branches_eliminated += 1;
        let binding_set: BTreeSet<String> = alt.bindings.iter().cloned().collect();
        let needs_temps = fields.iter().enumerate().any(|(i, f)| {
            alt.bindings[..i].iter().any(|b| occurs_in_expr(b, f))
                || binding_set
                    .iter()
                    .any(|b| b != &alt.bindings[i] && occurs_in_expr(b, f))
        });

        let mut expr = alt.body;
        if needs_temps {
            let mut temps = Vec::with_capacity(fields.len());
            for (b, f) in alt.bindings.into_iter().zip(fields) {
                *ctx.fresh += 1;
                let t = format!("{b}__s{}", *ctx.fresh);
                temps.push((t, b, f));
            }
            for (_, b, _) in temps.iter().rev() {
                let t = &temps
                    .iter()
                    .find(|(_, bb, _)| bb == b)
                    .expect("temp exists")
                    .0;
                expr = CoreExpr::Let {
                    name: b.clone(),
                    value: Box::new(CoreExpr::Var(t.clone())),
                    body: Box::new(expr),
                    purity: Purity::TotalPure,
                };
            }
            for (t, _, f) in temps.into_iter().rev() {
                let purity = infer_expr_purity(&f);
                expr = CoreExpr::Let {
                    name: t,
                    value: Box::new(f),
                    body: Box::new(expr),
                    purity,
                };
            }
        } else {
            for (b, f) in alt.bindings.into_iter().zip(fields).rev() {
                let purity = infer_expr_purity(&f);
                expr = CoreExpr::Let {
                    name: b,
                    value: Box::new(f),
                    body: Box::new(expr),
                    purity,
                };
            }
        }
        return Some(simplify_core(expr, scope, ctx));
    }

    if let Some(def) = default {
        ctx.changed = true;
        ctx.stats.branches_eliminated += 1;
        return Some(simplify_core(*def, scope, ctx));
    }

    None
}

fn simplify_case(
    scrutinee: CoreExpr,
    alts: Vec<CoreAlt>,
    default: Option<Box<CoreExpr>>,
    scope: &mut SimplifyScope<'_>,
    ctx: &mut SimplifyCtx<'_>,
) -> CoreExpr {
    let s_scrut = if let CoreExpr::Var(ref v) = scrutinee {
        let resolved = scope.resolve_var(v, &ctx.vars).to_owned();
        if resolved != *v {
            ctx.changed = true;
        }
        let lin_match = if let Some(ref mut lin) = scope.linear_scruts
            && let Some(rid) = ctx.vars.get(&resolved)
            && lin.contains_key(&rid)
        {
            let m = Rc::make_mut(lin);
            let lin_val = m.remove(&rid).expect("checked");
            if m.is_empty() {
                scope.linear_scruts = None;
            }
            ctx.consumed_linear.insert(rid.as_usize());
            ctx.changed = true;
            Some(lin_val)
        } else {
            None
        };
        lin_match.unwrap_or(CoreExpr::Var(resolved))
    } else {
        let mut scrut_scope = scope.without_linear();
        simplify_core(scrutinee, &mut scrut_scope, ctx)
    };

    match s_scrut {
        CoreExpr::MakeCon {
            tag, ref fields, ..
        } => {
            let mut branch_scope = scope.without_linear();
            if let Some(folded) = fold_case_with_ctor(
                tag,
                fields.clone(),
                alts.clone(),
                default.clone(),
                &mut branch_scope,
                ctx,
            ) {
                return folded;
            }
        }
        CoreExpr::Var(ref v)
            if scope
                .ctors
                .as_ref()
                .is_some_and(|m| ctx.vars.get(v).is_some_and(|id| m.contains_key(&id))) =>
        {
            let id = ctx.vars.get(v).expect("checked");
            let (tag, _, fields) = scope.ctors.as_ref().expect("checked")[&id].clone();
            let mut branch_scope = scope.without_linear();
            if let Some(folded) = fold_case_with_ctor(
                tag,
                fields,
                alts.clone(),
                default.clone(),
                &mut branch_scope,
                ctx,
            ) {
                return folded;
            }
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            let cont_fv = collect_case_cont_free_vars(&alts, default.as_deref());
            let (name, body) = if cont_fv.contains(&name) {
                *ctx.fresh += 1;
                let nn = format!("{name}__s{}", *ctx.fresh);
                let renamed = rename_single_var(*body, &name, &nn, ctx.fresh);
                (nn, renamed)
            } else {
                (name, *body)
            };
            let lifted = CoreExpr::Let {
                name,
                value,
                body: Box::new(CoreExpr::Case {
                    scrutinee: Box::new(body),
                    alts,
                    default,
                }),
                purity,
            };
            let mut next_scope = scope.without_linear();
            ctx.changed = true;
            return simplify_core(lifted, &mut next_scope, ctx);
        }
        CoreExpr::Assume { pred, body } => {
            let lifted = CoreExpr::Assume {
                pred,
                body: Box::new(CoreExpr::Case {
                    scrutinee: body,
                    alts,
                    default,
                }),
            };
            let mut next_scope = scope.without_linear();
            ctx.changed = true;
            return simplify_core(lifted, &mut next_scope, ctx);
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } if case_cont_node_count(&alts, default.as_deref()) <= CASE_OF_CASE_CONT_LIMIT
            && 1 + expr_node_count(&cond)
                + expr_node_count(&then_br)
                + expr_node_count(&else_br)
                <= CASE_OF_CASE_SCRUT_LIMIT
            && expr_produces_makecon(&then_br)
            && expr_produces_makecon(&else_br) =>
        {
            let pushed = CoreExpr::If {
                cond,
                then_br: Box::new(CoreExpr::Case {
                    scrutinee: then_br,
                    alts: alts.clone(),
                    default: default.clone(),
                }),
                else_br: Box::new(CoreExpr::Case {
                    scrutinee: else_br,
                    alts,
                    default,
                }),
            };
            let mut next_scope = scope.without_linear();
            ctx.changed = true;
            return simplify_core(pushed, &mut next_scope, ctx);
        }
        CoreExpr::Case {
            scrutinee: inner_scrut,
            alts: inner_alts,
            default: inner_def,
        } if !inner_alts.is_empty()
            && case_cont_node_count(&alts, default.as_deref()) <= CASE_OF_CASE_CONT_LIMIT
            && expr_node_count(&inner_scrut)
                + case_cont_node_count(&inner_alts, inner_def.as_deref())
                <= CASE_OF_CASE_SCRUT_LIMIT
            && inner_alts.iter().all(|a| expr_produces_makecon(&a.body))
            && inner_def.as_deref().is_none_or(expr_produces_makecon) =>
        {
            let cont_fv = collect_case_cont_free_vars(&alts, default.as_deref());
            let new_inner_alts = inner_alts
                .into_iter()
                .map(|ia| {
                    let mut renames = BTreeMap::new();
                    let mut new_bindings = Vec::with_capacity(ia.bindings.len());
                    for b in ia.bindings {
                        if cont_fv.contains(&b) {
                            *ctx.fresh += 1;
                            let nb = format!("{b}__s{}", *ctx.fresh);
                            renames.insert(b, nb.clone());
                            new_bindings.push(nb);
                        } else {
                            new_bindings.push(b);
                        }
                    }
                    let ibody = if renames.is_empty() {
                        ia.body
                    } else {
                        rename_bound_vars(ia.body, &mut renames, ctx.fresh)
                    };
                    CoreAlt {
                        tag: ia.tag,
                        ctor_name: ia.ctor_name,
                        bindings: new_bindings,
                        body: CoreExpr::Case {
                            scrutinee: Box::new(ibody),
                            alts: alts.clone(),
                            default: default.clone(),
                        },
                    }
                })
                .collect();
            let new_inner_def = inner_def.map(|d| {
                Box::new(CoreExpr::Case {
                    scrutinee: d,
                    alts,
                    default,
                })
            });
            let pushed = CoreExpr::Case {
                scrutinee: inner_scrut,
                alts: new_inner_alts,
                default: new_inner_def,
            };
            let mut next_scope = scope.without_linear();
            ctx.changed = true;
            return simplify_core(pushed, &mut next_scope, ctx);
        }
        _ => {}
    }

    simplify_case_branches(s_scrut, alts, default, scope, ctx)
}

fn simplify_case_branches(
    scrutinee: CoreExpr,
    alts: Vec<CoreAlt>,
    default: Option<Box<CoreExpr>>,
    scope: &SimplifyScope<'_>,
    ctx: &mut SimplifyCtx<'_>,
) -> CoreExpr {
    let new_alts = alts
        .into_iter()
        .map(|alt| {
            let mut alt_scope = scope.without_linear();
            for b in &alt.bindings {
                let bid = ctx.vars.intern(b);
                alt_scope.invalidate_var(bid, b);
                alt_scope.bind_local(bid);
            }
            CoreAlt {
                tag: alt.tag,
                ctor_name: alt.ctor_name,
                bindings: alt.bindings,
                body: simplify_core(alt.body, &mut alt_scope, ctx),
            }
        })
        .collect();
    let new_def = default.map(|d| {
        let mut def_scope = scope.without_linear();
        Box::new(simplify_core(*d, &mut def_scope, ctx))
    });
    CoreExpr::Case {
        scrutinee: Box::new(scrutinee),
        alts: new_alts,
        default: new_def,
    }
}

fn simplify_core(
    expr: CoreExpr,
    scope: &mut SimplifyScope<'_>,
    ctx: &mut SimplifyCtx<'_>,
) -> CoreExpr {
    match expr {
        CoreExpr::Var(v) => {
            if let Some(ref subst) = scope.copy_subst
                && let Some(id) = ctx.vars.get(&v)
                && let Some(&target_id) = subst.get(&id)
            {
                let target = ctx.vars.resolve(target_id);
                if target != v {
                    ctx.changed = true;
                }
                return CoreExpr::Var(target.to_owned());
            }
            CoreExpr::Var(v)
        }
        CoreExpr::Assume { pred, body } => {
            ctx.changed = true;
            match &pred {
                ConstraintPred::GtZero(v) => {
                    let rv_id = scope.resolve_var_id(v, &mut ctx.vars);
                    let facts = Rc::make_mut(scope.facts.get_or_insert_with(Default::default));
                    facts.insert(
                        rv_id,
                        IntFact {
                            gt_zero: true,
                            ge_zero: true,
                            ne_zero: true,
                            const_val: None,
                        },
                    );
                }
                ConstraintPred::GeZero(v) => {
                    let rv_id = scope.resolve_var_id(v, &mut ctx.vars);
                    let facts = Rc::make_mut(scope.facts.get_or_insert_with(Default::default));
                    facts.insert(
                        rv_id,
                        IntFact {
                            gt_zero: false,
                            ge_zero: true,
                            ne_zero: false,
                            const_val: None,
                        },
                    );
                }
                ConstraintPred::NeZero(v) => {
                    let rv_id = scope.resolve_var_id(v, &mut ctx.vars);
                    let facts = Rc::make_mut(scope.facts.get_or_insert_with(Default::default));
                    facts.insert(
                        rv_id,
                        IntFact {
                            gt_zero: false,
                            ge_zero: false,
                            ne_zero: true,
                            const_val: None,
                        },
                    );
                }
            }
            simplify_core(*body, scope, ctx)
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            let mut val_scope = scope.without_linear();
            let val = simplify_core(*value, &mut val_scope, ctx);

            let (pre_lets, val) = match val {
                CoreExpr::MakeCon {
                    tag,
                    ctor_name,
                    fields,
                } => {
                    let (lets, atomics) = extract_non_atomic_exprs(fields, "fld", ctx.fresh);
                    if !lets.is_empty() {
                        ctx.changed = true;
                    }
                    (
                        lets,
                        CoreExpr::MakeCon {
                            tag,
                            ctor_name,
                            fields: atomics,
                        },
                    )
                }
                CoreExpr::Closure { func, captures } => {
                    let (lets, atomics) = extract_non_atomic_exprs(captures, "cap", ctx.fresh);
                    if !lets.is_empty() {
                        ctx.changed = true;
                    }
                    (
                        lets,
                        CoreExpr::Closure {
                            func,
                            captures: atomics,
                        },
                    )
                }
                other => (Vec::new(), other),
            };

            let mut body_scope = if pre_lets.is_empty()
                && infer_expr_purity(&val) == Purity::TotalPure
                && !contains_builtin_call(&val)
            {
                let mut s = scope.clone();
                if let Some(ref lin) = s.linear_scruts {
                    let any_drop = lin.iter().any(|(&k_id, expr)| {
                        occurs_in_expr(ctx.vars.resolve(k_id), &val) || occurs_in_expr(&name, expr)
                    });
                    if any_drop {
                        let m = Rc::make_mut(s.linear_scruts.as_mut().unwrap());
                        let vars = &ctx.vars;
                        m.retain(|&k_id, expr| {
                            !occurs_in_expr(vars.resolve(k_id), &val)
                                && !occurs_in_expr(&name, expr)
                        });
                        if m.is_empty() {
                            s.linear_scruts = None;
                        }
                    }
                }
                s
            } else {
                scope.without_linear()
            };

            let copy_target = if let CoreExpr::Var(ref src) = val {
                let resolved = scope.resolve_var(src, &ctx.vars);
                if let Some(rid) = ctx.vars.get(resolved)
                    && scope.local_vars.contains(rid.as_usize())
                    && resolved != name
                {
                    Some(rid)
                } else {
                    None
                }
            } else {
                None
            };
            let fn_target = if let CoreExpr::Var(ref src) = val {
                let is_local = ctx
                    .vars
                    .get(src)
                    .is_some_and(|id| scope.local_vars.contains(id.as_usize()));
                if !is_local && scope.func_arities.get(src).is_some_and(|&a| a > 0) {
                    Some(src.clone())
                } else {
                    None
                }
            } else {
                None
            };

            let name_id = ctx.vars.intern(&name);
            body_scope.invalidate_var(name_id, &name);
            body_scope.bind_local(name_id);

            let val_is_whnf = is_whnf_expr(&val)
                || copy_target.is_some_and(|tid| {
                    scope
                        .whnf_vars
                        .as_ref()
                        .is_some_and(|bs| bs.contains(tid.as_usize()))
                });
            if val_is_whnf {
                Rc::make_mut(body_scope.whnf_vars.get_or_insert_with(Default::default))
                    .insert(name_id.as_usize());
            }

            match &val {
                CoreExpr::IntLit(c) => {
                    let facts = Rc::make_mut(body_scope.facts.get_or_insert_with(Default::default));
                    facts.insert(
                        name_id,
                        IntFact {
                            gt_zero: *c > 0,
                            ge_zero: *c >= 0,
                            ne_zero: *c != 0,
                            const_val: Some(*c),
                        },
                    );
                }
                CoreExpr::Closure { func, captures } => {
                    let closures =
                        Rc::make_mut(body_scope.closures.get_or_insert_with(Default::default));
                    closures.insert(name_id, (func.clone(), captures.clone()));
                }
                CoreExpr::MakeCon {
                    tag,
                    ctor_name,
                    fields,
                } => {
                    let ctors = Rc::make_mut(body_scope.ctors.get_or_insert_with(Default::default));
                    ctors.insert(name_id, (*tag, ctor_name.clone(), fields.clone()));
                }
                _ => {
                    if let Some(target_id) = copy_target {
                        let subst = Rc::make_mut(
                            body_scope.copy_subst.get_or_insert_with(Default::default),
                        );
                        subst.insert(name_id, target_id);
                    } else if let Some(func) = fn_target {
                        let closures =
                            Rc::make_mut(body_scope.closures.get_or_insert_with(Default::default));
                        closures.insert(name_id, (func, Vec::new()));
                    } else if pre_lets.is_empty()
                        && expr_produces_makecon(&val)
                        && expr_node_count(&val) <= CASE_OF_CASE_SCRUT_LIMIT
                        && count_var_uses(&name, &body) == 1
                    {
                        let lin = Rc::make_mut(
                            body_scope
                                .linear_scruts
                                .get_or_insert_with(Default::default),
                        );
                        lin.insert(name_id, val.clone());
                    }
                }
            }

            let body = simplify_core(*body, &mut body_scope, ctx);
            if ctx.consumed_linear.remove(name_id.as_usize()) {
                ctx.changed = true;
                return wrap_lets(pre_lets, body);
            }
            let inferred_p = infer_expr_purity(&val);
            let eff_purity = if purity == Purity::MutOrHostEffect
                || (purity == Purity::PartialPure && matches!(val, CoreExpr::Force(_)))
                || contains_builtin_call(&val)
            {
                purity.max(inferred_p)
            } else {
                inferred_p
            };
            if eff_purity == Purity::TotalPure && !occurs_in_expr(&name, &body) {
                ctx.changed = true;
                return wrap_lets(pre_lets, body);
            }
            if eff_purity != purity {
                ctx.changed = true;
            }
            wrap_lets(
                pre_lets,
                CoreExpr::Let {
                    name,
                    value: Box::new(val),
                    body: Box::new(body),
                    purity: eff_purity,
                },
            )
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            let mut inner_scope = scope.without_linear();
            let name_id = ctx.vars.intern(&name);
            inner_scope.invalidate_var(name_id, &name);
            inner_scope.bind_local(name_id);
            let val = simplify_core(*value, &mut inner_scope, ctx);
            let body = simplify_core(*body, &mut inner_scope, ctx);
            if infer_expr_purity(&val) <= Purity::PartialPure && !occurs_in_expr(&name, &body) {
                ctx.changed = true;
                return body;
            }
            CoreExpr::LetThunk {
                name,
                cycle_mode,
                value: Box::new(val),
                body: Box::new(body),
            }
        }
        CoreExpr::LetRec { bindings, body } => {
            let mut inner_scope = scope.without_linear();
            for b in &bindings {
                let bid = ctx.vars.intern(&b.name);
                inner_scope.invalidate_var(bid, &b.name);
                inner_scope.bind_local(bid);
            }
            let new_bindings: Vec<CoreRecBinding> = bindings
                .into_iter()
                .map(|b| CoreRecBinding {
                    name: b.name,
                    cycle_mode: b.cycle_mode,
                    value: simplify_core(b.value, &mut inner_scope, ctx),
                })
                .collect();
            let sbody = simplify_core(*body, &mut inner_scope, ctx);

            // Dead LetRec binding elimination via reachability from body and impure roots.
            let mut name_to_idx: BTreeMap<&str, usize> = BTreeMap::new();
            for (i, b) in new_bindings.iter().enumerate() {
                name_to_idx.insert(&b.name, i);
            }
            let mut reachable = vec![false; new_bindings.len()];
            let mut worklist: Vec<usize> = Vec::new();
            let mut body_fv = BTreeSet::new();
            collect_free_vars(&sbody, &mut body_fv);
            for v in &body_fv {
                if let Some(&idx) = name_to_idx.get(v.as_str())
                    && !reachable[idx]
                {
                    reachable[idx] = true;
                    worklist.push(idx);
                }
            }
            for (i, b) in new_bindings.iter().enumerate() {
                if infer_expr_purity(&b.value) > Purity::PartialPure && !reachable[i] {
                    reachable[i] = true;
                    worklist.push(i);
                }
            }
            while let Some(idx) = worklist.pop() {
                let mut bfv = BTreeSet::new();
                collect_free_vars(&new_bindings[idx].value, &mut bfv);
                for v in &bfv {
                    if let Some(&dep) = name_to_idx.get(v.as_str())
                        && !reachable[dep]
                    {
                        reachable[dep] = true;
                        worklist.push(dep);
                    }
                }
            }
            let mut kept: Vec<CoreRecBinding> = new_bindings
                .into_iter()
                .enumerate()
                .filter_map(|(i, b)| {
                    if reachable[i] {
                        Some(b)
                    } else {
                        ctx.changed = true;
                        None
                    }
                })
                .collect();
            if kept.is_empty() {
                ctx.changed = true;
                return sbody;
            }
            if kept.len() == 1 && !occurs_in_expr(&kept[0].name, &kept[0].value) {
                let b = kept.pop().expect("len == 1");
                ctx.changed = true;
                if is_pure_demote_whnf(&b.value) {
                    return CoreExpr::Let {
                        name: b.name,
                        value: Box::new(b.value),
                        body: Box::new(sbody),
                        purity: Purity::TotalPure,
                    };
                }
                return CoreExpr::LetThunk {
                    name: b.name,
                    cycle_mode: b.cycle_mode,
                    value: Box::new(b.value),
                    body: Box::new(sbody),
                };
            }
            CoreExpr::LetRec {
                bindings: kept,
                body: Box::new(sbody),
            }
        }
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            let mut body_scope = scope.without_linear();
            for p in &params {
                let pid = ctx.vars.intern(p);
                body_scope.invalidate_var(pid, p);
                body_scope.bind_local(pid);
            }
            let sbody = simplify_core(*body, &mut body_scope, ctx);
            let mut cont_scope = scope.without_linear();
            let scont = simplify_core(*cont, &mut cont_scope, ctx);
            CoreExpr::Join {
                name,
                params,
                body: Box::new(sbody),
                cont: Box::new(scont),
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut body_scope = scope.without_linear();
            let sbody = simplify_core(*body, &mut body_scope, ctx);
            let shandlers = handlers
                .into_iter()
                .map(|h| {
                    let mut h_scope = scope.without_linear();
                    for p in &h.params {
                        let pid = ctx.vars.intern(p);
                        h_scope.invalidate_var(pid, p);
                        h_scope.bind_local(pid);
                    }
                    CoreHandler {
                        op: h.op,
                        params: h.params,
                        kind: h.kind,
                        body: simplify_core(h.body, &mut h_scope, ctx),
                    }
                })
                .collect();
            let sret = ret.map(|(v, b)| {
                let mut r_scope = scope.without_linear();
                let vid = ctx.vars.intern(&v);
                r_scope.invalidate_var(vid, &v);
                r_scope.bind_local(vid);
                (v, Box::new(simplify_core(*b, &mut r_scope, ctx)))
            });
            CoreExpr::Handle {
                body: Box::new(sbody),
                handlers: shandlers,
                ret: sret,
            }
        }
        CoreExpr::Prim { op, args } => {
            let mut arg_scope = scope.without_linear();
            let sargs: Vec<CoreExpr> = args
                .into_iter()
                .map(|a| simplify_core(a, &mut arg_scope, ctx))
                .collect();
            if op == PrimOp::Gt
                && sargs.len() == 2
                && let (CoreExpr::Var(v), CoreExpr::IntLit(0)) = (&sargs[0], &sargs[1])
                && let Some(ref facts) = scope.facts
                && let Some(vid) = ctx.vars.get(v)
                && facts.get(&vid).is_some_and(|f| f.gt_zero)
            {
                ctx.changed = true;
                return CoreExpr::BoolLit(true);
            }
            if op == PrimOp::Ge
                && sargs.len() == 2
                && let (CoreExpr::Var(v), CoreExpr::IntLit(0)) = (&sargs[0], &sargs[1])
                && let Some(ref facts) = scope.facts
                && let Some(vid) = ctx.vars.get(v)
                && facts.get(&vid).is_some_and(|f| f.ge_zero)
            {
                ctx.changed = true;
                return CoreExpr::BoolLit(true);
            }
            if sargs.len() == 2
                && let (CoreExpr::IntLit(l), CoreExpr::IntLit(r)) = (&sargs[0], &sargs[1])
            {
                let folded = match op {
                    PrimOp::Add => Some(CoreExpr::IntLit(l.wrapping_add(*r))),
                    PrimOp::Sub => Some(CoreExpr::IntLit(l.wrapping_sub(*r))),
                    PrimOp::Mul => Some(CoreExpr::IntLit(l.wrapping_mul(*r))),
                    PrimOp::Eq => Some(CoreExpr::BoolLit(l == r)),
                    PrimOp::Ne => Some(CoreExpr::BoolLit(l != r)),
                    PrimOp::Lt => Some(CoreExpr::BoolLit(l < r)),
                    PrimOp::Le => Some(CoreExpr::BoolLit(l <= r)),
                    PrimOp::Gt => Some(CoreExpr::BoolLit(l > r)),
                    PrimOp::Ge => Some(CoreExpr::BoolLit(l >= r)),
                    PrimOp::BitAnd => Some(CoreExpr::IntLit(l & r)),
                    PrimOp::BitOr => Some(CoreExpr::IntLit(l | r)),
                    PrimOp::BitXor => Some(CoreExpr::IntLit(l ^ r)),
                    PrimOp::Shl => Some(CoreExpr::IntLit(l.wrapping_shl((*r & 63) as u32))),
                    PrimOp::AShr => Some(CoreExpr::IntLit(l.wrapping_shr((*r & 63) as u32))),
                    PrimOp::LShr => Some(CoreExpr::IntLit(
                        ((*l as u64).wrapping_shr((*r & 63) as u32)) as i64,
                    )),
                    PrimOp::ULt => Some(CoreExpr::BoolLit((*l as u64) < (*r as u64))),
                    PrimOp::ULe => Some(CoreExpr::BoolLit((*l as u64) <= (*r as u64))),
                    PrimOp::UGt => Some(CoreExpr::BoolLit((*l as u64) > (*r as u64))),
                    PrimOp::UGe => Some(CoreExpr::BoolLit((*l as u64) >= (*r as u64))),
                    _ => None,
                };
                if let Some(res) = folded {
                    ctx.changed = true;
                    return res;
                }
            }
            CoreExpr::Prim { op, args: sargs }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let mut cond_scope = scope.without_linear();
            let scond = simplify_core(*cond, &mut cond_scope, ctx);
            match scond {
                CoreExpr::BoolLit(true) => {
                    ctx.changed = true;
                    ctx.stats.branches_eliminated += 1;
                    let mut then_scope = scope.without_linear();
                    simplify_core(*then_br, &mut then_scope, ctx)
                }
                CoreExpr::BoolLit(false) => {
                    ctx.changed = true;
                    ctx.stats.branches_eliminated += 1;
                    let mut else_scope = scope.without_linear();
                    simplify_core(*else_br, &mut else_scope, ctx)
                }
                other => {
                    let mut then_scope = scope.without_linear();
                    let mut else_scope = scope.without_linear();
                    CoreExpr::If {
                        cond: Box::new(other),
                        then_br: Box::new(simplify_core(*then_br, &mut then_scope, ctx)),
                        else_br: Box::new(simplify_core(*else_br, &mut else_scope, ctx)),
                    }
                }
            }
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            let mut sub_scope = scope.without_linear();
            let s_closure = simplify_core(*closure, &mut sub_scope, ctx);
            let s_args = args
                .into_iter()
                .map(|a| simplify_core(a, &mut sub_scope, ctx))
                .collect();
            simplify_call_closure(s_closure, s_args, is_tail, scope, ctx)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => simplify_case(*scrutinee, alts, default, scope, ctx),
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => {
            let mut body_scope = scope.without_linear();
            let sbody = simplify_core(*body, &mut body_scope, ctx);
            let mut h_scope = scope.without_linear();
            let cid = ctx.vars.intern(&catch_var);
            h_scope.invalidate_var(cid, &catch_var);
            h_scope.bind_local(cid);
            let shandler = simplify_core(*handler, &mut h_scope, ctx);
            CoreExpr::TryCatch {
                body: Box::new(sbody),
                catch_var,
                handler: Box::new(shandler),
            }
        }
        CoreExpr::Force(e) => {
            let mut sub_scope = scope.without_linear();
            let inner = simplify_core(*e, &mut sub_scope, ctx);
            match &inner {
                CoreExpr::Force(_)
                | CoreExpr::MakeCon { .. }
                | CoreExpr::IntLit(_)
                | CoreExpr::BoolLit(_)
                | CoreExpr::FloatLit(_)
                | CoreExpr::StrLit(_)
                | CoreExpr::BigIntLit { .. }
                | CoreExpr::HostOpaqueLit { .. }
                | CoreExpr::UnitLit
                | CoreExpr::Erased
                | CoreExpr::Closure { .. } => {
                    ctx.changed = true;
                    inner
                }
                CoreExpr::Prim { op, .. } if is_prim_whnf(*op) => {
                    ctx.changed = true;
                    inner
                }
                CoreExpr::Var(v) => {
                    let resolved = scope.resolve_var(v, &ctx.vars);
                    let is_known_val = ctx.vars.get(resolved).is_some_and(|id| {
                        scope.ctors.as_ref().is_some_and(|m| m.contains_key(&id))
                            || scope.closures.as_ref().is_some_and(|m| m.contains_key(&id))
                            || scope
                                .whnf_vars
                                .as_ref()
                                .is_some_and(|bs| bs.contains(id.as_usize()))
                    });
                    if is_known_val {
                        ctx.changed = true;
                        CoreExpr::Var(resolved.to_owned())
                    } else {
                        CoreExpr::Force(Box::new(inner))
                    }
                }
                _ => CoreExpr::Force(Box::new(inner)),
            }
        }
        other => {
            let mut sub_scope = scope.without_linear();
            map_expr_children(other, &mut |child| {
                simplify_core(child, &mut sub_scope, ctx)
            })
        }
    }
}

fn erase_unused_dependent_params(func: &mut CoreFunc, stats: &mut OptimizationStats) {
    if func.assumes.is_empty() {
        return;
    }
    let mut fv = BTreeSet::new();
    collect_free_vars(&func.body, &mut fv);
    for (idx, p) in func.params.iter().enumerate() {
        if !fv.contains(p)
            && func.assumes.iter().any(|a| match a {
                ConstraintPred::GtZero(v)
                | ConstraintPred::GeZero(v)
                | ConstraintPred::NeZero(v) => v == p,
            })
            && func.erased_params.insert(idx)
        {
            stats.erased_dependent_args += 1;
        }
    }
}

pub(crate) fn map_expr_children<F>(expr: CoreExpr, f: &mut F) -> CoreExpr
where
    F: FnMut(CoreExpr) -> CoreExpr,
{
    match expr {
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => CoreExpr::Let {
            name,
            value: Box::new(f(*value)),
            body: Box::new(f(*body)),
            purity,
        },
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => CoreExpr::LetThunk {
            name,
            cycle_mode,
            value: Box::new(f(*value)),
            body: Box::new(f(*body)),
        },
        CoreExpr::LetRec { bindings, body } => CoreExpr::LetRec {
            bindings: bindings
                .into_iter()
                .map(|b| CoreRecBinding {
                    name: b.name,
                    cycle_mode: b.cycle_mode,
                    value: f(b.value),
                })
                .collect(),
            body: Box::new(f(*body)),
        },
        CoreExpr::Force(e) => CoreExpr::Force(Box::new(f(*e))),
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => CoreExpr::Join {
            name,
            params,
            body: Box::new(f(*body)),
            cont: Box::new(f(*cont)),
        },
        CoreExpr::Jump { name, args } => CoreExpr::Jump {
            name,
            args: args.into_iter().map(&mut *f).collect(),
        },
        CoreExpr::Prim { op, args } => CoreExpr::Prim {
            op,
            args: args.into_iter().map(&mut *f).collect(),
        },
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields: fields.into_iter().map(&mut *f).collect(),
        },
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => CoreExpr::Case {
            scrutinee: Box::new(f(*scrutinee)),
            alts: alts
                .into_iter()
                .map(|a| CoreAlt {
                    tag: a.tag,
                    ctor_name: a.ctor_name,
                    bindings: a.bindings,
                    body: f(a.body),
                })
                .collect(),
            default: default.map(|d| Box::new(f(*d))),
        },
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => CoreExpr::If {
            cond: Box::new(f(*cond)),
            then_br: Box::new(f(*then_br)),
            else_br: Box::new(f(*else_br)),
        },
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => CoreExpr::App {
            func,
            args: args.into_iter().map(&mut *f).collect(),
            is_tail,
        },
        CoreExpr::BuiltinCall { name, args } => CoreExpr::BuiltinCall {
            name,
            args: args.into_iter().map(&mut *f).collect(),
        },
        CoreExpr::Closure { func, captures } => CoreExpr::Closure {
            func,
            captures: captures.into_iter().map(&mut *f).collect(),
        },
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => CoreExpr::CallClosure {
            closure: Box::new(f(*closure)),
            args: args.into_iter().map(&mut *f).collect(),
            is_tail,
        },
        CoreExpr::HostCall { eff, op, args } => CoreExpr::HostCall {
            eff,
            op,
            args: args.into_iter().map(&mut *f).collect(),
        },
        CoreExpr::Perform { eff, op, args } => CoreExpr::Perform {
            eff,
            op,
            args: args.into_iter().map(&mut *f).collect(),
        },
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => CoreExpr::Handle {
            body: Box::new(f(*body)),
            handlers: handlers
                .into_iter()
                .map(|h| CoreHandler {
                    op: h.op,
                    params: h.params,
                    kind: h.kind,
                    body: f(h.body),
                })
                .collect(),
            ret: ret.map(|(v, b)| (v, Box::new(f(*b)))),
        },
        CoreExpr::Resume(e) => CoreExpr::Resume(Box::new(f(*e))),
        CoreExpr::Assume { pred, body } => CoreExpr::Assume {
            pred,
            body: Box::new(f(*body)),
        },
        CoreExpr::While { cond, body } => CoreExpr::While {
            cond: Box::new(f(*cond)),
            body: Box::new(f(*body)),
        },
        CoreExpr::Throw(e) => CoreExpr::Throw(Box::new(f(*e))),
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => CoreExpr::TryCatch {
            body: Box::new(f(*body)),
            catch_var,
            handler: Box::new(f(*handler)),
        },
        CoreExpr::RecordMake { fields } => CoreExpr::RecordMake {
            fields: fields.into_iter().map(|(l, v)| (l, f(v))).collect(),
        },
        CoreExpr::RecordGet { record, label } => CoreExpr::RecordGet {
            record: Box::new(f(*record)),
            label,
        },
        CoreExpr::RecordSet {
            record,
            label,
            value,
        } => CoreExpr::RecordSet {
            record: Box::new(f(*record)),
            label,
            value: Box::new(f(*value)),
        },
        leaf => leaf,
    }
}

pub fn rewrite_bottom_up<F>(expr: CoreExpr, f: &mut F) -> CoreExpr
where
    F: FnMut(CoreExpr) -> CoreExpr,
{
    let mapped = map_expr_children(expr, &mut |child| rewrite_bottom_up(child, f));
    f(mapped)
}

/// Marks `is_tail` on all `App` and `CallClosure` expressions according to whether they
/// occupy a strict tail position that does not cross exception or effect handler boundaries.
fn mark_tail_positions(program: &mut CoreProgram) {
    for func in &mut program.funcs {
        mark_tail_positions_expr(&mut func.body, true);
    }
}

fn mark_tail_positions_expr(expr: &mut CoreExpr, in_tail: bool) {
    match expr {
        CoreExpr::App { args, is_tail, .. } => {
            *is_tail = in_tail;
            for arg in args {
                mark_tail_positions_expr(arg, false);
            }
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            *is_tail = in_tail;
            mark_tail_positions_expr(closure, false);
            for arg in args {
                mark_tail_positions_expr(arg, false);
            }
        }
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            mark_tail_positions_expr(value, false);
            mark_tail_positions_expr(body, in_tail);
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                mark_tail_positions_expr(&mut b.value, false);
            }
            mark_tail_positions_expr(body, in_tail);
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            mark_tail_positions_expr(cond, false);
            mark_tail_positions_expr(then_br, in_tail);
            mark_tail_positions_expr(else_br, in_tail);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            mark_tail_positions_expr(scrutinee, false);
            for alt in alts {
                mark_tail_positions_expr(&mut alt.body, in_tail);
            }
            if let Some(def) = default {
                mark_tail_positions_expr(def, in_tail);
            }
        }
        CoreExpr::Join { body, cont, .. } => {
            mark_tail_positions_expr(body, in_tail);
            mark_tail_positions_expr(cont, in_tail);
        }
        CoreExpr::Assume { body, .. } => {
            mark_tail_positions_expr(body, in_tail);
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            mark_tail_positions_expr(body, false);
            mark_tail_positions_expr(handler, in_tail);
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Throw(e) => {
            mark_tail_positions_expr(e, false);
        }
        CoreExpr::Jump { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => {
            for arg in args {
                mark_tail_positions_expr(arg, false);
            }
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            mark_tail_positions_expr(body, false);
            for h in handlers {
                mark_tail_positions_expr(&mut h.body, false);
            }
            if let Some((_, ret_body)) = ret {
                mark_tail_positions_expr(ret_body, false);
            }
        }
        CoreExpr::While { cond, body } => {
            mark_tail_positions_expr(cond, false);
            mark_tail_positions_expr(body, false);
        }
        CoreExpr::RecordMake { fields } => {
            for (_, v) in fields {
                mark_tail_positions_expr(v, false);
            }
        }
        CoreExpr::RecordGet { record, .. } => {
            mark_tail_positions_expr(record, false);
        }
        CoreExpr::RecordSet { record, value, .. } => {
            mark_tail_positions_expr(record, false);
            mark_tail_positions_expr(value, false);
        }
        CoreExpr::Var(_)
        | CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased => {}
    }
}

const DIRECT_DEPTH_LIMIT: i64 = 64;

fn rewrite_non_tail_recursion(
    program: &mut CoreProgram,
    fresh: &mut usize,
    stats: &mut OptimizationStats,
) {
    let cps_targets = find_non_tail_recursive_targets(program);
    if cps_targets.is_empty() {
        return;
    }

    ensure_trampoline_id_cont(program);

    let direct_targets: BTreeSet<String> = program
        .funcs
        .iter()
        .filter(|f| cps_targets.contains(&f.name) && !contains_non_tail_closure(&f.body))
        .map(|f| f.name.clone())
        .collect();

    let mut direct_bodies: BTreeMap<String, CoreExpr> = BTreeMap::new();
    for func in &program.funcs {
        if direct_targets.contains(&func.name) {
            direct_bodies.insert(func.name.clone(), func.body.clone());
        }
    }

    let mut lifted_joins = Vec::new();
    let mut lifted_conts = Vec::new();
    let mut direct_funcs = Vec::new();
    let mut cps_funcs = Vec::new();
    let mut joined_targets = cps_targets.clone();

    // Lift any Join/Jump inside CPS target functions so continuations never cross block-local jumps.
    for func in &mut program.funcs {
        if cps_targets.contains(&func.name) && contains_join(&func.body) {
            let mut scope: BTreeSet<String> = func.params.iter().cloned().collect();
            let lifted_body = lift_joins_for_cps(
                std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                &mut scope,
                fresh,
                &mut lifted_joins,
            );
            func.body = lifted_body;
        }
    }
    for jf in &lifted_joins {
        joined_targets.insert(jf.name.clone());
    }
    program.funcs.extend(lifted_joins);

    if !direct_targets.is_empty() {
        ensure_trampoline_id_closure(program);
    }

    let mut known_top_fns: BTreeSet<String> =
        program.funcs.iter().map(|f| f.name.clone()).collect();
    for t in &joined_targets {
        known_top_fns.insert(format!("{t}__cps"));
    }
    for t in &direct_targets {
        known_top_fns.insert(format!("{t}__direct"));
    }

    for func in &mut program.funcs {
        if !joined_targets.contains(&func.name) {
            continue;
        }
        let cps_name = format!("{name}__cps", name = func.name);
        let k_var = format!("__tramp_k_{}", *fresh);
        *fresh += 1;

        let orig_body = std::mem::replace(&mut func.body, CoreExpr::UnitLit);
        let cps_body = cps_transform_expr(
            orig_body,
            &k_var,
            &joined_targets,
            &known_top_fns,
            fresh,
            &mut lifted_conts,
        );

        let mut cps_params = func.params.clone();
        cps_params.push(k_var);
        let mut cps_param_types = func.param_types.clone();
        cps_param_types.push(ValType::HeapPtr);
        cps_funcs.push(CoreFunc {
            name: cps_name.clone(),
            is_pub: false,
            params: cps_params,
            param_types: cps_param_types,
            ret_type: func.ret_type,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: func.purity,
            body: cps_body,
        });

        if let Some(raw_direct_body) = direct_bodies.remove(&func.name) {
            let direct_name = format!("{name}__direct", name = func.name);
            let depth_var = format!("__depth_rem_{}", *fresh);
            *fresh += 1;
            let rewritten_direct =
                rewrite_calls_for_direct(raw_direct_body, &direct_targets, &depth_var);

            let mut fallback_args: Vec<CoreExpr> =
                func.params.iter().cloned().map(CoreExpr::Var).collect();
            fallback_args.push(CoreExpr::App {
                func: "__tramp_id_closure".to_owned(),
                args: Vec::new(),
                is_tail: false,
            });
            let direct_res = format!("__direct_res_{}", *fresh);
            *fresh += 1;
            let direct_body = CoreExpr::Let {
                name: direct_res.clone(),
                value: Box::new(CoreExpr::If {
                    cond: Box::new(CoreExpr::Prim {
                        op: PrimOp::Lt,
                        args: vec![CoreExpr::Var(depth_var.clone()), CoreExpr::IntLit(1)],
                    }),
                    then_br: Box::new(CoreExpr::App {
                        func: cps_name,
                        args: fallback_args,
                        is_tail: true,
                    }),
                    else_br: Box::new(rewritten_direct),
                }),
                body: Box::new(CoreExpr::Var(direct_res)),
                purity: func.purity,
            };

            let mut direct_params = func.params.clone();
            direct_params.push(depth_var);
            let mut direct_param_types = func.param_types.clone();
            direct_param_types.push(ValType::Scalar);
            direct_funcs.push(CoreFunc {
                name: direct_name.clone(),
                is_pub: false,
                params: direct_params,
                param_types: direct_param_types,
                ret_type: func.ret_type,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: func.purity,
                body: direct_body,
            });

            let mut wrapper_args: Vec<CoreExpr> =
                func.params.iter().cloned().map(CoreExpr::Var).collect();
            wrapper_args.push(CoreExpr::IntLit(DIRECT_DEPTH_LIMIT));
            func.body = CoreExpr::App {
                func: direct_name,
                args: wrapper_args,
                is_tail: true,
            };
        } else {
            let mut wrapper_args: Vec<CoreExpr> =
                func.params.iter().cloned().map(CoreExpr::Var).collect();
            wrapper_args.push(CoreExpr::Closure {
                func: "__tramp_id".to_owned(),
                captures: Vec::new(),
            });
            func.body = CoreExpr::App {
                func: cps_name,
                args: wrapper_args,
                is_tail: true,
            };
        }
        stats.cps_functions_converted += 1;
    }

    program.funcs.extend(direct_funcs);
    program.funcs.extend(cps_funcs);
    program.funcs.extend(lifted_conts);
}

fn rewrite_calls_for_direct(
    expr: CoreExpr,
    direct_targets: &BTreeSet<String>,
    depth_var: &str,
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::App {
            func,
            mut args,
            is_tail,
        } if direct_targets.contains(&func) => {
            args.push(CoreExpr::Prim {
                op: PrimOp::Sub,
                args: vec![CoreExpr::Var(depth_var.to_owned()), CoreExpr::IntLit(1)],
            });
            CoreExpr::App {
                func: format!("{func}__direct"),
                args,
                is_tail,
            }
        }
        other => other,
    })
}

fn ensure_trampoline_id_closure(program: &mut CoreProgram) {
    if program.funcs.iter().any(|f| f.name == "__tramp_id_closure") {
        return;
    }
    program.funcs.push(CoreFunc {
        name: "__tramp_id_closure".to_owned(),
        is_pub: false,
        params: Vec::new(),
        param_types: Vec::new(),
        ret_type: ValType::HeapPtr,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: Purity::TotalPure,
        body: CoreExpr::Closure {
            func: "__tramp_id".to_owned(),
            captures: Vec::new(),
        },
    });
}

fn ensure_trampoline_id_cont(program: &mut CoreProgram) {
    if program.funcs.iter().any(|f| f.name == "__tramp_id") {
        return;
    }
    program.funcs.push(CoreFunc {
        name: "__tramp_id".to_owned(),
        is_pub: false,
        params: vec!["__tramp_x".to_owned()],
        param_types: vec![ValType::Unknown],
        ret_type: ValType::Unknown,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: Purity::TotalPure,
        body: CoreExpr::Var("__tramp_x".to_owned()),
    });
}

fn find_non_tail_recursive_targets(program: &CoreProgram) -> BTreeSet<String> {
    let n = program.funcs.len();
    if n == 0 {
        return BTreeSet::new();
    }
    let idx_of: BTreeMap<&str, usize> = program
        .funcs
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.as_str(), i))
        .collect();
    let mut adj = vec![Vec::<usize>::new(); n];
    for (i, f) in program.funcs.iter().enumerate() {
        let mut callees = BTreeSet::new();
        collect_referenced_funcs(&f.body, &mut callees);
        for c in callees {
            if let Some(&j) = idx_of.get(c.as_str()) {
                adj[i].push(j);
            }
        }
    }

    struct Tarjan<'a> {
        adj: &'a [Vec<usize>],
        index: usize,
        indices: Vec<Option<usize>>,
        lowlink: Vec<usize>,
        on_stack: Vec<bool>,
        stack: Vec<usize>,
        sccs: Vec<Vec<usize>>,
    }
    impl<'a> Tarjan<'a> {
        fn strongconnect(&mut self, v: usize) {
            self.indices[v] = Some(self.index);
            self.lowlink[v] = self.index;
            self.index += 1;
            self.stack.push(v);
            self.on_stack[v] = true;

            for &w in &self.adj[v] {
                if self.indices[w].is_none() {
                    self.strongconnect(w);
                    self.lowlink[v] = self.lowlink[v].min(self.lowlink[w]);
                } else if self.on_stack[w] {
                    self.lowlink[v] = self.lowlink[v].min(self.indices[w].unwrap_or(0));
                }
            }

            if self.lowlink[v] == self.indices[v].unwrap_or(0) {
                let mut scc = Vec::new();
                while let Some(w) = self.stack.pop() {
                    self.on_stack[w] = false;
                    scc.push(w);
                    if w == v {
                        break;
                    }
                }
                self.sccs.push(scc);
            }
        }
    }

    let mut tarjan = Tarjan {
        adj: &adj,
        index: 0,
        indices: vec![None; n],
        lowlink: vec![0; n],
        on_stack: vec![false; n],
        stack: Vec::new(),
        sccs: Vec::new(),
    };
    for v in 0..n {
        if tarjan.indices[v].is_none() {
            tarjan.strongconnect(v);
        }
    }

    let mut result = BTreeSet::new();
    for scc in tarjan.sccs {
        let is_recursive = scc.len() > 1 || (scc.len() == 1 && adj[scc[0]].contains(&scc[0]));
        if !is_recursive {
            continue;
        }
        let scc_names: BTreeSet<String> =
            scc.iter().map(|&i| program.funcs[i].name.clone()).collect();
        let needs_cps = scc
            .iter()
            .any(|&i| has_non_tail_recursive_call(&program.funcs[i].body, &scc_names, true));
        if needs_cps {
            result.extend(scc_names);
        }
    }
    result
}

fn collect_referenced_funcs(expr: &CoreExpr, out: &mut BTreeSet<String>) {
    match expr {
        CoreExpr::App { func, args, .. } => {
            out.insert(func.clone());
            for a in args {
                collect_referenced_funcs(a, out);
            }
        }
        CoreExpr::Closure { func, captures } => {
            out.insert(func.clone());
            for c in captures {
                collect_referenced_funcs(c, out);
            }
        }
        CoreExpr::Var(name) => {
            out.insert(name.clone());
        }
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            collect_referenced_funcs(value, out);
            collect_referenced_funcs(body, out);
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                collect_referenced_funcs(&b.value, out);
            }
            collect_referenced_funcs(body, out);
        }
        CoreExpr::Join { body, cont, .. } => {
            collect_referenced_funcs(body, out);
            collect_referenced_funcs(cont, out);
        }
        CoreExpr::Jump { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => {
            for a in args {
                collect_referenced_funcs(a, out);
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            collect_referenced_funcs(closure, out);
            for a in args {
                collect_referenced_funcs(a, out);
            }
        }
        CoreExpr::RecordMake { fields } => {
            for (_, v) in fields {
                collect_referenced_funcs(v, out);
            }
        }
        CoreExpr::RecordGet { record, .. } => {
            collect_referenced_funcs(record, out);
        }
        CoreExpr::RecordSet { record, value, .. } => {
            collect_referenced_funcs(record, out);
            collect_referenced_funcs(value, out);
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            collect_referenced_funcs(cond, out);
            collect_referenced_funcs(then_br, out);
            collect_referenced_funcs(else_br, out);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_referenced_funcs(scrutinee, out);
            for a in alts {
                collect_referenced_funcs(&a.body, out);
            }
            if let Some(d) = default {
                collect_referenced_funcs(d, out);
            }
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            collect_referenced_funcs(e, out);
        }
        CoreExpr::Throw(e) => collect_referenced_funcs(e, out),
        CoreExpr::While { cond, body } => {
            collect_referenced_funcs(cond, out);
            collect_referenced_funcs(body, out);
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            collect_referenced_funcs(body, out);
            collect_referenced_funcs(handler, out);
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_referenced_funcs(body, out);
            for h in handlers {
                collect_referenced_funcs(&h.body, out);
            }
            if let Some((_, r)) = ret {
                collect_referenced_funcs(r, out);
            }
        }
        CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased => {}
    }
}

fn contains_eager_call_in_set(expr: &CoreExpr, targets: &BTreeSet<String>) -> bool {
    match expr {
        CoreExpr::App { func, args, .. } => {
            targets.contains(func) || args.iter().any(|a| contains_eager_call_in_set(a, targets))
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            contains_eager_call_in_set(closure, targets)
                || args.iter().any(|a| contains_eager_call_in_set(a, targets))
        }
        CoreExpr::Let { value, body, .. } => {
            contains_eager_call_in_set(value, targets) || contains_eager_call_in_set(body, targets)
        }
        CoreExpr::LetThunk {
            cycle_mode,
            value,
            body,
            ..
        } => {
            (*cycle_mode != CycleMode::Blackhole && contains_eager_call_in_set(value, targets))
                || contains_eager_call_in_set(body, targets)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| {
                b.cycle_mode != CycleMode::Blackhole
                    && contains_eager_call_in_set(&b.value, targets)
            }) || contains_eager_call_in_set(body, targets)
        }
        CoreExpr::Join { body, cont, .. } => {
            contains_eager_call_in_set(body, targets) || contains_eager_call_in_set(cont, targets)
        }
        CoreExpr::Jump { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Closure { captures: args, .. } => {
            args.iter().any(|a| contains_eager_call_in_set(a, targets))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_eager_call_in_set(cond, targets)
                || contains_eager_call_in_set(then_br, targets)
                || contains_eager_call_in_set(else_br, targets)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_eager_call_in_set(scrutinee, targets)
                || alts
                    .iter()
                    .any(|a| contains_eager_call_in_set(&a.body, targets))
                || default
                    .as_ref()
                    .is_some_and(|d| contains_eager_call_in_set(d, targets))
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            contains_eager_call_in_set(e, targets)
        }
        CoreExpr::Throw(e) => contains_eager_call_in_set(e, targets),
        CoreExpr::While { cond, body } => {
            contains_eager_call_in_set(cond, targets) || contains_eager_call_in_set(body, targets)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_eager_call_in_set(body, targets)
                || contains_eager_call_in_set(handler, targets)
        }
        _ => false,
    }
}

fn has_non_tail_recursive_call(
    expr: &CoreExpr,
    scc_names: &BTreeSet<String>,
    in_tail_pos: bool,
) -> bool {
    match expr {
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            let effective_tail = in_tail_pos && *is_tail;
            (!effective_tail && scc_names.contains(func))
                || args
                    .iter()
                    .any(|a| contains_eager_call_in_set(a, scc_names))
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            let effective_tail = in_tail_pos && *is_tail;
            !effective_tail
                || contains_eager_call_in_set(closure, scc_names)
                || args
                    .iter()
                    .any(|a| contains_eager_call_in_set(a, scc_names))
        }
        CoreExpr::Let { value, body, .. } => {
            contains_eager_call_in_set(value, scc_names)
                || has_non_tail_recursive_call(body, scc_names, in_tail_pos)
        }
        CoreExpr::LetThunk {
            cycle_mode,
            value,
            body,
            ..
        } => {
            (*cycle_mode != CycleMode::Blackhole && contains_eager_call_in_set(value, scc_names))
                || has_non_tail_recursive_call(body, scc_names, in_tail_pos)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| {
                b.cycle_mode != CycleMode::Blackhole
                    && contains_eager_call_in_set(&b.value, scc_names)
            }) || has_non_tail_recursive_call(body, scc_names, in_tail_pos)
        }
        CoreExpr::Assume { body, .. } => has_non_tail_recursive_call(body, scc_names, in_tail_pos),
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_eager_call_in_set(cond, scc_names)
                || has_non_tail_recursive_call(then_br, scc_names, in_tail_pos)
                || has_non_tail_recursive_call(else_br, scc_names, in_tail_pos)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_eager_call_in_set(scrutinee, scc_names)
                || alts
                    .iter()
                    .any(|a| has_non_tail_recursive_call(&a.body, scc_names, in_tail_pos))
                || default
                    .as_ref()
                    .is_some_and(|d| has_non_tail_recursive_call(d, scc_names, in_tail_pos))
        }
        CoreExpr::Join { body, cont, .. } => {
            has_non_tail_recursive_call(body, scc_names, in_tail_pos)
                || has_non_tail_recursive_call(cont, scc_names, in_tail_pos)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => args
            .iter()
            .any(|a| contains_eager_call_in_set(a, scc_names)),
        CoreExpr::Force(e) | CoreExpr::Resume(e) => contains_eager_call_in_set(e, scc_names),
        CoreExpr::Throw(e) => contains_eager_call_in_set(e, scc_names),
        CoreExpr::While { cond, body } => {
            contains_eager_call_in_set(cond, scc_names)
                || contains_eager_call_in_set(body, scc_names)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_eager_call_in_set(body, scc_names)
                || has_non_tail_recursive_call(handler, scc_names, in_tail_pos)
        }
        _ => false,
    }
}

fn contains_join(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::Join { .. } | CoreExpr::Jump { .. } => true,
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            contains_join(value) || contains_join(body)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| contains_join(&b.value)) || contains_join(body)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => contains_join(cond) || contains_join(then_br) || contains_join(else_br),
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_join(scrutinee)
                || alts.iter().any(|a| contains_join(&a.body))
                || default.as_ref().is_some_and(|d| contains_join(d))
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            contains_join(e)
        }
        CoreExpr::Throw(e) => contains_join(e),
        CoreExpr::While { cond, body } => contains_join(cond) || contains_join(body),
        CoreExpr::TryCatch { body, handler, .. } => contains_join(body) || contains_join(handler),
        CoreExpr::Prim { args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::Closure { captures: args, .. } => args.iter().any(contains_join),
        CoreExpr::CallClosure { closure, args, .. } => {
            contains_join(closure) || args.iter().any(contains_join)
        }
        _ => false,
    }
}

fn lift_joins_for_cps(
    expr: CoreExpr,
    scope: &mut BTreeSet<String>,
    fresh: &mut usize,
    out_funcs: &mut Vec<CoreFunc>,
) -> CoreExpr {
    match expr {
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            let mut j_scope = scope.clone();
            for p in &params {
                j_scope.insert(p.clone());
            }
            let lifted_body = lift_joins_for_cps(*body, &mut j_scope, fresh, out_funcs);
            let lifted_cont = lift_joins_for_cps(*cont, scope, fresh, out_funcs);

            let mut free = BTreeSet::new();
            collect_free_vars(&lifted_body, &mut free);
            for p in &params {
                free.remove(p);
            }
            let caps: Vec<String> = free.into_iter().filter(|v| scope.contains(v)).collect();

            let fn_name = format!("__tr_join_{}", *fresh);
            *fresh += 1;
            let mut fn_params = caps.clone();
            fn_params.extend(params);
            let fn_param_types = vec![ValType::Unknown; fn_params.len()];
            out_funcs.push(CoreFunc {
                name: fn_name.clone(),
                is_pub: false,
                params: fn_params,
                param_types: fn_param_types,
                ret_type: ValType::Unknown,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: infer_expr_purity(&lifted_body),
                body: lifted_body,
            });

            rewrite_jump_to_app(lifted_cont, &name, &fn_name, &caps)
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            let v = lift_joins_for_cps(*value, scope, fresh, out_funcs);
            let inserted = scope.insert(name.clone());
            let b = lift_joins_for_cps(*body, scope, fresh, out_funcs);
            if inserted {
                scope.remove(&name);
            }
            CoreExpr::Let {
                name,
                value: Box::new(v),
                body: Box::new(b),
                purity,
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => CoreExpr::If {
            cond: Box::new(lift_joins_for_cps(*cond, scope, fresh, out_funcs)),
            then_br: Box::new(lift_joins_for_cps(*then_br, scope, fresh, out_funcs)),
            else_br: Box::new(lift_joins_for_cps(*else_br, scope, fresh, out_funcs)),
        },
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let s = lift_joins_for_cps(*scrutinee, scope, fresh, out_funcs);
            let new_alts = alts
                .into_iter()
                .map(|a| {
                    let mut ascope = scope.clone();
                    for b in &a.bindings {
                        ascope.insert(b.clone());
                    }
                    CoreAlt {
                        tag: a.tag,
                        ctor_name: a.ctor_name,
                        bindings: a.bindings,
                        body: lift_joins_for_cps(a.body, &mut ascope, fresh, out_funcs),
                    }
                })
                .collect();
            let new_def =
                default.map(|d| Box::new(lift_joins_for_cps(*d, scope, fresh, out_funcs)));
            CoreExpr::Case {
                scrutinee: Box::new(s),
                alts: new_alts,
                default: new_def,
            }
        }
        CoreExpr::Assume { pred, body } => CoreExpr::Assume {
            pred,
            body: Box::new(lift_joins_for_cps(*body, scope, fresh, out_funcs)),
        },
        other => other,
    }
}

fn rewrite_jump_to_app(
    expr: CoreExpr,
    join_name: &str,
    fn_name: &str,
    caps: &[String],
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::Jump { name, args } if name == join_name => {
            let mut full_args: Vec<CoreExpr> = caps.iter().cloned().map(CoreExpr::Var).collect();
            full_args.extend(args);
            CoreExpr::App {
                func: fn_name.to_owned(),
                args: full_args,
                is_tail: true,
            }
        }
        other => other,
    })
}

fn expr_needs_cps(expr: &CoreExpr, cps_targets: &BTreeSet<String>) -> bool {
    contains_eager_call_in_set(expr, cps_targets) || contains_non_tail_closure(expr)
}

fn contains_non_tail_closure(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            !is_tail
                || contains_non_tail_closure(closure)
                || args.iter().any(contains_non_tail_closure)
        }
        CoreExpr::Let { value, body, .. } => {
            contains_non_tail_closure(value) || contains_non_tail_closure(body)
        }
        CoreExpr::LetThunk {
            cycle_mode,
            value,
            body,
            ..
        } => {
            (*cycle_mode != CycleMode::Blackhole && contains_non_tail_closure(value))
                || contains_non_tail_closure(body)
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| {
                b.cycle_mode != CycleMode::Blackhole && contains_non_tail_closure(&b.value)
            }) || contains_non_tail_closure(body)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::Closure { captures: args, .. } => args.iter().any(contains_non_tail_closure),
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_non_tail_closure(cond)
                || contains_non_tail_closure(then_br)
                || contains_non_tail_closure(else_br)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_non_tail_closure(scrutinee)
                || alts.iter().any(|a| contains_non_tail_closure(&a.body))
                || default
                    .as_ref()
                    .is_some_and(|d| contains_non_tail_closure(d))
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            contains_non_tail_closure(e)
        }
        CoreExpr::Throw(e) => contains_non_tail_closure(e),
        CoreExpr::While { cond, body } => {
            contains_non_tail_closure(cond) || contains_non_tail_closure(body)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_non_tail_closure(body) || contains_non_tail_closure(handler)
        }
        _ => false,
    }
}

fn cps_transform_expr(
    expr: CoreExpr,
    k_var: &str,
    cps_targets: &BTreeSet<String>,
    known_top_fns: &BTreeSet<String>,
    fresh: &mut usize,
    lifted_conts: &mut Vec<CoreFunc>,
) -> CoreExpr {
    if !expr_needs_cps(&expr, cps_targets) {
        return CoreExpr::CallClosure {
            closure: Box::new(CoreExpr::Var(k_var.to_owned())),
            args: vec![expr],
            is_tail: true,
        };
    }

    match expr {
        CoreExpr::Assume { pred, body } => CoreExpr::Assume {
            pred,
            body: Box::new(cps_transform_expr(
                *body,
                k_var,
                cps_targets,
                known_top_fns,
                fresh,
                lifted_conts,
            )),
        },
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            if !expr_needs_cps(&value, cps_targets) {
                CoreExpr::Let {
                    name,
                    value,
                    body: Box::new(cps_transform_expr(
                        *body,
                        k_var,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                    purity,
                }
            } else {
                let k_next = make_cps_cont(
                    &name,
                    *body,
                    k_var,
                    cps_targets,
                    known_top_fns,
                    fresh,
                    lifted_conts,
                );
                let k_next_var = format!("__tramp_kn_{}", *fresh);
                *fresh += 1;
                CoreExpr::Let {
                    name: k_next_var.clone(),
                    value: Box::new(k_next),
                    body: Box::new(cps_transform_expr(
                        *value,
                        &k_next_var,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                    purity: Purity::TotalPure,
                }
            }
        }
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            if cycle_mode == CycleMode::Blackhole || !expr_needs_cps(&value, cps_targets) {
                CoreExpr::LetThunk {
                    name,
                    cycle_mode,
                    value,
                    body: Box::new(cps_transform_expr(
                        *body,
                        k_var,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                }
            } else {
                let k_next = make_cps_cont(
                    &name,
                    *body,
                    k_var,
                    cps_targets,
                    known_top_fns,
                    fresh,
                    lifted_conts,
                );
                let k_next_var = format!("__tramp_kn_{}", *fresh);
                *fresh += 1;
                CoreExpr::Let {
                    name: k_next_var.clone(),
                    value: Box::new(k_next),
                    body: Box::new(cps_transform_expr(
                        *value,
                        &k_next_var,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                    purity: Purity::TotalPure,
                }
            }
        }
        CoreExpr::LetRec { bindings, body } => CoreExpr::LetRec {
            bindings,
            body: Box::new(cps_transform_expr(
                *body,
                k_var,
                cps_targets,
                known_top_fns,
                fresh,
                lifted_conts,
            )),
        },
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            if !expr_needs_cps(&cond, cps_targets) {
                CoreExpr::If {
                    cond,
                    then_br: Box::new(cps_transform_expr(
                        *then_br,
                        k_var,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                    else_br: Box::new(cps_transform_expr(
                        *else_br,
                        k_var,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                }
            } else {
                let hole = format!("__tramp_h_{}", *fresh);
                *fresh += 1;
                let k_next = make_cps_cont(
                    &hole,
                    CoreExpr::If {
                        cond: Box::new(CoreExpr::Var(hole.clone())),
                        then_br,
                        else_br,
                    },
                    k_var,
                    cps_targets,
                    known_top_fns,
                    fresh,
                    lifted_conts,
                );
                let k_next_var = format!("__tramp_kn_{}", *fresh);
                *fresh += 1;
                CoreExpr::Let {
                    name: k_next_var.clone(),
                    value: Box::new(k_next),
                    body: Box::new(cps_transform_expr(
                        *cond,
                        &k_next_var,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                    purity: Purity::TotalPure,
                }
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            if !expr_needs_cps(&scrutinee, cps_targets) {
                let new_alts = alts
                    .into_iter()
                    .map(|a| CoreAlt {
                        tag: a.tag,
                        ctor_name: a.ctor_name,
                        bindings: a.bindings,
                        body: cps_transform_expr(
                            a.body,
                            k_var,
                            cps_targets,
                            known_top_fns,
                            fresh,
                            lifted_conts,
                        ),
                    })
                    .collect();
                let new_def = default.map(|d| {
                    Box::new(cps_transform_expr(
                        *d,
                        k_var,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    ))
                });
                CoreExpr::Case {
                    scrutinee,
                    alts: new_alts,
                    default: new_def,
                }
            } else {
                let hole = format!("__tramp_h_{}", *fresh);
                *fresh += 1;
                let k_next = make_cps_cont(
                    &hole,
                    CoreExpr::Case {
                        scrutinee: Box::new(CoreExpr::Var(hole.clone())),
                        alts,
                        default,
                    },
                    k_var,
                    cps_targets,
                    known_top_fns,
                    fresh,
                    lifted_conts,
                );
                let k_next_var = format!("__tramp_kn_{}", *fresh);
                *fresh += 1;
                CoreExpr::Let {
                    name: k_next_var.clone(),
                    value: Box::new(k_next),
                    body: Box::new(cps_transform_expr(
                        *scrutinee,
                        &k_next_var,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                    purity: Purity::TotalPure,
                }
            }
        }
        CoreExpr::App {
            func,
            args,
            is_tail: _,
        } if cps_targets.contains(&func)
            && !args.iter().any(|a| expr_needs_cps(a, cps_targets)) =>
        {
            let mut cps_args = args;
            cps_args.push(CoreExpr::Var(k_var.to_owned()));
            CoreExpr::App {
                func: format!("{func}__cps"),
                args: cps_args,
                is_tail: true,
            }
        }
        CoreExpr::Throw(inner) => {
            if !expr_needs_cps(&inner, cps_targets) {
                CoreExpr::Throw(inner)
            } else {
                let hole = format!("__tramp_h_{}", *fresh);
                *fresh += 1;
                let k_next = make_cps_cont(
                    &hole,
                    CoreExpr::Throw(Box::new(CoreExpr::Var(hole.clone()))),
                    k_var,
                    cps_targets,
                    known_top_fns,
                    fresh,
                    lifted_conts,
                );
                let k_next_var = format!("__tramp_kn_{}", *fresh);
                *fresh += 1;
                CoreExpr::Let {
                    name: k_next_var.clone(),
                    value: Box::new(k_next),
                    body: Box::new(cps_transform_expr(
                        *inner,
                        &k_next_var,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    )),
                    purity: Purity::TotalPure,
                }
            }
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail: _,
        } if !expr_needs_cps(&closure, cps_targets)
            && !args.iter().any(|a| expr_needs_cps(a, cps_targets)) =>
        {
            // Non-tail CallClosure evaluated here, then pass result into k_var.
            let hole = format!("__tramp_h_{}", *fresh);
            *fresh += 1;
            CoreExpr::Let {
                name: hole.clone(),
                value: Box::new(CoreExpr::CallClosure {
                    closure,
                    args,
                    is_tail: false,
                }),
                body: Box::new(CoreExpr::CallClosure {
                    closure: Box::new(CoreExpr::Var(k_var.to_owned())),
                    args: vec![CoreExpr::Var(hole)],
                    is_tail: true,
                }),
                purity: Purity::PartialPure,
            }
        }
        other => {
            let hole = format!("__tramp_h_{}", *fresh);
            *fresh += 1;
            match split_first_cps_expr(other, &hole, cps_targets) {
                Ok((first_sub, residual)) => {
                    let k_next = make_cps_cont(
                        &hole,
                        residual,
                        k_var,
                        cps_targets,
                        known_top_fns,
                        fresh,
                        lifted_conts,
                    );
                    let k_next_var = format!("__tramp_kn_{}", *fresh);
                    *fresh += 1;
                    CoreExpr::Let {
                        name: k_next_var.clone(),
                        value: Box::new(k_next),
                        body: Box::new(cps_transform_expr(
                            first_sub,
                            &k_next_var,
                            cps_targets,
                            known_top_fns,
                            fresh,
                            lifted_conts,
                        )),
                        purity: Purity::TotalPure,
                    }
                }
                Err(unsplit) => CoreExpr::CallClosure {
                    closure: Box::new(CoreExpr::Var(k_var.to_owned())),
                    args: vec![unsplit],
                    is_tail: true,
                },
            }
        }
    }
}

fn make_cps_cont(
    hole_var: &str,
    residual: CoreExpr,
    outer_k: &str,
    cps_targets: &BTreeSet<String>,
    known_top_fns: &BTreeSet<String>,
    fresh: &mut usize,
    lifted_conts: &mut Vec<CoreFunc>,
) -> CoreExpr {
    let cont_body = cps_transform_expr(
        residual,
        outer_k,
        cps_targets,
        known_top_fns,
        fresh,
        lifted_conts,
    );
    let mut fv = BTreeSet::new();
    collect_free_vars(&cont_body, &mut fv);
    fv.remove(hole_var);
    let caps: Vec<String> = fv
        .into_iter()
        .filter(|v| !known_top_fns.contains(v))
        .collect();

    let cont_fn_name = format!("__tramp_k_{}", *fresh);
    *fresh += 1;

    let mut params = caps.clone();
    params.push(hole_var.to_owned());
    let param_types = vec![ValType::Unknown; params.len()];
    lifted_conts.push(CoreFunc {
        name: cont_fn_name.clone(),
        is_pub: false,
        params,
        param_types,
        ret_type: ValType::Unknown,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: infer_expr_purity(&cont_body),
        body: cont_body,
    });
    CoreExpr::Closure {
        func: cont_fn_name,
        captures: caps.into_iter().map(CoreExpr::Var).collect(),
    }
}

fn split_first_cps_expr(
    expr: CoreExpr,
    hole_var: &str,
    cps_targets: &BTreeSet<String>,
) -> Result<(CoreExpr, CoreExpr), CoreExpr> {
    match expr {
        CoreExpr::Prim { op, mut args } => {
            if let Some(i) = args.iter().position(|a| expr_needs_cps(a, cps_targets)) {
                let sub = std::mem::replace(&mut args[i], CoreExpr::Var(hole_var.to_owned()));
                return Ok((sub, CoreExpr::Prim { op, args }));
            }
            Err(CoreExpr::Prim { op, args })
        }
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            mut fields,
        } => {
            if let Some(i) = fields.iter().position(|f| expr_needs_cps(f, cps_targets)) {
                let sub = std::mem::replace(&mut fields[i], CoreExpr::Var(hole_var.to_owned()));
                return Ok((
                    sub,
                    CoreExpr::MakeCon {
                        tag,
                        ctor_name,
                        fields,
                    },
                ));
            }
            Err(CoreExpr::MakeCon {
                tag,
                ctor_name,
                fields,
            })
        }
        CoreExpr::BuiltinCall { name, mut args } => {
            if let Some(i) = args.iter().position(|a| expr_needs_cps(a, cps_targets)) {
                let sub = std::mem::replace(&mut args[i], CoreExpr::Var(hole_var.to_owned()));
                return Ok((sub, CoreExpr::BuiltinCall { name, args }));
            }
            Err(CoreExpr::BuiltinCall { name, args })
        }
        CoreExpr::Closure { func, mut captures } => {
            if let Some(i) = captures.iter().position(|c| expr_needs_cps(c, cps_targets)) {
                let sub = std::mem::replace(&mut captures[i], CoreExpr::Var(hole_var.to_owned()));
                return Ok((sub, CoreExpr::Closure { func, captures }));
            }
            Err(CoreExpr::Closure { func, captures })
        }
        CoreExpr::App {
            func,
            mut args,
            is_tail,
        } => {
            if let Some(i) = args.iter().position(|a| expr_needs_cps(a, cps_targets)) {
                let sub = std::mem::replace(&mut args[i], CoreExpr::Var(hole_var.to_owned()));
                return Ok((
                    sub,
                    CoreExpr::App {
                        func,
                        args,
                        is_tail,
                    },
                ));
            }
            Err(CoreExpr::App {
                func,
                args,
                is_tail,
            })
        }
        CoreExpr::CallClosure {
            closure,
            mut args,
            is_tail,
        } => {
            if expr_needs_cps(&closure, cps_targets) {
                return Ok((
                    *closure,
                    CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Var(hole_var.to_owned())),
                        args,
                        is_tail,
                    },
                ));
            }
            if let Some(i) = args.iter().position(|a| expr_needs_cps(a, cps_targets)) {
                let sub = std::mem::replace(&mut args[i], CoreExpr::Var(hole_var.to_owned()));
                return Ok((
                    sub,
                    CoreExpr::CallClosure {
                        closure,
                        args,
                        is_tail,
                    },
                ));
            }
            Err(CoreExpr::CallClosure {
                closure,
                args,
                is_tail,
            })
        }
        CoreExpr::Force(inner) => {
            if expr_needs_cps(&inner, cps_targets) {
                Ok((
                    *inner,
                    CoreExpr::Force(Box::new(CoreExpr::Var(hole_var.to_owned()))),
                ))
            } else {
                Err(CoreExpr::Force(inner))
            }
        }
        CoreExpr::Throw(inner) => {
            if expr_needs_cps(&inner, cps_targets) {
                Ok((
                    *inner,
                    CoreExpr::Throw(Box::new(CoreExpr::Var(hole_var.to_owned()))),
                ))
            } else {
                Err(CoreExpr::Throw(inner))
            }
        }
        other => Err(other),
    }
}

fn lower_records(program: &mut CoreProgram, fresh: &mut usize) {
    let mut labels = BTreeSet::new();
    let mut needs_get = false;
    let mut needs_set = false;
    for func in &program.funcs {
        collect_record_labels(&func.body, &mut labels, &mut needs_get, &mut needs_set);
    }
    if labels.is_empty() && !needs_get && !needs_set {
        return;
    }

    let label_ids: BTreeMap<String, i64> = labels
        .into_iter()
        .enumerate()
        .map(|(idx, lbl)| (lbl, idx as i64))
        .collect();

    for func in &mut program.funcs {
        func.body = rewrite_bottom_up(
            std::mem::replace(&mut func.body, CoreExpr::UnitLit),
            &mut |expr| match expr {
                CoreExpr::RecordMake { fields } => {
                    let mut dedup: BTreeMap<i64, CoreExpr> = BTreeMap::new();
                    for (lbl, val) in fields {
                        let lid = label_ids[&lbl];
                        dedup.insert(lid, val);
                    }
                    let id = *fresh;
                    *fresh += 1;
                    let n = dedup.len();
                    let arr_name = format!("__rec_arr_{id}");
                    let mut bound_vals = Vec::with_capacity(n);
                    for (slot, (lid, val)) in dedup.into_iter().enumerate() {
                        let vname = format!("__rec_v_{id}_{slot}");
                        bound_vals.push((lid, vname, val));
                    }

                    let mut body = CoreExpr::Var(arr_name.clone());
                    for (slot, (lid, vname, _)) in bound_vals.iter().enumerate().rev() {
                        let val_idx = (slot * 2 + 1) as i64;
                        let key_idx = (slot * 2) as i64;
                        body = CoreExpr::Let {
                            name: "_".to_owned(),
                            value: Box::new(CoreExpr::Prim {
                                op: PrimOp::ArraySet,
                                args: vec![
                                    CoreExpr::Var(arr_name.clone()),
                                    CoreExpr::IntLit(val_idx),
                                    CoreExpr::Var(vname.clone()),
                                ],
                            }),
                            body: Box::new(body),
                            purity: Purity::MutOrHostEffect,
                        };
                        body = CoreExpr::Let {
                            name: "_".to_owned(),
                            value: Box::new(CoreExpr::Prim {
                                op: PrimOp::ArraySet,
                                args: vec![
                                    CoreExpr::Var(arr_name.clone()),
                                    CoreExpr::IntLit(key_idx),
                                    CoreExpr::IntLit(*lid),
                                ],
                            }),
                            body: Box::new(body),
                            purity: Purity::MutOrHostEffect,
                        };
                    }
                    body = CoreExpr::Let {
                        name: arr_name,
                        value: Box::new(CoreExpr::Prim {
                            op: PrimOp::ArrayNew,
                            args: vec![CoreExpr::IntLit((n * 2) as i64), CoreExpr::UnitLit],
                        }),
                        body: Box::new(body),
                        purity: Purity::MutOrHostEffect,
                    };
                    for (_, vname, val) in bound_vals.into_iter().rev() {
                        let purity = infer_expr_purity(&val);
                        body = CoreExpr::Let {
                            name: vname,
                            value: Box::new(val),
                            body: Box::new(body),
                            purity,
                        };
                    }
                    body
                }
                CoreExpr::RecordGet { record, label } => {
                    let lid = label_ids[&label];
                    CoreExpr::App {
                        func: "__mimoid_record_get".to_owned(),
                        args: vec![*record, CoreExpr::IntLit(lid)],
                        is_tail: false,
                    }
                }
                CoreExpr::RecordSet {
                    record,
                    label,
                    value,
                } => {
                    let lid = label_ids[&label];
                    CoreExpr::App {
                        func: "__mimoid_record_set".to_owned(),
                        args: vec![*record, CoreExpr::IntLit(lid), *value],
                        is_tail: false,
                    }
                }
                other => other,
            },
        );
    }

    if needs_get || needs_set {
        let mut helpers = Vec::new();
        if needs_get {
            helpers.push(make_record_bsearch_fn());
            helpers.push(make_record_get_fn());
        }
        if needs_set {
            helpers.push(make_record_lower_bound_fn());
            helpers.push(make_record_copy_fn());
            helpers.push(make_record_set_fn());
        }
        program.funcs.extend(helpers);
    }
}

fn collect_record_labels(
    root: &CoreExpr,
    labels: &mut BTreeSet<String>,
    needs_get: &mut bool,
    needs_set: &mut bool,
) {
    let mut stack = vec![root];
    while let Some(expr) = stack.pop() {
        match expr {
            CoreExpr::RecordMake { fields } => {
                for (l, v) in fields {
                    labels.insert(l.clone());
                    stack.push(v);
                }
            }
            CoreExpr::RecordGet { record, label } => {
                *needs_get = true;
                labels.insert(label.clone());
                stack.push(record);
            }
            CoreExpr::RecordSet {
                record,
                label,
                value,
            } => {
                *needs_set = true;
                labels.insert(label.clone());
                stack.push(value);
                stack.push(record);
            }
            CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
                stack.push(body);
                stack.push(value);
            }
            CoreExpr::LetRec { bindings, body } => {
                stack.push(body);
                for b in bindings {
                    stack.push(&b.value);
                }
            }
            CoreExpr::Force(e)
            | CoreExpr::Resume(e)
            | CoreExpr::Throw(e)
            | CoreExpr::Assume { body: e, .. } => stack.push(e),
            CoreExpr::Join { body, cont, .. }
            | CoreExpr::While {
                cond: body,
                body: cont,
            } => {
                stack.push(cont);
                stack.push(body);
            }
            CoreExpr::TryCatch { body, handler, .. } => {
                stack.push(handler);
                stack.push(body);
            }
            CoreExpr::Prim { args, .. }
            | CoreExpr::App { args, .. }
            | CoreExpr::BuiltinCall { args, .. }
            | CoreExpr::Jump { args, .. }
            | CoreExpr::HostCall { args, .. }
            | CoreExpr::Perform { args, .. }
            | CoreExpr::MakeCon { fields: args, .. }
            | CoreExpr::Closure { captures: args, .. } => stack.extend(args),
            CoreExpr::CallClosure { closure, args, .. } => {
                stack.extend(args);
                stack.push(closure);
            }
            CoreExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push(else_br);
                stack.push(then_br);
                stack.push(cond);
            }
            CoreExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                if let Some(d) = default {
                    stack.push(d);
                }
                for a in alts {
                    stack.push(&a.body);
                }
                stack.push(scrutinee);
            }
            CoreExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                if let Some((_, rb)) = ret {
                    stack.push(rb);
                }
                for h in handlers {
                    stack.push(&h.body);
                }
                stack.push(body);
            }
            CoreExpr::Var(_)
            | CoreExpr::IntLit(_)
            | CoreExpr::BoolLit(_)
            | CoreExpr::StrLit(_)
            | CoreExpr::HostOpaqueLit { .. }
            | CoreExpr::BigIntLit { .. }
            | CoreExpr::FloatLit(_)
            | CoreExpr::UnitLit
            | CoreExpr::Erased => {}
        }
    }
}

fn prim2(op: PrimOp, a: CoreExpr, b: CoreExpr) -> CoreExpr {
    CoreExpr::Prim {
        op,
        args: vec![a, b],
    }
}

fn prim3(op: PrimOp, a: CoreExpr, b: CoreExpr, c: CoreExpr) -> CoreExpr {
    CoreExpr::Prim {
        op,
        args: vec![a, b, c],
    }
}

fn make_record_helper(
    name: &str,
    params: Vec<&str>,
    param_types: Vec<ValType>,
    ret_type: ValType,
    body: CoreExpr,
) -> CoreFunc {
    let purity = infer_expr_purity(&body);
    CoreFunc {
        name: name.to_owned(),
        is_pub: false,
        params: params.into_iter().map(str::to_owned).collect(),
        param_types,
        ret_type,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity,
        body,
    }
}

fn make_record_get_fn() -> CoreFunc {
    let body = CoreExpr::App {
        func: "__mimoid_record_bsearch".to_owned(),
        args: vec![
            CoreExpr::Var("rec".to_owned()),
            CoreExpr::Var("label_id".to_owned()),
            CoreExpr::IntLit(0),
            prim2(
                PrimOp::AShr,
                CoreExpr::Prim {
                    op: PrimOp::ArrayLen,
                    args: vec![CoreExpr::Var("rec".to_owned())],
                },
                CoreExpr::IntLit(1),
            ),
        ],
        is_tail: true,
    };
    make_record_helper(
        "__mimoid_record_get",
        vec!["rec", "label_id"],
        vec![ValType::HeapPtr, ValType::Scalar],
        ValType::Unknown,
        body,
    )
}

fn make_record_bsearch_fn() -> CoreFunc {
    let mid_expr = prim2(
        PrimOp::AShr,
        prim2(
            PrimOp::Add,
            CoreExpr::Var("lo".to_owned()),
            CoreExpr::Var("hi".to_owned()),
        ),
        CoreExpr::IntLit(1),
    );
    let k_expr = prim2(
        PrimOp::ArrayGet,
        CoreExpr::Var("rec".to_owned()),
        prim2(
            PrimOp::Mul,
            CoreExpr::Var("mid".to_owned()),
            CoreExpr::IntLit(2),
        ),
    );
    let found_val = prim2(
        PrimOp::ArrayGet,
        CoreExpr::Var("rec".to_owned()),
        prim2(
            PrimOp::Add,
            prim2(
                PrimOp::Mul,
                CoreExpr::Var("mid".to_owned()),
                CoreExpr::IntLit(2),
            ),
            CoreExpr::IntLit(1),
        ),
    );
    let search_branch = CoreExpr::If {
        cond: Box::new(prim2(
            PrimOp::Eq,
            CoreExpr::Var("k".to_owned()),
            CoreExpr::Var("label_id".to_owned()),
        )),
        then_br: Box::new(found_val),
        else_br: Box::new(CoreExpr::If {
            cond: Box::new(prim2(
                PrimOp::Lt,
                CoreExpr::Var("k".to_owned()),
                CoreExpr::Var("label_id".to_owned()),
            )),
            then_br: Box::new(CoreExpr::App {
                func: "__mimoid_record_bsearch".to_owned(),
                args: vec![
                    CoreExpr::Var("rec".to_owned()),
                    CoreExpr::Var("label_id".to_owned()),
                    prim2(
                        PrimOp::Add,
                        CoreExpr::Var("mid".to_owned()),
                        CoreExpr::IntLit(1),
                    ),
                    CoreExpr::Var("hi".to_owned()),
                ],
                is_tail: true,
            }),
            else_br: Box::new(CoreExpr::App {
                func: "__mimoid_record_bsearch".to_owned(),
                args: vec![
                    CoreExpr::Var("rec".to_owned()),
                    CoreExpr::Var("label_id".to_owned()),
                    CoreExpr::Var("lo".to_owned()),
                    CoreExpr::Var("mid".to_owned()),
                ],
                is_tail: true,
            }),
        }),
    };
    let body = CoreExpr::If {
        cond: Box::new(prim2(
            PrimOp::Ge,
            CoreExpr::Var("lo".to_owned()),
            CoreExpr::Var("hi".to_owned()),
        )),
        then_br: Box::new(CoreExpr::Throw(Box::new(CoreExpr::StrLit(
            "missing record field".to_owned(),
        )))),
        else_br: Box::new(CoreExpr::Let {
            name: "mid".to_owned(),
            value: Box::new(mid_expr),
            purity: Purity::TotalPure,
            body: Box::new(CoreExpr::Let {
                name: "k".to_owned(),
                value: Box::new(k_expr),
                purity: Purity::TotalPure,
                body: Box::new(search_branch),
            }),
        }),
    };
    make_record_helper(
        "__mimoid_record_bsearch",
        vec!["rec", "label_id", "lo", "hi"],
        vec![
            ValType::HeapPtr,
            ValType::Scalar,
            ValType::Scalar,
            ValType::Scalar,
        ],
        ValType::Unknown,
        body,
    )
}

fn make_record_lower_bound_fn() -> CoreFunc {
    let mid_expr = prim2(
        PrimOp::AShr,
        prim2(
            PrimOp::Add,
            CoreExpr::Var("lo".to_owned()),
            CoreExpr::Var("hi".to_owned()),
        ),
        CoreExpr::IntLit(1),
    );
    let k_expr = prim2(
        PrimOp::ArrayGet,
        CoreExpr::Var("rec".to_owned()),
        prim2(
            PrimOp::Mul,
            CoreExpr::Var("mid".to_owned()),
            CoreExpr::IntLit(2),
        ),
    );
    let body = CoreExpr::If {
        cond: Box::new(prim2(
            PrimOp::Ge,
            CoreExpr::Var("lo".to_owned()),
            CoreExpr::Var("hi".to_owned()),
        )),
        then_br: Box::new(CoreExpr::Var("lo".to_owned())),
        else_br: Box::new(CoreExpr::Let {
            name: "mid".to_owned(),
            value: Box::new(mid_expr),
            purity: Purity::TotalPure,
            body: Box::new(CoreExpr::Let {
                name: "k".to_owned(),
                value: Box::new(k_expr),
                purity: Purity::TotalPure,
                body: Box::new(CoreExpr::If {
                    cond: Box::new(prim2(
                        PrimOp::Lt,
                        CoreExpr::Var("k".to_owned()),
                        CoreExpr::Var("label_id".to_owned()),
                    )),
                    then_br: Box::new(CoreExpr::App {
                        func: "__mimoid_record_lower_bound".to_owned(),
                        args: vec![
                            CoreExpr::Var("rec".to_owned()),
                            CoreExpr::Var("label_id".to_owned()),
                            prim2(
                                PrimOp::Add,
                                CoreExpr::Var("mid".to_owned()),
                                CoreExpr::IntLit(1),
                            ),
                            CoreExpr::Var("hi".to_owned()),
                        ],
                        is_tail: true,
                    }),
                    else_br: Box::new(CoreExpr::App {
                        func: "__mimoid_record_lower_bound".to_owned(),
                        args: vec![
                            CoreExpr::Var("rec".to_owned()),
                            CoreExpr::Var("label_id".to_owned()),
                            CoreExpr::Var("lo".to_owned()),
                            CoreExpr::Var("mid".to_owned()),
                        ],
                        is_tail: true,
                    }),
                }),
            }),
        }),
    };
    make_record_helper(
        "__mimoid_record_lower_bound",
        vec!["rec", "label_id", "lo", "hi"],
        vec![
            ValType::HeapPtr,
            ValType::Scalar,
            ValType::Scalar,
            ValType::Scalar,
        ],
        ValType::Scalar,
        body,
    )
}

fn make_record_copy_fn() -> CoreFunc {
    let body = CoreExpr::If {
        cond: Box::new(prim2(
            PrimOp::Le,
            CoreExpr::Var("count".to_owned()),
            CoreExpr::IntLit(0),
        )),
        then_br: Box::new(CoreExpr::UnitLit),
        else_br: Box::new(CoreExpr::Let {
            name: "_".to_owned(),
            value: Box::new(prim3(
                PrimOp::ArraySet,
                CoreExpr::Var("dst".to_owned()),
                CoreExpr::Var("dst_off".to_owned()),
                prim2(
                    PrimOp::ArrayGet,
                    CoreExpr::Var("src".to_owned()),
                    CoreExpr::Var("src_off".to_owned()),
                ),
            )),
            purity: Purity::MutOrHostEffect,
            body: Box::new(CoreExpr::App {
                func: "__mimoid_record_copy".to_owned(),
                args: vec![
                    CoreExpr::Var("src".to_owned()),
                    prim2(
                        PrimOp::Add,
                        CoreExpr::Var("src_off".to_owned()),
                        CoreExpr::IntLit(1),
                    ),
                    CoreExpr::Var("dst".to_owned()),
                    prim2(
                        PrimOp::Add,
                        CoreExpr::Var("dst_off".to_owned()),
                        CoreExpr::IntLit(1),
                    ),
                    prim2(
                        PrimOp::Sub,
                        CoreExpr::Var("count".to_owned()),
                        CoreExpr::IntLit(1),
                    ),
                ],
                is_tail: true,
            }),
        }),
    };
    make_record_helper(
        "__mimoid_record_copy",
        vec!["src", "src_off", "dst", "dst_off", "count"],
        vec![
            ValType::HeapPtr,
            ValType::Scalar,
            ValType::HeapPtr,
            ValType::Scalar,
            ValType::Scalar,
        ],
        ValType::Unknown,
        body,
    )
}

fn make_record_set_fn() -> CoreFunc {
    let pos2 = prim2(
        PrimOp::Mul,
        CoreExpr::Var("pos".to_owned()),
        CoreExpr::IntLit(2),
    );
    let n2 = prim2(
        PrimOp::Mul,
        CoreExpr::Var("n".to_owned()),
        CoreExpr::IntLit(2),
    );
    let n1_2 = prim2(
        PrimOp::Mul,
        prim2(
            PrimOp::Add,
            CoreExpr::Var("n".to_owned()),
            CoreExpr::IntLit(1),
        ),
        CoreExpr::IntLit(2),
    );

    let update_branch = CoreExpr::Let {
        name: "dst".to_owned(),
        value: Box::new(prim2(PrimOp::ArrayNew, n2.clone(), CoreExpr::UnitLit)),
        purity: Purity::MutOrHostEffect,
        body: Box::new(CoreExpr::Let {
            name: "_".to_owned(),
            value: Box::new(CoreExpr::App {
                func: "__mimoid_record_copy".to_owned(),
                args: vec![
                    CoreExpr::Var("rec".to_owned()),
                    CoreExpr::IntLit(0),
                    CoreExpr::Var("dst".to_owned()),
                    CoreExpr::IntLit(0),
                    n2.clone(),
                ],
                is_tail: false,
            }),
            purity: Purity::MutOrHostEffect,
            body: Box::new(CoreExpr::Let {
                name: "_".to_owned(),
                value: Box::new(prim3(
                    PrimOp::ArraySet,
                    CoreExpr::Var("dst".to_owned()),
                    prim2(PrimOp::Add, pos2.clone(), CoreExpr::IntLit(1)),
                    CoreExpr::Var("val".to_owned()),
                )),
                purity: Purity::MutOrHostEffect,
                body: Box::new(CoreExpr::Var("dst".to_owned())),
            }),
        }),
    };

    let insert_mid_branch = CoreExpr::Let {
        name: "dst".to_owned(),
        value: Box::new(prim2(PrimOp::ArrayNew, n1_2.clone(), CoreExpr::UnitLit)),
        purity: Purity::MutOrHostEffect,
        body: Box::new(CoreExpr::Let {
            name: "_".to_owned(),
            value: Box::new(CoreExpr::App {
                func: "__mimoid_record_copy".to_owned(),
                args: vec![
                    CoreExpr::Var("rec".to_owned()),
                    CoreExpr::IntLit(0),
                    CoreExpr::Var("dst".to_owned()),
                    CoreExpr::IntLit(0),
                    pos2.clone(),
                ],
                is_tail: false,
            }),
            purity: Purity::MutOrHostEffect,
            body: Box::new(CoreExpr::Let {
                name: "_".to_owned(),
                value: Box::new(prim3(
                    PrimOp::ArraySet,
                    CoreExpr::Var("dst".to_owned()),
                    pos2.clone(),
                    CoreExpr::Var("label_id".to_owned()),
                )),
                purity: Purity::MutOrHostEffect,
                body: Box::new(CoreExpr::Let {
                    name: "_".to_owned(),
                    value: Box::new(prim3(
                        PrimOp::ArraySet,
                        CoreExpr::Var("dst".to_owned()),
                        prim2(PrimOp::Add, pos2.clone(), CoreExpr::IntLit(1)),
                        CoreExpr::Var("val".to_owned()),
                    )),
                    purity: Purity::MutOrHostEffect,
                    body: Box::new(CoreExpr::Let {
                        name: "_".to_owned(),
                        value: Box::new(CoreExpr::App {
                            func: "__mimoid_record_copy".to_owned(),
                            args: vec![
                                CoreExpr::Var("rec".to_owned()),
                                pos2.clone(),
                                CoreExpr::Var("dst".to_owned()),
                                prim2(
                                    PrimOp::Mul,
                                    prim2(
                                        PrimOp::Add,
                                        CoreExpr::Var("pos".to_owned()),
                                        CoreExpr::IntLit(1),
                                    ),
                                    CoreExpr::IntLit(2),
                                ),
                                prim2(
                                    PrimOp::Mul,
                                    prim2(
                                        PrimOp::Sub,
                                        CoreExpr::Var("n".to_owned()),
                                        CoreExpr::Var("pos".to_owned()),
                                    ),
                                    CoreExpr::IntLit(2),
                                ),
                            ],
                            is_tail: false,
                        }),
                        purity: Purity::MutOrHostEffect,
                        body: Box::new(CoreExpr::Var("dst".to_owned())),
                    }),
                }),
            }),
        }),
    };

    let insert_end_branch = CoreExpr::Let {
        name: "dst".to_owned(),
        value: Box::new(prim2(PrimOp::ArrayNew, n1_2, CoreExpr::UnitLit)),
        purity: Purity::MutOrHostEffect,
        body: Box::new(CoreExpr::Let {
            name: "_".to_owned(),
            value: Box::new(CoreExpr::App {
                func: "__mimoid_record_copy".to_owned(),
                args: vec![
                    CoreExpr::Var("rec".to_owned()),
                    CoreExpr::IntLit(0),
                    CoreExpr::Var("dst".to_owned()),
                    CoreExpr::IntLit(0),
                    n2.clone(),
                ],
                is_tail: false,
            }),
            purity: Purity::MutOrHostEffect,
            body: Box::new(CoreExpr::Let {
                name: "_".to_owned(),
                value: Box::new(prim3(
                    PrimOp::ArraySet,
                    CoreExpr::Var("dst".to_owned()),
                    n2.clone(),
                    CoreExpr::Var("label_id".to_owned()),
                )),
                purity: Purity::MutOrHostEffect,
                body: Box::new(CoreExpr::Let {
                    name: "_".to_owned(),
                    value: Box::new(prim3(
                        PrimOp::ArraySet,
                        CoreExpr::Var("dst".to_owned()),
                        prim2(PrimOp::Add, n2, CoreExpr::IntLit(1)),
                        CoreExpr::Var("val".to_owned()),
                    )),
                    purity: Purity::MutOrHostEffect,
                    body: Box::new(CoreExpr::Var("dst".to_owned())),
                }),
            }),
        }),
    };

    let body = CoreExpr::Let {
        name: "n".to_owned(),
        value: Box::new(prim2(
            PrimOp::AShr,
            CoreExpr::Prim {
                op: PrimOp::ArrayLen,
                args: vec![CoreExpr::Var("rec".to_owned())],
            },
            CoreExpr::IntLit(1),
        )),
        purity: Purity::TotalPure,
        body: Box::new(CoreExpr::Let {
            name: "pos".to_owned(),
            value: Box::new(CoreExpr::App {
                func: "__mimoid_record_lower_bound".to_owned(),
                args: vec![
                    CoreExpr::Var("rec".to_owned()),
                    CoreExpr::Var("label_id".to_owned()),
                    CoreExpr::IntLit(0),
                    CoreExpr::Var("n".to_owned()),
                ],
                is_tail: false,
            }),
            purity: Purity::TotalPure,
            body: Box::new(CoreExpr::If {
                cond: Box::new(prim2(
                    PrimOp::Lt,
                    CoreExpr::Var("pos".to_owned()),
                    CoreExpr::Var("n".to_owned()),
                )),
                then_br: Box::new(CoreExpr::If {
                    cond: Box::new(prim2(
                        PrimOp::Eq,
                        prim2(PrimOp::ArrayGet, CoreExpr::Var("rec".to_owned()), pos2),
                        CoreExpr::Var("label_id".to_owned()),
                    )),
                    then_br: Box::new(update_branch),
                    else_br: Box::new(insert_mid_branch),
                }),
                else_br: Box::new(insert_end_branch),
            }),
        }),
    };
    make_record_helper(
        "__mimoid_record_set",
        vec!["rec", "label_id", "val"],
        vec![ValType::HeapPtr, ValType::Scalar, ValType::Unknown],
        ValType::HeapPtr,
        body,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_func(name: &str, params: Vec<&str>, body: CoreExpr) -> CoreFunc {
        let param_types = vec![ValType::Unknown; params.len()];
        CoreFunc {
            name: name.to_owned(),
            is_pub: true,
            params: params.into_iter().map(str::to_owned).collect(),
            param_types,
            ret_type: ValType::Unknown,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: Purity::TotalPure,
            body,
        }
    }

    fn intern_program_funcs(program: &CoreProgram) -> SymTable {
        let mut fn_syms = SymTable::with_capacity(program.funcs.len());
        for f in &program.funcs {
            fn_syms.intern(&f.name);
        }
        fn_syms
    }

    fn compute_fn_closure_targets_exhaustive_ref(
        program: &CoreProgram,
        fn_syms: &SymTable,
    ) -> Vec<BitSet> {
        let n = fn_syms.len();
        let mut env_closures = vec![BitSet::with_bits(n); n];
        let mut flow_closures = vec![BitSet::with_bits(n); n];
        let mut ret_closures = vec![BitSet::with_bits(n); n];
        let mut fn_calls: Vec<Vec<ClosureCallEdge>> = vec![Vec::new(); n];

        for f in &program.funcs {
            let fid = fn_syms.get(&f.name).expect("interned").as_usize();
            let mut var_clo = BTreeMap::new();
            let mut non_callee_vars = BTreeSet::new();
            let mut bare_escaping = BTreeSet::new();
            let mut all_local = BTreeSet::new();
            collect_local_closure_flow(
                &f.body,
                &mut var_clo,
                &mut non_callee_vars,
                &mut bare_escaping,
                &mut all_local,
            );
            let mut escaping = bare_escaping;
            for (v, t) in var_clo {
                if non_callee_vars.contains(&v) {
                    escaping.insert(t);
                }
            }
            for t in &all_local {
                if let Some(tid) = fn_syms.get(t) {
                    env_closures[fid].insert(tid.as_usize());
                }
            }
            for t in &escaping {
                if let Some(tid) = fn_syms.get(t) {
                    flow_closures[fid].insert(tid.as_usize());
                    ret_closures[fid].insert(tid.as_usize());
                }
            }

            let mut edges = Vec::new();
            collect_call_edges_for_closures(&f.body, fn_syms, &mut edges);
            fn_calls[fid] = edges;
        }

        let mut tmp_set = BitSet::with_bits(n);
        loop {
            let mut changed = false;
            for f in &program.funcs {
                let fid = fn_syms.get(&f.name).expect("interned").as_usize();
                let caller_flow_nonempty = !flow_closures[fid].is_empty();
                for edge in &fn_calls[fid] {
                    let cid = edge.cid;
                    for &tid in &edge.direct_clos {
                        changed |= env_closures[cid].insert(tid);
                        changed |= flow_closures[cid].insert(tid);
                    }
                    if edge.has_opaque_arg && caller_flow_nonempty {
                        tmp_set.clear();
                        tmp_set.union_with(&flow_closures[fid]);
                        changed |= env_closures[cid].union_with(&tmp_set);
                        changed |= flow_closures[cid].union_with(&tmp_set);
                    }
                    if !ret_closures[cid].is_empty() {
                        tmp_set.clear();
                        tmp_set.union_with(&ret_closures[cid]);
                        changed |= env_closures[fid].union_with(&tmp_set);
                        changed |= flow_closures[fid].union_with(&tmp_set);
                        if !is_scalar_non_closure_expr(&f.body) {
                            changed |= ret_closures[fid].union_with(&tmp_set);
                        }
                    }
                }
                if !env_closures[fid].is_empty() {
                    let mut t_ret_union = BitSet::with_bits(n);
                    for tid in env_closures[fid].iter() {
                        if !ret_closures[tid].is_empty() {
                            t_ret_union.union_with(&ret_closures[tid]);
                        }
                    }
                    if !t_ret_union.is_empty() {
                        changed |= env_closures[fid].union_with(&t_ret_union);
                        changed |= flow_closures[fid].union_with(&t_ret_union);
                    }
                }
            }
            if !changed {
                break;
            }
        }

        env_closures
    }

    #[test]
    fn adr0111_i1_worklist_matches_exhaustive_closure_targets() {
        // Case 1: Single function creating and invoking a local closure.
        let single_fn_program = CoreProgram {
            funcs: vec![
                make_test_func("clo_leaf", vec!["x"], CoreExpr::Var("x".to_owned())),
                make_test_func(
                    "single",
                    vec!["n"],
                    CoreExpr::Let {
                        name: "c".to_owned(),
                        value: Box::new(CoreExpr::Closure {
                            func: "clo_leaf".to_owned(),
                            captures: vec![CoreExpr::Var("n".to_owned())],
                        }),
                        purity: Purity::TotalPure,
                        body: Box::new(CoreExpr::CallClosure {
                            closure: Box::new(CoreExpr::Var("c".to_owned())),
                            args: vec![CoreExpr::IntLit(1)],
                            is_tail: true,
                        }),
                    },
                ),
            ],
            ctors: BTreeMap::new(),
            host_effects: Vec::new(),
        };

        // Case 2: Mutual recursion A -> B -> C with direct closure args, opaque args,
        // higher-order closure returns, and delayed ret_dependents back-propagation.
        let complex_program = CoreProgram {
            funcs: vec![
                // Closure targets returned or passed around.
                make_test_func("k_inner", vec!["z"], CoreExpr::Var("z".to_owned())),
                make_test_func(
                    "k_outer",
                    vec!["x"],
                    CoreExpr::App {
                        func: "ret_factory".to_owned(),
                        args: vec![CoreExpr::Var("x".to_owned())],
                        is_tail: true,
                    },
                ),
                make_test_func(
                    "ret_factory",
                    vec!["x"],
                    CoreExpr::Closure {
                        func: "k_inner".to_owned(),
                        captures: vec![CoreExpr::Var("x".to_owned())],
                    },
                ),
                // A calls B with a direct closure and an opaque arg; A also invokes local k_outer
                // without escaping so k_outer's future ret_closures must propagate back via ret_dependents.
                make_test_func(
                    "fn_a",
                    vec!["p"],
                    CoreExpr::Let {
                        name: "local_k".to_owned(),
                        value: Box::new(CoreExpr::Closure {
                            func: "k_outer".to_owned(),
                            captures: vec![],
                        }),
                        purity: Purity::TotalPure,
                        body: Box::new(CoreExpr::Let {
                            name: "tmp".to_owned(),
                            value: Box::new(CoreExpr::CallClosure {
                                closure: Box::new(CoreExpr::Var("local_k".to_owned())),
                                args: vec![CoreExpr::Var("p".to_owned())],
                                is_tail: false,
                            }),
                            purity: Purity::TotalPure,
                            body: Box::new(CoreExpr::App {
                                func: "fn_b".to_owned(),
                                args: vec![
                                    CoreExpr::Closure {
                                        func: "k_leaf_arg".to_owned(),
                                        captures: vec![],
                                    },
                                    CoreExpr::Var("tmp".to_owned()),
                                ],
                                is_tail: true,
                            }),
                        }),
                    },
                ),
                // Mutual recursion: fn_b -> fn_c -> fn_a, plus returning fn_c's return value.
                make_test_func(
                    "fn_b",
                    vec!["cb", "arg"],
                    CoreExpr::If {
                        cond: Box::new(CoreExpr::BoolLit(true)),
                        then_br: Box::new(CoreExpr::App {
                            func: "fn_c".to_owned(),
                            args: vec![CoreExpr::Var("cb".to_owned())],
                            is_tail: false,
                        }),
                        else_br: Box::new(CoreExpr::Var("arg".to_owned())),
                    },
                ),
                make_test_func(
                    "fn_c",
                    vec!["x"],
                    CoreExpr::Let {
                        name: "r".to_owned(),
                        value: Box::new(CoreExpr::App {
                            func: "fn_a".to_owned(),
                            args: vec![CoreExpr::Var("x".to_owned())],
                            is_tail: false,
                        }),
                        purity: Purity::TotalPure,
                        body: Box::new(CoreExpr::If {
                            cond: Box::new(CoreExpr::BoolLit(false)),
                            then_br: Box::new(CoreExpr::Var("r".to_owned())),
                            else_br: Box::new(CoreExpr::Closure {
                                func: "k_from_c".to_owned(),
                                captures: vec![],
                            }),
                        }),
                    },
                ),
                // Scalar body function: calls ret_factory, must receive env/flow but NOT propagate ret_closures.
                make_test_func("scalar_caller", vec!["v"], CoreExpr::IntLit(42)),
                make_test_func(
                    "scalar_with_call",
                    vec!["v"],
                    CoreExpr::Prim {
                        op: PrimOp::Add,
                        args: vec![
                            CoreExpr::App {
                                func: "ret_factory".to_owned(),
                                args: vec![CoreExpr::Var("v".to_owned())],
                                is_tail: false,
                            },
                            CoreExpr::IntLit(1),
                        ],
                    },
                ),
                make_test_func("k_leaf_arg", vec!["u"], CoreExpr::Var("u".to_owned())),
                make_test_func("k_from_c", vec!["u"], CoreExpr::Var("u".to_owned())),
            ],
            ctors: BTreeMap::new(),
            host_effects: Vec::new(),
        };

        // Case 3: Self-recursive function with opaque argument and closure return.
        let self_rec_program = CoreProgram {
            funcs: vec![
                make_test_func("k_self", vec!["x"], CoreExpr::Var("x".to_owned())),
                make_test_func(
                    "rec_fn",
                    vec!["n", "f"],
                    CoreExpr::If {
                        cond: Box::new(CoreExpr::Prim {
                            op: PrimOp::Eq,
                            args: vec![CoreExpr::Var("n".to_owned()), CoreExpr::IntLit(0)],
                        }),
                        then_br: Box::new(CoreExpr::Closure {
                            func: "k_self".to_owned(),
                            captures: vec![],
                        }),
                        else_br: Box::new(CoreExpr::App {
                            func: "rec_fn".to_owned(),
                            args: vec![
                                CoreExpr::Prim {
                                    op: PrimOp::Sub,
                                    args: vec![CoreExpr::Var("n".to_owned()), CoreExpr::IntLit(1)],
                                },
                                CoreExpr::Var("f".to_owned()),
                            ],
                            is_tail: true,
                        }),
                    },
                ),
            ],
            ctors: BTreeMap::new(),
            host_effects: Vec::new(),
        };

        for (label, program) in [
            ("single_fn", single_fn_program),
            ("complex_mutual_rec", complex_program),
            ("self_rec", self_rec_program),
        ] {
            let fn_syms = intern_program_funcs(&program);
            let actual = compute_fn_closure_targets(&program, &fn_syms);
            let expected = compute_fn_closure_targets_exhaustive_ref(&program, &fn_syms);
            assert_eq!(
                actual, expected,
                "closure targets mismatch for case {label}"
            );
        }

        // Case 4: Deterministic pseudo-random synthetic CorePrograms covering cycles,
        // direct/opaque args, escaping vs non-escaping closures, and scalar bodies.
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next_u64 = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed
        };
        for trial in 0..32 {
            let num_funcs = 6 + (next_u64() % 10) as usize;
            let mut funcs = Vec::with_capacity(num_funcs);
            for i in 0..num_funcs {
                let mut expr = match next_u64() % 4 {
                    0 => CoreExpr::IntLit(i as i64),
                    1 => CoreExpr::Closure {
                        func: format!("g_{}", next_u64() as usize % num_funcs),
                        captures: vec![CoreExpr::Var("x".to_owned())],
                    },
                    2 => CoreExpr::Var("x".to_owned()),
                    _ => CoreExpr::Let {
                        name: "lc".to_owned(),
                        value: Box::new(CoreExpr::Closure {
                            func: format!("g_{}", next_u64() as usize % num_funcs),
                            captures: vec![],
                        }),
                        purity: Purity::TotalPure,
                        body: Box::new(CoreExpr::CallClosure {
                            closure: Box::new(CoreExpr::Var("lc".to_owned())),
                            args: vec![CoreExpr::IntLit(0)],
                            is_tail: false,
                        }),
                    },
                };
                let num_calls = (next_u64() % 4) as usize;
                for c in 0..num_calls {
                    let callee = format!("g_{}", next_u64() as usize % num_funcs);
                    let arg = match next_u64() % 3 {
                        0 => CoreExpr::IntLit(1),
                        1 => CoreExpr::Closure {
                            func: format!("g_{}", next_u64() as usize % num_funcs),
                            captures: vec![],
                        },
                        _ => CoreExpr::Var("x".to_owned()),
                    };
                    let call_expr = CoreExpr::App {
                        func: callee,
                        args: vec![arg],
                        is_tail: false,
                    };
                    expr = CoreExpr::Let {
                        name: format!("r_{c}"),
                        value: Box::new(call_expr),
                        purity: Purity::TotalPure,
                        body: Box::new(expr),
                    };
                }
                if next_u64() % 5 == 0 {
                    expr = CoreExpr::Prim {
                        op: PrimOp::Add,
                        args: vec![expr, CoreExpr::IntLit(1)],
                    };
                }
                funcs.push(make_test_func(&format!("g_{i}"), vec!["x"], expr));
            }
            let program = CoreProgram {
                funcs,
                ctors: BTreeMap::new(),
                host_effects: Vec::new(),
            };
            let fn_syms = intern_program_funcs(&program);
            let actual = compute_fn_closure_targets(&program, &fn_syms);
            let expected = compute_fn_closure_targets_exhaustive_ref(&program, &fn_syms);
            assert_eq!(
                actual, expected,
                "closure targets mismatch on synthetic trial {trial}"
            );
        }
    }

    #[test]
    fn adr0111_i2_empty_and_large_sparse_programs_terminate_quickly() {
        // Empty program (0 functions).
        let empty_program = CoreProgram {
            funcs: Vec::new(),
            ctors: BTreeMap::new(),
            host_effects: Vec::new(),
        };
        let empty_syms = intern_program_funcs(&empty_program);
        let (empty_actual, empty_pops, empty_merges) =
            compute_fn_closure_targets_with_metrics(&empty_program, &empty_syms);
        assert!(empty_actual.is_empty());
        assert_eq!(empty_pops, 0);
        assert_eq!(empty_merges, 0);

        // Program with calls but no closures (all ret_closures empty).
        let no_closure_program = CoreProgram {
            funcs: (0..64)
                .map(|i| {
                    let body = if i + 1 < 64 {
                        CoreExpr::App {
                            func: format!("f_{}", i + 1),
                            args: vec![CoreExpr::IntLit(i as i64)],
                            is_tail: true,
                        }
                    } else {
                        CoreExpr::IntLit(0)
                    };
                    make_test_func(&format!("f_{i}"), vec!["x"], body)
                })
                .collect(),
            ctors: BTreeMap::new(),
            host_effects: Vec::new(),
        };
        let no_clo_syms = intern_program_funcs(&no_closure_program);
        let (no_clo_actual, no_clo_pops, no_clo_merges) =
            compute_fn_closure_targets_with_metrics(&no_closure_program, &no_clo_syms);
        let no_clo_expected =
            compute_fn_closure_targets_exhaustive_ref(&no_closure_program, &no_clo_syms);
        assert_eq!(no_clo_actual, no_clo_expected);
        assert!(no_clo_actual.iter().all(|bs| bs.is_empty()));
        assert!(no_clo_pops <= no_closure_program.funcs.len());
        assert_eq!(no_clo_merges, 0);

        // Large sparse program (>= 1,200 functions, few closure/effect functions).
        let mut sparse_funcs = Vec::with_capacity(1205);
        for i in 0..1200 {
            let body = if i % 10 == 0 && i + 1 < 1200 {
                CoreExpr::App {
                    func: format!("plain_{}", i + 1),
                    args: vec![CoreExpr::IntLit(i as i64)],
                    is_tail: true,
                }
            } else {
                CoreExpr::IntLit(i as i64)
            };
            sparse_funcs.push(make_test_func(&format!("plain_{i}"), vec!["x"], body));
        }
        sparse_funcs.push(make_test_func(
            "eff_clo",
            vec!["x"],
            CoreExpr::Perform {
                eff: Some("State".to_owned()),
                op: "get".to_owned(),
                args: vec![CoreExpr::Var("x".to_owned())],
            },
        ));
        sparse_funcs.push(make_test_func(
            "eff_maker",
            vec!["x"],
            CoreExpr::Closure {
                func: "eff_clo".to_owned(),
                captures: vec![CoreExpr::Var("x".to_owned())],
            },
        ));
        sparse_funcs.push(make_test_func(
            "eff_mid",
            vec!["x"],
            CoreExpr::App {
                func: "eff_maker".to_owned(),
                args: vec![CoreExpr::Var("x".to_owned())],
                is_tail: false,
            },
        ));
        sparse_funcs.push(make_test_func(
            "eff_top",
            vec!["x"],
            CoreExpr::App {
                func: "eff_mid".to_owned(),
                args: vec![CoreExpr::Var("x".to_owned())],
                is_tail: true,
            },
        ));

        let sparse_program = CoreProgram {
            funcs: sparse_funcs,
            ctors: BTreeMap::new(),
            host_effects: Vec::new(),
        };
        let sparse_syms = intern_program_funcs(&sparse_program);
        let (sparse_actual, sparse_pops, _sparse_merges) =
            compute_fn_closure_targets_with_metrics(&sparse_program, &sparse_syms);
        let sparse_expected =
            compute_fn_closure_targets_exhaustive_ref(&sparse_program, &sparse_syms);
        assert_eq!(sparse_actual, sparse_expected);
        // Only the 120 plain callers + 4 effect functions should ever enter the worklist.
        assert!(
            sparse_pops <= 200,
            "expected sparse worklist pops <= 200, got {sparse_pops}"
        );
    }

    #[test]
    fn adr0124_mcore_inline_hint_and_closure_saturation() {
        // Build a > 32 node function with InlineHint::Always
        let mut big_body = CoreExpr::Var("x".to_owned());
        for i in 1..=20 {
            big_body = CoreExpr::Prim {
                op: PrimOp::Add,
                args: vec![big_body, CoreExpr::IntLit(i)],
            };
        }
        assert!(expr_node_count(&big_body) > 32);

        let mut big_fn = make_test_func("big_always", vec!["x", "y"], big_body);
        big_fn.inline_hint = InlineHint::Always;

        let mut never_fn = make_test_func("small_never", vec!["x"], CoreExpr::Var("x".to_owned()));
        never_fn.inline_hint = InlineHint::Never;

        let caller = make_test_func(
            "caller",
            vec!["a"],
            CoreExpr::Prim {
                op: PrimOp::Add,
                args: vec![
                    CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Closure {
                            func: "big_always".to_owned(),
                            captures: vec![CoreExpr::Var("a".to_owned())],
                        }),
                        args: vec![CoreExpr::IntLit(1)],
                        is_tail: false,
                    },
                    CoreExpr::App {
                        func: "small_never".to_owned(),
                        args: vec![CoreExpr::Var("a".to_owned())],
                        is_tail: false,
                    },
                ],
            },
        );

        let mut prog = CoreProgram {
            funcs: vec![big_fn, never_fn, caller],
            ctors: BTreeMap::new(),
            host_effects: Vec::new(),
        };
        let mut fresh = 0usize;
        let mut stats = OptimizationStats::default();
        assert!(inline_small_funcs(&mut prog, &mut fresh, &mut stats));
        assert_eq!(stats.inlined_calls, 1);

        let caller_body = &prog.funcs[2].body;
        assert!(!occurs_in_expr("big_always", caller_body));
        assert!(matches!(
            caller_body,
            CoreExpr::Prim { args, .. }
                if matches!(&args[1], CoreExpr::App { func, .. } if func == "small_never")
        ));
    }

    #[test]
    fn adr0148_i2_simplify_ctx_changed_matches_structural_diff() {
        let func_arities = SymMap::new();
        let params = vec!["x".to_owned()];

        let unchanged = CoreExpr::Prim {
            op: PrimOp::Add,
            args: vec![CoreExpr::Var("x".to_owned()), CoreExpr::IntLit(1)],
        };
        let mut fresh = 0usize;
        let mut stats = OptimizationStats::default();
        let mut ctx = SimplifyCtx::new(&mut fresh, &mut stats);
        let mut scope = SimplifyScope::new(&params, &func_arities, &mut ctx.vars);
        let out = simplify_core(unchanged.clone(), &mut scope, &mut ctx);
        assert_eq!(out, unchanged);
        assert!(
            !ctx.changed,
            "unchanged expr must keep ctx.changed == false"
        );

        let with_dead_thunk = CoreExpr::LetThunk {
            name: "dead".to_owned(),
            cycle_mode: CycleMode::Blackhole,
            value: Box::new(CoreExpr::IntLit(99)),
            body: Box::new(unchanged.clone()),
        };
        let mut ctx2 = SimplifyCtx::new(&mut fresh, &mut stats);
        let mut scope2 = SimplifyScope::new(&params, &func_arities, &mut ctx2.vars);
        let out2 = simplify_core(with_dead_thunk.clone(), &mut scope2, &mut ctx2);
        assert_ne!(out2, with_dead_thunk);
        assert_eq!(out2, unchanged);
        assert!(ctx2.changed, "dead LetThunk removal must set ctx.changed");

        let with_force_prim = CoreExpr::Force(Box::new(unchanged.clone()));
        let mut ctx3 = SimplifyCtx::new(&mut fresh, &mut stats);
        let mut scope3 = SimplifyScope::new(&params, &func_arities, &mut ctx3.vars);
        let out3 = simplify_core(with_force_prim.clone(), &mut scope3, &mut ctx3);
        assert_ne!(out3, with_force_prim);
        assert!(ctx3.changed, "Force(Prim) fold must set ctx.changed");
    }

    #[test]
    fn adr0148_i4_unforce_var_all_shadow_constructs() {
        let fx = || CoreExpr::Force(Box::new(CoreExpr::Var("x".to_owned())));
        // Let
        let e_let = CoreExpr::Let {
            name: "x".to_owned(),
            value: Box::new(fx()),
            body: Box::new(fx()),
            purity: Purity::TotalPure,
        };
        let r_let = unforce_var("x", e_let);
        assert!(matches!(
            r_let,
            CoreExpr::Let { value, body, .. }
                if *value == CoreExpr::Var("x".to_owned()) && *body == fx()
        ));
        // LetRec
        let e_rec = CoreExpr::LetRec {
            bindings: vec![CoreRecBinding {
                name: "x".to_owned(),
                cycle_mode: CycleMode::Blackhole,
                value: fx(),
            }],
            body: Box::new(fx()),
        };
        let r_rec = unforce_var("x", e_rec);
        assert!(matches!(
            r_rec,
            CoreExpr::LetRec { bindings, body }
                if bindings[0].value == fx() && *body == fx()
        ));
        // Join
        let e_join = CoreExpr::Join {
            name: "j".to_owned(),
            params: vec!["x".to_owned()],
            body: Box::new(fx()),
            cont: Box::new(fx()),
        };
        let r_join = unforce_var("x", e_join);
        assert!(matches!(
            r_join,
            CoreExpr::Join { body, cont, .. }
                if *body == fx() && *cont == CoreExpr::Var("x".to_owned())
        ));
        // Case
        let e_case = CoreExpr::Case {
            scrutinee: Box::new(fx()),
            alts: vec![CoreAlt {
                tag: 0,
                ctor_name: "C".to_owned(),
                bindings: vec!["x".to_owned()],
                body: fx(),
            }],
            default: Some(Box::new(fx())),
        };
        let r_case = unforce_var("x", e_case);
        assert!(matches!(
            r_case,
            CoreExpr::Case { scrutinee, alts, default }
                if *scrutinee == CoreExpr::Var("x".to_owned())
                    && alts[0].body == fx()
                    && default.as_deref() == Some(&CoreExpr::Var("x".to_owned()))
        ));
        // Closure captures are outer-scope references and MUST be rewritten.
        let e_clo = CoreExpr::Closure {
            func: "f".to_owned(),
            captures: vec![fx()],
        };
        let r_clo = unforce_var("x", e_clo);
        assert!(matches!(
            r_clo,
            CoreExpr::Closure { captures, .. } if captures[0] == CoreExpr::Var("x".to_owned())
        ));
    }
}
