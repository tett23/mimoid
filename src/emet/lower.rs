use crate::builtins::{BuiltinFnInfo, BuiltinKind, CtorInfo, ValType, is_backend_builtin};
use crate::emet::ast::{
    self, Binding, Constraint, Decl, Equation, Expr, HandlerClause, Module, Pat, Rhs, Signature,
    TypeExpr,
};
use crate::emet::builtins::{emet_builtins, emet_ctors};
use crate::frontend_ir::{
    FrontendBuiltin, FrontendCoreModule, FrontendCtor, MCORE_IR_SCHEMA_VERSION,
    core_func_to_frontend, lower_frontend_core,
};
use crate::mcore::{
    ConstraintPred, CoreAlt, CoreExpr, CoreFunc, CoreHandler, CoreProgram, CycleMode, IntKind,
    LowerError, OptimizationStats, PrimOp, Purity, classify_handler_body, collect_free_vars,
    collect_free_vars_and_calls, infer_expr_purity, optimize_core_program, rewrite_bottom_up,
};
use crate::sym::{SymId, SymTable};
use std::collections::{BTreeMap, BTreeSet};

pub fn lower_modules_to_frontend_core(
    modules: &[Module],
) -> Result<FrontendCoreModule, LowerError> {
    let mut merged_decls = Vec::new();
    let last_idx = modules.len().saturating_sub(1);
    for (idx, m) in modules.iter().enumerate() {
        if idx < last_idx {
            let scoped = mangle_private_decls(m, idx);
            merged_decls.extend(scoped.decls);
        } else {
            merged_decls.extend(m.decls.iter().cloned());
        }
    }
    let merged = Module {
        decls: merged_decls,
    };
    lower_module_to_frontend_core(&merged)
}

pub fn elaborate_and_optimize(
    module: &Module,
    optimize: bool,
) -> Result<(CoreProgram, OptimizationStats), LowerError> {
    let fc = lower_module_to_frontend_core(module)?;
    let program = lower_frontend_core(&fc)?;
    Ok(optimize_core_program(program, optimize))
}

struct LowerCtx {
    syms: SymTable,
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
    fn intern(&mut self, name: &str) -> SymId {
        self.syms.intern(name)
    }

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
            let args: Vec<CoreExpr> = params
                .iter()
                .map(|p| CoreExpr::Var(self.syms.intern(p)))
                .collect();
            let body = if name == "div" && arity == 2 {
                CoreExpr::Prim {
                    op: PrimOp::Div,
                    kind: IntKind::Unresolved,
                    args,
                }
            } else if !is_backend_builtin(name, arity) {
                // No code generator implements this pair: its value is 0 (root ADR 0163).
                CoreExpr::IntLit(0)
            } else {
                CoreExpr::BuiltinCall {
                    name: self.syms.intern(name),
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
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: crate::mcore::InlineHint::None,
                purity: Purity::TotalPure,
                body,
            });
        }
        wrapper_name
    }
}

