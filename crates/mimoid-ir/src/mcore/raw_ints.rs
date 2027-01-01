//! Finds the variables that surely hold a raw 64-bit integer (root ADR 0170).
//!
//! An exact integer operation may stop the program with a numeric overflow, while a raw one
//! wraps. mCore variables carry no type, so the purity inference asks this module which of the
//! two an `Add`, `Sub`, or `Mul` is; anything not listed here counts as exact.

use super::*;
use crate::exact::exact_builtin;

/// Variables and functions whose value is surely a raw 64-bit integer, a boolean, or a tag.
#[derive(Debug, Clone, Default)]
pub(super) struct RawInts {
    vars: BTreeSet<SymId>,
    funcs: Rc<BTreeSet<SymId>>,
    /// The builtins of the function that surely do not stop the program, when known.
    total_builtins: BTreeSet<SymId>,
    everything: bool,
}

/// What a variable is bound to.
#[derive(Clone, Copy)]
enum Source<'a> {
    Raw,
    Value(&'a CoreExpr),
    Other,
}

/// Interned names of the functions declared to return a raw integer.
pub(super) fn raw_int_funcs(program: &mut CoreProgram) -> Rc<BTreeSet<SymId>> {
    let syms = &mut program.syms;
    Rc::new(
        program
            .funcs
            .iter()
            .filter(|f| f.ret_type == ValType::Scalar)
            .map(|f| syms.intern(&f.name))
            .collect(),
    )
}

/// The builtins called in `expr` that surely do not stop the program: all but the exact ones.
fn total_builtins(expr: &CoreExpr, syms: &SymTable) -> BTreeSet<SymId> {
    let mut found = BTreeSet::new();
    walk_exprs(expr, &mut |e| {
        if let CoreExpr::BuiltinCall { name, args } = e
            && exact_builtin(syms.resolve(*name), args.len()).is_none()
        {
            found.insert(*name);
        }
    });
    found
}

impl RawInts {
    /// Collects the raw variables of `func`. A name bound more than once is raw only when every
    /// binding is.
    pub(super) fn of_func(
        func: &CoreFunc,
        syms: &SymTable,
        ctors: &SymIdMap<CtorInfo>,
        funcs: &Rc<BTreeSet<SymId>>,
    ) -> Self {
        let mut sources: Vec<(SymId, Source<'_>)> = func
            .params
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let source = if func.param_types.get(i) == Some(&ValType::Scalar) {
                    Source::Raw
                } else {
                    Source::Other
                };
                syms.get(p).map(|id| (id, source))
            })
            .collect();
        let mut joins: BTreeMap<SymId, &[SymId]> = BTreeMap::new();
        walk_exprs(&func.body, &mut |e| {
            if let CoreExpr::Join { name, params, .. } = e {
                joins.insert(*name, params);
            }
        });
        walk_exprs(&func.body, &mut |e| {
            collect_sources(e, ctors, &joins, &mut sources);
        });

        let mut raw = Self {
            vars: sources.iter().map(|&(id, _)| id).collect(),
            funcs: Rc::clone(funcs),
            total_builtins: total_builtins(&func.body, syms),
            everything: false,
        };
        // Bindings come outermost first, so one round settles a chain of `Let`s.
        loop {
            let before = raw.vars.len();
            for &(id, source) in &sources {
                let stays = match source {
                    Source::Raw => true,
                    Source::Value(e) => raw.is_raw(e),
                    Source::Other => false,
                };
                if !stays {
                    raw.vars.remove(&id);
                }
            }
            if raw.vars.len() == before {
                return raw;
            }
        }
    }

    /// Knows only the builtins of `expr`, and no raw variable.
    pub(super) fn of_builtins(expr: &CoreExpr, syms: &SymTable) -> Self {
        Self {
            total_builtins: total_builtins(expr, syms),
            ..Self::default()
        }
    }

    /// Treats every operand as raw. Only for dropping an unused value, which may skip an
    /// overflow (root ADR 0170).
    pub(super) fn everything() -> Self {
        Self {
            everything: true,
            ..Self::default()
        }
    }

    /// Whether the builtin `name`, called with arguments, may stop the program: the exact ones
    /// do on a result above the limit (root ADR 0185).
    pub(super) fn may_stop(&self, name: SymId) -> bool {
        !self.everything && !self.total_builtins.contains(&name)
    }

    /// Returns `true` when `expr` surely evaluates to a raw integer.
    pub(super) fn is_raw(&self, expr: &CoreExpr) -> bool {
        if self.everything {
            return true;
        }
        match expr {
            CoreExpr::IntLit(_) | CoreExpr::BoolLit(_) => true,
            CoreExpr::Var(v) => self.vars.contains(v),
            CoreExpr::Prim { op, args, .. } => match op {
                PrimOp::Add | PrimOp::Sub | PrimOp::Mul | PrimOp::Neg => {
                    args.iter().all(|a| self.is_raw(a))
                }
                _ => op.returns_raw_int(),
            },
            CoreExpr::App { func, .. } => self.funcs.contains(func),
            CoreExpr::Let { body, .. }
            | CoreExpr::LetThunk { body, .. }
            | CoreExpr::LetRec { body, .. }
            | CoreExpr::Assume { body, .. } => self.is_raw(body),
            CoreExpr::Join { body, cont, .. } => self.is_raw(body) && self.is_raw(cont),
            // A jump never returns; the join body decides the value.
            CoreExpr::Jump { .. } | CoreExpr::Throw(_) => true,
            CoreExpr::If {
                then_br, else_br, ..
            } => self.is_raw(then_br) && self.is_raw(else_br),
            CoreExpr::Case { alts, default, .. } => {
                alts.iter().all(|a| self.is_raw(&a.body))
                    && default.as_deref().is_none_or(|d| self.is_raw(d))
            }
            _ => false,
        }
    }
}

