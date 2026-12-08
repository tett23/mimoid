use crate::ast::{
    Binding, Constraint, Decl, Equation, Expr, HandlerClause, Module, Pat, Rhs, Signature, TypeExpr,
};
use crate::builtins::{
    BuiltinFnInfo, BuiltinKind, CtorInfo, ValType, default_builtins, default_ctors,
};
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
    pub constraints: Vec<Constraint>,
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

struct LowerCtx {
    ctors: BTreeMap<String, CtorInfo>,
    builtins: BTreeMap<String, BuiltinFnInfo>,
    data_names: BTreeSet<String>,
    type_aliases: BTreeMap<String, (Vec<String>, TypeExpr)>,
    sigs: BTreeMap<String, Signature>,
    classes: BTreeMap<String, Vec<String>>,
    instances: BTreeMap<(String, String), BTreeMap<String, Equation>>,
    func_arities: BTreeMap<String, usize>,
    extra_funcs: Vec<CoreFunc>,
    generated_builtin_wrappers: BTreeSet<String>,
    fresh: usize,
}

impl LowerCtx {
    fn fresh_name(&mut self, prefix: &str) -> String {
        let id = self.fresh;
        self.fresh += 1;
        format!("_{prefix}_{id}")
    }

    fn resolve_ctor(&self, module: Option<&str>, name: &str) -> Option<CtorInfo> {
        if let Some(m) = module
            && let Some(info) = self.ctors.get(&format!("{m}.{name}"))
        {
            return Some(info.clone());
        }
        self.ctors.get(name).cloned()
    }

    fn ensure_builtin_wrapper(&mut self, name: &str, arity: usize) -> String {
        let wrapper_name = format!("__builtin_{name}");
        if self.generated_builtin_wrappers.insert(wrapper_name.clone()) {
            let params: Vec<String> = (0..arity).map(|i| format!("_bp{i}")).collect();
            let args: Vec<CoreExpr> = params.iter().cloned().map(CoreExpr::Var).collect();
            let body = if name == "div" && arity == 2 {
                CoreExpr::Prim {
                    op: PrimOp::Div,
                    args,
                }
            } else {
                CoreExpr::BuiltinCall {
                    name: name.to_owned(),
                    args,
                }
            };
            let param_types = vec![ValType::Unknown; params.len()];
            let ret_type = if name == "div" && arity == 2 {
                ValType::Scalar
            } else {
                ValType::Unknown
            };
            self.func_arities.insert(wrapper_name.clone(), arity);
            self.extra_funcs.push(CoreFunc {
                name: wrapper_name.clone(),
                is_pub: false,
                params,
                param_types,
                ret_type,
                erased_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                purity: Purity::TotalPure,
                body,
            });
        }
        wrapper_name
    }
}

pub fn elaborate_and_optimize(
    module: &Module,
    optimize: bool,
) -> Result<(CoreProgram, OptimizationStats), LowerError> {
    let mut ctx = LowerCtx {
        ctors: default_ctors(),
        builtins: default_builtins(),
        data_names: BTreeSet::new(),
        type_aliases: BTreeMap::new(),
        sigs: BTreeMap::new(),
        classes: BTreeMap::new(),
        instances: BTreeMap::new(),
        func_arities: BTreeMap::new(),
        extra_funcs: Vec::new(),
        generated_builtin_wrappers: BTreeSet::new(),
        fresh: 0,
    };

    for decl in &module.decls {
        match decl {
            Decl::Data { name, .. } => {
                ctx.data_names.insert(name.clone());
            }
            Decl::TypeAlias {
                name, params, ty, ..
            } => {
                ctx.type_aliases.insert(
                    name.clone(),
                    (params.iter().map(|p| p.name.clone()).collect(), ty.clone()),
                );
            }
            _ => {}
        }
    }

    let mut eq_groups: BTreeMap<String, Vec<Equation>> = BTreeMap::new();
    let mut eq_order: Vec<String> = Vec::new();

    for decl in &module.decls {
        match decl {
            Decl::Data { ctors, .. } => {
                for (idx, c) in ctors.iter().enumerate() {
                    let field_names: Vec<String> = c
                        .fields
                        .iter()
                        .enumerate()
                        .map(|(fi, f)| f.name.clone().unwrap_or_else(|| format!("f{fi}")))
                        .collect();
                    let field_types: Vec<ValType> = c
                        .fields
                        .iter()
                        .map(|f| {
                            type_expr_to_val_type(&f.ty, &ctx.data_names, &ctx.type_aliases, 0)
                        })
                        .collect();
                    ctx.ctors.insert(
                        c.name.clone(),
                        CtorInfo {
                            tag: idx as u32,
                            arity: c.fields.len(),
                            field_names,
                            field_types,
                        },
                    );
                }
            }
            Decl::Class { name, methods, .. } => {
                ctx.classes.insert(
                    name.clone(),
                    methods.iter().map(|m| m.name.clone()).collect(),
                );
            }
            Decl::Instance {
                class_name,
                args,
                methods,
                ..
            } => {
                let ty_key = args
                    .first()
                    .map(type_head_name)
                    .unwrap_or_else(|| "Unknown".to_owned());
                let entry = ctx
                    .instances
                    .entry((class_name.clone(), ty_key))
                    .or_default();
                for eq in methods {
                    entry.insert(eq.name.clone(), eq.clone());
                }
            }
            Decl::Sig(sig) => {
                ctx.sigs.insert(sig.name.clone(), sig.clone());
            }
            Decl::Eq(eq) => {
                if !eq_groups.contains_key(&eq.name) {
                    eq_order.push(eq.name.clone());
                }
                ctx.func_arities
                    .entry(eq.name.clone())
                    .or_insert(eq.pats.len());
                eq_groups
                    .entry(eq.name.clone())
                    .or_default()
                    .push(eq.clone());
            }
            Decl::Import { .. } | Decl::TypeAlias { .. } | Decl::Effect { .. } => {}
        }
    }

    let instance_entries: Vec<((String, String), Vec<Equation>)> = ctx
        .instances
        .iter()
        .map(|(k, m)| (k.clone(), m.values().cloned().collect()))
        .collect();
    let mut funcs = Vec::new();
    for ((cls, ty_key), methods) in instance_entries {
        for eq in methods {
            let mangled = format!("{cls}${ty_key}${}", eq.name);
            ctx.func_arities.insert(mangled.clone(), eq.pats.len());
            let func = lower_equation_group(&mut ctx, &mangled, false, &[eq], None)?;
            funcs.push(func);
        }
    }

    for name in eq_order {
        let eqs = &eq_groups[&name];
        let sig = ctx.sigs.get(&name).cloned();
        let is_pub = sig.as_ref().is_some_and(|s| s.is_pub) || name == "main";
        let func = lower_equation_group(&mut ctx, &name, is_pub, eqs, sig.as_ref())?;
        funcs.push(func);
    }
    funcs.extend(std::mem::take(&mut ctx.extra_funcs));

    let mut program = CoreProgram {
        funcs,
        ctors: ctx.ctors,
    };
    let mut stats = OptimizationStats::default();

    if optimize {
        run_phase1_passes(&mut program, &mut ctx.fresh, &mut stats);
    }
    rewrite_non_tail_recursion(&mut program, &mut ctx.fresh, &mut stats);

    Ok((program, stats))
}