pub fn lower_module_to_frontend_core(module: &Module) -> Result<FrontendCoreModule, LowerError> {
    let mut ctx = LowerCtx {
        syms: SymTable::new(),
        ctors: emet_ctors(),
        builtins: emet_builtins(),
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

    let ctors = ctx
        .ctors
        .into_iter()
        .map(|(name, info)| FrontendCtor {
            name,
            tag: info.tag,
            arity: info.arity,
            field_names: info.field_names,
            field_types: info.field_types,
        })
        .collect();
    let builtins = ctx
        .builtins
        .into_iter()
        .map(|(name, info)| FrontendBuiltin {
            name,
            arity: info.arity,
            kind: info.kind,
        })
        .collect();
    let frontend_funcs = funcs
        .iter()
        .map(|f| core_func_to_frontend(f, &ctx.syms))
        .collect();

    Ok(FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("emet".to_owned()),
        ctors,
        builtins,
        host_effects: Vec::new(),
        funcs: frontend_funcs,
    })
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

fn format_constraint(c: &Constraint) -> String {
    if c.args.is_empty() {
        c.class_name.clone()
    } else {
        format!("{}({})", c.class_name, c.args.len())
    }
}

fn extract_sig_info(sig: Option<&Signature>) -> (Vec<String>, Vec<ConstraintPred>) {
    let Some(sig) = sig else {
        return (Vec::new(), Vec::new());
    };
    let mut preds = Vec::new();
    collect_type_refinements(&sig.ty, &mut preds);
    let constraints = sig.constraints.iter().map(format_constraint).collect();
    (constraints, preds)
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
            unique_params: BTreeSet::new(),
            constraints,
            assumes,
            inline_hint: crate::mcore::InlineHint::None,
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
            let fail_sym = ctx.intern(&fail_j);
            let fail_expr = CoreExpr::Jump {
                name: fail_sym,
                args: Vec::new(),
            };
            let branch_body =
                lower_rhs_with_wheres(ctx, &eq.rhs, &eq.wheres, &eq_scope, true, Some(&fail_expr))?;
            let matched = wrap_pat_match(ctx, &params, &eq.pats, branch_body, fail_expr)?;
            body = CoreExpr::Join {
                name: fail_sym,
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
        unique_params: BTreeSet::new(),
        constraints,
        assumes,
        inline_hint: crate::mcore::InlineHint::None,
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
        let fv_names: BTreeSet<String> = fv
            .into_iter()
            .map(|id| ctx.syms.resolve(id).to_owned())
            .collect();
        let app_fn_names: BTreeSet<String> = app_fns
            .into_iter()
            .map(|id| ctx.syms.resolve(id).to_owned())
            .collect();
        let pset: BTreeSet<String> = lifted.params.iter().cloned().collect();
        let caps: BTreeSet<String> = fv_names
            .iter()
            .filter(|v| !pset.contains(*v) && outer_fn_scope.contains(*v))
            .cloned()
            .collect();
        let deps: Vec<usize> = fv_names
            .iter()
            .chain(app_fn_names.iter())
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
        body = rewrite_where_fn_refs(&mut ctx.syms, body, &rename_map);
        for f in &mut ctx.extra_funcs {
            if rename_map.values().any(|(l, _, _)| l == &f.name) {
                f.body = rewrite_where_fn_refs(
                    &mut ctx.syms,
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
            let val = rewrite_where_fn_refs(&mut ctx.syms, val, &rename_map);
            thunk_items.push((eq.name.clone(), val));
        }
    }

    // Order 0-arg where bindings topologically so references to bindings declared later stay in scope.
    let ordered_thunks = topo_order_thunks(&ctx.syms, thunk_items);
    for (tname, mut tval) in ordered_thunks.into_iter().rev() {
        for other_name in wheres.iter().filter_map(|b| match b {
            Binding::Eq(eq) if eq.pats.is_empty() && eq.name != tname => Some(eq.name.as_str()),
            _ => None,
        }) {
            let other_sym = ctx.intern(other_name);
            tval = replace_var_with_force(other_sym, tval);
        }
        let t_sym = ctx.intern(&tname);
        body = replace_var_with_force(t_sym, body);
        body = CoreExpr::LetThunk {
            name: t_sym,
            cycle_mode: CycleMode::StrictCycleError,
            value: Box::new(tval),
            body: Box::new(body),
        };
    }
    Ok(body)
}

fn topo_order_thunks(syms: &SymTable, items: Vec<(String, CoreExpr)>) -> Vec<(String, CoreExpr)> {
    let names: BTreeSet<String> = items.iter().map(|(n, _)| n.clone()).collect();
    let mut deps: Vec<BTreeSet<String>> = items
        .iter()
        .map(|(n, val)| {
            let mut fv = BTreeSet::new();
            collect_free_vars(val, &mut fv);
            fv.into_iter()
                .map(|id| syms.resolve(id).to_owned())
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
    func: SymId,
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
    syms: &mut SymTable,
    expr: CoreExpr,
    renames: &BTreeMap<String, (String, usize, Vec<String>)>,
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            if let Some((lifted, orig_arity, caps)) = renames.get(syms.resolve(func)) {
                let mut all_args: Vec<CoreExpr> =
                    caps.iter().map(|c| CoreExpr::Var(syms.intern(c))).collect();
                all_args.extend(args);
                let lifted_sym = syms.intern(lifted);
                build_saturated_call(lifted_sym, all_args, *orig_arity + caps.len(), is_tail)
            } else {
                CoreExpr::App {
                    func,
                    args,
                    is_tail,
                }
            }
        }
        CoreExpr::Var(n) => {
            if let Some((lifted, _, caps)) = renames.get(syms.resolve(n)) {
                CoreExpr::Closure {
                    func: syms.intern(lifted),
                    captures: caps.iter().map(|c| CoreExpr::Var(syms.intern(c))).collect(),
                }
            } else {
                CoreExpr::Var(n)
            }
        }
        other => other,
    })
}

fn replace_var_with_force(target: SymId, expr: CoreExpr) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::Var(n) if n == target => CoreExpr::Force(Box::new(CoreExpr::Var(n))),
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
                let name = ctx.intern(v);
                let scrut = ctx.intern(scrut_var);
                Ok(CoreExpr::Let {
                    name,
                    value: Box::new(CoreExpr::Var(scrut)),
                    body: Box::new(success),
                    purity: Purity::TotalPure,
                })
            }
        }
        Pat::Num(n) => {
            let scrut = ctx.intern(scrut_var);
            if let Ok(val) = n.parse::<i64>() {
                Ok(CoreExpr::If {
                    cond: Box::new(CoreExpr::Prim {
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        args: vec![CoreExpr::Var(scrut), CoreExpr::IntLit(val)],
                    }),
                    then_br: Box::new(success),
                    else_br: Box::new(fallback),
                })
            } else {
                Ok(CoreExpr::If {
                    cond: Box::new(CoreExpr::Prim {
                        op: PrimOp::StrEq,
                        kind: IntKind::Unresolved,
                        args: vec![CoreExpr::Var(scrut), CoreExpr::StrLit(n.clone())],
                    }),
                    then_br: Box::new(success),
                    else_br: Box::new(fallback),
                })
            }
        }
        Pat::Char(c) => {
            let scrut = ctx.intern(scrut_var);
            let code = c.chars().next().map_or(0, |ch| ch as u32 as i64);
            Ok(CoreExpr::If {
                cond: Box::new(CoreExpr::Prim {
                    op: PrimOp::Eq,
                    kind: IntKind::Unresolved,
                    args: vec![CoreExpr::Var(scrut), CoreExpr::IntLit(code)],
                }),
                then_br: Box::new(success),
                else_br: Box::new(fallback),
            })
        }
        Pat::Str(s) => {
            let scrut = ctx.intern(scrut_var);
            Ok(CoreExpr::If {
                cond: Box::new(CoreExpr::Prim {
                    op: PrimOp::StrEq,
                    kind: IntKind::Unresolved,
                    args: vec![CoreExpr::Var(scrut), CoreExpr::StrLit(s.clone())],
                }),
                then_br: Box::new(success),
                else_br: Box::new(fallback),
            })
        }
        Pat::Con { module, name, args } => {
            if name == "True" || name == "False" {
                let scrut = ctx.intern(scrut_var);
                let expected = name == "True";
                return Ok(CoreExpr::If {
                    cond: Box::new(CoreExpr::Prim {
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        args: vec![CoreExpr::Var(scrut), CoreExpr::BoolLit(expected)],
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
                        bindings.push(ctx.intern(v));
                        nested.push((v.clone(), a.clone()));
                    }
                    _ => {
                        let tmp = ctx.fresh_name("pat");
                        bindings.push(ctx.intern(&tmp));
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
            let scrut = ctx.intern(scrut_var);
            let ctor_sym = ctx.intern(name);
            Ok(CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Var(scrut)),
                alts: vec![CoreAlt {
                    tag: info.tag,
                    ctor_name: ctor_sym,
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
            let scrut = ctx.intern(scrut_var);
            let cons_sym = ctx.intern("Cons");
            let h_sym = ctx.intern(&h_var);
            let t_sym = ctx.intern(&t_var);
            Ok(CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Var(scrut)),
                alts: vec![CoreAlt {
                    tag: 1,
                    ctor_name: cons_sym,
                    bindings: vec![h_sym, t_sym],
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
                bindings.push(ctx.intern(&v));
                pairs.push(v);
            }
            let mut inner = success;
            for (v, p) in pairs.into_iter().zip(elems.iter()).rev() {
                inner = wrap_single_pat(ctx, &v, p, inner, fallback.clone())?;
            }
            let scrut = ctx.intern(scrut_var);
            let tup_sym = ctx.intern(&format!("Tuple{}", elems.len()));
            Ok(CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Var(scrut)),
                alts: vec![CoreAlt {
                    tag: 0,
                    ctor_name: tup_sym,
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
                return Ok(CoreExpr::Var(ctx.intern(name)));
            }
            if let Some(binfo) = ctx.builtins.get(&q).cloned() {
                let wrapper = ctx.ensure_builtin_wrapper(&q, binfo.arity);
                return Ok(CoreExpr::Closure {
                    func: ctx.intern(&wrapper),
                    captures: Vec::new(),
                });
            }
            if let Some(&arity) = ctx.func_arities.get(&q)
                && arity > 0
            {
                return Ok(CoreExpr::Closure {
                    func: ctx.intern(&q),
                    captures: Vec::new(),
                });
            }
            Ok(CoreExpr::Var(ctx.intern(&q)))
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
                    ctor_name: ctx.intern(name),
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
                    kind: IntKind::Unresolved,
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
                    ctor_name: ctx.intern("Cons"),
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
                    kind: IntKind::Unresolved,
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
                    kind: IntKind::Unresolved,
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
                kind: IntKind::Unresolved,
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
                        ctor_name: ctx.intern(name),
                        fields: lowered_args,
                    })
                }
                Expr::Var { module, name } => {
                    let q = qname_str(module.as_deref(), name);
                    if module.is_none() && scope.contains(name) {
                        return Ok(CoreExpr::CallClosure {
                            closure: Box::new(CoreExpr::Var(ctx.intern(name))),
                            args: lowered_args,
                            is_tail,
                        });
                    }
                    if let Some(binfo) = ctx.builtins.get(&q).cloned() {
                        if binfo.kind == BuiltinKind::Div && lowered_args.len() == 2 {
                            return Ok(CoreExpr::Prim {
                                op: PrimOp::Div,
                                kind: IntKind::Unresolved,
                                args: lowered_args,
                            });
                        }
                        if lowered_args.len() < binfo.arity {
                            let wrapper = ctx.ensure_builtin_wrapper(&q, binfo.arity);
                            return Ok(CoreExpr::Closure {
                                func: ctx.intern(&wrapper),
                                captures: lowered_args,
                            });
                        }
                        if !is_backend_builtin(&q, lowered_args.len()) {
                            // No code generator implements this pair: its value is 0 (root ADR 0163).
                            return Ok(CoreExpr::IntLit(0));
                        }
                        return Ok(CoreExpr::BuiltinCall {
                            name: ctx.intern(&q),
                            args: lowered_args,
                        });
                    }
                    if let Some(&arity) = ctx.func_arities.get(&q) {
                        let q_sym = ctx.intern(&q);
                        return Ok(build_saturated_call(q_sym, lowered_args, arity, is_tail));
                    }
                    Ok(CoreExpr::App {
                        func: ctx.intern(&q),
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
            let s_sym = ctx.intern(&s_var);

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
                                name: ctx.intern(v),
                                value: Box::new(CoreExpr::Var(s_sym)),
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
                                    Pat::Var(v) => bindings.push(ctx.intern(v)),
                                    Pat::Wild => {
                                        let w = ctx.fresh_name("wild");
                                        bindings.push(ctx.intern(&w));
                                    }
                                    _ => {
                                        let f = ctx.fresh_name(&format!("f{idx}"));
                                        bindings.push(ctx.intern(&f));
                                    }
                                }
                            }
                            case_alts.push(CoreAlt {
                                tag: info.tag,
                                ctor_name: ctx.intern(name),
                                bindings,
                                body: raw_alt_body,
                            });
                        }
                        _ => unreachable!(),
                    }
                }
                if case_alts.is_empty() {
                    return Ok(CoreExpr::Let {
                        name: s_sym,
                        value: Box::new(s_expr),
                        body: Box::new(fallback.unwrap_or(CoreExpr::IntLit(0))),
                        purity: Purity::TotalPure,
                    });
                }
                return Ok(CoreExpr::Let {
                    name: s_sym,
                    value: Box::new(s_expr),
                    body: Box::new(CoreExpr::Case {
                        scrutinee: Box::new(CoreExpr::Var(s_sym)),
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
                    let fail_sym = ctx.intern(&fail_j);
                    let fail_expr = CoreExpr::Jump {
                        name: fail_sym,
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
                        name: fail_sym,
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
                name: s_sym,
                value: Box::new(s_expr),
                body: Box::new(acc),
                purity: Purity::TotalPure,
            })
        }
        Expr::List(elems) => {
            let nil_sym = ctx.intern("Nil");
            let cons_sym = ctx.intern("Cons");
            let mut acc = CoreExpr::MakeCon {
                tag: 0,
                ctor_name: nil_sym,
                fields: Vec::new(),
            };
            for e in elems.iter().rev() {
                acc = CoreExpr::MakeCon {
                    tag: 1,
                    ctor_name: cons_sym,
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
                ctor_name: ctx.intern(&format!("Tuple{}", elems.len())),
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
                ctor_name: ctx.intern(name),
                fields: ordered,
            })
        }
        Expr::Perform { eff, op, args } => {
            let mut lowered = Vec::with_capacity(args.len());
            for a in args {
                lowered.push(lower_expr(ctx, a, scope, false)?);
            }
            Ok(CoreExpr::Perform {
                eff: eff.as_deref().map(|e| ctx.intern(e)),
                op: ctx.intern(op),
                effect_key: None,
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
                        Pat::Var(n) => ctx.intern(n),
                        _ => {
                            let tmp = ctx.fresh_name("ret");
                            ctx.intern(&tmp)
                        }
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
                params.push(ctx.intern(v));
            }
            _ => {
                let tmp = ctx.fresh_name("hp");
                hscope.insert(tmp.clone());
                params.push(ctx.intern(&tmp));
            }
        }
    }
    let body = lower_expr(ctx, &h.body, &hscope, false)?;
    let kind = classify_handler_body(&body);
    Ok(CoreHandler {
        op: ctx.intern(&h.op),
        effect_match: None,
        params,
        kind,
        body,
    })
}

fn mangle_private_decls(module: &ast::Module, mod_idx: usize) -> ast::Module {
    use std::collections::{BTreeMap, BTreeSet};

    let mut pub_names = BTreeSet::new();
    let mut all_fn_names = BTreeSet::new();
    for d in &module.decls {
        match d {
            ast::Decl::Sig(s) => {
                all_fn_names.insert(s.name.clone());
                if s.is_pub {
                    pub_names.insert(s.name.clone());
                }
            }
            ast::Decl::Eq(e) => {
                all_fn_names.insert(e.name.clone());
            }
            _ => {}
        }
    }
    let mut rename_map = BTreeMap::new();
    for name in all_fn_names {
        if !pub_names.contains(&name) {
            rename_map.insert(name.clone(), format!("__m{mod_idx}_{name}"));
        }
    }
    if rename_map.is_empty() {
        return module.clone();
    }
    let decls = module
        .decls
        .iter()
        .map(|d| match d {
            ast::Decl::Sig(s) => {
                let mut s2 = s.clone();
                if let Some(new_name) = rename_map.get(&s2.name) {
                    s2.name = new_name.clone();
                }
                ast::Decl::Sig(s2)
            }
            ast::Decl::Eq(e) => ast::Decl::Eq(rename_eq(e, &rename_map)),
            other => other.clone(),
        })
        .collect();
    ast::Module { decls }
}

fn rename_eq(
    eq: &ast::Equation,
    map: &std::collections::BTreeMap<String, String>,
) -> ast::Equation {
    let mut out = eq.clone();
    if let Some(new_name) = map.get(&out.name) {
        out.name = new_name.clone();
    }
    out.rhs = rename_rhs(&out.rhs, map);
    out.wheres = out
        .wheres
        .iter()
        .map(|b| match b {
            ast::Binding::Eq(sub) => {
                let mut sub2 = sub.clone();
                sub2.rhs = rename_rhs(&sub2.rhs, map);
                ast::Binding::Eq(sub2)
            }
            other => other.clone(),
        })
        .collect();
    out
}

fn rename_rhs(rhs: &ast::Rhs, map: &std::collections::BTreeMap<String, String>) -> ast::Rhs {
    match rhs {
        ast::Rhs::Plain(e) => ast::Rhs::Plain(rename_expr(e, map)),
        ast::Rhs::Guarded(gs) => ast::Rhs::Guarded(
            gs.iter()
                .map(|g| ast::GuardBranch {
                    cond: g.cond.as_ref().map(|c| rename_expr(c, map)),
                    body: rename_expr(&g.body, map),
                    wheres: g.wheres.clone(),
                })
                .collect(),
        ),
    }
}

fn rename_expr(expr: &ast::Expr, map: &std::collections::BTreeMap<String, String>) -> ast::Expr {
    match expr {
        ast::Expr::Var { module: None, name } => ast::Expr::Var {
            module: None,
            name: map.get(name).cloned().unwrap_or_else(|| name.clone()),
        },
        ast::Expr::Neg(e) => ast::Expr::Neg(Box::new(rename_expr(e, map))),
        ast::Expr::Bin { op, left, right } => ast::Expr::Bin {
            op: op.clone(),
            left: Box::new(rename_expr(left, map)),
            right: Box::new(rename_expr(right, map)),
        },
        ast::Expr::App { func, args } => ast::Expr::App {
            func: Box::new(rename_expr(func, map)),
            args: args.iter().map(|a| rename_expr(a, map)).collect(),
        },
        ast::Expr::Ternary {
            cond,
            then_br,
            else_br,
        } => ast::Expr::Ternary {
            cond: Box::new(rename_expr(cond, map)),
            then_br: Box::new(rename_expr(then_br, map)),
            else_br: Box::new(rename_expr(else_br, map)),
        },
        ast::Expr::Case { scrutinee, alts } => ast::Expr::Case {
            scrutinee: Box::new(rename_expr(scrutinee, map)),
            alts: alts
                .iter()
                .map(|a| ast::Alt {
                    pat: a.pat.clone(),
                    rhs: rename_rhs(&a.rhs, map),
                    wheres: a.wheres.clone(),
                })
                .collect(),
        },
        ast::Expr::List(es) => ast::Expr::List(es.iter().map(|e| rename_expr(e, map)).collect()),
        ast::Expr::Tuple(es) => ast::Expr::Tuple(es.iter().map(|e| rename_expr(e, map)).collect()),
        ast::Expr::Rec {
            module,
            name,
            fields,
        } => ast::Expr::Rec {
            module: module.clone(),
            name: name.clone(),
            fields: fields
                .iter()
                .map(|(k, e)| (k.clone(), rename_expr(e, map)))
                .collect(),
        },
        ast::Expr::Perform { eff, op, args } => ast::Expr::Perform {
            eff: eff.clone(),
            op: op.clone(),
            args: args.iter().map(|a| rename_expr(a, map)).collect(),
        },
        ast::Expr::Handle {
            body,
            handlers,
            ret,
        } => ast::Expr::Handle {
            body: Box::new(rename_expr(body, map)),
            handlers: handlers
                .iter()
                .map(|h| ast::HandlerClause {
                    op: h.op.clone(),
                    pats: h.pats.clone(),
                    body: rename_expr(&h.body, map),
                })
                .collect(),
            ret: ret.as_ref().map(|r| {
                Box::new(ast::ReturnClause {
                    pat: r.pat.clone(),
                    body: rename_expr(&r.body, map),
                })
            }),
        },
        ast::Expr::Resume(e) => ast::Expr::Resume(Box::new(rename_expr(e, map))),
        ast::Expr::Assume { pred, body } => ast::Expr::Assume {
            pred: Box::new(rename_expr(pred, map)),
            body: Box::new(rename_expr(body, map)),
        },
        other => other.clone(),
    }
}
