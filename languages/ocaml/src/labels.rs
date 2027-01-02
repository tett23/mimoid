//! The labels of functions, read from the source without inferring types (ADR 0314).

use crate::lower::{
    clean_val_ident, extract_function_match_cases, label_path, let_binding_bodies, only_rule,
    simple_expr_path, whole_cases,
};
use mimoid_lang_common::labels::{LabelType, ParamLabel};
use mimoid_lang_common::peghs::CstNode;
use std::borrow::Cow;
use std::collections::BTreeMap;

/// The types of local variables.
pub(crate) type Vars = BTreeMap<String, LabelType>;
pub(crate) type CallbackEvidence = BTreeMap<String, Vec<bool>>;

/// What the names of an expression mean where it stands.
pub(crate) trait Names {
    /// A local variable.
    fn local(&self, name: &str) -> Option<LabelType>;
    /// A value of a module.
    fn value(&self, path: &[String]) -> Option<LabelType>;
    /// The type of a module function declared by an explicit interface.
    fn declared_value(&self, _path: &[String]) -> Option<LabelType> {
        None
    }
    /// A function with an established shape in this source unit.
    fn earlier_function(&self, _name: &str) -> Option<(LabelType, Vec<bool>)> {
        None
    }
    fn record_callback_type(&self, _labels: &[Vec<String>], _slot: usize) -> Option<LabelType> {
        None
    }
    fn record_optional_callback_type(
        &self,
        _labels: &[Vec<String>],
        _slot: usize,
    ) -> Option<LabelType> {
        None
    }
    fn type_named(&self, path: &[String]) -> LabelType;
    fn field(&self, path: &[String]) -> LabelType;
    fn projected_field(&self, path: &[String], _receiver: LabelType) -> LabelType {
        self.field(path)
    }
    /// Whether the program defines the operator `name`, such as `(+)`, again.
    fn is_redefined(&self, name: &str) -> bool;
    /// `ty`, with the name at its top replaced by what it stands for, when that is known yet.
    fn settle(&self, ty: LabelType) -> LabelType;
}

/// A type such as `type t = a:int -> t` has no end.
const PARAMS_MAX: usize = 256;

/// A function type with all its parameters in one list.
pub(crate) struct Signature {
    pub(crate) params: Vec<(ParamLabel, LabelType)>,
    pub(crate) end: LabelType,
}

impl Signature {
    pub(crate) fn of(ty: &LabelType, names: &dyn Names) -> Self {
        let mut params = Vec::new();
        let mut end = names.settle(ty.clone());
        while let LabelType::Fn(ps, result) = end {
            params.extend(ps);
            end = if params.len() < PARAMS_MAX {
                names.settle(*result)
            } else {
                LabelType::Unknown
            };
        }
        Self { params, end }
    }

    pub(crate) fn has_labels(&self) -> bool {
        self.params.iter().any(|(l, _)| *l != ParamLabel::Plain)
    }

    fn is_known(&self) -> bool {
        !matches!(self.end, LabelType::Name { .. } | LabelType::Applied(..))
    }
}

/// What a parameter receives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fill {
    Arg(usize),
    /// `Some` of the argument.
    Some(usize),
    /// `None`.
    Absent,
    /// A parameter of the function that is the result.
    Later,
}

/// How to pass the arguments of a call.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) fills: Vec<Fill>,
    /// The arguments for the result of the function.
    pub(crate) rest: Vec<usize>,
    /// The type of each argument.
    pub(crate) args: Vec<LabelType>,
    pub(crate) result: LabelType,
}

impl Plan {
    /// Whether the arguments are passed in the order written.
    pub(crate) fn is_in_order(&self) -> bool {
        let mut next = 0;
        let mut follows = |i: usize| std::mem::replace(&mut next, i + 1) == i;
        self.fills.iter().all(|f| match f {
            Fill::Arg(i) | Fill::Some(i) => follows(*i),
            Fill::Absent => true,
            Fill::Later => false,
        }) && self.rest.iter().all(|i| follows(*i))
    }

    /// Whether the call is the one written, with no labels.
    pub(crate) fn is_plain(&self) -> bool {
        self.is_in_order() && self.fills.iter().all(|f| matches!(f, Fill::Arg(_)))
    }
}

/// Why the arguments do not fit, with the argument.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Misfit {
    LabelsUnknown(usize),
    NoParameter(usize),
    NotOptional(usize),
    MayReturnFunction,
}

/// Match arguments with the labels `args` to the parameters of `f`, as OCaml does. `by_order`
/// ignores the labels of the arguments for parameters that are not optional (`-nolabels`).
pub(crate) fn plan(f: &Signature, args: &[ParamLabel], by_order: bool) -> Result<Plan, Misfit> {
    let is_optional = |l: &ParamLabel| matches!(l, ParamLabel::Optional(_));
    let needed = f.params.iter().filter(|(l, _)| !is_optional(l)).count();
    let omits_labels = !by_order
        && args.iter().all(|a| *a == ParamLabel::Plain)
        && args.len() >= needed
        && f.params
            .iter()
            .any(|(l, _)| matches!(l, ParamLabel::Labelled(_)));
    if omits_labels && f.end != LabelType::Data {
        return Err(Misfit::MayReturnFunction);
    }
    let mut left: Vec<usize> = (0..args.len()).collect();
    let mut arg_types = vec![LabelType::Unknown; args.len()];
    let mut fills = Vec::new();
    let mut later = Vec::new();
    let mut seen = 0;
    for (label, ty) in &f.params {
        if left.is_empty() {
            break;
        }
        seen += 1;
        let mut pick = match label {
            ParamLabel::Labelled(_) if omits_labels => Some(0),
            _ => left.iter().position(|&i| args[i].name() == label.name()),
        };
        if by_order && !is_optional(label) {
            pick = pick.or_else(|| {
                left.iter()
                    .position(|&i| !is_optional(&args[i]) && !names_optional(f, &args[i]))
            });
        }
        let Some(at) = pick else {
            if is_optional(label) && left.iter().any(|&i| args[i] == ParamLabel::Plain) {
                fills.push(Fill::Absent);
            } else {
                fills.push(Fill::Later);
                later.push((label.clone(), ty.clone()));
            }
            continue;
        };
        let i = left.remove(at);
        fills.push(match (is_optional(label), is_optional(&args[i])) {
            (true, false) => Fill::Some(i),
            (false, true) => return Err(Misfit::NotOptional(i)),
            _ => Fill::Arg(i),
        });
        if fills.last() == Some(&Fill::Some(i)) || !is_optional(label) {
            arg_types[i].clone_from(ty);
        }
    }
    if let Some(&i) = left.iter().find(|&&i| args[i] != ParamLabel::Plain)
        && !by_order
    {
        return Err(if f.end == LabelType::Data {
            Misfit::NoParameter(i)
        } else {
            Misfit::LabelsUnknown(i)
        });
    }
    later.extend(f.params[seen..].iter().cloned());
    let end = if left.is_empty() {
        f.end.clone()
    } else {
        LabelType::Unknown
    };
    let result = if later.is_empty() {
        end
    } else {
        LabelType::Fn(later, Box::new(end))
    };
    Ok(Plan {
        fills,
        rest: left,
        args: arg_types,
        result,
    })
}

fn names_optional(f: &Signature, arg: &ParamLabel) -> bool {
    f.params.iter().any(|(l, _)| {
        matches!(l, ParamLabel::Optional(_)) && l.name().is_some() && l.name() == arg.name()
    })
}