const TYPE_ALIAS_MAX_DEPTH: usize = 16;

fn subst_type_expr(ty: &TypeExpr, env: &BTreeMap<String, TypeExpr>) -> TypeExpr {
    if env.is_empty() {
        return ty.clone();
    }
    match ty {
        TypeExpr::Var(v) => env
            .get(v)
            .cloned()
            .unwrap_or_else(|| TypeExpr::Var(v.clone())),
        TypeExpr::Con { name, args } => TypeExpr::Con {
            name: name.clone(),
            args: args.iter().map(|a| subst_type_expr(a, env)).collect(),
        },
        TypeExpr::Fun { from, to } => TypeExpr::Fun {
            from: Box::new(subst_type_expr(from, env)),
            to: Box::new(subst_type_expr(to, env)),
        },
        TypeExpr::Pi {
            name,
            param_ty,
            ret_ty,
        } => {
            let mut inner_env = env.clone();
            inner_env.remove(name);
            TypeExpr::Pi {
                name: name.clone(),
                param_ty: Box::new(subst_type_expr(param_ty, env)),
                ret_ty: Box::new(subst_type_expr(ret_ty, &inner_env)),
            }
        }
        TypeExpr::Refine { name, base, pred } => TypeExpr::Refine {
            name: name.clone(),
            base: Box::new(subst_type_expr(base, env)),
            pred: pred.clone(),
        },
        TypeExpr::Tuple(items) => {
            TypeExpr::Tuple(items.iter().map(|i| subst_type_expr(i, env)).collect())
        }
        TypeExpr::Named { name, ty } => TypeExpr::Named {
            name: name.clone(),
            ty: Box::new(subst_type_expr(ty, env)),
        },
        TypeExpr::Expr(e) => TypeExpr::Expr(e.clone()),
    }
}

fn expand_alias_once(
    ty: &TypeExpr,
    type_aliases: &BTreeMap<String, (Vec<String>, TypeExpr)>,
) -> Option<TypeExpr> {
    if let TypeExpr::Con { name, args } = ty
        && let Some((params, rhs)) = type_aliases.get(name)
    {
        let mut env = BTreeMap::new();
        for (p, a) in params.iter().zip(args.iter()) {
            env.insert(p.clone(), a.clone());
        }
        return Some(subst_type_expr(rhs, &env));
    }
    None
}

fn type_expr_to_val_type(
    ty: &TypeExpr,
    data_names: &BTreeSet<String>,
    type_aliases: &BTreeMap<String, (Vec<String>, TypeExpr)>,
    depth: usize,
) -> ValType {
    if depth >= TYPE_ALIAS_MAX_DEPTH {
        return ValType::Unknown;
    }
    match ty {
        TypeExpr::Con { name, .. } => match name.as_str() {
            "Int" | "Bool" | "Char" | "()" | "Unit" => ValType::Scalar,
            "ExactInt" | "ExactRat" => ValType::SmallInt,
            "String" => ValType::HeapPtr,
            _ => {
                if let Some(expanded) = expand_alias_once(ty, type_aliases) {
                    type_expr_to_val_type(&expanded, data_names, type_aliases, depth + 1)
                } else if data_names.contains(name) {
                    ValType::HeapPtr
                } else {
                    ValType::Unknown
                }
            }
        },
        TypeExpr::Fun { .. } | TypeExpr::Pi { .. } | TypeExpr::Tuple(_) => ValType::HeapPtr,
        TypeExpr::Refine { base, .. } => {
            type_expr_to_val_type(base, data_names, type_aliases, depth)
        }
        TypeExpr::Named { ty, .. } => type_expr_to_val_type(ty, data_names, type_aliases, depth),
        TypeExpr::Var(_) | TypeExpr::Expr(_) => ValType::Unknown,
    }
}

fn extract_sig_val_types(
    sig: Option<&Signature>,
    arity: usize,
    data_names: &BTreeSet<String>,
    type_aliases: &BTreeMap<String, (Vec<String>, TypeExpr)>,
) -> (Vec<ValType>, ValType) {
    let Some(sig) = sig else {
        return (vec![ValType::Unknown; arity], ValType::Unknown);
    };
    let mut param_types = Vec::with_capacity(arity);
    let mut cur = sig.ty.clone();
    let mut exhausted = false;
    for _ in 0..arity {
        let mut depth = 0usize;
        loop {
            if depth >= TYPE_ALIAS_MAX_DEPTH {
                break;
            }
            match cur {
                TypeExpr::Named { ty, .. } => {
                    cur = *ty;
                }
                TypeExpr::Refine { base, .. } => {
                    cur = *base;
                }
                _ => {
                    if let Some(expanded) = expand_alias_once(&cur, type_aliases) {
                        cur = expanded;
                        depth += 1;
                    } else {
                        break;
                    }
                }
            }
        }
        match cur {
            TypeExpr::Fun { from, to } => {
                param_types.push(type_expr_to_val_type(&from, data_names, type_aliases, 0));
                cur = *to;
            }
            TypeExpr::Pi {
                param_ty, ret_ty, ..
            } => {
                param_types.push(type_expr_to_val_type(
                    &param_ty,
                    data_names,
                    type_aliases,
                    0,
                ));
                cur = *ret_ty;
            }
            _ => {
                exhausted = true;
                break;
            }
        }
    }
    if exhausted {
        param_types.resize(arity, ValType::Unknown);
        return (param_types, ValType::Unknown);
    }
    let ret_type = type_expr_to_val_type(&cur, data_names, type_aliases, 0);
    (param_types, ret_type)
}

fn type_head_name(t: &TypeExpr) -> String {
    match t {
        TypeExpr::Con { name, .. } => name.clone(),
        TypeExpr::Var(v) => v.clone(),
        TypeExpr::Refine { base, .. } => type_head_name(base),
        _ => "Unknown".to_owned(),
    }
}

fn extract_sig_info(sig: Option<&Signature>) -> (Vec<Constraint>, Vec<ConstraintPred>) {
    let Some(sig) = sig else {
        return (Vec::new(), Vec::new());
    };
    let mut preds = Vec::new();
    collect_type_refinements(&sig.ty, &mut preds);
    (sig.constraints.clone(), preds)
}

