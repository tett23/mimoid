use super::*;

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

pub(super) fn collect_expr_ctors_iter<'a>(root: &'a CoreExpr, out: &mut BTreeSet<String>) {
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

pub(super) fn prune_unreachable_funcs(program: &mut CoreProgram) {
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

pub(super) fn collect_func_refs_iter<'a>(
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
