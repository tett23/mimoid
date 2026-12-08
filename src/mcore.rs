use crate::builtins::{CtorInfo, ValType};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[cfg(feature = "emet-frontend")]
pub use super::emet::elaborate_and_optimize;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    pub constraints: Vec<String>,
    pub assumes: Vec<ConstraintPred>,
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
}

#[derive(Debug, Clone)]
pub struct CoreProgram {
    pub funcs: Vec<CoreFunc>,
    pub ctors: BTreeMap<String, CtorInfo>,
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
    mut program: CoreProgram,
    optimize: bool,
) -> (CoreProgram, OptimizationStats) {
    let mut fresh = 0usize;
    let mut stats = OptimizationStats::default();
    if optimize {
        run_phase1_passes(&mut program, &mut fresh, &mut stats);
    }
    rewrite_non_tail_recursion(&mut program, &mut fresh, &mut stats);
    (program, stats)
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
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            count_resumes(value) + count_resumes(body)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. } => args.iter().map(count_resumes).sum(),
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => count_resumes(cond) + count_resumes(then_br) + count_resumes(else_br),
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            count_resumes(scrutinee)
                + alts.iter().map(|a| count_resumes(&a.body)).sum::<usize>()
                + default.as_ref().map_or(0, |d| count_resumes(d))
        }
        _ => 0,
    }
}

pub fn infer_expr_purity(expr: &CoreExpr) -> Purity {
    infer_expr_purity_with_funcs(expr, &BTreeMap::new(), &BTreeSet::new())
}

fn infer_expr_purity_with_funcs(
    expr: &CoreExpr,
    func_purities: &BTreeMap<String, Purity>,
    non_rec_funcs: &BTreeSet<String>,
) -> Purity {
    match expr {
        CoreExpr::Var(_)
        | CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased
        | CoreExpr::Closure { .. } => Purity::TotalPure,
        CoreExpr::Prim { op, args } => {
            let mut p = if matches!(op, PrimOp::Div | PrimOp::Mod) {
                Purity::PartialPure
            } else {
                Purity::TotalPure
            };
            for a in args {
                p = p.max(infer_expr_purity_with_funcs(
                    a,
                    func_purities,
                    non_rec_funcs,
                ));
            }
            p
        }
        CoreExpr::Let { value, body, .. } => {
            infer_expr_purity_with_funcs(value, func_purities, non_rec_funcs).max(
                infer_expr_purity_with_funcs(body, func_purities, non_rec_funcs),
            )
        }
        CoreExpr::LetThunk { value, body, .. } => Purity::PartialPure
            .max(infer_expr_purity_with_funcs(
                value,
                func_purities,
                non_rec_funcs,
            ))
            .max(infer_expr_purity_with_funcs(
                body,
                func_purities,
                non_rec_funcs,
            )),
        CoreExpr::Force(e) | CoreExpr::Resume(e) => {
            infer_expr_purity_with_funcs(e, func_purities, non_rec_funcs)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => infer_expr_purity_with_funcs(cond, func_purities, non_rec_funcs)
            .max(infer_expr_purity_with_funcs(
                then_br,
                func_purities,
                non_rec_funcs,
            ))
            .max(infer_expr_purity_with_funcs(
                else_br,
                func_purities,
                non_rec_funcs,
            )),
        CoreExpr::MakeCon { fields, .. } | CoreExpr::BuiltinCall { args: fields, .. } => {
            fields.iter().fold(Purity::TotalPure, |acc, f| {
                acc.max(infer_expr_purity_with_funcs(
                    f,
                    func_purities,
                    non_rec_funcs,
                ))
            })
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let mut p = infer_expr_purity_with_funcs(scrutinee, func_purities, non_rec_funcs);
            for a in alts {
                p = p.max(infer_expr_purity_with_funcs(
                    &a.body,
                    func_purities,
                    non_rec_funcs,
                ));
            }
            if let Some(d) = default {
                p = p.max(infer_expr_purity_with_funcs(
                    d,
                    func_purities,
                    non_rec_funcs,
                ));
            }
            p
        }
        CoreExpr::App { func, args, .. } => {
            let mut p = args.iter().fold(Purity::TotalPure, |acc, a| {
                acc.max(infer_expr_purity_with_funcs(
                    a,
                    func_purities,
                    non_rec_funcs,
                ))
            });
            let callee_p = if non_rec_funcs.contains(func)
                && func_purities.get(func) == Some(&Purity::TotalPure)
            {
                Purity::TotalPure
            } else {
                Purity::PartialPure.max(
                    func_purities
                        .get(func)
                        .copied()
                        .unwrap_or(Purity::PartialPure),
                )
            };
            p = p.max(callee_p);
            p
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            let mut p = Purity::PartialPure.max(infer_expr_purity_with_funcs(
                closure,
                func_purities,
                non_rec_funcs,
            ));
            for a in args {
                p = p.max(infer_expr_purity_with_funcs(
                    a,
                    func_purities,
                    non_rec_funcs,
                ));
            }
            p
        }
        CoreExpr::Perform { .. } => Purity::MutOrHostEffect,
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut p = infer_expr_purity_with_funcs(body, func_purities, non_rec_funcs);
            for h in handlers {
                p = p.max(infer_expr_purity_with_funcs(
                    &h.body,
                    func_purities,
                    non_rec_funcs,
                ));
            }
            if let Some((_, r)) = ret {
                p = p.max(infer_expr_purity_with_funcs(
                    r,
                    func_purities,
                    non_rec_funcs,
                ));
            }
            p
        }
        CoreExpr::Join { body, cont, .. } => {
            infer_expr_purity_with_funcs(body, func_purities, non_rec_funcs).max(
                infer_expr_purity_with_funcs(cont, func_purities, non_rec_funcs),
            )
        }
        CoreExpr::Jump { args, .. } => args.iter().fold(Purity::TotalPure, |acc, a| {
            acc.max(infer_expr_purity_with_funcs(
                a,
                func_purities,
                non_rec_funcs,
            ))
        }),
        CoreExpr::Assume { body, .. } => {
            infer_expr_purity_with_funcs(body, func_purities, non_rec_funcs)
        }
    }
}

