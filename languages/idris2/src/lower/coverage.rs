//! Whether patterns take every value of their type.

use super::tables::FnType;
use super::{LowerCtx, is_stdlib_module};
use mimoid::builtins::MATCH_FAIL_BUILTIN;
use mimoid::frontend_ir::FrontendExpr;
use mimoid_lang_common::ast_kit::{Pat, PatArm};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::BTreeSet;

/// What is known of the values that no pattern takes. The order is from the best to the worst.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Cover {
    All,
    /// Only the indices of a type family tell whether a value is left.
    Unknown,
    Missing,
}

/// A constructor of a data type: its symbol, and whether its result fixes an index of the type.
type Sibling = (String, bool);

fn is_any(p: &Pat) -> bool {
    matches!(p, Pat::Wild | Pat::Var(_))
}

/// The rows whose first pattern is neither an as-pattern nor an or-pattern.
fn flat_head(mut row: Vec<Pat>) -> Vec<Vec<Pat>> {
    match row.remove(0) {
        Pat::As(_, p) => {
            row.insert(0, *p);
            flat_head(row)
        }
        // The value of a lazy value is any value of its type.
        Pat::Delay(p) => {
            row.insert(0, *p);
            flat_head(row)
        }
        Pat::Or(l, r) => [l, r]
            .into_iter()
            .flat_map(|p| {
                let mut row = row.clone();
                row.insert(0, *p);
                flat_head(row)
            })
            .collect(),
        p => {
            row.insert(0, p);
            vec![row]
        }
    }
}

/// Whether the declared result of a constructor is not its type applied to distinct variables.
fn fixes_index(f: &FnType) -> bool {
    let mut ty = &f.ty;
    while let Ty::Pi { cod, .. } = ty {
        ty = cod;
    }
    let mut seen = BTreeSet::new();
    !ty.spine()
        .1
        .iter()
        .all(|a| matches!(a, Ty::Var(v) if seen.insert(v.clone())))
}

/// The words of the number before that of `words`, which is not zero.
fn predecessor(words: &[u64]) -> Vec<u64> {
    let mut words = words.to_vec();
    for w in &mut words {
        let borrow = *w == 0;
        *w = w.wrapping_sub(1);
        if !borrow {
            break;
        }
    }
    words
}

impl LowerCtx {
    fn siblings(&self, ctor: &str) -> Option<Vec<Sibling>> {
        let t = &self.tables;
        if ctor == "_Tuple2" || t.record_ctors.contains_key(ctor) {
            return Some(vec![(ctor.to_owned(), false)]);
        }
        let d = t
            .data_defs
            .values()
            .find(|d| d.ctors.iter().any(|c| c.sym == ctor))?;
        // The built-in declarations of these families leave out the indices.
        let family = matches!(d.name.as_str(), "Fin" | "LTE");
        Some(
            d.ctors
                .iter()
                .map(|c| {
                    let fixed = family || t.ctor_types.get(&c.sym).is_none_or(fixes_index);
                    (c.sym.clone(), fixed)
                })
                .collect(),
        )
    }