fn collect_type_refinements(ty: &TypeExpr, out: &mut Vec<ConstraintPred>) {
    match ty {
        TypeExpr::Pi {
            name,
            param_ty,
            ret_ty,
        } => {
            if let TypeExpr::Refine {
                name: rname, pred, ..
            } = param_ty.as_ref()
                && let Some(cp) = expr_to_constraint(pred, Some((rname, name)))
            {
                out.push(cp);
            }
            collect_type_refinements(ret_ty, out);
        }
        TypeExpr::Fun { from, to } => {
            if let TypeExpr::Refine { name, pred, .. } = from.as_ref()
                && let Some(cp) = expr_to_constraint(pred, Some((name, name)))
            {
                out.push(cp);
            }
            collect_type_refinements(to, out);
        }
        _ => {}
    }
}

fn expr_to_constraint(expr: &Expr, rename: Option<(&str, &str)>) -> Option<ConstraintPred> {
    if let Expr::Bin { op, left, right } = expr
        && let (Expr::Var { module: None, name }, Expr::Num(n)) = (left.as_ref(), right.as_ref())
    {
        let target = match rename {
            Some((from, to)) if name == from => to.to_owned(),
            _ => name.clone(),
        };
        if n == "0" {
            return match op.as_str() {
                ">" => Some(ConstraintPred::GtZero(target)),
                ">=" => Some(ConstraintPred::GeZero(target)),
                "/=" => Some(ConstraintPred::NeZero(target)),
                _ => None,
            };
        }
    }
    None
}

fn qname_str(module: Option<&str>, name: &str) -> String {
    match module {
        Some(m) => format!("{m}.{name}"),
        None => name.to_owned(),
    }
}

fn lower_equation_group(
    ctx: &mut LowerCtx,
    name: &str,
    is_pub: bool,
    eqs: &[Equation],
    sig: Option<&Signature>,
) -> Result<CoreFunc, LowerError> {
    lower_equation_group_with_outer(ctx, name, is_pub, eqs, sig, &BTreeSet::new())
}

fn lower_equation_group_with_outer(
    ctx: &mut LowerCtx,
    name: &str,
    is_pub: bool,
    eqs: &[Equation],
    sig: Option<&Signature>,
    outer_scope: &BTreeSet<String>,
) -> Result<CoreFunc, LowerError> {
    let arity = eqs.first().map_or(0, |e| e.pats.len());
    let (constraints, assumes) = extract_sig_info(sig);
    let (param_types, ret_type) =
        extract_sig_val_types(sig, arity, &ctx.data_names, &ctx.type_aliases);

    let mut params = Vec::with_capacity(arity);
    if eqs.len() == 1
        && eqs[0].pats.iter().all(|p| matches!(p, Pat::Var(_)))
        && matches!(eqs[0].rhs, Rhs::Plain(_))
    {
        let mut scope = outer_scope.clone();
        for p in &eqs[0].pats {
            if let Pat::Var(v) = p {
                params.push(v.clone());
                scope.insert(v.clone());
            }
        }
        let mut body = lower_rhs_with_wheres(ctx, &eqs[0].rhs, &eqs[0].wheres, &scope, true, None)?;
        for pred in assumes.iter().rev() {
            body = CoreExpr::Assume {
                pred: pred.clone(),
                body: Box::new(body),
            };
        }
        let purity = infer_expr_purity(&body);
        return Ok(CoreFunc {
            name: name.to_owned(),
            is_pub,
            params,
            param_types,
            ret_type,
            erased_params: BTreeSet::new(),
            constraints,
            assumes,
            purity,
            body,
        });
    }

    for i in 0..arity {
        let p_name = eqs
            .first()
            .and_then(|e| e.pats.get(i))
            .and_then(|p| match p {
                Pat::Var(v) => Some(v.clone()),
                _ => None,
            })
            .unwrap_or_else(|| ctx.fresh_name("arg"));
        params.push(p_name);
    }

    let base_scope: BTreeSet<String> = outer_scope
        .iter()
        .cloned()
        .chain(params.iter().cloned())
        .collect();
    let mut body = CoreExpr::IntLit(0);
    for (idx, eq) in eqs.iter().rev().enumerate() {
        let mut eq_scope = base_scope.clone();
        for p in &eq.pats {
            collect_pat_vars(p, &mut eq_scope);
        }
        let use_join = idx > 0 || matches!(eq.rhs, Rhs::Guarded(_));
        if use_join {
            let fail_j = ctx.fresh_name("arm_fail");
            let fail_expr = CoreExpr::Jump {
                name: fail_j.clone(),
                args: Vec::new(),
            };
            let branch_body =
                lower_rhs_with_wheres(ctx, &eq.rhs, &eq.wheres, &eq_scope, true, Some(&fail_expr))?;
            let matched = wrap_pat_match(ctx, &params, &eq.pats, branch_body, fail_expr)?;
            body = CoreExpr::Join {
                name: fail_j,
                params: Vec::new(),
                body: Box::new(body),
                cont: Box::new(matched),
            };
        } else {
            let branch_body =
                lower_rhs_with_wheres(ctx, &eq.rhs, &eq.wheres, &eq_scope, true, Some(&body))?;
            body = wrap_pat_match(ctx, &params, &eq.pats, branch_body, body)?;
        }
    }

    for pred in assumes.iter().rev() {
        body = CoreExpr::Assume {
            pred: pred.clone(),
            body: Box::new(body),
        };
    }

    let purity = infer_expr_purity(&body);
    Ok(CoreFunc {
        name: name.to_owned(),
        is_pub,
        params,
        param_types,
        ret_type,
        erased_params: BTreeSet::new(),
        constraints,
        assumes,
        purity,
        body,
    })
}

fn collect_pat_vars(pat: &Pat, out: &mut BTreeSet<String>) {
    match pat {
        Pat::Var(v) => {
            out.insert(v.clone());
        }
        Pat::Con { args, .. } | Pat::List(args) | Pat::Tuple(args) => {
            for a in args {
                collect_pat_vars(a, out);
            }
        }
        Pat::Cons(h, t) => {
            collect_pat_vars(h, out);
            collect_pat_vars(t, out);
        }
        Pat::Rec { fields, .. } => {
            for (_, p) in fields {
                collect_pat_vars(p, out);
            }
        }
        Pat::Wild | Pat::Num(_) | Pat::Str(_) | Pat::Char(_) => {}
    }
}

fn lower_rhs_with_wheres(
    ctx: &mut LowerCtx,
    rhs: &Rhs,
    wheres: &[Binding],
    outer_scope: &BTreeSet<String>,
    is_tail: bool,
    guard_fallback: Option<&CoreExpr>,
) -> Result<CoreExpr, LowerError> {
    let mut scope = outer_scope.clone();
    let mut local_fn_arities: BTreeMap<String, usize> = BTreeMap::new();
    for b in wheres {
        if let Binding::Eq(eq) = b {
            if eq.pats.is_empty() {
                scope.insert(eq.name.clone());
            } else {
                scope.remove(&eq.name);
                local_fn_arities.insert(eq.name.clone(), eq.pats.len());
            }
        }
    }

    let inner = match rhs {
        Rhs::Plain(e) => lower_expr(ctx, e, &scope, is_tail)?,
        Rhs::Guarded(branches) => {
            let mut acc = guard_fallback.cloned().unwrap_or(CoreExpr::IntLit(0));
            for b in branches.iter().rev() {
                let b_expr = lower_expr(ctx, &b.body, &scope, is_tail)?;
                let br_body = lower_bindings(ctx, &b.wheres, &scope, b_expr)?;
                acc = match &b.cond {
                    None => br_body,
                    Some(c) => CoreExpr::If {
                        cond: Box::new(lower_expr(ctx, c, &scope, false)?),
                        then_br: Box::new(br_body),
                        else_br: Box::new(acc),
                    },
                };
            }
            acc
        }
    };
    lower_bindings_with_arities(ctx, wheres, outer_scope, &local_fn_arities, inner)
}

