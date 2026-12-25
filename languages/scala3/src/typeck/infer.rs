//! The types of the expressions of a program, found before the lowering (ADR 0305, 2).
//!
//! The inference sends the written types into the expressions and finds the others from the
//! expressions. It never reports an error: a type that it does not find is
//! [`Ty::Undetermined`]. The names of the classes in the types are their symbols.

use super::decls::{Decls, Sig, object_type};
use super::{collect_direct_placeholders, is_underscore};
use crate::classes::ClassKind;
use crate::lower::{
    LowerCtx, any_kind, collect_list_nodes, find_token_kind, fun_params, has_kw, has_symbol,
    is_assign_op, match_cases, named_value, node_id_text, qualified_this, scala_op_spec, top_stats,
};
use mimoid_lang_common::ast_kit::fold_infix;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::infer::{
    DataCase, DataType, Display, Inference, Place, TypeTable, UndeterminedPlace, is_determined,
    place_of,
};
use mimoid_lang_common::names::{NameEnv, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::{Subst, Ty, unify};
use std::collections::BTreeMap;
use std::rc::Rc;

/// The bodies whose types are not written can need each other; each pass finds at least one.
const MAX_PASSES: usize = 20;
/// A class can extend itself with ever larger arguments.
const MAX_ANCESTORS: usize = 500;

/// Recorded for `x: T` in a pattern whose value always is a `T`.
pub(crate) const ALWAYS: &str = "%always";
/// Recorded for `x: T` in a pattern whose value is a `T` or `null`.
pub(crate) const NOT_NULL: &str = "%notnull";

#[derive(Debug, Clone)]
pub(super) enum Local {
    Value(Ty),
    Def(Sig),
}

pub(super) enum Frame {
    Locals(BTreeMap<String, Local>),
    /// The members of the class or the object with this name in [`Decls::classes`].
    Class(String),
}

pub(super) struct Infer {
    /// The scopes and the imports of the current file.
    pub ctx: LowerCtx,
    pub decls: Decls,
    /// Whether the walk reads the declarations.
    pub collecting: bool,
    /// Whether the pass found a type of a body.
    pub changed: bool,
    pub frames: Vec<Frame>,
    /// The written type of the result of the current `def`.
    pub result: Option<Ty>,
    table: TypeTable,
    placeholders: BTreeMap<Place, Ty>,
}

/// Infer the types of the program `csts`.
pub(crate) fn infer(_: &[SourceText], csts: &[CstNode], env: &NameEnv) -> Inference {
    let Some(library) = crate::stdlib::library_csts().filter(|_| !csts.is_empty()) else {
        return Inference::default();
    };
    infer_files(library, csts, 0, &Rc::new(crate::stdlib::merge_env(env)))
}

/// Infer the types of the embedded library, whose names `env` has.
pub(crate) fn infer_library(env: &NameEnv) -> Inference {
    crate::stdlib::library_csts().map_or_else(Inference::default, |library| {
        let base = crate::stdlib::STDLIB_INPUT_BASE;
        infer_files(&[], library, base, &Rc::new(env.clone()))
    })
}

/// Infer the types of `csts`, whose indexes start at `base` and which use `library`.
fn infer_files(library: &[CstNode], csts: &[CstNode], base: usize, env: &Rc<NameEnv>) -> Inference {
    let context = |cst: &CstNode, index: usize| LowerCtx::for_names(index, env.clone(), cst);
    let mut contexts: Vec<LowerCtx> = csts
        .iter()
        .zip(base..)
        .map(|(c, i)| context(c, i))
        .collect();
    let mut this = Infer {
        ctx: context(&csts[0], base),
        decls: Decls::default(),
        collecting: true,
        changed: false,
        frames: Vec::new(),
        result: None,
        table: TypeTable::default(),
        placeholders: BTreeMap::new(),
    };
    for (cst, i) in library.iter().zip(crate::stdlib::STDLIB_INPUT_BASE..) {
        this.ctx = context(cst, i);
        this.unit(cst);
    }
    for (cst, ctx) in csts.iter().zip(&mut contexts) {
        std::mem::swap(&mut this.ctx, ctx);
        this.unit(cst);
        std::mem::swap(&mut this.ctx, ctx);
    }
    this.collecting = false;
    let mut tables = Vec::new();
    for _ in 0..MAX_PASSES {
        this.changed = false;
        tables.clear();
        for (cst, ctx) in csts.iter().zip(&mut contexts) {
            std::mem::swap(&mut this.ctx, ctx);
            this.unit(cst);
            std::mem::swap(&mut this.ctx, ctx);
            tables.push(std::mem::take(&mut this.table));
        }
        if !this.changed {
            break;
        }
    }
    Inference {
        tables,
        data: this.data(),
        ..Inference::default()
    }
}

fn con(name: &str) -> Ty {
    Ty::con(name)
}

pub(crate) fn tuple(items: Vec<Ty>) -> Ty {
    Ty::apps(Ty::Con(format!("_Tuple{}", items.len())), items)
}

/// The class of the integers without a bound.
pub(crate) const BIG_INT: &str = "scala__BigInt";
pub(crate) const RANGE: &str = "scala__Range";
pub(crate) const VECTOR: &str = "scala__Vector";

/// The type of the elements of a collection.
pub(crate) fn element_of(ty: &Ty) -> Option<Ty> {
    let (head, args) = ty.spine();
    match (head.head_con()?, &args[..]) {
        (RANGE, _) => Some(con("Int")),
        ("List" | "Option" | VECTOR, [item]) => Some((*item).clone()),
        _ => None,
    }
}

/// The class of what `flatMap` of a collection of the type `ty` makes, if its function can give
/// any collection.
pub(crate) fn flat_map_class(ty: &Ty) -> Option<&'static str> {
    match ty.head_con()? {
        "List" | "scala__ListFilter" => Some("List"),
        RANGE | VECTOR | "scala__RangeFilter" | "scala__VectorFilter" => Some(VECTOR),
        _ => None,
    }
}

/// The order of the numeric types: a value is converted to the types with higher ranks.
fn rank(ty: &Ty) -> Option<u8> {
    let Ty::Con(name) = ty else {
        return None;
    };
    Some(match name.as_str() {
        "Byte" => 1,
        "Short" | "Char" => 2,
        "Int" => 3,
        "Long" => 4,
        "Float" => 5,
        "Double" => 6,
        _ => return None,
    })
}

pub(crate) fn is_integral(ty: &Ty) -> bool {
    rank(ty).is_some_and(|r| r <= 4)
}

pub(crate) fn is_real(ty: &Ty) -> bool {
    rank(ty).is_some_and(|r| r > 4)
}

/// The type of an arithmetic operation of two numbers.
pub(crate) fn promoted(l: &Ty, r: &Ty) -> Option<Ty> {
    Some(con(match rank(l)?.max(rank(r)?) {
        6 => "Double",
        5 => "Float",
        4 => "Long",
        _ => "Int",
    }))
}

/// The types whose values the lowering knows, by the name in a program.
fn builtin_type(name: &str) -> Option<&'static str> {
    const NAMES: [&str; 14] = [
        "Int", "Long", "Short", "Byte", "Char", "Boolean", "Double", "Float", "String", "Unit",
        "Null", "Nothing", "List", "Option",
    ];
    match name {
        "Array" => Some("Array"),
        "Any" | "AnyRef" | "AnyVal" | "Matchable" | "Object" | "Product" | "Serializable" => {
            Some("Any")
        }
        "Tuple2" | "_Tuple2" => Some("_Tuple2"),
        "Tuple3" | "_Tuple3" => Some("_Tuple3"),
        "Tuple4" | "_Tuple4" => Some("_Tuple4"),
        _ => NAMES.into_iter().find(|n| *n == name),
    }
}

/// `ty` with `f` for its metavariables.
fn replace_metas(ty: &Ty, f: &Ty) -> Ty {
    match ty {
        Ty::Meta(_) => f.clone(),
        Ty::App(h, a) => Ty::app(replace_metas(h, f), replace_metas(a, f)),
        Ty::Pi { dom, cod, .. } => Ty::arrow(replace_metas(dom, f), replace_metas(cod, f)),
        t => t.clone(),
    }
}

/// The place of the types that the function `node` gets, if its parameters are not these.
pub(crate) fn parameters_of(node: &CstNode) -> Place {
    (node.span.start.offset, node.span.start.offset)
}

fn has_tuple_pattern(clause: &CstNode) -> bool {
    let mut pattern = clause.child_rule("Pattern");
    for kind in ["Pattern1", "Pattern2", "InfixPattern", "SimplePattern"] {
        pattern = pattern.and_then(|p| p.child_rule(kind));
    }
    pattern.is_some_and(|p| p.child_rule("TuplePatterns").is_some())
}

/// The parameters and the result of a function type.
fn uncurry(ty: &Ty) -> (Vec<Ty>, Ty) {
    let mut params = Vec::new();
    let mut cur = ty;
    while let Ty::Pi { dom, cod, .. } = cur {
        params.push((**dom).clone());
        cur = cod;
    }
    (params, cur.clone())
}

/// The item of an argument list, without the node around the list.
fn arguments(list: &CstNode) -> Vec<&CstNode> {
    match list.kind.as_str() {
        "ArgumentExprs" => list
            .children
            .iter()
            .find(|c| !c.is_token)
            .map_or_else(Vec::new, arguments),
        "ParArgumentExprs" => list
            .child_rule("ExprsInParens")
            .map_or_else(Vec::new, |e| e.child_rules("ExprInParens")),
        _ => vec![list],
    }
}

