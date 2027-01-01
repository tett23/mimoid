//! The values of a strict language that are computed when they are first used (ADR 0298).
//!
//! `_Lazy` holds a cell that is true once the value is known, and a thunk. The thunk gives
//! `_LazyValue v`, or `_LazyError e` when the computation raised `e`: a thunk that raises is
//! computed again, and these languages raise the same exception again.

use crate::ast_kit::collect_free_vars;
use crate::ir::{
    CtorRegistry, Fresh, bind, bool_lit, case_expr, ctor_hash, let_in, let_rec, make_con, p1, p2,
    prim, throw_expr, try_catch, var,
};
use mimoid::frontend_ir::{CycleMode, FrontendAlt, FrontendExpr, PrimOp};
use std::collections::{BTreeMap, BTreeSet};

/// The constructor of a lazy value: the cell and the thunk.
pub const LAZY: &str = "_Lazy";
const VALUE: &str = "_LazyValue";
const ERROR: &str = "_LazyError";

/// Add the constructors of this module to `ctors`.
pub fn register(ctors: &mut CtorRegistry) {
    for (name, arity) in [(LAZY, 2), (VALUE, 1), (ERROR, 1)] {
        ctors.register_fixed(name, ctor_hash(name), arity);
    }
}

/// Add the constructor of the lazy values that [`delay`] makes to `ctors`.
pub fn register_thunk(ctors: &mut CtorRegistry) {
    ctors.register_fixed(LAZY, ctor_hash(LAZY), 1);
}

/// A lazy value that computes `e` once, in a language without exceptions. It holds the thunk only.
pub fn delay(f: &mut Fresh, cycle: CycleMode, e: FrontendExpr) -> FrontendExpr {
    let thunk = f.fresh("_lt");
    FrontendExpr::LetThunk {
        name: thunk.clone(),
        cycle_mode: cycle,
        value: Box::new(e),
        body: Box::new(con(LAZY, vec![var(&thunk)])),
    }
}

/// The value of the lazy value `x` that [`delay`] made.
pub fn force(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    let thunk = f.fresh("_lt");
    let value = FrontendExpr::Force(Box::new(var(&thunk)));
    bind(f, x, |_, x| {
        case_expr(var(x), vec![alt(LAZY, vec![thunk], value)], None)
    })
}

fn con(name: &str, fields: Vec<FrontendExpr>) -> FrontendExpr {
    make_con(ctor_hash(name), name, fields)
}

fn alt(name: &str, bindings: Vec<String>, body: FrontendExpr) -> FrontendAlt {
    FrontendAlt {
        tag: ctor_hash(name),
        ctor_name: name.to_owned(),
        bindings,
        body,
    }
}

/// A lazy value that computes `e`, and remembers the value or the exception. `cycle` tells what
/// is written when `e` needs the value itself.
pub fn delay_keeping_errors(f: &mut Fresh, cycle: CycleMode, e: FrontendExpr) -> FrontendExpr {
    let (known, thunk) = (f.fresh("_lk"), f.fresh("_lt"));
    let (value, done, error) = (f.fresh("_lv"), f.fresh("_lu"), f.fresh("_le"));
    let mark = p2(PrimOp::RefSet, var(&known), bool_lit(true));
    let run = let_in(&value, e, let_in(done, mark, con(VALUE, vec![var(&value)])));
    let run = try_catch(run, &error, con(ERROR, vec![var(&error)]));
    let_in(
        &known,
        p1(PrimOp::RefNew, bool_lit(false)),
        FrontendExpr::LetThunk {
            name: thunk.clone(),
            cycle_mode: cycle,
            value: Box::new(run),
            body: Box::new(con(LAZY, vec![var(&known), var(&thunk)])),
        },
    )
}

/// The bindings of a `let rec` of values, and the cells that go around it. A strict language uses
/// the names of the group as values, so each binding must be a constructor and not a thunk that
/// makes one: the thunks of lazy values, and the constructors around them, are bindings of the
/// group too. Every local name of the program must be different.
#[derive(Debug)]
pub struct RecValues {
    /// The names of the bindings.
    names: BTreeSet<String>,
    /// What is computed before the group: the cells, and the `let`s around lazy values.
    before: Vec<(String, FrontendExpr)>,
    bindings: Vec<(String, CycleMode, FrontendExpr)>,
    /// Mutable record field writes that run once the group is allocated.
    after: Vec<(String, FrontendExpr)>,
    /// What the patterns do that do not match, by the name of the join point.
    failures: BTreeMap<String, FrontendExpr>,
}

