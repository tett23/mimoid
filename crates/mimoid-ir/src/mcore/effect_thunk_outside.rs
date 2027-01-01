//! Requests outside the handlers of an effectful thunk (ADR 0472).
//!
//! A request that selects the evaluation by a tag gets every operation that one of the thunks
//! performs. The operation would then leave the program where only a plain value can come. This
//! pass makes a copy of a function for the calls that no handler of such an operation encloses.
//! The copy stops when it really performs the operation.

use super::effect_thunks::{Build, let_effect, take};
use super::effects::Performed;
use super::*;
use crate::builtins::UNSUPPORTED_BUILTIN;

type Ops = BTreeSet<String>;

struct Outside<'a> {
    performed: &'a Performed,
    /// The functions that the program enters without a handler. They keep their names.
    entries: BTreeMap<SymId, Ops>,
    /// Functions with one value for the whole program, which no handler can change.
    cafs: BTreeSet<SymId>,
    /// The number of operands of each operation.
    operands: BTreeMap<SymId, usize>,
    /// The copies, by the operations that have no handler there.
    copies: BTreeMap<(SymId, Ops), SymId>,
    queue: Vec<(SymId, Ops, SymId)>,
    /// The operations of the closures that the current function may call.
    closure_ops: Ops,
    b: Build<'a>,
}

fn is_entry(program: &CoreProgram, f: &CoreFunc) -> bool {
    f.is_pub
        || f.name == "main"
        || f.name == "mimoid_entry"
        || program.cafs.iter().any(|c| c.func == f.name)
}

/// The operations that each function performs when `dispatchers` perform none.
fn certain_ops(program: &mut CoreProgram, dispatchers: &BTreeSet<SymId>) -> Vec<Ops> {
    let syms = &program.syms;
    let is_dispatcher = |f: &CoreFunc| syms.get(&f.name).is_some_and(|s| dispatchers.contains(&s));
    let mut bodies = Vec::new();
    for (i, f) in program.funcs.iter_mut().enumerate() {
        if is_dispatcher(f) {
            bodies.push((i, std::mem::replace(&mut f.body, CoreExpr::UnitLit)));
        }
    }
    let info = Performed::of(program);
    for (i, body) in bodies {
        program.funcs[i].body = body;
    }
    info.ops
}

pub(super) fn stop_outside_handlers(
    program: &mut CoreProgram,
    dispatchers: &BTreeSet<SymId>,
    fresh: &mut usize,
) {
    let info = Performed::of(program);
    let index = |f: &CoreFunc| info.fn_syms.get(&f.name).map(SymId::as_usize);
    let reaches = |f: &CoreFunc| index(f).is_some_and(|i| !info.ops[i].is_empty());
    if !program
        .funcs
        .iter()
        .any(|f| reaches(f) && is_entry(program, f))
    {
        return;
    }
    let certain = certain_ops(program, dispatchers);
    let mut entries = BTreeMap::new();
    for f in program.funcs.iter().filter(|f| is_entry(program, f)) {
        let Some(i) = index(f) else { continue };
        let ops: Ops = info.ops[i].difference(&certain[i]).cloned().collect();
        if !ops.is_empty()
            && let Some(name) = program.syms.get(&f.name)
        {
            entries.insert(name, ops);
        }
    }
    if entries.is_empty() {
        return;
    }
    let originals: BTreeMap<SymId, CoreFunc> = program
        .funcs
        .iter()
        .filter(|f| reaches(f))
        .filter_map(|f| Some((program.syms.get(&f.name)?, f.clone())))
        .collect();
    let mut operands = BTreeMap::new();
    for f in &program.funcs {
        walk_exprs(&f.body, &mut |e| {
            if let CoreExpr::Perform { op, args, .. } = e {
                operands.insert(*op, args.len());
            }
        });
    }
    let mut outside = Outside {
        queue: entries
            .iter()
            .map(|(f, ops)| (*f, ops.clone(), *f))
            .collect(),
        performed: &info,
        entries,
        cafs: program
            .cafs
            .iter()
            .filter_map(|c| program.syms.get(&c.func))
            .collect(),
        operands,
        copies: BTreeMap::new(),
        closure_ops: Ops::new(),
        b: Build {
            syms: &mut program.syms,
            fresh,
        },
    };
    // A call or a closure under the handlers needs the function that still performs.
    for f in &mut program.funcs {
        f.body = outside.expr(take(&mut f.body), &Ops::new());
    }
    let mut made = BTreeMap::new();
    while let Some((func, ops, name)) = outside.queue.pop() {
        let f = &originals[&func];
        outside.closure_ops = outside.ops_of_closures(&f.name);
        let body = outside.expr(f.body.clone(), &ops);
        let copy = CoreFunc {
            name: outside.b.syms.resolve(name).to_owned(),
            is_pub: f.is_pub && name == func,
            body,
            ..f.clone()
        };
        made.insert(name, copy);
    }
    for f in &mut program.funcs {
        if let Some(name) = program.syms.get(&f.name)
            && let Some(copy) = made.remove(&name)
        {
            *f = copy;
        }
    }
    program.funcs.extend(made.into_values());
    // Without this a function that only the copies replace would still perform with no handler.
    // The other functions stay, because later passes call some of them by name.
    let replaced: BTreeSet<String> = originals.into_values().map(|f| f.name).collect();
    prune_unreachable_funcs_except(program, |f| !replaced.contains(&f.name));
}