fn propagate_interprocedural_purity(program: &mut CoreProgram) {
    let mut adj: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for f in &program.funcs {
        let mut calls = BTreeSet::new();
        collect_app_targets(&f.body, &mut calls);
        adj.insert(f.name.clone(), calls);
    }

    let non_rec_funcs: BTreeSet<String> = program
        .funcs
        .iter()
        .filter(|f| !is_recursive_in_graph(&f.name, &adj))
        .map(|f| f.name.clone())
        .collect();

    let mut purities: BTreeMap<String, Purity> = program
        .funcs
        .iter()
        .map(|f| (f.name.clone(), infer_expr_purity(&f.body)))
        .collect();

    loop {
        let mut changed = false;
        for f in &program.funcs {
            let next_p = infer_expr_purity_with_funcs(&f.body, &purities, &non_rec_funcs);
            if purities.get(&f.name).copied() != Some(next_p) {
                purities.insert(f.name.clone(), next_p);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    for f in &mut program.funcs {
        if let Some(&p) = purities.get(&f.name) {
            f.purity = p;
        }
    }
}

fn run_phase1_passes(program: &mut CoreProgram, fresh: &mut usize, stats: &mut OptimizationStats) {
    specialize_typeclasses(program, stats);
    lower_algebraic_effects(program, fresh, stats);

    for func in &mut program.funcs {
        func.body =
            sink_conditional_thunks(std::mem::replace(&mut func.body, CoreExpr::UnitLit), stats);
        func.body = strictify_thunks(std::mem::replace(&mut func.body, CoreExpr::UnitLit), stats);
    }

    let mut erased_map: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for func in &mut program.funcs {
        let mut known = BTreeMap::new();
        func.body = simplify_core(
            std::mem::replace(&mut func.body, CoreExpr::UnitLit),
            &mut known,
            stats,
        );
        erase_unused_dependent_params(func, stats);
        if !func.erased_params.is_empty() {
            erased_map.insert(func.name.clone(), func.erased_params.clone());
        }
        func.purity = infer_expr_purity(&func.body);
    }
    if !erased_map.is_empty() {
        for func in &mut program.funcs {
            if let Some(erased) = erased_map.get(&func.name) {
                let mut new_params = Vec::new();
                let mut new_param_types = Vec::new();
                for (i, p) in func.params.iter().enumerate() {
                    if !erased.contains(&i) {
                        new_params.push(p.clone());
                        new_param_types
                            .push(func.param_types.get(i).copied().unwrap_or(ValType::Unknown));
                    }
                }
                func.params = new_params;
                func.param_types = new_param_types;
            }
            func.body = strip_erased_call_args(
                std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                &erased_map,
            );
        }
    }

    for _ in 0..2 {
        if !inline_small_funcs(program, fresh, stats) {
            break;
        }
        for func in &mut program.funcs {
            let mut known = BTreeMap::new();
            func.body = simplify_core(
                std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                &mut known,
                stats,
            );
            func.purity = infer_expr_purity(&func.body);
        }
    }

    propagate_interprocedural_purity(program);
}

fn strip_erased_call_args(
    expr: CoreExpr,
    erased_map: &BTreeMap<String, BTreeSet<usize>>,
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
        func.body = rewrite_constrained_calls(func.body.clone(), &constrained_names);
        func.body = rewrite_method_calls(func.body.clone(), &instance_methods);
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

fn lower_algebraic_effects(
    program: &mut CoreProgram,
    fresh: &mut usize,
    stats: &mut OptimizationStats,
) {
    let mut lifted_conts = Vec::new();
    for func in &mut program.funcs {
        func.body = lower_handles_in_expr(
            std::mem::replace(&mut func.body, CoreExpr::UnitLit),
            fresh,
            &mut lifted_conts,
            stats,
        );
    }
    program.funcs.extend(lifted_conts);
}

fn lower_handles_in_expr(
    expr: CoreExpr,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
    stats: &mut OptimizationStats,
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            if handlers
                .iter()
                .all(|h| h.kind == HandlerKind::TailResumptive)
            {
                stats.tail_resumptive_handlers += 1;
                let mut res = inline_tail_resumptive(*body, &handlers);
                if let Some((rvar, rbody)) = ret {
                    res = CoreExpr::Let {
                        name: rvar,
                        value: Box::new(res),
                        body: rbody,
                        purity: Purity::TotalPure,
                    };
                }
                res
            } else {
                stats.general_cont_handlers += 1;
                lower_general_handle(*body, &handlers, ret, fresh, lifted)
            }
        }
        other => other,
    })
}

fn inline_tail_resumptive(expr: CoreExpr, handlers: &[CoreHandler]) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::Perform { op, args, .. } => {
            if let Some(h) = handlers.iter().find(|h| h.op == op)
                && let CoreExpr::Resume(val) = &h.body
            {
                let mut out = (**val).clone();
                for (p, a) in h.params.iter().zip(args).rev() {
                    out = CoreExpr::Let {
                        name: p.clone(),
                        value: Box::new(a),
                        body: Box::new(out),
                        purity: Purity::TotalPure,
                    };
                }
                return out;
            }
            CoreExpr::Perform {
                eff: None,
                op,
                args,
            }
        }
        other => other,
    })
}

