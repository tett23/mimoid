//! Clauses that resume from a thunk or a closure (ADR 0483).
//!
//! `Resume` has a meaning only in the code of its clause, but a thunk and a closure run in functions
//! of their own. Such a clause takes its resumption as a closure for them to call.

use super::effect_thunks::{Build, case, free_vars, internal_func, program_has, take};
use super::*;

/// Gives the clauses that resume from a thunk or a closure their resumptions. Returns the variables
/// that hold one.
pub(super) fn capture_resumptions(program: &mut CoreProgram, fresh: &mut usize) -> BTreeSet<SymId> {
    if !program_has(program, |e| matches!(e, CoreExpr::Resume(_))) {
        return BTreeSet::new();
    }
    let unused = unused_params(program);
    let mut resuming = BTreeMap::new();
    loop {
        let known = resuming.len();
        program.funcs.retain(|f| {
            let resumes = resumes_late(&f.body, true, &resuming);
            if resumes && let Some(name) = program.syms.get(&f.name) {
                resuming.insert(name, f.clone());
            }
            !resumes
        });
        if resuming.len() == known {
            break;
        }
    }
    let mut capture = Capture {
        resuming,
        unused,
        copying: BTreeSet::new(),
        made: Vec::new(),
        resumptions: BTreeSet::new(),
        b: Build {
            syms: &mut program.syms,
            fresh,
        },
    };
    for f in &mut program.funcs {
        f.body = capture.handlers(take(&mut f.body));
    }
    let Capture {
        made, resumptions, ..
    } = capture;
    program.funcs.extend(made);
    program.rebuild_func_index();
    resumptions
}

/// Whether `e` resumes from a thunk or a closure for the clause around `e`.
fn resumes_late(e: &CoreExpr, in_thunk: bool, resuming: &BTreeMap<SymId, CoreFunc>) -> bool {
    let mut found = false;
    map_late(e.clone(), in_thunk, &mut |e| {
        found |= match &e {
            CoreExpr::Closure { func, .. } => resuming.contains_key(func),
            _ => true,
        };
        e
    });
    found
}

/// Maps each closure, and each `Resume` that a thunk evaluates, except in the clauses of `e`.
fn map_late(e: CoreExpr, in_thunk: bool, f: &mut impl FnMut(CoreExpr) -> CoreExpr) -> CoreExpr {
    match e {
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => CoreExpr::LetThunk {
            name,
            cycle_mode,
            value: Box::new(map_late(*value, in_thunk || cycle_mode.is_blackhole(), f)),
            body: Box::new(map_late(*body, in_thunk, f)),
        },
        CoreExpr::LetRec { bindings, body } => CoreExpr::LetRec {
            bindings: bindings
                .into_iter()
                .map(|b| CoreRecBinding {
                    value: map_late(b.value, in_thunk || b.cycle_mode.is_blackhole(), f),
                    ..b
                })
                .collect(),
            body: Box::new(map_late(*body, in_thunk, f)),
        },
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => CoreExpr::Handle {
            body: Box::new(map_late(*body, in_thunk, f)),
            handlers,
            ret: ret.map(|(name, e)| (name, Box::new(map_late(*e, in_thunk, f)))),
        },
        other => {
            let late = matches!(other, CoreExpr::Closure { .. })
                || in_thunk && matches!(other, CoreExpr::Resume(_));
            let other = map_expr_children(other, &mut |c| map_late(c, in_thunk, f));
            if late { f(other) } else { other }
        }
    }
}

struct Capture<'a> {
    /// The functions of closures that resume the clause around the closure.
    resuming: BTreeMap<SymId, CoreFunc>,
    /// The parameters that each function ignores.
    unused: BTreeMap<SymId, BTreeSet<usize>>,
    /// The functions of `resuming` that `copy` works on.
    copying: BTreeSet<SymId>,
    made: Vec<CoreFunc>,
    resumptions: BTreeSet<SymId>,
    b: Build<'a>,
}