/// How a function fits the place that takes it as a value.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Fit {
    Same,
    /// The place takes a function without the optional parameters: whether each parameter is
    /// one of those.
    WithoutOptional(Vec<bool>),
    /// The place does not know the labels.
    Lost,
    /// The labels where the two differ: that of the function and that of the place.
    Differs(ParamLabel, ParamLabel),
}

pub(crate) fn fit(f: &Signature, place: &Signature, names: &dyn Names) -> Fit {
    if place.params.is_empty() {
        return if f.has_labels() { Fit::Lost } else { Fit::Same };
    }
    let mut dropped = Vec::new();
    let mut params = f.params.iter();
    for (wanted, wanted_ty) in &place.params {
        loop {
            let Some((label, ty)) = params.next() else {
                // The labels of the rest of `f` are not known: OCaml has checked them.
                return finish(dropped);
            };
            if label == wanted {
                dropped.push(false);
                let (a, b) = (Signature::of(ty, names), Signature::of(wanted_ty, names));
                if !a.params.is_empty() && !b.params.is_empty() {
                    let inner = fit(&a, &b, names);
                    if let Fit::Differs(..) = inner {
                        return inner;
                    }
                }
                break;
            }
            if !matches!(label, ParamLabel::Optional(_)) {
                return Fit::Differs(label.clone(), wanted.clone());
            }
            dropped.push(true);
        }
    }
    if params.any(|(l, _)| *l != ParamLabel::Plain) {
        return Fit::Lost;
    }
    finish(dropped)
}

fn finish(dropped: Vec<bool>) -> Fit {
    if dropped.contains(&true) {
        Fit::WithoutOptional(dropped)
    } else {
        Fit::Same
    }
}

/// A parameter of a function.
pub(crate) struct Param {
    pub(crate) label: ParamLabel,
    /// What the caller passes. For an optional parameter, the value inside the `option`.
    pub(crate) ty: LabelType,
    /// The variables of its pattern.
    pub(crate) vars: Vars,
    /// This callback order was checked against a destination with an explicit type.
    has_callback_evidence: bool,
}

/// The label of an argument, and the expression it passes: `~a` is `~a:a`.
pub(crate) fn argument(la: &CstNode) -> (ParamLabel, Cow<'_, CstNode>) {
    let node = match (la.child_rule("SimpleExpr"), la.child_rule("Lid")) {
        (Some(e), _) => Cow::Borrowed(e),
        (None, Some(lid)) => Cow::Owned(name_expr(lid)),
        (None, None) => Cow::Borrowed(la),
    };
    (label_of(la), node)
}

/// The expression that is only the name `lid`.
pub(crate) fn name_expr(lid: &CstNode) -> CstNode {
    let kinds = [
        "ValIdent",
        "ValLongident",
        "SimpleAtom",
        "SimpleDot",
        "SimpleExpr",
    ];
    kinds.into_iter().fold(lid.clone(), |inner, kind| CstNode {
        is_token: false,
        kind: kind.to_owned(),
        label: None,
        text: String::new(),
        span: inner.span,
        children: vec![inner],
    })
}

/// The label that a parameter or an argument starts with. `~_:e` has no label (ADR 0064).
fn label_of(node: &CstNode) -> ParamLabel {
    let first = |kind: &str| node.children.iter().find(|c| c.kind == kind);
    let name = |tok: &CstNode| {
        let text = tok.collect_text();
        text.trim().trim_matches(['~', '?', ':']).trim().to_owned()
    };
    let lid = || first("Lid").map(name);
    let (optional, name) = if let Some(tok) = first("OptLabelTok") {
        (true, Some(name(tok)))
    } else if let Some(tok) = first("LabelTok") {
        (false, Some(name(tok)))
    } else if first("Question").is_some() {
        (true, lid())
    } else if first("Tilde").is_some() {
        (false, lid())
    } else {
        (false, None)
    };
    match name {
        Some(name) if name != "_" && optional => ParamLabel::Optional(name),
        Some(name) if name != "_" => ParamLabel::Labelled(name),
        _ => ParamLabel::Plain,
    }
}

fn text_of(node: &CstNode, kind: &str) -> Option<String> {
    let child = node.children.iter().find(|c| c.kind == kind)?;
    Some(child.collect_text().trim().to_owned())
}

fn dotted(text: &str) -> Vec<String> {
    text.split('.').map(|p| p.trim().to_owned()).collect()
}

fn is_known(ty: &LabelType) -> bool {
    matches!(ty, LabelType::Data | LabelType::Fn(..))
}

enum Layer {
    Vars(Vars),
    Open(Vec<String>),
}