impl Outside<'_> {
    fn ops_of(&self, func: SymId) -> Option<&Ops> {
        {
            let id = self.performed.fn_syms.get(self.b.syms.resolve(func))?;
            Some(&self.performed.ops[id.as_usize()]).filter(|ops| !ops.is_empty())
        }
    }

    fn ops_of_closures(&self, func: &str) -> Ops {
        let Some(id) = self.performed.fn_syms.get(func) else {
            return Ops::new();
        };
        self.performed.closure_targets[id.as_usize()]
            .iter()
            .flat_map(|t| self.performed.ops[t].iter().cloned())
            .collect()
    }

    /// The name of `func` where the operations `outside` have no handler.
    fn named(&mut self, func: SymId, outside: &Ops) -> SymId {
        let Some(performs) = self.ops_of(func).filter(|_| !self.cafs.contains(&func)) else {
            return func;
        };
        let ops: Ops = performs.intersection(outside).cloned().collect();
        let is_entry = self.entries.get(&func);
        if is_entry == Some(&ops) || (ops.is_empty() && is_entry.is_none()) {
            return func;
        }
        if let Some(name) = self.copies.get(&(func, ops.clone())) {
            return *name;
        }
        let name = format!("{}__et_", self.b.syms.resolve(func));
        let name = self.b.fresh(&name);
        self.copies.insert((func, ops.clone()), name);
        self.queue.push((func, ops, name));
        name
    }

    fn stop(&mut self) -> CoreExpr {
        let name = self.b.syms.intern(UNSUPPORTED_BUILTIN);
        // `Throw` marks the call as an effect, as `lower_frontend_expr` does.
        CoreExpr::Throw(Box::new(CoreExpr::BuiltinCall { name, args: vec![] }))
    }

    /// `e`, where the operations `outside` have no handler.
    fn expr(&mut self, e: CoreExpr, outside: &Ops) -> CoreExpr {
        match e {
            CoreExpr::App {
                func,
                args,
                is_tail,
            } => CoreExpr::App {
                func: self.named(func, outside),
                args: self.each(args, outside),
                is_tail,
            },
            // The place of the call is not known here.
            CoreExpr::Closure { func, captures } => CoreExpr::Closure {
                func: self.named(func, &Ops::new()),
                captures: self.each(captures, outside),
            },
            CoreExpr::Perform { op, args, .. } if outside.contains(self.b.syms.resolve(op)) => {
                let args = self.each(args, outside);
                let stop = self.stop();
                args.into_iter().rev().fold(stop, |e, a| self.b.seq(a, e))
            }
            CoreExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                let syms = &*self.b.syms;
                let handled: BTreeSet<&str> = handlers.iter().map(|h| syms.resolve(h.op)).collect();
                let inside = outside
                    .iter()
                    .filter(|op| !handled.contains(op.as_str()))
                    .cloned()
                    .collect();
                CoreExpr::Handle {
                    body: Box::new(self.expr(*body, &inside)),
                    handlers: handlers
                        .into_iter()
                        .map(|h| CoreHandler {
                            body: self.expr(h.body, outside),
                            ..h
                        })
                        .collect(),
                    ret: ret.map(|(name, e)| (name, Box::new(self.expr(*e, outside)))),
                }
            }
            CoreExpr::CallClosure {
                closure,
                args,
                is_tail,
            } => {
                let closure = self.expr(*closure, outside);
                let args = self.each(args, outside);
                let ops: Ops = self.closure_ops.intersection(outside).cloned().collect();
                if ops.is_empty() {
                    return CoreExpr::CallClosure {
                        closure: Box::new(closure),
                        args,
                        is_tail,
                    };
                }
                self.stop_around(closure, args, &ops)
            }
            other => map_expr_children(other, &mut |c| self.expr(c, outside)),
        }
    }

    fn each(&mut self, es: Vec<CoreExpr>, outside: &Ops) -> Vec<CoreExpr> {
        es.into_iter().map(|e| self.expr(e, outside)).collect()
    }

    /// A call of a closure that performs for its handler. The handler here stops.
    fn stop_around(&mut self, closure: CoreExpr, args: Vec<CoreExpr>, ops: &Ops) -> CoreExpr {
        let mut lets = Vec::new();
        let mut operands: Vec<CoreExpr> = std::iter::once(closure)
            .chain(args)
            .map(|a| {
                let name = self.b.fresh("__et_a_");
                lets.push((name, a));
                CoreExpr::Var(name)
            })
            .collect();
        let closure = Box::new(operands.remove(0));
        let handlers = ops
            .iter()
            .map(|op| {
                let op = self.b.syms.intern(op);
                let count = self.operands.get(&op).copied().unwrap_or(0);
                CoreHandler {
                    op,
                    effect_match: None,
                    params: (0..count).map(|_| self.b.fresh("__et_i_")).collect(),
                    kind: HandlerKind::TailResumptive,
                    body: CoreExpr::Resume(Box::new(self.stop())),
                }
            })
            .collect();
        let handle = CoreExpr::Handle {
            body: Box::new(CoreExpr::CallClosure {
                closure,
                args: operands,
                is_tail: false,
            }),
            handlers,
            ret: None,
        };
        lets.into_iter()
            .rev()
            .fold(handle, |body, (name, value)| let_effect(name, value, body))
    }
}
