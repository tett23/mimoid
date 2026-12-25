//! The clauses of `match_with` and `try_with`, made from the lowered functions of the record of
//! a handler.
//!
//! mimoid has no value for a continuation (ADR 0012): a clause resumes with
//! [`FrontendExpr::Resume`], which stands in the clause itself. So the function `effc`, and the
//! functions that its `Some` holds, are put into the clause of each operation. `continue` is a
//! mark until then, and a mark that stays is an error.

use crate::gate::FormError;
use crate::lower::{TAG_NONE, TAG_SOME};
use mimoid::frontend_ir::{FrontendExpr as E, FrontendFunc, FrontendHandler, HandlerKind};
use mimoid_lang_common::early_return::{children, children_mut};
use mimoid_lang_common::ir::{
    Fresh, int, let_in, make_con, perform, resume_expr, str_lit, unit, var,
};
use std::collections::{BTreeMap, BTreeSet};

/// The name of the mark `continue k v`. No name of a program has a space.
const MARK: &str = "ocaml continue";

/// `continue k v`. `error` is reported if the mark does not become a `Resume`.
pub(crate) fn mark(k: E, v: E, error: FormError) -> E {
    let (line, column, text) = error;
    let at = [int(line as i64), int(column as i64), str_lit(text)];
    E::BuiltinCall {
        name: MARK.to_owned(),
        args: [k, v].into_iter().chain(at).collect(),
    }
}

/// The errors of the marks in `expr`.
pub(crate) fn marks(expr: &E, found: &mut Vec<FormError>) {
    if let E::BuiltinCall { name, args } = expr
        && name == MARK
        && let [_, _, E::IntLit(line), E::IntLit(column), E::StrLit(text)] = args.as_slice()
    {
        found.push((*line as usize, *column as usize, text.clone()));
    }
    for child in children(expr) {
        marks(child, found);
    }
}

/// Turns the marks for the continuation `k` into `Resume`, except where the code can run in
/// another clause, later, or more than once.
fn resume(expr: &mut E, k: &str) {
    match expr {
        E::BuiltinCall { name, args }
            if name == MARK && matches!(&args[0], E::Var(v) if v == k) =>
        {
            let mut value = args.swap_remove(1);
            resume(&mut value, k);
            *expr = resume_expr(value);
        }
        E::Handle { .. } | E::While { .. } => {}
        E::LetThunk { body, .. } | E::LetRec { body, .. } => resume(body, k),
        _ => {
            for child in children_mut(expr) {
                resume(child, k);
            }
        }
    }
}

/// The most times that one way through `expr` resumes. `joins` holds the numbers of the join
/// points around it.
fn resumes<'a>(expr: &'a E, joins: &mut BTreeMap<&'a str, usize>) -> usize {
    match expr {
        E::If {
            cond,
            then_br,
            else_br,
        } => resumes(cond, joins) + resumes(then_br, joins).max(resumes(else_br, joins)),
        E::Case {
            scrutinee,
            alts,
            default,
        } => {
            let ways = alts.iter().map(|a| &a.body).chain(default.as_deref());
            let most = ways.map(|e| resumes(e, joins)).max().unwrap_or(0);
            resumes(scrutinee, joins) + most
        }
        E::Join {
            name, body, cont, ..
        } => {
            let after = resumes(body, joins);
            joins.insert(name, after);
            resumes(cont, joins)
        }
        _ => {
            let own = match expr {
                E::Resume(_) => 1,
                E::Jump { name, .. } => joins.get(name.as_str()).copied().unwrap_or(0),
                _ => 0,
            };
            own + (children(expr).into_iter())
                .map(|e| resumes(e, joins))
                .sum::<usize>()
        }
    }
}

fn uses(expr: &E, name: &str) -> bool {
    matches!(expr, E::Var(v) if v == name) || children(expr).iter().any(|e| uses(e, name))
}

fn jumps(expr: &E, name: &str) -> bool {
    matches!(expr, E::Jump { name: n, .. } if n == name)
        || children(expr).iter().any(|e| jumps(e, name))
}