fn lower_bindings(
    ctx: &mut LowerCtx,
    wheres: &[Binding],
    outer_scope: &BTreeSet<String>,
    body: CoreExpr,
) -> Result<CoreExpr, LowerError> {
    let mut local_fn_arities = BTreeMap::new();
    for b in wheres {
        if let Binding::Eq(eq) = b
            && !eq.pats.is_empty()
        {
            local_fn_arities.insert(eq.name.clone(), eq.pats.len());
        }
    }
    lower_bindings_with_arities(ctx, wheres, outer_scope, &local_fn_arities, body)
}

fn lower_bindings_with_arities(
    ctx: &mut LowerCtx,
    wheres: &[Binding],
    outer_scope: &BTreeSet<String>,
    local_fn_arities: &BTreeMap<String, usize>,
    mut body: CoreExpr,
) -> Result<CoreExpr, LowerError> {
    let mut val_scope = outer_scope.clone();
    for b in wheres {
        if let Binding::Eq(eq) = b
            && eq.pats.is_empty()
        {
            val_scope.insert(eq.name.clone());
        }
    }

    let mut lifted_renames: Vec<(String, String, Vec<String>)> = Vec::new();
    let mut where_fn_groups: BTreeMap<String, Vec<Equation>> = BTreeMap::new();
    let mut where_fn_order: Vec<String> = Vec::new();

    for b in wheres {
        if let Binding::Eq(eq) = b
            && !eq.pats.is_empty()
        {
            if !where_fn_groups.contains_key(&eq.name) {
                where_fn_order.push(eq.name.clone());
            }
            where_fn_groups
                .entry(eq.name.clone())
                .or_default()
                .push(eq.clone());
        }
    }

    for fn_name in &where_fn_order {
        let lifted_name = ctx.fresh_name(fn_name);
        let arity = local_fn_arities[fn_name];
        ctx.func_arities.insert(lifted_name.clone(), arity);
        lifted_renames.push((fn_name.clone(), lifted_name, Vec::new()));
    }

    let mut outer_fn_scope = val_scope.clone();
    for fn_name in where_fn_groups.keys() {
        outer_fn_scope.remove(fn_name);
    }

    let mut lifted_funcs: Vec<CoreFunc> = Vec::with_capacity(lifted_renames.len());
    let mut direct_caps: Vec<BTreeSet<String>> = Vec::with_capacity(lifted_renames.len());
    let mut own_params: Vec<BTreeSet<String>> = Vec::with_capacity(lifted_renames.len());
    let mut dep_siblings: Vec<Vec<usize>> = Vec::with_capacity(lifted_renames.len());
    let orig_to_idx: BTreeMap<String, usize> = lifted_renames
        .iter()
        .enumerate()
        .map(|(idx, (orig, _, _))| (orig.clone(), idx))
        .collect();

    for (orig_name, lifted_name, _) in &lifted_renames {
        let eqs = &where_fn_groups[orig_name];
        let lifted =
            lower_equation_group_with_outer(ctx, lifted_name, false, eqs, None, &outer_fn_scope)?;
        let mut fv = BTreeSet::new();
        let mut app_fns = BTreeSet::new();
        collect_free_vars_and_calls(&lifted.body, &mut fv, &mut app_fns);
        let pset: BTreeSet<String> = lifted.params.iter().cloned().collect();
        let caps: BTreeSet<String> = fv
            .iter()
            .filter(|v| !pset.contains(*v) && outer_fn_scope.contains(*v))
            .cloned()
            .collect();
        let deps: Vec<usize> = fv
            .iter()
            .chain(app_fns.iter())
            .filter_map(|n| orig_to_idx.get(n).copied())
            .collect();
        lifted_funcs.push(lifted);
        direct_caps.push(caps);
        own_params.push(pset);
        dep_siblings.push(deps);
    }

    // Propagate captures across sibling where-function calls to a fixed point.
    loop {
        let mut changed = false;
        for i in 0..lifted_funcs.len() {
            let deps = dep_siblings[i].clone();
            for j in deps {
                if i == j {
                    continue;
                }
                let j_caps: Vec<String> = direct_caps[j].iter().cloned().collect();
                for c in j_caps {
                    if !own_params[i].contains(&c) && direct_caps[i].insert(c) {
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }

    for (i, lifted) in lifted_funcs.into_iter().enumerate() {
        let mut lifted = lifted;
        let captures: Vec<String> = direct_caps[i].iter().cloned().collect();
        if !captures.is_empty() {
            let mut new_param_types = vec![ValType::Unknown; captures.len()];
            new_param_types.extend(lifted.param_types);
            lifted.param_types = new_param_types;
            let mut new_params = captures;
            new_params.extend(lifted.params);
            lifted.params = new_params;
            ctx.func_arities
                .insert(lifted.name.clone(), lifted.params.len());
        }
        ctx.extra_funcs.push(lifted);
    }

    // Rewrite references to lifted where functions in both body and lifted where functions.
    let mut rename_map = BTreeMap::new();
    for (orig, lifted, _) in &lifted_renames {
        let total_arity = ctx.func_arities[lifted];
        let orig_arity = local_fn_arities[orig];
        let cap_count = total_arity.saturating_sub(orig_arity);
        let cap_names = if cap_count > 0 {
            ctx.extra_funcs
                .iter()
                .find(|f| &f.name == lifted)
                .map(|f| f.params[..cap_count].to_vec())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        rename_map.insert(orig.clone(), (lifted.clone(), orig_arity, cap_names));
    }

    if !rename_map.is_empty() {
        body = rewrite_where_fn_refs(body, &rename_map);
        for f in &mut ctx.extra_funcs {
            if rename_map.values().any(|(l, _, _)| l == &f.name) {
                f.body = rewrite_where_fn_refs(
                    std::mem::replace(&mut f.body, CoreExpr::UnitLit),
                    &rename_map,
                );
            }
        }
    }

    let mut thunk_items: Vec<(String, CoreExpr)> = Vec::new();
    for b in wheres {
        if let Binding::Eq(eq) = b
            && eq.pats.is_empty()
        {
            let val = lower_rhs_with_wheres(ctx, &eq.rhs, &eq.wheres, &val_scope, false, None)?;
            let val = rewrite_where_fn_refs(val, &rename_map);
            thunk_items.push((eq.name.clone(), val));
        }
    }

    // Order 0-arg where bindings topologically so references to bindings declared later stay in scope.
    let ordered_thunks = topo_order_thunks(thunk_items);
    for (tname, mut tval) in ordered_thunks.into_iter().rev() {
        for other_name in wheres.iter().filter_map(|b| match b {
            Binding::Eq(eq) if eq.pats.is_empty() && eq.name != tname => Some(eq.name.as_str()),
            _ => None,
        }) {
            tval = replace_var_with_force(other_name, tval);
        }
        body = replace_var_with_force(&tname, body);
        body = CoreExpr::LetThunk {
            name: tname,
            cycle_mode: CycleMode::StrictCycleError,
            value: Box::new(tval),
            body: Box::new(body),
        };
    }
    Ok(body)
}

fn topo_order_thunks(items: Vec<(String, CoreExpr)>) -> Vec<(String, CoreExpr)> {
    let names: BTreeSet<String> = items.iter().map(|(n, _)| n.clone()).collect();
    let mut deps: Vec<BTreeSet<String>> = items
        .iter()
        .map(|(n, val)| {
            let mut fv = BTreeSet::new();
            collect_free_vars(val, &mut fv);
            fv.into_iter()
                .filter(|v| v != n && names.contains(v))
                .collect()
        })
        .collect();
    let mut placed = vec![false; items.len()];
    let mut out = Vec::with_capacity(items.len());
    while out.len() < items.len() {
        let mut progressed = false;
        for i in 0..items.len() {
            if !placed[i] && deps[i].is_empty() {
                placed[i] = true;
                let (name, val) = items[i].clone();
                for d in &mut deps {
                    d.remove(&name);
                }
                out.push((name, val));
                progressed = true;
            }
        }
        if !progressed {
            for i in 0..items.len() {
                if !placed[i] {
                    placed[i] = true;
                    out.push(items[i].clone());
                    break;
                }
            }
        }
    }
    out
}

/// Lowers a direct call into exact-arity `App`, partial `Closure`, or
/// over-applied `CallClosure` wrapping a non-tail exact-arity `App`.
fn build_saturated_call(
    func: String,
    mut args: Vec<CoreExpr>,
    expected_arity: usize,
    is_tail: bool,
) -> CoreExpr {
    if args.len() < expected_arity {
        CoreExpr::Closure {
            func,
            captures: args,
        }
    } else if args.len() > expected_arity {
        let rest = args.split_off(expected_arity);
        CoreExpr::CallClosure {
            closure: Box::new(CoreExpr::App {
                func,
                args,
                is_tail: false,
            }),
            args: rest,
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

fn rewrite_where_fn_refs(
    expr: CoreExpr,
    renames: &BTreeMap<String, (String, usize, Vec<String>)>,
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            if let Some((lifted, orig_arity, caps)) = renames.get(&func) {
                let mut all_args: Vec<CoreExpr> = caps.iter().cloned().map(CoreExpr::Var).collect();
                all_args.extend(args);
                build_saturated_call(lifted.clone(), all_args, *orig_arity + caps.len(), is_tail)
            } else {
                CoreExpr::App {
                    func,
                    args,
                    is_tail,
                }
            }
        }
        CoreExpr::Var(ref n) => {
            if let Some((lifted, _, caps)) = renames.get(n) {
                CoreExpr::Closure {
                    func: lifted.clone(),
                    captures: caps.iter().cloned().map(CoreExpr::Var).collect(),
                }
            } else {
                CoreExpr::Var(n.clone())
            }
        }
        other => other,
    })
}

fn replace_var_with_force(target: &str, expr: CoreExpr) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::Var(ref n) if n == target => CoreExpr::Force(Box::new(CoreExpr::Var(n.clone()))),
        other => other,
    })
}

fn wrap_pat_match(
    ctx: &mut LowerCtx,
    params: &[String],
    pats: &[Pat],
    success: CoreExpr,
    fallback: CoreExpr,
) -> Result<CoreExpr, LowerError> {
    let mut cur = success;
    for (param, pat) in params.iter().zip(pats.iter()).rev() {
        cur = wrap_single_pat(ctx, param, pat, cur, fallback.clone())?;
    }
    Ok(cur)
}

fn expand_pat(ctx: &LowerCtx, pat: &Pat) -> Result<Pat, LowerError> {
    match pat {
        Pat::List(elems) => {
            let mut acc = Pat::Con {
                module: None,
                name: "Nil".to_owned(),
                args: Vec::new(),
            };
            for p in elems.iter().rev() {
                acc = Pat::Cons(Box::new(expand_pat(ctx, p)?), Box::new(acc));
            }
            Ok(acc)
        }
        Pat::Rec {
            module,
            name,
            fields,
        } => {
            let info = ctx
                .resolve_ctor(module.as_deref(), name)
                .ok_or_else(|| LowerError::new(format!("unknown record '{name}'")))?;
            let mut args = Vec::with_capacity(info.field_names.len());
            for fname in &info.field_names {
                if let Some((_, p)) = fields.iter().find(|(k, _)| k == fname) {
                    args.push(expand_pat(ctx, p)?);
                } else {
                    args.push(Pat::Wild);
                }
            }
            Ok(Pat::Con {
                module: module.clone(),
                name: name.clone(),
                args,
            })
        }
        other => Ok(other.clone()),
    }
}

fn wrap_single_pat(
    ctx: &mut LowerCtx,
    scrut_var: &str,
    pat: &Pat,
    success: CoreExpr,
    fallback: CoreExpr,
) -> Result<CoreExpr, LowerError> {
    let expanded = expand_pat(ctx, pat)?;
    match &expanded {
        Pat::Wild => Ok(success),
        Pat::Var(v) => {
            if v == scrut_var {
                Ok(success)
            } else {
                Ok(CoreExpr::Let {
                    name: v.clone(),
                    value: Box::new(CoreExpr::Var(scrut_var.to_owned())),
                    body: Box::new(success),
                    purity: Purity::TotalPure,
                })
            }
        }
        Pat::Num(n) => {
            if let Ok(val) = n.parse::<i64>() {
                Ok(CoreExpr::If {
                    cond: Box::new(CoreExpr::Prim {
                        op: PrimOp::Eq,
                        args: vec![CoreExpr::Var(scrut_var.to_owned()), CoreExpr::IntLit(val)],
                    }),
                    then_br: Box::new(success),
                    else_br: Box::new(fallback),
                })
            } else {
                Ok(CoreExpr::If {
                    cond: Box::new(CoreExpr::Prim {
                        op: PrimOp::StrEq,
                        args: vec![
                            CoreExpr::Var(scrut_var.to_owned()),
                            CoreExpr::StrLit(n.clone()),
                        ],
                    }),
                    then_br: Box::new(success),
                    else_br: Box::new(fallback),
                })
            }
        }
        Pat::Char(c) => {
            let code = c.chars().next().map_or(0, |ch| ch as u32 as i64);
            Ok(CoreExpr::If {
                cond: Box::new(CoreExpr::Prim {
                    op: PrimOp::Eq,
                    args: vec![CoreExpr::Var(scrut_var.to_owned()), CoreExpr::IntLit(code)],
                }),
                then_br: Box::new(success),
                else_br: Box::new(fallback),
            })
        }
        Pat::Str(s) => Ok(CoreExpr::If {
            cond: Box::new(CoreExpr::Prim {
                op: PrimOp::StrEq,
                args: vec![
                    CoreExpr::Var(scrut_var.to_owned()),
                    CoreExpr::StrLit(s.clone()),
                ],
            }),
            then_br: Box::new(success),
            else_br: Box::new(fallback),
        }),
        Pat::Con { module, name, args } => {
            if name == "True" || name == "False" {
                let expected = name == "True";
                return Ok(CoreExpr::If {
                    cond: Box::new(CoreExpr::Prim {
                        op: PrimOp::Eq,
                        args: vec![
                            CoreExpr::Var(scrut_var.to_owned()),
                            CoreExpr::BoolLit(expected),
                        ],
                    }),
                    then_br: Box::new(success),
                    else_br: Box::new(fallback),
                });
            }
            if name == "Unit" && module.is_none() {
                return Ok(success);
            }
            let info = ctx
                .resolve_ctor(module.as_deref(), name)
                .ok_or_else(|| LowerError::new(format!("unknown constructor '{name}'")))?;
            let mut bindings = Vec::with_capacity(args.len());
            let mut nested = Vec::with_capacity(args.len());
            for a in args {
                match a {
                    Pat::Var(v) => {
                        bindings.push(v.clone());
                        nested.push((v.clone(), a.clone()));
                    }
                    _ => {
                        let tmp = ctx.fresh_name("pat");
                        bindings.push(tmp.clone());
                        nested.push((tmp, a.clone()));
                    }
                }
            }
            let mut inner = success;
            for (v, p) in nested.into_iter().rev() {
                if !matches!(p, Pat::Var(_)) {
                    inner = wrap_single_pat(ctx, &v, &p, inner, fallback.clone())?;
                }
            }
            Ok(CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Var(scrut_var.to_owned())),
                alts: vec![CoreAlt {
                    tag: info.tag,
                    ctor_name: name.clone(),
                    bindings,
                    body: inner,
                }],
                default: Some(Box::new(fallback)),
            })
        }
        Pat::Cons(h, t) => {
            let h_var = ctx.fresh_name("hd");
            let t_var = ctx.fresh_name("tl");
            let tail_body = wrap_single_pat(ctx, &t_var, t, success, fallback.clone())?;
            let body = wrap_single_pat(ctx, &h_var, h, tail_body, fallback.clone())?;
            Ok(CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Var(scrut_var.to_owned())),
                alts: vec![CoreAlt {
                    tag: 1,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec![h_var, t_var],
                    body,
                }],
                default: Some(Box::new(fallback)),
            })
        }
        Pat::Tuple(elems) => {
            let mut bindings = Vec::with_capacity(elems.len());
            let mut pairs = Vec::with_capacity(elems.len());
            for _ in elems {
                let v = ctx.fresh_name("tup");
                bindings.push(v.clone());
                pairs.push(v);
            }
            let mut inner = success;
            for (v, p) in pairs.into_iter().zip(elems.iter()).rev() {
                inner = wrap_single_pat(ctx, &v, p, inner, fallback.clone())?;
            }
            Ok(CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Var(scrut_var.to_owned())),
                alts: vec![CoreAlt {
                    tag: 0,
                    ctor_name: format!("Tuple{}", elems.len()),
                    bindings,
                    body: inner,
                }],
                default: Some(Box::new(fallback)),
            })
        }
        Pat::List(_) | Pat::Rec { .. } => unreachable!("expanded above"),
    }
}