/// Reads the types of expressions, patterns and type expressions.
pub(crate) struct Reader<'a> {
    names: &'a dyn Names,
    /// What the expressions around the current one bind, the innermost last.
    layers: Vec<Layer>,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(names: &'a dyn Names) -> Self {
        Self {
            names,
            layers: Vec::new(),
        }
    }

    fn within<T>(&mut self, layer: Layer, read: impl FnOnce(&mut Self) -> T) -> T {
        self.layers.push(layer);
        let out = read(self);
        self.layers.pop();
        out
    }

    fn lookup(&self, path: &[String]) -> LabelType {
        let local = match path {
            [name] => self.names.local(name),
            _ => None,
        };
        let outside = local
            .or_else(|| self.names.value(path))
            .unwrap_or(LabelType::Unknown);
        self.layers
            .iter()
            .fold(outside, |outer, layer| match layer {
                Layer::Vars(vars) => match path {
                    [name] => vars.get(name).cloned().unwrap_or(outer),
                    _ => outer,
                },
                Layer::Open(module) => {
                    let path: Vec<String> = module.iter().chain(path).cloned().collect();
                    match self.names.value(&path) {
                        Some(LabelType::Name {
                            space, from, name, ..
                        }) => LabelType::Name {
                            space,
                            from,
                            name,
                            or: Box::new(outer),
                        },
                        Some(ty) => ty,
                        None => outer,
                    }
                }
            })
    }

    fn call(&self, f: &LabelType, args: &[ParamLabel]) -> LabelType {
        let sig = Signature::of(f, self.names);
        if !sig.is_known() {
            return LabelType::Applied(Box::new(f.clone()), args.to_vec());
        }
        if sig.params.is_empty() {
            return LabelType::Unknown;
        }
        plan(&sig, args, false).map_or(LabelType::Unknown, |p| p.result)
    }

    /// The type of `lhs op rhs`, for the operator `op`.
    fn operator(&mut self, op: &str, lhs: &CstNode, rhs: &CstNode) -> LabelType {
        let name = format!("({op})");
        if !self.names.is_redefined(&name) {
            match op {
                "|>" => {
                    let f = self.expr(rhs);
                    return self.call(&f, &[ParamLabel::Plain]);
                }
                "@@" => {
                    let f = self.expr(lhs);
                    return self.call(&f, &[ParamLabel::Plain]);
                }
                _ if is_data_operator(op) => return LabelType::Data,
                _ => {}
            }
        }
        let f = self.lookup(&[name]);
        self.call(&f, &[ParamLabel::Plain, ParamLabel::Plain])
    }

    pub(crate) fn expr(&mut self, node: &CstNode) -> LabelType {
        let node = self.last_of_sequence(node);
        let child = |kind: &str| node.child_rule(kind);
        let binary = |op: &str, lhs: &str, rhs: &str| {
            let op = text_of(node, op)?;
            Some((op, node.child_rule(lhs)?, node.child_rule(rhs)?))
        };
        let (found, inner) = match node.kind.as_str() {
            "Expr" if child("Expr").is_some() => return LabelType::Data,
            "TupleExpr" if child("TupleElem").is_some() => return LabelType::Data,
            "OrExpr" if child("OrExpr").is_some() => return LabelType::Data,
            "AndExpr" if child("AndExpr").is_some() => return LabelType::Data,
            "ConsExpr" if child("ConsExpr").is_some() => return LabelType::Data,
            "Expr" => (None, "TupleExpr"),
            "TupleExpr" => (None, "OrExpr"),
            "OrExpr" => (None, "AndExpr"),
            "AndExpr" => (None, "CmpExpr"),
            "CmpExpr" => (binary("Op0", "CmpExpr", "ConcatExpr"), "ConcatExpr"),
            "ConcatExpr" => (binary("Op1", "ConsExpr", "ConcatExpr"), "ConsExpr"),
            "ConsExpr" => (None, "AddExpr"),
            "AddExpr" => (binary("Op2", "AddExpr", "MulExpr"), "MulExpr"),
            "MulExpr" => (binary("Op3", "MulExpr", "PowExpr"), "PowExpr"),
            "PowExpr" => (binary("Op4", "UnaryExpr", "PowExpr"), "UnaryExpr"),
            "UnaryExpr" if child("UnaryExpr").is_some() => return self.unary(node),
            "UnaryExpr" => (None, "AppExpr"),
            "AppExpr" if child("AppExpr").is_some() => (None, "AppExpr"),
            "AppExpr" => (None, "AppCore"),
            "AppCore" => return self.application(node),
            "OpenExpr" => return self.keyword_expr(node),
            "SimpleExpr" => (None, "SimpleDot"),
            "SimpleDot" => return self.simple_dot(node),
            "SimpleAtom" => return self.atom(node),
            _ => return LabelType::Unknown,
        };
        match (found, child(inner)) {
            (Some((op, lhs, rhs)), _) => self.operator(&op, lhs, rhs),
            (None, Some(inner)) => self.expr(inner),
            (None, None) => LabelType::Unknown,
        }
    }

    /// The last expression of `e1; e2; ..`.
    fn last_of_sequence<'n>(&self, node: &'n CstNode) -> &'n CstNode {
        let mut node = node;
        while node.kind == "SeqExpr" {
            let Some(next) = node.child_rule("SeqExpr").or(node.child_rule("Expr")) else {
                break;
            };
            node = next;
        }
        node
    }

    fn unary(&self, node: &CstNode) -> LabelType {
        let signs = [("MinusDot", "(~-.)"), ("Minus", "(~-)")];
        let plus = [("PlusDot", "(~+.)"), ("Plus", "(~+)")];
        let name = signs
            .into_iter()
            .chain(plus)
            .find(|(token, _)| node.child_rule(token).is_some())
            .map_or("", |(_, name)| name);
        if self.names.is_redefined(name) {
            let f = self.lookup(&[name.to_owned()]);
            return self.call(&f, &[ParamLabel::Plain]);
        }
        LabelType::Data
    }

    fn application(&mut self, node: &CstNode) -> LabelType {
        if let Some(oe) = node.child_rule("OpenExpr") {
            return self.keyword_expr(oe);
        }
        if node.child_rule("ConstrLongident").is_some() || node.child_rule("Tag").is_some() {
            return LabelType::Data;
        }
        let Some(f) = node.child_rule("SimpleExpr") else {
            return LabelType::Unknown;
        };
        if node.child_rule("ExtAttrs").is_some() {
            // `assert false` has every type.
            let text = node.collect_text();
            let is_false = text.trim_start().starts_with("assert") && text.contains("false");
            return if is_false {
                LabelType::Var
            } else {
                LabelType::Data
            };
        }
        let labels: Vec<ParamLabel> = node
            .child_rules("LabeledArg")
            .into_iter()
            .map(label_of)
            .collect();
        let ty = self.expr(f);
        if labels.is_empty() {
            ty
        } else {
            self.call(&ty, &labels)
        }
    }

    fn simple_dot(&mut self, node: &CstNode) -> LabelType {
        if let Some(atom) = node.child_rule("SimpleAtom") {
            return self.atom(atom);
        }
        let Some(label) = node.child_rule("LabelLongident") else {
            return LabelType::Unknown;
        };
        let receiver = node
            .child_rule("SimpleDot")
            .map_or(LabelType::Unknown, |receiver| self.simple_dot(receiver));
        self.names.projected_field(&label_path(label), receiver)
    }

    fn atom(&mut self, node: &CstNode) -> LabelType {
        let child = |kind: &str| node.children.iter().find(|c| c.kind == kind);
        if let Some(path) = child("ValLongident") {
            return self.lookup(&crate::lower::val_longident_path(path));
        }
        if child("PrefixOpTok").is_some() || child("Bang").is_some() {
            let op = text_of(node, "PrefixOpTok").unwrap_or_else(|| "!".to_owned());
            let f = self.lookup(&[format!("({op})")]);
            return self.call(&f, &[ParamLabel::Plain]);
        }
        if child("Extension").is_some() {
            return LabelType::Unknown;
        }
        let Some(inner) = child("SeqExpr") else {
            return LabelType::Data;
        };
        if let Some(module) = child("ModLongident") {
            let module = dotted(&module.collect_text());
            return self.within(Layer::Open(module), |r| r.expr(inner));
        }
        if let Some(tc) = child("TypeConstraint") {
            let declared = self.constraint(tc);
            if self.names.settle(declared.clone()) != LabelType::Unknown {
                return declared;
            }
        }
        self.expr(inner)
    }

    /// `let`, `fun`, `function`, `match`, `try`, `if` and the loops.
    fn keyword_expr(&mut self, node: &CstNode) -> LabelType {
        let body = node.child_rule("SeqExpr");
        if let Some(lsi) = node.child_rule("LocalStructureItem") {
            let Some(body) = body else {
                return LabelType::Unknown;
            };
            let open = lsi
                .child_rule("OpenDecl")
                .and_then(crate::lower::plain_module_path);
            return match open {
                Some(module) => self.within(Layer::Open(module), |r| r.expr(body)),
                None => self.expr(body),
            };
        }
        if let Some(lets) = node.child_rule("LetBindings") {
            let (Some(lbn), Some(body)) = (lets.child_rule("LetBindingsNoExt"), body) else {
                return LabelType::Unknown;
            };
            let vars = self.let_vars(lbn);
            return self.within(Layer::Vars(vars), |r| r.expr(body));
        }
        if let Some((operator, _, _, _)) = crate::gate::variable_binding_operator(node) {
            let function = self.lookup(&[format!("({})", operator.text)]);
            return self.call(&function, &[ParamLabel::Plain, ParamLabel::Plain]);
        }
        if node.child_rule("LetopBindings").is_some() {
            return LabelType::Unknown;
        }
        if node.has_token("fun") {
            let result = node.child_rule("AtomicType").map(|t| self.type_of(t));
            let params = node
                .child_rule("FunParams")
                .map(|fp| self.params(fp, None))
                .unwrap_or_default();
            return self.function(&params, result, node.child_rule("FunBody"));
        }
        if let Some(mc) = node.child_rule("MatchCases") {
            if node.has_token("function") {
                return self.function_cases(mc);
            }
            let first = match body {
                Some(body) if node.has_token("try") => self.expr(body),
                _ => LabelType::Unknown,
            };
            return self.cases(first, &whole_cases(mc));
        }
        if node.has_token("if") {
            let arms = node.child_rules("Expr");
            let [first, second] = arms.as_slice() else {
                return LabelType::Data;
            };
            let first = self.expr(first);
            if is_known(&self.names.settle(first.clone())) {
                return first;
            }
            let second = self.expr(second);
            return more_known(first, second, self.names);
        }
        LabelType::Data
    }

    fn function_cases(&mut self, mc: &CstNode) -> LabelType {
        let result = self.cases(LabelType::Unknown, &whole_cases(mc));
        LabelType::Fn(
            vec![(ParamLabel::Plain, LabelType::Unknown)],
            Box::new(result),
        )
    }

    /// The type of the first arm that has one, starting from `first`.
    pub(crate) fn cases(&mut self, first: LabelType, cases: &[(&CstNode, &CstNode)]) -> LabelType {
        let mut best = first;
        for (pattern, case) in cases {
            if is_known(&self.names.settle(best.clone())) {
                break;
            }
            let Some(body) = case.child_rules("SeqExpr").into_iter().last() else {
                continue;
            };
            let vars = self.pattern_vars(pattern, &LabelType::Unknown);
            let ty = self.within(Layer::Vars(vars), |r| r.expr(body));
            best = more_known(best, ty, self.names);
        }
        best
    }

    /// The type of a function with a body.
    fn function(
        &mut self,
        params: &[Param],
        declared: Option<LabelType>,
        body: Option<&CstNode>,
    ) -> LabelType {
        let settled = declared.clone().map(|t| self.names.settle(t));
        let result = match (declared, settled) {
            (Some(ty), Some(settled)) if settled != LabelType::Unknown => ty,
            _ => {
                let mut vars = Vars::new();
                vars.extend(params.iter().flat_map(|p| p.vars.clone()));
                self.within(Layer::Vars(vars), |r| {
                    let Some(body) = body else {
                        return LabelType::Unknown;
                    };
                    match body.child_rule("MatchCases") {
                        Some(mc) => r.function_cases(mc),
                        None => r.expr(body.child_rule("SeqExpr").unwrap_or(body)),
                    }
                })
            }
        };
        if params.is_empty() {
            return result;
        }
        let params = params.iter().map(|p| (p.label.clone(), p.ty.clone()));
        LabelType::Fn(params.collect(), Box::new(result))
    }

    /// Read annotated parameter types and infer callback labels from eligible uses in the body.
    pub(crate) fn params(&mut self, fp: &CstNode, calls: Option<ParamCalls<'_>>) -> Vec<Param> {
        let patterns: Vec<_> = fp
            .child_rules("FunParam")
            .into_iter()
            .filter_map(|p| p.child_rule("SimpleParamPattern"))
            .collect();
        let mut params: Vec<_> = patterns.iter().map(|spp| self.param(spp)).collect();
        let Some(calls) = calls else { return params };
        let self_signature = calls.recursive_name.as_ref().and_then(|name| {
            if params.iter().any(|p| p.vars.contains_key(name)) {
                return None;
            }
            Some(Signature {
                params: params
                    .iter()
                    .map(|p| (p.label.clone(), p.ty.clone()))
                    .collect(),
                end: LabelType::Data,
            })
        });
        if calls.recursive_name.is_some() && self_signature.is_none() {
            return params;
        }
        let vars: Vars = params.iter().flat_map(|p| p.vars.clone()).collect();
        for (slot, (spp, param)) in patterns.into_iter().zip(&mut params).enumerate() {
            if param.ty != LabelType::Unknown {
                continue;
            }
            let is_optional_without_default = matches!(param.label, ParamLabel::Optional(_))
                && spp.child_rule("SeqExpr").is_none();
            if matches!(param.label, ParamLabel::Optional(_)) && !is_optional_without_default {
                continue;
            }
            let Some(name) = only_name(spp) else { continue };
            let inferred = if is_optional_without_default {
                if !calls.allow_earlier {
                    continue;
                }
                self.within(Layer::Vars(vars.clone()), |r| {
                    r.stored_callback_labels(&name, calls.body, true)
                        .map(|labels| (labels, false))
                })
            } else {
                let recursive = calls
                    .recursive_name
                    .as_deref()
                    .zip(self_signature.as_ref())
                    .map(|(name, signature)| RecursiveSlot {
                        name,
                        signature,
                        slot,
                    });
                let direct = if recursive.is_none() {
                    labels_of_calls(&name, calls.body)
                } else {
                    None
                };
                direct.map(|labels| (labels, false)).or_else(|| {
                    self.within(Layer::Vars(vars.clone()), |r| {
                        let forwarded = r
                            .forwarded_labels(
                                &name,
                                calls.body,
                                recursive.as_ref(),
                                calls.allow_earlier,
                            )
                            .map(|labels| (labels, true));
                        forwarded.or_else(|| {
                            if recursive.is_some() || !calls.allow_earlier {
                                return None;
                            }
                            r.stored_callback_labels(&name, calls.body, false)
                                .map(|labels| (labels, false))
                        })
                    })
                })
            };
            if let Some((labels, has_callback_evidence)) = inferred {
                param.has_callback_evidence = has_callback_evidence;
                let params = labels.into_iter().map(|l| (l, LabelType::Unknown));
                param.ty = LabelType::Fn(params.collect(), Box::new(LabelType::Unknown));
                if !is_optional_without_default {
                    param.vars.insert(name, param.ty.clone());
                }
            }
        }
        params
    }

    fn forwarded_labels(
        &mut self,
        name: &str,
        body: &CstNode,
        recursive: Option<&RecursiveSlot<'_>>,
        allow_earlier: bool,
    ) -> Option<Vec<ParamLabel>> {
        let mut labels = ForwardedLabels {
            allow_earlier,
            ..ForwardedLabels::default()
        };
        if self.read_forwarding_uses(name, body, &mut labels, recursive) && labels.anchored {
            return labels.order;
        }
        None
    }

    fn stored_callback_labels(
        &mut self,
        name: &str,
        body: &CstNode,
        optional_param: bool,
    ) -> Option<Vec<ParamLabel>> {
        let mut labels = ForwardedLabels {
            record_only: true,
            optional_param,
            ..ForwardedLabels::default()
        };
        if self.read_forwarding_uses(name, body, &mut labels, None) {
            return labels.order;
        }
        None
    }

    fn read_record_callback_uses(
        &mut self,
        name: &str,
        record: &CstNode,
        labels: &mut ForwardedLabels,
    ) -> bool {
        if record.child_rule("SimpleExpr").is_some() {
            return record
                .children
                .iter()
                .all(|node| self.read_forwarding_uses(name, node, labels, None));
        }
        let fields = record.child_rules("RecordExprField");
        let Some(paths) = fields
            .iter()
            .map(|field| field.child_rule("LabelLongident").map(label_path))
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        for (slot, field) in fields.into_iter().enumerate() {
            let stores = if let Some(expr) = field.child_rule("Expr") {
                std::iter::successors(Some(expr), |node| only_rule(node))
                    .any(|node| node.kind == "ValLongident" && node.collect_text().trim() == name)
            } else {
                paths[slot].last().is_some_and(|field| field == name)
            };
            if !stores {
                if !self.read_forwarding_uses(name, field, labels, None) {
                    return false;
                }
                continue;
            }
            let ty = if labels.optional_param {
                self.names.record_optional_callback_type(&paths, slot)
            } else {
                self.names.record_callback_type(&paths, slot)
            };
            let Some(ty) = ty else {
                return false;
            };
            let expected = Signature::of(&ty, self.names);
            if !expected.is_known() || !labels.agree(expected) {
                return false;
            }
        }
        true
    }

    fn read_forwarding_uses(
        &mut self,
        name: &str,
        node: &CstNode,
        labels: &mut ForwardedLabels,
        recursive: Option<&RecursiveSlot<'_>>,
    ) -> bool {
        let vars = self.forwarding_scope(node);
        // A same-spelling binder can change the target of a recursive call.
        if labels.record_only
            && node.kind == "OpenExpr"
            && (node.has_token("for") || node.child_rule("LetopBindings").is_some())
            && vars.contains_key(name)
        {
            return false;
        }
        if recursive.is_some_and(|slot| vars.contains_key(slot.name)) {
            return false;
        }
        if vars.is_empty() {
            return self.read_forwarding_node(name, node, labels, recursive);
        }
        self.within(Layer::Vars(vars), |r| {
            r.read_forwarding_node(name, node, labels, recursive)
        })
    }

    // Only used to reject uncertain resolution of an earlier function. Treat
    // binders as in scope throughout their node, including the binding's RHS.
    fn forwarding_scope(&mut self, node: &CstNode) -> Vars {
        let mut vars = Vars::new();
        if let Some(params) = node.child_rule("FunParams") {
            vars.extend(self.params(params, None).into_iter().flat_map(|p| p.vars));
        }
        if (node.kind == "MatchCase" || (node.kind == "OpenExpr" && node.has_token("for")))
            && let Some(pattern) = node.child_rule("Pattern")
        {
            vars.extend(self.pattern_vars(pattern, &LabelType::Unknown));
        }
        if let Some(bindings) = node.child_rule("LetBindings") {
            let bindings = bindings.child_rule("LetBindingsNoExt").unwrap_or(bindings);
            for binding in let_binding_bodies(bindings) {
                if let Some(name) = binding.child_rule("ValIdent") {
                    vars.insert(clean_val_ident(name), LabelType::Unknown);
                } else if let Some(pattern) = binding
                    .child_rule("Pattern")
                    .or_else(|| binding.child_rule("SimplePattern"))
                {
                    vars.extend(self.pattern_vars(pattern, &LabelType::Unknown));
                }
            }
        }
        if let Some(bindings) = node.child_rule("LetopBindings") {
            for binding in bindings.child_rules("LetopBindingBody") {
                if let Some(name) = binding.child_rule("ValIdent") {
                    vars.insert(clean_val_ident(name), LabelType::Unknown);
                }
            }
        }
        vars
    }

    fn read_forwarding_node(
        &mut self,
        name: &str,
        node: &CstNode,
        labels: &mut ForwardedLabels,
        recursive: Option<&RecursiveSlot<'_>>,
    ) -> bool {
        let is_it = |n: &CstNode| n.collect_text().trim() == name;
        match node.kind.as_str() {
            // A nested lambda binding this name does not reference the outer parameter.
            "OpenExpr" | "StrictBinding"
                if let Some(params) = node.child_rule("FunParams")
                    && (params.child_rules("FunParam").into_iter().any(|p| {
                        p.child_rule("SimpleParamPattern")
                            .and_then(only_name)
                            .as_deref()
                            == Some(name)
                    }) || (labels.record_only
                        && self.forwarding_scope(node).contains_key(name))) =>
            {
                // Default argument expressions may still see the outer bindings.
                return params.find_all("SeqExpr").is_empty();
            }
            // Avoid attributing a qualified callee to an outer module when
            // a local module or open can change what the qualifier denotes.
            "OpenExpr" if node.child_rule("LocalStructureItem").is_some() => return false,
            "SimpleAtom"
                if node.child_rule("ModLongident").is_some()
                    && node.child_rule("SeqExpr").is_some() =>
            {
                return false;
            }
            "MatchCase"
                if let Some(pattern) = node.child_rule("Pattern")
                    && self
                        .pattern_vars(pattern, &LabelType::Unknown)
                        .contains_key(name) =>
            {
                return true;
            }
            "OpenExpr"
                if let Some(bindings) = node.child_rule("LetBindings")
                    && let_binding_bodies(bindings).iter().any(|binding| {
                        binding.child_rule("ValIdent").is_some_and(is_it)
                            || binding
                                .child_rule("Pattern")
                                .or_else(|| binding.child_rule("SimplePattern"))
                                .is_some_and(|p| {
                                    self.pattern_vars(p, &LabelType::Unknown).contains_key(name)
                                })
                    }) =>
            {
                return bindings.has_token("rec")
                    || let_binding_bodies(bindings).into_iter().all(|binding| {
                        binding
                            .children
                            .iter()
                            .filter(|n| matches!(n.kind.as_str(), "SeqExpr" | "StrictBinding"))
                            .all(|n| self.read_forwarding_uses(name, n, labels, recursive))
                    });
            }
            "SimpleDot"
                if node.child_rule("LP").is_some() && node.child_rule("SeqExpr").is_some() =>
            {
                return false;
            }
            "RecordExprContent" if labels.record_only => {
                return self.read_record_callback_uses(name, node, labels);
            }
            "AppCore" if !labels.record_only => {
                let args = node.child_rules("LabeledArg");
                let forwards = |arg: &CstNode| {
                    if let Some(value) = arg.child_rule("SimpleExpr") {
                        simple_expr_path(value).is_some_and(|p| p == [name])
                    } else {
                        arg.child_rule("Lid").is_some_and(is_it)
                    }
                };
                if args.iter().any(|arg| forwards(arg)) {
                    let Some(f) = node.child_rule("SimpleExpr") else {
                        return false;
                    };
                    if !self.read_forwarding_uses(name, f, labels, recursive) {
                        return false;
                    }
                    let written: Vec<_> = args.iter().map(|a| label_of(a)).collect();
                    if let Some(slot) = recursive
                        && simple_expr_path(f).is_some_and(|p| p == [slot.name])
                    {
                        let Ok(call) = plan(slot.signature, &written, false) else {
                            return false;
                        };
                        let Some(Fill::Arg(index)) = call.fills.get(slot.slot).copied() else {
                            return false;
                        };
                        return call.rest.is_empty()
                            && !call.fills.contains(&Fill::Later)
                            && args.iter().enumerate().all(|(i, arg)| {
                                if i == index {
                                    forwards(arg)
                                } else {
                                    !forwards(arg)
                                        && self.read_forwarding_uses(name, arg, labels, recursive)
                                }
                            });
                    }
                    let annotation = f
                        .child_rule("SimpleDot")
                        .and_then(|d| d.child_rule("SimpleAtom"))
                        .and_then(|a| a.child_rule("TypeConstraint"));
                    let ty = annotation
                        .map(|constraint| self.constraint(constraint))
                        .or_else(|| {
                            let path = simple_expr_path(f).filter(|p| p.len() > 1)?;
                            self.names.declared_value(&path)
                        });
                    let destination = ty.map(|ty| (ty, None)).or_else(|| {
                        if !labels.allow_earlier {
                            return None;
                        }
                        let path = simple_expr_path(f)?;
                        let [name] = path.as_slice() else {
                            return None;
                        };
                        if self.layers.iter().any(|layer| match layer {
                            Layer::Vars(vars) => vars.contains_key(name),
                            Layer::Open(_) => true,
                        }) {
                            return None;
                        }
                        self.names
                            .earlier_function(name)
                            .map(|(ty, evidence)| (ty, Some(evidence)))
                    });
                    let Some((ty, evidence)) = destination else {
                        return false;
                    };
                    let sig = Signature::of(&ty, self.names);
                    let Ok(plan) = plan(&sig, &written, false) else {
                        return false;
                    };
                    for (index, (arg, ty)) in args.into_iter().zip(&plan.args).enumerate() {
                        if !forwards(arg) {
                            if !self.read_forwarding_uses(name, arg, labels, recursive) {
                                return false;
                            }
                            continue;
                        }
                        if !labels.agree(Signature::of(ty, self.names)) {
                            return false;
                        }
                        labels.anchored |= match &evidence {
                            None => true,
                            Some(slots) => {
                                slots.iter().zip(&plan.fills).any(|(has_evidence, fill)| {
                                    *has_evidence && *fill == Fill::Arg(index)
                                })
                            }
                        };
                    }
                    return true;
                }
            }
            "ValLongident" | "ValIdent" | "PatternVar" if is_it(node) => return false,
            "LabeledArg" | "SimpleParamPattern"
                if node.child_rule("SimpleExpr").is_none()
                    && node.child_rule("Lid").is_some_and(is_it) =>
            {
                return false;
            }
            "RecordExprField" | "RecordPatField"
                if node.child_rule("Expr").is_none()
                    && node.child_rule("Pattern").is_none()
                    && node.child_rule("LabelLongident").is_some_and(|label| {
                        is_it(label)
                            || (labels.record_only
                                && label_path(label).last().is_some_and(|field| field == name))
                    }) =>
            {
                return false;
            }
            _ => {}
        }
        node.children
            .iter()
            .all(|c| self.read_forwarding_uses(name, c, labels, recursive))
    }

    fn param(&mut self, spp: &CstNode) -> Param {
        let label = label_of(spp);
        let pattern = spp
            .child_rule("Pattern")
            .or_else(|| spp.child_rule("SimplePattern"));
        let annotation = spp
            .child_rule("PossiblyPolyType")
            .and_then(|t| t.child_rule("CoreType"))
            .or_else(|| spp.child_rule("CoreType"))
            .or_else(|| spp.child_rule("SimplePattern")?.child_rule("CoreType"));
        let inside = annotation.map_or(LabelType::Unknown, |t| self.type_of(t));
        let is_option =
            matches!(label, ParamLabel::Optional(_)) && spp.child_rule("SeqExpr").is_none();
        let (ty, inside) = if is_option {
            let content = annotation.and_then(option_content);
            let ty = content.map_or(LabelType::Unknown, |t| self.type_of(t));
            (ty, LabelType::Data)
        } else {
            (inside.clone(), inside)
        };
        let mut vars = Vars::new();
        if let Some(pattern) = pattern {
            vars = self.pattern_vars(pattern, &inside);
        } else if let Some(name) = text_of(spp, "Lid").or_else(|| text_of(spp, "PatternVar")) {
            vars.insert(name, inside);
        }
        Param {
            label,
            ty,
            vars,
            has_callback_evidence: false,
        }
    }

    /// The names that `let .. and ..` binds.
    pub(crate) fn let_vars(&mut self, lbn: &CstNode) -> Vars {
        self.let_vars_with_evidence(lbn).0
    }

    pub(crate) fn let_vars_with_evidence(&mut self, lbn: &CstNode) -> (Vars, CallbackEvidence) {
        let mut evidence = CallbackEvidence::new();
        let is_rec = lbn.has_token("rec");
        let bodies = let_binding_bodies(lbn);
        let mut vars = Vars::new();
        // The second reading knows the parameters of the functions that call one another.
        for _ in 0..if is_rec { 2 } else { 1 } {
            let known = if is_rec {
                bodies
                    .iter()
                    .filter_map(|b| Some(clean_val_ident(b.child_rule("ValIdent")?)))
                    .map(|name| {
                        let ty = vars.get(&name).cloned().unwrap_or(LabelType::Unknown);
                        (name, ty)
                    })
                    .collect()
            } else {
                Vars::new()
            };
            vars = self.within(Layer::Vars(known), |r| {
                let mut out = Vars::new();
                for b in &bodies {
                    match b.child_rule("ValIdent") {
                        Some(name) => {
                            let name = clean_val_ident(name);
                            let mut slots = Vec::new();
                            let ty = r.binding(b, is_rec, bodies.len() == 1, &mut slots);
                            evidence.insert(name.clone(), slots);
                            out.insert(name, ty);
                        }
                        None => {
                            let pattern = b.child_rule("Pattern");
                            let pattern = pattern.or_else(|| b.child_rule("SimplePattern"));
                            out.extend(pattern.map(|p| r.bound_pattern(p).1).unwrap_or_default());
                        }
                    }
                }
                out
            });
        }
        (vars, evidence)
    }

    /// The type `t` of the pattern `(p : t)` of a `let`, and the variables of the pattern.
    pub(crate) fn bound_pattern(&mut self, pattern: &CstNode) -> (LabelType, Vars) {
        let ty = self.pattern_type(pattern);
        let vars = self.pattern_vars(pattern, &ty);
        (ty, vars)
    }

    pub(crate) fn pattern_type(&mut self, pattern: &CstNode) -> LabelType {
        annotation_of(pattern).map_or(LabelType::Unknown, |t| self.type_of(t))
    }

    /// The type that a binding of a name declares for the value or for the result of the
    /// function.
    pub(crate) fn declared(&mut self, b: &CstNode) -> LabelType {
        let constraint = b.child_rule("TypeConstraint").or_else(|| {
            b.child_rule("StrictBinding")
                .and_then(|sb| sb.child_rule("TypeConstraint"))
        });
        match (constraint, b.child_rule("CoreType")) {
            (Some(tc), _) => self.constraint(tc),
            (None, Some(t)) => self.type_of(t),
            (None, None) => LabelType::Unknown,
        }
    }

    fn binding(
        &mut self,
        b: &CstNode,
        is_rec: bool,
        alone: bool,
        evidence: &mut Vec<bool>,
    ) -> LabelType {
        let declared = self.declared(b);
        let Some(sb) = b.child_rule("StrictBinding") else {
            if self.names.settle(declared.clone()) != LabelType::Unknown {
                return declared;
            }
            return b
                .child_rule("SeqExpr")
                .map_or(LabelType::Unknown, |e| self.expr(e));
        };
        let Some(fp) = sb.child_rule("FunParams") else {
            return match extract_function_match_cases(sb) {
                Some((mc, _)) => self.function_cases(mc),
                None => sb
                    .child_rule("SeqExpr")
                    .map_or(LabelType::Unknown, |e| self.expr(e)),
            };
        };
        let params = self.params(
            fp,
            body_with_calls(
                sb,
                is_rec,
                alone
                    .then(|| b.child_rule("ValIdent").map(clean_val_ident))
                    .flatten(),
            ),
        );
        evidence.extend(params.iter().map(|param| param.has_callback_evidence));
        self.function(&params, Some(declared), sb.child_rule("FunBody"))
    }

    /// The variables of a pattern for a value of the type `ty`.
    pub(crate) fn pattern_vars(&mut self, node: &CstNode, ty: &LabelType) -> Vars {
        let mut out = Vars::new();
        self.add_pattern_vars(node, ty, &mut out);
        out
    }

    fn add_pattern_vars(&mut self, node: &CstNode, ty: &LabelType, out: &mut Vars) {
        let mut add = |name: String, ty: &LabelType| {
            let known = out.entry(name).or_insert(LabelType::Unknown);
            if *known == LabelType::Unknown {
                known.clone_from(ty);
            }
        };
        match node.kind.as_str() {
            "ValIdent" => return add(clean_val_ident(node), ty),
            "ModuleName" => return add(node.collect_text().trim().to_owned(), ty),
            "RecordPatField" => {
                let Some(label) = node.child_rule("LabelLongident").map(label_path) else {
                    return;
                };
                let field = match node.child_rule("CoreType") {
                    Some(t) => self.type_of(t),
                    None => self.names.field(&label),
                };
                match (node.child_rule("Pattern"), label.last()) {
                    (Some(p), _) => self.add_pattern_vars(p, &field, out),
                    (None, Some(name)) => add(name.clone(), &field),
                    (None, None) => {}
                }
                return;
            }
            "PatTupleElem" if node.child_rule("Lid").is_some() => {
                add(
                    text_of(node, "Lid").unwrap_or_default(),
                    &LabelType::Unknown,
                );
                return;
            }
            "LabelLongident" | "ModLongident" | "ModuleType" | "CoreType" | "ConstrLongident"
            | "Attribute" | "TypeLongident" | "SignedConstant" | "Extension" | "Tag"
            | "ExtAttrs" => return,
            _ => {}
        }
        let own = annotation_of(node).map(|t| self.type_of(t));
        // A pattern with parts, other than `p as x`, `p | p` and `(p)`, takes the value apart.
        let parts = node.children.iter().filter(|c| {
            !c.is_token && !matches!(c.kind.as_str(), "LP" | "RP" | "Bar" | "Attribute")
        });
        let is_whole = match node.kind.as_str() {
            "Pattern" => node.child_rule("PatCons").is_none(),
            "SimplePattern" => true,
            "SimpleDelimitedPattern" => false,
            _ => parts.count() == 1,
        };
        let unknown = LabelType::Unknown;
        let inner = own.as_ref().unwrap_or(if is_whole { ty } else { &unknown });
        for c in &node.children {
            if !c.is_token {
                self.add_pattern_vars(c, inner, out);
            }
        }
    }

    pub(crate) fn constraint(&mut self, tc: &CstNode) -> LabelType {
        let types = tc.child_rules("CoreType");
        types.last().map_or(LabelType::Unknown, |t| self.type_of(t))
    }

    /// The type that a type expression writes.
    pub(crate) fn type_of(&mut self, node: &CstNode) -> LabelType {
        let child = |kind: &str| node.children.iter().find(|c| c.kind == kind);
        let inner = match node.kind.as_str() {
            // The grammar reads `->` as the rule `Arrow`.
            "FunctionType" if child("Arrow").is_some() => return self.arrow(node),
            "PossiblyPolyType" | "PossiblyPolyTypeNoAttr" | "CoreType" | "CoreTypeNoAttr" => {
                ["CoreType", "CoreTypeNoAttr", "FunctionType"]
                    .into_iter()
                    .find_map(child)
            }
            "FunctionType" => child("TupleType"),
            "ParamType" => child("CoreType").or_else(|| child("TupleType")),
            "TupleType" => child("AtomicType"),
            "AtomicType" => {
                if let Some(name) = child("TypeLongident") {
                    return self.names.type_named(&dotted(&name.collect_text()));
                }
                if child("Quote").is_some() {
                    return LabelType::Var;
                }
                if child("Underscore").is_some() || child("ModExtLongident").is_some() {
                    return LabelType::Unknown;
                }
                child("DelimitedType")
            }
            "DelimitedType" => child("DelimitedTypeLocalOpen"),
            "DelimitedTypeLocalOpen" => child("CoreType"),
            _ => None,
        };
        // A tuple, an object, a variant or a module is not a function.
        inner.map_or(LabelType::Data, |t| self.type_of(t))
    }

    fn arrow(&mut self, node: &CstNode) -> LabelType {
        let label = if let Some(l) = node.child_rule("ArgLabel") {
            match label_of(l) {
                ParamLabel::Plain => {
                    text_of(l, "Lid").map_or(ParamLabel::Plain, ParamLabel::Labelled)
                }
                label => label,
            }
        } else {
            text_of(node, "Lid").map_or(ParamLabel::Plain, ParamLabel::Labelled)
        };
        let param = node
            .child_rule("ParamType")
            .map_or(LabelType::Data, |t| self.type_of(t));
        let result = node
            .child_rule("FunctionType")
            .map_or(LabelType::Unknown, |t| self.type_of(t));
        match result {
            LabelType::Fn(mut params, end) => {
                params.insert(0, (label, param));
                LabelType::Fn(params, end)
            }
            end => LabelType::Fn(vec![(label, param)], Box::new(end)),
        }
    }
}