/// Whether an infix operator is a name with letters.
fn is_name(op: &str) -> bool {
    op.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '`')
}

/// Whether `sum` adds the elements of the type `ty`.
pub(crate) fn is_sum_type(ty: &Ty) -> bool {
    is_integral(ty) || is_real(ty) || *ty == con(BIG_INT)
}

/// `flatMap` for a function that gives any type, which becomes the result.
fn any_flat_map(sig: Sig) -> Sig {
    let given = Ty::Var("R".to_owned());
    let params = sig.lists.into_iter().next().unwrap_or_default();
    let element = match params.first().map(uncurry) {
        Some((params, _)) if params.len() == 1 => params[0].clone(),
        _ => Ty::Undetermined,
    };
    Sig {
        key: String::new(),
        tparams: vec!["R".to_owned()],
        lower: Vec::new(),
        lists: vec![vec![Ty::arrows(vec![element], given.clone())]],
        ret: Some(given),
    }
}

/// The collection of the class `class` that `flatMap` makes from collections of the type `ty`.
fn flat_mapped(class: &str, ty: &Ty) -> Ty {
    element_of(ty).map_or(Ty::Undetermined, |item| Ty::app(con(class), item))
}

/// Whether the types of the parameters of an argument come from its context.
fn is_lambda(item: &CstNode) -> bool {
    if item.kind == "ColonArgument" {
        return true;
    }
    if item.kind == "BlockExpr" {
        return item.child_rule("CaseClauses").is_some()
            || item
                .child_rule("BraceBlock")
                .is_some_and(|b| b.child_rule("LambdaStart").is_some());
    }
    let mut spans = Vec::new();
    collect_direct_placeholders(item, &mut spans);
    !spans.is_empty()
        || item
            .child_rule("Expr")
            .is_some_and(|e| e.child_rule("FunParams").is_some())
}

/// The numeric type of an argument that is a literal.
fn number_literal(item: &CstNode) -> Option<Ty> {
    let text = item.collect_text();
    let text = text.trim();
    let digits = text.strip_prefix('-').unwrap_or(text);
    if !digits.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        || !digits
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'))
        || item.find_all("InfixTail").len() + item.find_all("SimpleExprTail").len() > 0
    {
        return None;
    }
    literal_type(item)
}

fn literal_type(lit: &CstNode) -> Option<Ty> {
    let ends = |tok: &CstNode, c: [char; 2]| tok.text.ends_with(c);
    if let Some(tok) = find_token_kind(lit, "FloatingPointLiteral") {
        return Some(con(if ends(tok, ['f', 'F']) {
            "Float"
        } else {
            "Double"
        }));
    }
    if let Some(tok) = find_token_kind(lit, "IntegerLiteral") {
        return Some(con(if ends(tok, ['l', 'L']) { "Long" } else { "Int" }));
    }
    if find_token_kind(lit, "CharacterLiteral").is_some() {
        return Some(con("Char"));
    }
    if find_token_kind(lit, "StringLiteral").is_some() {
        return Some(con("String"));
    }
    match lit.collect_text().trim() {
        "true" | "false" => Some(con("Boolean")),
        "null" => Some(con("Null")),
        _ => None,
    }
}

/// What a name or a path means.
enum Callee {
    Sig(Sig),
    /// A function that the lowering knows by its name.
    Builtin(String),
}

impl Callee {
    fn value(ty: Ty) -> Self {
        Self::Sig(Sig::value(String::new(), Some(ty)))
    }
}

impl Infer {
    fn unit(&mut self, cst: &CstNode) {
        let stats = top_stats(cst);
        let package = crate::lower::package_path(&stats);
        let outer = self.ctx.enter_module(package, true);
        self.package(&stats);
        self.ctx.leave_module(outer);
    }

    fn record(&mut self, place: Place, ty: &Ty) {
        self.table.record(place, ty.clone());
    }

    /// Count an operation that is chosen by the type `ty`.
    fn operation(&mut self, node: &CstNode, operation: &str, ty: &Ty) {
        if !is_determined(ty) {
            self.table.undetermined.push(UndeterminedPlace {
                line: node.span.start.line,
                column: node.span.start.column,
                operation: operation.to_owned(),
                ty: ty.clone(),
                cause: String::new(),
            });
        }
    }

    pub(super) fn bind(&mut self, name: String, local: Local) {
        if let Some(Frame::Locals(locals)) = self.frames.last_mut() {
            locals.insert(name, local);
        }
    }

    /// `ty` without metavariables.
    pub(super) fn settled(&self, ty: &Ty) -> Ty {
        replace_metas(ty, &Ty::Undetermined)
    }

    /// `ty` with the symbols of its classes. A type that the lowering does not know is
    /// undetermined.
    pub(super) fn canonical(&self, ty: &Ty) -> Ty {
        match ty {
            Ty::Con(name) => self.class_type(name),
            Ty::App(head, arg) => match self.canonical(head) {
                Ty::Undetermined => Ty::Undetermined,
                head => Ty::app(head, self.canonical(arg)),
            },
            Ty::Pi { dom, cod, .. } => Ty::arrow(self.canonical(dom), self.canonical(cod)),
            t => t.clone(),
        }
    }

    fn class_type(&self, name: &str) -> Ty {
        let parts: Vec<String> = name.split('.').map(|p| p.trim().to_owned()).collect();
        let class = self.ctx.parent_class(&parts);
        if let Some(class) = &class
            && !class.starts_with("scala__")
        {
            return con(class);
        }
        let of_library = parts.len() == 1 || matches!(parts[0].as_str(), "scala" | "java");
        match parts.last().and_then(|n| builtin_type(n)) {
            Some(name) if of_library => con(name),
            _ => class.map_or(Ty::Undetermined, Ty::Con),
        }
    }

    // ---- Subtypes ------------------------------------------------------------------

    /// The type of the class `target` that `ty` extends.
    fn base_type(&self, ty: &Ty, target: &str) -> Option<Ty> {
        if ty.head_con()? == target {
            return Some(ty.clone());
        }
        let mut ancestors = self.ancestors(ty).into_iter();
        ancestors.find(|t| t.head_con() == Some(target))
    }

    /// Whether a value of the type `a` is one of the type `p`, whose metavariables `s` solves.
    /// The arguments of all types are read as covariant.
    fn conforms(&self, s: &mut Subst, a: &Ty, p: &Ty) -> bool {
        let (a, p) = (s.apply(a), s.apply(p));
        match (&a, &p) {
            (Ty::Undetermined, _) | (_, Ty::Undetermined) => true,
            (Ty::Con(n), _) if n == "Nothing" => true,
            (_, Ty::Con(n)) if n == "Any" => true,
            (Ty::Meta(_), _) | (_, Ty::Meta(_)) => unify(s, &a, &p).is_ok(),
            (Ty::Con(n), _) if n == "Null" => rank(&p).is_none(),
            (
                Ty::Pi { dom, cod, .. },
                Ty::Pi {
                    dom: want_dom,
                    cod: want_cod,
                    ..
                },
            ) => self.conforms(s, want_dom, dom) && self.conforms(s, cod, want_cod),
            _ => {
                let Some(target) = p.head_con() else {
                    return a == p;
                };
                let Some(base) = self.base_type(&a, target) else {
                    return false;
                };
                let (_, args) = base.spine();
                let (_, wanted) = p.spine();
                args.len() == wanted.len()
                    && args
                        .into_iter()
                        .zip(wanted)
                        .all(|(a, w)| self.conforms(s, a, w))
            }
        }
    }

    fn is_subtype(&self, a: &Ty, b: &Ty) -> bool {
        self.conforms(&mut Subst::new(), a, b)
    }

    /// Whether an argument of the type `a` can be given for a parameter of the type `p`.
    fn accepts(&self, s: &mut Subst, a: &Ty, p: &Ty) -> bool {
        let wanted = s.apply(p);
        if wanted == con("Unit") {
            return true;
        }
        match (rank(a), rank(&wanted)) {
            // A literal of the type `Int` can also be a `Char`.
            (Some(a), Some(w)) => a <= w || w <= 2 && a == 3,
            _ => self.conforms(s, a, &wanted),
        }
    }

    /// The type of the values of the types `a` and `b`.
    fn common(&self, a: Ty, b: Ty) -> Ty {
        if a == Ty::Undetermined || b == Ty::Undetermined {
            return Ty::Undetermined;
        }
        if a == b || self.is_subtype(&a, &b) {
            return b;
        }
        if self.is_subtype(&b, &a) {
            return a;
        }
        let ((ha, xs), (hb, ys)) = (a.spine(), b.spine());
        if ha == hb && xs.len() == ys.len() && !xs.is_empty() {
            let args = xs.into_iter().zip(ys);
            let args = args.map(|(x, y)| self.common(x.clone(), y.clone()));
            return Ty::apps(ha.clone(), args.collect());
        }
        self.ancestors(&a)
            .into_iter()
            .find(|t| !matches!(t, Ty::Con(n) if n == "Any") && self.is_subtype(&b, t))
            .unwrap_or(Ty::Undetermined)
    }