    fn cover(&self, rows: Vec<Vec<Pat>>) -> Cover {
        if rows.first().is_some_and(Vec::is_empty) {
            return Cover::All;
        }
        let rows: Vec<Vec<Pat>> = rows.into_iter().flat_map(flat_head).collect();
        // The rows that `open` takes, with the patterns of the fields before the others.
        let split = |open: &dyn Fn(&Pat) -> Option<Vec<Pat>>| {
            rows.iter()
                .filter_map(|row| {
                    let mut fields = open(&row[0])?;
                    fields.extend_from_slice(&row[1..]);
                    Some(fields)
                })
                .collect::<Vec<_>>()
        };
        if rows.iter().any(|r| matches!(r[0], Pat::Bool(_))) {
            return [false, true]
                .into_iter()
                .map(|b| {
                    self.cover(split(&|p| {
                        (is_any(p) || matches!(p, Pat::Bool(x) if *x == b)).then(Vec::new)
                    }))
                })
                .max()
                .unwrap_or(Cover::Missing);
        }
        if rows.iter().any(|r| matches!(r[0], Pat::Succ(_))) {
            let zero = self.cover(split(&|p| {
                (is_any(p)
                    || matches!(p, Pat::BigInt { words, .. } if words.iter().all(|w| *w == 0)))
                .then(Vec::new)
            }));
            let above = self.cover(split(&|p| match p {
                Pat::Succ(p) => Some(vec![(**p).clone()]),
                Pat::BigInt { neg: false, words } if words.iter().any(|w| *w != 0) => {
                    Some(vec![Pat::BigInt {
                        neg: false,
                        words: predecessor(words),
                    }])
                }
                p if is_any(p) => Some(vec![Pat::Wild]),
                _ => None,
            }));
            return zero.max(above);
        }
        let Some(ctor) = rows.iter().find_map(|r| match &r[0] {
            Pat::Con { ctor, .. } => Some(ctor),
            _ => None,
        }) else {
            // Only the variables take every number or string.
            let rest = split(&|p| is_any(p).then(Vec::new));
            return if rest.is_empty() {
                Cover::Missing
            } else {
                self.cover(rest)
            };
        };
        let Some(siblings) = self.siblings(ctor) else {
            return Cover::Unknown;
        };
        siblings
            .iter()
            .map(|(sym, fixed)| {
                let arity = rows
                    .iter()
                    .filter_map(|r| match &r[0] {
                        Pat::Con { ctor, args, .. } if ctor == sym => Some(args.len()),
                        _ => None,
                    })
                    .max();
                let taken = split(&|p| match p {
                    Pat::Con { ctor, args, .. } if ctor == sym => {
                        let mut args = args.clone();
                        args.resize(arity.unwrap_or(0), Pat::Wild);
                        Some(args)
                    }
                    p if is_any(p) => Some(vec![Pat::Wild; arity.unwrap_or(0)]),
                    _ => None,
                });
                let cover = if taken.is_empty() {
                    Cover::Missing
                } else {
                    self.cover(taken)
                };
                // The indices of the value can rule the constructor out.
                if *fixed {
                    cover.min(Cover::Unknown)
                } else {
                    cover
                }
            })
            .max()
            .unwrap_or(Cover::Unknown)
    }

    /// Add the arm that stops the program where no arm takes the value. Outside a `partial`
    /// definition, a value that is known to be left is the error that Idris gives, at `at`.
    pub(super) fn close_arms(
        &self,
        at: &CstNode,
        arms: &mut Vec<PatArm<'static>>,
    ) -> Result<(), String> {
        let cover = self.cover(arms.iter().map(|a| vec![a.0.clone()]).collect());
        if cover == Cover::All {
            return Ok(());
        }
        if cover == Cover::Missing && !self.partial && !is_stdlib_module(&self.module_path) {
            return Err(format!(
                "{}:{}: the pattern does not cover every value; add an alternative with `|`, or \
                 declare the function `partial`",
                at.span.start.line, at.span.start.column
            ));
        }
        arms.push(stop_arm());
        Ok(())
    }

    /// Add the arm that stops the program where no clause of a `with` takes the values.
    pub(super) fn close_with(&self, arms: &mut Vec<PatArm<'static>>) {
        if self.cover(arms.iter().map(|a| vec![a.0.clone()]).collect()) != Cover::All {
            arms.push(stop_arm());
        }
    }
}

fn stop_arm() -> PatArm<'static> {
    (
        Pat::Wild,
        None,
        Box::new(|_, _, _| {
            // `Throw` keeps the failure when the result is not used.
            FrontendExpr::Throw(Box::new(FrontendExpr::BuiltinCall {
                name: MATCH_FAIL_BUILTIN.to_owned(),
                args: Vec::new(),
            }))
        }),
    )
}
