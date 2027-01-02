//! The types of the expressions of a program, found before the lowering (ADR 0305, 2).
//!
//! The inference sends the written types into the expressions and finds the others from the
//! expressions. It never reports an error: a type that it does not find is
//! [`Ty::Undetermined`]. The names of the classes in the types are their symbols.

use super::decls::{Decls, Sig, by_name, object_type};
use super::{collect_direct_placeholders, is_underscore};
use crate::classes::ClassKind;
use crate::lower::{
    LowerCtx, any_kind, collect_list_nodes, find_token_kind, fun_params, has_kw, has_symbol,
    is_assign_op, match_cases, named_value, node_id_text, qualified_this, scala_op_spec, top_stats,
};
use mimoid_lang_common::ast_kit::fold_infix;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::infer::{
    DataCase, DataType, Display, Inference, Overload, Place, TypeTable, UndeterminedPlace,
    is_determined, place_of,
};
use mimoid_lang_common::names::{NameEnv, qualified_symbol};
use mimoid_lang_common::peghs::{CstNode, unsupported_expression};
use mimoid_lang_common::types::{Subst, Ty, unify};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::OnceLock;

/// The bodies whose types are not written can need each other; each pass finds at least one.
const MAX_PASSES: usize = 20;
/// A class can extend itself with ever larger arguments.
const MAX_ANCESTORS: usize = 500;

/// Recorded for `x: T` in a pattern whose value always is a `T`.
pub(crate) const ALWAYS: &str = "%always";
/// Recorded for `x: T` in a pattern whose value is a `T` or `null`.
pub(crate) const NOT_NULL: &str = "%notnull";
/// Recorded with a type for a pattern of that type whose value is an `Any`.
pub(crate) const UNBOX: &str = "%unbox";
/// Recorded with its type for a literal pattern whose value is an `Any`.
pub(crate) const EQUALS: &str = "%equals";
/// The context of an expression that can have any type, whose value keeps its form.
const FREE: &str = "%free";

#[derive(Debug, Clone)]
pub(super) enum Local {
    Value(Ty),
    Def(Sig),
}

pub(super) enum Frame {
    Locals(BTreeMap<String, Local>),
    /// The members of the class or the object with this name in [`Decls::classes`].
    Class(Ty),
}

/// The type parameters that each function needs, with their places in its list.
type Needs = BTreeMap<String, BTreeSet<(usize, String)>>;

/// A definition with type parameters.
pub(super) enum Owner {
    /// A function with the symbol `key`.
    Def {
        key: String,
        params: Vec<String>,
        /// The method that a class can override, by this one or with it.
        overridden: Option<String>,
    },
    /// A class whose instances keep the types that `key`, the function that makes them, gets.
    Class { key: String, params: Vec<String> },
    /// A `case class` or an `enum`, whose methods get the types.
    Data { params: Vec<String> },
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
    /// The keys of the values that are constants of the type `Int`.
    pub constants: BTreeSet<String>,
    /// The definitions around the expression, outermost first.
    pub owners: Vec<Owner>,
    is_library: bool,
    /// The type parameters that each definition needs when it runs (ADR 0305, 4).
    needs: Needs,
    /// The type arguments that the last [`Self::apply`] found.
    solved: BTreeMap<String, Ty>,
    /// The number of the values that cannot get the form that their context needs.
    stops: usize,
    placeholders: BTreeMap<Place, Ty>,
    /// What the last [`Self::apply`] of an overloaded function found.
    chosen: Option<Overload>,
}

/// Infer the types of the program `csts`.
pub(crate) fn infer(sources: &[SourceText], csts: &[CstNode], env: &NameEnv) -> Inference {
    let Some(library) = crate::stdlib::library_csts() else {
        return Inference::default();
    };
    let env = Rc::new(crate::stdlib::merge_env(env));
    if !csts.is_empty() {
        return infer_files(library, csts, 0, &env, library_needs());
    }
    if sources.is_empty() {
        return Inference::default();
    }
    let Ok(parsed): Result<Vec<CstNode>, String> = sources
        .iter()
        .map(|s| crate::lower::parse(&s.text))
        .collect()
    else {
        return Inference::default();
    };
    infer_files(library, &parsed, 0, &env, library_needs())
}

/// Infer the types of the embedded library, whose names `env` has.
pub(crate) fn infer_library(env: &NameEnv) -> Inference {
    crate::stdlib::library_csts().map_or_else(Inference::default, |library| {
        let base = crate::stdlib::STDLIB_INPUT_BASE;
        infer_files(&[], library, base, &Rc::new(env.clone()), BTreeMap::new())
    })
}

/// The types that the functions of the embedded library need.
fn library_needs() -> Needs {
    static NEEDS: OnceLock<BTreeMap<String, Vec<String>>> = OnceLock::new();
    let needs =
        NEEDS.get_or_init(|| infer_library(&crate::stdlib::merge_env(&NameEnv::default())).needs);
    let sets = needs.iter();
    sets.map(|(f, params)| (f.clone(), params.iter().cloned().enumerate().collect()))
        .collect()
}

/// Infer the types of `csts`, whose indexes start at `base` and which use `library`.
fn infer_files(
    library: &[CstNode],
    csts: &[CstNode],
    base: usize,
    env: &Rc<NameEnv>,
    needs: Needs,
) -> Inference {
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
        constants: BTreeSet::new(),
        owners: Vec::new(),
        is_library: library.is_empty() && base > 0,
        needs,
        solved: BTreeMap::new(),
        stops: 0,
        placeholders: BTreeMap::new(),
        chosen: None,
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
        this.need_types_of_parents();
        if !this.changed {
            break;
        }
    }
    Inference {
        tables,
        data: this.data(),
        needs: (this.needs.into_iter())
            .map(|(f, params)| {
                (
                    f.replace('#', "__"),
                    params.into_iter().map(|(_, p)| p).collect(),
                )
            })
            .collect(),
        classes: (this.decls.classes.into_iter())
            .map(|(name, class)| (name, (class.params, class.parents)))
            .collect(),
        ..Inference::default()
    }
}