    /// The types that `ty` extends, each once, with a class before those that it extends.
    fn ancestors(&self, ty: &Ty) -> Vec<Ty> {
        let mut out = Vec::new();
        let mut open = vec![ty.clone()];
        while let Some(t) = open.pop() {
            if out.contains(&t) || out.len() > MAX_ANCESTORS {
                continue;
            }
            let (head, args) = t.spine();
            if let Some(class) = head.head_con().and_then(|n| self.decls.classes.get(n)) {
                let map = arguments_of(&class.params, &args);
                // The last parent is the first in the order of the members.
                open.extend(class.parents.iter().map(|p| p.subst_vars(&map)));
            }
            out.push(t);
        }
        out.remove(0);
        out
    }

    // ---- Members -------------------------------------------------------------------

    fn result_of(&self, sig: &Sig) -> Ty {
        sig.ret
            .clone()
            .or_else(|| self.decls.results.get(&sig.key).cloned())
            .unwrap_or(Ty::Undetermined)
    }

    /// The type of a definition that is used without arguments.
    fn value_of(&self, sig: &Sig) -> Ty {
        let lists = sig.lists.iter().flatten().cloned().collect();
        let ty = Ty::arrows(lists, self.result_of(sig));
        let unknown = sig.tparams.iter();
        ty.subst_vars(&unknown.map(|p| (p.clone(), Ty::Undetermined)).collect())
    }

    /// The member `name` of the class of `ty` or of its ancestors.
    fn class_member(&self, ty: &Ty, name: &str) -> Option<Sig> {
        self.own_member(ty, name).or_else(|| {
            let ancestors = self.ancestors(ty);
            ancestors.iter().find_map(|t| self.own_member(t, name))
        })
    }

    fn own_member(&self, ty: &Ty, name: &str) -> Option<Sig> {
        let (head, args) = ty.spine();
        let class = self.decls.classes.get(head.head_con()?)?;
        let own = match &class.module {
            Some(module) => self.decls.defs.get(&qualified_symbol(module, name)),
            None => match class.members.get(name) {
                Some(None) => return Some(Sig::value(String::new(), Some(Ty::Undetermined))),
                Some(own) => own.as_ref(),
                None => None,
            },
        };
        let mut map = arguments_of(&class.params, &args);
        own.map(|sig| {
            for own in &sig.tparams {
                map.remove(own);
            }
            Sig {
                key: String::new(),
                tparams: sig.tparams.clone(),
                lower: sig
                    .lower
                    .iter()
                    .map(|(p, t)| (p.clone(), t.subst_vars(&map)))
                    .collect(),
                lists: sig
                    .lists
                    .iter()
                    .map(|l| l.iter().map(|t| t.subst_vars(&map)).collect())
                    .collect(),
                ret: Some(self.result_of(sig).subst_vars(&map)),
            }
        })
    }

    fn member(&self, ty: &Ty, name: &str) -> Option<Sig> {
        if *ty == Ty::Undetermined {
            return None;
        }
        let value = |ty: Ty| Some(Sig::value(String::new(), Some(ty)));
        if let Some(sig) = self.class_member(ty, name) {
            return Some(sig);
        }
        let (head, args) = ty.spine();
        let head = head.head_con().unwrap_or_default();
        match (head, name) {
            ("List" | VECTOR, "sum") if is_sum_type(args[0]) => {
                return value(args[0].clone());
            }
            (_, "toString") => return value(con("String")),
            (_, "hashCode") => return value(con("Int")),
            (_, "equals") => return Some(Sig::function(vec![con("Any")], con("Boolean"))),
            ("String" | "Array", "length") => return value(con("Int")),
            ("String", "charAt") => return Some(Sig::function(vec![con("Int")], con("Char"))),
            (_, "toByte" | "toShort" | "toInt" | "toLong" | "toChar" | "toDouble" | "toFloat")
                if rank(ty).is_some() =>
            {
                return value(con(&name[2..]));
            }
            _ => {}
        }
        if head.starts_with("_Tuple")
            && let Some(index) = name.strip_prefix('_').and_then(|n| n.parse::<usize>().ok())
        {
            return value((*args.get(index.checked_sub(1)?)?).clone());
        }
        self.extension_member(ty, name)
    }

    fn extension_member(&self, ty: &Ty, name: &str) -> Option<Sig> {
        self.decls
            .extensions
            .iter()
            .filter(|e| e.name == name)
            .find_map(|e| {
                let mut s = Subst::new();
                let mut in_receiver = Vec::new();
                e.receiver.free_vars(&mut in_receiver);
                let map: BTreeMap<String, Ty> = in_receiver
                    .into_iter()
                    .filter(|v| e.sig.tparams.contains(v))
                    .map(|v| (v, s.fresh()))
                    .collect();
                if !self.conforms(&mut s, ty, &e.receiver.subst_vars(&map)) {
                    return None;
                }
                let rest = unsolved(ty);
                let solve = |t: &Ty| replace_metas(&s.apply(&t.subst_vars(&map)), &rest);
                Some(Sig {
                    key: String::new(),
                    tparams: e
                        .sig
                        .tparams
                        .iter()
                        .filter(|p| !map.contains_key(*p))
                        .cloned()
                        .collect(),
                    lower: e
                        .sig
                        .lower
                        .iter()
                        .map(|(p, t)| (p.clone(), solve(t)))
                        .collect(),
                    lists: e
                        .sig
                        .lists
                        .iter()
                        .map(|l| l.iter().map(solve).collect())
                        .collect(),
                    ret: Some(solve(&self.result_of(&e.sig))),
                })
            })
    }

    // ---- Names ---------------------------------------------------------------------

    /// What the longest start of `parts` that is a definition or an object means, with the
    /// number of the names in it.
    fn path(&self, parts: &[String], node: &CstNode) -> (Callee, usize) {
        for frame in self.frames.iter().rev() {
            match frame {
                Frame::Locals(locals) => match locals.get(&parts[0]) {
                    Some(Local::Value(ty)) => return (Callee::value(ty.clone()), 1),
                    Some(Local::Def(sig)) => return (Callee::Sig(sig.clone()), 1),
                    None => {}
                },
                Frame::Class(class) => {
                    let own = self.decls.classes.get(class).map(|c| c.own_type(class));
                    if let Some(sig) = own.and_then(|ty| self.class_member(&ty, &parts[0])) {
                        return (Callee::Sig(sig), 1);
                    }
                }
            }
        }
        let definition = |symbol: &str| match symbol.strip_prefix("scala__math__") {
            _ if symbol.strip_prefix(BIG_INT) == Some("__new") => {
                Callee::Builtin("BigInt".to_owned())
            }
            _ if symbol.strip_prefix(VECTOR) == Some("__new") => {
                Callee::Builtin("Vector".to_owned())
            }
            Some(name) => Callee::Builtin(format!("math.{name}")),
            None => match self.decls.defs.get(symbol) {
                Some(sig) => Callee::Sig(sig.clone()),
                None => Callee::value(Ty::Undetermined),
            },
        };
        if let Ok(Some(n)) = self.ctx.resolve_name(&parts[0], any_kind, node) {
            return (definition(&n.symbol), 1);
        }
        if let Some((n, used)) = self.ctx.resolve_qualified(parts, any_kind) {
            return (definition(&n.symbol), used);
        }
        for used in (1..=parts.len()).rev() {
            if let Some(module) = self.ctx.resolve_module_ref(&parts[..used]) {
                let symbol = qualified_symbol(&module, "");
                let own = object_type(symbol.strip_suffix("__").unwrap_or(&symbol));
                if self.decls.classes.contains_key(&own) {
                    // `List(1)` is a call of the object, which the lowering makes itself.
                    if own == "scala__collection__immutable__List$" {
                        return (Callee::Builtin("List".to_owned()), used);
                    }
                    return (Callee::value(Ty::Con(own)), used);
                }
            }
        }
        for used in 2..parts.len() {
            if let Some(ty) = crate::lower::constant_type(&parts[..used].join(".")) {
                return (Callee::value(ty), used);
            }
        }
        (Callee::Builtin(parts.join(".")), parts.len())
    }

    // ---- Calls ---------------------------------------------------------------------