impl RecValues {
    /// The group that binds `names`.
    #[must_use]
    pub fn new(names: impl IntoIterator<Item = String>) -> Self {
        Self {
            names: names.into_iter().collect(),
            before: Vec::new(),
            bindings: Vec::new(),
            after: Vec::new(),
            failures: BTreeMap::new(),
        }
    }

    /// Add the binding `name = value`.
    pub fn add(&mut self, f: &mut Fresh, name: String, value: FrontendExpr) {
        self.compute(f, name, value);
    }

    fn needs_group(&self, value: &FrontendExpr) -> bool {
        let mut used = BTreeSet::new();
        collect_free_vars(value, &BTreeSet::new(), &mut used);
        !used.is_disjoint(&self.names)
    }

    /// Compute `value` before the group, or in it when it needs the group.
    fn compute(&mut self, f: &mut Fresh, name: String, mut value: FrontendExpr) {
        if !self.needs_group(&value) {
            return self.before.push((name, value));
        }
        while let Some(body) = self.take_let(f, &value) {
            value = body;
        }
        if let Some(rest) = self.take_lazy(f, &value) {
            value = rest;
        }
        if let Some(rest) = self.take_ref_cells(f, &value) {
            value = rest;
        }
        // Another name of a constructor of the group.
        if let FrontendExpr::Var(other) = &value
            && let Some((_, _, con @ FrontendExpr::MakeCon { .. })) =
                self.bindings.iter().find(|(v, _, _)| v == other)
        {
            value = con.clone();
        }
        self.bind(name, CycleMode::Blackhole, value);
    }

    fn bind(&mut self, name: String, cycle: CycleMode, value: FrontendExpr) {
        self.names.insert(name.clone());
        self.bindings.push((name, cycle, value));
    }

    /// `body` with the bindings.
    #[must_use]
    pub fn around(self, body: FrontendExpr) -> FrontendExpr {
        let body = self
            .after
            .into_iter()
            .rev()
            .fold(body, |b, (v, e)| let_in(v, e, b));
        let body = if self.bindings.is_empty() {
            body
        } else {
            let_rec(self.bindings, body)
        };
        self.before
            .into_iter()
            .rev()
            .fold(body, |b, (v, e)| let_in(v, e, b))
    }

    /// Replace cyclic `RefNew` cells nested inside `MakeCon` with pre-allocated cells
    /// patched after the group is constructed.
    fn take_ref_cells(&mut self, f: &mut Fresh, e: &FrontendExpr) -> Option<FrontendExpr> {
        let FrontendExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } = e
        else {
            return None;
        };
        let mut changed = false;
        let mut out = Vec::with_capacity(fields.len());
        for field in fields {
            match field {
                FrontendExpr::Prim {
                    op: PrimOp::RefNew,
                    args,
                    ..
                } if args.len() == 1 && self.needs_group(&args[0]) => {
                    let cell = f.fresh("_lr");
                    self.before
                        .push((cell.clone(), p1(PrimOp::RefNew, FrontendExpr::IntLit(0))));
                    self.after.push((
                        f.fresh("_lrs"),
                        p2(PrimOp::RefSet, var(&cell), args[0].clone()),
                    ));
                    changed = true;
                    out.push(var(cell));
                }
                nested => match self.take_ref_cells(f, nested) {
                    Some(replaced) => {
                        changed = true;
                        out.push(replaced);
                    }
                    None => out.push(nested.clone()),
                },
            }
        }
        changed.then(|| make_con(*tag, ctor_name.clone(), out))
    }

    /// The body of the `let` `e`, whose value is computed before it.
    fn take_let(&mut self, f: &mut Fresh, e: &FrontendExpr) -> Option<FrontendExpr> {
        match e {
            FrontendExpr::Let {
                name, value, body, ..
            } => {
                self.compute(f, name.clone(), (**value).clone());
                Some((**body).clone())
            }
            FrontendExpr::Join {
                name,
                params,
                body,
                cont,
            } if params.is_empty() => {
                self.failures.insert(name.clone(), (**body).clone());
                Some((**cont).clone())
            }
            // A pattern of a `let`.
            FrontendExpr::Case {
                scrutinee,
                alts,
                default,
                ..
            } => {
                let [alt] = alts.as_slice() else {
                    return None;
                };
                let whole = f.fresh("_lw");
                self.compute(f, whole.clone(), (**scrutinee).clone());
                let default = match default.as_deref() {
                    Some(FrontendExpr::Jump { name, .. }) => self.failures.get(name).cloned(),
                    default => default.cloned(),
                };
                let reads = alt.bindings.iter().map(|part| (part.clone(), var(part)));
                let checked = (f.fresh("_lw"), FrontendExpr::UnitLit);
                let checked = alt.bindings.is_empty().then_some(checked);
                for (name, read) in reads.chain(checked) {
                    let mut only = alt.clone();
                    only.body = read;
                    let read = case_expr(var(&whole), vec![only], default.clone());
                    self.compute(f, name, read);
                }
                Some(alt.body.clone())
            }
            _ => None,
        }
    }

    /// `e` without the cells and the thunks of its lazy values, when it has some.
    fn take_lazy(&mut self, f: &mut Fresh, e: &FrontendExpr) -> Option<FrontendExpr> {
        if !has_lazy(e) {
            return None;
        }
        if let Some(body) = self.take_let(f, e) {
            return self.take_lazy(f, &body).or(Some(body));
        }
        match e {
            FrontendExpr::LetThunk {
                name,
                cycle_mode,
                value,
                body,
            } => {
                self.bind(name.clone(), *cycle_mode, (**value).clone());
                Some(self.take_lazy(f, body).unwrap_or_else(|| (**body).clone()))
            }
            FrontendExpr::MakeCon {
                tag,
                ctor_name,
                fields,
            } => {
                let is_lazy = ctor_name == LAZY;
                let mut had = is_lazy;
                let mut parts = Vec::with_capacity(fields.len());
                for field in fields {
                    parts.push(if is_lazy && is_cell(field) {
                        let v = f.fresh("_lk");
                        self.before.push((v.clone(), field.clone()));
                        var(v)
                    } else if let Some(part) = self.take_lazy(f, field) {
                        had = true;
                        let v = f.fresh("_lc");
                        self.bind(v.clone(), CycleMode::Blackhole, part);
                        var(v)
                    } else {
                        field.clone()
                    });
                }
                had.then(|| make_con(*tag, ctor_name.clone(), parts))
            }
            _ => None,
        }
    }
}

