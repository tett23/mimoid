use super::*;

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

pub(super) fn count_resumes(expr: &CoreExpr) -> usize {
    count_resumes_in(expr, &mut Vec::new())
}

fn count_resumes_in(expr: &CoreExpr, joins: &mut Vec<(SymId, usize)>) -> usize {
    match expr {
        CoreExpr::Resume(e) => 1 + count_resumes_in(e, joins),
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            count_resumes_in(value, joins) + count_resumes_in(body, joins)
        }
        // A path runs a join body only through a jump to it.
        CoreExpr::Join {
            name, body, cont, ..
        } => {
            let n = count_resumes_in(body, joins);
            joins.push((*name, n));
            let total = count_resumes_in(cont, joins);
            joins.pop();
            total
        }
        CoreExpr::Jump { name, args } => {
            let target = joins
                .iter()
                .rev()
                .find(|(j, _)| j == name)
                .map_or(0, |(_, n)| *n);
            target
                + args
                    .iter()
                    .map(|e| count_resumes_in(e, joins))
                    .sum::<usize>()
        }
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .map(|b| count_resumes_in(&b.value, joins))
                .sum::<usize>()
                + count_resumes_in(body, joins)
        }
        CoreExpr::Force(e) | CoreExpr::Assume { body: e, .. } => count_resumes_in(e, joins),
        CoreExpr::Throw(e) => count_resumes_in(e, joins),
        CoreExpr::While { cond, body } => {
            count_resumes_in(cond, joins) + count_resumes_in(body, joins)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            count_resumes_in(body, joins) + count_resumes_in(handler, joins)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => args.iter().map(|e| count_resumes_in(e, joins)).sum(),
        CoreExpr::CallClosure { closure, args, .. } => {
            count_resumes_in(closure, joins)
                + args
                    .iter()
                    .map(|e| count_resumes_in(e, joins))
                    .sum::<usize>()
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            count_resumes_in(cond, joins)
                + count_resumes_in(then_br, joins).max(count_resumes_in(else_br, joins))
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            count_resumes_in(scrutinee, joins)
                + alts
                    .iter()
                    .map(|a| &a.body)
                    .chain(default.as_deref())
                    .map(|e| count_resumes_in(e, joins))
                    .max()
                    .unwrap_or(0)
        }
        CoreExpr::Handle { body, ret, .. } => {
            count_resumes_in(body, joins)
                + ret.as_ref().map_or(0, |(_, r)| count_resumes_in(r, joins))
        }
        _ => 0,
    }
}

/// Infers the purity of `expr`. Every variable counts as a possible exact integer, so an
/// `Add`, `Sub`, or `Mul` of one is `PartialPure` (root ADR 0170).
pub fn infer_expr_purity(expr: &CoreExpr) -> Purity {
    infer_expr_purity_with_raw(expr, &RawInts::default())
}

/// Like [`infer_expr_purity`], knowing the names of the builtins (root ADR 0185).
pub(crate) fn infer_expr_purity_with_syms(expr: &CoreExpr, syms: &SymTable) -> Purity {
    infer_expr_purity_with_raw(expr, &RawInts::of_builtins(expr, syms))
}

/// Like [`infer_expr_purity`], knowing which variables hold raw integers (root ADR 0170).
pub(super) fn infer_expr_purity_with_raw(expr: &CoreExpr, raw: &RawInts) -> Purity {
    infer_expr_purity_with_funcs(expr, PurityEnv { funcs: None, raw })
}

/// Purities of the program's functions, for the interprocedural pass.
#[derive(Clone, Copy)]
pub(super) struct FuncPurities<'a> {
    expr_syms: &'a SymTable,
    fn_syms: &'a RefSymTable<'a>,
    purities: &'a [Purity],
    non_rec_funcs: &'a BitSet,
}

#[derive(Clone, Copy)]
pub(super) struct PurityEnv<'a> {
    funcs: Option<FuncPurities<'a>>,
    raw: &'a RawInts,
}