    /// The type of `sig[targs](lists…)`.
    fn apply(&mut self, sig: &Sig, targs: &[Ty], lists: &[&CstNode], want: Option<&Ty>) -> Ty {
        let mut s = Subst::new();
        let map: BTreeMap<String, Ty> =
            sig.tparams.iter().map(|p| (p.clone(), s.fresh())).collect();
        // Whether the types of the arguments fit those of the parameters.
        let mut fits = true;
        let mut fits_plain = true;
        if targs.len() == sig.tparams.len() {
            for (param, arg) in sig.tparams.iter().zip(targs) {
                fits &= unify(&mut s, &map[param], arg).is_ok();
            }
        } else {
            fits &= targs.is_empty();
        }
        let ret = self.result_of(sig).subst_vars(&map);
        if let Some(want) = want
            && !map.is_empty()
            && targs.is_empty()
            && lists.len() == sig.lists.len()
            && is_determined(want)
            && ![con("Any"), con("Unit")].contains(want)
        {
            let mut trial = s.clone();
            if self.conforms(&mut trial, &ret, want) {
                s = trial;
            }
        }
        for (param, lower) in &sig.lower {
            if let Some(var) = map.get(param)
                && matches!(s.apply(var), Ty::Meta(_))
            {
                fits &= unify(&mut s, var, &lower.subst_vars(&map)).is_ok();
            }
        }
        let mut determined = true;
        for (params, list) in sig.lists.iter().zip(lists) {
            let items = arguments(list);
            let mut found = vec![Ty::Undetermined; items.len()];
            fits_plain &= items.len() == params.len();
            for lambdas in [false, true] {
                for (i, item) in items.iter().enumerate() {
                    if is_lambda(item) != lambdas {
                        continue;
                    }
                    let param = params.get(i).map(|p| p.subst_vars(&map));
                    let wanted = param.as_ref().map(|p| self.settled(&s.apply(p)));
                    found[i] = self.argument(item, wanted.as_ref());
                    let Some(param) = param else {
                        continue;
                    };
                    if !self.accepts(&mut s, &found[i], &param) {
                        if params[i].subst_vars(&map) == params[i] {
                            fits_plain = false;
                        } else {
                            fits = false;
                        }
                    }
                }
            }
            determined &= found
                .iter()
                .all(|t| is_determined(t) && *t != con("Nothing"));
        }
        let mut result = if !fits_plain {
            Ty::Undetermined
        } else if fits {
            let rest = if determined {
                con("Nothing")
            } else {
                Ty::Undetermined
            };
            replace_metas(&s.apply(&ret), &rest)
        } else {
            let unknown = map.keys().map(|p| (p.clone(), Ty::Undetermined)).collect();
            self.result_of(sig).subst_vars(&unknown)
        };
        if lists.len() < sig.lists.len() {
            let rest = sig.lists[lists.len()..].iter().flatten();
            let rest = rest.map(|p| self.settled(&s.apply(&p.subst_vars(&map))));
            result = Ty::arrows(rest.collect(), result);
        }
        for list in lists.iter().skip(sig.lists.len()) {
            result = self.apply_value(&result, list, want);
        }
        result
    }

    /// The type of `value(list)`.
    fn apply_value(&mut self, value: &Ty, list: &CstNode, want: Option<&Ty>) -> Ty {
        let items = arguments(list);
        if items.is_empty() && !matches!(value, Ty::Pi { .. }) {
            return value.clone();
        }
        let (head, args) = value.spine();
        let element = match (head.head_con(), &args[..]) {
            (Some("String"), []) => Some(con("Char")),
            (Some("Array" | "List"), [element]) => Some((*element).clone()),
            _ => None,
        };
        let sig = if let Some(element) = element {
            Sig::function(vec![con("Int")], element)
        } else if matches!(value, Ty::Pi { .. }) {
            let (mut params, ret) = uncurry(value);
            let rest = params.split_off(items.len().min(params.len()));
            Sig::function(params, Ty::arrows(rest, ret))
        } else if let Some(sig) = self.member(value, "apply") {
            sig
        } else {
            for item in items {
                self.argument(item, None);
            }
            return Ty::Undetermined;
        };
        self.apply(&sig, &[], &[list], want)
    }

    /// The type of `new ty(lists…)`.
    pub(super) fn construct(&mut self, ty: &Ty, lists: &[&CstNode], want: Option<&Ty>) -> Ty {
        let (head, args) = ty.spine();
        let class = head.head_con().and_then(|n| self.decls.classes.get(n));
        if let Some(class) = class {
            let sig = class.ctor.clone();
            let targs: Vec<Ty> = args.into_iter().cloned().collect();
            return if lists.is_empty() && sig.lists.iter().all(Vec::is_empty) {
                Ty::apps(head.clone(), targs)
            } else {
                self.apply(&sig, &targs, lists, want)
            };
        }
        for list in lists {
            for item in arguments(list) {
                self.argument(item, None);
            }
        }
        ty.clone()
    }

    fn argument(&mut self, item: &CstNode, want: Option<&Ty>) -> Ty {
        match item.kind.as_str() {
            "BlockExpr" => {
                let ty = self.block_expr(item, want);
                self.record(place_of(item), &ty);
                return ty;
            }
            "ColonArgument" => return self.colon_argument(item, want),
            "PrefixExpr" => {
                let ty = self.prefix(item, want);
                return self.adapt(item, ty, want);
            }
            _ => {}
        }
        if let Some(value) = item.child_rule("PostfixExpr") {
            let written = item.child_rule("Type").map(|t| self.parse(t));
            let found = self.postfix(value, written.as_ref());
            return written.unwrap_or(found);
        }
        if let Some((_, value)) = named_value(item) {
            return self.body(value, want);
        }
        item.child_rule("Expr")
            .map_or(Ty::Undetermined, |e| self.expr(e, want))
    }

    /// The type of `expr`, whose `_` at `places` are the parameters of a function.
    fn section(&mut self, expr: &CstNode, places: &[Place], want: Option<&Ty>) -> Ty {
        let (mut params, ret) = want.map_or((Vec::new(), Ty::Undetermined), uncurry);
        let items = self.untupled(expr, places.len(), &params);
        let gets = items.as_ref().map(|_| params.clone());
        params = items.unwrap_or(params);
        params.resize(places.len(), Ty::Undetermined);
        for (place, ty) in places.iter().zip(&params) {
            self.placeholders.insert(*place, ty.clone());
        }
        let found = self.expr(expr, Some(&ret));
        for place in places {
            self.placeholders.remove(place);
        }
        Ty::arrows(
            gets.unwrap_or(params),
            if ret == con("Unit") { ret } else { found },
        )
    }

    // ---- Functions -----------------------------------------------------------------

    /// The types of the elements of a tuple of `count`, if the function `node` with `count`
    /// parameters is used where a function gets the tuple `wanted`.
    fn untupled(&mut self, node: &CstNode, count: usize, wanted: &[Ty]) -> Option<Vec<Ty>> {
        let [one] = wanted else {
            return None;
        };
        let (head, items) = one.spine();
        if count < 2 || items.len() != count || !head.head_con()?.starts_with("_Tuple") {
            return None;
        }
        self.table.record(parameters_of(node), one.clone());
        Some(items.into_iter().cloned().collect())
    }

    /// The type of a function whose parameters `node` names and whose body `body` infers.
    fn function(
        &mut self,
        node: &CstNode,
        want: Option<&Ty>,
        body: impl FnOnce(&mut Self, Option<&Ty>) -> Ty,
    ) -> Ty {
        let (wanted, ret) = want.map_or((Vec::new(), Ty::Undetermined), uncurry);
        let mut locals = BTreeMap::new();
        let mut params = Vec::new();
        let written = fun_params(node);
        let items = self.untupled(node, written.len(), &wanted);
        let gets = items.as_ref().map(|_| wanted.clone());
        let wanted = items.unwrap_or(wanted);
        for (i, (name, written)) in written.into_iter().enumerate() {
            let ty = match written {
                Some(ty) => self.parse(ty),
                None => wanted.get(i).cloned().unwrap_or(Ty::Undetermined),
            };
            params.push(ty.clone());
            locals.insert(name, Local::Value(ty));
        }
        self.frames.push(Frame::Locals(locals));
        let found = body(self, Some(&ret));
        self.frames.pop();
        let params = gets.unwrap_or(params);
        Ty::arrows(params, if ret == con("Unit") { ret } else { found })
    }

    /// The type of `{ case … }`.
    fn case_function(&mut self, clauses: &[&CstNode], want: Option<&Ty>) -> Ty {
        let (mut params, ret) = want.map_or((Vec::new(), Ty::Undetermined), uncurry);
        let value = match params.len() {
            0 => {
                params.push(Ty::Undetermined);
                Ty::Undetermined
            }
            1 => params[0].clone(),
            _ => tuple(params.clone()),
        };
        // `A => B => C` has the same form as `(A, B) => C`, which only gets a tuple pattern.
        if params.len() > 1
            && let [first, ..] = clauses
            && clauses.iter().any(|c| has_tuple_pattern(c))
        {
            self.table.record(parameters_of(first), value.clone());
        }
        let found = self.clauses(clauses, &value, Some(&ret));
        Ty::arrows(params, if ret == con("Unit") { ret } else { found })
    }

    fn block_expr(&mut self, node: &CstNode, want: Option<&Ty>) -> Ty {
        if let Some(cases) = node.child_rule("CaseClauses") {
            return self.case_function(&case_clauses(cases), want);
        }
        let Some(brace) = node.child_rule("BraceBlock") else {
            return Ty::Undetermined;
        };
        let block = brace
            .child_rule("BraceStats")
            .and_then(|b| b.child_rule("Block"));
        let stats = block.map_or_else(Vec::new, block_stats);
        match brace
            .child_rule("LambdaStart")
            .map(|l| l.child_rule("FunParams"))
        {
            Some(Some(params)) => {
                self.function(params, want, |this, want| this.block(&stats, want))
            }
            Some(None) => Ty::Undetermined,
            None => self.block(&stats, want),
        }
    }

    fn colon_argument(&mut self, node: &CstNode, want: Option<&Ty>) -> Ty {
        let inside = |this: &mut Self, want: Option<&Ty>| {
            if let Some(cases) = node.child_rule("CaseClauses") {
                this.case_function(&case_clauses(cases), want)
            } else if let Some(clause) = node.child_rule("ExprCaseClause") {
                this.case_function(&[clause], want)
            } else if let Some(block) = node.child_rule("Block") {
                this.block(&block_stats(block), want)
            } else if let Some(body) = node.child_rule("Body") {
                this.body(body, want)
            } else {
                Ty::Undetermined
            }
        };
        match &node.child_rules("LambdaStart")[..] {
            [] => inside(self, want),
            [start] => match start.child_rule("FunParams") {
                Some(params) => self.function(params, want, inside),
                None => Ty::Undetermined,
            },
            _ => Ty::Undetermined,
        }
    }

