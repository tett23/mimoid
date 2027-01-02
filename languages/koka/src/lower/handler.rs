//! Handlers (ADR 0328).
//!
//! An operation declared as `ctl` or `final ctl` gives `Resumed v` or `Unwind m p`. The place of
//! the operation raises `Unwind m p` as an exception, so that every `finally` between it and the
//! handler runs; the handler whose marker is `m` receives it. A clause that does not resume thus
//! resumes with `Unwind`, and `p` says how the value of the handler is computed.

use super::*;
use mimoid_lang_common::early_return::{children, children_mut, jumps_to};
use mimoid_lang_common::ir::join_expr;

/// The operation that gives a new marker. The entry handles it.
const MARKER_LABEL: &str = "std__core__hnd__marker";

/// Prefix of the hidden names that mark the operations declared as `ctl` or `final ctl`.
const CTL_PREFIX: &str = "%ctl:";

/// Prefix of the hidden names that mark the operations declared as `fun`.
const FUN_PREFIX: &str = "%fun:";

/// The clauses of a handler, which `with`, `handle` and `handler` share.
#[derive(Default)]
struct HandlerClauses<'a> {
    ops: Vec<OpClause<'a>>,
    vals: Vec<(String, &'a CstNode)>,
    ret: Option<&'a CstNode>,
    initially: Option<&'a CstNode>,
    finally: Option<&'a CstNode>,
}

struct OpClause<'a> {
    name: String,
    sort: OpSort,
    node: &'a CstNode,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpSort {
    Fun,
    Ctl,
    FinalCtl,
    RawCtl,
}

/// The constructors of the values that the lowering makes.
#[derive(Clone, Copy)]
enum Exit {
    /// The value of the operation.
    Resumed,
    /// The marker of a handler, and one of the constructors below.
    Unwind,
    /// The value of the handler.
    Done,
    /// A function that computes the value of the handler.
    Run,
    /// An exception that the handler raises.
    Raise,
}

pub(crate) fn is_raw_ctl_sort(text: &str) -> bool {
    let text = text.trim();
    text.starts_with("raw") || text == "rcontrol"
}

/// The kind of the clause `hop` of an operation.
fn op_sort(hop: &CstNode) -> OpSort {
    let text = hop
        .child_rule("OpSortClause")
        .map(CstNode::collect_text)
        .unwrap_or_default();
    match text.trim() {
        "" | "fun" => OpSort::Fun,
        "ctl" | "control" => OpSort::Ctl,
        t if is_raw_ctl_sort(t) => OpSort::RawCtl,
        _ => OpSort::FinalCtl,
    }
}

/// The clauses that `h` has itself: the `HandlerOp`s, and `finally` and `initially`.
pub(crate) fn handler_ops(h: &CstNode) -> (Vec<&CstNode>, Vec<&CstNode>) {
    let own = h.child_rule("OpClauses").unwrap_or(h);
    let mut others = own.find_all("HandlerOpX");
    if others.is_empty() {
        return (own.find_all("HandlerOp"), others);
    }
    let ops = others
        .iter()
        .filter_map(|x| x.child_rule("HandlerOp"))
        .collect();
    others.retain(|x| x.child_rule("HandlerOp").is_none());
    (ops, others)
}

/// The block that is the body of a clause.
pub(crate) fn clause_block(clause: &CstNode) -> Option<&CstNode> {
    clause
        .child_rule("BodyExpr")
        .and_then(|be| be.child_rule("BlockExpr"))
        .or_else(|| clause.child_rule("BlockExpr"))
}

/// The hidden name that marks the operation `label` as `ctl` or `final ctl`.
pub(super) fn ctl_name(label: &str) -> String {
    format!("{CTL_PREFIX}{label}")
}

/// The hidden name that marks the operation `label` as `fun`.
pub(super) fn fun_name(label: &str) -> String {
    format!("{FUN_PREFIX}{label}")
}

/// Whether the declaration `od` of an operation is not `fun` or `val`.
pub(super) fn declares_ctl(od: &CstNode) -> bool {
    od.child_rule("OpSortDecl")
        .is_some_and(|s| s.collect_text().trim() != "fun")
}

/// Whether the declaration `od` of an operation is `fun`.
pub(super) fn declares_fun(od: &CstNode) -> bool {
    od.child_rule("OpSortDecl")
        .is_some_and(|s| s.collect_text().trim() == "fun")
}