fn collect_sources<'a>(
    expr: &'a CoreExpr,
    ctors: &SymIdMap<CtorInfo>,
    joins: &BTreeMap<SymId, &'a [SymId]>,
    out: &mut Vec<(SymId, Source<'a>)>,
) {
    match expr {
        CoreExpr::Let { name, value, .. } => out.push((*name, Source::Value(value))),
        CoreExpr::LetThunk { name, .. } => out.push((*name, Source::Other)),
        CoreExpr::LetRec { bindings, .. } => {
            out.extend(bindings.iter().map(|b| (b.name, Source::Other)));
        }
        CoreExpr::Jump { name, args } => {
            if let Some(params) = joins.get(name) {
                out.extend(params.iter().zip(args).map(|(&p, a)| (p, Source::Value(a))));
            }
        }
        CoreExpr::Case { alts, .. } => {
            for alt in alts {
                let types = ctors.get(alt.ctor_name).map(|c| c.field_types.as_slice());
                out.extend(alt.bindings.iter().enumerate().map(|(i, &b)| {
                    let ty = types.and_then(|t| t.get(i));
                    let source = if ty == Some(&ValType::Scalar) {
                        Source::Raw
                    } else {
                        Source::Other
                    };
                    (b, source)
                }));
            }
        }
        CoreExpr::Handle { handlers, ret, .. } => {
            for h in handlers {
                out.extend(h.params.iter().map(|&p| (p, Source::Other)));
            }
            if let Some((v, _)) = ret {
                out.push((*v, Source::Other));
            }
        }
        CoreExpr::TryCatch { catch_var, .. } => out.push((*catch_var, Source::Other)),
        _ => {}
    }
}

/// Calls `f` on `expr` and every expression below it.
pub(super) fn walk_exprs<'a>(expr: &'a CoreExpr, f: &mut impl FnMut(&'a CoreExpr)) {
    f(expr);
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
        | CoreExpr::MakeEffectWitness { .. } => {}
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::RecordSet {
            record: value,
            value: body,
            ..
        }
        | CoreExpr::Join {
            body: value,
            cont: body,
            ..
        }
        | CoreExpr::While { cond: value, body }
        | CoreExpr::TryCatch {
            body: value,
            handler: body,
            ..
        } => {
            walk_exprs(value, f);
            walk_exprs(body, f);
        }
        CoreExpr::LetRec { bindings, body } => {
            for b in bindings {
                walk_exprs(&b.value, f);
            }
            walk_exprs(body, f);
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Throw(e)
        | CoreExpr::Assume { body: e, .. }
        | CoreExpr::RecordGet { record: e, .. } => walk_exprs(e, f),
        CoreExpr::Jump { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => {
            for a in args {
                walk_exprs(a, f);
            }
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            walk_exprs(closure, f);
            for a in args {
                walk_exprs(a, f);
            }
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            walk_exprs(scrutinee, f);
            for a in alts {
                walk_exprs(&a.body, f);
            }
            if let Some(d) = default {
                walk_exprs(d, f);
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            walk_exprs(cond, f);
            walk_exprs(then_br, f);
            walk_exprs(else_br, f);
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            walk_exprs(body, f);
            for h in handlers {
                walk_exprs(&h.body, f);
            }
            if let Some((_, r)) = ret {
                walk_exprs(r, f);
            }
        }
        CoreExpr::RecordMake { fields } => {
            for (_, v) in fields {
                walk_exprs(v, f);
            }
        }
    }
}