    // ---- Statements ----------------------------------------------------------------

    pub(super) fn body(&mut self, node: &CstNode, want: Option<&Ty>) -> Ty {
        if let Some(block) = node
            .child_rule("IndentBlock")
            .and_then(|b| b.child_rule("Block"))
        {
            self.block(&block_stats(block), want)
        } else if let Some(cases) = node.child_rule("CaseClauses") {
            self.case_function(&case_clauses(cases), want)
        } else if let Some(expr) = node.child_rule("Expr") {
            self.expr(expr, want)
        } else if let Some(clause) = node.child_rule("ExprCaseClause") {
            self.case_function(&[clause], want)
        } else {
            Ty::Undetermined
        }
    }

    fn block(&mut self, stats: &[&CstNode], want: Option<&Ty>) -> Ty {
        let imports = self.ctx.imports.len();
        self.frames.push(Frame::Locals(BTreeMap::new()));
        self.declare_local_defs(stats);
        let mut value = con("Unit");
        for (i, stat) in stats.iter().enumerate() {
            if stat.child_rule("EndMarker").is_some() {
                continue;
            }
            value = con("Unit");
            if let Some(import) = stat.child_rule("Import") {
                // The lowering reports an import that it cannot resolve.
                let _ = self.ctx.push_import(import);
            } else if let Some(expr) = stat.child_rule("Expr") {
                let last = stats[i + 1..]
                    .iter()
                    .all(|s| s.child_rule("EndMarker").is_some());
                value = self.expr(expr, want.filter(|_| last));
            } else if let Some(def) = stat.child_rule("Def") {
                if let Some(pd) = def.child_rule("PatDef") {
                    for (name, ty) in self.value_definition(pd) {
                        self.bind(name, Local::Value(ty));
                    }
                } else if let Some(dd) = def.child_rule("DefDef") {
                    self.local_def(dd);
                }
            }
        }
        self.frames.pop();
        self.ctx.imports.truncate(imports);
        value
    }

    /// The type of the results of the clauses of a `match` or a `catch`.
    fn clauses(&mut self, clauses: &[&CstNode], value: &Ty, want: Option<&Ty>) -> Ty {
        let mut result = con("Nothing");
        if let Some(first) = clauses.first() {
            self.record(place_of_matched(first), value);
        }
        for clause in clauses {
            let mut vars = Vec::new();
            if let Some(pattern) = clause.child_rule("Pattern") {
                self.pattern(pattern, value, &mut vars);
            }
            let locals = vars.into_iter().map(|(n, t)| (n, Local::Value(t)));
            self.frames.push(Frame::Locals(locals.collect()));
            for guard in clause.child_rules("Guard") {
                if let Some(guard) = guard.child_rule("PostfixExpr") {
                    self.postfix(guard, None);
                }
            }
            let found = if let Some(body) = clause.child_rule("CaseBody") {
                let indented = body
                    .child_rule("IndentBlock")
                    .and_then(|b| b.child_rule("Block"));
                let mut stats = indented.map_or_else(Vec::new, block_stats);
                stats.extend(body.child_rule("Block").map_or_else(Vec::new, block_stats));
                self.block(&stats, want)
            } else if let Some(body) = clause.child_rule("Body") {
                self.body(body, want)
            } else {
                Ty::Undetermined
            };
            self.frames.pop();
            result = self.common(result, found);
        }
        result
    }

    // ---- Expressions ---------------------------------------------------------------

    pub(super) fn expr(&mut self, node: &CstNode, want: Option<&Ty>) -> Ty {
        let mut places = Vec::new();
        collect_direct_placeholders(node, &mut places);
        places.retain(|p| !self.placeholders.contains_key(p));
        if !places.is_empty() && !is_underscore(node) {
            let ty = self.section(node, &places, want);
            self.record(place_of(node), &ty);
            return ty;
        }
        let ty = if let (Some(params), Some(body)) =
            (node.child_rule("FunParams"), node.child_rule("Body"))
        {
            self.function(params, want, |this, want| this.body(body, want))
        } else if let Some(e1) = node.child_rule("Expr1") {
            self.expr1(e1, want)
        } else {
            Ty::Undetermined
        };
        self.record(place_of(node), &ty);
        ty
    }

    fn expr1(&mut self, e1: &CstNode, want: Option<&Ty>) -> Ty {
        if let Some(rest) = e1.child_rule("IfExpr").and_then(|i| i.child_rule("IfRest")) {
            return self.if_rest(rest, want);
        }
        if let Some(rest) = e1.child_rule("WhileRest") {
            if let Some(condition) = rest.child_rule("Expr") {
                self.expr(condition, None);
            }
            for body in rest.child_rules("Body") {
                self.body(body, None);
            }
            return con("Unit");
        }
        if e1.has_token("try") {
            let bodies = e1.child_rules("Body");
            let mut ty = bodies
                .first()
                .map_or(Ty::Undetermined, |b| self.body(b, want));
            if let Some(handler) = e1
                .child_rule("Catches")
                .and_then(|c| c.child_rule("CatchBody"))
            {
                let cases = handler
                    .child_rule("BlockExpr")
                    .or(handler.child_rule("IndentCases"))
                    .and_then(|c| c.child_rule("CaseClauses"))
                    .map(case_clauses)
                    .or_else(|| handler.child_rule("ExprCaseClause").map(|c| vec![c]))
                    .unwrap_or_default();
                let caught = self.clauses(&cases, &con("scala__Throwable"), want);
                ty = self.common(ty, caught);
            }
            if let Some(last) = bodies.get(1) {
                self.body(last, None);
            }
            return ty;
        }
        if e1.has_token("throw") || e1.has_token("return") {
            let result = self.result.clone().filter(|_| e1.has_token("return"));
            if let Some(body) = e1.child_rule("Body") {
                self.body(body, result.as_ref());
            }
            return con("Nothing");
        }
        let Some(value) = e1.child_rule("PostfixExpr") else {
            return Ty::Undetermined;
        };
        if let Some(body) = e1.child_rule("Body") {
            let target = self.postfix(value, None);
            self.body(body, Some(&target));
            return con("Unit");
        }
        let written = e1
            .child_rule("Ascription")
            .and_then(|a| a.child_rule("InfixType"))
            .map(|t| self.parse(t));
        match written {
            Some(ty) => {
                self.postfix(value, Some(&ty));
                ty
            }
            None => self.postfix(value, want),
        }
    }

    fn if_rest(&mut self, node: &CstNode, want: Option<&Ty>) -> Ty {
        let mut bodies = node.child_rules("Body").into_iter();
        match node.child_rule("Expr") {
            Some(condition) => {
                self.expr(condition, None);
            }
            None => {
                if let Some(condition) = bodies.next() {
                    self.body(condition, None);
                }
            }
        }
        let then = bodies
            .next()
            .map_or(Ty::Undetermined, |b| self.body(b, want));
        let Some(other) = node.child_rule("ElsePart") else {
            // Without `else`, the value is `()` or that of the branch.
            return if want == Some(&con("Unit")) {
                con("Unit")
            } else {
                self.common(then, con("Unit"))
            };
        };
        let other = other
            .child_rule("Body")
            .map_or(Ty::Undetermined, |b| self.body(b, want));
        self.common(then, other)
    }

    /// A number where `want` is a wider number is converted.
    fn adapt(&mut self, node: &CstNode, ty: Ty, want: Option<&Ty>) -> Ty {
        self.record(place_of(node), &ty);
        match want {
            Some(want) if is_integral(&ty) && *want == con(BIG_INT) => {
                self.record(place_of(node), want);
                self.table.record_conversion(place_of(node));
                want.clone()
            }
            Some(want) if is_integral(&ty) && is_real(want) => {
                self.record(place_of(node), want);
                self.table.record_conversion(place_of(node));
                want.clone()
            }
            Some(want) if rank(&ty) < rank(want) && rank(&ty).is_some() => want.clone(),
            _ => ty,
        }
    }

    pub(super) fn postfix(&mut self, node: &CstNode, want: Option<&Ty>) -> Ty {
        let ty = match node.child_rule("InfixExpr") {
            Some(infix) if node.child_rule("Id").is_none() => self.infix(infix, want),
            _ => Ty::Undetermined,
        };
        self.adapt(node, ty, want)
    }