/// ADR 0430: returns true when every escaping `resume` inside `node` sits in a called position
/// within a closure that is directly returned or passed as an argument to a returned constructor.
fn adr0430_returned_resume_ok(node: &CstNode, plans: &BTreeMap<typeck::Key, Plan>) -> bool {
    fn check_closure_body(node: &CstNode, plans: &BTreeMap<typeck::Key, Plan>) -> bool {
        if node.kind == "HandlerOp" && matches!(op_sort(node), OpSort::Ctl | OpSort::RawCtl) {
            return true;
        }
        if node.kind == "IdCon" {
            let name = node.collect_text();
            let trimmed = name.trim();
            if trimmed == "resume-shallow" {
                return false;
            }
            if trimmed == "resume" {
                return false;
            }
        }
        if node.kind == "AppExpr"
            && let Some(atom) = node.child_rule("Atom")
            && let Some(ic) = atom.child_rule("IdCon")
            && ic.collect_text().trim() == "resume"
        {
            let has_applier = node
                .children
                .iter()
                .any(|c| !c.is_token && c.kind == "Applier");
            if !has_applier {
                return false;
            }
            return node
                .children
                .iter()
                .filter(|c| !c.is_token && c.kind != "Atom")
                .all(|c| check_closure_body(c, plans));
        }
        node.children.iter().filter(|c| !c.is_token).all(|c| {
            if node.kind == "DotSuffix"
                && c.kind == "IdCon"
                && matches!(plans.get(&typeck::key(c)), Some(Plan::ResumeContext(_)))
            {
                return true;
            }
            check_closure_body(c, plans)
        })
    }

    fn check_returned_arg(node: &CstNode, plans: &BTreeMap<typeck::Key, Plan>) -> bool {
        if resume_in_function(node, false, plans).is_none() {
            return true;
        }
        if let Some(lam) = node.child_rule("Lambda").or_else(|| {
            node.child_rule("BasicExpr")
                .and_then(|b| b.child_rule("Lambda"))
        }) {
            return check_closure_body(lam, plans);
        }
        if let Some(b) = node.child_rule("Block") {
            return check_closure_body(b, plans);
        }
        check_tail(node, plans)
    }

    fn check_tail(node: &CstNode, plans: &BTreeMap<typeck::Key, Plan>) -> bool {
        if resume_in_function(node, false, plans).is_none() {
            return true;
        }
        match node.kind.as_str() {
            "BlockExpr" => node
                .child_rule("Expr")
                .is_some_and(|e| check_tail(e, plans)),
            "Block" => {
                let Some(sts) = node.find_first("Statements") else {
                    return true;
                };
                let mut seqs = Vec::new();
                collect_stmt_seqs(sts, &mut seqs);
                let Some((last, init)) = seqs.split_last() else {
                    return false;
                };
                let init_ok = init.iter().all(|s| {
                    s.children
                        .iter()
                        .filter(|c| !c.is_token && c.kind != "StatementSeq")
                        .all(|c| resume_in_function(c, false, plans).is_none())
                });
                let last_ok = last
                    .child_rule("Expr")
                    .or_else(|| last.child_rule("ExprStatement"))
                    .is_some_and(|c| check_tail(c, plans));
                init_ok && last_ok
            }
            "ExprStatement" => node
                .child_rule("BasicExpr")
                .is_some_and(|b| check_tail(b, plans)),
            "Expr" | "BasicExpr" | "OpExpr" | "NtlExpr" | "PrefixExpr" | "NtlPrefixExpr"
            | "AExpr" | "ParenExpr" | "ThenExpr" => {
                let non_tok: Vec<&CstNode> = node.children.iter().filter(|c| !c.is_token).collect();
                non_tok.len() == 1 && check_tail(non_tok[0], plans)
            }
            "Lambda" => check_closure_body(node, plans),
            "IfExpr" => {
                let Some(cond) = node.child_rule("NtlExpr") else {
                    return false;
                };
                if resume_in_function(cond, false, plans).is_some() {
                    return false;
                }
                let then_ok = node
                    .child_rule("ThenExpr")
                    .is_none_or(|t| check_tail(t, plans));
                let elif_ok = node.child_rules("ElifPart").into_iter().all(|el| {
                    el.child_rule("NtlExpr")
                        .is_none_or(|c| resume_in_function(c, false, plans).is_none())
                        && el
                            .child_rule("ThenExpr")
                            .is_none_or(|t| check_tail(t, plans))
                });
                let else_ok = node
                    .child_rule("BlockExpr")
                    .is_none_or(|b| check_tail(b, plans));
                then_ok && elif_ok && else_ok
            }
            "MatchExpr" => {
                if let Some(scrut) = node
                    .child_rule("NtlExpr")
                    .or_else(|| node.child_rule("Expr"))
                    && resume_in_function(scrut, false, plans).is_some()
                {
                    return false;
                }
                node.find_all("MatchRule").into_iter().all(|r| {
                    r.child_rule("BlockExpr")
                        .is_none_or(|b| check_tail(b, plans))
                })
            }
            "AppExpr" | "NtlAppExpr" => {
                let Some(atom) = node.child_rule("Atom") else {
                    return false;
                };
                if resume_in_function(atom, false, plans).is_some() {
                    return false;
                }
                let check_applier = |ap: &CstNode| {
                    ap.child_rules("Argument").into_iter().all(|arg| {
                        arg.child_rule("Expr")
                            .or_else(|| {
                                arg.child_rule("AExpr").and_then(|ae| ae.child_rule("Expr"))
                            })
                            .is_none_or(|e| check_returned_arg(e, plans))
                    })
                };
                node.children
                    .iter()
                    .filter(|c| !c.is_token && c.kind != "Atom")
                    .all(|suffix| match suffix.kind.as_str() {
                        "Applier" => check_applier(suffix),
                        "DotSuffix" => {
                            suffix.child_rule("Applier").is_none_or(check_applier)
                                && suffix.children.iter().filter(|c| !c.is_token).all(|c| {
                                    c.kind == "Applier"
                                        || resume_in_function(c, false, plans).is_none()
                                })
                        }
                        "Block" | "Lambda" => check_closure_body(suffix, plans),
                        _ => false,
                    })
            }
            "Atom" => {
                let non_tok: Vec<&CstNode> = node.children.iter().filter(|c| !c.is_token).collect();
                non_tok.len() == 1 && check_tail(non_tok[0], plans)
            }
            _ => false,
        }
    }

    check_tail(node, plans)
}

/// The first `resume` of the body `node` of a clause that is in a function. A function may run
/// it after the clause.
fn resume_in_function<'a>(
    node: &'a CstNode,
    in_function: bool,
    plans: &BTreeMap<typeck::Key, Plan>,
) -> Option<&'a CstNode> {
    let within = match node.kind.as_str() {
        "IdCon" if in_function => {
            let name = node.collect_text();
            return matches!(name.trim(), "resume" | "resume-shallow").then_some(node);
        }
        // The `resume` of a clause of another handler is its own.
        "HandlerOp" if matches!(op_sort(node), OpSort::Ctl | OpSort::RawCtl) => return None,
        "HandlerOp" | "HandlerOpX" | "Lambda" | "LocalFunDecl" => true,
        _ => in_function,
    };
    let mut rest = within;
    for child in node.children.iter().filter(|c| !c.is_token) {
        if node.kind == "DotSuffix"
            && child.kind == "IdCon"
            && matches!(plans.get(&typeck::key(child)), Some(Plan::ResumeContext(_)))
        {
            continue;
        }
        // A block that is an argument is a function.
        let block = child.kind == "Block" && node.kind == "AppExpr"
            || child.kind == "Expr"
                && matches!(node.kind.as_str(), "AExpr" | "Argument" | "Indexer")
                && child.child_rule("Block").is_some();
        if let Some(found) = resume_in_function(child, rest || block, plans) {
            return Some(found);
        }
        // What follows `with` is a function.
        rest |= child.kind == "WithStat" && !runs_the_rest(child)
            || child.kind == "DeclStatement"
                && child
                    .child_rule("WithStat")
                    .is_some_and(|ws| !runs_the_rest(ws));
    }
    None
}

/// The parts of an expression that a `resume` of the clause can be in. The body of another
/// handler is a function.
fn has_resume(e: &FrontendExpr) -> bool {
    match e {
        FrontendExpr::Resume(_) => true,
        FrontendExpr::Handle { .. } => false,
        _ => children(e).into_iter().any(has_resume),
    }
}

/// Rewrite the argument of every `resume` of `e`, and the `resume` itself, with `f`.
fn map_resumes(e: &mut FrontendExpr, f: &mut dyn FnMut(FrontendExpr) -> FrontendExpr) {
    match e {
        FrontendExpr::Handle { .. } => {}
        FrontendExpr::Resume(v) => {
            map_resumes(v, f);
            let v = take(v);
            *e = f(v);
        }
        _ => {
            for child in children_mut(e) {
                map_resumes(child, f);
            }
        }
    }
}

/// The parts of `e` whose value is the value of `e`, when `e` is not itself such a part.
fn tails(e: &mut FrontendExpr) -> Option<Vec<&mut FrontendExpr>> {
    use FrontendExpr as E;
    Some(match e {
        E::Let { body, .. } | E::LetThunk { body, .. } | E::LetRec { body, .. } => vec![body],
        E::Join { body, cont, .. } => vec![body, cont],
        // Its value is that of the join point.
        E::Jump { .. } => Vec::new(),
        E::If {
            then_br, else_br, ..
        } => vec![then_br, else_br],
        E::Case { alts, default, .. } => alts
            .iter_mut()
            .map(|a| &mut a.body)
            .chain(default.as_deref_mut())
            .collect(),
        _ => return None,
    })
}