/// The operators of the standard library whose result is not a function.
fn is_data_operator(op: &str) -> bool {
    matches!(
        op,
        "=" | "=="
            | "<>"
            | "!="
            | "<"
            | "<="
            | ">"
            | ">="
            | "^"
            | "@"
            | "+"
            | "-"
            | "+."
            | "-."
            | "*"
            | "/"
            | "*."
            | "/."
            | "**"
            | "mod"
            | "land"
            | "lor"
            | "lxor"
            | "lsl"
            | "lsr"
            | "asr"
    )
}

/// Of the types of two arms, the one that says more.
fn more_known(a: LabelType, b: LabelType, names: &dyn Names) -> LabelType {
    let rank = |ty: &LabelType| match names.settle(ty.clone()) {
        LabelType::Unknown => 0,
        LabelType::Var => 1,
        LabelType::Name { .. } | LabelType::Applied(..) => 2,
        LabelType::Data | LabelType::Tuple(_) | LabelType::Fn(..) => 3,
    };
    if rank(&b) > rank(&a) { b } else { a }
}

/// The type `t` of the annotation `(p : t)`.
fn annotation_of(pattern: &CstNode) -> Option<&CstNode> {
    if pattern.kind == "SimplePattern" {
        return pattern.child_rule("CoreType");
    }
    annotation_of(only_rule(pattern)?)
}