    fn infix(&mut self, node: &CstNode, want: Option<&Ty>) -> Ty {
        let Some(first) = node.child_rule("PrefixExpr") else {
            return Ty::Undetermined;
        };
        let tails = node.child_rules("InfixTail");
        let matches = node.child_rules("MatchClause");
        if tails.is_empty() && matches.is_empty() {
            return self.prefix(first, want);
        }
        let operator = |tail: &CstNode| {
            tail.child_rule("InfixOp")
                .map(|op| op.collect_text().trim().to_owned())
                .unwrap_or_default()
        };
        // The elements of `a :: b :: xs` get the type of the list that the context needs.
        let list = want
            .filter(|w| w.head_con() == Some("List") && matches.is_empty())
            .filter(|_| tails.iter().all(|t| operator(t) == "::"));
        let element = list.and_then(|l| l.spine().1.first().copied());
        if matches.is_empty() && !tails.is_empty() && tails.iter().all(|t| is_name(&operator(t))) {
            return self.infix_calls(first, &tails);
        }
        let mut value = self.prefix(first, element);
        if element.is_some() {
            value = self.adapt(first, value, element);
        }
        let mut rest = Vec::new();
        for (i, tail) in tails.iter().enumerate() {
            let want = if i + 1 == tails.len() { list } else { element };
            let operand = if let Some(operand) = tail.child_rule("PrefixExpr") {
                let ty = self.prefix(operand, want);
                if want.is_some() {
                    self.adapt(operand, ty, want)
                } else {
                    ty
                }
            } else if let Some(operand) = tail.child_rule("ColonArgument") {
                self.colon_argument(operand, None)
            } else {
                Ty::Undetermined
            };
            rest.push((operator(tail), operand));
        }
        let assigns = rest.first().is_some_and(|(op, _)| is_assign_op(op));
        let first_op = assigns.then(|| rest.remove(0));
        let start = first_op
            .as_ref()
            .map_or_else(|| value.clone(), |(_, ty)| ty.clone());
        let mut pos = 0;
        let mut operations = Vec::new();
        let mut result = fold_infix(
            start,
            &rest,
            1,
            &mut pos,
            &scala_op_spec,
            &mut |l, op, r| {
                operations.push((op.to_owned(), l.clone(), r.clone()));
                self.binary(&l, op, &r)
            },
        );
        if let Some((op, _)) = first_op {
            operations.push((op[..op.len() - 1].to_owned(), value, result));
            result = con("Unit");
        }
        for (op, l, r) in operations {
            let pair = tuple(vec![l, r]);
            if op != "::" {
                self.operation(node, &op, &pair);
            }
        }
        for clause in matches {
            let cases = match_cases(clause).map_or_else(Vec::new, case_clauses);
            result = self.clauses(&cases, &result, want);
        }
        result
    }

    /// `l op r op r`, where all of `op` are names: calls of methods from the left.
    fn infix_calls(&mut self, first: &CstNode, tails: &[&CstNode]) -> Ty {
        let mut value = self.prefix(first, None);
        for tail in tails {
            let op = tail.child_rule("InfixOp").map(|o| o.collect_text());
            let op = op.unwrap_or_default();
            let op = op.trim().trim_matches('`');
            let operand =
                (tail.child_rule("PrefixExpr")).or_else(|| tail.child_rule("ColonArgument"));
            let Some(operand) = operand else {
                return Ty::Undetermined;
            };
            value = match self.member(&value, op) {
                Some(sig) if op == "flatMap" && flat_map_class(&value).is_some() => {
                    let class = flat_map_class(&value).unwrap_or_default();
                    let found = self.apply(&any_flat_map(sig), &[], &[operand], None);
                    flat_mapped(class, &found)
                }
                Some(sig) => self.apply(&sig, &[], &[operand], None),
                None => {
                    self.argument(operand, None);
                    if matches!(op, "eq" | "ne") {
                        con("Boolean")
                    } else {
                        Ty::Undetermined
                    }
                }
            };
        }
        value
    }

    fn binary(&self, l: &Ty, op: &str, r: &Ty) -> Ty {
        let is = |ty: &Ty, name: &str| *ty == con(name);
        match op {
            "::" => {
                let element = match r.spine() {
                    (Ty::Con(list), args) if list == "List" && args.len() == 1 => args[0].clone(),
                    _ => return Ty::Undetermined,
                };
                return Ty::app(con("List"), self.common(l.clone(), element));
            }
            "==" | "!=" | "&&" | "||" | "eq" | "ne" => return con("Boolean"),
            "+" if is(l, "String") || is(r, "String") => return con("String"),
            _ => {}
        }
        if let Some(ty) = promoted(l, r) {
            return match op {
                "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" => ty,
                "<<" | ">>" | ">>>" => promoted(l, l).unwrap_or(ty),
                "<" | "<=" | ">" | ">=" => con("Boolean"),
                _ => Ty::Undetermined,
            };
        }
        if is(r, BIG_INT) && is_integral(l) {
            return self.binary(r, op, r);
        }
        if is(l, "Boolean") && matches!(op, "&" | "|" | "^") {
            return con("Boolean");
        }
        match self.member(l, op) {
            Some(sig) if sig.tparams.is_empty() => self.result_of(&sig),
            _ if is(l, "String") && matches!(op, "<" | "<=" | ">" | ">=") => con("Boolean"),
            _ => Ty::Undetermined,
        }
    }

    fn prefix(&mut self, node: &CstNode, want: Option<&Ty>) -> Ty {
        let Some(simple) = node.child_rule("SimpleExpr") else {
            return Ty::Undetermined;
        };
        let ty = match node.child_rule("PrefixOperator") {
            None => self.simple(simple, want),
            Some(op) => {
                let ty = self.simple(simple, None);
                self.operation(node, op.collect_text().trim(), &ty);
                match op.collect_text().trim() {
                    "!" => con("Boolean"),
                    "-" if ty == con(BIG_INT) => ty,
                    _ => promoted(&ty, &ty).unwrap_or(Ty::Undetermined),
                }
            }
        };
        self.record(place_of(node), &ty);
        ty
    }

    /// A simple expression: a start, and the members, the arguments and the matches after it.
    fn simple(&mut self, node: &CstNode, want: Option<&Ty>) -> Ty {
        let Some(start) = node.child_rule("SimpleExpr0") else {
            return Ty::Undetermined;
        };
        let tails = node.child_rules("SimpleExprTail");
        let from = start.span.start.offset;
        let member_name = |tail: &CstNode| {
            tail.child_rule("Id")
                .filter(|_| tail.has_token("."))
                .map(node_id_text)
        };
        let mut i = 0;
        // The class that the called `flatMap` makes.
        let mut flat_map = None;
        let mut callee = if let Some(name) = plain_name(start) {
            let mut parts = vec![name];
            parts.extend(tails.iter().map_while(|t| member_name(t)));
            let (callee, used) = self.path(&parts, start);
            i = used - 1;
            callee
        } else {
            let last = tails.is_empty();
            let ty = self.start(start, want.filter(|_| last));
            Callee::value(ty)
        };
        loop {
            let mut targs = Vec::new();
            while let Some(args) = tails.get(i).and_then(|t| t.child_rule("ExprTypeArgs")) {
                targs.extend(
                    args.find_all("TypeArg")
                        .into_iter()
                        .filter_map(|a| a.child_rule("Type"))
                        .map(|t| self.parse(t)),
                );
                i += 1;
            }
            let expected = match &callee {
                Callee::Sig(sig) => sig.lists.len().max(1),
                Callee::Builtin(_) => 1,
            };
            let lists: Vec<&CstNode> = tails[i.min(tails.len())..]
                .iter()
                .map_while(|t| {
                    t.child_rule("ArgumentExprs")
                        .or_else(|| t.child_rule("ColonArgument"))
                })
                .take(expected)
                .collect();
            // `e.getMessage()`: a member of Java takes `()`, though the embedded library declares it
            // without parameters.
            let java_member = match &callee {
                Callee::Sig(sig) if sig.lists.is_empty() && i > 0 => Some(self.value_of(sig))
                    .filter(|ty| {
                        *ty == con("String")
                            && lists.first().is_some_and(|l| arguments(l).is_empty())
                    }),
                _ => None,
            };
            if let Callee::Sig(sig) = &callee
                && sig.lists.is_empty()
                && !lists.is_empty()
                && i > 0
                && java_member.is_none()
            {
                // The arguments are those of the value of the member.
                let value = self.value_of(sig);
                if value != Ty::Undetermined {
                    self.record((from, tails[i - 1].span.end.offset), &value);
                }
            }
            i += lists.len();
            let want = want.filter(|_| i >= tails.len());
            let mut ty = match &callee {
                Callee::Sig(sig) if lists.is_empty() && targs.is_empty() => self.value_of(sig),
                Callee::Sig(_) if java_member.is_some() => java_member.unwrap_or(Ty::Undetermined),
                Callee::Sig(sig) => self.apply(&sig.clone(), &targs, &lists, want),
                Callee::Builtin(name) => self.builtin(&name.clone(), start, &targs, &lists, want),
            };
            if let Some(class) = flat_map.take() {
                ty = flat_mapped(class, &ty);
            }
            let end = match i {
                0 => start.span.end.offset,
                _ => tails[i - 1].span.end.offset,
            };
            self.record((from, end), &ty);
            let Some(tail) = tails.get(i) else {
                return ty;
            };
            i += 1;
            if let Some(name) = member_name(tail) {
                let list = tails.get(i).and_then(|t| t.child_rule("ArgumentExprs"));
                if name == "copy"
                    && let Some(list) = list
                    && let Some(sig) = self.copy_of(&ty, list)
                {
                    callee = Callee::Sig(sig);
                    continue;
                }
                if name == "substring" && ty == con("String") {
                    let count = list.map_or(0, |l| arguments(l).len());
                    callee = Callee::Sig(Sig::function(vec![con("Int"); count], con("String")));
                    continue;
                }
                callee = match self.member(&ty, &name) {
                    Some(sig) if name == "flatMap" && flat_map_class(&ty).is_some() => {
                        flat_map = flat_map_class(&ty);
                        Callee::Sig(any_flat_map(sig))
                    }
                    Some(sig) => Callee::Sig(sig),
                    None => Callee::value(Ty::Undetermined),
                };
                continue;
            }
            if tail.child_rule("MatchCases").is_some() {
                let cases = match_cases(tail).map_or_else(Vec::new, case_clauses);
                ty = self.clauses(&cases, &ty, want);
            } else if let Some(list) = tail
                .child_rule("ArgumentExprs")
                .or_else(|| tail.child_rule("ColonArgument"))
            {
                ty = self.apply_value(&ty, list, want);
            }
            callee = Callee::value(ty);
        }
    }