/// Rewrite the parts that give the value of `e`.
fn map_tails(e: &mut FrontendExpr, f: &mut dyn FnMut(FrontendExpr) -> FrontendExpr) {
    match tails(e) {
        Some(parts) => parts.into_iter().for_each(|part| map_tails(part, f)),
        None => {
            let part = take(e);
            *e = f(part);
        }
    }
}

/// The value that `part` resumes with, when it is a `resume`.
fn resumed(mut part: FrontendExpr) -> Result<FrontendExpr, FrontendExpr> {
    match &mut part {
        FrontendExpr::Resume(v) => Ok(take(v)),
        _ => Err(part),
    }
}

/// Whether nothing of the clause `body` runs after a `resume`, and whether each of its branches
/// resumes.
fn resumes_last(body: &FrontendExpr) -> (bool, bool) {
    let mut body = body.clone();
    let mut every = true;
    map_tails(&mut body, &mut |part| match resumed(part) {
        Ok(v) => v,
        Err(part) => {
            every &= has_resume(&part);
            part
        }
    });
    (!has_resume(&body), every)
}

/// `Let` of a new variable.
fn bind(
    fresh: &mut Fresh,
    name: &str,
    value: FrontendExpr,
    body: impl FnOnce(&mut Fresh, FrontendExpr) -> FrontendExpr,
) -> FrontendExpr {
    let v = fresh.fresh(name);
    let body = body(fresh, var(&v));
    let_in(v, value, body)
}

fn then(fresh: &mut Fresh, first: FrontendExpr, next: FrontendExpr) -> FrontendExpr {
    let_in(fresh.fresh("_seq"), first, next)
}

/// Whether `mods` install a handler that needs a marker.
pub(super) fn uses_markers<'a>(funcs: impl IntoIterator<Item = &'a FrontendFunc>) -> bool {
    fn uses(e: &FrontendExpr) -> bool {
        matches!(e, FrontendExpr::Perform { op, .. } if op == MARKER_LABEL)
            || children(e).into_iter().any(uses)
    }
    funcs.into_iter().any(|f| uses(&f.body))
}

/// Run `body` with a source of markers: 0, 1, …
pub(super) fn with_markers(body: FrontendExpr) -> FrontendExpr {
    let mut fresh = Fresh::with_prefix("_markers");
    bind(
        &mut fresh,
        "_cell",
        prim(PrimOp::RefNew, vec![int(1)]),
        |fresh, cell| {
            let next = bind(
                fresh,
                "_marker",
                prim(PrimOp::RefGet, vec![cell.clone()]),
                |fresh, m| {
                    let after = prim(PrimOp::Add, vec![m.clone(), int(1)]);
                    then(fresh, prim(PrimOp::RefSet, vec![cell, after]), m)
                },
            );
            let clause = FrontendHandler {
                op: MARKER_LABEL.to_owned(),
                effect_match: None,
                params: Vec::new(),
                kind: HandlerKind::TailResumptive,
                body: resume_expr(next),
            };
            handle_expr(body, vec![clause], None)
        },
    )
}