/// `t` of the type `t option`.
pub(crate) fn option_content(ty: &CstNode) -> Option<&CstNode> {
    let atomic = std::iter::successors(Some(ty), |t| only_rule(t))
        .find(|t| t.kind == "AtomicType" && t.child_rule("AtomicType").is_some())?;
    text_of(atomic, "TypeLongident").filter(|name| name == "option")?;
    atomic.child_rule("AtomicType")
}

/// The name of the parameter `spp`, when it is no other pattern.
fn only_name(spp: &CstNode) -> Option<String> {
    match spp.child_rule("SimplePattern") {
        Some(p) => p.child_rule("ValIdent").map(clean_val_ident),
        None => text_of(spp, "Lid"),
    }
}

/// The body of a `let` whose parameters may be read from their calls: OCaml has no type for
/// them from elsewhere.
pub(crate) struct ParamCalls<'a> {
    body: &'a CstNode,
    recursive_name: Option<String>,
    allow_earlier: bool,
}

#[derive(Default)]
struct ForwardedLabels {
    allow_earlier: bool,
    record_only: bool,
    optional_param: bool,
    order: Option<Vec<ParamLabel>>,
    anchored: bool,
}

impl ForwardedLabels {
    fn agree(&mut self, expected: Signature) -> bool {
        let order: Vec<_> = expected
            .params
            .into_iter()
            .map(|(label, _)| label)
            .collect();
        let has_required_shape = if self.optional_param {
            !order.is_empty()
        } else {
            order
                .iter()
                .any(|label| matches!(label, ParamLabel::Labelled(_)))
        };
        if !has_required_shape
            || order
                .iter()
                .any(|label| matches!(label, ParamLabel::Optional(_)))
            || self.order.as_ref().is_some_and(|seen| seen != &order)
        {
            return false;
        }
        self.order = Some(order);
        true
    }
}