    /// The `copy` of the `case class` `ty` with the arguments `list`: a type parameter that only
    /// the fields of the arguments name can change.
    fn copy_of(&self, ty: &Ty, list: &CstNode) -> Option<Sig> {
        let (head, args) = ty.spine();
        let class = self.decls.classes.get(head.head_con()?)?;
        if class.kind != ClassKind::CaseClass || self.member(ty, "copy").is_some() {
            return None;
        }
        let fields = &class.cases.first()?.fields;
        let given: Vec<usize> = arguments(list)
            .iter()
            .enumerate()
            .map(|(i, item)| match named_value(item) {
                Some((name, _)) => fields.iter().position(|(f, _)| *f == name),
                None => (i < fields.len()).then_some(i),
            })
            .collect::<Option<_>>()?;
        let kept = |p: &String| {
            let mut rest = fields
                .iter()
                .enumerate()
                .filter(|(i, _)| !given.contains(i));
            let mentions = |t: &Ty| t.subst_vars(&BTreeMap::from([(p.clone(), con("Unit"))])) != *t;
            rest.any(|(_, (_, t))| mentions(t)) || !fields.iter().any(|(_, t)| mentions(t))
        };
        let mut map = arguments_of(&class.params, &args);
        map.retain(|p, _| kept(p));
        Some(Sig {
            tparams: (class.params.iter())
                .filter(|p| !map.contains_key(*p))
                .cloned()
                .collect(),
            lists: vec![
                given
                    .iter()
                    .map(|i| fields[*i].1.subst_vars(&map))
                    .collect(),
            ],
            ret: Some(class.own_type(head.head_con()?).subst_vars(&map)),
            ..Sig::default()
        })
    }

    /// The functions that the lowering knows by their names.
    fn builtin(
        &mut self,
        name: &str,
        node: &CstNode,
        targs: &[Ty],
        lists: &[&CstNode],
        want: Option<&Ty>,
    ) -> Ty {
        let items: Vec<&CstNode> = lists.iter().flat_map(|l| arguments(l)).collect();
        let element = |con: &str| {
            targs.first().cloned().or_else(|| {
                let (head, args) = want?.spine();
                (head.head_con() == Some(con) && args.len() == 1).then(|| args[0].clone())
            })
        };
        match name {
            "Nil" => return Ty::app(con("List"), con("Nothing")),
            "None" => return Ty::app(con("Option"), con("Nothing")),
            "Some" => {
                let wanted = element("Option");
                let found: Vec<Ty> = items
                    .iter()
                    .map(|i| self.argument(i, wanted.as_ref()))
                    .collect();
                let value = wanted.or_else(|| found.into_iter().next());
                return Ty::app(con("Option"), value.unwrap_or(Ty::Undetermined));
            }
            "BigInt" => {
                for item in items {
                    self.argument(item, None);
                }
                return con(BIG_INT);
            }
            "List" | "Array" | "scala.Array" | "Vector" => {
                let list = match name {
                    "List" => "List",
                    "Vector" => VECTOR,
                    _ => "Array",
                };
                let mut wanted = element(list);
                let literals: Option<Vec<Ty>> = items.iter().map(|i| number_literal(i)).collect();
                if wanted.is_none() {
                    // `List(1, 2.5)` has only `Double`s, but only if all are literals.
                    wanted = literals
                        .and_then(|l| l.into_iter().reduce(|a, b| promoted(&a, &b).unwrap_or(a)))
                        .filter(is_real);
                }
                let mut value = con("Nothing");
                for item in items {
                    let found = self.argument(item, wanted.as_ref());
                    value = self.common(value, found);
                }
                return Ty::app(con(list), wanted.unwrap_or(value));
            }
            _ => {}
        }
        let function = name.rsplit('.').next().unwrap_or(name);
        let of_math = matches!(
            name.strip_suffix(function),
            Some("math." | "scala.math." | "java.lang.Math." | "Math.")
        );
        let real = ["sqrt", "ceil", "floor"].contains(&function);
        let double = con("Double");
        let found: Vec<Ty> = items
            .iter()
            .map(|i| self.argument(i, (of_math && real).then_some(&double)))
            .collect();
        match (name, function, &found[..]) {
            (
                "println"
                | "Console.println"
                | "Predef.println"
                | "scala.Console.println"
                | "scala.Predef.println",
                _,
                _,
            ) => {
                for ty in &found {
                    self.operation(node, "println", ty);
                }
                con("Unit")
            }
            (_, "abs" | "max" | "min", [first, rest @ ..]) if of_math => rest
                .iter()
                .try_fold(first.clone(), |a, b| promoted(&a, b))
                .filter(|t| rank(t).is_some())
                .unwrap_or(Ty::Undetermined),
            (_, "round", [x]) if of_math => con(if *x == con("Float") { "Int" } else { "Long" }),
            (_, "PI" | "E" | "Pi", []) if of_math => double,
            (_, _, [_]) if of_math && real => double,
            _ => crate::lower::constant_type(name).unwrap_or(Ty::Undetermined),
        }
    }

    /// The type of the instance whose class is around the expression, or of the class `name`.
    fn this_type(&self, name: Option<&str>) -> Ty {
        let classes = self.frames.iter().rev().filter_map(|f| match f {
            Frame::Class(class) => Some(class),
            Frame::Locals(_) => None,
        });
        let wanted = name.map(|n| self.class_type(n));
        for class in classes {
            if wanted.as_ref().is_none_or(|w| *w == con(class)) {
                let own = self.decls.classes.get(class).map(|c| c.own_type(class));
                return own.unwrap_or(Ty::Undetermined);
            }
        }
        Ty::Undetermined
    }

    /// The start of a simple expression that is not a name.
    fn start(&mut self, node: &CstNode, want: Option<&Ty>) -> Ty {
        if let Some(ty) = self.placeholders.get(&place_of(node)) {
            return ty.clone();
        }
        if let Some(new) = node.child_rule("NewBody") {
            let app = new.child_rule("ConstrApp");
            let ty = app
                .and_then(|a| a.child_rule("SimpleType1"))
                .map_or(Ty::Undetermined, |t| self.parse(t));
            let lists = app.map_or_else(Vec::new, |a| a.child_rules("ParArgumentExprs"));
            let ty = self.construct(&ty, &lists, want);
            if new.child_rule("TemplateBody").is_some() {
                self.instance_body(&ty, new);
            }
            return ty;
        }
        if let Some(block) = node.child_rule("BlockExpr") {
            return self.block_expr(block, want);
        }
        if let Some(literal) = node.child_rule("Literal") {
            if let Some(string) = literal.child_rule("InterpolatedString") {
                self.interpolated(string);
                return con("String");
            }
            return literal_type(literal).unwrap_or(Ty::Undetermined);
        }
        if let Some(values) = node.child_rule("ExprsInParens") {
            let items = values.child_rules("ExprInParens");
            if let [item] = items[..] {
                return self.argument(item, want);
            }
            let wanted: Vec<Ty> = want
                .map(Ty::spine)
                .filter(|(_, args)| args.len() == items.len())
                .map_or_else(Vec::new, |(_, args)| args.into_iter().cloned().collect());
            let types = items.iter().enumerate();
            return tuple(
                types
                    .map(|(i, v)| self.argument(v, wanted.get(i)))
                    .collect(),
            );
        }
        if let Some(sr) = node.child_rule("SimpleRef") {
            if let Some(class) = qualified_this(sr) {
                return self.this_type(Some(&class));
            }
            if has_kw(sr, "this") {
                return self.this_type(None);
            }
            if has_kw(sr, "super")
                && let Some(name) = sr.child_rules("Id").last().map(|n| node_id_text(n))
            {
                let parents = self.ancestors(&self.this_type(None));
                let sig = parents.iter().find_map(|p| self.own_member(p, &name));
                // The arguments of a method follow, so its type is that of the function.
                return sig.map_or(Ty::Undetermined, |s| self.value_of(&s));
            }
            return Ty::Undetermined;
        }
        if has_symbol(node, "(") {
            con("Unit")
        } else {
            Ty::Undetermined
        }
    }

    fn interpolated(&mut self, node: &CstNode) {
        for escape in node.child_rules("IpEscape") {
            let ty = if let Some(brace) = escape.child_rule("BraceBlock") {
                let block = brace
                    .child_rule("BraceStats")
                    .and_then(|b| b.child_rule("Block"));
                self.block(&block.map_or_else(Vec::new, block_stats), None)
            } else {
                let text = escape.collect_text();
                match text.trim().strip_prefix('$') {
                    Some(name) if !name.is_empty() && !name.starts_with(['$', '"']) => {
                        match self.path(&[name.to_owned()], escape).0 {
                            Callee::Sig(sig) => self.value_of(&sig),
                            Callee::Builtin(name) => self.builtin(&name, escape, &[], &[], None),
                        }
                    }
                    _ => continue,
                }
            };
            self.operation(escape, "+", &ty);
            self.record(place_of(escape), &ty);
        }
    }