fn lower_general_handle(
    body: CoreExpr,
    handlers: &[CoreHandler],
    ret: Option<(String, Box<CoreExpr>)>,
    fresh: &mut usize,
    lifted: &mut Vec<CoreFunc>,
) -> CoreExpr {
    let id = *fresh;
    *fresh += 1;
    let k_param = format!("_karg_{id}");
    let Some((op, args, cont_body)) = split_first_perform(&body, &k_param) else {
        return match ret {
            Some((rvar, rbody)) => CoreExpr::Let {
                name: rvar,
                value: Box::new(body),
                body: rbody,
                purity: Purity::TotalPure,
            },
            None => body,
        };
    };

    let cont_final = match ret {
        Some((rvar, rbody)) => CoreExpr::Let {
            name: rvar,
            value: Box::new(cont_body),
            body: rbody,
            purity: Purity::TotalPure,
        },
        None => cont_body,
    };

    let mut free_vars = BTreeSet::new();
    collect_free_vars(&cont_final, &mut free_vars);
    free_vars.remove(&k_param);
    let captures: Vec<String> = free_vars.into_iter().collect();

    let cont_fn_name = format!("_kcont_{id}");
    let mut cont_params = captures.clone();
    cont_params.push(k_param);
    let cont_param_types = vec![ValType::Unknown; cont_params.len()];
    lifted.push(CoreFunc {
        name: cont_fn_name.clone(),
        is_pub: false,
        params: cont_params,
        param_types: cont_param_types,
        ret_type: ValType::Unknown,
        erased_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        purity: infer_expr_purity(&cont_final),
        body: cont_final,
    });

    if let Some(h) = handlers.iter().find(|h| h.op == op) {
        let cap_exprs: Vec<CoreExpr> = captures.into_iter().map(CoreExpr::Var).collect();
        let mut h_body = replace_resume_with_cont(h.body.clone(), &cont_fn_name, &cap_exprs);
        for (p, a) in h.params.iter().zip(args).rev() {
            h_body = CoreExpr::Let {
                name: p.clone(),
                value: Box::new(a),
                body: Box::new(h_body),
                purity: Purity::TotalPure,
            };
        }
        h_body
    } else {
        CoreExpr::Perform {
            eff: None,
            op,
            args,
        }
    }
}

