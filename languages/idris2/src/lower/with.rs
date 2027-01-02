//! The clauses with a `with` (ADR 0323, section 3).
//!
//! ```idris
//! f p with (e)
//!   f q1 | r1 = a
//!   _ | r2 = b
//! ```
//!
//! is `f p = aux p e`, where the function `aux` has the clauses `aux q1 r1 = a` and `aux p r2 = b`.
//! `aux` takes the arguments of `f` and the values of the enclosing `with`s before its own.

use super::dependent::replace_type;
use super::dpair::inside;
use super::tables::{Tables, simple_name};
use super::{
    Binding, ClauseArg, IoMode, LowerCtx, OpTree, Pat, TypedExpr, app, call_closure,
    clean_idr_name, clean_sym, collect_free_vars, extract_clause_lhs_from_ca, let_in, make_con,
    simple_fn, split_op_expr_base, unit, unsupported_pattern, var,
};
use mimoid::frontend_ir::FrontendExpr;
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

/// A clause of a function, or of the function that stands for a `with`.
#[derive(Clone, Copy)]
pub(super) struct WithClause<'n> {
    /// The clause itself.
    pub at: &'n CstNode,
    /// The clause whose left side has the patterns of the arguments: the one around it for `_`.
    pub lhs: &'n CstNode,
}

/// The patterns after `|` that a clause has, with those of the clauses around it for `_`.
pub(super) type WithPats<'n> = Vec<&'n CstNode>;

fn with_args<'n>(n: &'n CstNode, out: &mut WithPats<'n>) {
    for c in &n.children {
        match c.kind.as_str() {
            "Expr" => out.push(c),
            "WithArgs" => with_args(c, out),
            _ => {}
        }
    }
}

impl<'n> WithClause<'n> {
    pub fn outermost(ca: &'n CstNode) -> Self {
        Self { at: ca, lhs: ca }
    }

    pub fn rhs(&self) -> Option<&'n CstNode> {
        self.at.child_rule("ParseRHS")
    }

    /// The clauses of the `with` of this clause, whose patterns after `|` are `pats`.
    pub fn inner(&self, pats: &[&'n CstNode]) -> Vec<(WithClause<'n>, WithPats<'n>)> {
        let Some(start) = self.rhs().and_then(|rhs| rhs.child_rule("WithStart")) else {
            return Vec::new();
        };
        start
            .find_all("ClauseAt")
            .into_iter()
            .map(|ca| {
                let mut all = Vec::new();
                let mut lhs = ca;
                if ca.child_rule("WildLhs").is_some() {
                    lhs = self.lhs;
                    all.extend_from_slice(pats);
                }
                with_args(ca, &mut all);
                (WithClause { at: ca, lhs }, all)
            })
            .collect()
    }
}