fn ty_mentions_var(ty: &Ty, name: &str) -> bool {
    match ty {
        Ty::Var(v) => v == name,
        Ty::App(f, a) => ty_mentions_var(f, name) || ty_mentions_var(a, name),
        Ty::Pi { dom, cod, .. } => ty_mentions_var(dom, name) || ty_mentions_var(cod, name),
        _ => false,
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
        "Seq" => Some("List"),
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
pub(super) fn replace_metas(ty: &Ty, f: &Ty) -> Ty {
    match ty {
        Ty::Meta(_) => f.clone(),
        Ty::App(h, a) => Ty::app(replace_metas(h, f), replace_metas(a, f)),
        Ty::Pi { dom, cod, .. } => Ty::arrow(replace_metas(dom, f), replace_metas(cod, f)),
        t => t.clone(),
    }
}

/// The symbol of the function that makes the instances of a class.
pub(crate) fn maker_of(class: &str) -> String {
    format!("{class}__new")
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

/// The parameters and the result of the function that the context `want` needs.
fn wanted_function(want: Option<&Ty>) -> (Vec<Ty>, Ty) {
    want.filter(|w| matches!(w, Ty::Pi { .. }))
        .map_or((Vec::new(), Ty::Undetermined), uncurry)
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

/// The argument lists at the start of `tails`.
fn argument_lists<'n>(tails: &[&'n CstNode]) -> impl Iterator<Item = &'n CstNode> {
    let lists = tails
        .iter()
        .skip_while(|t| t.child_rule("ExprTypeArgs").is_some());
    lists.map_while(|t| {
        t.child_rule("ArgumentExprs")
            .or_else(|| t.child_rule("ColonArgument"))
    })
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
        tparams: vec!["R".to_owned()],
        lists: vec![vec![Ty::arrows(vec![element], given.clone())]],
        has_default: false,
        ret: Some(given),
        ..Sig::default()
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

/// The tokens of `node`.
fn tokens(node: &CstNode) -> Vec<&CstNode> {
    if node.is_token {
        return Some(node)
            .filter(|n| !n.text.trim().is_empty())
            .into_iter()
            .collect();
    }
    node.children.iter().flat_map(tokens).collect()
}

/// The numeric type of the branches of the types `found`, whose `constants` of the type `Int` get
/// the one type of the others: `if b then 1 else 2.0` is a `Double`.
fn harmonized(found: &[Ty], constants: &[bool]) -> Option<Ty> {
    let mut others = found.iter().zip(constants).filter(|(_, l)| !**l);
    let (first, _) = others.next()?;
    let is_one = rank(first).is_some() && others.all(|(t, _)| t == first);
    (is_one && constants.contains(&true) && *first != con("Int")).then(|| first.clone())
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

    pub(super) fn record(&mut self, place: Place, ty: &Ty) {
        self.table.record(place, ty.clone());
    }

    /// Report a form that has no lowering.
    pub(super) fn unsupported(&mut self, node: &CstNode) {
        self.table.errors.push(unsupported_expression(node));
    }

    /// The arguments `lists` of a function `name` that is not known. The lowering stops at them
    /// when a function with this name takes arguments by name (ADR 0298).
    fn unknown_callee<'n>(&mut self, name: &str, lists: impl Iterator<Item = &'n CstNode>) {
        if self.decls.by_name.contains(name) {
            for item in lists.flat_map(arguments) {
                self.table.record_by_name(place_of(item), false);
            }
        }
    }

    /// Whether a call of `sig` may leave out arguments, whose defaults the lowering does not add.
    fn has_default(&self, sig: &Sig) -> bool {
        let method = sig.key.split_once('#').map(|(_, name)| name);
        sig.has_default || method.is_some_and(|name| self.decls.with_default.contains(name))
    }

    /// Whether the value of `sig` is one whose type is not known.
    fn is_unknown(&self, sig: &Sig) -> bool {
        sig.variants.is_empty() && sig.lists.is_empty() && self.value_of(sig) == Ty::Undetermined
    }

    // ---- The types that a program needs when it runs -------------------------------

    /// Record that the definitions around the expression need the type parameters in `ty`.
    fn need(&mut self, ty: &Ty) {
        let mut vars = Vec::new();
        ty.free_vars(&mut vars);
        for var in vars {
            // The method of a `case class` that is around the expression.
            let mut method = None;
            let mut found = None;
            for owner in self.owners.iter().rev() {
                let params = match owner {
                    Owner::Def { params, .. }
                    | Owner::Class { params, .. }
                    | Owner::Data { params } => params,
                };
                let place = params.iter().position(|p| *p == var);
                if let Some(place) = place {
                    found = match owner {
                        Owner::Def {
                            key,
                            params,
                            overridden: Some(overridden),
                        } => {
                            let all = params.iter().cloned().enumerate();
                            let all = all.map(|(place, var)| (key.clone(), place, var)).collect();
                            Some((all, Some(overridden.clone())))
                        }
                        Owner::Def { key, .. } | Owner::Class { key, .. } => {
                            Some((vec![(key.clone(), place, var.clone())], None))
                        }
                        Owner::Data { .. } => {
                            method.map(|key| (vec![(key, place, var.clone())], None))
                        }
                    };
                    break;
                }
                if let Owner::Def { key, .. } = owner {
                    method = Some(key.clone());
                }
            }
            let (own, overridden) = found.unwrap_or_default();
            for (key, place, var) in own {
                self.needs_type(key, place, var);
            }
            if let Some(key) = overridden {
                self.need_all(&key);
            }
        }
    }

    fn needs_type(&mut self, key: String, place: usize, var: String) {
        // The embedded library is compiled without the program.
        if self.is_library || !key.starts_with("scala__") {
            self.changed |= self.needs.entry(key).or_default().insert((place, var));
        }
    }

    /// The virtual method family of an object method that implements a parent method.
    pub(super) fn object_method_family(&self, name: &str) -> Option<String> {
        let Some(Frame::Class(ty)) = self.frames.last() else {
            return None;
        };
        let owner = ty.spine().0.head_con()?;
        let class = self.decls.classes.get(owner)?;
        if class.kind != ClassKind::Object || class.parents.is_empty() {
            return None;
        }
        let count = self.own_member(ty, name)?.tparams.len();
        (count != 0
            && self.ancestors(ty).iter().any(|parent| {
                self.own_member(parent, name)
                    .is_some_and(|sig| sig.tparams.len() == count)
            }))
        .then(|| format!("{owner}#{name}"))
    }

    /// A method that a class can override gets all its types, as do those that it overrides.
    fn need_all(&mut self, key: &str) {
        let Some((class, name)) = key.split_once('#') else {
            return;
        };
        let Some(own) = self.decls.classes.get(class).map(|c| c.own_type(class)) else {
            return;
        };
        let count = |sig: &Sig| sig.tparams.len();
        let size = self.own_member(&own, name).as_ref().map(count);
        for ty in std::iter::once(own.clone()).chain(self.ancestors(&own)) {
            if let Some(sig) = self.own_member(&ty, name)
                && Some(count(&sig)) == size
            {
                for (place, var) in sig.tparams.into_iter().enumerate() {
                    self.needs_type(sig.key.clone(), place, var);
                }
            }
        }
    }

    /// A class needs the types that those need which it extends.
    fn need_types_of_parents(&mut self) {
        let mut found = Vec::new();
        for (name, class) in &self.decls.classes {
            for parent in self.ancestors(&class.own_type(name)) {
                self.needed_arguments(&parent, |ty| {
                    let mut vars = Vec::new();
                    ty.free_vars(&mut vars);
                    for (place, param) in class.params.iter().enumerate() {
                        if vars.contains(param) {
                            found.push((maker_of(name), place, param.clone()));
                        }
                    }
                });
            }
        }
        for (key, place, var) in found {
            self.needs_type(key, place, var);
        }
    }

    /// Give the arguments of the instance type `ty` that its class needs to `use_it`.
    fn needed_arguments(&self, ty: &Ty, mut use_it: impl FnMut(&Ty)) {
        let (head, args) = ty.spine();
        let Some(name) = head.head_con() else {
            return;
        };
        let (Some(class), Some(needs)) = (
            self.decls.classes.get(name),
            self.needs.get(&maker_of(name)),
        ) else {
            return;
        };
        for (param, arg) in class.params.iter().zip(args) {
            if needs.iter().any(|(_, p)| p == param) {
                use_it(arg);
            }
        }
    }

    /// The types that an instance of `ty` keeps.
    pub(super) fn need_instance(&mut self, ty: &Ty) {
        let mut needed = Vec::new();
        for ty in std::iter::once(ty.clone()).chain(self.ancestors(ty)) {
            self.needed_arguments(&ty, |ty| needed.push(ty.clone()));
        }
        for ty in needed {
            self.need(&ty);
        }
    }

    /// Record a call of `sig` by the name `name`, which ends at `end`, with the type arguments that
    /// were found last.
    fn called(&mut self, end: usize, name: &str, sig: &Sig) {
        let mut types = sig.known.clone();
        types.extend(std::mem::take(&mut self.solved));
        if types.is_empty() {
            return;
        }
        let params = self.needs.get(&sig.key).into_iter().flatten();
        let mut needed: Vec<Ty> = params.filter_map(|(_, p)| types.get(p)).cloned().collect();
        if sig.takes_givens {
            // A `given` can need the types that it is chosen by.
            needed.extend(types.values().cloned());
        }
        for ty in needed {
            self.need(&ty);
        }
        self.table.record_call(end, name, types);
    }

    /// Record what the overloaded function that was applied last means, whose name ends at `end`.
    fn record_chosen(&mut self, end: usize) {
        if let Some(chosen) = self.chosen.take() {
            self.table.record_overload(end, chosen);
        }
    }

    /// Count an operation that is chosen by the type `ty`.
    fn operation(&mut self, node: &CstNode, operation: &str, ty: &Ty) {
        self.need(ty);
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
            Ty::App(head, b)
                if let Ty::App(op, a) = &**head
                    && **op == con("|") =>
            {
                self.union(self.canonical(a), self.canonical(b))
            }
            Ty::App(head, arg) => match self.canonical(head) {
                Ty::Undetermined => Ty::Undetermined,
                head => Ty::app(head, self.canonical(arg)),
            },
            Ty::Pi { dom, cod, .. } => Ty::arrow(self.canonical(dom), self.canonical(cod)),
            t => t.clone(),
        }
    }

    /// The type `a | b`: `Any` if a value of it does not tell its type.
    fn union(&self, a: Ty, b: Ty) -> Ty {
        if a == b || b == con("Null") && rank(&a).is_none() {
            return a;
        }
        if a == con("Null") && rank(&b).is_none() {
            return b;
        }
        let tells = |t: &Ty| match t.spine() {
            (Ty::Con(op), _) if op == "|" => true,
            (head, _) => head.head_con().is_some_and(|c| self.ctx.tells_type(c)),
        };
        if tells(&a) && tells(&b) {
            Ty::apps(con("|"), vec![a, b])
        } else {
            con("Any")
        }
    }

    fn class_type(&self, name: &str) -> Ty {
        let parts: Vec<String> = name.split('.').map(|p| p.trim().to_owned()).collect();
        let class = self
            .path_class_type(&parts)
            .or_else(|| self.ctx.parent_class(&parts));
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

    /// Resolve `r.Inner` or `a.b.Inner` where the prefix is a value of a class type (ADR 0485).
    fn path_class_type(&self, parts: &[String]) -> Option<String> {
        if parts.len() < 2 {
            return None;
        }
        let (mut cur_ty, rest) = if parts[0] == "this" {
            (self.this_type(None), &parts[1..])
        } else if parts.get(1).map(String::as_str) == Some("this") {
            (self.this_type(Some(&parts[0])), &parts[2..])
        } else {
            let head_ty = self.value_head_type(&parts[0])?;
            (head_ty, &parts[1..])
        };
        let (inner, fields) = rest.split_last()?;
        for field in fields {
            let sig = self.member(&cur_ty, field)?;
            cur_ty = self.value_of(&sig);
        }
        let _ = cur_ty.head_con()?;
        let mut chain = vec![cur_ty.clone()];
        chain.extend(self.ancestors(&cur_ty));
        for ty in &chain {
            if let Some(anc_sym) = ty.head_con() {
                if let Some(meta) = self.ctx.class_metas.get(anc_sym)
                    && let Some(hit) = crate::classes::exact_nested_class(
                        meta,
                        std::slice::from_ref(inner),
                        &self.ctx.class_metas,
                    )
                {
                    return Some(hit);
                }
                let base = anc_sym.strip_suffix('$').unwrap_or(anc_sym);
                let cand = format!("{base}__{inner}");
                if self.decls.classes.contains_key(&cand)
                    || self.ctx.class_metas.contains_key(&cand)
                {
                    return Some(cand);
                }
            }
        }
        None
    }

    fn value_head_type(&self, name: &str) -> Option<Ty> {
        for frame in self.frames.iter().rev() {
            match frame {
                Frame::Locals(locals) => match locals.get(name) {
                    Some(Local::Value(ty)) => return Some(ty.clone()),
                    Some(Local::Def(sig)) => return Some(self.value_of(sig)),
                    None => {}
                },
                Frame::Class(class) => {
                    if let Some(sig) = self.class_member(class, name) {
                        return Some(self.value_of(&sig));
                    }
                }
            }
        }
        for s in self.ctx.scopes.iter().rev() {
            if let Some(n) = self
                .ctx
                .find_in(&s.path, name, false, crate::lower::is_value_kind)
                && !n.symbol.ends_with("__new")
                && !self.ctx.class_metas.contains_key(&n.symbol)
                && let Some(sig) = self.defined(&n.symbol)
            {
                return Some(self.value_of(&sig));
            }
        }
        None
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
                if a.head_con() == Some("|") {
                    return a.spine().1.iter().all(|a| self.conforms(s, a, &p));
                }
                if p.head_con() == Some("|") {
                    return p.spine().1.iter().any(|p| self.conforms(s, &a, p));
                }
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

    /// The type of the values of the types `a` and `b`, which can need another form for it.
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
            .unwrap_or_else(|| con("Any"))
    }

    /// The type of values of the types `a` and `b` that keep their forms.
    fn shared(&self, a: Ty, b: Ty) -> Ty {
        let ty = self.common(a.clone(), b.clone());
        if self.changes(&a, &ty) || self.changes(&b, &ty) {
            Ty::Undetermined
        } else {
            ty
        }
    }

    /// Whether a value of the type `from` has another form than one of the type `to`, which has a
    /// value with its type where `to` has `Any` (ADR 0305, 4).
    fn changes(&self, from: &Ty, to: &Ty) -> bool {
        match (from, to) {
            (Ty::Con(n), _) if ["Nothing", "Null"].contains(&n.as_str()) => false,
            (_, Ty::Con(n)) if n == "Any" => from != to,
            // The value of a type parameter that was compared with other types.
            (Ty::Con(n), Ty::Var(_)) if n == "Any" => true,
            (Ty::Undetermined, _) | (_, Ty::Undetermined) => false,
            (
                Ty::Pi { dom, cod, .. },
                Ty::Pi {
                    dom: to_dom,
                    cod: to_cod,
                    ..
                },
            ) => self.changes(to_dom, dom) || self.changes(cod, to_cod),
            _ => {
                let base = to
                    .head_con()
                    .and_then(|target| self.base_type(from, target));
                base.is_some_and(|base| {
                    let target = to.head_con().unwrap_or_default();
                    let params = self
                        .decls
                        .classes
                        .get(target)
                        .map(|c| c.params.as_slice())
                        .unwrap_or(&[]);
                    let (from, to) = (base.spine().1, to.spine().1);
                    from.into_iter().zip(to).enumerate().any(|(i, (a, b))| {
                        let used = params
                            .get(i)
                            .is_none_or(|p| self.uses_type_param(target, p));
                        used && self.changes(a, b)
                    })
                })
            }
        }
    }

    fn uses_type_param(&self, target: &str, param: &str) -> bool {
        let Some(class) = self.decls.classes.get(target) else {
            return true;
        };
        if !matches!(class.kind, ClassKind::Class | ClassKind::Trait) {
            return true;
        }
        if self
            .needs
            .get(&maker_of(target))
            .is_some_and(|n| n.iter().any(|(_, p)| p == param))
        {
            return true;
        }
        let ctor_uses = |s: &Sig| s.lists.iter().flatten().any(|t| ty_mentions_var(t, param));
        let member_uses = |s: &Sig| {
            s.lists.iter().flatten().any(|t| ty_mentions_var(t, param))
                || ty_mentions_var(&self.result_of(s), param)
        };
        class.parents.iter().any(|t| ty_mentions_var(t, param))
            || ctor_uses(&class.ctor)
            || class.auxiliary.iter().any(ctor_uses)
            || class.members.values().flatten().any(member_uses)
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
            .or_else(|| self.decls.results.get(&sig.result_key()).cloned())
            .unwrap_or(Ty::Undetermined)
    }

    /// The type of a definition that is used without arguments.
    fn value_of(&self, sig: &Sig) -> Ty {
        let lists = sig.lists.iter().flatten().map(|t| by_name(t.clone()).0);
        let ty = Ty::arrows(lists.collect(), self.result_of(sig));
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
            Some(module) => self.defined(&qualified_symbol(module, name))?,
            None => match class.members.get(name)?.as_slice() {
                [own] => own.clone(),
                all => Sig::overloaded(all.to_vec()),
            },
        };
        Some(self.sig_of_receiver(&own, &arguments_of(&class.params, &args)))
    }

    /// The definition of a package or an object with the name `symbol`.
    fn defined(&self, symbol: &str) -> Option<Sig> {
        match self.decls.defs.get(symbol).map(Vec::as_slice) {
            None | Some([]) => None,
            Some([one]) => Some(one.clone()),
            Some(all) => Some(Sig::overloaded(all.to_vec())),
        }
    }

    /// The member `sig` of a receiver whose type arguments are `args`.
    fn sig_of_receiver(&self, sig: &Sig, args: &BTreeMap<String, Ty>) -> Sig {
        let mut map = args.clone();
        for own in &sig.tparams {
            map.remove(own);
        }
        Sig {
            key: sig.key.clone(),
            is_virtual: sig.is_virtual,
            takes_givens: sig.takes_givens,
            known: map.clone(),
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
            has_default: self.has_default(sig),
            ret: Some(self.result_of(sig).subst_vars(&map)),
            suffix: sig.suffix.clone(),
            variants: sig
                .variants
                .iter()
                .map(|v| self.sig_of_receiver(v, args))
                .collect(),
        }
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
            (_, "equals") => return Some(Sig::function(vec![Ty::Undetermined], con("Boolean"))),
            ("String" | "Array", "length") => return value(con("Int")),
            ("String", "isEmpty") => return value(con("Boolean")),
            ("String", "last") => return value(con("Char")),
            ("String", "charAt") => return Some(Sig::function(vec![con("Int")], con("Char"))),
            ("String", "compareTo") => {
                return Some(Sig::function(vec![con("String")], con("Int")));
            }
            ("String", "toUpperCase" | "toLowerCase" | "trim" | "stripMargin") => {
                return value(con("String"));
            }
            ("String", "r") => return value(con("scala__util__matching__Regex")),
            ("String", "replaceAll") => {
                return Some(Sig::function(
                    vec![con("String"), con("String")],
                    con("String"),
                ));
            }
            ("String", "startsWith" | "endsWith") => {
                return Some(Sig::function(vec![con("String")], con("Boolean")));
            }
            ("String", "stripPrefix" | "stripSuffix") => {
                return Some(Sig::function(vec![con("String")], con("String")));
            }
            ("Char", "toUpper" | "toLower") => return value(con("Char")),
            ("Char", "isDigit") => return value(con("Boolean")),
            ("String", "matches") => {
                return Some(Sig::function(vec![con("String")], con("Boolean")));
            }
            ("Pattern" | "java.util.regex.Pattern", "matcher") => {
                return Some(Sig::function(vec![con("String")], con("Matcher")));
            }
            ("Matcher" | "java.util.regex.Matcher", "replaceAll") => {
                return Some(Sig::function(vec![con("String")], con("String")));
            }
            ("Matcher" | "java.util.regex.Matcher", "find" | "matches") => {
                return Some(Sig::function(Vec::new(), con("Boolean")));
            }
            ("ByteArrayOutputStream" | "java.io.ByteArrayOutputStream", "write") => {
                return Some(Sig::function(vec![Ty::Undetermined], con("Unit")));
            }
            ("ByteArrayOutputStream" | "java.io.ByteArrayOutputStream", "toByteArray") => {
                return value(Ty::app(con("Array"), con("Byte")));
            }
            ("ByteArrayOutputStream" | "java.io.ByteArrayOutputStream", "size") => {
                return value(con("Int"));
            }
            ("ByteArrayOutputStream" | "java.io.ByteArrayOutputStream", "reset") => {
                return Some(Sig::function(Vec::new(), con("Unit")));
            }
            (
                "OutputStreamWriter"
                | "java.io.OutputStreamWriter"
                | "BufferedWriter"
                | "java.io.BufferedWriter"
                | "PrintWriter"
                | "java.io.PrintWriter"
                | "Writer"
                | "java.io.Writer",
                "flush" | "close" | "newLine",
            ) => {
                return Some(Sig::function(Vec::new(), con("Unit")));
            }
            (
                "OutputStreamWriter"
                | "java.io.OutputStreamWriter"
                | "BufferedWriter"
                | "java.io.BufferedWriter"
                | "PrintWriter"
                | "java.io.PrintWriter"
                | "Writer"
                | "java.io.Writer",
                "write" | "print" | "println",
            ) => {
                return Some(Sig::function(vec![Ty::Undetermined], con("Unit")));
            }
            (
                "AtomicLong" | "java.util.concurrent.atomic.AtomicLong",
                "get" | "getAndIncrement" | "incrementAndGet" | "getAndDecrement"
                | "decrementAndGet" | "longValue",
            ) => {
                return Some(Sig::function(Vec::new(), con("Long")));
            }
            ("AtomicLong" | "java.util.concurrent.atomic.AtomicLong", "intValue") => {
                return Some(Sig::function(Vec::new(), con("Int")));
            }
            ("AtomicLong" | "java.util.concurrent.atomic.AtomicLong", "set" | "lazySet") => {
                return Some(Sig::function(vec![con("Long")], con("Unit")));
            }
            (
                "AtomicLong" | "java.util.concurrent.atomic.AtomicLong",
                "getAndSet" | "getAndAdd" | "addAndGet",
            ) => {
                return Some(Sig::function(vec![con("Long")], con("Long")));
            }
            ("AtomicLong" | "java.util.concurrent.atomic.AtomicLong", "compareAndSet") => {
                return Some(Sig::function(
                    vec![con("Long"), con("Long")],
                    con("Boolean"),
                ));
            }
            ("ByteBuffer" | "java.nio.ByteBuffer", "getLong") => {
                return Some(Sig::function(Vec::new(), con("Long")));
            }
            ("ByteBuffer" | "java.nio.ByteBuffer", "position" | "remaining") => {
                return Some(Sig::function(Vec::new(), con("Int")));
            }
            ("JPath" | "Path" | "java.nio.file.Path", "toRealPath") => {
                return Some(Sig::function(Vec::new(), con("Path")));
            }
            ("Random" | "scala.util.Random" | "java.util.Random", "nextInt") => {
                return Some(Sig::function(Vec::new(), con("Int")));
            }
            ("Random" | "scala.util.Random" | "java.util.Random", "nextLong") => {
                return Some(Sig::function(Vec::new(), con("Long")));
            }
            ("Random" | "scala.util.Random" | "java.util.Random", "nextBoolean") => {
                return Some(Sig::function(Vec::new(), con("Boolean")));
            }
            ("Random" | "scala.util.Random" | "java.util.Random", "nextFloat") => {
                return Some(Sig::function(Vec::new(), con("Float")));
            }
            ("Random" | "scala.util.Random" | "java.util.Random", "nextDouble") => {
                return Some(Sig::function(Vec::new(), con("Double")));
            }
            ("Random" | "scala.util.Random" | "java.util.Random", "setSeed") => {
                return Some(Sig::function(vec![con("Long")], con("Unit")));
            }
            ("JList" | "java.util.List" | "JSet" | "java.util.Set", "size") => {
                return Some(Sig::function(Vec::new(), con("Int")));
            }
            ("JList" | "java.util.List" | "JSet" | "java.util.Set", "isEmpty") => {
                return Some(Sig::function(Vec::new(), con("Boolean")));
            }
            ("JIterator" | "java.util.Iterator", "hasNext") => {
                return Some(Sig::function(Vec::new(), con("Boolean")));
            }
            ("JEnumeration" | "java.util.Enumeration", "hasMoreElements") => {
                return Some(Sig::function(Vec::new(), con("Boolean")));
            }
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
                    key: e.sig.key.clone(),
                    is_virtual: false,
                    takes_givens: e.sig.takes_givens,
                    known: map.iter().map(|(p, t)| (p.clone(), solve(t))).collect(),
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
                    has_default: e.sig.has_default,
                    ret: Some(solve(&self.result_of(&e.sig))),
                    ..Sig::default()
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
                    if let Some(sig) = self.class_member(class, &parts[0]) {
                        return (Callee::Sig(sig), 1);
                    }
                }
            }
        }
        // The `this` of `this.m` is an `Id` of the grammar.
        if parts[0] == "this" {
            return (Callee::value(self.this_type(None)), 1);
        }
        let definition = |symbol: &str| match symbol.strip_prefix("scala__math__") {
            _ if symbol.strip_prefix(BIG_INT) == Some("__new") => {
                Callee::Builtin("BigInt".to_owned())
            }
            _ if symbol.strip_prefix(VECTOR) == Some("__new") => {
                Callee::Builtin("Vector".to_owned())
            }
            Some(name) => Callee::Builtin(format!("math.{name}")),
            None => match self.defined(LowerCtx::overload_base(symbol)) {
                Some(sig) => Callee::Sig(sig),
                None => Callee::value(Ty::Undetermined),
            },
        };
        if parts.len() == 1
            && let Ok(Some(n)) = self.ctx.resolve_name(&parts[0], any_kind, node)
            && !(self.ctx.is_non_case_class_ctor(&n)
                && self
                    .ctx
                    .resolve_module_ref(parts)
                    .is_some_and(|m| self.defined(&qualified_symbol(&m, "apply")).is_some()))
        {
            return (definition(&n.symbol), 1);
        }
        if let Some((n, used)) = self.ctx.resolve_qualified(parts, any_kind)
            && !(used == parts.len()
                && self.ctx.is_non_case_class_ctor(&n)
                && self
                    .ctx
                    .resolve_module_ref(parts)
                    .is_some_and(|m| self.defined(&qualified_symbol(&m, "apply")).is_some()))
        {
            return (definition(&n.symbol), used);
        }
        for used in (1..=parts.len()).rev() {
            if let Some(module) = self.ctx.resolve_module_ref(&parts[..used]) {
                let symbol = qualified_symbol(&module, "");
                let own = object_type(symbol.strip_suffix("__").unwrap_or(&symbol));
                if self.decls.classes.contains_key(&own) {
                    // `List(1)` and `Option(x)` are calls of the object, which the lowering makes itself.
                    if own == "scala__collection__immutable__List$" {
                        return (Callee::Builtin("List".to_owned()), used);
                    }
                    if own == "scala__Option$" {
                        if parts.get(used).map(String::as_str) == Some("apply") {
                            return (Callee::Builtin("Option.apply".to_owned()), used + 1);
                        }
                        return (Callee::Builtin("Option".to_owned()), used);
                    }
                    return (Callee::value(Ty::Con(own)), used);
                }
            }
        }
        if parts.len() > 1
            && let Ok(Some(n)) = self.ctx.resolve_name(&parts[0], any_kind, node)
        {
            return (definition(&n.symbol), 1);
        }
        if parts.len() == 1
            && let Some(ty) = self
                .ctx
                .expand_stdlib_candidates(parts)
                .into_iter()
                .find_map(|c| crate::lower::stdlib_constant_type(&c.join(".")))
        {
            return (Callee::value(ty), 1);
        }
        for used in 2..parts.len() {
            let found = crate::lower::constant_type(&parts[..used].join(".")).or_else(|| {
                self.ctx
                    .expand_stdlib_candidates(&parts[..used])
                    .into_iter()
                    .find_map(|c| crate::lower::stdlib_constant_type(&c.join(".")))
            });
            if let Some(ty) = found {
                return (Callee::value(ty), used);
            }
        }
        if matches!(parts[0].as_str(), "Nil" | "None") {
            return (Callee::Builtin(parts[0].clone()), 1);
        }
        (Callee::Builtin(parts.join(".")), parts.len())
    }

    fn is_local_value(&self, name: &str) -> bool {
        self.frames.iter().any(|f| match f {
            Frame::Locals(locals) => matches!(locals.get(name), Some(Local::Value(_))),
            Frame::Class(_) => false,
        })
    }

    /// The number of the argument lists that the method `apply` of a value of the type `ty` takes.
    fn apply_lists(&self, ty: &Ty) -> usize {
        self.member(ty, "apply")
            .map_or(1, |sig| sig.list_count().max(1))
    }

    // ---- Calls ---------------------------------------------------------------------

    /// The type of `sig[targs](lists…)`.
    fn apply(&mut self, sig: &Sig, targs: &[Ty], lists: &[&CstNode], want: Option<&Ty>) -> Ty {
        if !sig.variants.is_empty() {
            return self.apply_overloaded(&sig.variants, targs, lists, want);
        }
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
            && ![con("Any"), con("Unit"), con(FREE)].contains(want)
        {
            let mut trial = s.clone();
            // A type above the elements of the receiver must not change their form.
            let changed = sig.lower.iter().any(|(param, lower)| {
                map.get(param)
                    .is_some_and(|var| self.changes(&lower.subst_vars(&map), &trial.apply(var)))
            });
            if self.conforms(&mut trial, &ret, want) && !changed {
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
            if items.len() < params.len() && self.has_default(sig) {
                self.unsupported(list);
            }
            let mut found = vec![Ty::Undetermined; items.len()];
            fits_plain &= items.len() == params.len();
            for lambdas in [false, true] {
                for (i, item) in items.iter().enumerate() {
                    if is_lambda(item) != lambdas {
                        continue;
                    }
                    let param = params.get(i).map(|p| by_name(p.subst_vars(&map)));
                    if let Some((_, true)) = param {
                        self.table.record_by_name(place_of(item), true);
                    }
                    let param = param.map(|(ty, _)| ty);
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
        let rest = if determined {
            con("Nothing")
        } else {
            Ty::Undetermined
        };
        let solution = |t: &Ty| match fits && fits_plain {
            true => replace_metas(&s.apply(t), &rest),
            false => Ty::Undetermined,
        };
        let solved = map.iter().map(|(p, t)| (p.clone(), solution(t))).collect();
        if lists.len() < sig.lists.len() {
            let rest: Vec<(Ty, bool)> = sig.lists[lists.len()..]
                .iter()
                .flatten()
                .map(|p| by_name(p.subst_vars(&map)))
                .collect();
            if let Some(list) = lists
                .last()
                .filter(|_| rest.iter().any(|(_, named)| *named))
            {
                self.unsupported(list);
            }
            let rest = rest.iter().map(|(p, _)| self.settled(&s.apply(p)));
            result = Ty::arrows(rest.collect(), result);
        }
        let rest = &lists[sig.lists.len().min(lists.len())..];
        if !rest.is_empty() {
            result = self.apply_value(&result, rest, want);
        }
        self.solved = solved;
        result
    }

    /// The type of `f(lists…)` where `f` is one of `variants`.
    fn apply_overloaded(
        &mut self,
        variants: &[Sig],
        targs: &[Ty],
        lists: &[&CstNode],
        want: Option<&Ty>,
    ) -> Ty {
        let (chosen, ty) = match self.choose(variants, targs, lists) {
            Ok(sig) => {
                let ty = self.apply(sig, targs, lists, want);
                (Overload::Chosen(sig.suffix.clone()), ty)
            }
            Err(other) => (other, Ty::Undetermined),
        };
        self.chosen = Some(chosen);
        ty
    }

    /// The one of `variants` that takes the arguments `lists` (ADR 0071, ADR 0359): the one whose
    /// parameters accept them, or, when several do, the one whose parameters have their types.
    fn choose<'s>(
        &mut self,
        variants: &'s [Sig],
        targs: &[Ty],
        lists: &[&CstNode],
    ) -> Result<&'s Sig, Overload> {
        // The types of the arguments without a parameter type are only for the choice.
        let marks = (
            self.table.undetermined.len(),
            self.table.errors.len(),
            self.stops,
        );
        let items: Vec<Vec<&CstNode>> = lists.iter().map(|l| arguments(l)).collect();
        let sizes: Vec<usize> = items.iter().map(Vec::len).collect();
        let items: Vec<&CstNode> = items.into_iter().flatten().collect();
        let found: Vec<(Ty, bool)> = (items.into_iter())
            .map(|item| (self.argument(item, None), self.is_int_constant(item)))
            .collect();
        self.table.undetermined.truncate(marks.0);
        self.table.errors.truncate(marks.1);
        self.stops = marks.2;
        let fitting: Vec<(&Sig, Vec<Ty>)> = (variants.iter())
            .filter(|sig| sig.lists.iter().map(Vec::len).eq(sizes.iter().copied()))
            .filter_map(|sig| {
                let params = sig.lists.iter().flatten().map(|p| by_name(p.clone()).0);
                let params: Vec<Ty> = params.collect();
                self.takes(sig, targs, &params, &found)
                    .then_some((sig, params))
            })
            .collect();
        match &fitting[..] {
            [] => return Err(Overload::Missing),
            [(sig, _)] => return Ok(sig),
            _ => {}
        }
        let differs = |i: usize| fitting.iter().any(|(_, p)| p[i] != fitting[0].1[i]);
        let differing: Vec<usize> = (0..found.len()).filter(|i| differs(*i)).collect();
        let mut exact = fitting.iter().filter(|(sig, params)| {
            differing
                .iter()
                .all(|i| is_written_type(&found[*i].0, sig) && found[*i].0 == params[*i])
        });
        match (exact.next(), exact.next()) {
            (Some((sig, _)), None) if !differing.is_empty() => Ok(sig),
            _ => Err(Overload::Ambiguous),
        }
    }

    /// Whether `sig` with the parameters `params` takes arguments of the types `found`, each with
    /// whether it is a constant of the type `Int`. A part that is not known fits.
    fn takes(&self, sig: &Sig, targs: &[Ty], params: &[Ty], found: &[(Ty, bool)]) -> bool {
        let mut s = Subst::new();
        let map: BTreeMap<String, Ty> =
            sig.tparams.iter().map(|p| (p.clone(), s.fresh())).collect();
        if !targs.is_empty() {
            if targs.len() != sig.tparams.len() {
                return false;
            }
            for (param, arg) in sig.tparams.iter().zip(targs) {
                // A fresh metavariable takes any type.
                let _ = unify(&mut s, &map[param], arg);
            }
        }
        params.iter().zip(found).all(|(param, (arg, constant))| {
            let param = s.apply(&param.subst_vars(&map));
            match (rank(arg), rank(&param)) {
                (Some(a), Some(p)) => {
                    *arg == param || a < p && param != con("Char") || *constant && p <= 2
                }
                // The instance of a type parameter with a bound can be one of the class.
                _ if matches!(arg, Ty::Var(_)) && matches!(param, Ty::Con(_)) => true,
                _ if *arg == con("Null") => {
                    rank(&param).is_none() && ![con("Boolean"), con("Unit")].contains(&param)
                }
                // A function for a class with one abstract method.
                _ if matches!(arg, Ty::Pi { .. })
                    && param
                        .head_con()
                        .is_some_and(|c| self.decls.classes.contains_key(c)) =>
                {
                    true
                }
                _ => self.conforms(&mut s, arg, &param),
            }
        })
    }

    /// The type of `value(list)`.
    fn apply_value(&mut self, value: &Ty, lists: &[&CstNode], want: Option<&Ty>) -> Ty {
        let Some((list, more)) = lists.split_first() else {
            return value.clone();
        };
        let items = arguments(list);
        if items.is_empty() && !matches!(value, Ty::Pi { .. }) {
            return self.apply_value(value, more, want);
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
            for item in lists.iter().flat_map(|list| arguments(list)) {
                self.argument(item, None);
            }
            return Ty::Undetermined;
        };
        self.apply(&sig, &[], lists, want)
    }

    /// The type of the definition `sig` that is used without arguments. The function that the
    /// context wants gives its type arguments.
    fn function_value(&mut self, sig: &Sig, targs: &[Ty], want: Option<&Ty>) -> Ty {
        let mut s = Subst::new();
        let map: BTreeMap<String, Ty> =
            sig.tparams.iter().map(|p| (p.clone(), s.fresh())).collect();
        if targs.len() == sig.tparams.len() {
            for (param, arg) in sig.tparams.iter().zip(targs) {
                // An error of the program.
                let _ = unify(&mut s, &map[param], arg);
            }
        }
        let own: Vec<Ty> = (sig.lists.iter().flatten())
            .map(|t| by_name(t.clone()).0.subst_vars(&map))
            .collect();
        let ret = self.result_of(sig).subst_vars(&map);
        if let Some((params, result)) = want.map(uncurry)
            && !own.is_empty()
            && params.len() == own.len()
        {
            for (param, own) in params.iter().zip(&own) {
                let mut trial = s.clone();
                if is_determined(param) && unify(&mut trial, own, param).is_ok() {
                    s = trial;
                }
            }
            let mut trial = s.clone();
            if is_determined(&result) && unify(&mut trial, &ret, &result).is_ok() {
                s = trial;
            }
        }
        let solution = |t: &Ty| replace_metas(&s.apply(t), &Ty::Undetermined);
        self.solved = map.iter().map(|(p, t)| (p.clone(), solution(t))).collect();
        solution(&Ty::arrows(own, ret))
    }

    /// The type of `new ty(lists…)`.
    pub(super) fn construct(&mut self, ty: &Ty, lists: &[&CstNode], want: Option<&Ty>) -> Ty {
        let (head, args) = ty.spine();
        let class = head.head_con().and_then(|n| self.decls.classes.get(n));
        if let Some(class) = class {
            let sig = class.ctor.clone();
            if !class.auxiliary.is_empty() && !lists.is_empty() {
                let mut variants = vec![sig];
                variants.extend(class.auxiliary.iter().cloned());
                let targs: Vec<Ty> = args.into_iter().cloned().collect();
                let found = self.apply_overloaded(&variants, &targs, lists, want);
                if let Some((list, chosen)) = lists.first().zip(self.chosen.take()) {
                    self.table.record_overload(list.span.start.offset, chosen);
                }
                return if found == Ty::Undetermined {
                    ty.clone()
                } else {
                    found
                };
            }
            let targs: Vec<Ty> = args.into_iter().cloned().collect();
            return if lists.is_empty()
                && (sig.lists.iter().all(Vec::is_empty)
                    || class
                        .auxiliary
                        .iter()
                        .any(|a| a.lists.iter().all(Vec::is_empty)))
            {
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
                self.table.forget(place_of(item));
                let ty = self.block_expr(item, want);
                self.record(place_of(item), &ty);
                return self.widen(item, ty, want);
            }
            "ColonArgument" => return self.colon_argument(item, want),
            "PrefixExpr" => {
                self.table.forget(place_of(item));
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
        self.instance_of_function(expr, want);
        let (mut params, ret) = wanted_function(want);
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

    /// The function `node` where the context needs `want`: its parameters are not given by name, so
    /// it cannot be the method of a class that takes its arguments so.
    fn instance_of_function(&mut self, node: &CstNode, want: Option<&Ty>) {
        let Some(want) = want else {
            return;
        };
        let mut types = self.ancestors(want);
        types.push(want.clone());
        let mut classes = types
            .iter()
            .filter_map(|t| self.decls.classes.get(t.head_con()?));
        if classes.any(|c| {
            c.members
                .values()
                .filter(|m| m.len() == 1)
                .flatten()
                .any(Sig::has_by_name)
        }) {
            self.unsupported(node);
        }
    }

    /// The type of a function whose parameters `node` names and whose body `body` infers.
    fn function(
        &mut self,
        node: &CstNode,
        want: Option<&Ty>,
        body: impl FnOnce(&mut Self, Option<&Ty>) -> Ty,
    ) -> Ty {
        self.instance_of_function(node, want);
        let (wanted, ret) = wanted_function(want);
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
        if let Some(clause) = clauses.first() {
            self.instance_of_function(clause, want);
        }
        let (mut params, ret) = wanted_function(want);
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
        self.table.forget(place_of(node));
        let ty = self.body_value(node, want);
        self.widen(node, ty, want)
    }

    fn body_value(&mut self, node: &CstNode, want: Option<&Ty>) -> Ty {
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

    pub(super) fn block(&mut self, stats: &[&CstNode], want: Option<&Ty>) -> Ty {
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
                let unit = con("Unit");
                value = self.expr(expr, if last { want } else { Some(&unit) });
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
        if let Some(first) = clauses.first() {
            self.record(place_of_matched(first), value);
        }
        let constants = self.constants_of(clauses);
        self.branches(&constants, want, &mut |this, i, want| {
            this.clause(clauses[i], value, want)
        })
    }

    /// Whether the value of `node` is a constant of the type `Int`: a literal, an operation with
    /// such constants, or a `final val` without a type.
    pub(super) fn is_int_constant(&self, node: &CstNode) -> bool {
        const OPERATORS: [&str; 13] = [
            "+", "-", "*", "/", "%", "&", "|", "^", "~", "<<", ">>", ">>>", ";",
        ];
        const BRACKETS: [&str; 4] = ["(", ")", "{", "}"];
        let all = tokens(node);
        let is = |t: &CstNode, texts: &[&str]| texts.contains(&t.text.trim());
        // A block has the value of its last expression.
        if let Some(block) = node.find_all("Block").first() {
            let inside = tokens(block);
            let outside = all
                .iter()
                .filter(|t| !inside.iter().any(|i| std::ptr::eq(*i, **t)));
            if outside
                .into_iter()
                .all(|t| is(t, &BRACKETS) || is(t, &[";"]))
            {
                let last = block_stats(block).last().copied();
                return last.is_some_and(|stat| self.is_int_constant(stat));
            }
        }
        let texts: Vec<&str> = all.iter().map(|t| t.text.trim()).collect();
        if let [rest @ .., ".", "toInt"] = &texts[..]
            && let ([_], Some(ty)) = (rest, literal_type(node))
        {
            return ty == con("Char");
        }
        let is_name = |t: &&str| t.starts_with(|c: char| c.is_alphabetic() || c == '_');
        if texts.iter().step_by(2).all(is_name)
            && texts.iter().skip(1).step_by(2).all(|t| *t == ".")
        {
            let parts: Vec<String> = texts.iter().step_by(2).map(|t| (*t).to_owned()).collect();
            return !parts.is_empty()
                && matches!(self.path(&parts, node), (Callee::Sig(sig), used)
                    if used == parts.len() && self.constants.contains(&sig.key));
        }
        let is_int = |t: &CstNode| literal_type(t) == Some(con("Int"));
        let divides_by_zero = (texts.windows(2))
            .any(|w| matches!(w[0], "/" | "%") && w[1].chars().all(|c| "0x_".contains(c)));
        !divides_by_zero
            && all.iter().any(|t| is_int(t))
            && (all.iter()).all(|t| is_int(t) || is(t, &OPERATORS) || is(t, &BRACKETS))
    }

    fn constants_of(&self, clauses: &[&CstNode]) -> Vec<bool> {
        let body = |c: &CstNode| {
            (c.child_rule("CaseBody").or_else(|| c.child_rule("Body")))
                .is_some_and(|b| self.is_int_constant(b))
        };
        clauses.iter().map(|c| body(c)).collect()
    }

    /// The type of the values of the branches that `run` infers, of which `constants` are constants
    /// of the type `Int`. The branches are inferred again if their values need another form.
    fn branches(
        &mut self,
        constants: &[bool],
        want: Option<&Ty>,
        run: &mut dyn FnMut(&mut Self, usize, Option<&Ty>) -> Ty,
    ) -> Ty {
        let counted = self.table.undetermined.len();
        let found: Vec<Ty> = (0..constants.len()).map(|i| run(self, i, want)).collect();
        let is_open = want.is_none_or(|w| *w == Ty::Undetermined);
        let is_free = is_open || want == Some(&con(FREE));
        let ty = found.iter().cloned();
        let ty = ty.fold(con("Nothing"), |a, b| self.common(a, b));
        let wider = if let Some(number) = harmonized(&found, constants).filter(|_| is_open) {
            number
        } else if !found.iter().any(|t| self.changes(t, &ty)) {
            return ty;
        } else if is_free {
            ty
        } else {
            return Ty::Undetermined;
        };
        let stops = self.stops;
        self.table.undetermined.truncate(counted);
        for i in 0..constants.len() {
            run(self, i, Some(&wider));
        }
        if self.stops == stops {
            return wider;
        }
        // The elements of a value that is already made keep their form.
        self.table.undetermined.truncate(counted);
        for i in 0..constants.len() {
            run(self, i, want);
        }
        Ty::Undetermined
    }

    fn clause(&mut self, clause: &CstNode, value: &Ty, want: Option<&Ty>) -> Ty {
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
            self.table.forget(place_of(body));
            let ty = self.block(&stats, want);
            self.widen(body, ty, want)
        } else if let Some(body) = clause.child_rule("Body") {
            self.body(body, want)
        } else {
            Ty::Undetermined
        };
        self.frames.pop();
        found
    }

    // ---- Expressions ---------------------------------------------------------------

    pub(super) fn expr(&mut self, node: &CstNode, want: Option<&Ty>) -> Ty {
        self.table.forget(place_of(node));
        let ty = self.expr_value(node, want);
        self.widen(node, ty, want)
    }

    fn expr_value(&mut self, node: &CstNode, want: Option<&Ty>) -> Ty {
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
                self.body(body, Some(&con("Unit")));
            }
            return con("Unit");
        }
        if e1.has_token("try") {
            let bodies = e1.child_rules("Body");
            let handler = e1
                .child_rule("Catches")
                .and_then(|c| c.child_rule("CatchBody"));
            let cases = handler.map_or_else(Vec::new, |handler| {
                handler
                    .child_rule("BlockExpr")
                    .or(handler.child_rule("IndentCases"))
                    .and_then(|c| c.child_rule("CaseClauses"))
                    .map(case_clauses)
                    .or_else(|| handler.child_rule("ExprCaseClause").map(|c| vec![c]))
                    .unwrap_or_default()
            });
            let constant = bodies.first().is_some_and(|b| self.is_int_constant(b));
            let constants = [&[constant][..], &self.constants_of(&cases)].concat();
            let ty = self.branches(
                &constants,
                want,
                &mut |this, i, want| match i.checked_sub(1) {
                    Some(i) => this.clause(cases[i], &con("scala__Throwable"), want),
                    None => (bodies.first()).map_or(Ty::Undetermined, |b| this.body(b, want)),
                },
            );
            if let Some(last) = bodies.get(1) {
                self.body(last, Some(&con("Unit")));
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
        let then = bodies.next();
        let unit = con("Unit");
        let Some(other) = node.child_rule("ElsePart") else {
            if let Some(then) = then {
                self.body(then, Some(&unit));
            }
            return unit;
        };
        let both = [then, other.child_rule("Body")];
        let constants = both.map(|b| b.is_some_and(|b| self.is_int_constant(b)));
        self.branches(&constants, want, &mut |this, i, want| {
            both[i].map_or(Ty::Undetermined, |b| this.body(b, want))
        })
    }

    /// The type of the value of `node` in a context that needs the type `want`: the lowering
    /// changes its form where the two have different ones.
    fn widen(&mut self, node: &CstNode, ty: Ty, want: Option<&Ty>) -> Ty {
        match want {
            Some(want) if self.changes(&ty, want) => {
                self.need(&ty);
                self.need(want);
                self.record(place_of(node), want);
                self.stops += usize::from(*want != con("Any"));
                self.table
                    .record_change(place_of(node), node, ty, want.clone());
                want.clone()
            }
            _ => ty,
        }
    }

    /// A number where `want` is a wider number is converted.
    fn adapt(&mut self, node: &CstNode, ty: Ty, want: Option<&Ty>) -> Ty {
        self.record(place_of(node), &ty);
        let ty = self.widen(node, ty, want);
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
        self.table.forget(place_of(node));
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
            .filter(|w| w.head_con() == Some("List") && is_determined(w) && matches.is_empty())
            .filter(|_| tails.iter().all(|t| operator(t) == "::"));
        let element = list.and_then(|l| l.spine().1.first().copied());
        if matches.is_empty() && !tails.is_empty() && tails.iter().all(|t| is_name(&operator(t))) {
            return self.infix_calls(first, &tails);
        }
        let mut value = match element {
            Some(element) => self.element(first, element),
            None => self.prefix(first, None),
        };
        let mut rest = Vec::new();
        for (i, tail) in tails.iter().enumerate() {
            let want = if i + 1 == tails.len() { list } else { element };
            let operand = if let Some(operand) = tail.child_rule("PrefixExpr") {
                match want {
                    Some(want) => self.element(operand, want),
                    None => self.prefix(operand, None),
                }
            } else if let Some(operand) = tail.child_rule("ColonArgument") {
                self.colon_argument(operand, None)
            } else {
                Ty::Undetermined
            };
            rest.push((operator(tail), (operand, i, true)));
        }
        if list.is_none()
            && matches.is_empty()
            && rest.iter().all(|(op, _)| op == "::")
            && let Some((_, (last, _, _))) = rest.last()
            && let Some(item) = element_of(last).filter(|_| last.head_con() == Some("List"))
        {
            // The elements before the list need the form of its elements.
            let before =
                || std::iter::once(&value).chain(rest.iter().rev().skip(1).map(|r| &r.1.0));
            let all = before()
                .cloned()
                .fold(item.clone(), |a, b| self.common(a, b));
            if all == con("Any") && before().chain([&item]).any(|t| self.changes(t, &all)) {
                return self.infix(node, Some(&Ty::app(con("List"), all)));
            }
        }
        if let ([tail], [(op, (r, _, _))]) = (&tails[..], &mut rest[..])
            && matches!(op.as_str(), "==" | "!=")
            && let Some(operand) = tail.child_rule("PrefixExpr")
        {
            // Both sides of the comparison need one form.
            if self.changes(r, &value) && value != con("Any") {
                *r = self.element(operand, &value);
            } else if self.changes(&value, r) && *r != con("Any") {
                value = self.element(first, r);
            }
        }
        let assigns = rest.first().is_some_and(|(op, _)| is_assign_op(op));
        let first_op = assigns.then(|| rest.remove(0));
        let start = first_op
            .as_ref()
            .map_or_else(|| (value.clone(), 0, true), |(_, start)| start.clone());
        let mut pos = 0;
        let mut operations = Vec::new();
        // The place of the operators whose argument is given by name.
        let mut named = Vec::new();
        let (mut result, _, _) = fold_infix(
            start,
            &rest,
            1,
            &mut pos,
            &scala_op_spec,
            &mut |(l, at, _), op, (mut r, i, single)| {
                if self.decls.by_name.contains(op) {
                    let receiver = if op.ends_with(':') { &r } else { &l };
                    let sig = self.member(receiver, op);
                    let known = sig.as_ref().is_some_and(|sig| !self.is_unknown(sig));
                    if !known || sig.as_ref().is_some_and(Sig::has_by_name) {
                        named.push((i, known));
                    }
                    if let Some(sig) = sig.filter(|_| known && !op.ends_with(':')) {
                        r = self.adapt_infix_argument(tails[i], &sig, r, single);
                    }
                }
                operations.push((op.to_owned(), l.clone(), r.clone()));
                (self.binary(&l, op, &r), at, false)
            },
        );
        for (i, known) in named {
            if let Some(op) = tails[i].child_rule("InfixOp") {
                self.table.record_by_name(place_of(op), known);
            }
        }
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
            if tails.is_empty() {
                result = self.told_apart(place_of(first), first, result, &cases);
            }
            result = self.clauses(&cases, &result, want);
        }
        result
    }

    /// A symbolic by-name operand can contain a group of tighter-binding operators.
    fn adapt_infix_argument(&mut self, tail: &CstNode, sig: &Sig, ty: Ty, single: bool) -> Ty {
        let Some(param) = sig.lists.first().and_then(|params| params.first()) else {
            return ty;
        };
        let (want, named) = by_name(param.clone());
        if !named {
            return ty;
        }
        let unsolved = sig
            .tparams
            .iter()
            .map(|p| (p.clone(), Ty::Undetermined))
            .collect();
        let want = want.subst_vars(&unsolved);
        if single
            && let Some(operand) = tail
                .child_rule("PrefixExpr")
                .or_else(|| tail.child_rule("ColonArgument"))
        {
            return self.argument(operand, Some(&want));
        }
        if let Some(op) = tail.child_rule("InfixOp") {
            // The group has no CST node of its own. Apply its adaptation inside the thunk.
            self.table.forget(place_of(op));
            return self.adapt(op, ty, Some(&want));
        }
        ty
    }

    /// The type of the value at `place` for the patterns of `clauses`: a value of a type parameter
    /// tells its type to patterns for other types.
    fn told_apart(&mut self, place: Place, node: &CstNode, ty: Ty, clauses: &[&CstNode]) -> Ty {
        let tests = |c: &&CstNode| {
            c.child_rule("Pattern").is_some_and(|p| {
                [
                    "RefinedType",
                    "Literal",
                    "ArgumentPatterns",
                    "TuplePatterns",
                ]
                .iter()
                .any(|kind| !p.find_all(kind).is_empty())
            })
        };
        if !matches!(ty, Ty::Var(_)) || !clauses.iter().any(tests) {
            return ty;
        }
        let any = con("Any");
        self.need(&ty);
        self.record(place, &any);
        self.table.record_change(place, node, ty, any.clone());
        any
    }

    /// The type of an operand whose context needs the type `want`.
    fn element(&mut self, operand: &CstNode, want: &Ty) -> Ty {
        self.table.forget(place_of(operand));
        let ty = self.prefix(operand, Some(want));
        self.adapt(operand, ty, Some(want))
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
            let member = self.member(&value, op);
            if member.as_ref().is_none_or(|sig| self.is_unknown(sig)) {
                self.unknown_callee(op, std::iter::once(operand));
            }
            value = match member {
                Some(sig) if op == "flatMap" && flat_map_class(&value).is_some() => {
                    let class = flat_map_class(&value).unwrap_or_default();
                    let found = self.apply(&any_flat_map(sig), &[], &[operand], None);
                    flat_mapped(class, &found)
                }
                Some(sig) => {
                    let ty = self.apply(&sig, &[], &[operand], None);
                    if let Some(node) = tail.child_rule("InfixOp") {
                        self.record_chosen(node.span.end.offset);
                        self.called(node.span.end.offset, op, &sig);
                    }
                    ty
                }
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
                return Ty::app(con("List"), self.shared(l.clone(), element));
            }
            ":+" => {
                let element = match l.spine() {
                    (Ty::Con(list), args) if list == "List" && args.len() == 1 => args[0].clone(),
                    _ => return Ty::Undetermined,
                };
                return Ty::app(con("List"), self.shared(element, r.clone()));
            }
            "->" => return tuple(vec![l.clone(), r.clone()]),
            "==" | "!=" | "&&" | "||" | "eq" | "ne" => return con("Boolean"),
            "+" if is(l, "String") || is(r, "String") => return con("String"),
            _ => {}
        }
        if let Some(ty) = promoted(l, r) {
            match op {
                "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" => return ty,
                "<<" | ">>" | ">>>" => return promoted(l, l).unwrap_or(ty),
                "<" | "<=" | ">" | ">=" => return con("Boolean"),
                _ => {}
            }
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
        // The name of the callee.
        let mut called = String::new();
        let mut callee = if let Some(name) = plain_name(start) {
            let mut parts = vec![name];
            parts.extend(tails.iter().map_while(|t| member_name(t)));
            let (callee, used) = self.path(&parts, start);
            i = used - 1;
            if let Callee::Sig(sig) = &callee
                && self.is_unknown(sig)
                && !self.is_local_value(&parts[0])
            {
                self.unknown_callee(&parts[used - 1], argument_lists(&tails[i..]));
            }
            called.clone_from(&parts[i]);
            callee
        } else {
            let last = tails.is_empty();
            let ty = self.start(start, want.filter(|_| last));
            Callee::value(ty)
        };
        loop {
            let name_end = match i {
                0 => start.span.end.offset,
                _ => tails[i - 1].span.end.offset,
            };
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
                Callee::Sig(sig) if !sig.variants.is_empty() => sig.list_count(),
                Callee::Sig(sig) if sig.lists.is_empty() => self.apply_lists(&self.value_of(sig)),
                Callee::Sig(sig) => sig.lists.len(),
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
                Callee::Sig(sig) if lists.is_empty() => {
                    let sig = sig.clone();
                    if sig.has_by_name() {
                        self.unsupported(node);
                    }
                    self.function_value(&sig, &targs, want)
                }
                Callee::Sig(_) if java_member.is_some() => java_member.unwrap_or(Ty::Undetermined),
                Callee::Sig(sig) => self.apply(&sig.clone(), &targs, &lists, want),
                Callee::Builtin(name) => {
                    let name = name.clone();
                    let ty = self.builtin(&name, start, &targs, &lists, want);
                    if let Some((_, member)) = name.rsplit_once('.')
                        && ty == Ty::Undetermined
                    {
                        self.unknown_callee(member, lists.iter().copied());
                    }
                    ty
                }
            };
            self.record_chosen(name_end);
            if let Callee::Sig(sig) = &callee
                && flat_map.is_none()
            {
                self.called(name_end, &called, &sig.clone());
            }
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
                called.clone_from(&name);
                if ["toString", "equals", "hashCode"].contains(&name.as_str()) {
                    self.need(&ty);
                }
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
                if name == "nextInt"
                    && matches!(
                        ty.head_con(),
                        Some("Random" | "scala.util.Random" | "java.util.Random")
                    )
                {
                    let count = list.map_or(0, |l| arguments(l).len());
                    if count <= 1 {
                        callee = Callee::Sig(Sig::function(vec![con("Int"); count], con("Int")));
                        continue;
                    }
                }
                let member = self.member(&ty, &name);
                if member.as_ref().is_none_or(|sig| self.is_unknown(sig)) {
                    self.unknown_callee(&name, argument_lists(&tails[i..]));
                }
                callee = match member {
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
                ty = self.told_apart((from, end), start, ty, &cases);
                ty = self.clauses(&cases, &ty, want);
            } else {
                let lists = argument_lists(&tails[i - 1..]).take(self.apply_lists(&ty));
                let lists: Vec<&CstNode> = lists.collect();
                if !lists.is_empty() {
                    i += lists.len() - 1;
                    ty = self.apply_value(&ty, &lists, want);
                    self.record_chosen(end);
                }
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
            "Some" | "Option" | "scala.Option" | "Option.apply" | "scala.Option.apply" => {
                let wanted = element("Option");
                let found: Vec<Ty> = items
                    .iter()
                    .map(|i| self.argument(i, wanted.as_ref()))
                    .collect();
                let value = wanted
                    .filter(is_determined)
                    .or_else(|| found.into_iter().next());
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
                let wanted = element(list).filter(|w| *w != Ty::Undetermined);
                let constants: Vec<bool> =
                    (items.iter()).map(|i| self.is_int_constant(i)).collect();
                let found = self.branches(&constants, wanted.as_ref(), &mut |this, i, want| {
                    this.argument(items[i], want)
                });
                let item = wanted.filter(is_determined).unwrap_or(found);
                return Ty::app(con(list), item);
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
        let wanted = if of_math && real {
            double.clone()
        } else {
            con(FREE)
        };
        let found: Vec<Ty> = items
            .iter()
            .map(|i| self.argument(i, Some(&wanted)))
            .collect();
        let parts: Vec<String> = name.split('.').map(str::to_owned).collect();
        let expanded = self.ctx.expand_stdlib_candidates(&parts);
        let is_println = expanded.iter().any(|p| {
            matches!(
                p.join(".").as_str(),
                "println"
                    | "Console.println"
                    | "Console.out.println"
                    | "Predef.println"
                    | "scala.Console.println"
                    | "scala.Console.out.println"
                    | "scala.Predef.println"
            )
        });
        let is_sys_error = expanded
            .iter()
            .any(|p| matches!(p.join(".").as_str(), "sys.error" | "scala.sys.error"));
        let is_parse_unsigned_int = expanded.iter().any(|p| {
            matches!(
                p.join(".").as_str(),
                "Integer.parseUnsignedInt" | "java.lang.Integer.parseUnsignedInt"
            )
        });
        let is_quote_replacement = expanded.iter().any(|p| {
            matches!(
                p.join(".").as_str(),
                "Matcher.quoteReplacement" | "java.util.regex.Matcher.quoteReplacement"
            )
        });
        let is_long_rotate_left = expanded.iter().any(|p| {
            matches!(
                p.join(".").as_str(),
                "Long.rotateLeft" | "java.lang.Long.rotateLeft"
            )
        });
        let is_pattern_compile = expanded.iter().any(|p| {
            matches!(
                p.join(".").as_str(),
                "Pattern.compile" | "java.util.regex.Pattern.compile"
            )
        });
        let is_byte_buffer_wrap = expanded.iter().any(|p| {
            matches!(
                p.join(".").as_str(),
                "ByteBuffer.wrap" | "java.nio.ByteBuffer.wrap"
            )
        });
        let is_thread_sleep = expanded.iter().any(|p| {
            matches!(
                p.join(".").as_str(),
                "Thread.sleep" | "java.lang.Thread.sleep"
            )
        });
        let is_current_time_millis = expanded.iter().any(|p| {
            matches!(
                p.join(".").as_str(),
                "System.currentTimeMillis" | "java.lang.System.currentTimeMillis"
            )
        });
        let is_nano_time = expanded.iter().any(|p| {
            matches!(
                p.join(".").as_str(),
                "System.nanoTime" | "java.lang.System.nanoTime"
            )
        });
        let is_path_of = expanded.iter().any(|p| {
            matches!(
                p.join(".").as_str(),
                "Path.of" | "java.nio.file.Path.of" | "Paths.get" | "java.nio.file.Paths.get"
            )
        });
        let random_ret = expanded.iter().find_map(|p| match p.join(".").as_str() {
            "Random" | "Random.apply" | "scala.util.Random" | "scala.util.Random.apply"
                if found.len() <= 1 =>
            {
                Some(con("Random"))
            }
            "Random.nextInt" | "scala.util.Random.nextInt" if found.len() <= 1 => Some(con("Int")),
            "Random.nextLong" | "scala.util.Random.nextLong" if found.is_empty() => {
                Some(con("Long"))
            }
            "Random.nextBoolean" | "scala.util.Random.nextBoolean" if found.is_empty() => {
                Some(con("Boolean"))
            }
            "Random.nextFloat" | "scala.util.Random.nextFloat" if found.is_empty() => {
                Some(con("Float"))
            }
            "Random.nextDouble" | "scala.util.Random.nextDouble" if found.is_empty() => {
                Some(con("Double"))
            }
            "Random.setSeed" | "scala.util.Random.setSeed" if found.len() == 1 => Some(con("Unit")),
            _ => None,
        });
        if is_println {
            for ty in &found {
                self.operation(node, "println", ty);
            }
            return con("Unit");
        }
        if is_sys_error && found.len() == 1 {
            return con("Nothing");
        }
        if is_parse_unsigned_int && (found.len() == 1 || found.len() == 2) {
            return con("Int");
        }
        if is_quote_replacement && found.len() == 1 {
            return con("String");
        }
        if is_long_rotate_left && found.len() == 2 {
            return con("Long");
        }
        if is_pattern_compile && found.len() == 1 {
            return con("Pattern");
        }
        if is_byte_buffer_wrap && found.len() == 1 {
            return con("ByteBuffer");
        }
        if is_thread_sleep && (found.len() == 1 || found.len() == 2) {
            return con("Unit");
        }
        if (is_current_time_millis || is_nano_time) && found.is_empty() {
            return con("Long");
        }
        if is_path_of && !found.is_empty() {
            return con("Path");
        }
        if let Some(ty) = random_ret {
            return ty;
        }
        match (name, function, &found[..]) {
            (_, "abs" | "max" | "min", [first, rest @ ..]) if of_math => rest
                .iter()
                .try_fold(first.clone(), |a, b| promoted(&a, b))
                .filter(|t| rank(t).is_some())
                .unwrap_or(Ty::Undetermined),
            (_, "round", [x]) if of_math => con(if *x == con("Float") { "Int" } else { "Long" }),
            (_, "PI" | "E" | "Pi", []) if of_math => double,
            (_, _, [_]) if of_math && real => double,
            _ => crate::lower::constant_type(name)
                .or_else(|| {
                    expanded
                        .iter()
                        .find_map(|p| crate::lower::stdlib_constant_type(&p.join(".")))
                })
                .unwrap_or(Ty::Undetermined),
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
            if (wanted.as_ref()).is_none_or(|w| w.head_con() == class.head_con()) {
                return class.clone();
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
            self.need_instance(&ty);
            // The place of the braces that a class can have.
            self.record(parameters_of(new), &ty);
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
                if sig.as_ref().is_some_and(Sig::has_by_name) {
                    self.unsupported(node);
                }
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
                self.block(&block.map_or_else(Vec::new, block_stats), Some(&con(FREE)))
            } else {
                let text = escape.collect_text();
                match text.trim().strip_prefix('$') {
                    Some(name) if !name.is_empty() && !name.starts_with(['$', '"']) => {
                        match self.path(&[name.to_owned()], escape).0 {
                            Callee::Sig(sig) if !sig.variants.is_empty() => sig
                                .variants
                                .iter()
                                .find(|s| s.lists.is_empty())
                                .map_or(Ty::Undetermined, |s| self.value_of(s)),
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
            if *value == con("Any") && ty != *value {
                if matches!(ty, Ty::Pi { .. }) || ty.head_con().is_some() {
                    self.record(place_of(written), &Ty::app(con(UNBOX), ty.clone()));
                }
            } else if self.changes(value, &ty) {
                // The name holds the value, which keeps its form.
                ty = value.clone();
            }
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
        let list = Ty::app(con("List"), value.clone());
        let mut value = value;
        if *value == con("Any") && parts.len() > 1 {
            self.unbox(infix, &list, &parts);
            value = &list;
        }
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
            if *value == con("Any") {
                let ty = literal_type(literal).unwrap_or(Ty::Undetermined);
                self.record(place_of(literal), &Ty::app(con(EQUALS), ty));
            } else if is_real(value) && literal_type(literal).is_some_and(|t| is_integral(&t)) {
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
            let boxed = tuple(vec![con("Any"); items.len()]);
            let mut value = value;
            if *value == con("Any") {
                let parts: Vec<&CstNode> = items.iter().flatten().collect();
                self.unbox(node, &boxed, &parts);
                value = &boxed;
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
            if *value == con("Any") && has_symbol(node, "(") {
                self.unbox(node, &con("Unit"), &[]);
            }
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
        let mut value = value;
        let boxed = self.boxed_pattern(&parts, node);
        if *value == con("Any") {
            let items = arguments.and_then(|a| a.child_rule("Patterns"));
            let items = items.map_or_else(Vec::new, |i| nested(i, "PatternItem"));
            let items: Vec<&CstNode> = items.iter().flatten().collect();
            self.unbox(node, &boxed, &items);
            value = &boxed;
        }
        let Some(items) = arguments.and_then(|a| a.child_rule("Patterns")) else {
            return;
        };
        let item_nodes = nested(items, "PatternItem");
        let fields = if parts.is_empty() {
            Vec::new()
        } else {
            self.fields_of_pattern(&parts, value, item_nodes.len(), node)
        };
        for (i, item) in item_nodes.iter().enumerate() {
            if let Some(item) = item {
                let ty = fields.get(i).cloned().unwrap_or(Ty::Undetermined);
                self.pattern(item, &ty, vars);
            }
        }
    }

    /// Record that the pattern `node` for an `Any` only matches the values of the type `ty`. The
    /// arguments of the type are those that the patterns `parts` in it need.
    fn unbox(&mut self, node: &CstNode, ty: &Ty, parts: &[&CstNode]) {
        let mut ty = ty.clone();
        if parts.iter().all(|p| is_underscore(p)) {
            let (head, args) = ty.spine();
            ty = Ty::apps(head.clone(), vec![Ty::Undetermined; args.len()]);
        }
        self.record(place_of(node), &Ty::app(con(UNBOX), ty));
    }

    /// The type of the values that the constructor `parts` makes from `Any`.
    fn boxed_pattern(&self, parts: &[String], node: &CstNode) -> Ty {
        if parts.is_empty() {
            return Ty::Undetermined;
        }
        match self.path(parts, node) {
            (Callee::Builtin(name), _) => match name.as_str() {
                "Some" | "None" => Ty::app(con("Option"), con("Any")),
                "List" | "Nil" => Ty::app(con("List"), con("Any")),
                _ => Ty::Undetermined,
            },
            (Callee::Sig(sig), used) if used == parts.len() => {
                let any = sig.tparams.iter().map(|p| (p.clone(), con("Any")));
                self.result_of(&sig).subst_vars(&any.collect())
            }
            _ => Ty::Undetermined,
        }
    }

    /// The types of the fields of a constructor in a pattern for a value of the type `value`.
    fn fields_of_pattern(
        &self,
        parts: &[String],
        value: &Ty,
        count: usize,
        node: &CstNode,
    ) -> Vec<Ty> {
        let sig = match self.path(parts, node) {
            (Callee::Sig(sig), used) if used == parts.len() && sig.lists.is_empty() => {
                let recv_ty = self.value_of(&sig);
                if let Some(unapply_seq) = self.member(&recv_ty, "unapplySeq")
                    && let Some(ret) = unapply_seq.ret
                {
                    let (oh, oargs) = ret.spine();
                    if oh.head_con() == Some("Option") && oargs.len() == 1 {
                        let (lh, largs) = oargs[0].spine();
                        if lh.head_con() == Some("List") && largs.len() == 1 {
                            return vec![largs[0].clone(); count];
                        }
                    }
                }
                if let Some(unapply) = self.member(&recv_ty, "unapply")
                    && let Some(ret) = unapply.ret
                {
                    let (oh, oargs) = ret.spine();
                    if oh.head_con() == Some("Option") && oargs.len() == 1 {
                        let (th, targs) = oargs[0].spine();
                        if th.head_con().is_some_and(|h| h.starts_with("_Tuple")) {
                            return targs.into_iter().cloned().collect();
                        }
                        return vec![oargs[0].clone()];
                    }
                }
                return Vec::new();
            }
            (Callee::Sig(sig), used) if used == parts.len() && sig.ret.is_some() => sig,
            (Callee::Builtin(name), _) if name == "Some" => {
                let (head, args) = value.spine();
                return if head.head_con() == Some("Option") {
                    args.into_iter().cloned().collect()
                } else {
                    Vec::new()
                };
            }
            (Callee::Builtin(name), _) if name == "List" => {
                let (head, args) = value.spine();
                let elem = if head.head_con() == Some("List") && args.len() == 1 {
                    args[0].clone()
                } else {
                    Ty::Undetermined
                };
                return vec![elem; count];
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

/// The place of the type of the value that the clauses starting with `first` match. Neither an
/// expression nor [`parameters_of`] is there.
pub(crate) fn place_of_matched(first: &CstNode) -> Place {
    let start = first.span.start.offset;
    (start + 1, start)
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

/// Whether all of `ty` is known, where the type parameters of `sig` are not.
fn is_written_type(ty: &Ty, sig: &Sig) -> bool {
    let mut vars = Vec::new();
    ty.free_vars(&mut vars);
    let named = vars.iter().map(|v| (v.clone(), con("Any"))).collect();
    is_determined(&ty.subst_vars(&named)) && vars.iter().all(|v| !sig.tparams.contains(v))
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