fn is_simple_case_pat(pat: &Pat) -> bool {
    match pat {
        Pat::Wild | Pat::Var(_) => true,
        Pat::Con { args, .. } => args.iter().all(|a| matches!(a, Pat::Var(_) | Pat::Wild)),
        _ => false,
    }
}

fn lower_expr(
    ctx: &mut LowerCtx,
    expr: &Expr,
    scope: &BTreeSet<String>,
    is_tail: bool,
) -> Result<CoreExpr, LowerError> {
    match expr {
        Expr::Var { module, name } => {
            let q = qname_str(module.as_deref(), name);
            if module.is_none() && scope.contains(name) {
                return Ok(CoreExpr::Var(name.clone()));
            }
            if let Some(binfo) = ctx.builtins.get(&q).cloned() {
                let wrapper = ctx.ensure_builtin_wrapper(&q, binfo.arity);
                return Ok(CoreExpr::Closure {
                    func: wrapper,
                    captures: Vec::new(),
                });
            }
            if let Some(&arity) = ctx.func_arities.get(&q)
                && arity > 0
            {
                return Ok(CoreExpr::Closure {
                    func: q,
                    captures: Vec::new(),
                });
            }
            Ok(CoreExpr::Var(q))
        }
        Expr::Con { module, name } => match name.as_str() {
            "True" if module.is_none() => Ok(CoreExpr::BoolLit(true)),
            "False" if module.is_none() => Ok(CoreExpr::BoolLit(false)),
            "Unit" if module.is_none() => Ok(CoreExpr::UnitLit),
            _ => {
                let info = ctx
                    .resolve_ctor(module.as_deref(), name)
                    .ok_or_else(|| LowerError::new(format!("unknown constructor '{name}'")))?;
                Ok(CoreExpr::MakeCon {
                    tag: info.tag,
                    ctor_name: name.clone(),
                    fields: Vec::new(),
                })
            }
        },
        Expr::Num(n) => {
            if let Ok(v) = n.parse::<i64>() {
                Ok(CoreExpr::IntLit(v))
            } else {
                Ok(CoreExpr::StrLit(n.clone()))
            }
        }
        Expr::Str(s) => Ok(CoreExpr::StrLit(s.clone())),
        Expr::Symbol(s) => Ok(CoreExpr::StrLit(format!(":{s}"))),
        Expr::Char(s) => {
            let code = s.chars().next().map_or(0, |c| c as u32 as i64);
            Ok(CoreExpr::IntLit(code))
        }
        Expr::Neg(inner) => {
            let sub = lower_expr(ctx, inner, scope, false)?;
            if let CoreExpr::IntLit(v) = sub {
                Ok(CoreExpr::IntLit(v.wrapping_neg()))
            } else {
                Ok(CoreExpr::Prim {
                    op: PrimOp::Neg,
                    args: vec![sub],
                })
            }
        }
        Expr::Bin { op, left, right } => {
            if op == "&&" {
                let l = lower_expr(ctx, left, scope, false)?;
                let r = lower_expr(ctx, right, scope, is_tail)?;
                return Ok(CoreExpr::If {
                    cond: Box::new(l),
                    then_br: Box::new(r),
                    else_br: Box::new(CoreExpr::BoolLit(false)),
                });
            }
            if op == "||" {
                let l = lower_expr(ctx, left, scope, false)?;
                let r = lower_expr(ctx, right, scope, is_tail)?;
                return Ok(CoreExpr::If {
                    cond: Box::new(l),
                    then_br: Box::new(CoreExpr::BoolLit(true)),
                    else_br: Box::new(r),
                });
            }
            if op == ":" {
                let h = lower_expr(ctx, left, scope, false)?;
                let t = lower_expr(ctx, right, scope, false)?;
                return Ok(CoreExpr::MakeCon {
                    tag: 1,
                    ctor_name: "Cons".to_owned(),
                    fields: vec![h, t],
                });
            }
            if op == "++" {
                let l = lower_expr(ctx, left, scope, false)?;
                let r = lower_expr(ctx, right, scope, false)?;
                if let (CoreExpr::StrLit(a), CoreExpr::StrLit(b)) = (&l, &r) {
                    return Ok(CoreExpr::StrLit(format!("{a}{b}")));
                }
                return Ok(CoreExpr::Prim {
                    op: PrimOp::Append,
                    args: vec![l, r],
                });
            }
            let has_str_lit =
                matches!(left.as_ref(), Expr::Str(_)) || matches!(right.as_ref(), Expr::Str(_));
            let l = lower_expr(ctx, left, scope, false)?;
            let r = lower_expr(ctx, right, scope, false)?;
            if has_str_lit && (op == "==" || op == "/=") {
                let eq = CoreExpr::Prim {
                    op: PrimOp::StrEq,
                    args: vec![l, r],
                };
                return if op == "==" {
                    Ok(eq)
                } else {
                    Ok(CoreExpr::If {
                        cond: Box::new(eq),
                        then_br: Box::new(CoreExpr::BoolLit(false)),
                        else_br: Box::new(CoreExpr::BoolLit(true)),
                    })
                };
            }
            let prim_op = match op.as_str() {
                "+" => PrimOp::Add,
                "-" => PrimOp::Sub,
                "*" => PrimOp::Mul,
                "/" => PrimOp::Div,
                "%" => PrimOp::Mod,
                "**" => PrimOp::Mul,
                "==" => PrimOp::Eq,
                "/=" => PrimOp::Ne,
                "<" => PrimOp::Lt,
                "<=" => PrimOp::Le,
                ">" => PrimOp::Gt,
                ">=" => PrimOp::Ge,
                other => return Err(LowerError::new(format!("unsupported binary op '{other}'"))),
            };
            Ok(CoreExpr::Prim {
                op: prim_op,
                args: vec![l, r],
            })
        }
        Expr::Ternary {
            cond,
            then_br,
            else_br,
        } => Ok(CoreExpr::If {
            cond: Box::new(lower_expr(ctx, cond, scope, false)?),
            then_br: Box::new(lower_expr(ctx, then_br, scope, is_tail)?),
            else_br: Box::new(lower_expr(ctx, else_br, scope, is_tail)?),
        }),
        Expr::App { func, args } => {
            let mut lowered_args = Vec::with_capacity(args.len());
            for a in args {
                lowered_args.push(lower_expr(ctx, a, scope, false)?);
            }
            match func.as_ref() {
                Expr::Con { module, name } => {
                    let info = ctx
                        .resolve_ctor(module.as_deref(), name)
                        .ok_or_else(|| LowerError::new(format!("unknown constructor '{name}'")))?;
                    Ok(CoreExpr::MakeCon {
                        tag: info.tag,
                        ctor_name: name.clone(),
                        fields: lowered_args,
                    })
                }
                Expr::Var { module, name } => {
                    let q = qname_str(module.as_deref(), name);
                    if module.is_none() && scope.contains(name) {
                        return Ok(CoreExpr::CallClosure {
                            closure: Box::new(CoreExpr::Var(name.clone())),
                            args: lowered_args,
                            is_tail,
                        });
                    }
                    if let Some(binfo) = ctx.builtins.get(&q).cloned() {
                        if binfo.kind == BuiltinKind::Div && lowered_args.len() == 2 {
                            return Ok(CoreExpr::Prim {
                                op: PrimOp::Div,
                                args: lowered_args,
                            });
                        }
                        if lowered_args.len() < binfo.arity {
                            let wrapper = ctx.ensure_builtin_wrapper(&q, binfo.arity);
                            return Ok(CoreExpr::Closure {
                                func: wrapper,
                                captures: lowered_args,
                            });
                        }
                        return Ok(CoreExpr::BuiltinCall {
                            name: q,
                            args: lowered_args,
                        });
                    }
                    if let Some(&arity) = ctx.func_arities.get(&q) {
                        return Ok(build_saturated_call(q, lowered_args, arity, is_tail));
                    }
                    Ok(CoreExpr::App {
                        func: q,
                        args: lowered_args,
                        is_tail,
                    })
                }
                other => {
                    let f_expr = lower_expr(ctx, other, scope, false)?;
                    Ok(CoreExpr::CallClosure {
                        closure: Box::new(f_expr),
                        args: lowered_args,
                        is_tail,
                    })
                }
            }
        }
        Expr::Case { scrutinee, alts } => {
            let s_expr = lower_expr(ctx, scrutinee, scope, false)?;
            let s_var = ctx.fresh_name("scrut");

            let all_simple = alts
                .iter()
                .all(|a| is_simple_case_pat(&a.pat) && matches!(a.rhs, Rhs::Plain(_)));

            if all_simple {
                let mut case_alts = Vec::new();
                let mut fallback: Option<CoreExpr> = None;
                for alt in alts {
                    let mut alt_scope = scope.clone();
                    collect_pat_vars(&alt.pat, &mut alt_scope);
                    let raw_alt_body = lower_rhs_with_wheres(
                        ctx,
                        &alt.rhs,
                        &alt.wheres,
                        &alt_scope,
                        is_tail,
                        None,
                    )?;
                    match &alt.pat {
                        Pat::Wild => {
                            fallback = Some(raw_alt_body);
                        }
                        Pat::Var(v) => {
                            fallback = Some(CoreExpr::Let {
                                name: v.clone(),
                                value: Box::new(CoreExpr::Var(s_var.clone())),
                                body: Box::new(raw_alt_body),
                                purity: Purity::TotalPure,
                            });
                        }
                        Pat::Con { module, name, args } => {
                            let info = ctx
                                .resolve_ctor(module.as_deref(), name)
                                .ok_or_else(|| LowerError::new(format!("unknown ctor '{name}'")))?;
                            let mut bindings = Vec::new();
                            for (idx, p) in args.iter().enumerate() {
                                match p {
                                    Pat::Var(v) => bindings.push(v.clone()),
                                    Pat::Wild => bindings.push(ctx.fresh_name("wild")),
                                    _ => bindings.push(ctx.fresh_name(&format!("f{idx}"))),
                                }
                            }
                            case_alts.push(CoreAlt {
                                tag: info.tag,
                                ctor_name: name.clone(),
                                bindings,
                                body: raw_alt_body,
                            });
                        }
                        _ => unreachable!(),
                    }
                }
                if case_alts.is_empty() {
                    return Ok(CoreExpr::Let {
                        name: s_var,
                        value: Box::new(s_expr),
                        body: Box::new(fallback.unwrap_or(CoreExpr::IntLit(0))),
                        purity: Purity::TotalPure,
                    });
                }
                return Ok(CoreExpr::Let {
                    name: s_var.clone(),
                    value: Box::new(s_expr),
                    body: Box::new(CoreExpr::Case {
                        scrutinee: Box::new(CoreExpr::Var(s_var)),
                        alts: case_alts,
                        default: fallback.map(Box::new),
                    }),
                    purity: Purity::TotalPure,
                });
            }

            let mut acc = CoreExpr::IntLit(0);
            for (idx, alt) in alts.iter().rev().enumerate() {
                let mut alt_scope = scope.clone();
                collect_pat_vars(&alt.pat, &mut alt_scope);
                if idx > 0 || matches!(alt.rhs, Rhs::Guarded(_)) {
                    let fail_j = ctx.fresh_name("case_fail");
                    let fail_expr = CoreExpr::Jump {
                        name: fail_j.clone(),
                        args: Vec::new(),
                    };
                    let alt_body = lower_rhs_with_wheres(
                        ctx,
                        &alt.rhs,
                        &alt.wheres,
                        &alt_scope,
                        is_tail,
                        Some(&fail_expr),
                    )?;
                    let matched = wrap_single_pat(ctx, &s_var, &alt.pat, alt_body, fail_expr)?;
                    acc = CoreExpr::Join {
                        name: fail_j,
                        params: Vec::new(),
                        body: Box::new(acc),
                        cont: Box::new(matched),
                    };
                } else {
                    let alt_body = lower_rhs_with_wheres(
                        ctx,
                        &alt.rhs,
                        &alt.wheres,
                        &alt_scope,
                        is_tail,
                        Some(&acc),
                    )?;
                    acc = wrap_single_pat(ctx, &s_var, &alt.pat, alt_body, acc)?;
                }
            }
            Ok(CoreExpr::Let {
                name: s_var,
                value: Box::new(s_expr),
                body: Box::new(acc),
                purity: Purity::TotalPure,
            })
        }
        Expr::List(elems) => {
            let mut acc = CoreExpr::MakeCon {
                tag: 0,
                ctor_name: "Nil".to_owned(),
                fields: Vec::new(),
            };
            for e in elems.iter().rev() {
                acc = CoreExpr::MakeCon {
                    tag: 1,
                    ctor_name: "Cons".to_owned(),
                    fields: vec![lower_expr(ctx, e, scope, false)?, acc],
                };
            }
            Ok(acc)
        }
        Expr::Tuple(elems) => {
            let mut fields = Vec::with_capacity(elems.len());
            for e in elems {
                fields.push(lower_expr(ctx, e, scope, false)?);
            }
            Ok(CoreExpr::MakeCon {
                tag: 0,
                ctor_name: format!("Tuple{}", elems.len()),
                fields,
            })
        }
        Expr::Rec {
            module,
            name,
            fields,
        } => {
            let info = ctx
                .resolve_ctor(module.as_deref(), name)
                .ok_or_else(|| LowerError::new(format!("unknown record '{name}'")))?;
            let mut ordered = Vec::with_capacity(info.field_names.len());
            for fname in &info.field_names {
                if let Some((_, e)) = fields.iter().find(|(k, _)| k == fname) {
                    ordered.push(lower_expr(ctx, e, scope, false)?);
                } else {
                    ordered.push(CoreExpr::UnitLit);
                }
            }
            Ok(CoreExpr::MakeCon {
                tag: info.tag,
                ctor_name: name.clone(),
                fields: ordered,
            })
        }
        Expr::Perform { eff, op, args } => {
            let mut lowered = Vec::with_capacity(args.len());
            for a in args {
                lowered.push(lower_expr(ctx, a, scope, false)?);
            }
            Ok(CoreExpr::Perform {
                eff: eff.clone(),
                op: op.clone(),
                args: lowered,
            })
        }
        Expr::Handle {
            body,
            handlers,
            ret,
        } => {
            let lowered_body = lower_expr(ctx, body, scope, false)?;
            let mut lowered_handlers = Vec::with_capacity(handlers.len());
            for h in handlers {
                lowered_handlers.push(lower_handler(ctx, h, scope)?);
            }
            let lowered_ret = match ret {
                Some(r) => {
                    let mut rscope = scope.clone();
                    collect_pat_vars(&r.pat, &mut rscope);
                    let v = match &r.pat {
                        Pat::Var(n) => n.clone(),
                        _ => ctx.fresh_name("ret"),
                    };
                    Some((v, Box::new(lower_expr(ctx, &r.body, &rscope, is_tail)?)))
                }
                None => None,
            };
            Ok(CoreExpr::Handle {
                body: Box::new(lowered_body),
                handlers: lowered_handlers,
                ret: lowered_ret,
            })
        }
        Expr::Resume(arg) => Ok(CoreExpr::Resume(Box::new(lower_expr(
            ctx, arg, scope, false,
        )?))),
        Expr::Assume { pred, body } => {
            let lowered_body = lower_expr(ctx, body, scope, is_tail)?;
            if let Some(cp) = expr_to_constraint(pred, None) {
                Ok(CoreExpr::Assume {
                    pred: cp,
                    body: Box::new(lowered_body),
                })
            } else {
                Ok(lowered_body)
            }
        }
    }
}

fn lower_handler(
    ctx: &mut LowerCtx,
    h: &HandlerClause,
    outer_scope: &BTreeSet<String>,
) -> Result<CoreHandler, LowerError> {
    let mut hscope = outer_scope.clone();
    let mut params = Vec::new();
    for p in &h.pats {
        match p {
            Pat::Var(v) => {
                hscope.insert(v.clone());
                params.push(v.clone());
            }
            _ => {
                let tmp = ctx.fresh_name("hp");
                hscope.insert(tmp.clone());
                params.push(tmp);
            }
        }
    }
    let body = lower_expr(ctx, &h.body, &hscope, false)?;
    let kind = classify_handler_body(&body);
    Ok(CoreHandler {
        op: h.op.clone(),
        params,
        kind,
        body,
    })
}

fn classify_handler_body(body: &CoreExpr) -> HandlerKind {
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

fn infer_expr_purity(expr: &CoreExpr) -> Purity {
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

fn collect_free_vars(expr: &CoreExpr, out: &mut BTreeSet<String>) {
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

fn collect_free_vars_and_calls(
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

fn rewrite_bottom_up<F>(expr: CoreExpr, f: &mut F) -> CoreExpr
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