impl LowerCtx {
    /// The clauses of the handler `h`.
    fn handler_clauses<'a>(&mut self, h: &'a CstNode) -> Result<HandlerClauses<'a>, String> {
        let mut out = HandlerClauses::default();
        let (ops, others) = handler_ops(h);
        for x in others {
            let (slot, name) = if x.child_rule("ParamId").is_some() || x.has_token("initially") {
                (&mut out.initially, "initially")
            } else {
                (&mut out.finally, "finally")
            };
            if slot.replace(x).is_some() {
                return Err(format!(
                    "{}:{}: a handler has more than one `{name}` clause",
                    x.span.start.line, x.span.start.column
                ));
            }
        }
        for hop in ops {
            let name = |q: &CstNode| q.collect_text().trim().to_owned();
            match hop.child_rule("QIdentifier").map(name) {
                None => out.ret = Some(hop),
                Some(name) if hop.child_rule("BodyExpr").is_none() => out.vals.push((name, hop)),
                Some(name) => out.ops.push(OpClause {
                    name,
                    sort: op_sort(hop),
                    node: hop,
                }),
            }
        }
        Ok(out)
    }

    /// `handler { clauses }`, a function of the action, or `handle(action) { clauses }`.
    pub(super) fn handler_value(
        &mut self,
        h: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if h.has_token("named") {
            return self.stop_expression(h);
        }
        self.register_with_ops(h);
        let given = match h.child_rule("NtlExpr") {
            Some(e) => Some(self.lower_ntl_expr(e, env, scope)?.expr),
            None => None,
        };
        let action = self.fresh.fresh("_action");
        let mut inner = scope.clone();
        inner.insert(action.clone());
        let body = TypedExpr::scalar(call_clo(var(&action), Vec::new()));
        let body = self.handle(h, body, env, &inner)?.expr;
        Ok(TypedExpr::scalar(match given {
            Some(given) => let_in(action, given, body),
            None => self.lift_closure(vec![action], body, scope),
        }))
    }

    /// The parameter `raw` of a clause.
    fn clause_param(
        &mut self,
        raw: Option<&CstNode>,
        env: &mut BTreeMap<String, Binding>,
        scope: &mut BTreeSet<String>,
    ) -> String {
        let raw = raw.map_or_else(|| "_p".to_owned(), |p| p.collect_text().trim().to_owned());
        let var = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
        scope.insert(var.clone());
        let is_array = false;
        env.insert(
            raw,
            Binding::Val {
                var: var.clone(),
                is_array,
            },
        );
        var
    }

    /// The body of a clause, which is a function.
    fn clause_body(
        &mut self,
        clause: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let Some(ble) = clause_block(clause) else {
            return Ok(self.stop_expression(clause)?.expr);
        };
        let body = self.lower_block_expr(ble, env, scope)?.expr;
        self.function_body(body)
    }

    /// Run `body` under the handler `h`.
    pub(super) fn handle(
        &mut self,
        h: &CstNode,
        body: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let clauses = self.handler_clauses(h)?;
        let mut res = body.expr;
        let marker = self.fresh.fresh("_marker");
        let mut handlers = Vec::new();
        let mut receives = false;

        let mut vals = Vec::new();
        for (name, clause) in &clauses.vals {
            let value = self.clause_body(clause, env, scope)?;
            let v = self.fresh.fresh(&format!("_{}", clean_sym(name)));
            let op_label = self.op_label(name);
            let res_val = if self.scope.has_main && self.is_fun_op(&op_label) {
                self.exit(Exit::Resumed, vec![var(&v)])
            } else {
                var(&v)
            };
            handlers.push(FrontendHandler {
                op: op_label,
                effect_match: None,
                params: Vec::new(),
                kind: HandlerKind::TailResumptive,
                body: resume_expr(res_val),
            });
            vals.push((v, value));
        }
        let mut exn = None;
        for clause in &clauses.ops {
            let resumes = matches!(clause.sort, OpSort::Ctl | OpSort::RawCtl);
            let escaped = clause_block(clause.node).and_then(|ble| {
                resume_in_function(ble, !resumes || is_throw_exn(&clause.name), &self.plans)
            });
            let mut env = env.clone();
            let mut scope = scope.clone();
            let mut params: Vec<String> = clause
                .node
                .child_rule("OpParams")
                .map(|ps| ps.child_rules("OpParam"))
                .unwrap_or_default()
                .into_iter()
                .map(|p| self.clause_param(p.child_rule("ParamId"), &mut env, &mut scope))
                .collect();
            let op_label = self.op_label(&clause.name);
            let is_ctl = self.is_ctl(&op_label);
            let is_fun_op = self.scope.has_main && self.is_fun_op(&op_label);
            // ADR 0430: allow ordinary `ctl` clauses to return a closure (or constructor holding
            // closures) that calls `resume`, reusing `HandlerKind::CaptureCont`.
            let capture_ordinary = self.scope.has_main
                && is_ctl
                && clause.sort == OpSort::Ctl
                && !is_throw_exn(&clause.name)
                && clauses.finally.is_none()
                && escaped.is_some()
                && clause_block(clause.node)
                    .is_some_and(|ble| adr0430_returned_resume_ok(ble, &self.plans));
            let refused = if capture_ordinary {
                None
            } else {
                escaped.map(|at| {
                    format!(
                        "{}:{}: `resume` inside a function value is not supported",
                        at.span.start.line, at.span.start.column
                    )
                })
            };
            let context = (is_ctl && clause.sort == OpSort::RawCtl).then(|| {
                let name = self.fresh.fresh("_rcontext");
                env.insert(
                    "rcontext".to_owned(),
                    Binding::Val {
                        var: name.clone(),
                        is_array: false,
                    },
                );
                scope.insert(name.clone());
                name
            });
            let captured_resume = capture_ordinary.then(|| {
                let name = self.fresh.fresh("_captured_resume");
                env.insert(
                    "resume".to_owned(),
                    Binding::Val {
                        var: name.clone(),
                        is_array: false,
                    },
                );
                scope.insert(name.clone());
                name
            });
            let stops = refused.is_some();
            let body = match refused {
                Some(error) => self.stop_or_error(error)?.expr,
                None => self.clause_body(clause.node, &env, &scope)?,
            };
            if is_throw_exn(&clause.name) {
                exn = Some((params, body, scope));
                continue;
            }
            receives |= is_ctl || is_fun_op;
            let context = context.filter(|name| {
                let mut free = BTreeSet::new();
                collect_free_vars(&body, &BTreeSet::new(), &mut free);
                free.contains(name)
            });
            let captured_resume = captured_resume.filter(|name| {
                let mut free = BTreeSet::new();
                collect_free_vars(&body, &BTreeSet::new(), &mut free);
                free.contains(name)
            });
            let (kind, body) = if let Some(context) = context {
                let raw = self.fresh.fresh("_raw_resume");
                let mut body = body;
                let (rc_ctor, _) = self.resume_context_ctor();
                self.rewrite_tail_rcontext_resume(&mut body, &context, &raw, &rc_ctor);
                let mut free = BTreeSet::new();
                collect_free_vars(&body, &BTreeSet::new(), &mut free);
                params.push(raw.clone());
                let body = if free.contains(&context) {
                    let pair = self.wrap_raw_context(&raw, &marker);
                    let_in(context, pair, body)
                } else {
                    body
                };
                (HandlerKind::CaptureCont, body)
            } else if let Some(resume_var) = captured_resume {
                let raw = self.fresh.fresh("_raw_resume");
                let clo = self.wrap_raw_resume(&raw, &marker);
                params.push(raw);
                (HandlerKind::CaptureCont, let_in(resume_var, clo, body))
            } else if stops {
                (HandlerKind::TailResumptive, resume_expr(body))
            } else {
                match self.op_clause(
                    clause,
                    is_ctl,
                    is_fun_op,
                    body,
                    &marker,
                    &scope,
                    &mut params,
                ) {
                    Ok(clause) => clause,
                    Err(error) => {
                        let stop = self.stop_or_error(error)?.expr;
                        (HandlerKind::TailResumptive, resume_expr(stop))
                    }
                }
            };
            handlers.push(FrontendHandler {
                op: op_label,
                effect_match: None,
                params,
                kind,
                body,
            });
        }
        let mut ret = None;
        if let Some(clause) = clauses.ret {
            let mut env = env.clone();
            let mut scope = scope.clone();
            let v = self.clause_param(clause.child_rule("ParamId"), &mut env, &mut scope);
            ret = Some((v, self.clause_body(clause, &env, &scope)?));
        }

        if let Some((params, clause, scope)) = exn {
            // The clause runs outside the handler. `Unwind` is not an exception of the program.
            let alone = handlers.is_empty() && ret.is_none();
            let x = (params.into_iter().next()).unwrap_or_else(|| self.fresh.fresh("_ex"));
            let clause = if alone {
                clause
            } else {
                receives = true;
                let run = self.lift_closure(Vec::new(), clause, &scope);
                throw_expr(self.unwind(&marker, Exit::Run, run))
            };
            let clause = self.unless_unwind(&x, clause);
            let clause = let_in(mask::EXN_CATCH_MARK, var(&x), clause);
            res = try_catch(res, x, clause);
        }
        if handlers.is_empty() {
            if let Some((v, e)) = ret {
                res = let_in(v, res, e);
            }
        } else {
            res = handle_expr(res, handlers, ret.map(|(v, e)| (v, Box::new(e))));
        }
        for (v, value) in vals.into_iter().rev() {
            res = let_in(v, value, res);
        }
        if receives && self.scope.has_main {
            res = self.receive(&marker, res);
            res = let_in(marker, perform(None, MARKER_LABEL, Vec::new()), res);
        }
        if let Some(clause) = clauses.finally {
            let finalizer = self.clause_body(clause, env, scope)?;
            let finalizer = self.lift_closure(Vec::new(), finalizer, scope);
            res = externs::finally_around(&mut self.fresh, finalizer, res);
        }
        if let Some(clause) = clauses.initially {
            let mut env = env.clone();
            let mut scope = scope.clone();
            let v = self.clause_param(clause.child_rule("ParamId"), &mut env, &mut scope);
            let first = self.clause_body(clause, &env, &scope)?;
            res = then(&mut self.fresh, let_in(v, exact::lit(0), first), res);
        }
        Ok(if clauses.ret.is_some() {
            TypedExpr::scalar(res)
        } else {
            TypedExpr { expr: res, ..body }
        })
    }

    /// Whether the symbol `sym` is a declared effect operation (`fun`, `ctl`, `final ctl`, or `val`).
    pub(super) fn is_effect_op_sym(&self, sym: &str) -> bool {
        let key = mask::eff_of_op_key(sym);
        self.effect_ops.contains_key(&key)
            || self
                .scope
                .env
                .modules
                .values()
                .any(|m| m.names.iter().any(|n| n.name == key))
    }

    /// Whether the operation `label` is declared as `ctl` or `final ctl`.
    fn is_ctl(&self, label: &str) -> bool {
        let name = ctl_name(label);
        self.effect_ops.contains_key(&name)
            || (self.scope.env.modules.values()).any(|m| m.names.iter().any(|n| n.name == name))
    }

    /// Whether the operation `label` is declared as `fun`.
    fn is_fun_op(&self, label: &str) -> bool {
        let name = fun_name(label);
        self.effect_ops.contains_key(&name)
            || (self.scope.env.modules.values()).any(|m| m.names.iter().any(|n| n.name == name))
    }

    /// The clause `clause` of an operation, with the lowered `body`.
    #[allow(clippy::too_many_arguments)]
    fn op_clause(
        &mut self,
        clause: &OpClause<'_>,
        is_ctl: bool,
        is_fun_op: bool,
        mut body: FrontendExpr,
        marker: &str,
        scope: &BTreeSet<String>,
        params: &mut Vec<String>,
    ) -> Result<(HandlerKind, FrontendExpr), String> {
        let tail = HandlerKind::TailResumptive;
        if clause.sort == OpSort::Fun {
            if !is_ctl && !is_fun_op {
                return Ok((tail, resume_expr(body)));
            }
            let value = self.exit(Exit::Resumed, vec![body]);
            let x = self.fresh.fresh("_ex");
            let raise = self.unwind(marker, Exit::Raise, var(&x));
            return Ok((tail, resume_expr(try_catch(value, x, raise))));
        }
        let (last, every) = resumes_last(&body);
        if !is_ctl {
            // `resume` gives the value of the operation: nothing can tell its place to unwind.
            if clause.sort != OpSort::FinalCtl && last && every {
                if is_fun_op {
                    map_tails(&mut body, &mut |part| match resumed(part) {
                        Ok(v) | Err(v) => v,
                    });
                    let value = self.exit(Exit::Resumed, vec![body]);
                    let x = self.fresh.fresh("_ex");
                    let raise = self.unwind(marker, Exit::Raise, var(&x));
                    return Ok((tail, resume_expr(try_catch(value, x, raise))));
                }
                map_tails(&mut body, &mut |part| match resumed(part) {
                    Ok(v) | Err(v) => v,
                });
                return Ok((tail, resume_expr(body)));
            }
            return Err(format!(
                "{}:{}: the operation `{}` is not declared as `ctl`, and its clause does not \
                 always end with `resume`",
                clause.node.span.start.line, clause.node.span.start.column, clause.name
            ));
        }
        Ok(match clause.sort {
            OpSort::FinalCtl => {
                let run = self.lift_closure(Vec::new(), body, scope);
                (tail, resume_expr(self.unwind(marker, Exit::Run, run)))
            }
            OpSort::RawCtl => {
                let kind = if !has_resume(&body) {
                    HandlerKind::Abortive
                } else if matches!(body, FrontendExpr::Resume(_)) {
                    tail
                } else {
                    HandlerKind::GeneralCont
                };
                map_resumes(&mut body, &mut |v| {
                    let v = self.exit(Exit::Resumed, vec![v]);
                    let resumed = resume_expr(v);
                    if last {
                        resumed
                    } else {
                        self.receive(marker, resumed)
                    }
                });
                (kind, body)
            }
            _ if last => {
                map_tails(&mut body, &mut |part| match resumed(part) {
                    Ok(v) => self.exit(Exit::Resumed, vec![v]),
                    Err(part) => self.unwind(marker, Exit::Done, part),
                });
                let x = self.fresh.fresh("_ex");
                let raise = self.unwind(marker, Exit::Raise, var(&x));
                (tail, resume_expr(try_catch(body, x, raise)))
            }
            _ => self.clause_after_resume(clause.node, body, marker, params)?,
        })
    }

    /// The body of a `ctl` clause that computes after a `resume`. What comes before the `resume`
    /// is computed first, and says where to go on: at the `resume`, with the variables that the
    /// rest uses, or at the end of the clause, which unwinds. Sequential `resume` calls in an
    /// ordinary `ctl` clause (ADR 0408) keep the resumption as a reusable `CaptureCont` closure.
    fn clause_after_resume(
        &mut self,
        clause: &CstNode,
        body: FrontendExpr,
        marker: &str,
        params: &mut Vec<String>,
    ) -> Result<(HandlerKind, FrontendExpr), String> {
        let mut split = Split {
            cx: self,
            marker,
            bound: BTreeSet::new(),
            stops: Vec::new(),
            twice: false,
        };
        let at = clause.span.start;
        let Some(before) = split.before(body.clone(), &mut Vec::new()) else {
            return Err(format!(
                "{}:{}: unsupported `resume` in this position",
                at.line, at.column
            ));
        };
        if split.twice {
            if !self.scope.has_main {
                return Err(format!(
                    "{}:{}: a clause with a `resume` after another `resume` is not supported",
                    at.line, at.column
                ));
            }
            return Ok(self.sequential_resume_clause(body, marker, params));
        }
        let stops = split.stops;
        let x = self.fresh.fresh("_ex");
        let raise = self.unwind(marker, Exit::Raise, var(&x));
        let next = self.fresh.fresh("_next");
        let end = resume_expr(var(&next));
        Ok((
            HandlerKind::GeneralCont,
            let_in(
                &next,
                try_catch(before, x, raise),
                case_expr(var(&next), stops, Some(end)),
            ),
        ))
    }

    /// Lower an ordinary `ctl` clause with sequential direct `resume` calls (ADR 0408) via
    /// `HandlerKind::CaptureCont`, keeping outer shared cells intact and unwinding inner
    /// `finally` frames when a path finishes or throws before any `resume` runs.
    fn sequential_resume_clause(
        &mut self,
        mut body: FrontendExpr,
        marker: &str,
        params: &mut Vec<String>,
    ) -> (HandlerKind, FrontendExpr) {
        let raw = self.fresh.fresh("_raw_resume");
        params.push(raw.clone());
        let resumed_flag = self.fresh.fresh("_seq_resumed");
        let resume_clo = self.wrap_raw_deep_call(
            &raw,
            marker,
            "_resume_value",
            Some(&resumed_flag),
            |cx, rv| cx.exit(Exit::Resumed, vec![var(rv)]),
        );
        let unwind_clo = self.wrap_raw_deep_call(
            &raw,
            marker,
            "_unwind_payload",
            Some(&resumed_flag),
            |cx, pv| cx.exit(Exit::Unwind, vec![var(marker), var(pv)]),
        );
        let resume_var = self.fresh.fresh("_seq_resume");
        let unwind_var = self.fresh.fresh("_seq_unwind");
        map_resumes(&mut body, &mut |arg| call_clo(var(&resume_var), vec![arg]));

        let val_var = self.fresh.fresh("_seq_val");
        let done_payload = self.exit(Exit::Done, vec![var(&val_var)]);
        let ok_branch = let_in(
            &val_var,
            body,
            if_else(
                prim(PrimOp::RefGet, vec![var(&resumed_flag)]),
                var(&val_var),
                call_clo(var(&unwind_var), vec![done_payload]),
            ),
        );
        let ex_var = self.fresh.fresh("_ex");
        let raise_payload = self.exit(Exit::Raise, vec![var(&ex_var)]);
        let err_branch = if_else(
            prim(PrimOp::RefGet, vec![var(&resumed_flag)]),
            throw_expr(var(&ex_var)),
            call_clo(var(&unwind_var), vec![raise_payload]),
        );
        let guarded = try_catch(ok_branch, ex_var, err_branch);
        let body = let_in(unwind_var, unwind_clo, guarded);
        let body = let_in(resume_var, resume_clo, body);
        let body = let_in(
            resumed_flag,
            prim(PrimOp::RefNew, vec![bool_lit(false)]),
            body,
        );
        (HandlerKind::CaptureCont, body)
    }

    fn exit_ctor(&mut self, ctor: Exit) -> (String, u32) {
        let (name, arity) = match ctor {
            Exit::Resumed => ("@Resumed", 1),
            Exit::Unwind => ("@Unwind", 2),
            Exit::Done => ("@Done", 1),
            Exit::Run => ("@Run", 1),
            Exit::Raise => ("@Raise", 1),
        };
        self.internal_ctor(name, arity)
    }

    /// The symbol and tag of a constructor that no program can name.
    fn internal_ctor(&mut self, name: &str, arity: usize) -> (String, u32) {
        let (sym, tag) = ctor_symbol(&ModulePath::from_dotted("std/core/hnd"), name);
        self.ctors.register_fixed(sym.clone(), tag, arity);
        (sym, tag)
    }

    fn exit(&mut self, ctor: Exit, fields: Vec<FrontendExpr>) -> FrontendExpr {
        let (sym, tag) = self.exit_ctor(ctor);
        make_con(tag, sym, fields)
    }

    fn exit_alt(&mut self, ctor: Exit, bindings: &[&String], body: FrontendExpr) -> FrontendAlt {
        let (ctor_name, tag) = self.exit_ctor(ctor);
        FrontendAlt {
            tag,
            ctor_name,
            bindings: bindings.iter().map(|b| (*b).clone()).collect(),
            body,
        }
    }

    fn unwind(&mut self, marker: &str, then: Exit, value: FrontendExpr) -> FrontendExpr {
        let then = self.exit(then, vec![value]);
        self.exit(Exit::Unwind, vec![var(marker), then])
    }

    /// The clause `body` for the exception `x`, which `Unwind` passes by.
    fn unless_unwind(&mut self, x: &str, body: FrontendExpr) -> FrontendExpr {
        if !self.scope.has_main {
            return body;
        }
        let (m, p) = (self.fresh.fresh("_m"), self.fresh.fresh("_p"));
        let pass = self.exit_alt(Exit::Unwind, &[&m, &p], throw_expr(var(x)));
        case_expr(var(x), vec![pass], Some(body))
    }

    /// The value of a handler: that of `body`, or what an `Unwind` with its marker says.
    fn receive(&mut self, marker: &str, body: FrontendExpr) -> FrontendExpr {
        if !self.scope.has_main {
            return body;
        }
        let [x, m, p, v] = ["_ex", "_m", "_p", "_v"].map(|n| self.fresh.fresh(n));
        let done = self.exit_alt(Exit::Done, &[&v], var(&v));
        let run = self.exit_alt(Exit::Run, &[&v], call_clo(var(&v), Vec::new()));
        let raise = self.exit_alt(Exit::Raise, &[&v], throw_expr(var(&v)));
        let own = prim(PrimOp::Eq, vec![var(&m), var(marker)]);
        let value = case_expr(var(&p), vec![done, run, raise], None);
        let value = if_else(own, value, throw_expr(var(&x)));
        let unwind = self.exit_alt(Exit::Unwind, &[&m, &p], value);
        let received = case_expr(var(&x), vec![unwind], Some(throw_expr(var(&x))));
        try_catch(body, x, received)
    }

    fn wrap_raw_deep_call(
        &mut self,
        raw: &str,
        marker: &str,
        param_prefix: &str,
        resumed_flag: Option<&str>,
        make_exit: impl FnOnce(&mut Self, &str) -> FrontendExpr,
    ) -> FrontendExpr {
        self.ctors
            .register_fixed("__EffRawCtx".to_owned(), mimoid::mcore::TAG_EFF_RAW_CTX, 2);
        let arg = self.fresh.fresh(param_prefix);
        let deep = self.fresh.fresh("_raw_deep");
        let shallow = self.fresh.fresh("_raw_shallow");
        let exit_val = make_exit(self, &arg);
        let call = call_clo(var(&deep), vec![exit_val]);
        let unpacked = case_expr(
            var(raw),
            vec![FrontendAlt {
                tag: mimoid::mcore::TAG_EFF_RAW_CTX,
                ctor_name: "__EffRawCtx".to_owned(),
                bindings: vec![deep, shallow],
                body: call,
            }],
            None,
        );
        let received = self.receive(marker, unpacked);
        let mut clo_scope = BTreeSet::from([raw.to_owned(), marker.to_owned()]);
        let body = if let Some(flag) = resumed_flag {
            clo_scope.insert(flag.to_owned());
            let mark = prim(PrimOp::RefSet, vec![var(flag), bool_lit(true)]);
            then(&mut self.fresh, mark, received)
        } else {
            received
        };
        self.lift_closure(vec![arg], body, &clo_scope)
    }

    /// Build the `(resume, resume_shallow, finalize)` closure triple for a `raw ctl` clause's
    /// `rcontext` (ADR 0463, ADR 0464). All three share the same `__EffRawCtx(deep, shallow)`
    /// capture and one-shot consumption flag.
    fn wrap_raw_resume(&mut self, raw: &str, marker: &str) -> FrontendExpr {
        self.wrap_raw_deep_call(raw, marker, "_resume_value", None, |cx, rv| {
            cx.exit(Exit::Resumed, vec![var(rv)])
        })
    }

    fn wrap_raw_context(&mut self, raw: &str, marker: &str) -> FrontendExpr {
        self.ctors
            .register_fixed("__EffRawCtx".to_owned(), mimoid::mcore::TAG_EFF_RAW_CTX, 2);
        let resumed_flag = self.fresh.fresh("_rcontext_resumed");
        let finalized_flag = self.fresh.fresh("_rcontext_finalized");
        let clo_scope = BTreeSet::from([
            raw.to_owned(),
            marker.to_owned(),
            resumed_flag.clone(),
            finalized_flag.clone(),
        ]);
        let guard = |cx: &mut Self, use_shallow: bool, is_finalize: bool, value: FrontendExpr| {
            let deep = cx.fresh.fresh("_raw_deep");
            let shallow = cx.fresh.fresh("_raw_shallow");
            let chosen = if use_shallow { &shallow } else { &deep };
            let call = call_clo(var(chosen), vec![value]);
            let unpacked = case_expr(
                var(raw),
                vec![FrontendAlt {
                    tag: mimoid::mcore::TAG_EFF_RAW_CTX,
                    ctor_name: "__EffRawCtx".to_owned(),
                    bindings: vec![deep, shallow],
                    body: call,
                }],
                None,
            );
            let run = cx.receive(marker, unpacked);
            let (flag, next_val) = if is_finalize {
                (&finalized_flag, bool_lit(true))
            } else {
                (&resumed_flag, bool_lit(true))
            };
            let mark = prim(PrimOp::RefSet, vec![var(flag), next_val]);
            let proceed = then(&mut cx.fresh, mark, run);
            let exn = ModulePath::from_dotted("std/core/exn");
            let (info_sym, info_tag) = ctor_symbol(&exn, "ExnError");
            cx.ctors.register_fixed(info_sym.clone(), info_tag, 0);
            let info = make_con(info_tag, info_sym, Vec::new());
            let (exn_sym, exn_tag) = ctor_symbol(&exn, "Exception");
            cx.ctors.register_fixed(exn_sym.clone(), exn_tag, 2);
            let consumed = make_con(
                exn_tag,
                exn_sym,
                vec![str_lit("raw continuation already consumed"), info],
            );
            let rejected = if is_finalize {
                if_else(
                    prim(PrimOp::RefGet, vec![var(&finalized_flag)]),
                    bool_lit(true),
                    prim(PrimOp::RefGet, vec![var(&resumed_flag)]),
                )
            } else {
                prim(PrimOp::RefGet, vec![var(&finalized_flag)])
            };
            if_else(rejected, throw_expr(consumed), proceed)
        };
        let rv = self.fresh.fresh("_raw_value");
        let resumed = self.exit(Exit::Resumed, vec![var(&rv)]);
        let resume_body = guard(self, false, false, resumed);
        let resume_clo = self.lift_closure(vec![rv], resume_body, &clo_scope);

        let sv = self.fresh.fresh("_raw_shallow_value");
        let shallow_resumed = self.exit(Exit::Resumed, vec![var(&sv)]);
        let shallow_body = guard(self, true, false, shallow_resumed);
        let shallow_clo = self.lift_closure(vec![sv], shallow_body, &clo_scope);

        let fv = self.fresh.fresh("_raw_final");
        let finalized = self.unwind(marker, Exit::Done, var(&fv));
        let finalize_body = guard(self, false, true, finalized);
        let finalize_clo = self.lift_closure(vec![fv], finalize_body, &clo_scope);

        let (ctor, tag) = self.internal_ctor("@ResumeContext", 3);
        let triple = make_con(tag, ctor, vec![resume_clo, shallow_clo, finalize_clo]);
        let_in(
            finalized_flag,
            prim(PrimOp::RefNew, vec![bool_lit(false)]),
            let_in(
                resumed_flag,
                prim(PrimOp::RefNew, vec![bool_lit(false)]),
                triple,
            ),
        )
    }

    /// Rewrites tail-position `rcontext.resume(arg)` calls directly to `deep(Exit::Resumed(arg))`
    /// when no prior expression on the path can touch `context`, avoiding redundant per-call
    /// `receive(marker, ...)` frames and `@ResumeContext` wrappers.
    fn rewrite_tail_rcontext_resume(
        &mut self,
        expr: &mut FrontendExpr,
        context: &str,
        raw: &str,
        rc_ctor: &str,
    ) {
        let free_contains = |e: &FrontendExpr, name: &str| {
            let mut free = BTreeSet::new();
            collect_free_vars(e, &BTreeSet::new(), &mut free);
            free.contains(name)
        };
        match expr {
            FrontendExpr::Let {
                name, value, body, ..
            } => {
                if name != context && !free_contains(value, context) {
                    self.rewrite_tail_rcontext_resume(body, context, raw, rc_ctor);
                }
            }
            FrontendExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                if !free_contains(cond, context) {
                    self.rewrite_tail_rcontext_resume(then_br, context, raw, rc_ctor);
                    self.rewrite_tail_rcontext_resume(else_br, context, raw, rc_ctor);
                }
            }
            FrontendExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                let direct_resume = matches!(scrutinee.as_ref(), FrontendExpr::Var(v) if v == context)
                    && default.is_none()
                    && alts.len() == 1
                    && alts[0].ctor_name == rc_ctor
                    && alts[0].bindings.len() == 3
                    && match &alts[0].body {
                        FrontendExpr::CallClosure { closure, args, .. } => {
                            matches!(closure.as_ref(), FrontendExpr::Var(v) if v == &alts[0].bindings[0])
                                && args.len() == 1
                                && !free_contains(&args[0], context)
                        }
                        _ => false,
                    };
                if direct_resume {
                    let arg = match &mut alts[0].body {
                        FrontendExpr::CallClosure { args, .. } => {
                            std::mem::replace(&mut args[0], unit())
                        }
                        _ => unreachable!(),
                    };
                    self.ctors.register_fixed(
                        "__EffRawCtx".to_owned(),
                        mimoid::mcore::TAG_EFF_RAW_CTX,
                        2,
                    );
                    let deep = self.fresh.fresh("_raw_deep");
                    let shallow = self.fresh.fresh("_raw_shallow");
                    let resumed = self.exit(Exit::Resumed, vec![arg]);
                    let body = call_clo(var(&deep), vec![resumed]);
                    *expr = case_expr(
                        var(raw),
                        vec![FrontendAlt {
                            tag: mimoid::mcore::TAG_EFF_RAW_CTX,
                            ctor_name: "__EffRawCtx".to_owned(),
                            bindings: vec![deep, shallow],
                            body,
                        }],
                        None,
                    );
                    return;
                }
                if !free_contains(scrutinee, context) {
                    for alt in alts {
                        if !alt.bindings.iter().any(|b| b == context) {
                            self.rewrite_tail_rcontext_resume(&mut alt.body, context, raw, rc_ctor);
                        }
                    }
                    if let Some(d) = default {
                        self.rewrite_tail_rcontext_resume(d, context, raw, rc_ctor);
                    }
                }
            }
            _ => {}
        }
    }

    /// The constructor for a `raw ctl` clause's `(resume, resume_shallow, finalize)` triple.
    pub(super) fn resume_context_ctor(&mut self) -> (String, u32) {
        self.internal_ctor("@ResumeContext", 3)
    }

    /// The operation `label` with `args`.
    pub(super) fn operate(&mut self, label: String, args: Vec<FrontendExpr>) -> FrontendExpr {
        if !self.scope.has_main {
            return throw_expr(str_lit(format!("unhandled algebraic effect `{label}`")));
        }
        let wraps_exit = self.is_ctl(&label) || self.is_fun_op(&label);
        let result = perform(None, label, args);
        if !wraps_exit {
            return result;
        }
        let [r, v] = ["_r", "_v"].map(|n| self.fresh.fresh(n));
        let resumed = self.exit_alt(Exit::Resumed, &[&v], var(&v));
        let_in(
            &r,
            result,
            case_expr(var(&r), vec![resumed], Some(throw_expr(var(&r)))),
        )
    }
}