    // ---- Patterns ------------------------------------------------------------------

    fn pattern(&mut self, node: &CstNode, value: &Ty, vars: &mut Vec<(String, Ty)>) {
        for p1 in node.child_rules("Pattern1") {
            self.pattern1(p1, value, vars);
        }
    }

    fn pattern1(&mut self, node: &CstNode, value: &Ty, vars: &mut Vec<(String, Ty)>) {
        let mut ty = value.clone();
        if let Some(written) = node.child_rule("RefinedType") {
            ty = self.parse(written);
            let same = match (rank(value), rank(&ty)) {
                (None, None) => self.is_subtype(value, &ty),
                (a, b) => a == b && *value == ty,
            };
            if same && is_determined(value) && is_determined(&ty) && *value != con("Nothing") {
                let always = rank(value).is_some() || matches!(value, Ty::Con(n) if n == "Boolean");
                let test = if always { ALWAYS } else { NOT_NULL };
                self.record(place_of(written), &con(test));
            }
        }
        if let Some(var) = node.child_rule("PatVar") {
            vars.push((var.collect_text().trim().to_owned(), ty));
        } else if let Some(p2) = node.child_rule("Pattern2") {
            self.pattern2(p2, &ty, vars);
        }
    }

    pub(super) fn pattern2(&mut self, node: &CstNode, value: &Ty, vars: &mut Vec<(String, Ty)>) {
        if node.has_token("@")
            && let Some(name) = node.child_rule("Id").map(node_id_text)
        {
            vars.push((name, value.clone()));
        }
        let Some(infix) = node.child_rule("InfixPattern") else {
            return;
        };
        // `a :: b :: rest`: the lowering has no other infix pattern.
        let parts = infix.child_rules("SimplePattern");
        let element = match value.spine() {
            (Ty::Con(list), args) if list == "List" && args.len() == 1 => args[0].clone(),
            _ => Ty::Undetermined,
        };
        for (i, part) in parts.iter().enumerate() {
            let ty = if i + 1 == parts.len() {
                value
            } else {
                &element
            };
            self.simple_pattern(part, ty, vars);
        }
    }

    fn simple_pattern(&mut self, node: &CstNode, value: &Ty, vars: &mut Vec<(String, Ty)>) {
        if let Some(literal) = node.child_rule("Literal") {
            if is_real(value) && literal_type(literal).is_some_and(|t| is_integral(&t)) {
                self.record(place_of(literal), value);
                self.table.record_conversion(place_of(literal));
            }
            return;
        }
        let nested = |list: &'_ CstNode, item: &str| -> Vec<Option<CstNode>> {
            list.child_rules(item)
                .into_iter()
                .map(|i| i.child_rule("Pattern").cloned())
                .collect()
        };
        if let Some(items) = node.child_rule("TuplePatterns") {
            let items = nested(items, "TuplePattern");
            if let [Some(item)] = &items[..] {
                return self.pattern(item, value, vars);
            }
            let (head, args) = value.spine();
            let fits = head.head_con().is_some_and(|h| h.starts_with("_Tuple"))
                && args.len() == items.len();
            for (i, item) in items.iter().enumerate() {
                let ty = args.get(i).filter(|_| fits);
                let ty = ty.map_or(Ty::Undetermined, |t| (*t).clone());
                if let Some(item) = item {
                    self.pattern(item, &ty, vars);
                }
            }
            return;
        }
        let Some(name) = node.child_rule("SimplePattern1") else {
            return;
        };
        let mut parts: Vec<String> = name
            .child_rule("SimpleRef")
            .and_then(|s| s.child_rule("Id"))
            .map(node_id_text)
            .into_iter()
            .collect();
        parts.extend(name.child_rules("Id").into_iter().map(node_id_text));
        let arguments = node.child_rule("ArgumentPatterns");
        if let [var] = &parts[..]
            && arguments.is_none()
            && !var.starts_with(|c: char| c.is_ascii_uppercase())
        {
            vars.push((var.clone(), value.clone()));
            return;
        }
        let Some(items) = arguments.and_then(|a| a.child_rule("Patterns")) else {
            return;
        };
        let fields = if parts.is_empty() {
            Vec::new()
        } else {
            self.fields_of_pattern(&parts, value, node)
        };
        for (i, item) in nested(items, "PatternItem").iter().enumerate() {
            if let Some(item) = item {
                let ty = fields.get(i).cloned().unwrap_or(Ty::Undetermined);
                self.pattern(item, &ty, vars);
            }
        }
    }

    /// The types of the fields of a constructor in a pattern for a value of the type `value`.
    fn fields_of_pattern(&self, parts: &[String], value: &Ty, node: &CstNode) -> Vec<Ty> {
        let sig = match self.path(parts, node) {
            (Callee::Sig(sig), used) if used == parts.len() && sig.ret.is_some() => sig,
            (Callee::Builtin(name), _) if name == "Some" => {
                let (head, args) = value.spine();
                return if head.head_con() == Some("Option") {
                    args.into_iter().cloned().collect()
                } else {
                    Vec::new()
                };
            }
            _ => return Vec::new(),
        };
        let mut s = Subst::new();
        let map = sig.tparams.iter().map(|p| (p.clone(), s.fresh())).collect();
        if !self.conforms(&mut s, &self.result_of(&sig).subst_vars(&map), value) {
            return Vec::new();
        }
        let rest = unsolved(value);
        sig.lists
            .iter()
            .flatten()
            .map(|t| replace_metas(&s.apply(&t.subst_vars(&map)), &rest))
            .collect()
    }

    // ---- The values of the types ---------------------------------------------------

    /// How the values of each class are built. A class has the constructors of the classes
    /// that extend it.
    fn data(&self) -> BTreeMap<String, DataType> {
        let mut data: BTreeMap<String, DataType> = BTreeMap::new();
        for (name, class) in &self.decls.classes {
            let own = class.own_type(name);
            let mut ancestors = self.ancestors(&own);
            ancestors.insert(0, own);
            for ancestor in ancestors {
                let (head, args) = ancestor.spine();
                let Some((target, declared)) = head
                    .head_con()
                    .and_then(|h| self.decls.classes.get_key_value(h))
                else {
                    continue;
                };
                // The types of the fields over the parameters of the ancestor.
                let map: BTreeMap<String, Ty> = class
                    .params
                    .iter()
                    .map(|p| {
                        let at = args.iter().position(|a| **a == Ty::var(p));
                        let ty = at.and_then(|i| declared.params.get(i));
                        (p.clone(), ty.map_or(Ty::Undetermined, |t| Ty::var(t)))
                    })
                    .collect();
                let entry = data.entry(target.clone()).or_insert_with(|| DataType {
                    params: declared.params.clone(),
                    cases: Vec::new(),
                    display: Display::default(),
                });
                for case in &class.cases {
                    if entry.cases.iter().any(|c| c.symbol == case.symbol) {
                        continue;
                    }
                    entry.cases.push(DataCase {
                        name: case.name.clone(),
                        symbol: case.symbol.clone(),
                        tag: case.tag,
                        fields: case
                            .fields
                            .iter()
                            .map(|(n, t)| (n.clone(), t.subst_vars(&map)))
                            .collect(),
                    });
                }
            }
            if class.case_object
                && class.kind == ClassKind::Object
                && let Some(entry) = data.get_mut(name)
            {
                // A `case object` is written as its name.
                entry.display.has_own_text = true;
            }
        }
        data
    }
}

/// The place of the type of the value that the clauses starting with `first` match. No expression
/// is there.
pub(crate) fn place_of_matched(first: &CstNode) -> Place {
    let start = first.span.start.offset;
    (start, start)
}

/// What an unsolved type variable of a value of the type `ty` stands for: no value has its
/// type when the type is known.
fn unsolved(ty: &Ty) -> Ty {
    if is_determined(ty) {
        con("Nothing")
    } else {
        Ty::Undetermined
    }
}

/// The type parameters with their arguments.
fn arguments_of(params: &[String], args: &[&Ty]) -> BTreeMap<String, Ty> {
    let arg = |i: usize| match args.get(i) {
        Some(arg) if args.len() == params.len() => (*arg).clone(),
        _ => Ty::Undetermined,
    };
    params
        .iter()
        .enumerate()
        .map(|(i, p)| (p.clone(), arg(i)))
        .collect()
}

/// The name at the start of a simple expression, if it is one.
fn plain_name(start: &CstNode) -> Option<String> {
    let sr = start.child_rule("SimpleRef")?;
    let plain = sr.child_rule("ClassQualifier").is_none()
        && qualified_this(sr).is_none()
        && !has_kw(sr, "this")
        && !has_kw(sr, "super");
    sr.child_rule("Id").filter(|_| plain).map(node_id_text)
}

fn block_stats(block: &CstNode) -> Vec<&CstNode> {
    let mut stats = Vec::new();
    collect_list_nodes(block, "BlockStat", "BlockMore", "Block", &mut stats);
    stats
}

fn case_clauses(cases: &CstNode) -> Vec<&CstNode> {
    let mut clauses = Vec::new();
    collect_list_nodes(cases, "CaseClause", "CaseMore", "CaseClauses", &mut clauses);
    clauses
}
