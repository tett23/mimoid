use super::*;

pub(super) fn specialize_typeclasses(program: &mut CoreProgram, stats: &mut OptimizationStats) {
    let mut instance_methods: BTreeMap<SymId, SymId> = BTreeMap::new();
    for f in &program.funcs {
        let parts: Vec<&str> = f.name.split('$').collect();
        if parts.len() == 3 {
            let method_id = program.syms.intern(parts[2]);
            let target_id = program.syms.intern(&f.name);
            instance_methods.insert(method_id, target_id);
        }
    }

    if instance_methods.is_empty() {
        return;
    }

    let mut constrained_names: BTreeSet<String> = BTreeSet::new();
    let mut constrained_spec_map: BTreeMap<SymId, SymId> = BTreeMap::new();
    for f in &program.funcs {
        if !f.constraints.is_empty() {
            let cname = f.name.clone();
            let cid = program.syms.intern(&cname);
            let spec_name = format!("{cname}__1spec_Int");
            let spec_id = program.syms.intern(&spec_name);
            constrained_names.insert(cname);
            constrained_spec_map.insert(cid, spec_id);
        }
    }

    let mut new_specs = Vec::new();
    for cname in &constrained_names {
        if let Some(orig) = program.funcs.iter().find(|f| &f.name == cname) {
            let mut spec = orig.clone();
            spec.name = format!("{cname}__1spec_Int");
            spec.constraints.clear();
            spec.body = rewrite_method_calls(spec.body, &instance_methods);
            stats.dicts_eliminated += 1;
            new_specs.push(spec);
        }
    }

    for func in &mut program.funcs {
        let body = std::mem::replace(&mut func.body, CoreExpr::UnitLit);
        let body = if constrained_spec_map.is_empty() {
            body
        } else {
            rewrite_constrained_calls(body, &constrained_spec_map)
        };
        func.body = rewrite_method_calls(body, &instance_methods);
    }

    program
        .funcs
        .retain(|f| !constrained_names.contains(&f.name));
    program.funcs.extend(new_specs);
    program.rebuild_func_index();
}

pub(super) fn rewrite_method_calls(expr: CoreExpr, methods: &BTreeMap<SymId, SymId>) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            let target = methods.get(&func).copied().unwrap_or(func);
            CoreExpr::App {
                func: target,
                args,
                is_tail,
            }
        }
        other => other,
    })
}

pub(super) fn rewrite_constrained_calls(
    expr: CoreExpr,
    constrained: &BTreeMap<SymId, SymId>,
) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => {
            if let Some(&spec_id) = constrained.get(&func) {
                CoreExpr::App {
                    func: spec_id,
                    args,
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

pub fn collect_free_vars(expr: &CoreExpr, out: &mut BTreeSet<SymId>) {
    match expr {
        CoreExpr::Var(v) => {
            out.insert(*v);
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
        | CoreExpr::Jump { args, .. } => {
            for a in args {
                collect_free_vars(a, out);
            }
        }
        CoreExpr::Perform {
            effect_key, args, ..
        } => {
            for arg in args {
                collect_free_vars(arg, out);
            }
            if let Some(key) = effect_key {
                collect_key_free_vars(key, out);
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
                if let Some(matcher) = &h.effect_match {
                    collect_match_free_vars(matcher, &mut hfv);
                }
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
        | CoreExpr::Erased
        | CoreExpr::MakeEffectWitness { .. } => {}
    }
}

pub fn collect_free_vars_and_calls(
    expr: &CoreExpr,
    fv: &mut BTreeSet<SymId>,
    calls: &mut BTreeSet<SymId>,
) {
    collect_free_vars(expr, fv);
    collect_app_targets(expr, calls);
}

pub(super) fn collect_app_targets(expr: &CoreExpr, calls: &mut BTreeSet<SymId>) {
    match expr {
        CoreExpr::App { func, args, .. } => {
            calls.insert(*func);
            for a in args {
                collect_app_targets(a, calls);
            }
        }
        CoreExpr::Closure { func, captures } => {
            calls.insert(*func);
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
        | CoreExpr::Erased
        | CoreExpr::MakeEffectWitness { .. } => {}
    }
}

pub(super) fn collect_app_target_ids(
    root: &CoreExpr,
    syms: &SymTable,
    fn_syms: &RefSymTable<'_>,
    seen: &mut BitSet,
    out: &mut Vec<SymId>,
) {
    let mut stack: Vec<&CoreExpr> = vec![root];
    while let Some(expr) = stack.pop() {
        match expr {
            CoreExpr::App { func, args, .. } => {
                if let Some(id) = fn_syms.get(syms.resolve(*func))
                    && seen.insert(id.as_usize())
                {
                    out.push(id);
                }
                stack.extend(args);
            }
            CoreExpr::Closure { func, captures } => {
                if let Some(id) = fn_syms.get(syms.resolve(*func))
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
            | CoreExpr::Erased
            | CoreExpr::MakeEffectWitness { .. } => {}
        }
    }
}

pub(super) fn is_recursive_in_graph_id(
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

pub(super) fn occurs_in_expr(target: SymId, expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::Var(v) => *v == target,
        CoreExpr::Let {
            name, value, body, ..
        }
        | CoreExpr::LetThunk {
            name, value, body, ..
        } => occurs_in_expr(target, value) || (*name != target && occurs_in_expr(target, body)),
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
            occurs_in_expr(target, body)
                || (*catch_var != target && occurs_in_expr(target, handler))
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            occurs_in_expr(target, scrutinee)
                || alts
                    .iter()
                    .any(|alt| !alt.bindings.contains(&target) && occurs_in_expr(target, &alt.body))
                || default
                    .as_deref()
                    .is_some_and(|d| occurs_in_expr(target, d))
        }
        CoreExpr::Join {
            params, body, cont, ..
        } => {
            (!params.contains(&target) && occurs_in_expr(target, body))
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
                || handlers
                    .iter()
                    .any(|h| !h.params.contains(&target) && occurs_in_expr(target, &h.body))
                || ret
                    .as_ref()
                    .is_some_and(|(v, b)| *v != target && occurs_in_expr(target, b))
        }
        CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased
        | CoreExpr::MakeEffectWitness { .. } => false,
    }
}
