//! `parameters` and `using` blocks (ADR 0062).
//!
//! A definition inside `parameters (x : A) ...` is a top-level function whose declared type
//! starts with the block's parameters: explicit ones as explicit arguments, implicit ones as
//! implicit arguments and `auto` ones as constraints. Inside the block, a call of a
//! function of the same block passes the block's explicit parameters first. A declaration
//! inside `using (C a, x : T)` gets the constraints and implicit arguments whose variables
//! occur in its declared type.

use super::tables::{FixityMap, FnType, Tables};
use super::{Binding, LowerCtx, TypedExpr, clean_idr_name, extract_clause_lhs};
use mimoid_lang_common::ir::unit;
use mimoid_lang_common::names::{ModulePath, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::{Constraint, Quantity, Ty};
use std::collections::{BTreeMap, BTreeSet};

/// The `parameters` and `using` blocks around a declaration, outermost first, by the start
/// offset of the declaration's `TopDecl`.
pub(super) type BlockMap = BTreeMap<usize, Vec<CstNode>>;

/// The environment key that holds a block parameter; a local binding of the same name does
/// not hide it.
pub(super) fn param_key(name: &str) -> String {
    format!("%param:{name}")
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Explicit,
    Implicit,
    Auto,
}

struct ParamBinder<'a> {
    name: String,
    kind: Kind,
    quantity: Quantity,
    te: Option<&'a CstNode>,
}

fn block_id(body: &CstNode) -> usize {
    body.span.start.offset
}

/// The binders of a `ParamBody`, in order.
fn param_binders(body: &CstNode) -> Vec<ParamBinder<'_>> {
    let mut out = Vec::new();
    for ch in &body.children {
        match ch.kind.as_str() {
            "TypedArg" => {
                let Some(pbl) = ch.child_rule("PiBindListName") else {
                    continue;
                };
                let kind = if ch.child_rule("LBrace").is_none() {
                    Kind::Explicit
                } else if ch.has_token("auto") {
                    Kind::Auto
                } else {
                    Kind::Implicit
                };
                let quantity = match pbl
                    .child_rule("Multiplicity")
                    .map(|m| m.collect_text().trim().to_owned())
                    .as_deref()
                {
                    Some("0") => Quantity::Zero,
                    Some("1") => Quantity::One,
                    _ => Quantity::Many,
                };
                for b in pbl.child_rules("BinderName") {
                    out.push(ParamBinder {
                        name: b.collect_text().trim().to_owned(),
                        kind,
                        quantity,
                        te: pbl.child_rule("TypeExpr"),
                    });
                }
            }
            "PlainBinder" => {
                if let Some(u) = ch.child_rule("UserName") {
                    out.push(ParamBinder {
                        name: u.collect_text().trim().to_owned(),
                        kind: Kind::Explicit,
                        quantity: Quantity::Many,
                        te: ch.child_rule("TypeExpr"),
                    });
                }
            }
            _ => {}
        }
    }
    out
}

/// The explicit parameters of a `ParamBody`, in order.
fn explicit_names(body: &CstNode) -> Vec<String> {
    param_binders(body)
        .into_iter()
        .filter(|b| b.kind == Kind::Explicit)
        .map(|b| b.name)
        .collect()
}

/// The items of a `UsingBody`: `x : T` with its name, a constraint without.
fn using_items(body: &CstNode) -> Vec<(Option<String>, &CstNode)> {
    body.child_rules("UsingItem")
        .into_iter()
        .filter_map(|it| {
            let te = it.child_rule("TypeExpr")?;
            let name = it
                .child_rule("UserName")
                .map(|u| u.collect_text().trim().to_owned());
            Some((name, te))
        })
        .collect()
}

/// The names a top-level declaration defines: the names of a type claim, or the head of a
/// clause.
fn decl_names(td: &CstNode, fixities: &FixityMap) -> Vec<String> {
    if let Some(tyd) = td
        .child_rule("LocalClaim")
        .and_then(|lc| lc.child_rule("TyDecls"))
    {
        return tyd
            .child_rules("Name")
            .into_iter()
            .map(clean_idr_name)
            .collect();
    }
    td.child_rule("Definition")
        .and_then(|d| extract_clause_lhs(d, fixities))
        .map(|l| vec![l.head])
        .unwrap_or_default()
}

/// Whether a declaration can stand inside a `parameters` or `using` block: function
/// claims and definitions, and declarations without code (ADR 0051).
pub(super) fn allowed_in_block(decl: &CstNode) -> bool {
    match decl.kind.as_str() {
        "Definition" => extract_clause_lhs(decl, &FixityMap::default()).is_some(),
        "LocalClaim" | "DataDecl" | "ImplDecl" | "Directive" | "FixDecl" | "FailDecls"
        | "BuiltinDecl" | "CgDirectiveDecl" | "TransformDecl" => true,
        "RunElabDecl" => super::tables::parse_run_elab_derive(decl).is_some(),
        _ => false,
    }
}