impl Capture<'_> {
    fn handlers(&mut self, e: CoreExpr) -> CoreExpr {
        rewrite_bottom_up(e, &mut |mut e| {
            if let CoreExpr::Handle { handlers, .. } = &mut e {
                for h in handlers {
                    if h.kind != HandlerKind::CaptureCont
                        && resumes_late(&h.body, false, &self.resuming)
                    {
                        self.clause(h);
                    }
                }
            }
            e
        })
    }

    fn clause(&mut self, h: &mut CoreHandler) {
        let raw = self.resumption("__et_raw_");
        let kont = self.resumption("__et_kont_");
        let resume = self.resume_function();
        let body = self.without_unused(take(&mut h.body));
        let body = self.calls(body, false, kont, &mut BTreeMap::new());
        h.kind = HandlerKind::CaptureCont;
        h.params.push(raw);
        h.body = CoreExpr::Let {
            name: kont,
            value: Box::new(CoreExpr::Closure {
                func: resume,
                captures: vec![CoreExpr::Var(raw)],
            }),
            body: Box::new(body),
            purity: Purity::TotalPure,
        };
    }

    fn resumption(&mut self, prefix: &str) -> SymId {
        let name = self.b.fresh(prefix);
        self.resumptions.insert(name);
        name
    }

    /// The function of a resumption: it continues after the operation with its argument.
    fn resume_function(&mut self) -> SymId {
        let name = self.b.fresh("__et_resumption_");
        let [deep, shallow, raw, value] =
            ["__et_deep", "__et_shallow", "__et_ctx", "__et_rv"].map(|n| self.b.syms.intern(n));
        let call = CoreExpr::CallClosure {
            closure: Box::new(CoreExpr::Var(deep)),
            args: vec![CoreExpr::Var(value)],
            is_tail: true,
        };
        let alt = (self.b).alt("__EffRawCtx", TAG_EFF_RAW_CTX, vec![deep, shallow], call);
        let params = [raw, value].map(|p| (self.b.syms.resolve(p).to_owned(), ValType::Unknown));
        self.made.push(internal_func(
            self.b.syms.resolve(name).to_owned(),
            params.into(),
            ValType::Unknown,
            case(CoreExpr::Var(raw), vec![alt]),
        ));
        name
    }

    /// `e` with a call of `kont` for each late `Resume`. `copies` has the functions that `clause`
    /// already copied.
    fn calls(
        &mut self,
        e: CoreExpr,
        in_thunk: bool,
        kont: SymId,
        copies: &mut BTreeMap<SymId, SymId>,
    ) -> CoreExpr {
        map_late(e, in_thunk, &mut |e| match e {
            CoreExpr::Resume(value) => CoreExpr::CallClosure {
                closure: Box::new(CoreExpr::Var(kont)),
                args: vec![*value],
                is_tail: false,
            },
            CoreExpr::Closure { func, mut captures } if self.resuming.contains_key(&func) => {
                captures.insert(0, CoreExpr::Var(kont));
                let func = self.copy(func, copies);
                CoreExpr::Closure { func, captures }
            }
            other => other,
        })
    }

    /// `func` with the resumption of this clause as its first parameter.
    fn copy(&mut self, func: SymId, copies: &mut BTreeMap<SymId, SymId>) -> SymId {
        if let Some(&copy) = copies.get(&func) {
            return copy;
        }
        if !self.copying.insert(func) {
            // A handler in `func` has a closure of `func` in its clause, so the copies would not
            // end. The program does not compile, because it no longer has `func`.
            return func;
        }
        let mut f = self.resuming[&func].clone();
        let copy = self.b.fresh(&format!("{}__et_", f.name));
        copies.insert(func, copy);
        let kont = self.resumption("__et_kont_");
        self.b.syms.resolve(copy).clone_into(&mut f.name);
        let body = self.handlers(f.body);
        f.body = self.calls(body, true, kont, copies);
        self.copying.remove(&func);
        f.purity = Purity::MutOrHostEffect;
        f.params.insert(0, self.b.syms.resolve(kont).to_owned());
        f.param_types.insert(0, ValType::Unknown);
        for params in [&mut f.erased_params, &mut f.unique_params] {
            *params = params.iter().map(|i| i + 1).collect();
        }
        self.made.push(f);
        copy
    }

    /// `e` without the closures and thunks that a called function ignores. They would count as a
    /// way to resume until the call ends.
    fn without_unused(&self, e: CoreExpr) -> CoreExpr {
        rewrite_bottom_up(e, &mut |mut e| {
            if let CoreExpr::App { func, args, .. } = &mut e
                && let Some(unused) = self.unused.get(func)
            {
                for (i, a) in args.iter_mut().enumerate() {
                    if unused.contains(&i)
                        && matches!(a, CoreExpr::Closure { .. } | CoreExpr::LetThunk { .. })
                    {
                        *a = CoreExpr::UnitLit;
                    }
                }
            }
            e
        })
    }
}

fn unused_params(program: &CoreProgram) -> BTreeMap<SymId, BTreeSet<usize>> {
    let syms = &program.syms;
    let unused = |f: &CoreFunc| {
        let used = free_vars([&f.body]);
        let is_used = |p: &String| syms.get(p).is_some_and(|p| used.contains(&p));
        (0..f.params.len())
            .filter(|&i| !is_used(&f.params[i]))
            .collect()
    };
    (program.funcs.iter())
        .filter_map(|f| Some((syms.get(&f.name)?, unused(f))))
        .collect()
}