struct RecursiveSlot<'a> {
    name: &'a str,
    signature: &'a Signature,
    slot: usize,
}

pub(crate) fn body_with_calls(
    sb: &CstNode,
    is_rec: bool,
    name_if_alone: Option<String>,
) -> Option<ParamCalls<'_>> {
    let body = sb.child_rule("FunBody")?;
    if sb.child_rule("TypeConstraint").is_some() || (is_rec && name_if_alone.is_none()) {
        return None;
    }
    Some(ParamCalls {
        body,
        allow_earlier: name_if_alone.is_some(),
        recursive_name: if is_rec { name_if_alone } else { None },
    })
}

/// The labels of the arguments of `name` in `body`, when `body` only calls it, always with the
/// same ones, and some argument has a label.
fn labels_of_calls(name: &str, body: &CstNode) -> Option<Vec<ParamLabel>> {
    fn visit(name: &str, node: &CstNode, calls: &mut Vec<Vec<ParamLabel>>) -> bool {
        let is_it = |n: &CstNode| n.collect_text().trim() == name;
        match node.kind.as_str() {
            "AppCore" => {
                let args = node.child_rules("LabeledArg");
                if !args.is_empty()
                    && let Some(f) = node.child_rule("SimpleExpr")
                    && simple_expr_path(f).is_some_and(|p| p == [name])
                {
                    calls.push(args.iter().map(|a| label_of(a)).collect());
                    return args.into_iter().all(|a| visit(name, a, calls));
                }
            }
            // Another use, or another variable with the name.
            "ValLongident" | "ValIdent" if is_it(node) => return false,
            "LabeledArg" | "SimpleParamPattern"
                if node.child_rule("SimpleExpr").is_none()
                    && ["Lid", "PatternVar"]
                        .iter()
                        .any(|k| node.child_rule(k).is_some_and(is_it)) =>
            {
                return false;
            }
            "RecordExprField" | "RecordPatField"
                if node.child_rule("Expr").is_none()
                    && node.child_rule("Pattern").is_none()
                    && node.child_rule("LabelLongident").is_some_and(is_it) =>
            {
                return false;
            }
            _ => {}
        }
        node.children.iter().all(|c| visit(name, c, calls))
    }
    let mut calls = Vec::new();
    if !visit(name, body, &mut calls) {
        return None;
    }
    let first = calls.first()?.clone();
    let has_label = first.iter().any(|l| *l != ParamLabel::Plain);
    let no_option = !first.iter().any(|l| matches!(l, ParamLabel::Optional(_)));
    (has_label && no_option && calls.iter().all(|c| *c == first)).then_some(first)
}