fn split_first_perform(
    expr: &CoreExpr,
    hole_var: &str,
) -> Option<(String, Vec<CoreExpr>, CoreExpr)> {
    match expr {
        CoreExpr::Perform { op, args, .. } => {
            Some((op.clone(), args.clone(), CoreExpr::Var(hole_var.to_owned())))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            if let Some((op, args, new_cond)) = split_first_perform(cond, hole_var) {
                return Some((
                    op,
                    args,
                    CoreExpr::If {
                        cond: Box::new(new_cond),
                        then_br: then_br.clone(),
                        else_br: else_br.clone(),
                    },
                ));
            }
            None
        }
        CoreExpr::Prim { op, args } => {
            for (idx, a) in args.iter().enumerate() {
                if let Some((pop, pargs, new_a)) = split_first_perform(a, hole_var) {
                    let mut new_args = args.clone();
                    new_args[idx] = new_a;
                    return Some((
                        pop,
                        pargs,
                        CoreExpr::Prim {
                            op: *op,
                            args: new_args,
                        },
                    ));
                }
            }
            None
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            if let Some((op, args, new_val)) = split_first_perform(value, hole_var) {
                return Some((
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
            None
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
        CoreExpr::Prim { args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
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
        CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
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
        CoreExpr::Prim { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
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
        | CoreExpr::UnitLit
        | CoreExpr::Erased => {}
    }
}

fn expr_node_count(expr: &CoreExpr) -> usize {
    match expr {
        CoreExpr::Var(_)
        | CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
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
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. }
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
    }
}

fn has_control_ops(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::Perform { .. }
        | CoreExpr::Handle { .. }
        | CoreExpr::Resume(_)
        | CoreExpr::Join { .. }
        | CoreExpr::Jump { .. } => true,
        CoreExpr::Force(e) | CoreExpr::Assume { body: e, .. } => has_control_ops(e),
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            has_control_ops(value) || has_control_ops(body)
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

fn is_recursive_in_graph(start: &str, adj: &BTreeMap<String, BTreeSet<String>>) -> bool {
    let mut visited = BTreeSet::new();
    let mut stack: Vec<String> = adj
        .get(start)
        .map(|s| s.iter().cloned().collect())
        .unwrap_or_default();
    while let Some(cur) = stack.pop() {
        if cur == start {
            return true;
        }
        if visited.insert(cur.clone())
            && let Some(nexts) = adj.get(&cur)
        {
            for n in nexts {
                stack.push(n.clone());
            }
        }
    }
    false
}

pub fn inline_small_funcs(
    program: &mut CoreProgram,
    fresh: &mut usize,
    stats: &mut OptimizationStats,
) -> bool {
    let mut adj: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for f in &program.funcs {
        let mut calls = BTreeSet::new();
        collect_app_targets(&f.body, &mut calls);
        adj.insert(f.name.clone(), calls);
    }

    let mut non_rec_candidates: BTreeMap<String, (Vec<String>, CoreExpr)> = BTreeMap::new();
    for f in &program.funcs {
        if f.name == "main" || f.params.is_empty() || is_recursive_in_graph(&f.name, &adj) {
            continue;
        }
        if f.purity <= Purity::PartialPure
            && expr_node_count(&f.body) <= 32
            && !has_control_ops(&f.body)
        {
            non_rec_candidates.insert(f.name.clone(), (f.params.clone(), f.body.clone()));
        }
    }
    if non_rec_candidates.is_empty() {
        return false;
    }

    let mut changed = false;
    for f in &mut program.funcs {
        let new_body = rewrite_bottom_up(
            std::mem::replace(&mut f.body, CoreExpr::UnitLit),
            &mut |e| match e {
                CoreExpr::App {
                    func,
                    args,
                    is_tail,
                } if func != f.name
                    && non_rec_candidates
                        .get(&func)
                        .is_some_and(|(ps, _)| ps.len() == args.len()) =>
                {
                    let (ps, tmpl) = non_rec_candidates[&func].clone();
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
                    changed = true;
                    inlined
                }
                other => other,
            },
        );
        f.body = new_body;
    }
    changed
}

fn occurs_in_expr(target: &str, expr: &CoreExpr) -> bool {
    let mut fv = BTreeSet::new();
    collect_free_vars(expr, &mut fv);
    fv.contains(target)
}

pub fn sink_conditional_thunks(expr: CoreExpr, stats: &mut OptimizationStats) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => sink_single_thunk(name, cycle_mode, *value, *body, stats).0,
        other => other,
    })
}

fn sink_single_thunk(
    name: String,
    cycle_mode: CycleMode,
    value: CoreExpr,
    body: CoreExpr,
    stats: &mut OptimizationStats,
) -> (CoreExpr, bool) {
    let mut fv = BTreeSet::new();
    collect_free_vars(&value, &mut fv);
    if fv.contains(&name) || infer_expr_purity(&value) > Purity::PartialPure {
        return (
            CoreExpr::LetThunk {
                name,
                cycle_mode,
                value: Box::new(value),
                body: Box::new(body),
            },
            false,
        );
    }
    match body {
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let in_c = occurs_in_expr(&name, &cond);
            let in_t = occurs_in_expr(&name, &then_br);
            let in_e = occurs_in_expr(&name, &else_br);
            if !in_c && in_t && !in_e {
                stats.thunks_sunk += 1;
                let (new_then, _) = sink_single_thunk(name, cycle_mode, value, *then_br, stats);
                return (
                    CoreExpr::If {
                        cond,
                        then_br: Box::new(new_then),
                        else_br,
                    },
                    true,
                );
            }
            if !in_c && !in_t && in_e {
                stats.thunks_sunk += 1;
                let (new_else, _) = sink_single_thunk(name, cycle_mode, value, *else_br, stats);
                return (
                    CoreExpr::If {
                        cond,
                        then_br,
                        else_br: Box::new(new_else),
                    },
                    true,
                );
            }
            if !in_c && !in_t && !in_e {
                return (
                    CoreExpr::If {
                        cond,
                        then_br,
                        else_br,
                    },
                    true,
                );
            }
            (
                CoreExpr::LetThunk {
                    name,
                    cycle_mode,
                    value: Box::new(value),
                    body: Box::new(CoreExpr::If {
                        cond,
                        then_br,
                        else_br,
                    }),
                },
                false,
            )
        }
        CoreExpr::Case {
            scrutinee,
            mut alts,
            mut default,
        } => {
            if !occurs_in_expr(&name, &scrutinee) {
                let alt_uses: Vec<bool> = alts
                    .iter()
                    .map(|a| !a.bindings.contains(&name) && occurs_in_expr(&name, &a.body))
                    .collect();
                let def_uses = default.as_deref().is_some_and(|d| occurs_in_expr(&name, d));
                let use_count = alt_uses.iter().filter(|&&u| u).count() + usize::from(def_uses);
                if use_count == 0 {
                    return (
                        CoreExpr::Case {
                            scrutinee,
                            alts,
                            default,
                        },
                        true,
                    );
                }
                if use_count == 1 {
                    if def_uses {
                        if let Some(d) = default.take() {
                            stats.thunks_sunk += 1;
                            let (new_d, _) = sink_single_thunk(name, cycle_mode, value, *d, stats);
                            return (
                                CoreExpr::Case {
                                    scrutinee,
                                    alts,
                                    default: Some(Box::new(new_d)),
                                },
                                true,
                            );
                        }
                    } else if let Some(idx) = alt_uses.iter().position(|&u| u) {
                        let conflicts = alts[idx]
                            .bindings
                            .iter()
                            .any(|b| b == &name || fv.contains(b));
                        if !conflicts {
                            stats.thunks_sunk += 1;
                            let old_body =
                                std::mem::replace(&mut alts[idx].body, CoreExpr::UnitLit);
                            let (new_body, _) =
                                sink_single_thunk(name, cycle_mode, value, old_body, stats);
                            alts[idx].body = new_body;
                            return (
                                CoreExpr::Case {
                                    scrutinee,
                                    alts,
                                    default,
                                },
                                true,
                            );
                        }
                    }
                }
            }
            (
                CoreExpr::LetThunk {
                    name,
                    cycle_mode,
                    value: Box::new(value),
                    body: Box::new(CoreExpr::Case {
                        scrutinee,
                        alts,
                        default,
                    }),
                },
                false,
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
                && !occurs_in_expr(&name, &bv)
                && !fv.contains(&b)
            {
                let (new_inner, did_sink) =
                    sink_single_thunk(name.clone(), cycle_mode, value.clone(), *inner, stats);
                if did_sink {
                    return (
                        CoreExpr::Let {
                            name: b,
                            value: bv,
                            body: Box::new(new_inner),
                            purity,
                        },
                        true,
                    );
                }
                let orig_inner = match new_inner {
                    CoreExpr::LetThunk { body, .. } => body,
                    other => Box::new(other),
                };
                return (
                    CoreExpr::LetThunk {
                        name,
                        cycle_mode,
                        value: Box::new(value),
                        body: Box::new(CoreExpr::Let {
                            name: b,
                            value: bv,
                            body: orig_inner,
                            purity,
                        }),
                    },
                    false,
                );
            }
            (
                CoreExpr::LetThunk {
                    name,
                    cycle_mode,
                    value: Box::new(value),
                    body: Box::new(CoreExpr::Let {
                        name: b,
                        value: bv,
                        body: inner,
                        purity,
                    }),
                },
                false,
            )
        }
        other => (
            CoreExpr::LetThunk {
                name,
                cycle_mode,
                value: Box::new(value),
                body: Box::new(other),
            },
            false,
        ),
    }
}

pub fn strictify_thunks(expr: CoreExpr, stats: &mut OptimizationStats) -> CoreExpr {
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
            if !fv.contains(&name) && val_purity <= Purity::PartialPure {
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
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::Force(inner) => match *inner {
            CoreExpr::Var(ref n) if n == target => CoreExpr::Var(n.clone()),
            other => CoreExpr::Force(Box::new(other)),
        },
        other => other,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IntFact {
    gt_zero: bool,
    ge_zero: bool,
    ne_zero: bool,
    const_val: Option<i64>,
}

fn simplify_core(
    expr: CoreExpr,
    facts: &mut BTreeMap<String, IntFact>,
    stats: &mut OptimizationStats,
) -> CoreExpr {
    match expr {
        CoreExpr::Assume { pred, body } => {
            match &pred {
                ConstraintPred::GtZero(v) => {
                    facts.insert(
                        v.clone(),
                        IntFact {
                            gt_zero: true,
                            ge_zero: true,
                            ne_zero: true,
                            const_val: None,
                        },
                    );
                }
                ConstraintPred::GeZero(v) => {
                    facts.insert(
                        v.clone(),
                        IntFact {
                            gt_zero: false,
                            ge_zero: true,
                            ne_zero: false,
                            const_val: None,
                        },
                    );
                }
                ConstraintPred::NeZero(v) => {
                    facts.insert(
                        v.clone(),
                        IntFact {
                            gt_zero: false,
                            ge_zero: false,
                            ne_zero: true,
                            const_val: None,
                        },
                    );
                }
            }
            simplify_core(*body, facts, stats)
        }
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            let val = simplify_core(*value, facts, stats);
            if let CoreExpr::IntLit(c) = val {
                facts.insert(
                    name.clone(),
                    IntFact {
                        gt_zero: c > 0,
                        ge_zero: c >= 0,
                        ne_zero: c != 0,
                        const_val: Some(c),
                    },
                );
            }
            let body = simplify_core(*body, facts, stats);
            CoreExpr::Let {
                name,
                value: Box::new(val),
                body: Box::new(body),
                purity,
            }
        }
        CoreExpr::Prim { op, args } => {
            let sargs: Vec<CoreExpr> = args
                .into_iter()
                .map(|a| simplify_core(a, facts, stats))
                .collect();
            if op == PrimOp::Gt
                && sargs.len() == 2
                && let (CoreExpr::Var(v), CoreExpr::IntLit(0)) = (&sargs[0], &sargs[1])
                && facts.get(v).is_some_and(|f| f.gt_zero)
            {
                return CoreExpr::BoolLit(true);
            }
            if op == PrimOp::Ge
                && sargs.len() == 2
                && let (CoreExpr::Var(v), CoreExpr::IntLit(0)) = (&sargs[0], &sargs[1])
                && facts.get(v).is_some_and(|f| f.ge_zero)
            {
                return CoreExpr::BoolLit(true);
            }
            if sargs.len() == 2
                && let (CoreExpr::IntLit(l), CoreExpr::IntLit(r)) = (&sargs[0], &sargs[1])
            {
                return match op {
                    PrimOp::Add => CoreExpr::IntLit(l.wrapping_add(*r)),
                    PrimOp::Sub => CoreExpr::IntLit(l.wrapping_sub(*r)),
                    PrimOp::Mul => CoreExpr::IntLit(l.wrapping_mul(*r)),
                    PrimOp::Eq => CoreExpr::BoolLit(l == r),
                    PrimOp::Ne => CoreExpr::BoolLit(l != r),
                    PrimOp::Lt => CoreExpr::BoolLit(l < r),
                    PrimOp::Le => CoreExpr::BoolLit(l <= r),
                    PrimOp::Gt => CoreExpr::BoolLit(l > r),
                    PrimOp::Ge => CoreExpr::BoolLit(l >= r),
                    _ => CoreExpr::Prim { op, args: sargs },
                };
            }
            CoreExpr::Prim { op, args: sargs }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            let scond = simplify_core(*cond, facts, stats);
            match scond {
                CoreExpr::BoolLit(true) => {
                    stats.branches_eliminated += 1;
                    simplify_core(*then_br, facts, stats)
                }
                CoreExpr::BoolLit(false) => {
                    stats.branches_eliminated += 1;
                    simplify_core(*else_br, facts, stats)
                }
                other => CoreExpr::If {
                    cond: Box::new(other),
                    then_br: Box::new(simplify_core(*then_br, facts, stats)),
                    else_br: Box::new(simplify_core(*else_br, facts, stats)),
                },
            }
        }
        other => map_expr_children(other, &mut |child| simplify_core(child, facts, stats)),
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

fn map_expr_children<F>(expr: CoreExpr, f: &mut F) -> CoreExpr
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

    let mut lifted_joins = Vec::new();
    let mut lifted_conts = Vec::new();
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

    let mut known_top_fns: BTreeSet<String> =
        program.funcs.iter().map(|f| f.name.clone()).collect();
    for t in &joined_targets {
        known_top_fns.insert(format!("{t}__cps"));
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
            constraints: Vec::new(),
            assumes: Vec::new(),
            purity: func.purity,
            body: cps_body,
        });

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
        stats.cps_functions_converted += 1;
    }

    program.funcs.extend(cps_funcs);
    program.funcs.extend(lifted_conts);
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
        constraints: Vec::new(),
        assumes: Vec::new(),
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
        CoreExpr::Join { body, cont, .. } => {
            collect_referenced_funcs(body, out);
            collect_referenced_funcs(cont, out);
        }
        CoreExpr::Jump { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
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
        | CoreExpr::UnitLit
        | CoreExpr::Erased => {}
    }
}

fn contains_call_in_set(expr: &CoreExpr, targets: &BTreeSet<String>) -> bool {
    match expr {
        CoreExpr::App { func, args, .. } => {
            targets.contains(func) || args.iter().any(|a| contains_call_in_set(a, targets))
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            contains_call_in_set(closure, targets)
                || args.iter().any(|a| contains_call_in_set(a, targets))
        }
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            contains_call_in_set(value, targets) || contains_call_in_set(body, targets)
        }
        CoreExpr::Join { body, cont, .. } => {
            contains_call_in_set(body, targets) || contains_call_in_set(cont, targets)
        }
        CoreExpr::Jump { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Closure { captures: args, .. } => {
            args.iter().any(|a| contains_call_in_set(a, targets))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_call_in_set(cond, targets)
                || contains_call_in_set(then_br, targets)
                || contains_call_in_set(else_br, targets)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_call_in_set(scrutinee, targets)
                || alts.iter().any(|a| contains_call_in_set(&a.body, targets))
                || default
                    .as_ref()
                    .is_some_and(|d| contains_call_in_set(d, targets))
        }
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            contains_call_in_set(e, targets)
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
                || args.iter().any(|a| contains_call_in_set(a, scc_names))
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            let effective_tail = in_tail_pos && *is_tail;
            !effective_tail
                || contains_call_in_set(closure, scc_names)
                || args.iter().any(|a| contains_call_in_set(a, scc_names))
        }
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            contains_call_in_set(value, scc_names)
                || has_non_tail_recursive_call(body, scc_names, in_tail_pos)
        }
        CoreExpr::Assume { body, .. } => has_non_tail_recursive_call(body, scc_names, in_tail_pos),
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_call_in_set(cond, scc_names)
                || has_non_tail_recursive_call(then_br, scc_names, in_tail_pos)
                || has_non_tail_recursive_call(else_br, scc_names, in_tail_pos)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_call_in_set(scrutinee, scc_names)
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
        | CoreExpr::Perform { args, .. }
        | CoreExpr::Jump { args, .. } => args.iter().any(|a| contains_call_in_set(a, scc_names)),
        CoreExpr::Force(e) | CoreExpr::Resume(e) => contains_call_in_set(e, scc_names),
        _ => false,
    }
}

fn contains_join(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::Join { .. } | CoreExpr::Jump { .. } => true,
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            contains_join(value) || contains_join(body)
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
                constraints: Vec::new(),
                assumes: Vec::new(),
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
    contains_call_in_set(expr, cps_targets) || contains_non_tail_closure(expr)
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
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            contains_non_tail_closure(value) || contains_non_tail_closure(body)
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
            if let Some((first_sub, residual)) = split_first_cps_expr(other, &hole, cps_targets) {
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
            } else {
                CoreExpr::CallClosure {
                    closure: Box::new(CoreExpr::Var(k_var.to_owned())),
                    args: vec![CoreExpr::IntLit(0)],
                    is_tail: true,
                }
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

    if caps.len() <= 1 {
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
            constraints: Vec::new(),
            assumes: Vec::new(),
            purity: infer_expr_purity(&cont_body),
            body: cont_body,
        });
        CoreExpr::Closure {
            func: cont_fn_name,
            captures: caps.into_iter().map(CoreExpr::Var).collect(),
        }
    } else {
        let env_var = format!("__tramp_env_{}", *fresh);
        *fresh += 1;
        let unpacked_body = CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Var(env_var.clone())),
            alts: vec![CoreAlt {
                tag: 0,
                ctor_name: "__TrampEnv".to_owned(),
                bindings: caps.clone(),
                body: cont_body,
            }],
            default: None,
        };
        lifted_conts.push(CoreFunc {
            name: cont_fn_name.clone(),
            is_pub: false,
            params: vec![env_var, hole_var.to_owned()],
            param_types: vec![ValType::HeapPtr, ValType::Unknown],
            ret_type: ValType::Unknown,
            erased_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            purity: infer_expr_purity(&unpacked_body),
            body: unpacked_body,
        });
        let env_pack = CoreExpr::MakeCon {
            tag: 0,
            ctor_name: "__TrampEnv".to_owned(),
            fields: caps.into_iter().map(CoreExpr::Var).collect(),
        };
        CoreExpr::Closure {
            func: cont_fn_name,
            captures: vec![env_pack],
        }
    }
}