impl LowerCtx {
    /// Record the `parameters` blocks of the functions defined in them (pass 1). A clause
    /// without a type claim takes the block's explicit parameters first.
    pub(super) fn register_blocks(&mut self, top_decls: &[(ModulePath, &CstNode)]) {
        let blocks = self.decl_blocks.clone();
        let mut counted = BTreeSet::new();
        for (ns, td) in top_decls {
            let Some(chain) = blocks.get(&td.span.start.offset) else {
                continue;
            };
            let bodies: Vec<&CstNode> = chain.iter().filter(|b| b.kind == "ParamBody").collect();
            if bodies.is_empty() {
                continue;
            }
            let ids: Vec<usize> = bodies.iter().map(|b| block_id(b)).collect();
            for b in &bodies {
                self.block_params.insert(block_id(b), explicit_names(b));
            }
            let nparams: usize = bodies.iter().map(|b| explicit_names(b).len()).sum();
            for raw in decl_names(td, &self.fixities) {
                let sym = qualified_symbol(ns, &raw);
                self.fn_blocks.insert(sym, ids.clone());
                let key = (ns.clone(), raw);
                if td.child_rule("Definition").is_some()
                    && !self.fn_sigs.contains_key(&key)
                    && counted.insert(key.clone())
                    && let Some(e) = self.mod_fns.get_mut(&key)
                {
                    e.1 += nparams;
                }
            }
        }
    }

    /// The declared type of a claim inside blocks: the parameters of the `parameters`
    /// blocks first (outer blocks first), and the items of the `using` blocks whose
    /// variables occur in the type.
    pub(super) fn block_fn_type(&mut self, td: &CstNode, fty: FnType, t: &Tables) -> FnType {
        let Some(chain) = self.decl_blocks.get(&td.span.start.offset).cloned() else {
            return fty;
        };
        let FnType {
            mut ty,
            mut constraints,
        } = fty;
        for body in chain.iter().rev() {
            if body.kind == "ParamBody" {
                let mut autos = Vec::new();
                let binders = param_binders(body);
                for b in &binders {
                    if b.kind == Kind::Auto {
                        autos.extend(self.binder_constraints(b.te, t));
                    }
                }
                for b in binders.iter().rev() {
                    if b.kind == Kind::Auto {
                        continue;
                    }
                    let dom = b.te.map_or(Ty::Undetermined, |te| self.read_ty(te, t));
                    ty = Ty::Pi {
                        name: (b.name != "_").then(|| b.name.clone()),
                        implicit: b.kind == Kind::Implicit,
                        quantity: b.quantity,
                        dom: Box::new(dom),
                        cod: Box::new(ty),
                    };
                }
                autos.append(&mut constraints);
                constraints = autos;
            } else if body.kind == "UsingBody" {
                let mut vars = Vec::new();
                ty.free_vars(&mut vars);
                let mut added = Vec::new();
                let mut binds = Vec::new();
                for (name, te) in using_items(body) {
                    match name {
                        Some(n) if vars.contains(&n) => binds.push((n, self.read_ty(te, t))),
                        Some(_) => {}
                        None => {
                            for c in self.binder_constraints(Some(te), t) {
                                let mut cv = Vec::new();
                                for a in &c.args {
                                    a.free_vars(&mut cv);
                                }
                                if !cv.is_empty() && cv.iter().all(|v| vars.contains(v)) {
                                    added.push(c);
                                }
                            }
                        }
                    }
                }
                for (n, dom) in binds.into_iter().rev() {
                    ty = Ty::Pi {
                        name: Some(n),
                        implicit: true,
                        quantity: Quantity::Zero,
                        dom: Box::new(dom),
                        cod: Box::new(ty),
                    };
                }
                added.append(&mut constraints);
                constraints = added;
            }
        }
        FnType { ty, constraints }
    }

    /// The constraints a binder type `C a` or `(C a, D b)` names.
    fn binder_constraints(&mut self, te: Option<&CstNode>, t: &Tables) -> Vec<Constraint> {
        let Some(e) = te.and_then(|te| te.child_rule("Expr")) else {
            return Vec::new();
        };
        self.read_constraints_expr(e, t)
    }

    /// Enter the `parameters` blocks of the function `sym` for checking or lowering it.
    pub(super) fn enter_blocks(&mut self, sym: &str) {
        self.cur_blocks = self.fn_blocks.get(sym).cloned().unwrap_or_default();
    }

    /// The explicit parameters of the blocks being entered.
    pub(super) fn cur_params(&self) -> Vec<String> {
        self.cur_blocks
            .iter()
            .flat_map(|b| self.block_params.get(b).cloned().unwrap_or_default())
            .collect()
    }

    /// The explicit parameters that a call of `sym` from the current definition passes
    /// implicitly: those of the blocks the two share, outermost first (ADR 0062 `I2`).
    pub(super) fn shared_params(&self, sym: &str) -> Vec<String> {
        let Some(chain) = self.fn_blocks.get(sym) else {
            return Vec::new();
        };
        chain
            .iter()
            .zip(&self.cur_blocks)
            .take_while(|(a, b)| a == b)
            .flat_map(|(b, _)| self.block_params.get(b).cloned().unwrap_or_default())
            .collect()
    }

    /// The arguments that a call of `sym` passes first from the current definition's block
    /// parameters; erased ones are placeholders that the call drops.
    pub(super) fn block_prefix_args(
        &mut self,
        at: &CstNode,
        sym: &str,
        env: &BTreeMap<String, Binding>,
    ) -> Result<Vec<TypedExpr>, String> {
        let names = self.shared_params(sym);
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let mask = self.erasure_mask(sym).unwrap_or_default();
        names
            .iter()
            .enumerate()
            .map(|(i, n)| match env.get(&param_key(n)) {
                _ if mask.get(i).copied().unwrap_or(false) => Ok(TypedExpr::scalar(unit())), // ADR 0307: an erased argument
                Some(Binding::Erased(e)) => self.erased_value(at, n, *e),
                Some(b) => self.eval_binding(at, b),
                None => self.no_value(at, n),
            })
            .collect()
    }
}