pub(super) fn infer_expr_purity_with_funcs(expr: &CoreExpr, ctx: PurityEnv<'_>) -> Purity {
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
        | CoreExpr::MakeEffectWitness { .. }
        | CoreExpr::Closure { .. } => Purity::TotalPure,
        CoreExpr::Prim { op, args, .. } => {
            let mut p = if matches!(
                op,
                PrimOp::RefNew
                    | PrimOp::RefGet
                    | PrimOp::RefSet
                    | PrimOp::ArrayNew
                    | PrimOp::ArrayGet
                    | PrimOp::ArraySet
                    | PrimOp::ArrayUnshare
                    | PrimOp::BytesNew
                    | PrimOp::BytesGet
                    | PrimOp::BytesSet
                    | PrimOp::BytesCopy
                    | PrimOp::BytesGetU32
                    | PrimOp::BytesSetU32
                    | PrimOp::BytesFill
                    | PrimOp::ExactNew
                    | PrimOp::ExactSetWord
                    | PrimOp::ExactFinish
                    | PrimOp::ExactToStr
                    | PrimOp::ExactFailed
            ) {
                Purity::MutOrHostEffect
            } else if matches!(op, PrimOp::Div | PrimOp::Mod | PrimOp::UDiv | PrimOp::UMod)
                || (matches!(op, PrimOp::Add | PrimOp::Sub | PrimOp::Mul)
                    && !args.iter().all(|a| ctx.raw.is_raw(a)))
            {
                // An exact operation may stop the program (root ADR 0170).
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
        // A request evaluates the thunk, which may stop (root ADR 0473).
        CoreExpr::Force(e) if !is_whnf_expr(e) => {
            Purity::PartialPure.max(infer_expr_purity_with_funcs(e, ctx))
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
        // Every zero-argument builtin in `BACKEND_BUILTINS` stops the program (root ADR 0163,
        // 0170).
        CoreExpr::BuiltinCall { args, .. } if args.is_empty() => Purity::PartialPure,
        CoreExpr::BuiltinCall { name, args } => {
            let own = if ctx.raw.may_stop(*name) {
                Purity::PartialPure
            } else {
                Purity::TotalPure
            };
            args.iter()
                .fold(own, |acc, a| acc.max(infer_expr_purity_with_funcs(a, ctx)))
        }
        CoreExpr::MakeCon { fields, .. } => fields.iter().fold(Purity::TotalPure, |acc, f| {
            acc.max(infer_expr_purity_with_funcs(f, ctx))
        }),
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
            let callee_p = if let Some(FuncPurities {
                expr_syms,
                fn_syms,
                purities,
                non_rec_funcs,
            }) = ctx.funcs
                && let Some(id) = fn_syms.get(expr_syms.resolve(*func))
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

pub(super) fn propagate_interprocedural_purity(program: &mut CoreProgram) {
    if program.funcs.is_empty() {
        return;
    }
    let raw_funcs = raw_int_funcs(program);
    let raws: Vec<RawInts> = program
        .funcs
        .iter()
        .map(|f| RawInts::of_func(f, &program.syms, &program.ctors, &raw_funcs))
        .collect();
    let mut fn_syms = RefSymTable::with_capacity(program.funcs.len());
    for f in &program.funcs {
        fn_syms.intern(&f.name);
    }
    let n = fn_syms.len();
    let mut adj = vec![Vec::new(); n];
    let mut purities = vec![Purity::TotalPure; n];
    let mut seen_edges = BitSet::with_bits(n);
    let mut func_ids = Vec::with_capacity(program.funcs.len());
    for (f, raw) in program.funcs.iter().zip(&raws) {
        let id = fn_syms.get(&f.name).expect("interned").as_usize();
        func_ids.push(id);
        seen_edges.clear();
        adj[id].clear();
        collect_app_target_ids(
            &f.body,
            &program.syms,
            &fn_syms,
            &mut seen_edges,
            &mut adj[id],
        );
        purities[id] = infer_expr_purity_with_raw(&f.body, raw);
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
            let next_p = infer_expr_purity_with_funcs(
                &f.body,
                PurityEnv {
                    funcs: Some(FuncPurities {
                        expr_syms: &program.syms,
                        fn_syms: &fn_syms,
                        purities: &purities,
                        non_rec_funcs: &non_rec_funcs,
                    }),
                    raw: &raws[idx],
                },
            );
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