/// Whether [`RecValues::take_lazy`] finds a lazy value in `e`.
fn has_lazy(e: &FrontendExpr) -> bool {
    match e {
        FrontendExpr::LetThunk { .. } => true,
        FrontendExpr::Let { body, .. } | FrontendExpr::Join { cont: body, .. } => has_lazy(body),
        FrontendExpr::Case { alts, .. } => {
            matches!(alts.as_slice(), [alt] if has_lazy(&alt.body))
        }
        FrontendExpr::MakeCon {
            ctor_name, fields, ..
        } => ctor_name == LAZY || fields.iter().any(has_lazy),
        _ => false,
    }
}

/// Whether `e` makes the cell of a lazy value.
fn is_cell(e: &FrontendExpr) -> bool {
    matches!(e, FrontendExpr::Prim { op: PrimOp::RefNew, args, .. }
        if matches!(args.as_slice(), [FrontendExpr::BoolLit(_)]))
}

/// The lazy value whose value is `e`, which is computed now.
pub fn from_value(e: FrontendExpr) -> FrontendExpr {
    let known = p1(PrimOp::RefNew, bool_lit(true));
    con(LAZY, vec![known, con(VALUE, vec![e])])
}

/// The value of the lazy value `x`, or the exception that its computation raised.
pub fn force_keeping_errors(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    let (value, error) = (f.fresh("_lv"), f.fresh("_le"));
    open(f, x, |_, thunk| {
        case_expr(
            FrontendExpr::Force(Box::new(thunk)),
            vec![
                alt(VALUE, vec![value.clone()], var(&value)),
                alt(ERROR, vec![error.clone()], throw_expr(var(&error))),
            ],
            None,
        )
    })
}

/// Whether the value of the lazy value `x` is known. It is not when the computation raised.
pub fn is_known(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    open(f, x, |known, _| prim(PrimOp::RefGet, vec![known]))
}

fn open(
    f: &mut Fresh,
    x: FrontendExpr,
    body: impl FnOnce(FrontendExpr, FrontendExpr) -> FrontendExpr,
) -> FrontendExpr {
    let (known, thunk) = (f.fresh("_lk"), f.fresh("_lt"));
    let body = body(var(&known), var(&thunk));
    bind(f, x, |_, x| {
        case_expr(var(x), vec![alt(LAZY, vec![known, thunk], body)], None)
    })
}