/// The `(e) proof p` of a `with`.
pub(super) fn problems(rhs: &CstNode) -> Vec<&CstNode> {
    fn go<'n>(n: &'n CstNode, out: &mut Vec<&'n CstNode>) {
        for c in &n.children {
            match c.kind.as_str() {
                "WithProblem" => out.push(c),
                "WithProblems" => go(c, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    if let Some(start) = rhs.child_rule("WithStart") {
        go(start, &mut out);
    }
    out
}

/// The name of the proof that a problem binds.
pub(super) fn proof_name(problem: &CstNode) -> Option<String> {
    problem
        .child_rule("UserName")
        .map(|n| n.collect_text().trim().to_owned())
}

/// The name in the environments of the function for the `with` of `head` whose clauses have
/// `count` patterns after `|`.
pub(super) fn with_key(head: &str, count: usize) -> String {
    format!("{head} |{count}")
}

/// The values after `|` of the application `ae`.
pub(super) fn bars(ae: &CstNode) -> Vec<&CstNode> {
    ae.child_rules("ArgExpr")
        .into_iter()
        .filter(|a| a.has_token("|"))
        .filter_map(|a| a.child_rule("Expr"))
        .collect()
}

pub(super) fn no_enclosing_with(ae: &CstNode, head: &str) -> String {
    format!(
        "{}:{}: `{head} … | …` is outside of a `with` of `{head}`",
        ae.span.start.line, ae.span.start.column
    )
}

fn pattern_variables(p: &Pat, out: &mut BTreeSet<String>) {
    match p {
        Pat::Var(v) => {
            out.insert(v.clone());
        }
        Pat::As(v, p) => {
            out.insert(v.clone());
            pattern_variables(p, out);
        }
        Pat::Con { args, .. } => args.iter().for_each(|p| pattern_variables(p, out)),
        Pat::Succ(p) => pattern_variables(p, out),
        _ => {}
    }
}

/// What the lowering of a right side needs to call the function of its `with`.
pub(super) struct Frame<'a> {
    pub lhs: &'a CstNode,
    pub pats: &'a [&'a CstNode],
    /// The variables of the arguments and of the values of the `with`s around the clause.
    pub params: &'a [String],
    pub param_is_float: &'a [bool],
    /// What is bound around the function.
    pub outer: &'a BTreeMap<String, Binding>,
}

impl LowerCtx {
    /// The patterns of a clause: those of the arguments and those after `|`.
    pub(super) fn with_clause_pats(
        &mut self,
        clause: &WithClause<'_>,
        pats: &[&CstNode],
    ) -> Result<Vec<Pat>, String> {
        if pats.is_empty() {
            return self.extract_clause_arg_pats(clause.lhs);
        }
        let Some(lhs) = extract_clause_lhs_from_ca(clause.lhs, &self.fixities) else {
            return Err(unsupported_pattern(clause.lhs));
        };
        let mut out = Vec::new();
        let mut forced = Vec::new();
        for arg in &lhs.args {
            match arg {
                ClauseArg::Brace(_) => {}
                ClauseArg::Node(n) if self.is_forced(n) => {
                    forced.push(*n);
                    out.push(Pat::Wild); // ADR 0307: the patterns after `|` decide the value
                }
                _ => {
                    if let ClauseArg::Node(n) = arg {
                        self.forced_inside(n, &mut forced);
                    }
                    self.values_after_bar = true;
                    let pat = self.lower_clause_arg_pat(arg);
                    self.values_after_bar = false;
                    out.push(pat?);
                }
            }
        }
        for p in pats {
            out.push(self.lower_pat(p)?);
        }
        let mut bound = BTreeSet::new();
        for p in &out {
            pattern_variables(p, &mut bound);
        }
        for nm in forced.iter().flat_map(|n| n.find_all("Name")) {
            let raw = clean_idr_name(nm);
            if !bound.contains(&raw) {
                self.resolve(nm, &raw, &BTreeMap::new())?;
            }
        }
        Ok(out)
    }

    fn forced_inside<'n>(&mut self, n: &'n CstNode, out: &mut Vec<&'n CstNode>) {
        if matches!(n.kind.as_str(), "OpExprBase" | "AppExpr") && self.is_forced(n) {
            out.push(n);
            return;
        }
        for c in &n.children {
            self.forced_inside(c, out);
        }
    }

    /// Whether the pattern `n` applies a function, such as `xs ++ [x]`: in a clause of a `with`,
    /// the patterns after `|` decide its value.
    pub(super) fn is_forced(&mut self, n: &CstNode) -> bool {
        let mut n = n;
        loop {
            if n.kind == "OpExprBase" && n.child_rule("OpTail").is_some() {
                let Some(OpTree::BinOp { op, op_node, .. }) = split_op_expr_base(n, &self.fixities)
                else {
                    return false;
                };
                let operator = !matches!(op.as_str(), "::" | "," | "#" | "$" | "=");
                return operator && matches!(self.resolve_pat_ctor(op_node, &op), Ok(None));
            }
            if n.kind == "AppExpr" && n.child_rule("ArgExpr").is_some() {
                let Some(nm) = n.child_rule("SimpleExpr").and_then(simple_name) else {
                    return false;
                };
                let raw = clean_idr_name(nm);
                return raw.starts_with(|c: char| c.is_lowercase())
                    && matches!(self.resolve_pat_ctor(nm, &raw), Ok(None));
            }
            let Some(next) = inside(n) else {
                return false;
            };
            n = next;
        }
    }

    /// The right side `rhs`, with a `with`, of the clause at `frame`, in the environment `env`.
    pub(super) fn lower_with(
        &mut self,
        ca: &CstNode,
        frame: &Frame<'_>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<FrontendExpr, String> {
        let clause = WithClause {
            at: ca,
            lhs: frame.lhs,
        };
        let Some(rhs) = clause.rhs() else {
            return Ok(unit()); // ADR 0307: a clause without a right side
        };
        let head = extract_clause_lhs_from_ca(frame.lhs, &self.fixities)
            .map(|l| l.head)
            .unwrap_or_default();
        let problems = problems(rhs);
        let mut values = Vec::new();
        for p in &problems {
            let value = self.lower_simpler_expr(p, env, scope, IoMode::Make)?.expr;
            values.push((self.fresh.fresh("_with"), value));
        }
        let name = clean_sym(&head);
        let sym = self.fresh.fresh(&format!("{name}_with"));
        let arity = frame.params.len() + problems.len();
        let params: Vec<String> = (0..arity)
            .map(|i| self.fresh.fresh(&format!("_{name}_w{i}")))
            .collect();
        let mut inner_scope = scope.clone();
        inner_scope.extend(params.iter().cloned());
        let mut zeros = Vec::new();
        for (outer, inner) in frame.params.iter().zip(&params) {
            let kind = self.erased_params.get(outer).copied();
            zeros.push(kind.is_some());
            self.erased_params
                .extend(kind.map(|kind| (inner.clone(), kind)));
        }
        self.local_zeros.insert(sym.clone(), zeros);
        let mut outer = frame.outer.clone();
        let mut proofs = Vec::new();
        for proof in problems.iter().filter_map(|p| proof_name(p)) {
            let v = self.fresh.fresh("_proof");
            inner_scope.insert(v.clone());
            outer.insert(
                proof,
                Binding::Val {
                    var: v.clone(),
                    is_float: false,
                },
            );
            proofs.push(v);
        }
        let clauses = clause.inner(frame.pats);
        let explicit = arity - frame.pats.len() - problems.len();
        for (c, pats) in &clauses {
            let found = extract_clause_lhs_from_ca(c.lhs, &self.fixities);
            let same = found.is_some_and(|l| l.head == head && l.explicit_arity() == explicit);
            if !same || pats.len() != arity - explicit {
                return Err(format!(
                    "{}:{}: this clause does not have the arguments of the `with` of `{head}`",
                    c.at.span.start.line, c.at.span.start.column
                ));
            }
        }
        let key = with_key(&head, arity - explicit);
        let returns_io = mode == IoMode::Run;
        let binding = |caps: &[String]| Binding::LocalFn {
            sym: sym.clone(),
            caps: caps.to_vec(),
            arity,
            ret_float: false,
            returns_io,
        };
        let refl = make_con(self.ctors.get_or_register("Refl", 0), "Refl", Vec::new());
        let mut body_of = |ctx: &mut Self, caps: &[String]| {
            outer.insert(key.clone(), binding(caps));
            let body = ctx.lower_parsed_clauses_in(
                &clauses,
                &params,
                frame.param_is_float,
                &outer,
                &inner_scope,
                mode,
            )?;
            Ok::<_, String>(
                proofs
                    .iter()
                    .fold(body, |body, v| let_in(v, refl.clone(), body)),
            )
        };
        let before = self.emitted();
        let mut body = body_of(self, &[])?;
        let bound: BTreeSet<String> = params.iter().cloned().collect();
        let mut free = BTreeSet::new();
        collect_free_vars(&body, &bound, &mut free);
        let caps: Vec<String> = free.into_iter().filter(|v| scope.contains(v)).collect();
        let calls_itself = rhs
            .find_all("ArgExpr")
            .iter()
            .any(|a| a.has_token("|") || !a.find_all("ArgExpr").is_empty());
        if !caps.is_empty() && calls_itself {
            self.discard_since(before);
            body = body_of(self, &caps)?;
        }
        let args = caps
            .iter()
            .chain(frame.params)
            .chain(values.iter().map(|(v, _)| v))
            .map(var)
            .collect();
        let mut all = caps.clone();
        all.extend(params);
        self.funcs.push(simple_fn(&sym, false, all, body));
        let call = app(&sym, args);
        Ok(values
            .into_iter()
            .rev()
            .fold(call, |call, (v, value)| let_in(v, value, call)))
    }

    /// `head args | values`, a call of the function of the `with` around it.
    pub(super) fn lower_with_call(
        &mut self,
        ae: &CstNode,
        head: Option<String>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        mode: IoMode,
    ) -> Result<TypedExpr, String> {
        let values = bars(ae);
        let head = head.unwrap_or_default();
        let Some(Binding::LocalFn {
            sym,
            caps,
            arity,
            returns_io,
            ..
        }) = env.get(&with_key(&head, values.len())).cloned()
        else {
            return Err(no_enclosing_with(ae, &head));
        };
        let zeros = self.local_zeros.get(&sym).cloned().unwrap_or_default();
        let mut args = Vec::new();
        for a in ae.child_rules("ArgExpr") {
            if let Some(se) = a.child_rule("SimpleExpr") {
                let zero = zeros.get(args.len()).copied().unwrap_or(false);
                args.push(if zero {
                    unit() // ADR 0307: an erased argument
                } else {
                    self.lower_simple_expr(se, env, scope)?.expr
                });
            }
        }
        let explicit = arity - values.len();
        if args.len() < explicit {
            return Err(no_enclosing_with(ae, &head));
        }
        let rest = args.split_off(explicit);
        for v in values {
            args.push(self.lower_expr(v, env, scope)?.expr);
        }
        let full: Vec<FrontendExpr> = caps.iter().map(var).chain(args).collect();
        let expr = if returns_io && rest.is_empty() {
            match mode {
                IoMode::Run => app(sym, full),
                IoMode::Make => self.wrap_io_call(&sym, full),
            }
        } else {
            let call = app(sym, full);
            let e = if rest.is_empty() {
                call
            } else {
                call_closure(call, rest)
            };
            if mode == IoMode::Run {
                self.run_action(e)
            } else {
                e
            }
        };
        Ok(TypedExpr::scalar(expr))
    }

    /// The type `sig` in a clause of a `with`: the value `e` of the `with` has the form of the
    /// pattern `r`. `names` gives the variables of the clause around it that are parameters of
    /// `sig`.
    pub(super) fn with_refined(
        &mut self,
        t: &Tables,
        sig: &Ty,
        e: &CstNode,
        r: &CstNode,
        names: &BTreeMap<String, Ty>,
    ) -> Ty {
        let Some(e) = e
            .child_rule("BracketedExpr")
            .and_then(|b| b.child_rule("TypeExpr"))
        else {
            return sig.clone();
        };
        let e = self
            .read_type_with(e, t, &BTreeSet::new())
            .subst_vars(names);
        if e.has_undetermined() {
            return sig.clone();
        }
        let value = self.pattern_value(r, t);
        if value.has_undetermined() && matches!(value, Ty::Undetermined) {
            return sig.clone();
        }
        replace_type(sig, &e, &value)
    }
}