/// What takes the value of an expression of a clause.
#[derive(Clone)]
enum Frame {
    Let {
        name: String,
        body: FrontendExpr,
    },
    /// The expression is in the scope of a join point, and its value is that of the `Join`.
    Join {
        name: String,
        params: Vec<String>,
        body: FrontendExpr,
    },
}

/// Splits the body of a clause at its first `resume`.
struct Split<'a> {
    cx: &'a mut LowerCtx,
    marker: &'a str,
    /// The variables that the part before the `resume` binds.
    bound: BTreeSet<String>,
    /// For each `resume`, the rest of the clause.
    stops: Vec<FrontendAlt>,
    /// Whether the rest has a `resume` too.
    twice: bool,
}

impl Split<'_> {
    /// `e` up to its first `resume`; `frames` take its value, the last one first. `None` for a
    /// `resume` in a place that is not computed once and in order.
    fn before(&mut self, mut e: FrontendExpr, frames: &mut Vec<Frame>) -> Option<FrontendExpr> {
        use FrontendExpr as E;
        if !has_resume(&e)
            && let Some(Frame::Let { .. }) = frames.last()
        {
            return self.after(e, frames);
        }
        let resumes = has_resume(&e);
        match &mut e {
            E::Let {
                name, value, body, ..
            } if has_resume(value) => {
                let (name, value) = (std::mem::take(name), take(value));
                let body = take(body);
                self.within(value, frames, Frame::Let { name, body })
            }
            E::Let { name, body, .. } | E::LetThunk { name, body, .. } => {
                self.bound.insert(name.clone());
                **body = self.before(take(body), frames)?;
                Some(e)
            }
            E::LetRec { bindings, body } => {
                self.bound.extend(bindings.iter().map(|b| b.name.clone()));
                **body = self.before(take(body), frames)?;
                Some(e)
            }
            E::Join {
                name,
                params,
                body,
                cont,
            } => {
                let frame = Frame::Join {
                    name: name.clone(),
                    params: params.clone(),
                    body: (**body).clone(),
                };
                self.bound.extend(params.iter().cloned());
                **body = self.before(take(body), &mut frames.clone())?;
                **cont = self.within(take(cont), frames, frame)?;
                Some(e)
            }
            E::If {
                cond,
                then_br,
                else_br,
            } if !has_resume(cond) => {
                **then_br = self.before(take(then_br), &mut frames.clone())?;
                **else_br = self.before(take(else_br), frames)?;
                Some(e)
            }
            E::If { cond, .. } => {
                let name = self.cx.fresh.fresh("_cond");
                let value = std::mem::replace(&mut **cond, var(&name));
                self.within(value, frames, Frame::Let { name, body: e })
            }
            E::Case {
                scrutinee,
                alts,
                default,
            } if !has_resume(scrutinee) => {
                for alt in alts {
                    self.bound.extend(alt.bindings.iter().cloned());
                    let body = take(&mut alt.body);
                    alt.body = self.before(body, &mut frames.clone())?;
                }
                if let Some(d) = default {
                    **d = self.before(take(d), frames)?;
                }
                Some(e)
            }
            E::Case { scrutinee, .. } => {
                let name = self.cx.fresh.fresh("_scrut");
                let value = std::mem::replace(&mut **scrutinee, var(&name));
                self.within(value, frames, Frame::Let { name, body: e })
            }
            // Its value is that of the join point.
            E::Jump { .. } if !resumes => Some(e),
            E::Resume(v) if !has_resume(v) => {
                let v = take(v);
                Some(self.stop(v, frames))
            }
            _ if !resumes => self.after(e, frames),
            _ => {
                let lets = early_return::name_operands(&mut e, has_resume, &mut self.cx.fresh);
                if lets.is_empty() || has_resume(&e) && !matches!(e, E::Resume(_)) {
                    return None;
                }
                let e = (lets.into_iter().rev()).fold(e, |e, (v, a)| let_in(v, a, e));
                self.before(e, frames)
            }
        }
    }

    fn within(&mut self, e: FrontendExpr, frames: &[Frame], frame: Frame) -> Option<FrontendExpr> {
        let mut frames = frames.to_vec();
        frames.push(frame);
        self.before(e, &mut frames)
    }

    /// The value `e`, which does not resume, and what takes it.
    fn after(&mut self, e: FrontendExpr, frames: &mut Vec<Frame>) -> Option<FrontendExpr> {
        while let Some(frame) = frames.pop() {
            if let Frame::Let { name, body } = frame {
                self.bound.insert(name.clone());
                return Some(let_in(name, e, self.before(body, frames)?));
            }
        }
        Some(self.cx.unwind(self.marker, Exit::Done, e))
    }

    /// `resume(value)`: the value of the part before it, for which `stops` has the rest.
    fn stop(&mut self, value: FrontendExpr, frames: &[Frame]) -> FrontendExpr {
        let arg = self.cx.fresh.fresh("_arg");
        let resumed = self.cx.exit(Exit::Resumed, vec![var(&arg)]);
        let mut rest = resume_expr(resumed);
        if frames.iter().any(|f| matches!(f, Frame::Let { .. })) {
            rest = self.cx.receive(self.marker, rest);
        }
        for frame in frames.iter().rev() {
            rest = match frame.clone() {
                Frame::Let { name, body } => {
                    self.twice |= has_resume(&body);
                    let_in(name, rest, body)
                }
                Frame::Join { name, params, body } if jumps_to(&rest, &name) => {
                    self.twice |= has_resume(&body);
                    join_expr(name, params, body, rest)
                }
                Frame::Join { .. } => rest,
            };
        }
        let mut free = BTreeSet::new();
        collect_free_vars(&rest, &BTreeSet::new(), &mut free);
        free.retain(|v| self.bound.contains(v));
        let fields = std::iter::once(value).chain(free.iter().map(var)).collect();
        let bindings: Vec<String> = std::iter::once(arg).chain(free).collect();
        let name = format!("@Stop{}_{}", self.stops.len(), bindings.len());
        let (ctor_name, tag) = self.cx.internal_ctor(&name, bindings.len());
        self.stops.push(FrontendAlt {
            tag,
            ctor_name: ctor_name.clone(),
            bindings,
            body: rest,
        });
        make_con(tag, ctor_name, fields)
    }
}

pub(super) fn take(e: &mut FrontendExpr) -> FrontendExpr {
    std::mem::replace(e, FrontendExpr::UnitLit)
}

fn is_throw_exn(name: &str) -> bool {
    name.rsplit('/').next() == Some("throw-exn")
}