/// The functions that the lowering of a field made.
pub(crate) struct Functions {
    all: BTreeMap<String, FrontendFunc>,
    /// The functions that were put in place where they were called or made into a value.
    used: BTreeSet<String>,
}

impl Functions {
    pub(crate) fn new(funcs: Vec<FrontendFunc>) -> Self {
        Self {
            all: funcs.into_iter().map(|f| (f.name.clone(), f)).collect(),
            used: BTreeSet::new(),
        }
    }

    /// The functions that are still needed: the others, and those that `is_shared`.
    pub(crate) fn rest(self, is_shared: impl Fn(&str) -> bool) -> Vec<FrontendFunc> {
        (self.all.into_values())
            .filter(|f| !self.used.contains(&f.name) || is_shared(&f.name))
            .collect()
    }

    /// The body of `func` for `args`, which are its first parameters, and the names of the
    /// others.
    fn body(&mut self, func: &str, args: &[E]) -> Option<(E, Vec<String>)> {
        let f = self.all.get(func)?;
        if f.params.len() < args.len() {
            return None;
        }
        self.used.insert(func.to_owned());
        let (bound, rest) = f.params.split_at(args.len());
        let body = (bound.iter().zip(args).rev())
            .filter(|(p, a)| !matches!(a, E::Var(v) if v == *p))
            .fold(f.body.clone(), |body, (p, a)| let_in(p, a.clone(), body));
        Some((body, rest.to_vec()))
    }

    /// The body of a function value of one parameter, and the name of the parameter.
    pub(crate) fn lambda(&mut self, value: &E) -> Option<(E, String)> {
        let E::Closure { func, captures } = value else {
            return None;
        };
        if self.all.get(func)?.params.len() != captures.len() + 1 {
            return None;
        }
        let (body, mut rest) = self.body(func, captures)?;
        Some((body, rest.pop()?))
    }

    /// The clauses of `effc`, or `None` if it has a form that cannot be put into clauses.
    pub(crate) fn clauses(&mut self, effc: &E, fresh: &mut Fresh) -> Option<Vec<FrontendHandler>> {
        let (body, param) = self.lambda(effc)?;
        let mut ops = Vec::new();
        let mut other = Clause {
            funcs: self,
            effects: vec![param.clone()],
            op: None,
            ops: &mut ops,
        };
        // An operation without a case of its own goes to the outer handler unseen.
        let mut unnamed = &other.tail(&body)?;
        while let E::Let { value, body, .. } = unnamed
            && matches!(
                **value,
                E::Var(_) | E::IntLit(_) | E::StrLit(_) | E::Closure { .. }
            )
        {
            unnamed = body;
        }
        if !matches!(unnamed, E::MakeCon { tag: TAG_NONE, .. }) {
            return None;
        }
        ops.iter()
            .map(|(name, tag, arity)| {
                let params: Vec<String> = (0..*arity).map(|_| fresh.fresh("_a")).collect();
                let mut clause = Clause {
                    funcs: self,
                    effects: vec![param.clone()],
                    op: Some((name, *tag, &params)),
                    ops: &mut Vec::new(),
                };
                let mut body = clause.tail(&body)?;
                for effect in &clause.effects {
                    if uses(&body, effect) {
                        let args = params.iter().map(var).collect();
                        body = let_in(effect, make_con(*tag, name, args), body);
                    }
                }
                Some(FrontendHandler {
                    op: name.clone(),
                    params,
                    kind: HandlerKind::GeneralCont,
                    body,
                })
            })
            .collect()
    }
}

/// The part of `effc` that runs for one operation.
struct Clause<'a> {
    funcs: &'a mut Functions,
    /// The names of the operation as a value.
    effects: Vec<String>,
    /// The constructor of the operation, its tag, and its arguments. `None` stands for each
    /// operation that `effc` does not name.
    op: Option<(&'a str, u32, &'a [String])>,
    /// The operations that `effc` names, with their numbers of arguments.
    ops: &'a mut Vec<(String, u32, usize)>,
}

