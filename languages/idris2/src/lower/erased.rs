//! The names that have no value at run time (ADR 0307): the arguments of the quantity 0 and the
//! implicit arguments. A place that needs such a value is an error, as `()` would be a wrong one.

use super::check::Decision;
use super::dpair::inside;
use super::hole::{is_equality, is_kind};
use super::tables::{RecordInfo, simple_name};
use super::{
    Binding, ClauseArg, FnSig, LowerCtx, OpTree, Pat, Resolved, TypedExpr, clean_idr_name,
    extract_clause_lhs_from_ca, make_con, parse_fn_sig, unit,
};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::{Quantity, Ty};
use std::collections::BTreeMap;

/// The prefixes of the pattern variables without a value.
const PREFIXES: [(&str, Kind); 3] = [
    ("%erased ", Kind::Value),
    ("%proof ", Kind::Proof),
    ("%type ", Kind::Type),
];

/// The modules that every quotation needs (ADR 0323).
const QUOTED: [&str; 2] = ["Language.Reflection.TT", "Language.Reflection.TTImp"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// No program can tell one type from another.
    Type,
    /// The value is `Refl`.
    Proof,
    Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Erased {
    pub kind: Kind,
    /// Whether the quantity is 0. The type then decides the forms that a pattern of the value has.
    pub zero: bool,
}

impl Erased {
    pub(super) const ZERO: Self = Self {
        kind: Kind::Value,
        zero: true,
    };
    pub(super) const VALUE: Self = Self {
        kind: Kind::Value,
        zero: false,
    };

    fn of(quantity: Quantity, dom: &Ty) -> Self {
        let kind = if is_kind(dom) {
            Kind::Type
        } else if is_equality(dom) {
            Kind::Proof
        } else {
            Kind::Value
        };
        Self {
            kind,
            zero: quantity == Quantity::Zero,
        }
    }
}

/// The variables of `ty` that Idris 2 binds: not those that only occur with arguments.
pub(super) fn auto_bound(ty: &Ty) -> Vec<String> {
    fn go(ty: &Ty, argument: bool, bound: &mut Vec<String>, out: &mut Vec<String>) {
        match ty {
            Ty::Var(v) if argument && !bound.contains(v) && !out.contains(v) => {
                out.push(v.clone());
            }
            Ty::App(f, a) => {
                go(f, false, bound, out);
                go(a, true, bound, out);
            }
            Ty::Pi { name, dom, cod, .. } => {
                go(dom, true, bound, out);
                bound.extend(name.clone());
                go(cod, true, bound, out);
                bound.truncate(bound.len() - usize::from(name.is_some()));
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    go(ty, true, &mut Vec::new(), &mut out);
    out
}

/// Bind the implicit arguments of a function of the type `ty` in `env`.
pub(super) fn bind_implicits(ty: &Ty, env: &mut BTreeMap<String, Binding>) {
    for v in auto_bound(ty) {
        env.entry(v).or_insert(Binding::Erased(Erased::ZERO));
    }
    let mut cur = ty;
    while let Ty::Pi {
        implicit,
        name,
        quantity,
        dom,
        cod,
    } = cur
    {
        if *implicit && let Some(n) = name {
            env.insert(n.clone(), Binding::Erased(Erased::of(*quantity, dom)));
        }
        cur = cod;
    }
}

/// What the explicit arguments of a function or a constructor of the type `ty` are, if they have
/// no value.
pub(super) fn explicit(ty: &Ty) -> Vec<Option<Kind>> {
    let mut out = Vec::new();
    let mut cur = ty;
    while let Ty::Pi {
        implicit,
        quantity,
        dom,
        cod,
        ..
    } = cur
    {
        if !implicit {
            let e = Erased::of(*quantity, dom);
            out.push(e.zero.then_some(e.kind));
        }
        cur = cod;
    }
    out
}

/// The pattern of an argument without a value: `p`, whose variables have no value either.
pub(super) fn without_value(p: &Pat, kind: Kind) -> Pat {
    fn names(p: &Pat, out: &mut Vec<String>) {
        match p {
            Pat::Var(v) => out.push(v.clone()),
            Pat::As(v, p) => {
                out.push(v.clone());
                names(p, out);
            }
            Pat::Con { args, .. } => args.iter().for_each(|p| names(p, out)),
            Pat::Succ(p) | Pat::Delay(p) => names(p, out),
            _ => {}
        }
    }
    let mut vars = Vec::new();
    names(p, &mut vars);
    let kind = if matches!(p, Pat::Var(_)) {
        kind
    } else {
        Kind::Value
    };
    let vars = vars.into_iter().map(|v| (v, Erased { kind, zero: true }));
    with_names(vars.collect(), Pat::Wild)
}

/// The pattern `p`, which also binds `names` without values.
pub(super) fn with_names(names: Vec<(String, Erased)>, p: Pat) -> Pat {
    names.into_iter().fold(p, |p, (v, e)| {
        let v = if v.starts_with('%') {
            v
        } else {
            let prefix = PREFIXES.iter().find(|(_, kind)| *kind == e.kind);
            format!("{}{v}", prefix.expect("every kind has a prefix").0)
        };
        match p {
            Pat::Wild => Pat::Var(v),
            p => Pat::As(v, Box::new(p)),
        }
    })
}

/// Bind the pattern variable `name` to the value `var`.
pub(super) fn bind(env: &mut BTreeMap<String, Binding>, name: &str, var: &str, is_float: bool) {
    let erased = PREFIXES
        .iter()
        .find_map(|&(prefix, kind)| Some((name.strip_prefix(prefix)?, kind)));
    let (name, binding) = match erased {
        Some((name, kind)) => (name, Binding::Erased(Erased { kind, zero: true })),
        None => {
            let var = var.to_owned();
            (name, Binding::Val { var, is_float })
        }
    };
    env.insert(name.to_owned(), binding);
}

/// A pattern of an implicit argument, and the name of the argument.
pub(super) type Tested = (CstNode, String);

/// Whether a value can match both `p` and `q`.
fn can_overlap(p: &Pat, q: &Pat) -> bool {
    match (p, q) {
        (Pat::As(_, p), q) | (q, Pat::As(_, p)) => can_overlap(p, q),
        (
            Pat::Con {
                ctor: c, args: a, ..
            },
            Pat::Con {
                ctor: d, args: b, ..
            },
        ) => c == d && a.iter().zip(b).all(|(p, q)| can_overlap(p, q)),
        (Pat::Succ(p), Pat::Succ(q)) => can_overlap(p, q),
        (Pat::Succ(_), Pat::Int(0)) | (Pat::Int(0), Pat::Succ(_)) => false,
        (Pat::Int(m), Pat::Int(n)) => m == n,
        (Pat::Bool(b), Pat::Bool(c)) => b == c,
        (Pat::Str(s), Pat::Str(t)) => s == t,
        _ => true,
    }
}

/// Whether the binder `n` has the quantity 0.
pub(super) fn is_zero(n: &CstNode) -> bool {
    n.child_rule("Multiplicity")
        .is_some_and(|m| m.collect_text().trim() == "0")
}

/// The variables of the pattern `n`.
pub(super) fn variables(n: &CstNode) -> Vec<String> {
    let mut out: Vec<_> = n.find_all("Name").into_iter().map(clean_idr_name).collect();
    if n.kind == "Name" {
        out.push(clean_idr_name(n));
    }
    out.retain(|v| v.starts_with(|c: char| c.is_lowercase()));
    out
}

/// Bind the names introduced by the quantity-zero let binding.
pub(super) fn bind_zero(n: &CstNode, env: &mut BTreeMap<String, Binding>) {
    if let Some((name, _)) = super::extract_let_fn_head(n) {
        env.insert(name, Binding::Erased(Erased::ZERO));
    } else {
        for v in variables(n) {
            env.insert(v, Binding::Erased(Erased::ZERO));
        }
    }
}

const MESSAGE: &str = "cannot determine the value of `";

fn message(name: &str) -> String {
    format!("{MESSAGE}{name}`")
}

impl LowerCtx {
    /// The name `name` at `at`, which is that of `e`, where the program needs its value.
    pub(super) fn erased_value(
        &mut self,
        at: &CstNode,
        name: &str,
        e: Erased,
    ) -> Result<TypedExpr, String> {
        match e.kind {
            Kind::Type => return Ok(TypedExpr::scalar(unit())), // ADR 0307: a type
            Kind::Proof => {
                let tag = self.ctors.get_or_register("Refl", 0);
                return Ok(TypedExpr::scalar(make_con(tag, "Refl", Vec::new())));
            }
            Kind::Value => {}
        }
        self.no_value(at, name)
    }

    /// The error at `at` for `name`, whose value the program needs and mimoid does not pass.
    ///
    /// A function of the quantity 0 never runs. Every quotation needs the modules `QUOTED`, so a
    /// function there stops the program only where it runs.
    pub(super) fn no_value(&mut self, at: &CstNode, name: &str) -> Result<TypedExpr, String> {
        let module = self.module_path.0.join(".");
        if self.zero_fn || QUOTED.contains(&module.as_str()) {
            return Ok(self.stop(at, &message(name)));
        }
        let start = at.span.start;
        Err(format!(
            "{}:{}: {}",
            start.line,
            start.column,
            message(name)
        ))
    }

    /// The value of the implicit field `i` of `r`, which the call at `at` of its constructor omits.
    pub(super) fn omitted_field(
        &mut self,
        at: &CstNode,
        r: &RecordInfo,
        i: usize,
    ) -> Result<TypedExpr, String> {
        let (name, ty) = &r.fields[i];
        self.erased_value(at, name, Erased::of(Quantity::Many, ty))
    }

    /// The type of the local function that `tyd` in `claim` declares.
    pub(super) fn local_sig(&mut self, claim: &CstNode, tyd: &CstNode) -> FnSig {
        let te = tyd.child_rule("TypeExpr");
        let mut sig = parse_fn_sig(te);
        let t = self.tables.clone();
        sig.ty = Some(self.read_fn_type(te, &t).ty);
        sig.zero = is_zero(claim);
        sig
    }

    /// Record which of `params`, the parameters of a function of the type `ty`, have no value.
    pub(super) fn erase_params(&mut self, params: &[String], ty: &Ty) {
        for (p, kind) in params.iter().zip(explicit(ty)) {
            if let Some(kind) = kind {
                self.erased_params.insert(p.clone(), kind);
            }
        }
    }

    /// Make the patterns `pats` of the parameters `params` without a value match every value.
    pub(super) fn drop_erased(&self, pats: &mut [Pat], params: &[String]) {
        for (p, v) in pats.iter_mut().zip(params) {
            if let Some(&kind) = self.erased_params.get(v) {
                *p = without_value(p, kind);
            }
        }
    }

    /// The names that the implicit argument `ba` of a pattern binds, and its first pattern that
    /// only some values match. `outer` gives what the implicit arguments of the function or the
    /// constructor are.
    pub(super) fn implicit_names(
        ba: &CstNode,
        outer: &BTreeMap<String, Binding>,
    ) -> (Vec<(String, Erased)>, Option<Tested>) {
        let mut out = Vec::new();
        let mut tested = None;
        let args = ba.child_rules("NamedArg");
        for arg in &args {
            let Some(name) = arg.child_rule("SimpleNamedArg") else {
                continue;
            };
            let name = name.collect_text().trim().to_owned();
            let of = match outer.get(&name) {
                Some(Binding::Erased(e)) => *e,
                _ => Erased::VALUE,
            };
            match arg.child_rule("TypeExpr") {
                Some(p) => Self::implicit_pattern(p, &name, of, &mut out, &mut tested),
                None => out.push((name, of)),
            }
        }
        if args.is_empty()
            && let Some(p) = ba.child_rule("TypeExpr")
        {
            let name = p.collect_text().trim().to_owned();
            Self::implicit_pattern(p, &name, Erased::VALUE, &mut out, &mut tested);
        }
        (out, tested)
    }

    fn implicit_pattern(
        p: &CstNode,
        name: &str,
        of: Erased,
        out: &mut Vec<(String, Erased)>,
        tested: &mut Option<Tested>,
    ) {
        let text = p.collect_text();
        let text = text.trim();
        let vars = variables(p);
        if vars.len() == 1 && vars[0] == text {
            out.push((text.to_owned(), of));
            return;
        }
        if text != "_" && !of.zero && of.kind == Kind::Value {
            tested.get_or_insert((p.clone(), name.to_owned()));
        }
        let part = Erased {
            kind: Kind::Value,
            zero: of.zero,
        };
        out.extend(vars.into_iter().map(|v| (v, part)));
    }

    pub(super) fn implicit_names_excluding(
        ba: &CstNode,
        outer: &BTreeMap<String, Binding>,
        passed: &[super::implicits::ImplicitParam],
    ) -> (Vec<(String, Erased)>, Option<Tested>) {
        let mut out = Vec::new();
        let mut tested = None;
        let args = ba.child_rules("NamedArg");
        for arg in &args {
            let Some(name) = arg.child_rule("SimpleNamedArg") else {
                continue;
            };
            let name = name.collect_text().trim().to_owned();
            if passed.iter().any(|p| p.name == name) {
                continue;
            }
            let of = match outer.get(&name) {
                Some(Binding::Erased(e)) => *e,
                _ => Erased::VALUE,
            };
            match arg.child_rule("TypeExpr") {
                Some(p) => Self::implicit_pattern(p, &name, of, &mut out, &mut tested),
                None => out.push((name, of)),
            }
        }
        if args.is_empty()
            && let Some(p) = ba.child_rule("TypeExpr")
        {
            let name = p.collect_text().trim().to_owned();
            Self::implicit_pattern(p, &name, Erased::VALUE, &mut out, &mut tested);
        }
        (out, tested)
    }

    /// `outer` with the names that the implicit arguments of the left side `lhs` bind, and the
    /// first pattern of an implicit argument that only some values match.
    pub(super) fn with_implicit_names(
        &self,
        lhs: &CstNode,
        outer: &BTreeMap<String, Binding>,
    ) -> (BTreeMap<String, Binding>, Option<Tested>) {
        self.with_implicit_names_excluding(lhs, outer, &[])
    }

    pub(super) fn with_implicit_names_excluding(
        &self,
        lhs: &CstNode,
        outer: &BTreeMap<String, Binding>,
        passed: &[super::implicits::ImplicitParam],
    ) -> (BTreeMap<String, Binding>, Option<Tested>) {
        let mut env = outer.clone();
        let mut tested = None;
        if let Some(lhs) = extract_clause_lhs_from_ca(lhs, &self.fixities) {
            for arg in &lhs.args {
                if let ClauseArg::Brace(ba) = arg {
                    let (names, test) = Self::implicit_names_excluding(ba, outer, passed);
                    env.extend(names.into_iter().map(|(n, e)| (n, Binding::Erased(e))));
                    tested = tested.or(test);
                }
            }
        }
        (env, tested)
    }

    /// Check that dropping the patterns `tested` of implicit arguments keeps the clause that a call
    /// takes. The explicit patterns `clauses` choose the same clause where no later one matches
    /// what the clause matches, because a function that is not `partial` covers its arguments.
    pub(super) fn check_tested(
        &mut self,
        clauses: &[(Option<Tested>, &[Pat])],
    ) -> Result<(), String> {
        for (i, (tested, pats)) in clauses.iter().enumerate() {
            let Some((at, name)) = tested else { continue };
            let overlaps = |(_, later): &(Option<Tested>, &[Pat])| {
                pats.iter().zip(*later).all(|(p, q)| can_overlap(p, q))
            };
            if self.partial || clauses[i + 1..].iter().any(overlaps) {
                self.no_value(at, name)?;
            }
        }
        Ok(())
    }

    /// The operands of `op`, where one without a value gives a placeholder.
    pub(super) fn operands_without_value(
        &mut self,
        op_node: &CstNode,
        op: &str,
        lhs: &OpTree<'_>,
        env: &BTreeMap<String, Binding>,
    ) -> [bool; 2] {
        if op == "$" {
            let OpTree::Atom(f) = lhs else {
                return [false; 2];
            };
            let mut f = *f;
            while let Some(next) = inside(f) {
                f = next;
            }
            let (head, args) = match f.kind.as_str() {
                "AppExpr" => {
                    let args = f.child_rules("ArgExpr");
                    let args = args.iter().filter(|a| a.child_rule("SimpleExpr").is_some());
                    (
                        f.child_rule("SimpleExpr").and_then(simple_name),
                        args.count(),
                    )
                }
                _ => (f.child_rule("Atom").and_then(|a| a.child_rule("Name")), 0),
            };
            let Some(head) = head else {
                return [false; 2];
            };
            let Ok(f) = self.resolve(head, &clean_idr_name(head), env) else {
                return [false; 2];
            };
            let mask = self.arguments_without_value(head, &f);
            return [false, mask.get(args).copied().unwrap_or(false)];
        }
        if op == "::"
            && self
                .typed_ctors
                .borrow()
                .get(&op_node.span.start.offset)
                .is_some_and(|(s, t)| s == "Cons" && *t == super::TAG_CONS)
        {
            return [false; 2];
        }
        let Ok(f) = self.resolve(op_node, op, env) else {
            return [false; 2];
        };
        let mask = self.arguments_without_value(op_node, &f);
        [0, 1].map(|i| mask.get(i).copied().unwrap_or(false))
    }

    /// What the call of `head` becomes where the lowering of one of its arguments gave `error`: a
    /// name without an implementation stops the program before it needs the argument (ADR 0307).
    pub(super) fn call_without_argument(
        &mut self,
        head: Option<&(&CstNode, Resolved)>,
        args: usize,
        error: String,
    ) -> Result<TypedExpr, String> {
        if let Some((nm, Resolved::Builtin(raw))) = head
            && error.contains(MESSAGE)
            && !["`_`", "`%search`"]
                .iter()
                .any(|hole| error.ends_with(hole))
            && self.is_standard_name(nm, raw)
            && {
                let args = (0..args).map(|_| TypedExpr::scalar(unit())); // ADR 0307: not used
                self.lower_builtin_call(raw, args.collect()).is_none()
            }
        {
            return self.missing_name(nm, raw);
        }
        Err(error)
    }

    /// Which explicit arguments of a call of `f`, which `nm` names, have no value.
    pub(super) fn arguments_without_value(&self, nm: &CstNode, f: &Resolved) -> Vec<bool> {
        let zeros = |ty: &Ty| explicit(ty).iter().map(Option::is_some).collect();
        if let Some(Decision::Method { iface, index, .. }) = self.decisions.name(nm) {
            return self
                .tables
                .ifaces
                .get(iface)
                .and_then(|i| i.iface.methods.get(*index))
                .map(|(_, ty)| zeros(ty))
                .unwrap_or_default();
        }
        match f {
            Resolved::Fn { sym, .. } => self.erasure_mask(sym).unwrap_or_else(|| {
                let ty = self.tables.fn_types.get(sym);
                ty.map(|f| zeros(&f.ty)).unwrap_or_default()
            }),
            Resolved::Ctor { sym, .. } => {
                let ty = self.tables.ctor_types.get(sym);
                match ty {
                    Some(f) => zeros(&f.ty),
                    None => vec![sym == "Evidence"],
                }
            }
            Resolved::Local(Binding::LocalFn { sym, .. }) => {
                self.local_zeros.get(sym).cloned().unwrap_or_default()
            }
            Resolved::Builtin(b) => vec![matches!(
                b.as_str(),
                "cong"
                    | "the"
                    | "void"
                    | "absurdity"
                    | "irrelevantEq"
                    | "assert_smaller"
                    | "coerceEq"
                    | "weakenNNeutral"
            )],
            _ => Vec::new(),
        }
    }
}