fn split_first_cps_expr(
    expr: CoreExpr,
    hole_var: &str,
    cps_targets: &BTreeSet<String>,
) -> Option<(CoreExpr, CoreExpr)> {
    match expr {
        CoreExpr::Prim { op, args } => {
            for (i, a) in args.iter().enumerate() {
                if expr_needs_cps(a, cps_targets) {
                    let mut new_args = args;
                    let sub =
                        std::mem::replace(&mut new_args[i], CoreExpr::Var(hole_var.to_owned()));
                    return Some((sub, CoreExpr::Prim { op, args: new_args }));
                }
            }
            None
        }
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => {
            for (i, f) in fields.iter().enumerate() {
                if expr_needs_cps(f, cps_targets) {
                    let mut new_fields = fields;
                    let sub =
                        std::mem::replace(&mut new_fields[i], CoreExpr::Var(hole_var.to_owned()));
                    return Some((
                        sub,
                        CoreExpr::MakeCon {
                            tag,
                            ctor_name,
                            fields: new_fields,
                        },
                    ));
                }
            }
            None
        }
        CoreExpr::BuiltinCall { name, args } => {
            for (i, a) in args.iter().enumerate() {
                if expr_needs_cps(a, cps_targets) {
                    let mut new_args = args;
                    let sub =
                        std::mem::replace(&mut new_args[i], CoreExpr::Var(hole_var.to_owned()));
                    return Some((
                        sub,
                        CoreExpr::BuiltinCall {
                            name,
                            args: new_args,
                        },
                    ));
                }
            }
            None
        }
        CoreExpr::Closure { func, captures } => {
            for (i, c) in captures.iter().enumerate() {
                if expr_needs_cps(c, cps_targets) {
                    let mut new_caps = captures;
                    let sub =
                        std::mem::replace(&mut new_caps[i], CoreExpr::Var(hole_var.to_owned()));
                    return Some((
                        sub,
                        CoreExpr::Closure {
                            func,
                            captures: new_caps,
                        },
                    ));
                }
            }
            None
        }
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            for (i, a) in args.iter().enumerate() {
                if expr_needs_cps(a, cps_targets) {
                    let mut new_args = args;
                    let sub =
                        std::mem::replace(&mut new_args[i], CoreExpr::Var(hole_var.to_owned()));
                    return Some((
                        sub,
                        CoreExpr::App {
                            func,
                            args: new_args,
                            is_tail,
                        },
                    ));
                }
            }
            None
        }
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            if expr_needs_cps(&closure, cps_targets) {
                return Some((
                    *closure,
                    CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Var(hole_var.to_owned())),
                        args,
                        is_tail,
                    },
                ));
            }
            for (i, a) in args.iter().enumerate() {
                if expr_needs_cps(a, cps_targets) {
                    let mut new_args = args;
                    let sub =
                        std::mem::replace(&mut new_args[i], CoreExpr::Var(hole_var.to_owned()));
                    return Some((
                        sub,
                        CoreExpr::CallClosure {
                            closure,
                            args: new_args,
                            is_tail,
                        },
                    ));
                }
            }
            None
        }
        CoreExpr::Force(inner) => {
            if expr_needs_cps(&inner, cps_targets) {
                Some((
                    *inner,
                    CoreExpr::Force(Box::new(CoreExpr::Var(hole_var.to_owned()))),
                ))
            } else {
                None
            }
        }
        _ => None,
    }
}