/// How to write a call of a function with the labels of `f`, for the messages: the parameters
/// and the arguments.
pub(crate) fn written_call(f: &Signature) -> (String, String) {
    let mut names = ["x", "y", "z", "u", "v", "w"]
        .into_iter()
        .filter(|n| f.params.iter().all(|(l, _)| l.name() != Some(*n)));
    let (mut params, mut args) = (Vec::new(), Vec::new());
    for (label, _) in &f.params {
        if matches!(label, ParamLabel::Optional(_)) {
            continue;
        }
        let name = names.next().unwrap_or("x");
        params.push(name.to_owned());
        args.push(match label {
            ParamLabel::Labelled(l) => format!("~{l}:{name}"),
            _ => name.to_owned(),
        });
    }
    (params.join(" "), args.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoNames;

    impl Names for NoNames {
        fn local(&self, _: &str) -> Option<LabelType> {
            None
        }
        fn value(&self, _: &[String]) -> Option<LabelType> {
            None
        }
        fn type_named(&self, _: &[String]) -> LabelType {
            LabelType::Data
        }
        fn field(&self, _: &[String]) -> LabelType {
            LabelType::Unknown
        }
        fn is_redefined(&self, _: &str) -> bool {
            false
        }
        fn settle(&self, ty: LabelType) -> LabelType {
            ty
        }
    }

    fn label(text: &str) -> ParamLabel {
        match text.split_at(1) {
            ("~", name) => ParamLabel::Labelled(name.to_owned()),
            ("?", name) => ParamLabel::Optional(name.to_owned()),
            _ => ParamLabel::Plain,
        }
    }

    fn signature(params: &[&str], end: LabelType) -> Signature {
        let params = params.iter().map(|p| (label(p), LabelType::Unknown));
        Signature {
            params: params.collect(),
            end,
        }
    }

    fn fills(params: &[&str], end: LabelType, args: &[&str]) -> Result<Vec<Fill>, Misfit> {
        let args: Vec<ParamLabel> = args.iter().map(|a| label(a)).collect();
        plan(&signature(params, end), &args, false).map(|p| p.fills)
    }

    #[test]
    fn adr0314_i1_arguments_go_to_their_labels() {
        use Fill::{Absent, Arg, Later, Some};
        let data = || LabelType::Data;
        assert_eq!(
            fills(&["~a", "~b"], data(), &["~b", "~a"]),
            Ok(vec![Arg(1), Arg(0)])
        );
        assert_eq!(
            fills(&["~a", "~b"], data(), &["_", "_"]),
            Ok(vec![Arg(0), Arg(1)])
        );
        assert_eq!(
            fills(&["~a", "~b"], data(), &["~b"]),
            Ok(vec![Later, Arg(0)])
        );
        assert_eq!(
            fills(&["?x", "_"], data(), &["_"]),
            Ok(vec![Absent, Arg(0)])
        );
        assert_eq!(
            fills(&["?x", "_"], data(), &["_", "~x"]),
            Ok(vec![Some(1), Arg(0)])
        );
        assert_eq!(
            fills(&["?x", "_"], data(), &["?x", "_"]),
            Ok(vec![Arg(0), Arg(1)])
        );
        // Not all the arguments: the labels count.
        assert_eq!(fills(&["~a", "_"], data(), &["_"]), Ok(vec![Later, Arg(0)]));
    }

    #[test]
    fn adr0314_i4_arguments_that_do_not_fit() {
        let (data, var) = (LabelType::Data, LabelType::Var);
        assert_eq!(
            fills(&["~a", "~b"], data.clone(), &["~c", "~a"]),
            Err(Misfit::NoParameter(0))
        );
        assert_eq!(
            fills(&["~a", "~b"], data, &["?a", "~b"]),
            Err(Misfit::NotOptional(0))
        );
        assert_eq!(
            fills(&["~f", "_"], var, &["_", "_"]),
            Err(Misfit::MayReturnFunction)
        );
        assert_eq!(
            fills(&[], LabelType::Unknown, &["~a"]),
            Err(Misfit::LabelsUnknown(0))
        );
    }

    #[test]
    fn adr0314_i5_functions_fit_the_same_labels() {
        let fit_of = |f: &[&str], place: &[&str]| {
            let (f, place) = (
                signature(f, LabelType::Data),
                signature(place, LabelType::Data),
            );
            fit(&f, &place, &NoNames)
        };
        assert_eq!(fit_of(&["~a", "_"], &["~a", "_"]), Fit::Same);
        assert_eq!(
            fit_of(&["?x", "_"], &["_"]),
            Fit::WithoutOptional(vec![true, false])
        );
        assert_eq!(fit_of(&["~a", "_"], &[]), Fit::Lost);
        assert_eq!(fit_of(&["~a", "~b"], &["~a"]), Fit::Lost);
        assert_eq!(
            fit_of(&["~b", "~a"], &["~a", "~b"]),
            Fit::Differs(label("~b"), label("~a"))
        );
    }
}