impl Clause<'_> {
    fn is_effect(&self, expr: &E) -> bool {
        matches!(expr, E::Var(v) if self.effects.contains(v))
    }

    fn boxed(&mut self, expr: &E) -> Option<Box<E>> {
        self.tail(expr).map(Box::new)
    }

    /// `expr`, whose value is the result of `effc`, as the end of a clause.
    fn tail(&mut self, expr: &E) -> Option<E> {
        Some(match expr {
            E::Let {
                name, value, body, ..
            } if self.is_effect(value) => {
                self.effects.push(name.clone());
                self.tail(body)?
            }
            E::Let {
                name,
                value,
                body,
                purity,
            } => E::Let {
                name: name.clone(),
                value: value.clone(),
                body: self.boxed(body)?,
                purity: *purity,
            },
            E::LetRec { bindings, body } => E::LetRec {
                bindings: bindings.clone(),
                body: self.boxed(body)?,
            },
            E::If {
                cond,
                then_br,
                else_br,
            } => E::If {
                cond: cond.clone(),
                then_br: self.boxed(then_br)?,
                else_br: self.boxed(else_br)?,
            },
            E::Case {
                scrutinee,
                alts,
                default,
            } if self.is_effect(scrutinee) => {
                for alt in alts {
                    if !self.ops.iter().any(|(_, tag, _)| *tag == alt.tag) {
                        let op = (alt.ctor_name.clone(), alt.tag, alt.bindings.len());
                        self.ops.push(op);
                    }
                }
                let found = self.op.and_then(|(_, tag, params)| {
                    Some((alts.iter().find(|a| a.tag == tag)?, params))
                });
                match found {
                    Some((alt, params)) => (alt.bindings.iter().zip(params).rev())
                        .fold(self.tail(&alt.body)?, |body, (name, param)| {
                            let_in(name, var(param), body)
                        }),
                    None => self.tail(default.as_deref()?)?,
                }
            }
            E::Case {
                scrutinee,
                alts,
                default,
            } => {
                let mut alts = alts.clone();
                for alt in &mut alts {
                    alt.body = self.tail(&alt.body)?;
                }
                E::Case {
                    scrutinee: scrutinee.clone(),
                    alts,
                    default: match default {
                        Some(d) => Some(self.boxed(d)?),
                        None => None,
                    },
                }
            }
            E::Join {
                name,
                params,
                body,
                cont,
            } => {
                let cont = self.tail(cont)?;
                if !jumps(&cont, name) {
                    cont
                } else if matches!(&cont, E::Jump { name: n, args } if n == name && args.is_empty())
                {
                    self.tail(body)?
                } else {
                    E::Join {
                        name: name.clone(),
                        params: params.clone(),
                        body: self.boxed(body)?,
                        cont: Box::new(cont),
                    }
                }
            }
            E::Jump { .. } | E::Throw(_) => expr.clone(),
            E::App { func, args, .. } => {
                let (body, rest) = self.funcs.body(func, args)?;
                if !rest.is_empty() {
                    return None;
                }
                self.tail(&body)?
            }
            E::MakeCon { tag: TAG_NONE, .. } => match self.op {
                None => expr.clone(),
                Some((op, _, params)) => {
                    let args = params.iter().map(var).collect();
                    resume_expr(perform(None, op.to_owned(), args))
                }
            },
            E::MakeCon {
                tag: TAG_SOME,
                fields,
                ..
            } if self.op.is_some() => {
                let (mut body, k) = self.funcs.lambda(fields.first()?)?;
                let mut resumed = body.clone();
                resume(&mut resumed, &k);
                // A continuation runs once. Otherwise the marks stay.
                if resumes(&resumed, &mut BTreeMap::new()) <= 1 {
                    body = resumed;
                }
                // Other code can hold the continuation: only a mark uses it, and has its error.
                if uses(&body, &k) {
                    body = let_in(k, unit(), body);
                }
                body
            }
            _ => return None,
        })
    }
}
