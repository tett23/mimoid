//! Type checking of a Koka file before the lowering (ADR 0061).
//!
//! The checker infers the types of expressions with the shared type core of ADR 0057
//! ([`Ty`], [`Subst`], [`unify`]): Hindley-Milner with the declared types of top-level
//! functions where they are given, and generalization of the undeclared ones, checked in
//! dependency order. Effect rows are skipped. A function type is the constructor
//! `->N` applied to its `N` parameter types and its result; an implicit parameter `?name : T`
//! appears among the parameters as `?name` applied to `T`.
//!
//! A name found in several definitions of one resolution step (ADR 0052) is an overload. The
//! checker selects the one candidate whose type unifies with the argument types and the
//! expected result type, fills the implicit parameters the call leaves out by the same
//! selection, and records the choice as a [`Plan`] for the lowering, keyed by the position of
//! the name in the source. Anything the checker does not model has the undetermined type,
//! which unifies with every type, so only the selection of a function reports errors.

use crate::lower::{
    COPY_NAME, CtorDecl, DefKind, Import, Rest, RestBody, Scope, ambiguous_name, atom_literal,
    clause_block, collect_stmt_seqs, ctor_decls, ctor_symbol, declaration, default_pub, field_name,
    find_token_kind, group_suffixes, handler_ops, ill_formed_context, included_modules,
    is_context_hole, is_dotted_applier, is_list_pattern, is_pub_in, is_return_clause,
    is_stdlib_module, op_key, op_of_key, op_prec, runs_the_rest, shared_fields, signature_imports,
    split_qualified, top_decls, top_defs, with_binder, with_callee, with_handler,
};
use mimoid_lang_common::ast_kit::fold_infix;
use mimoid_lang_common::names::{ExportedName, ModulePath, NameKind};
use mimoid_lang_common::peghs::{CstNode, Pos};
use mimoid_lang_common::types::{Subst, Ty, unify};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// The deepest chain of implicit arguments the checker fills: an implicit argument whose own
/// implicit parameters need another level counts one more.
pub(crate) const MAX_IMPLICIT_DEPTH: usize = 8;

/// The prefix of the hidden names that carry the type of a function between inputs.
pub(crate) const TYPE_PREFIX: &str = "%ty:";

/// The prefix of the hidden names that carry a public type alias between inputs.
const ALIAS_PREFIX: &str = "%alias:";

/// The prefix of the hidden names that record a declared type's defining module.
const TYPEDEF_PREFIX: &str = "%typedef:";

/// Prefix of the hidden names that mark the symbols that are values, not functions (ADR 0309).
const VAL_PREFIX: &str = "%val:";

/// The constructor that marks the type of a local function, whose type variables each use
/// instantiates.
const LOCAL_SCHEME: &str = "%scheme";

const LOCAL_MONO_FUN: &str = "%local-fun";

fn matches_callable_stem(a: &str, b: &str) -> bool {
    let (aq, a) = a.rsplit_once('/').unwrap_or(("", a));
    let (bq, b) = b.rsplit_once('/').unwrap_or(("", b));
    aq == bq && a.eq_ignore_ascii_case(b)
}

fn matches_callable_or_suffix(raw: &str, name: &str) -> bool {
    if matches_callable_stem(raw, name) {
        return true;
    }
    raw.match_indices('/')
        .any(|(i, _)| matches_callable_stem(&raw[i + 1..], name))
}

fn is_local_fun(ty: &Ty) -> bool {
    matches!(ty, Ty::App(mark, _) if **mark == Ty::con(LOCAL_SCHEME) || **mark == Ty::con(LOCAL_MONO_FUN))
}

/// Maximum depth when transitively expanding nested type aliases (ADR 0074).
const MAX_ALIAS_DEPTH: usize = 32;

/// The source position of a name, which the lowering looks plans up by.
pub(crate) type Key = (usize, usize);

pub(crate) fn key(node: &CstNode) -> Key {
    (node.span.start.offset, node.span.end.offset)
}

/// One argument of a call in the parameter order of the selected function.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Arg {
    /// The `i`-th argument the source gives (the receiver of `x.f` is the first).
    Given(usize),
    /// An implicit argument the call leaves out.
    Implicit(ImplicitVal),
    /// The default value of the `i`-th parameter, which the call leaves out (ADR 0058).
    Default(usize),
}

/// A value the checker selected for an implicit parameter or a function name used as a value.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ImplicitVal {
    /// No value (the `?hdiv` witness, ADR 0058).
    Unit,
    /// A local binding of that name.
    Local(String),
    /// A local function whose implicit and optional parameters `args` fills, as in `Global`.
    LocalFn {
        name: String,
        arity: usize,
        args: Vec<Arg>,
    },
    /// A top-level function; `args` are its parameters, where `Given(i)` is the `i`-th of the
    /// `arity` explicit parameters of the function value.
    Global {
        sym: String,
        arity: usize,
        args: Vec<Arg>,
        /// True when the implicit expects a non-function value returned by a 0-arg `fun`/`val`.
        value: bool,
    },
}

/// Action selected on a `raw ctl` clause's `rcontext` binding (ADR 0463, ADR 0464).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResumeContextAction {
    Resume,
    ResumeShallow,
    Finalize,
}

const RESUME_CONTEXT_TY: &str = "@resume-context";

fn resume_context_ty(value: Ty, result: Ty) -> Ty {
    Ty::app(Ty::app(Ty::con(RESUME_CONTEXT_TY), value), result)
}

fn split_resume_context_ty(ty: &Ty) -> Option<(Ty, Ty)> {
    let Ty::App(head, result) = ty else {
        return None;
    };
    let Ty::App(con, value) = head.as_ref() else {
        return None;
    };
    matches!(con.as_ref(), Ty::Con(name) if name == RESUME_CONTEXT_TY)
        .then(|| ((**value).clone(), (**result).clone()))
}

/// What the lowering does at a name the checker selected.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Plan {
    /// Call `sym` with `args`; `ret` is the type of the result.
    Call {
        sym: String,
        args: Vec<Arg>,
        ret: Ty,
    },
    /// A function name used as a value.
    Value(ImplicitVal),
    /// Call the local binding `name` with `args`, when they are not those of the call in its
    /// order (ADR 0309).
    Apply { name: String, args: Vec<Arg> },
    /// `!r` of a reference or a local variable: read it (ADR 0058).
    Deref,
    /// A call of the function that the `val` with this symbol has.
    CallValue(String),
    /// A `resume` or `finalize` call on the `rcontext` bound by a `raw ctl` clause (ADR 0463).
    ResumeContext(ResumeContextAction),
    /// A constructor pattern whose arguments are not one for each field in their order: the
    /// argument for each field, if any (ADR 0327).
    Fields(Vec<Option<usize>>),
    /// An overloaded constructor pattern disambiguated by the scrutinee type.
    PatCtor {
        sym: String,
        slots: Option<Vec<Option<usize>>>,
    },
    /// A builtin operator on operands of this type: `int`, `float64`, `bool`, `char`, `string`
    /// or `ssize_t`. Any other type at the end of the check, and an operator without a plan,
    /// is an error (ADR 0225, ADR 0309).
    RawOp(Ty),
}

/// One definition a name may refer to.
#[derive(Debug, Clone)]
struct Cand {
    sym: String,
    module: String,
    /// The display name, such as `int/tag`.
    name: String,
    ty: Option<Ty>,
    /// A definition of the same module (`true`) shadows the imported ones that also fit.
    local: bool,
    /// A lexical binding from `env` (an implicit parameter or locally qualified local function).
    in_env: bool,
    /// A `val` or an `extern` value: its name alone has the value, and is not a function.
    is_val: bool,
}

enum Found {
    Local(Ty),
    EffectOp(String, Ty),
    Funcs(Vec<Cand>),
    Ctor(String, Ty),
    Other,
}

/// A top-level function of the file being checked.
/// A top-level function, `val` (a function of no parameters), `extern` or field accessor.
struct TopFn<'a> {
    raw: String,
    sym: String,
    params: Vec<ParamInfo>,
    result: Option<Ty>,
    /// The `Parameters` node of a `FunDecl`, if any, for destructuring parameter patterns.
    params_node: Option<&'a CstNode>,
    /// The `BlockExpr` of the body; `None` for an `extern` and an accessor.
    body: Option<&'a CstNode>,
    declared: Option<Ty>,
    public: bool,
    is_val: bool,
}

impl TopFn<'_> {
    fn is_value(&self) -> bool {
        // An `extern` value: its type is not that of a function.
        let extern_value = |t: &Ty| split_fun(t).is_none();
        self.is_val || self.declared.as_ref().is_some_and(extern_value)
    }
}

/// The top-level definitions of a file that the checker types (ADR 0058, ADR 0061).
fn top_fns<'a>(root: &'a CstNode, module: &ModulePath) -> Vec<TopFn<'a>> {
    let mut accs = accessors(root).into_iter();
    let testers: BTreeMap<String, (Ty, bool)> = ctor_decls(root)
        .into_iter()
        .filter(|c| !c.single)
        .map(|c| {
            let owner = ctor_result(&c);
            (c.name, (owner, c.public && c.type_pub))
        })
        .collect();
    let default = default_pub(root);
    let public_of = |n: &CstNode| is_pub_in(n, default);
    let mut fns = Vec::new();
    // The `PureDecl` of each function and `val`, for its visibility.
    let mut pure: BTreeMap<(usize, usize), bool> = BTreeMap::new();
    for td in top_decls(root) {
        if let Some(pd) = td.child_rule("PureDecl")
            && let Some(inner) = pd
                .child_rule("FunDecl")
                .or_else(|| pd.child_rule("ValDecl"))
        {
            pure.insert(key(inner), public_of(pd));
        }
    }
    for d in top_defs(root, module) {
        let f = match d.kind {
            DefKind::Fun(fd) => TopFn {
                raw: d.raw,
                sym: d.sym,
                params: fun_params(fd),
                result: fun_result(fd),
                params_node: fd
                    .child_rule("FunDef")
                    .and_then(|d| d.child_rule("Parameters")),
                body: fd
                    .child_rule("BodyExpr")
                    .and_then(|be| be.child_rule("BlockExpr")),
                declared: declared_type(fd),
                public: pure.get(&key(fd)).copied().unwrap_or(false),
                is_val: false,
            },
            DefKind::Val(vd) => {
                let result = vd
                    .child_rule("Binder")
                    .and_then(|b| b.child_rule("TypeAnnot"))
                    .and_then(|ta| ta.child_rule("PType"))
                    .map(read_type);
                TopFn {
                    raw: d.raw,
                    sym: d.sym,
                    params: Vec::new(),
                    declared: result.clone().map(|t| fun_ty(Vec::new(), t)),
                    result,
                    params_node: None,
                    body: vd.child_rule("BlockExpr"),
                    public: pure.get(&key(vd)).copied().unwrap_or(false),
                    is_val: true,
                }
            }
            DefKind::Extern(ed) => TopFn {
                raw: d.raw,
                sym: d.sym,
                params: Vec::new(),
                result: None,
                params_node: None,
                body: None,
                declared: Some(extern_type(ed)),
                public: is_pub_in(ed, default),
                is_val: false,
            },
            DefKind::Accessor { .. } => {
                let Some(acc) = accs.next() else { continue };
                TopFn {
                    raw: d.raw,
                    sym: d.sym,
                    params: Vec::new(),
                    result: None,
                    params_node: None,
                    body: None,
                    declared: Some(fun_ty(vec![acc.owner], acc.field)),
                    public: acc.public,
                    is_val: false,
                }
            }
            DefKind::Tester { ctor } => {
                let Some((owner, public)) = testers.get(&ctor).cloned() else {
                    continue;
                };
                TopFn {
                    raw: d.raw,
                    sym: d.sym,
                    params: Vec::new(),
                    result: None,
                    params_node: None,
                    body: None,
                    declared: Some(fun_ty(vec![owner], Ty::con("bool"))),
                    public,
                    is_val: false,
                }
            }
            DefKind::Copy { ctor, .. } => {
                let Some(c) = ctor_decls(root).into_iter().find(|c| c.name == ctor) else {
                    continue;
                };
                let owner = ctor_result(&c);
                let mut params = vec![owner.clone()];
                params.extend(c.fields.iter().map(|f| {
                    let t = bind_type_vars(&field_type(f), &c.type_params);
                    match field_name(f) {
                        Some(name) => optional_param(&name, t),
                        None => t,
                    }
                }));
                TopFn {
                    raw: d.raw,
                    sym: d.sym,
                    params: Vec::new(),
                    result: None,
                    params_node: None,
                    body: None,
                    declared: Some(fun_ty(params, owner)),
                    public: c.public,
                    is_val: false,
                }
            }
        };
        fns.push(f);
    }
    fns
}

fn is_pub_decl(decl: &CstNode) -> bool {
    decl.child_rule("Visibility")
        .is_some_and(|v| v.collect_text().trim() != "private")
}

fn read_decl_params(dp: &CstNode) -> Vec<Ty> {
    dp.child_rules("DeclParam")
        .into_iter()
        .map(|p| {
            let pt = p.child_rule("ParamType");
            let name = pt
                .and_then(|pt| pt.child_rule("ParamId"))
                .map(|n| n.collect_text().trim().to_owned())
                .unwrap_or_default();
            let t = pt
                .and_then(|pt| pt.child_rule("ParameterType"))
                .map_or(Ty::Undetermined, read_type);
            match name.strip_prefix('?') {
                Some(n) => implicit_param(n, t),
                None if p.child_rule("DefaultExpr").is_some() => optional_param(&name, t),
                None if !name.is_empty() && name != "_" => named_param(&name, t),
                None => t,
            }
        })
        .collect()
}

/// The type of an `OpDecl` inside an `EffectDecl` (ADR 0115).
fn op_decl_type(ed: &CstNode, od: &CstNode) -> Ty {
    let params = od
        .child_rule("DeclParams")
        .map(read_decl_params)
        .unwrap_or_default();
    let ret = od.child_rule("TResult").map_or(Ty::Undetermined, read_type);
    // An operation of a named effect takes the handler, which has no lowering.
    if ed.has_token("named") {
        return Ty::Undetermined;
    }
    // An operation `val x : t` is read by its name (ADR 0309).
    let t = if od.child_rule("DeclParams").is_none() {
        ret
    } else {
        fun_ty(params, ret)
    };
    let mut tp: Vec<String> = ed
        .child_rule("EffectBody")
        .and_then(|eb| eb.child_rule("TypeKindParams"))
        .map(tbinder_names)
        .unwrap_or_default();
    if let Some(op_tp) = od.child_rule("TypeParams") {
        tp.extend(tbinder_names(op_tp));
    }
    bind_type_vars(&t, &tp)
}

/// The type of an `extern`: `name : type` or `name(params) : result`.
fn extern_type(ed: &CstNode) -> Ty {
    let Some(et) = ed.child_rule("ExternType") else {
        return Ty::Undetermined;
    };
    if let Some(pt) = et.child_rule("PType") {
        return read_type(pt);
    }
    let params = et
        .child_rule("DeclParams")
        .map(read_decl_params)
        .unwrap_or_default();
    let ret = et.child_rule("TResult").map_or(Ty::Undetermined, read_type);
    let t = fun_ty(params, ret);
    let tp = et
        .child_rule("TypeParams")
        .map(tbinder_names)
        .unwrap_or_default();
    bind_type_vars(&t, &tp)
}

/// The parameter types and the result type of an `extern` (ADR 0065).
pub(crate) fn extern_signature(ed: &CstNode) -> (Vec<Ty>, Ty) {
    let t = extern_type(ed);
    let (head, args) = t.spine();
    match head {
        Ty::Con(c) if c.starts_with("->") && !args.is_empty() => {
            let mut ts: Vec<Ty> = args.into_iter().cloned().collect();
            let ret = ts.pop().unwrap_or(Ty::Undetermined);
            // An implicit or optional parameter is its marker applied to the type.
            let params = ts
                .into_iter()
                .map(|p| match p {
                    Ty::App(m, inner) if matches!(&*m, Ty::Con(n) if n.starts_with('?')) => *inner,
                    other => other,
                })
                .collect();
            (params, ret)
        }
        _ => (Vec::new(), t.clone()),
    }
}

/// The type of a field accessor `type/field` of a type with one constructor (ADR 0058).
struct Accessor {
    owner: Ty,
    field: Ty,
    public: bool,
}

fn accessors(root: &CstNode) -> Vec<Accessor> {
    let mut out = Vec::new();
    for c in ctor_decls(root).into_iter().filter(|c| c.single) {
        let owner = ctor_result(&c);
        for f in &c.fields {
            if field_name(f).is_none() {
                continue;
            }
            out.push(Accessor {
                owner: owner.clone(),
                field: bind_type_vars(&field_type(f), &c.type_params),
                public: c.type_pub || is_pub_decl(f),
            });
        }
    }
    for sf in shared_fields(root) {
        let owner = ctor_result(&sf.owner_ctor);
        out.push(Accessor {
            owner,
            field: bind_type_vars(&field_type(sf.field_node), &sf.owner_ctor.type_params),
            public: sf.public,
        });
    }
    out
}

fn field_type(cb: &CstNode) -> Ty {
    cb.child_rule("ParamType")
        .and_then(|p| p.child_rule("ParameterType"))
        .map_or(Ty::Undetermined, read_type)
}

fn ctor_result(c: &CtorDecl<'_>) -> Ty {
    Ty::apps(
        Ty::Con(norm_type_con(&c.type_name).to_owned()),
        c.type_params.iter().map(|p| Ty::Var(p.clone())).collect(),
    )
}

/// The name the checker gives a type constructor: the tuples and `unit` of `std/core/types`
/// are the types of the tuple and unit expressions.
fn norm_type_con(name: &str) -> &str {
    match name {
        "tuple2" => "(,)",
        "tuple3" => "(,,)",
        "tuple4" => "(,,,)",
        "tuple5" => "(,,,,)",
        "unit" => "()",
        other => other,
    }
}

type Env = BTreeMap<String, Ty>;

/// A parameter of a function type: the name of an implicit one, and its type.
type Param = (Option<String>, Ty);

/// An argument a call gives: its name in `name = e`, its type and its position.
#[derive(Debug, Clone)]
struct Actual {
    name: Option<String>,
    ty: Ty,
    at: Pos,
}

impl Actual {
    fn new(node: &CstNode, ty: Ty) -> Self {
        Self {
            name: None,
            ty,
            at: node.span.start,
        }
    }
}

/// The function type a call with `args` wants, for an error message.
fn wanted(args: &[Actual], ret: Ty) -> Ty {
    fun_ty(args.iter().map(|a| a.ty.clone()).collect(), ret)
}

// ---- types ---------------------------------------------------------------------------

fn fun_ty(params: Vec<Ty>, ret: Ty) -> Ty {
    let head = Ty::Con(format!("->{}", params.len()));
    Ty::apps(head, params.into_iter().chain([ret]).collect())
}

fn implicit_param(name: &str, t: Ty) -> Ty {
    Ty::app(Ty::Con(format!("?{name}")), t)
}

/// A required named parameter: `?:name` applied to its type (ADR 0076).
fn named_param(name: &str, t: Ty) -> Ty {
    Ty::app(Ty::Con(format!("?:{name}")), t)
}

/// A parameter with a default value: `?=name` applied to its type (ADR 0058).
fn optional_param(name: &str, t: Ty) -> Ty {
    Ty::app(Ty::Con(format!("?={name}")), t)
}

/// A parameter as `split_fun` gives it, back in a function type.
fn marked(name: &Option<String>, t: &Ty) -> Ty {
    match name {
        Some(n) => Ty::app(Ty::Con(format!("?{n}")), t.clone()),
        None => t.clone(),
    }
}

/// The type of parameter `p` in a function type.
fn param_ty(p: &ParamInfo, t: Ty) -> Ty {
    if p.implicit {
        implicit_param(&p.name, t)
    } else if p.optional {
        optional_param(&p.name, t)
    } else if !p.name.is_empty() && p.name != "_" {
        named_param(&p.name, t)
    } else {
        t
    }
}

/// Whether a parameter of a function type is implicit (named, not optional or plain named).
pub(crate) fn is_implicit(name: &Option<String>) -> bool {
    name.as_deref().is_some_and(|n| !n.starts_with(['=', ':']))
}

/// Whether a parameter of a function type has a default value.
pub(crate) fn is_optional(name: &Option<String>) -> bool {
    name.as_deref().is_some_and(|n| n.starts_with('='))
}

fn param_raw_name(name: &Option<String>) -> Option<&str> {
    name.as_deref()
        .map(|n| n.strip_prefix(['=', ':']).unwrap_or(n))
}

/// The parameters (with the name of each implicit one) and the result of a function type.
pub(crate) fn split_fun(t: &Ty) -> Option<(Vec<Param>, Ty)> {
    let (head, args) = t.spine();
    let Ty::Con(c) = head else { return None };
    let n: usize = c.strip_prefix("->")?.parse().ok()?;
    if args.len() != n + 1 {
        return None;
    }
    let params = args[..n]
        .iter()
        .map(|p| match p.spine() {
            (Ty::Con(h), a) if h.starts_with('?') && a.len() == 1 => {
                (Some(h[1..].to_owned()), a[0].clone())
            }
            _ => (None, (*p).clone()),
        })
        .collect();
    Some((params, args[n].clone()))
}

/// The function type of the required explicit parameters only, without name markers.
fn explicit_fun(params: &[Param], ret: &Ty) -> Ty {
    fun_ty(
        params
            .iter()
            .filter(|(n, _)| !is_implicit(n) && !is_optional(n))
            .map(|(_, t)| t.clone())
            .collect(),
        ret.clone(),
    )
}

fn instantiate_with_map(t: &Ty, s: &mut Subst) -> (Ty, BTreeMap<String, Ty>) {
    let mut vars = Vec::new();
    t.free_vars(&mut vars);
    let map: BTreeMap<String, Ty> = vars.into_iter().map(|v| (v, s.fresh())).collect();
    let inst = t.subst_vars(&map);
    (inst, map)
}

fn instantiate(t: &Ty, s: &mut Subst) -> Ty {
    instantiate_with_map(t, s).0
}

/// Replace the unsolved metavariables of `t` by quantified type variables.
fn generalize(t: &Ty) -> Ty {
    match t {
        Ty::Meta(m) => Ty::Var(format!("%{m}")),
        Ty::App(f, a) => Ty::app(generalize(f), generalize(a)),
        other => other.clone(),
    }
}

fn con_name(t: &Ty) -> Option<&str> {
    match t {
        Ty::Con(c) => Some(c),
        _ => None,
    }
}

/// A Koka rendering of a type for error messages.
pub(crate) fn show_ty(t: &Ty) -> String {
    if let Some((params, ret)) = split_fun(t) {
        let ps: Vec<String> = params
            .iter()
            .map(|(n, p)| match n {
                Some(n) if n.starts_with(['=', ':']) => {
                    format!("{} : {}", &n[1..], show_ty(p))
                }
                Some(n) => format!("?{n} : {}", show_ty(p)),
                None => show_ty(p),
            })
            .collect();
        return format!("({}) -> {}", ps.join(", "), show_ty(&ret));
    }
    let (head, args) = t.spine();
    match head {
        Ty::Con(c) if c.starts_with("(,") => format!(
            "({})",
            args.iter()
                .map(|a| show_ty(a))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Ty::Con(c) if args.is_empty() => c.clone(),
        Ty::Con(c) => format!(
            "{c}<{}>",
            args.iter()
                .map(|a| show_ty(a))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Ty::Var(v) if v.starts_with('%') => "_".to_owned(),
        Ty::Var(v) => v.clone(),
        _ => "_".to_owned(),
    }
}

fn tuple_ty(items: Vec<Ty>) -> Ty {
    let head = Ty::Con(format!("({})", ",".repeat(items.len() - 1)));
    Ty::apps(head, items)
}

fn unit_ty() -> Ty {
    Ty::con("()")
}

fn list_ty(elem: Ty) -> Ty {
    Ty::app(Ty::con("list"), elem)
}

/// A Koka type variable: one lowercase letter and digits, possibly module-qualified.
fn is_type_var(name: &str) -> bool {
    let base = name.rsplit('/').next().unwrap_or(name);
    let mut cs = base.chars();
    cs.next().is_some_and(|c| c.is_ascii_lowercase()) && cs.all(|c| c.is_ascii_digit())
}

/// Read a type: `PType`, `TArrow`, `TResult`, `TAtom` or `ParameterType`.
fn read_type(n: &CstNode) -> Ty {
    read_type_with(n, &mut || Ty::Undetermined)
}

fn read_type_with(n: &CstNode, some_type: &mut impl FnMut() -> Ty) -> Ty {
    match n.kind.as_str() {
        "PTypeScheme" | "PType" | "ParameterType" | "AnnTypeK" | "TypeAnnotPar" | "TypeAnnot" => {
            if n.has_token("?") && n.kind != "AnnTypeK" {
                return Ty::Undetermined;
            }
            let inner = if let Some(ta) = n.child_rule("TArrow") {
                read_type_with(ta, some_type)
            } else if let Some(p) = n.child_rule("PType") {
                read_type_with(p, some_type)
            } else if let Some(r) = n.child_rule("TResult") {
                read_type_with(r, some_type)
            } else {
                Ty::Undetermined
            };
            if n.kind == "PType"
                && let Some(tbs) = n.child_rule("TBinders")
            {
                let names = tbinder_names(tbs);
                // `some<a>` leaves `a` to the inference.
                if n.has_token("some") {
                    let map = names.into_iter().map(|n| (n, some_type())).collect();
                    return bind_type_vars_in(&inner, &map);
                }
                return bind_type_vars(&inner, &names);
            }
            inner
        }
        "TArrow" => {
            let Some(atom) = n.child_rule("TAtom") else {
                return Ty::Undetermined;
            };
            match n.child_rule("TResult") {
                None => read_type_with(atom, some_type),
                Some(res) => {
                    let params = if atom.child_rule("TId").is_none()
                        && atom.child_rule("TEffect").is_none()
                        && atom.child_rule("TypeApp").is_none()
                    {
                        atom.child_rules("ParamTypeX")
                            .into_iter()
                            .map(|arg| read_param_type_x(arg, some_type))
                            .collect()
                    } else {
                        vec![read_type_with(atom, some_type)]
                    };
                    fun_ty(params, read_type_with(res, some_type))
                }
            }
        }
        "TResult" => {
            let atoms = n.child_rules("TAtom");
            atoms
                .last()
                .map_or(Ty::Undetermined, |a| read_type_with(a, some_type))
        }
        "TAtom" => {
            if let Some(tid) = n.child_rule("TId") {
                let name = tid.collect_text().trim().to_owned();
                if name == "_" || name.starts_with('_') {
                    return Ty::Undetermined;
                }
                let args: Vec<Ty> = n
                    .child_rule("TypeApp")
                    .map(|ta| {
                        ta.child_rules("AnnTypeK")
                            .into_iter()
                            .map(|arg| read_type_with(arg, some_type))
                            .collect()
                    })
                    .unwrap_or_default();
                let head = if is_type_var(&name) {
                    Ty::Var(name)
                } else {
                    Ty::Con(norm_type_con(&name).to_owned())
                };
                return Ty::apps(head, args);
            }
            if n.child_rule("TEffect").is_some() {
                return Ty::Undetermined;
            }
            let text = n.collect_text();
            let text = text.trim();
            if text == "()" {
                return unit_ty();
            }
            if let Some(ta) = n.child_rule("TypeApp") {
                // `(,)<a, b>`
                let args: Vec<Ty> = ta
                    .child_rules("AnnTypeK")
                    .into_iter()
                    .map(|arg| read_type_with(arg, some_type))
                    .collect();
                if args.len() >= 2 {
                    return tuple_ty(args);
                }
                return Ty::Undetermined;
            }
            let items: Vec<Ty> = n
                .child_rules("ParamTypeX")
                .into_iter()
                .map(|arg| read_param_type_x(arg, some_type))
                .collect();
            match items.len() {
                0 => unit_ty(),
                1 => items.into_iter().next().unwrap_or(Ty::Undetermined),
                _ => tuple_ty(items),
            }
        }
        _ => Ty::Undetermined,
    }
}

fn read_param_type_x(p: &CstNode, some_type: &mut impl FnMut() -> Ty) -> Ty {
    p.child_rule("ParameterType")
        .map_or(Ty::Undetermined, |t| read_type_with(t, some_type))
}

/// One parameter of a function definition: its name, whether it is implicit and its
/// declared type.
#[derive(Clone)]
pub(crate) struct ParamInfo {
    pub name: String,
    pub implicit: bool,
    pub annot: Option<Ty>,
    /// The names of the parameters in an annotation of a function type.
    pub names: Vec<Option<String>>,
    /// The parameter has a default value (`precision : int = -21`, ADR 0058).
    pub optional: bool,
}

pub(crate) fn read_params(params: &CstNode) -> Vec<ParamInfo> {
    read_params_with(params, read_type)
}

fn read_params_with(
    params: &CstNode,
    mut annotation: impl FnMut(&CstNode) -> Ty,
) -> Vec<ParamInfo> {
    let mut out = Vec::new();
    for p in params.child_rules("Parameter") {
        if let Some(pn) = p.child_rule("ParNormal") {
            let name = pn
                .child_rule("PatAtom")
                .map(|pa| pa.collect_text().trim().to_owned())
                .unwrap_or_else(|| "_".to_owned());
            out.push(ParamInfo {
                name,
                implicit: false,
                annot: pn.child_rule("TypeAnnotPar").map(&mut annotation),
                names: pn
                    .child_rule("TypeAnnotPar")
                    .and_then(written_names)
                    .unwrap_or_default(),
                optional: pn.child_rule("DefaultExpr").is_some(),
            });
        } else if let Some(pi) = p.child_rule("ParImplicit") {
            let text = pi
                .child_rule("ImplicitName")
                .map(|n| n.collect_text().trim().to_owned())
                .unwrap_or_default();
            out.push(ParamInfo {
                name: text.trim_start_matches('?').to_owned(),
                implicit: true,
                annot: pi.child_rule("TypeAnnotPar").map(&mut annotation),
                names: Vec::new(),
                optional: false,
            });
        }
    }
    out
}

fn fun_type_params(fd: &CstNode) -> Vec<String> {
    let mut out = fd
        .child_rule("SQuantifier")
        .map(tbinder_names)
        .unwrap_or_default();
    if let Some(tp) = fd
        .child_rule("FunDef")
        .and_then(|d| d.child_rule("TypeParams"))
    {
        out.extend(tbinder_names(tp));
    }
    out
}

type EffArgs = Vec<(String, Vec<Ty>)>;
type CallFit<'a> = (&'a Cand, Subst, Vec<Slot>, Ty, BTreeMap<String, Ty>);

fn read_label_effects(n: &CstNode) -> EffArgs {
    let mut out = Vec::new();
    let Some(tarrow) = (match n.kind.as_str() {
        "TypeAnnotPar" | "ParameterType" | "PType" => n
            .child_rule("TArrow")
            .or_else(|| n.child_rule("PType").and_then(|p| p.child_rule("TArrow"))),
        "TArrow" => Some(n),
        _ => None,
    }) else {
        return out;
    };
    let Some(tres) = tarrow.child_rule("TResult") else {
        return out;
    };
    for atom in tres.child_rules("TAtom") {
        let Some(teff) = atom.child_rule("TEffect") else {
            continue;
        };
        for label in teff.child_rules("TLabel") {
            let Some(tid) = label.child_rule("TId") else {
                continue;
            };
            let Some(ta) = label.child_rule("TypeApp") else {
                continue;
            };
            let raw = tid.collect_text();
            let eff_name = raw.trim().rsplit('/').next().unwrap_or("").to_owned();
            let args: Vec<Ty> = ta
                .child_rules("AnnTypeK")
                .into_iter()
                .map(read_type)
                .collect();
            if !eff_name.is_empty() && !args.is_empty() {
                out.push((eff_name, args));
            }
        }
    }
    out
}

fn fun_param_effects(fd: &CstNode) -> Vec<EffArgs> {
    let tp = fun_type_params(fd);
    let Some(params) = fd
        .child_rule("FunDef")
        .and_then(|d| d.child_rule("Parameters"))
    else {
        return Vec::new();
    };
    params
        .child_rules("Parameter")
        .into_iter()
        .map(|p| {
            let mut effs = p
                .child_rule("ParNormal")
                .and_then(|pn| pn.child_rule("TypeAnnotPar"))
                .or_else(|| p.child_rule("ParameterType"))
                .map(read_label_effects)
                .unwrap_or_default();
            if !tp.is_empty() {
                for (_, args) in &mut effs {
                    for arg in args {
                        *arg = bind_type_vars(arg, &tp);
                    }
                }
            }
            effs
        })
        .collect()
}

fn fun_params(fd: &CstNode) -> Vec<ParamInfo> {
    fun_params_with(fd, read_type)
}

fn fun_params_with(fd: &CstNode, annotation: impl FnMut(&CstNode) -> Ty) -> Vec<ParamInfo> {
    let tp = fun_type_params(fd);
    let mut ps = fd
        .child_rule("FunDef")
        .and_then(|d| d.child_rule("Parameters"))
        .map(|params| read_params_with(params, annotation))
        .unwrap_or_default();
    if !tp.is_empty() {
        for p in &mut ps {
            p.annot = p.annot.as_ref().map(|t| bind_type_vars(t, &tp));
        }
    }
    ps
}

fn fun_result(fd: &CstNode) -> Option<Ty> {
    let tp = fun_type_params(fd);
    fd.child_rule("FunDef")
        .and_then(|d| d.child_rule("AnnotRes"))
        .and_then(|ar| ar.child_rule("TResult"))
        .map(read_type)
        .map(|t| bind_type_vars(&t, &tp))
}

/// The declared type of a function whose parameters and result are all annotated.
fn declared_type(fd: &CstNode) -> Option<Ty> {
    let params = fun_params(fd);
    let ret = fun_result(fd)?;
    let ps = params
        .into_iter()
        .map(|p| {
            let t = p.annot.clone()?;
            Some(param_ty(&p, t))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(fun_ty(ps, ret))
}

/// The types of the constructors of the `type` and `struct` declarations of a file, by name.
fn ctor_types(root: &CstNode) -> BTreeMap<String, Ty> {
    let mut out = BTreeMap::new();
    for c in ctor_decls(root) {
        let result = ctor_result(&c);
        let fields: Vec<Ty> = c
            .fields
            .iter()
            .map(|f| {
                let ft = bind_type_vars(&field_type(f), &c.type_params);
                let name = f
                    .child_rule("ParamType")
                    .and_then(|pt| pt.child_rule("ParamId"))
                    .map(|id| id.collect_text().trim().to_owned())
                    .unwrap_or_default();
                let info = ParamInfo {
                    name,
                    implicit: false,
                    annot: None,
                    names: Vec::new(),
                    optional: f.child_rule("DefaultExpr").is_some(),
                };
                param_ty(&info, ft)
            })
            .collect();
        let t = if fields.is_empty() {
            result
        } else {
            fun_ty(fields, result)
        };
        if let Some(a) = &c.alias {
            out.insert(a.clone(), t.clone());
        }
        out.insert(c.name.clone(), t);
    }
    out
}

fn builtin_ctor_type(name: &str) -> Option<Ty> {
    let a = Ty::var("a");
    Some(match name {
        "Nil" => list_ty(a),
        "Cons" => fun_ty(vec![a.clone(), list_ty(a.clone())], list_ty(a)),
        "Nothing" => Ty::app(Ty::con("maybe"), a),
        "Just" => fun_ty(vec![a.clone()], Ty::app(Ty::con("maybe"), a)),
        _ => return None,
    })
}

fn literal_type(lit: &CstNode) -> Ty {
    if find_token_kind(lit, "FloatLit").is_some() {
        Ty::con("float64")
    } else if find_token_kind(lit, "IntLit").is_some() {
        Ty::con("int")
    } else if find_token_kind(lit, "CharLit").is_some() {
        Ty::con("char")
    } else if find_token_kind(lit, "StringLit").is_some()
        || find_token_kind(lit, "RawStringLit").is_some()
    {
        Ty::con("string")
    } else {
        Ty::Undetermined
    }
}

/// Every identifier the body of a function mentions, for the dependency order.
fn mentioned_names(n: &CstNode, out: &mut BTreeSet<String>) {
    if !n.is_token && n.kind == "IdCon" {
        out.insert(n.collect_text().trim().to_owned());
    }
    for c in &n.children {
        mentioned_names(c, out);
    }
}

fn mentions(names: &BTreeSet<String>, raw: &str) -> bool {
    let base = raw.rsplit('/').next().unwrap_or(raw);
    names.iter().any(|r| {
        r == raw || r == base || raw.ends_with(&format!("/{r}")) || r.ends_with(&format!("/{raw}"))
    })
}

/// Strongly connected components in dependency order (Tarjan).
fn sccs(n: usize, edges: &[Vec<usize>]) -> Vec<Vec<usize>> {
    struct St<'e> {
        edges: &'e [Vec<usize>],
        index: Vec<Option<usize>>,
        low: Vec<usize>,
        on: Vec<bool>,
        stack: Vec<usize>,
        next: usize,
        out: Vec<Vec<usize>>,
    }
    fn go(st: &mut St<'_>, v: usize) {
        st.index[v] = Some(st.next);
        st.low[v] = st.next;
        st.next += 1;
        st.stack.push(v);
        st.on[v] = true;
        for &w in &st.edges[v] {
            match st.index[w] {
                None => {
                    go(st, w);
                    st.low[v] = st.low[v].min(st.low[w]);
                }
                Some(iw) if st.on[w] => st.low[v] = st.low[v].min(iw),
                Some(_) => {}
            }
        }
        if Some(st.low[v]) == st.index[v] {
            let mut comp = Vec::new();
            while let Some(w) = st.stack.pop() {
                st.on[w] = false;
                comp.push(w);
                if w == v {
                    break;
                }
            }
            comp.sort_unstable();
            st.out.push(comp);
        }
    }
    let mut st = St {
        edges,
        index: vec![None; n],
        low: vec![0; n],
        on: vec![false; n],
        stack: Vec::new(),
        next: 0,
        out: Vec::new(),
    };
    for v in 0..n {
        if st.index[v].is_none() {
            go(&mut st, v);
        }
    }
    st.out
}

// ---- the checker ---------------------------------------------------------------------

/// The result of checking a file.
pub(crate) struct Checked {
    pub plans: BTreeMap<Key, Plan>,
    /// The symbol, the type and the visibility of each top-level function.
    pub schemes: Vec<(String, Ty, bool)>,
}

struct Checker<'a> {
    scope: &'a Scope,
    fns: Vec<TopFn<'a>>,
    schemes: BTreeMap<String, Ty>,
    ctors: BTreeMap<String, Ty>,
    local_aliases: BTreeMap<String, AliasDef>,
    local_types: BTreeSet<String>,
    signature_imports: RefCell<BTreeMap<ModulePath, Rc<[Import]>>>,
    effect_ops: BTreeMap<String, String>,
    /// Effect name and effect-level type parameter names for parameterized effect ops.
    op_eff_params: BTreeMap<String, (String, Vec<String>)>,
    /// Parameterized effect-row labels on each parameter of top-level functions (by symbol).
    param_effects: BTreeMap<String, Vec<EffArgs>>,
    /// Active expected effect-label type arguments while checking deferred callback bodies.
    eff_row_args: Vec<EffArgs>,
    ctor_defaults: Vec<Vec<(String, Ty, Option<&'a CstNode>)>>,
    /// Where the `ctx` starts whose value is being checked.
    context: Option<Pos>,
    hole_ty: Option<Ty>,
    /// Unbound `_` atoms mapped to their implicit lambda parameter types.
    wildcards: BTreeMap<Key, Ty>,
    s: Subst,
    plans: BTreeMap<Key, Plan>,
    /// The results of the functions around the expression, and whether a `return` gave one.
    results: Vec<(Ty, bool)>,
    error: Option<String>,
    /// Check the bodies of the declared functions too (only the types are wanted otherwise).
    bodies: bool,
    /// Record no error (an operator that selects no overload is a builtin operation).
    quiet: bool,
    /// True while testing one candidate in `select_call` against deferred arguments.
    trial: bool,
    trial_failed: bool,
    suppress_deref: bool,
}

#[derive(Debug, Clone)]
struct AliasDef {
    params: Vec<String>,
    body: Ty,
    public: bool,
}

// Module path components may contain dots from real file paths, such as ".wip".
fn encode_origin(module: &ModulePath, encoded: &str) -> String {
    format!("{}\0{encoded}", module.0.join("/"))
}

fn decode_origin(encoded: &str) -> Option<(ModulePath, &str)> {
    let (path, encoded) = encoded.split_once('\0')?;
    let module = ModulePath(
        path.split('/')
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect(),
    );
    Some((module, encoded))
}

fn encode_alias(def: &AliasDef) -> String {
    format!("{};{}", def.params.join(","), def.body.encode())
}

fn decode_alias(s: &str) -> Option<AliasDef> {
    let (ps, body) = s.split_once(';')?;
    let params = if ps.is_empty() {
        Vec::new()
    } else {
        ps.split(',').map(str::to_owned).collect()
    };
    Some(AliasDef {
        params,
        body: Ty::decode(body)?,
        public: true,
    })
}

fn tbinder_names(node: &CstNode) -> Vec<String> {
    let tbs = if node.kind == "TBinders" {
        Some(node)
    } else {
        node.child_rule("TBinders")
    };
    tbs.map(|tbs| {
        tbs.child_rules("TBinder")
            .into_iter()
            .filter_map(|tb| {
                tb.child_rule("Identifier")
                    .map(|id| id.collect_text().trim().to_owned())
            })
            .collect()
    })
    .unwrap_or_default()
}

fn bind_type_vars(t: &Ty, params: &[String]) -> Ty {
    if params.is_empty() {
        return t.clone();
    }
    let map: BTreeMap<String, Ty> = params
        .iter()
        .map(|p| (p.clone(), Ty::Var(p.clone())))
        .collect();
    bind_type_vars_in(t, &map)
}

fn bind_type_vars_in(t: &Ty, map: &BTreeMap<String, Ty>) -> Ty {
    match t {
        Ty::Con(c) | Ty::Var(c) => map.get(c).cloned().unwrap_or_else(|| t.clone()),
        Ty::App(f, a) => Ty::app(bind_type_vars_in(f, map), bind_type_vars_in(a, map)),
        Ty::Pi {
            name,
            implicit,
            quantity,
            dom,
            cod,
        } => Ty::Pi {
            name: name.clone(),
            implicit: *implicit,
            quantity: *quantity,
            dom: Box::new(bind_type_vars_in(dom, map)),
            cod: Box::new(bind_type_vars_in(cod, map)),
        },
        _ => t.clone(),
    }
}

fn collect_local_types(root: &CstNode) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for td in top_decls(root) {
        let Some(tyd) = td.child_rule("TypeDecl") else {
            continue;
        };
        if let Some(dt) = tyd.child_rule("DataTypeDecl")
            && !dt
                .child_rule("TypeDeclKind")
                .is_some_and(|k| k.has_token("extend"))
            && let Some(n) = dt.child_rule("TypeName")
        {
            let name = n.collect_text().trim().to_owned();
            if !name.is_empty() {
                out.insert(name);
            }
        } else if let Some(sd) = tyd.child_rule("StructDecl")
            && let Some(n) = sd.child_rule("TypeId")
        {
            let name = n.collect_text().trim().to_owned();
            if !name.is_empty() {
                out.insert(name);
            }
        }
    }
    out
}

fn collect_aliases(root: &CstNode) -> BTreeMap<String, AliasDef> {
    let mut out = BTreeMap::new();
    for td in top_decls(root) {
        let Some(ad) = td.child_rule("AliasDecl") else {
            continue;
        };
        let Some(name) = ad
            .child_rule("TypeId")
            .map(|t| t.collect_text().trim().to_owned())
        else {
            continue;
        };
        let params: Vec<String> = ad
            .child_rule("TypeKindParams")
            .map(tbinder_names)
            .unwrap_or_default();
        let raw_body = ad
            .child_rule("PType")
            .map(read_type)
            .unwrap_or(Ty::Undetermined);
        out.insert(
            name,
            AliasDef {
                body: bind_type_vars(&raw_body, &params),
                params,
                public: is_pub_in(ad, default_pub(root)),
            },
        );
    }
    out
}

/// Check a file. `lenient` ignores the errors (when only the types of the file are wanted).
pub(crate) fn check(root: &CstNode, scope: &Scope, lenient: bool) -> Result<Checked, String> {
    check_with(root, scope, lenient, true)
}

/// Check a file; without `bodies`, only the types of its definitions are inferred.
pub(crate) fn check_with(
    root: &CstNode,
    scope: &Scope,
    lenient: bool,
    bodies: bool,
) -> Result<Checked, String> {
    let module = scope.module.clone();
    let fns = top_fns(root, &module);
    let mut effect_ops = BTreeMap::new();
    let mut op_eff_params = BTreeMap::new();
    let mut op_schemes: Vec<(String, Ty, bool)> = Vec::new();
    let mut param_effects = BTreeMap::new();
    for d in top_defs(root, &module) {
        if let DefKind::Fun(fd) = d.kind {
            let pe = fun_param_effects(fd);
            if pe.iter().any(|v| !v.is_empty()) {
                param_effects.insert(d.sym, pe);
            }
        }
    }
    let mut schemes: BTreeMap<String, Ty> = fns
        .iter()
        .filter_map(|f| f.declared.clone().map(|t| (f.sym.clone(), t)))
        .collect();
    let default = default_pub(root);
    for td in top_decls(root) {
        if let Some(ed) = td.child_rule("EffectDecl") {
            let eff_pub = is_pub_in(ed, default);
            let eb = ed.child_rule("EffectBody");
            let eff_tp: Vec<String> = eb
                .and_then(|eb| eb.child_rule("TypeKindParams"))
                .map(tbinder_names)
                .unwrap_or_default();
            let eff_type_id = eb
                .and_then(|eb| eb.child_rule("TypeId"))
                .map(|t| t.collect_text().trim().to_owned());
            for od in ed.find_all("OpDecl") {
                if let Some(id) = od.child_rule("Identifier") {
                    let name = id.collect_text().trim().to_owned();
                    let sym = mimoid_lang_common::names::qualified_symbol(&module, &name);
                    let ty = op_decl_type(ed, od);
                    let op_pub = if od.child_rule("Visibility").is_some() {
                        is_pub_decl(od)
                    } else {
                        eff_pub
                    };
                    if !eff_tp.is_empty() {
                        let eff_name = eff_type_id.clone().unwrap_or_else(|| name.clone());
                        op_eff_params.insert(sym.clone(), (eff_name, eff_tp.clone()));
                    }
                    effect_ops.insert(name, sym.clone());
                    schemes.insert(sym.clone(), ty.clone());
                    op_schemes.push((sym, ty, op_pub));
                }
            }
        }
    }
    let ctor_defaults = ctor_decls(root)
        .into_iter()
        .map(|c| {
            c.fields
                .into_iter()
                .map(|f| {
                    let fname = field_name(f).unwrap_or_else(|| "_".to_owned());
                    let fty = bind_type_vars(&field_type(f), &c.type_params);
                    let de = f
                        .find_first("DefaultExpr")
                        .and_then(|d| d.child_rule("Expr"));
                    (fname, fty, de)
                })
                .collect()
        })
        .collect();
    let mut ck = Checker {
        scope,
        schemes,
        fns,
        ctors: ctor_types(root),
        local_aliases: collect_aliases(root),
        local_types: collect_local_types(root),
        signature_imports: RefCell::default(),
        effect_ops,
        op_eff_params,
        param_effects,
        eff_row_args: Vec::new(),
        ctor_defaults,
        hole_ty: None,
        context: None,
        wildcards: BTreeMap::new(),
        s: Subst::new(),
        plans: BTreeMap::new(),
        results: Vec::new(),
        error: None,
        bodies,
        quiet: false,
        trial: false,
        trial_failed: false,
        suppress_deref: false,
    };
    ck.expand_all_sigs();
    ck.check_all();
    if !lenient && let Some(e) = ck.error.take() {
        return Err(e);
    }
    let plans = ck
        .plans
        .iter()
        .map(|(k, p)| (*k, ck.apply_plan(p)))
        .collect();
    let mut schemes: Vec<(String, Ty, bool)> = ck
        .fns
        .iter()
        .filter_map(|f| {
            ck.schemes
                .get(&f.sym)
                .map(|t| (f.sym.clone(), t.clone(), f.public))
        })
        .collect();
    for (sym, t, public) in op_schemes {
        let final_t = ck.schemes.get(&sym).cloned().unwrap_or(t);
        schemes.push((sym, final_t, public));
    }
    Ok(Checked { plans, schemes })
}

/// The hidden names that carry the types of the functions of a file to the other inputs.
pub(crate) fn type_names(root: &CstNode, module: &ModulePath) -> Vec<ExportedName> {
    let scope = Scope {
        module: module.clone(),
        env: Default::default(),
        imports: Vec::new(),
        impure: Default::default(),
        has_main: false,
        embedded: false,
    };
    let Ok(checked) = check_with(root, &scope, true, false) else {
        return Vec::new();
    };
    let ctors = ctor_types(root);
    let ctor_schemes = ctor_decls(root).into_iter().filter_map(|c| {
        let t = ctors.get(&c.name)?.clone();
        Some((ctor_symbol(module, &c.name).0, t, c.public))
    });
    let val_names = top_fns(root, module)
        .into_iter()
        .filter(TopFn::is_value)
        .map(|f| ExportedName {
            name: format!("{VAL_PREFIX}{}", f.sym),
            symbol: f.sym,
            kind: NameKind::Value,
            public: f.public,
        });
    let aliases = collect_aliases(root);
    let alias_names = aliases.into_iter().map(|(name, def)| ExportedName {
        name: format!("{ALIAS_PREFIX}{name}"),
        symbol: encode_origin(module, &encode_alias(&def)),
        kind: NameKind::Value,
        public: def.public,
    });
    let typedef_names = collect_local_types(root)
        .into_iter()
        .map(|name| ExportedName {
            name: format!("{TYPEDEF_PREFIX}{name}"),
            symbol: name,
            kind: NameKind::Value,
            public: true,
        });
    checked
        .schemes
        .into_iter()
        .chain(ctor_schemes)
        .map(|(sym, t, public)| ExportedName {
            name: format!("{TYPE_PREFIX}{sym}"),
            symbol: encode_origin(module, &t.encode()),
            kind: NameKind::Value,
            public,
        })
        .chain(alias_names)
        .chain(typedef_names)
        .chain(val_names)
        .collect()
}

impl<'a> Checker<'a> {
    fn fail(&mut self, msg: String) {
        if self.quiet {
            return;
        }
        if self.trial {
            self.trial_failed = true;
            return;
        }
        self.error.get_or_insert(msg);
    }

    /// Unify the type a place wants with the type of what is there, at `at`. A difference is
    /// an error of the program (ADR 0309).
    fn unify_at(&mut self, at: Pos, expected: &Ty, found: &Ty) -> bool {
        self.try_unify(expected, found) || {
            self.mismatch(at, expected, found);
            false
        }
    }

    fn mismatch(&mut self, at: Pos, expected: &Ty, found: &Ty) {
        let (expected, found) = (self.s.apply(expected), self.s.apply(found));
        self.fail(format!(
            "{}:{}: type mismatch: expected `{}`, found `{}`",
            at.line,
            at.column,
            show_ty(&expected),
            show_ty(&found)
        ));
    }

    /// The type of a local binding where it is used: a local function is generic.
    fn local_type(&mut self, t: Ty) -> Ty {
        let t = self.s.apply(&t);
        match &t {
            Ty::App(m, scheme) if **m == Ty::con(LOCAL_SCHEME) => instantiate(scheme, &mut self.s),
            Ty::App(m, fun) if **m == Ty::con(LOCAL_MONO_FUN) => (**fun).clone(),
            _ => t,
        }
    }

    /// Fill the parameters of a function value: `Given` for the ones its type has.
    fn value_args(
        &mut self,
        node: &CstNode,
        params: Vec<Param>,
        env: &Env,
        depth: usize,
    ) -> Option<(Vec<Arg>, usize)> {
        let mut args = Vec::with_capacity(params.len());
        let mut given = 0;
        for (p, (name, t)) in params.into_iter().enumerate() {
            match name {
                Some(n) if n.starts_with('=') => args.push(Arg::Default(p)),
                Some(n) if !n.starts_with(':') => {
                    let v = self.implicit(node, &n, &t, env, depth)?;
                    args.push(Arg::Implicit(v));
                }
                _ => {
                    args.push(Arg::Given(given));
                    given += 1;
                }
            }
        }
        Some((args, given))
    }

    /// The local binding `name` of type `t` used as a function value.
    fn local_value(
        &mut self,
        node: &CstNode,
        name: &str,
        t: &Ty,
        env: &Env,
        depth: usize,
    ) -> Option<ImplicitVal> {
        match split_fun(t) {
            Some((params, _)) if params.iter().any(|(n, _)| is_implicit(n) || is_optional(n)) => {
                let (args, arity) = self.value_args(node, params, env, depth)?;
                Some(ImplicitVal::LocalFn {
                    name: name.to_owned(),
                    arity,
                    args,
                })
            }
            _ => Some(ImplicitVal::Local(name.to_owned())),
        }
    }

    fn apply_plan(&self, p: &Plan) -> Plan {
        match p {
            Plan::Call { sym, args, ret } => Plan::Call {
                sym: sym.clone(),
                args: args.clone(),
                ret: self.s.apply(ret),
            },
            Plan::RawOp(t) => Plan::RawOp(self.s.apply(t)),
            v => v.clone(),
        }
    }

    fn imports_of(&self, defining_module: &ModulePath) -> Rc<[Import]> {
        if defining_module == &self.scope.module {
            return Rc::from(&self.scope.imports[..]);
        }
        self.signature_imports
            .borrow_mut()
            .entry(defining_module.clone())
            .or_insert_with(|| signature_imports(&self.scope.env, defining_module).into())
            .clone()
    }

    fn resolve_type_owner(&self, defining_module: &ModulePath, base: &str) -> Option<ModulePath> {
        let hidden = format!("{TYPEDEF_PREFIX}{base}");
        let defines = |m: &ModulePath| {
            if m == &self.scope.module {
                self.local_types.contains(base)
            } else {
                self.scope.env.lookup(m, &hidden).is_some()
            }
        };
        if defines(defining_module) {
            return Some(defining_module.clone());
        }
        let imports = self.imports_of(defining_module);
        for imp in imports.iter().filter(|i| !i.skipped) {
            if defines(&imp.module) {
                return Some(imp.module.clone());
            }
        }
        None
    }

    fn resolve_alias(
        &self,
        defining_module: &ModulePath,
        raw: &str,
    ) -> Option<(AliasDef, ModulePath)> {
        let local = defining_module == &self.scope.module;
        let imports = self.imports_of(defining_module);
        let lookup = |module: &ModulePath, base: &str| {
            if local && module == defining_module {
                return self
                    .local_aliases
                    .get(base)
                    .cloned()
                    .map(|alias| (alias, defining_module.clone()));
            }
            let hidden_name = format!("{ALIAS_PREFIX}{base}");
            let name = if module == defining_module {
                self.scope.env.lookup(module, &hidden_name)?
            } else {
                self.scope.env.lookup_public(module, &hidden_name)?
            };
            let (owner, encoded) = decode_origin(&name.symbol)?;
            Some((decode_alias(encoded)?, owner))
        };
        match split_qualified(raw) {
            None => lookup(defining_module, raw).or_else(|| {
                imports
                    .iter()
                    .filter(|i| !i.skipped)
                    .find_map(|i| lookup(&i.module, raw))
            }),
            Some((qual, base)) => {
                let qpath = ModulePath::from_dotted(qual);
                let ends_with = |m: &ModulePath| m.0.ends_with(&qpath.0);
                let stages: [Vec<(&ModulePath, bool)>; 3] = [
                    if self.scope.env.has_module(&qpath) || &qpath == defining_module {
                        vec![(&qpath, false)]
                    } else {
                        Vec::new()
                    },
                    imports
                        .iter()
                        .filter(|i| i.alias == qpath)
                        .map(|i| (&i.module, i.skipped))
                        .collect(),
                    imports
                        .iter()
                        .filter(|i| ends_with(&i.module))
                        .map(|i| (&i.module, i.skipped))
                        .chain(ends_with(defining_module).then_some((defining_module, false)))
                        .collect(),
                ];
                let cands = stages.into_iter().find(|c| !c.is_empty())?;
                if cands.iter().any(|(_, skipped)| *skipped) {
                    return None;
                }
                cands
                    .into_iter()
                    .find_map(|(module, _)| lookup(module, base))
            }
        }
    }

    fn expand_type_at(
        &self,
        t: &Ty,
        depth: usize,
        normalize_unexpanded: bool,
        defining_module: &ModulePath,
    ) -> Result<Ty, String> {
        let expand = |t| self.expand_type_at(t, depth, normalize_unexpanded, defining_module);
        let (head, args) = t.spine();
        match head {
            Ty::Con(raw) => {
                if let Some((def, alias_module)) = self.resolve_alias(defining_module, raw)
                    && args.len() >= def.params.len()
                {
                    if depth >= MAX_ALIAS_DEPTH {
                        return Err(format!("cyclic type alias `{raw}`"));
                    }
                    if alias_module != *defining_module {
                        // Expand the right-hand side in its declaration's scope and the
                        // arguments in the scope where the alias was applied.
                        let body = self.expand_type_at(
                            &def.body,
                            depth + 1,
                            normalize_unexpanded,
                            &alias_module,
                        )?;
                        let args = args
                            .into_iter()
                            .map(expand)
                            .collect::<Result<Vec<_>, _>>()?;
                        let sub = def
                            .params
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        let rest: Vec<Ty> = args.into_iter().skip(def.params.len()).collect();
                        return Ok(Ty::apps(body.subst_vars(&sub), rest));
                    }
                    let sub = def
                        .params
                        .iter()
                        .cloned()
                        .zip(args.iter().map(|&a| a.clone()))
                        .collect();
                    let rest: Vec<Ty> = args[def.params.len()..]
                        .iter()
                        .map(|&a| a.clone())
                        .collect();
                    let next = Ty::apps(def.body.subst_vars(&sub), rest);
                    return self.expand_type_at(
                        &next,
                        depth + 1,
                        normalize_unexpanded,
                        defining_module,
                    );
                }
                let head_ty = if normalize_unexpanded
                    && !raw.starts_with('?')
                    && !raw.starts_with("->")
                {
                    let base = raw.rsplit('/').next().unwrap_or(raw);
                    if self.local_types.contains(base) {
                        if let Some((qual, _)) = raw.rsplit_once('/') {
                            let qpath = ModulePath::from_dotted(qual);
                            let resolved = if self.scope.env.has_module(&qpath)
                                || qpath == self.scope.module
                            {
                                Some(qpath)
                            } else {
                                let imports = self.imports_of(defining_module);
                                imports
                                    .iter()
                                    .filter(|i| {
                                        !i.skipped
                                            && (i.alias == qpath || i.module.0.ends_with(&qpath.0))
                                    })
                                    .map(|i| i.module.clone())
                                    .next()
                            };
                            match resolved {
                                Some(owner) if owner == self.scope.module => {
                                    Ty::Con(norm_type_con(base).to_owned())
                                }
                                Some(owner) => Ty::Con(format!("{}/{}", owner.0.join("/"), base)),
                                None => Ty::Con(raw.clone()),
                            }
                        } else if *defining_module != self.scope.module {
                            match self.resolve_type_owner(defining_module, base) {
                                Some(owner) if owner != self.scope.module => {
                                    Ty::Con(format!("{}/{}", owner.0.join("/"), base))
                                }
                                _ => Ty::Con(norm_type_con(base).to_owned()),
                            }
                        } else {
                            Ty::Con(norm_type_con(base).to_owned())
                        }
                    } else {
                        Ty::Con(norm_type_con(base).to_owned())
                    }
                } else {
                    Ty::Con(raw.clone())
                };
                let args = args
                    .into_iter()
                    .map(expand)
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Ty::apps(head_ty, args))
            }
            _ => match t {
                Ty::App(f, a) => Ok(Ty::app(expand(f)?, expand(a)?)),
                Ty::Pi {
                    name,
                    implicit,
                    quantity,
                    dom,
                    cod,
                } => Ok(Ty::Pi {
                    name: name.clone(),
                    implicit: *implicit,
                    quantity: *quantity,
                    dom: Box::new(expand(dom)?),
                    cod: Box::new(expand(cod)?),
                }),
                _ => Ok(t.clone()),
            },
        }
    }

    fn expand_ty_checked(&mut self, t: &Ty) -> Ty {
        match self.expand_type_at(t, 0, self.bodies, &self.scope.module) {
            Ok(expanded) => expanded,
            Err(err) => {
                if self.bodies {
                    self.fail(err);
                }
                t.clone()
            }
        }
    }

    fn expand_all_sigs(&mut self) {
        if self.bodies {
            let alias_heads: Vec<Ty> = self
                .local_aliases
                .iter()
                .map(|(name, def)| {
                    Ty::apps(
                        Ty::Con(name.clone()),
                        def.params.iter().map(|p| Ty::Var(p.clone())).collect(),
                    )
                })
                .collect();
            for t in &alias_heads {
                let _ = self.expand_ty_checked(t);
            }
        }
        let normalize = self.bodies;
        let expand_opt = |ck: &mut Checker<'a>, ot: &mut Option<Ty>| {
            if let Some(t) = ot.take() {
                *ot = Some(ck.expand_ty_checked(&t));
            }
        };
        for i in 0..self.fns.len() {
            let mut declared = self.fns[i].declared.take();
            expand_opt(self, &mut declared);
            self.fns[i].declared = declared;
            let mut result = self.fns[i].result.take();
            expand_opt(self, &mut result);
            self.fns[i].result = result;
            for j in 0..self.fns[i].params.len() {
                let mut annot = self.fns[i].params[j].annot.take();
                expand_opt(self, &mut annot);
                self.fns[i].params[j].annot = annot;
            }
        }
        let scheme_keys: Vec<String> = self.schemes.keys().cloned().collect();
        for k in scheme_keys {
            if let Some(t) = self.schemes.get(&k).cloned() {
                let expanded = self.expand_ty_checked(&t);
                self.schemes.insert(k, expanded);
            }
        }
        let ctor_keys: Vec<String> = self.ctors.keys().cloned().collect();
        for k in ctor_keys {
            if let Some(t) = self.ctors.get(&k).cloned() {
                let expanded = self.expand_ty_checked(&t);
                self.ctors.insert(k, expanded);
            }
        }
        let _ = normalize;
    }

    fn check_all(&mut self) {
        let mut names = BTreeMap::new();
        let mut collisions = Vec::new();
        for f in self
            .fns
            .iter()
            .filter(|f| !f.is_value() && f.body.is_some() && !f.raw.contains('/'))
        {
            if let Some(previous) = names.insert(f.raw.to_ascii_lowercase(), f.raw.as_str())
                && previous != f.raw
            {
                collisions.push(format!("duplicate spelling `{}` for `{previous}`", f.raw));
            }
        }
        for message in collisions {
            self.fail(message);
        }
        // The undeclared functions, by strongly connected components of their references.
        let undeclared: Vec<usize> = (0..self.fns.len())
            .filter(|&i| self.fns[i].declared.is_none())
            .collect();
        let mentioned: Vec<BTreeSet<String>> = undeclared
            .iter()
            .map(|&i| {
                let mut out = BTreeSet::new();
                if let Some(be) = self.fns[i].body {
                    mentioned_names(be, &mut out);
                }
                out
            })
            .collect();
        let edges: Vec<Vec<usize>> = mentioned
            .iter()
            .map(|names| {
                (0..undeclared.len())
                    .filter(|&j| mentions(names, &self.fns[undeclared[j]].raw))
                    .collect()
            })
            .collect();
        for comp in sccs(undeclared.len(), &edges) {
            let members: Vec<usize> = comp.into_iter().map(|j| undeclared[j]).collect();
            let mut monos = Vec::new();
            for &i in &members {
                let ps: Vec<Ty> = self.fns[i]
                    .params
                    .iter()
                    .map(|p| {
                        let t = p.annot.clone().unwrap_or_else(|| self.s.fresh());
                        param_ty(p, t)
                    })
                    .collect();
                let ret = self.fns[i].result.clone().unwrap_or_else(|| self.s.fresh());
                let t = fun_ty(ps, ret);
                self.schemes.insert(self.fns[i].sym.clone(), t.clone());
                monos.push((i, t));
            }
            for (i, t) in &monos {
                self.check_fun_body(*i, t);
            }
            for (i, t) in monos {
                let g = generalize(&self.s.apply(&t));
                self.schemes.insert(self.fns[i].sym.clone(), g);
            }
        }
        if !self.bodies {
            return;
        }
        for i in 0..self.fns.len() {
            if let Some(t) = self.fns[i].declared.clone() {
                self.check_fun_body(i, &t);
            }
        }
        let cdefs = self.ctor_defaults.clone();
        for fields in cdefs {
            let mut def_env = Env::new();
            for (fname, fty, de) in fields {
                let inst = instantiate(&fty, &mut self.s);
                let pt = self.expand_ty_checked(&inst);
                if let Some(e) = de {
                    let dt = self.expr(e, &def_env, Some(&pt));
                    self.unify_at(e.span.start, &pt, &dt);
                }
                def_env.insert(fname, pt);
            }
        }
    }

    fn bind_params_in(
        &mut self,
        params_node: Option<&CstNode>,
        params: &[ParamInfo],
        tys: &[Ty],
        env: &mut Env,
    ) {
        let pats: Vec<Option<&CstNode>> = params_node
            .map(|ps| {
                ps.child_rules("Parameter")
                    .into_iter()
                    .filter_map(|p| {
                        if let Some(pn) = p.child_rule("ParNormal") {
                            Some(pn.child_rule("PatAtom").filter(|pa| {
                                pa.child_rule("QIdentifier").is_none()
                                    && pa.collect_text().trim() != "_"
                            }))
                        } else {
                            p.child_rule("ParImplicit").map(|_| None)
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        for (idx, (p, pt)) in params.iter().zip(tys.iter()).enumerate() {
            if let Some(Some(pa)) = pats.get(idx) {
                self.bind_pat_atom(pa, pt, env);
            } else {
                bind_param(env, p, pt.clone());
            }
        }
    }

    /// Check the body of a function against its type, the parameters bound by name.
    fn check_fun_body(&mut self, i: usize, t: &Ty) {
        let Some(ble) = self.fns[i].body else {
            return;
        };
        let mut env = Env::new();
        let params = self.fns[i].params.clone();
        let params_node = self.fns[i].params_node;
        let ret = match split_fun(t) {
            Some((ps, ret)) if ps.len() == params.len() => {
                let tys: Vec<Ty> = ps.into_iter().map(|(_, pt)| pt).collect();
                if let Some(ps_node) = params_node {
                    self.check_defaults(ps_node, &params, &tys, Env::new());
                }
                self.bind_params_in(params_node, &params, &tys, &mut env);
                ret
            }
            _ => {
                let tys = vec![Ty::Undetermined; params.len()];
                self.bind_params_in(params_node, &params, &tys, &mut env);
                Ty::Undetermined
            }
        };
        let at = result_position(ble);
        let bt = self.function_body(at, ret.clone(), |ck| ck.block_expr(ble, &env, Some(&ret)));
        self.unify_at(at, &ret, &bt);
    }

    /// Check the default values of the parameters of a function, each with the parameters
    /// before it in scope.
    fn check_defaults(
        &mut self,
        params_node: &CstNode,
        params: &[ParamInfo],
        tys: &[Ty],
        mut env: Env,
    ) {
        for ((par, p), pt) in params_node
            .child_rules("Parameter")
            .into_iter()
            .zip(params)
            .zip(tys)
        {
            if let Some(de) = par.find_first("DefaultExpr")
                && let Some(e) = de.child_rule("Expr")
            {
                let dt = self.expr(e, &env, Some(pt));
                self.unify_at(e.span.start, pt, &dt);
            }
            bind_param(&mut env, p, pt.clone());
        }
    }

    // ---- name resolution (ADR 0052 order, with overloads) ----------------------------

    fn expand_signature(&self, encoded: &str) -> Option<Ty> {
        let (owner, encoded) = decode_origin(encoded)?;
        let ty = Ty::decode(encoded)?;
        Some(
            self.expand_type_at(&ty, 0, self.bodies, &owner)
                .unwrap_or(ty),
        )
    }

    fn cand_type(&self, module: &ModulePath, sym: &str) -> Option<Ty> {
        if *module == self.scope.module
            && let Some(t) = self.schemes.get(sym)
        {
            return Some(t.clone());
        }
        self.scope
            .env
            .lookup(module, &format!("{TYPE_PREFIX}{sym}"))
            .and_then(|n| self.expand_signature(&n.symbol))
    }

    /// The functions of `module` whose name is `name` or ends with `/name`.
    fn module_funcs(
        &self,
        module: &ModulePath,
        name: &str,
        public_only: bool,
        direct_call: bool,
        out: &mut Vec<Cand>,
    ) {
        self.module_funcs_in(
            module,
            name,
            public_only,
            direct_call,
            out,
            &mut BTreeSet::new(),
        );
    }

    /// The functions of `module` and, for `pub import`, of the modules it re-exports: the
    /// names of a re-exported module that the merged names of `module` shadow are overloads
    /// too (ADR 0058).
    fn module_funcs_in(
        &self,
        module: &ModulePath,
        name: &str,
        public_only: bool,
        direct_call: bool,
        out: &mut Vec<Cand>,
        seen: &mut BTreeSet<ModulePath>,
    ) {
        if !seen.insert(module.clone()) {
            return;
        }
        if let Some(entry) = self.scope.env.modules.get(module) {
            for inc in entry.includes.clone() {
                self.module_funcs_in(&inc, name, true, direct_call, out, seen);
            }
        }
        let suffix = format!("/{name}");
        let matches = |raw: &str, is_val: bool| {
            raw == name
                || raw.ends_with(&suffix)
                || (direct_call && !is_val && matches_callable_or_suffix(raw, name))
        };
        if *module == self.scope.module {
            for f in self.fns.iter().filter(|f| matches(&f.raw, f.is_value())) {
                push_cand(
                    out,
                    Cand {
                        sym: f.sym.clone(),
                        module: module.dotted(),
                        name: f.raw.clone(),
                        ty: self.schemes.get(&f.sym).cloned(),
                        local: *module == self.scope.module,
                        in_env: false,
                        is_val: f.is_value(),
                    },
                );
            }
        }
        let Some(names) = self.scope.env.names(module) else {
            return;
        };
        for n in names {
            if !matches!(n.kind, NameKind::Function { .. }) || (public_only && !n.public) {
                continue;
            }
            let exact = n.name == name || n.name.ends_with(&suffix);
            let ci = !exact && direct_call && matches_callable_or_suffix(&n.name, name);
            if !exact && !ci {
                continue;
            }
            let is_val = self
                .scope
                .env
                .lookup(module, &format!("{VAL_PREFIX}{}", n.symbol))
                .is_some();
            if !exact && is_val {
                continue;
            }
            push_cand(
                out,
                Cand {
                    sym: n.symbol.clone(),
                    module: module.dotted(),
                    name: n.name.clone(),
                    ty: self.cand_type(module, &n.symbol),
                    local: *module == self.scope.module,
                    in_env: false,
                    is_val,
                },
            );
        }
    }

    /// The symbol and type of a constructor of an imported module, or of a builtin constructor.
    fn imported_ctor_type(&self, raw: &str) -> Option<(String, Ty)> {
        self.imported_ctor_types(raw).into_iter().next()
    }

    /// All matching constructor symbols and types from imported modules (or builtin).
    fn imported_ctor_types(&self, raw: &str) -> Vec<(String, Ty)> {
        let mut out = Vec::new();
        // `a/T`: the constructor `T` of the imports whose path ends with `a`.
        let (qual, base) = match split_qualified(raw) {
            Some((q, b)) => (Some(ModulePath::from_dotted(q)), b),
            None => (None, raw),
        };
        if qual.is_some()
            && let Some(t) = self.ctors.get(base)
        {
            out.push((ctor_symbol(&self.scope.module, base).0, t.clone()));
        }
        let raw = base;
        for imp in self.scope.imports.iter().filter(|i| !i.skipped) {
            if let Some(q) = &qual
                && !(imp.module.0.ends_with(&q.0) || imp.alias == *q)
            {
                continue;
            }
            if let Some(n) = self.scope.env.lookup_public(&imp.module, raw)
                && matches!(n.kind, NameKind::Constructor { .. })
                && let Some(t) = self
                    .scope
                    .env
                    .lookup(&imp.module, &format!("{TYPE_PREFIX}{}", n.symbol))
                    .and_then(|t| self.expand_signature(&t.symbol))
                && !out.iter().any(|(sym, _)| sym == &n.symbol)
            {
                out.push((n.symbol.clone(), t));
            }
        }
        if let Some(t) = builtin_ctor_type(raw) {
            out.push((raw.to_owned(), t));
        }
        out
    }

    fn env_cands(&self, raw: &str, env: &Env, qualified: bool) -> Vec<Cand> {
        let mut out = Vec::new();
        let suffix = format!("/{raw}");
        for (k, t) in env {
            let bare = k.strip_prefix('?').unwrap_or(k);
            let matches = if qualified {
                k.starts_with('?') && bare == raw
            } else {
                (k.starts_with('?') && bare == raw) || bare.ends_with(&suffix)
            };
            if matches {
                out.push(Cand {
                    sym: k.clone(),
                    module: self.scope.module.dotted(),
                    name: bare.to_owned(),
                    ty: Some(t.clone()),
                    local: true,
                    in_env: true,
                    is_val: false,
                });
            }
        }
        out
    }

    fn resolve(&self, raw: &str, env: &Env) -> Found {
        self.resolve_mode(raw, env, false)
    }

    fn resolve_mode(&self, raw: &str, env: &Env, direct_call: bool) -> Found {
        if let Some(t) = env.get(raw) {
            return Found::Local(t.clone());
        }
        match split_qualified(raw) {
            None => self.resolve_unqualified(raw, env, direct_call),
            Some((qual, base)) => self.resolve_qualified(raw, qual, base, env, direct_call),
        }
    }

    fn resolve_unqualified(&self, raw: &str, env: &Env, direct_call: bool) -> Found {
        if let Some(t) = env.get(raw) {
            return Found::Local(t.clone());
        }
        let scope = self.scope;
        let mut funcs = self.env_cands(raw, env, false);
        let has_env = !funcs.is_empty();
        self.module_funcs(&scope.module, raw, false, direct_call, &mut funcs);
        if !funcs.is_empty() {
            // The imported definitions are overloads too, when no definition of the module
            // fits (`join` of `std/core/string` in `std/core/list`, ADR 0058).
            for imp in scope.imports.iter().filter(|i| !i.skipped) {
                self.module_funcs(&imp.module, raw, true, direct_call, &mut funcs);
            }
            if let Some(sym) = self.effect_ops.get(raw)
                && !funcs.iter().any(|c| c.sym == *sym)
                && let Some(t) = self.schemes.get(sym)
            {
                funcs.push(Cand {
                    sym: sym.clone(),
                    module: scope.module.0.join("/"),
                    name: raw.to_owned(),
                    ty: Some(t.clone()),
                    local: true,
                    in_env: false,
                    is_val: false,
                });
            }
            for imp in scope.imports.iter().filter(|i| !i.skipped) {
                if let Some(n) = scope.env.lookup(&imp.module, raw)
                    && n.public
                    && matches!(n.kind, NameKind::Value)
                    && !funcs.iter().any(|c| c.sym == n.symbol)
                    && let Some(t) = self.cand_type(&imp.module, &n.symbol)
                {
                    funcs.push(Cand {
                        sym: n.symbol.clone(),
                        module: imp.module.0.join("/"),
                        name: raw.to_owned(),
                        ty: Some(t),
                        local: false,
                        in_env: false,
                        is_val: false,
                    });
                }
            }
            if has_env
                && funcs.iter().all(|c| c.in_env)
                && let Some(t) = self.ctors.get(raw)
            {
                return Found::Ctor(ctor_symbol(&scope.module, raw).0, t.clone());
            }
            return Found::Funcs(funcs);
        }
        if let Some(t) = self.ctors.get(raw) {
            return Found::Ctor(ctor_symbol(&scope.module, raw).0, t.clone());
        }
        if let Some(sym) = self.effect_ops.get(raw) {
            if let Some(t) = self.schemes.get(sym) {
                return Found::EffectOp(sym.clone(), t.clone());
            }
            return Found::Other;
        }
        if scope.env.lookup(&scope.module, raw).is_some() {
            return Found::Other;
        }
        for imp in scope.imports.iter().filter(|i| !i.skipped) {
            self.module_funcs(&imp.module, raw, true, direct_call, &mut funcs);
        }
        if !funcs.is_empty() {
            return Found::Funcs(funcs);
        }
        for imp in scope.imports.iter().filter(|i| !i.skipped) {
            if let Some(n) = scope.env.lookup(&imp.module, raw)
                && n.public
                && matches!(n.kind, NameKind::Value)
                && let Some(t) = self.cand_type(&imp.module, &n.symbol)
            {
                return Found::EffectOp(n.symbol.clone(), t);
            }
        }
        if let Some((sym, t)) = self.imported_ctor_type(raw) {
            return Found::Ctor(sym, t);
        }
        Found::Other
    }

    fn resolve_qualified(
        &self,
        raw: &str,
        qual: &str,
        base: &str,
        env: &Env,
        direct_call: bool,
    ) -> Found {
        let scope = self.scope;
        let qpath = ModulePath::from_dotted(qual);
        let ends_with = |m: &ModulePath| m.0.ends_with(&qpath.0);
        let stages: [Vec<(ModulePath, bool)>; 3] = [
            if scope.env.has_module(&qpath) || qpath == scope.module {
                vec![(qpath.clone(), false)]
            } else {
                Vec::new()
            },
            scope
                .imports
                .iter()
                .filter(|i| i.alias == qpath)
                .map(|i| (i.module.clone(), i.skipped))
                .collect(),
            scope
                .imports
                .iter()
                .filter(|i| ends_with(&i.module))
                .map(|i| (i.module.clone(), i.skipped))
                .chain(ends_with(&scope.module).then(|| (scope.module.clone(), false)))
                .collect(),
        ];
        let mut funcs = self.env_cands(raw, env, true);
        if let Some(cands) = stages.into_iter().find(|c| !c.is_empty()) {
            if cands.iter().any(|(_, skipped)| *skipped) {
                return Found::Other;
            }
            for (m, _) in cands {
                let public_only = m != scope.module;
                self.module_funcs(&m, base, public_only, direct_call, &mut funcs);
            }
        } else if is_stdlib_module(&qpath) && funcs.is_empty() {
            return Found::Other;
        }
        // Locally qualified definitions (`fun int/show`) of this module and the imports.
        self.module_funcs(&scope.module, raw, false, direct_call, &mut funcs);
        for imp in scope.imports.iter().filter(|i| !i.skipped) {
            self.module_funcs(&imp.module, raw, true, direct_call, &mut funcs);
        }
        if funcs.is_empty() {
            for inc in included_modules(&scope.env, &scope.imports) {
                if ends_with(&inc) {
                    self.module_funcs(&inc, base, true, direct_call, &mut funcs);
                }
            }
        }
        // Module-qualified + locally qualified name: e.g. `pkg/mod/ns/name`.
        if funcs.is_empty()
            && let Some((mod_qual, local_name)) = split_qualified(qual)
        {
            let mpath = ModulePath::from_dotted(mod_qual);
            let local_full = format!("{local_name}/{base}");
            let m_ends = |m: &ModulePath| m.0.ends_with(&mpath.0);
            let m_stages: [Vec<ModulePath>; 3] = [
                if scope.env.has_module(&mpath) || mpath == scope.module {
                    vec![mpath.clone()]
                } else {
                    Vec::new()
                },
                scope
                    .imports
                    .iter()
                    .filter(|i| !i.skipped && i.alias == mpath)
                    .map(|i| i.module.clone())
                    .collect(),
                scope
                    .imports
                    .iter()
                    .filter(|i| !i.skipped && m_ends(&i.module))
                    .map(|i| i.module.clone())
                    .chain(m_ends(&scope.module).then(|| scope.module.clone()))
                    .collect(),
            ];
            if let Some(mcands) = m_stages.into_iter().find(|c| !c.is_empty()) {
                for m in mcands {
                    self.module_funcs(&m, &local_full, m != scope.module, direct_call, &mut funcs);
                }
            }
        }
        if funcs.is_empty() {
            if let Some((sym, t)) = self.imported_ctor_type(raw) {
                Found::Ctor(sym, t)
            } else {
                Found::Other
            }
        } else {
            Found::Funcs(funcs)
        }
    }

    // ---- selection -----------------------------------------------------------------

    fn ambiguous(&mut self, node: &CstNode, fits: &[&Cand]) {
        let mods: BTreeSet<String> = fits.iter().map(|c| c.module.clone()).collect();
        let msg = if mods.len() > 1 {
            ambiguous_name(node, &mods.into_iter().collect::<Vec<_>>())
        } else {
            let names: BTreeSet<String> = fits.iter().map(|c| c.name.clone()).collect();
            format!(
                "{}:{}: ambiguous name `{}` (defined as {})",
                node.span.start.line,
                node.span.start.column,
                node.collect_text().trim(),
                names.into_iter().collect::<Vec<_>>().join(" and ")
            )
        };
        self.fail(msg);
    }

    fn no_overload(&mut self, node: &CstNode, name: &str, t: &Ty) {
        let t = self.s.apply(t);
        self.fail(format!(
            "{}:{}: no overload of `{name}` for `{}`",
            node.span.start.line,
            node.span.start.column,
            show_ty(&t)
        ));
    }

    /// A call of `raw` at `node` with the argument types `args` (and the name of each named
    /// implicit argument `?name = e`).
    fn call<'n>(
        &mut self,
        node: &'n CstNode,
        raw: &str,
        args: Vec<Actual>,
        expected: Option<&Ty>,
        env: &Env,
        pending: &mut Vec<Pending<'n>>,
    ) -> Ty {
        if !env.contains_key(raw)
            && !matches!(self.resolve(raw, env), Found::Ctor(..))
            && let Some((name, ty)) = env
                .iter()
                .find(|(name, ty)| matches_callable_stem(name, raw) && is_local_fun(ty))
        {
            let ty = self.local_type(ty.clone());
            let result = self.call_local(node, name, &ty, &args, env, pending);
            self.plans
                .entry(key(node))
                .or_insert_with(|| Plan::Value(ImplicitVal::Local(name.clone())));
            return result;
        }
        let resolution = self.resolve(raw, env);
        let resolution = match resolution {
            Found::Other => self.resolve_mode(raw, env, true),
            found => found,
        };
        match resolution {
            Found::Local(t) => {
                let t = self.local_type(t);
                if let (Ty::Con(c), &[_, f]) = (t.spine().0, &t.spine().1[..])
                    && c == "local-var"
                {
                    // A call of the function in a variable.
                    self.plans.insert(key(node), Plan::Deref);
                    return self.call_type(node, f, &args);
                }
                self.call_local(node, raw, &t, &args, env, pending)
            }
            Found::EffectOp(sym, t) => {
                let (t, var_map) = instantiate_with_map(&t, &mut self.s);
                self.unify_effect_op(&sym, &var_map);
                self.call_local(node, raw, &t, &args, env, pending)
            }
            Found::Ctor(sym, t) => {
                let cands = if self.ctors.contains_key(raw) {
                    vec![(sym, t)]
                } else {
                    let all = self.imported_ctor_types(raw);
                    if all.is_empty() { vec![(sym, t)] } else { all }
                };
                if cands.len() == 1 {
                    let (sym, t) = &cands[0];
                    return self.call_ctor((node, raw, sym), t, &args, expected, env, pending);
                }
                let mut fits = Vec::new();
                for (cand_sym, cand_t) in &cands {
                    let saved_s = self.s.clone();
                    let saved_pending = pending.len();
                    let saved_trial = self.trial;
                    let saved_failed = self.trial_failed;
                    let saved_quiet = self.quiet;
                    let saved_plan = self.plans.get(&key(node)).cloned();
                    self.trial = true;
                    self.trial_failed = false;
                    self.quiet = false;
                    let _ = self.call_ctor(
                        (node, raw, cand_sym),
                        cand_t,
                        &args,
                        expected,
                        env,
                        pending,
                    );
                    let ok = !self.trial_failed && self.plans.contains_key(&key(node));
                    self.s = saved_s;
                    pending.truncate(saved_pending);
                    self.trial = saved_trial;
                    self.trial_failed = saved_failed;
                    self.quiet = saved_quiet;
                    match saved_plan {
                        Some(p) => {
                            self.plans.insert(key(node), p);
                        }
                        None => {
                            self.plans.remove(&key(node));
                        }
                    }
                    if ok {
                        fits.push((cand_sym, cand_t));
                    }
                }
                if let Some((win_sym, win_t)) = fits.first() {
                    return self.call_ctor(
                        (node, raw, win_sym),
                        win_t,
                        &args,
                        expected,
                        env,
                        pending,
                    );
                }
                let (sym, t) = &cands[0];
                self.call_ctor((node, raw, sym), t, &args, expected, env, pending)
            }
            Found::Other => Ty::Undetermined,
            Found::Funcs(mut cands) => {
                // A `val` of another type than a function hides no function that can be called.
                if cands.iter().any(|c| !self.is_plain_val(c)) {
                    cands.retain(|c| !self.is_plain_val(c));
                }
                if let Some((sym, t)) = self.function_in_val(&cands) {
                    self.plans.insert(key(node), Plan::CallValue(sym));
                    return self.call_type(node, &t, &args);
                }
                if raw == "try" && args.len() == 2 {
                    let quiet = std::mem::replace(&mut self.quiet, true);
                    let saved_s = self.s.clone();
                    let t = self.select_call((node, raw), &cands, &args, expected, env, pending);
                    self.quiet = quiet;
                    if self.plans.contains_key(&key(node)) {
                        return t;
                    }
                    self.s = saved_s;
                    let swapped = vec![args[1].clone(), args[0].clone()];
                    let t = self.select_call((node, raw), &cands, &swapped, expected, env, pending);
                    if let Some(Plan::Call {
                        args: plan_args, ..
                    }) = self.plans.get_mut(&key(node))
                    {
                        for a in plan_args.iter_mut() {
                            match a {
                                Arg::Given(0) => *a = Arg::Given(1),
                                Arg::Given(1) => *a = Arg::Given(0),
                                _ => {}
                            }
                        }
                    }
                    return t;
                }
                self.select_call((node, raw), &cands, &args, expected, env, pending)
            }
        }
    }

    /// Whether `c` is a `val` with a type that is known not to be a function.
    fn is_plain_val(&self, c: &Cand) -> bool {
        let value = c.ty.as_ref().and_then(split_fun).map(|(_, value)| value);
        c.is_val
            && value.is_some_and(|t| {
                split_fun(&t).is_none() && matches!(self.s.apply(&t), Ty::Con(..) | Ty::App(..))
            })
    }

    /// The `val` that a call of `cands` calls, with its type: that of the module before an
    /// imported one, when no function is as near.
    fn function_in_val(&mut self, cands: &[Cand]) -> Option<(String, Ty)> {
        let local = cands.iter().any(|c| c.local);
        let mut near = cands.iter().filter(|c| c.local == local);
        let (c, None) = (near.next()?, near.next()) else {
            return None;
        };
        if !c.is_val {
            return None;
        }
        let t = match &c.ty {
            Some(t) => instantiate(t, &mut self.s),
            None => return Some((c.sym.clone(), Ty::Undetermined)),
        };
        Some((c.sym.clone(), split_fun(&t).map_or(t, |(_, value)| value)))
    }

    fn call_function_value(&mut self, node: &CstNode, callee: Ty, args: &[Actual]) -> Ty {
        let callee = split_fun(&self.s.apply(&callee))
            .map(|(params, result)| explicit_fun(&params, &result))
            .unwrap_or(callee);
        self.call_type(node, &callee, args)
    }

    /// A call of a value of type `t`, whose arguments are those of `t` in their order.
    fn call_type(&mut self, node: &CstNode, t: &Ty, args: &[Actual]) -> Ty {
        let t = self.s.apply(t);
        let r = self.s.fresh();
        match split_fun(&t) {
            _ if matches!(t, Ty::Undetermined) => Ty::Undetermined,
            Some((params, ret))
                if params.len() == args.len() && args.iter().all(|a| a.name.is_none()) =>
            {
                for ((_, p), a) in params.iter().zip(args) {
                    self.unify_at(a.at, p, &a.ty);
                }
                ret
            }
            None if args.iter().all(|a| a.name.is_none()) => {
                if self.unify_at(node.span.start, &t, &wanted(args, r.clone())) {
                    r
                } else {
                    Ty::Undetermined
                }
            }
            _ => {
                self.mismatch(node.span.start, &t, &wanted(args, r));
                Ty::Undetermined
            }
        }
    }

    /// A call of the local binding `name` of type `t`: named arguments go to the parameters of
    /// their names, and the others follow in order (ADR 0309).
    fn call_local<'n>(
        &mut self,
        node: &'n CstNode,
        name: &str,
        t: &Ty,
        args: &[Actual],
        env: &Env,
        pending: &mut Vec<Pending<'n>>,
    ) -> Ty {
        let Some((params, ret)) = split_fun(t) else {
            return self.call_type(node, t, args);
        };
        let Some(slots) = assign_args(&params, args) else {
            let r = self.s.fresh();
            self.mismatch(node.span.start, t, &wanted(args, r));
            return Ty::Undetermined;
        };
        for (slot, (_, pt)) in slots.iter().zip(&params) {
            if let Slot::Given(i) = slot {
                self.unify_at(args[*i].at, pt, &args[*i].ty);
            }
        }
        let in_order =
            |(i, slot): (usize, &Slot)| matches!(slot, Slot::Given(given) if *given == i);
        if !slots.iter().enumerate().all(in_order) {
            let Some(args) = self.build_plan_args(node, &slots, env, pending) else {
                return Ty::Undetermined;
            };
            let name = name.to_owned();
            self.plans.insert(key(node), Plan::Apply { name, args });
        }
        ret
    }

    fn call_ctor<'n>(
        &mut self,
        (node, raw, sym): (&'n CstNode, &str, &str),
        t: &Ty,
        args: &[Actual],
        expected: Option<&Ty>,
        env: &Env,
        pending: &mut Vec<Pending<'n>>,
    ) -> Ty {
        let t = instantiate(t, &mut self.s);
        let Some((params, ret)) = split_fun(&t) else {
            if !args.is_empty() {
                let want = wanted(args, expected.cloned().unwrap_or(Ty::Undetermined));
                self.no_overload(node, raw, &want);
                return Ty::Undetermined;
            }
            if let Some(e) = expected {
                self.unify_at(node.span.start, e, &t);
            }
            return t;
        };
        let Some(slots) = assign_args(&params, args) else {
            let want = wanted(args, expected.cloned().unwrap_or(Ty::Undetermined));
            self.no_overload(node, raw, &want);
            return Ty::Undetermined;
        };
        for (slot, (_, pt)) in slots.iter().zip(&params) {
            if let Slot::Given(i) = slot {
                self.unify_at(args[*i].at, pt, &args[*i].ty);
            }
        }
        if let Some(e) = expected {
            self.unify_at(node.span.start, e, &ret);
        }
        let Some(plan_args) = self.build_plan_args(node, &slots, env, pending) else {
            return Ty::Undetermined;
        };
        self.plans.insert(
            key(node),
            Plan::Call {
                sym: sym.to_owned(),
                args: plan_args,
                ret: ret.clone(),
            },
        );
        ret
    }

    fn build_plan_args<'n>(
        &mut self,
        node: &'n CstNode,
        slots: &[Slot],
        env: &Env,
        pending: &mut Vec<Pending<'n>>,
    ) -> Option<Vec<Arg>> {
        let defer = !self.trial
            && pending.iter().any(|p| {
                matches!(
                    p.kind,
                    PendingKind::LambdaOrBlock(..)
                        | PendingKind::Rest(_)
                        | PendingKind::WildcardLambda(..)
                )
            });
        let mut out = Vec::with_capacity(slots.len());
        for (idx, slot) in slots.iter().enumerate() {
            out.push(match slot {
                Slot::Given(i) => Arg::Given(*i),
                Slot::Implicit(name, t) => {
                    if defer {
                        pending.push(Pending {
                            kind: PendingKind::CallImplicit {
                                node,
                                arg_idx: idx,
                                name: name.clone(),
                            },
                            ret: t.clone(),
                            env: env.clone(),
                            eff_args: Vec::new(),
                        });
                        Arg::Implicit(ImplicitVal::Unit)
                    } else {
                        Arg::Implicit(self.implicit(node, name, t, env, 1)?)
                    }
                }
                Slot::Default(p) => Arg::Default(*p),
            });
        }
        Some(out)
    }

    /// Unify, keeping the substitution unchanged when the types do not unify.
    fn try_unify(&mut self, a: &Ty, b: &Ty) -> bool {
        let mut s = self.s.clone();
        if unify(&mut s, a, b).is_ok() {
            self.s = s;
            true
        } else {
            false
        }
    }

    fn unify_effect_op(&mut self, sym: &str, var_map: &BTreeMap<String, Ty>) {
        let Some((eff_name, eff_params)) = self.op_eff_params.get(sym).cloned() else {
            return;
        };
        let expected_args = self.eff_row_args.iter().rev().find_map(|frame| {
            frame
                .iter()
                .find(|(n, _)| n == &eff_name)
                .map(|(_, a)| a.clone())
        });
        if let Some(expected_args) = expected_args {
            for (p, exp_ty) in eff_params.iter().zip(&expected_args) {
                if let Some(actual_ty) = var_map.get(p) {
                    self.try_unify(exp_ty, actual_ty);
                }
            }
        }
    }

    fn attach_param_effects<'n>(
        &self,
        sym: &str,
        var_map: &BTreeMap<String, Ty>,
        slots: &[Slot],
        args: &[Actual],
        pending: &mut [Pending<'n>],
    ) {
        if self.trial {
            return;
        }
        let Some(pe) = self.param_effects.get(sym) else {
            return;
        };
        for (slot, effs) in slots.iter().zip(pe) {
            let Slot::Given(arg_idx) = *slot else {
                continue;
            };
            if effs.is_empty() {
                continue;
            }
            let arg_offset = args[arg_idx].at.offset;
            let inst_effs: Vec<(String, Vec<Ty>)> = effs
                .iter()
                .map(|(name, tys)| {
                    (
                        name.clone(),
                        tys.iter().map(|t| t.subst_vars(var_map)).collect(),
                    )
                })
                .collect();
            for p in pending.iter_mut() {
                if let PendingKind::LambdaOrBlock(n, _) = p.kind
                    && n.span.start.offset == arg_offset
                {
                    p.eff_args.extend(inst_effs.iter().cloned());
                }
            }
        }
    }

    fn select_call<'n>(
        &mut self,
        (node, raw): (&'n CstNode, &str),
        cands: &[Cand],
        args: &[Actual],
        expected: Option<&Ty>,
        env: &Env,
        pending: &mut Vec<Pending<'n>>,
    ) -> Ty {
        let mut fits: Vec<CallFit<'_>> = Vec::new();
        for c in cands {
            let mut s = self.s.clone();
            let Some(scheme) = &c.ty else {
                let slots = (0..args.len()).map(Slot::Given).collect();
                fits.push((c, s, slots, Ty::Undetermined, BTreeMap::new()));
                continue;
            };
            let (t, var_map) = match scheme {
                Ty::App(m, local) if **m == Ty::con(LOCAL_SCHEME) => {
                    (instantiate(local, &mut s), BTreeMap::new())
                }
                Ty::App(m, fun) if **m == Ty::con(LOCAL_MONO_FUN) => {
                    ((**fun).clone(), BTreeMap::new())
                }
                _ if c.in_env => (scheme.clone(), BTreeMap::new()),
                _ if self.param_effects.contains_key(&c.sym) => {
                    instantiate_with_map(scheme, &mut s)
                }
                _ => (instantiate(scheme, &mut s), BTreeMap::new()),
            };
            let Some((params, ret)) = split_fun(&t) else {
                if c.in_env {
                    if args.is_empty() && expected.is_none_or(|e| unify(&mut s, &t, e).is_ok()) {
                        fits.push((c, s, Vec::new(), t, var_map));
                    }
                    continue;
                }
                let slots = (0..args.len()).map(Slot::Given).collect();
                fits.push((c, s, slots, Ty::Undetermined, var_map));
                continue;
            };
            let Some(slots) = assign_args(&params, args) else {
                continue;
            };
            let ok = slots.iter().zip(&params).all(|(slot, (_, pt))| match slot {
                Slot::Given(i) => unify(&mut s, pt, &args[*i].ty).is_ok(),
                Slot::Implicit(..) | Slot::Default(_) => true,
            }) && expected.is_none_or(|e| unify(&mut s, &ret, e).is_ok());
            if ok {
                fits.push((c, s, slots, ret, var_map));
            }
        }
        // A non-`default/` definition takes precedence over `default/` (`default/show/println`);
        // among remaining candidates, lexical bindings shadow module definitions, which shadow
        // imported ones (ADR 0058, ADR 0061).
        if fits.iter().any(|f| !is_default(&f.0.name)) {
            fits.retain(|f| !is_default(&f.0.name));
        }
        if fits.iter().any(|f| f.0.in_env) {
            fits.retain(|f| f.0.in_env);
        } else if fits.iter().any(|f| f.0.local) {
            fits.retain(|f| f.0.local);
        }
        if fits.len() > 1 && !pending.is_empty() && !self.trial {
            let saved_s = std::mem::take(&mut self.s);
            let saved_plans = std::mem::take(&mut self.plans);
            let saved_trial = self.trial;
            let saved_failed = self.trial_failed;
            let mut surviving = Vec::new();
            for (c, s_cand, slots_cand, ret_cand, var_map_cand) in fits {
                self.s = s_cand.clone();
                self.plans.clear();
                self.trial = true;
                self.trial_failed = false;
                self.finish(pending.to_vec());
                if !self.trial_failed {
                    surviving.push((c, s_cand, slots_cand, ret_cand, var_map_cand));
                }
            }
            self.s = saved_s;
            self.plans = saved_plans;
            self.trial = saved_trial;
            self.trial_failed = saved_failed;
            fits = surviving;
        }
        // When multiple overloads still match, eliminate any whose implicit parameters cannot
        // be resolved under the candidate's substitution (and pending argument types).
        if fits.len() > 1
            && !self.trial
            && fits
                .iter()
                .any(|f| f.2.iter().any(|sl| matches!(sl, Slot::Implicit(..))))
        {
            let saved_s = std::mem::take(&mut self.s);
            let saved_plans = std::mem::take(&mut self.plans);
            let saved_trial = self.trial;
            let saved_failed = self.trial_failed;
            let mut keep = Vec::new();
            for (idx, (_, s_cand, slots_cand, _, _)) in fits.iter().enumerate() {
                self.s = s_cand.clone();
                self.plans.clear();
                self.trial = true;
                self.trial_failed = false;
                if !pending.is_empty() {
                    self.finish(pending.to_vec());
                }
                if !self.trial_failed {
                    for slot in slots_cand {
                        if let Slot::Implicit(name, t) = slot
                            && name != "hdiv"
                        {
                            let want = self.s.apply(t);
                            if self.implicit(node, name, &want, env, 1).is_none() {
                                self.trial_failed = true;
                                break;
                            }
                        }
                    }
                }
                if !self.trial_failed {
                    keep.push(idx);
                }
            }
            self.s = saved_s;
            self.plans = saved_plans;
            self.trial = saved_trial;
            self.trial_failed = saved_failed;
            if !keep.is_empty() && keep.len() < fits.len() {
                let mut i = 0;
                fits.retain(|_| {
                    let ok = keep.contains(&i);
                    i += 1;
                    ok
                });
            }
        }
        match fits.len() {
            0 => {
                let want = wanted(args, expected.cloned().unwrap_or(Ty::Undetermined));
                self.no_overload(node, raw, &want);
                Ty::Undetermined
            }
            1 => {
                let (c, s, slots, ret, var_map) = fits.pop().expect("one candidate");
                self.s = s;
                if c.in_env {
                    let in_order =
                        |(i, slot): (usize, &Slot)| matches!(slot, Slot::Given(a) if *a == i);
                    let name = c.name.clone();
                    let plan = if slots.iter().enumerate().all(in_order) {
                        Plan::Value(ImplicitVal::Local(name))
                    } else {
                        let Some(args) = self.build_plan_args(node, &slots, env, pending) else {
                            return Ty::Undetermined;
                        };
                        Plan::Apply { name, args }
                    };
                    self.plans.insert(key(node), plan);
                    return ret;
                }
                self.attach_param_effects(&c.sym, &var_map, &slots, args, pending);
                let Some(out) = self.build_plan_args(node, &slots, env, pending) else {
                    return Ty::Undetermined;
                };
                self.plans.insert(
                    key(node),
                    Plan::Call {
                        sym: c.sym.clone(),
                        args: out,
                        ret: ret.clone(),
                    },
                );
                ret
            }
            _ => {
                // An argument of an unknown type (an unresolved name, which the lowering
                // reports) selects nothing.
                if args
                    .iter()
                    .any(|a| matches!(self.s.apply(&a.ty), Ty::Undetermined))
                {
                    return Ty::Undetermined;
                }
                let fit_cands: Vec<&Cand> = fits.iter().map(|f| f.0).collect();
                self.ambiguous(node, &fit_cands);
                Ty::Undetermined
            }
        }
    }

    /// Select the value of the implicit parameter `?name : want` at `node`.
    fn implicit(
        &mut self,
        node: &CstNode,
        name: &str,
        want: &Ty,
        env: &Env,
        depth: usize,
    ) -> Option<ImplicitVal> {
        if depth > MAX_IMPLICIT_DEPTH {
            self.fail(format!(
                "{}:{}: implicit parameter `?{name}` is nested deeper than {MAX_IMPLICIT_DEPTH}",
                node.span.start.line, node.span.start.column
            ));
            return None;
        }
        // `?hdiv : hdiv<h,a,e>` of the references of `std/core/types` is a type-level witness
        // that Koka ignores ("ignore ?hdiv"); no definition is passed.
        if name == "hdiv" && matches!(self.s.apply(want).spine().0, Ty::Con(c) if c == "hdiv") {
            return Some(ImplicitVal::Unit);
        }
        let lookup = name.rsplit('/').next().unwrap_or(name);
        self.function_value(node, lookup, want, env, depth)
    }

    /// Select the definition of `name` whose (explicit) function type is `want`.
    fn function_value(
        &mut self,
        node: &CstNode,
        name: &str,
        want: &Ty,
        env: &Env,
        depth: usize,
    ) -> Option<ImplicitVal> {
        match self.resolve(name, env) {
            Found::Local(t) => {
                let t = self.local_type(t);
                let sig = split_fun(&t)
                    .map(|(ps, ret)| explicit_fun(&ps, &ret))
                    .unwrap_or_else(|| t.clone());
                if self.try_unify(&sig, want) {
                    self.local_value(node, name, &t, env, depth + 1)
                } else {
                    self.no_overload(node, name, want);
                    None
                }
            }
            Found::Funcs(cands) => {
                let mut fits = Vec::new();
                for c in &cands {
                    let mut s = self.s.clone();
                    let Some(scheme) = &c.ty else {
                        continue;
                    };
                    if c.in_env {
                        let t = match scheme {
                            Ty::App(m, t) if **m == Ty::con(LOCAL_SCHEME) => instantiate(t, &mut s),
                            Ty::App(m, fun) if **m == Ty::con(LOCAL_MONO_FUN) => (**fun).clone(),
                            _ => scheme.clone(),
                        };
                        let (params, sig) = match split_fun(&t) {
                            Some((params, ret)) => {
                                let sig = explicit_fun(&params, &ret);
                                (params, sig)
                            }
                            None => (Vec::new(), t),
                        };
                        if unify(&mut s, &sig, want).is_ok() {
                            fits.push((c, s, params, false));
                        }
                        continue;
                    }
                    let t = instantiate(scheme, &mut s);
                    let Some((params, ret)) = split_fun(&t) else {
                        continue;
                    };
                    let want_fun =
                        matches!(self.s.apply(want).spine().0, Ty::Con(c) if c.starts_with("->"));
                    if want_fun && unify(&mut s, &explicit_fun(&params, &ret), want).is_ok() {
                        fits.push((c, s, params, false));
                    } else if (c.is_val || !params.is_empty())
                        && params.iter().all(|(n, _)| is_implicit(n) || is_optional(n))
                        && unify(&mut s, &ret, want).is_ok()
                    {
                        fits.push((c, s, params, true));
                    } else if !want_fun && unify(&mut s, &explicit_fun(&params, &ret), want).is_ok()
                    {
                        fits.push((c, s, params, false));
                    }
                }
                if fits.iter().any(|f| !is_default(&f.0.name)) {
                    fits.retain(|f| !is_default(&f.0.name));
                }
                if fits.iter().any(|f| f.0.in_env) {
                    fits.retain(|f| f.0.in_env);
                } else if fits.iter().any(|f| f.0.local) {
                    fits.retain(|f| f.0.local);
                }
                match fits.len() {
                    0 => {
                        self.no_overload(node, name, want);
                        None
                    }
                    1 => {
                        let (c, s, params, value) = fits.pop().expect("one candidate");
                        self.s = s;
                        if c.in_env {
                            let t = fun_ty(
                                params.iter().map(|(n, t)| marked(n, t)).collect(),
                                Ty::Undetermined,
                            );
                            return self.local_value(node, &c.name, &t, env, depth + 1);
                        }
                        let (args, i) = self.value_args(node, params, env, depth + 1)?;
                        Some(ImplicitVal::Global {
                            sym: c.sym.clone(),
                            arity: i,
                            args,
                            value,
                        })
                    }
                    _ => {
                        let fit_cands: Vec<&Cand> = fits.iter().map(|f| f.0).collect();
                        self.ambiguous(node, &fit_cands);
                        None
                    }
                }
            }
            Found::Ctor(..) | Found::Other | Found::EffectOp(..) => {
                self.no_overload(node, name, want);
                None
            }
        }
    }

    // ---- expressions ---------------------------------------------------------------

    /// Check the body of a function whose result is `ret`, which every `return` in it gives
    /// (ADR 0310). The type is that of the end of the body, or `ret` when it ends in a `return`.
    fn function_body(&mut self, at: Pos, ret: Ty, check: impl FnOnce(&mut Self) -> Ty) -> Ty {
        self.results.push((ret, false));
        let end = check(self);
        match self.results.pop() {
            Some((ret, true)) if matches!(end, Ty::Undetermined) => ret,
            Some((ret, true)) => {
                self.unify_at(at, &ret, &end);
                end
            }
            _ => end,
        }
    }

    fn return_expr(&mut self, re: &CstNode, env: &Env) -> Ty {
        let ret = self.results.last_mut().map(|(ret, seen)| {
            *seen = true;
            ret.clone()
        });
        if let Some(e) = re.child_rule("Expr") {
            let t = self.expr(e, env, ret.as_ref());
            if let Some(ret) = ret {
                self.unify_at(e.span.start, &ret, &t);
            }
        }
        Ty::Undetermined
    }

    fn block_expr(&mut self, ble: &CstNode, env: &Env, exp: Option<&Ty>) -> Ty {
        match ble.child_rule("Expr") {
            Some(e) => match e.child_rule("Block") {
                Some(blk) => self.block(blk, env, exp),
                None => self.expr(e, env, exp),
            },
            None => unit_ty(),
        }
    }

    fn expr(&mut self, node: &CstNode, env: &Env, exp: Option<&Ty>) -> Ty {
        if is_bare_wildcard(node) {
            return self.expr_inner(node, env, exp);
        }
        let wilds = collect_wildcards(node);
        if !wilds.is_empty() && !wilds.iter().all(|w| self.wildcards.contains_key(&key(w))) {
            let params: Vec<(Key, Ty)> = wilds.iter().map(|w| (key(w), self.s.fresh())).collect();
            let ps: Vec<Ty> = params.iter().map(|(_, t)| t.clone()).collect();
            let ret = self.s.fresh();
            let fun = fun_ty(ps, ret.clone());
            if let Some(expected) = exp {
                self.unify_at(node.span.start, expected, &fun);
            }
            let saved: Vec<_> = params
                .into_iter()
                .map(|(k, t)| (k, self.wildcards.insert(k, t)))
                .collect();
            let at = result_position(node);
            let bt = self.function_body(at, ret.clone(), |ck| ck.expr_inner(node, env, Some(&ret)));
            for (k, prev) in saved {
                match prev {
                    Some(t) => {
                        self.wildcards.insert(k, t);
                    }
                    None => {
                        self.wildcards.remove(&k);
                    }
                }
            }
            self.unify_at(at, &ret, &bt);
            return fun;
        }
        self.expr_inner(node, env, exp)
    }

    fn expr_inner(&mut self, node: &CstNode, env: &Env, exp: Option<&Ty>) -> Ty {
        if let Some(we) = node.child_rule("WithExpr")
            && let Some(ws) = we.child_rule("WithStat")
            && let Some(ble) = we.child_rule("BlockExpr")
        {
            return self.with_stat(ws, env, exp, RestBody::Block(ble));
        }
        if let Some(blk) = node.child_rule("Block") {
            return self.block_function(blk, env);
        }
        if let Some(ve) = node.child_rule("ValExpr")
            && let Some(e) = ve.child_rule("Expr")
        {
            return self.stmts(&[ve, e], env, exp);
        }
        if let Some(lam) = node.child_rule("Lambda") {
            return self.lambda(lam, env, exp);
        }
        if let Some(re) = node.child_rule("ReturnExpr") {
            return self.return_expr(re, env);
        }
        if let Some(be) = node.child_rule("BasicExpr") {
            return self.basic(be, env, exp);
        }
        // The lowering rejects the other forms (ADR 0307).
        Ty::Undetermined
    }

    /// A block in the place of an expression: a function without parameters.
    fn block_function(&mut self, blk: &CstNode, env: &Env) -> Ty {
        let ret = self.s.fresh();
        let at = result_position(blk);
        let t = self.function_body(at, ret.clone(), |ck| ck.block(blk, env, Some(&ret)));
        self.unify_at(at, &ret, &t);
        fun_ty(Vec::new(), ret)
    }

    fn block(&mut self, blk: &CstNode, env: &Env, exp: Option<&Ty>) -> Ty {
        let Some(sts) = blk.find_first("Statements") else {
            return unit_ty();
        };
        let mut seqs = Vec::new();
        collect_stmt_seqs(sts, &mut seqs);
        let mut names = BTreeMap::new();
        for pattern in seqs.iter().filter_map(|statement| {
            declaration(statement)?
                .child_rule("LocalValDecl")?
                .child_rule("Pattern")
        }) {
            if let Some(name) = pattern_name(pattern)
                && let Some(previous) = names.insert(name.to_ascii_lowercase(), name.clone())
                && previous != name
            {
                let pos = pattern.span.start;
                self.fail(format!(
                    "{}:{}: duplicate spelling `{name}` for `{previous}`",
                    pos.line, pos.column
                ));
            }
        }
        self.stmts(&seqs, env, exp)
    }

    fn stmts(&mut self, stmts: &[&CstNode], env: &Env, exp: Option<&Ty>) -> Ty {
        let Some((st, rest)) = stmts.split_first() else {
            return unit_ty();
        };
        if st.kind == "Expr" {
            return self.expr(st, env, exp);
        }
        if let Some(ds) = declaration(st) {
            let fds = ds.child_rules("LocalFunDecl");
            if !fds.is_empty() {
                let mut env2 = env.clone();
                let mut locals = Vec::new();
                for lfd in &fds {
                    if let Some(fd) = lfd.child_rule("FunDecl")
                        && let Some(qi) = fd.child_rule("QIdentifier")
                    {
                        let raw = qi.collect_text().trim().to_owned();
                        let (params, ret) = self.local_signature(fd);
                        env2.insert(
                            raw.clone(),
                            Ty::App(
                                Box::new(Ty::con(LOCAL_MONO_FUN)),
                                Box::new(fun_ty(params.clone(), ret.clone())),
                            ),
                        );
                        locals.push((raw, fd, params, ret));
                    }
                }
                // A function whose types are all written is generic in the bodies too.
                for (raw, fd, params, ret) in &locals {
                    if declared_type(fd).is_some() {
                        let t = local_scheme(&fun_ty(params.clone(), ret.clone()));
                        env2.insert(raw.clone(), t);
                    }
                }
                for (_, fd, params, ret) in &locals {
                    self.local_fun(fd, params, ret, &env2);
                }
                for (raw, _, params, ret) in locals {
                    let t = self.s.apply(&fun_ty(params, ret));
                    let mut outer = BTreeSet::new();
                    for t in env.values() {
                        metas(&self.s.apply(t), &mut outer);
                    }
                    env2.insert(raw, local_scheme(&generalize_except(&t, &outer)));
                }
                return self.stmts(rest, &env2, exp);
            }
            if let Some(lvd) = ds.child_rule("LocalValDecl") {
                let annot = lvd
                    .child_rule("Pattern")
                    .and_then(|pn| pn.child_rule("TypeAnnot"))
                    .map(|ta| {
                        let ty = read_type_with(ta, &mut || self.s.fresh());
                        self.expand_ty_checked(&ty)
                    });
                let rhs = match lvd.child_rule("BlockExpr") {
                    Some(ble) => self.block_expr(ble, env, annot.as_ref()),
                    None => unit_ty(),
                };
                if let Some(a) = &annot {
                    self.unify_at(
                        lvd.child_rule("BlockExpr")
                            .map_or(lvd.span.start, result_position),
                        a,
                        &rhs,
                    );
                }
                let mut env2 = env.clone();
                if let Some(pn) = lvd.child_rule("Pattern") {
                    let binding = annot.as_ref().unwrap_or(&rhs);
                    if let Some(pa) = pn.child_rule("PatAtom") {
                        self.bind_pat_atom(pa, binding, &mut env2);
                    }
                    // `val f = fn(a, b) ...`: a call may name the arguments.
                    if let Some(raw) = pattern_name(pn)
                        && let Some(names) = pn
                            .child_rule("TypeAnnot")
                            .and_then(written_names)
                            .or_else(|| lvd.child_rule("BlockExpr").and_then(lambda_names))
                    {
                        let t = with_names(&self.s.apply(binding), &names);
                        env2.insert(raw, t);
                    }
                }
                return self.stmts(rest, &env2, exp);
            }
            if let Some(vd) = ds.child_rule("VarDecl") {
                let annot = vd
                    .child_rule("Binder")
                    .and_then(|b| b.child_rule("TypeAnnot"))
                    .map(|ta| {
                        let t = read_type(ta);
                        self.expand_ty_checked(&t)
                    });
                let rhs = match vd.child_rule("BlockExpr") {
                    Some(ble) => self.block_expr(ble, env, annot.as_ref()),
                    None => unit_ty(),
                };
                let val_ty = match annot {
                    Some(a) => {
                        self.unify_at(
                            vd.child_rule("BlockExpr")
                                .map_or(vd.span.start, result_position),
                            &a,
                            &rhs,
                        );
                        a
                    }
                    None => rhs,
                };
                let mut env2 = env.clone();
                if let Some(raw) = vd
                    .child_rule("Binder")
                    .and_then(|b| b.child_rule("QIdentifier"))
                    .map(|q| q.collect_text().trim().to_owned())
                {
                    let lv = Ty::apps(Ty::con("local-var"), vec![self.s.fresh(), val_ty]);
                    env2.insert(raw, lv);
                }
                return self.stmts(rest, &env2, exp);
            }
            if let Some(ws) = ds.child_rule("WithStat") {
                return self.with_stat(ws, env, exp, RestBody::Stmts(rest));
            }
        }
        if let Some(es) = st.child_rule("ExprStatement") {
            let last = rest.is_empty();
            let head = if let Some(ws) = es.child_rule("WithStat")
                && let Some(ble) = es.child_rule("BlockExpr")
            {
                let exp = if last { exp } else { None };
                self.with_stat(ws, env, exp, RestBody::Block(ble))
            } else if let Some(be) = es.child_rule("BasicExpr") {
                self.basic(be, env, if last { exp } else { None })
            } else if let Some(re) = es.child_rule("ReturnExpr") {
                self.return_expr(re, env)
            } else {
                unit_ty()
            };
            if last {
                return head;
            }
            return self.stmts(rest, env, exp);
        }
        self.stmts(rest, env, exp)
    }

    /// `with` and what runs under it.
    fn with_stat(&mut self, ws: &CstNode, env: &Env, exp: Option<&Ty>, body: RestBody<'_>) -> Ty {
        let handler = with_handler(ws);
        if handler.is_none() && !runs_the_rest(ws) {
            return self.with_call(ws, env, exp, body);
        }
        let returns = handler.is_some_and(|h| {
            let (ops, _) = handler_ops(h);
            ops.into_iter().any(is_return_clause)
        });
        let exp = exp.filter(|_| !returns);
        let ret = exp.cloned().unwrap_or_else(|| self.s.fresh());
        let at = rest_position(ws, body);
        let body_ty = self.function_body(at, ret, |ck| ck.rest(body, env, exp));
        match handler {
            Some(h) => self.handler_result(h, &body_ty, env),
            None => body_ty,
        }
    }

    /// `with e`, `with x <- e` or `with x = e`: a call of `e` with the rest of the block as one
    /// more argument (ADR 0327).
    fn with_call(&mut self, ws: &CstNode, env: &Env, exp: Option<&Ty>, body: RestBody<'_>) -> Ty {
        let named = |e: &&CstNode| {
            e.child_rule("HandlerExpr")
                .is_some_and(|h| h.has_token("named"))
        };
        let Some(e) = ws.child_rule("BasicExpr").filter(|e| !named(e)) else {
            // A named handler, which the lowering rejects.
            return Ty::Undetermined;
        };
        if let Err(error) = with_binder(ws) {
            self.fail(error);
            return Ty::Undetermined;
        }
        let rest = Rest { with: ws, body };
        match with_callee(e) {
            Some(ae) => self.app(ae, env, exp, Some(rest)),
            None => {
                let callee = self.basic(e, env, None);
                self.call_with_rest(callee, rest, env)
            }
        }
    }

    /// A call of a value of type `callee` with the rest of a block as its argument.
    fn call_with_rest(&mut self, callee: Ty, rest: Rest<'_>, env: &Env) -> Ty {
        let mut pending = Vec::new();
        let arg = Actual::new(rest.with, self.defer_rest(rest, env, &mut pending));
        let t = self.call_type(rest.with, &callee, &[arg]);
        self.finish(pending);
        t
    }

    fn rest(&mut self, body: RestBody<'_>, env: &Env, exp: Option<&Ty>) -> Ty {
        match body {
            RestBody::Stmts(stmts) => self.stmts(stmts, env, exp),
            RestBody::Block(ble) => self.block_expr(ble, env, exp),
        }
    }

    /// The type of the value of the handler `h` of a body of type `body`.
    fn handler_result(&mut self, h: &CstNode, body: &Ty, env: &Env) -> Ty {
        let (mut ops, others) = handler_ops(h);
        // The type of `return` is that of the value of a `resume`.
        ops.sort_by_key(|hop| !is_return_clause(hop));
        let result = if ops.iter().any(|hop| is_return_clause(hop)) {
            self.s.fresh()
        } else {
            body.clone()
        };
        for x in others {
            let mut env = env.clone();
            if let Some(p) = x.child_rule("ParamId") {
                env.insert(p.collect_text().trim().to_owned(), Ty::con("int"));
            }
            if let Some(ble) = clause_block(x) {
                let ret = self.s.fresh();
                self.function_body(result_position(ble), ret, |ck| {
                    ck.block_expr(ble, &env, None)
                });
            }
        }
        for hop in ops {
            self.clause(hop, body, &result, env);
        }
        result
    }

    /// `handler { clauses }`, a function of the action, and `handle(action) { clauses }`.
    fn handler_value(&mut self, h: &CstNode, env: &Env) -> Ty {
        let body = self.s.fresh();
        let action = fun_ty(Vec::new(), body.clone());
        let given = h.child_rule("NtlExpr");
        if let Some(e) = given {
            let t = self.op_expr(e, true, env, None);
            self.unify_at(e.span.start, &action, &t);
        }
        let result = self.handler_result(h, &body, env);
        if given.is_some() {
            result
        } else {
            fun_ty(vec![action], result)
        }
    }

    /// A clause of a handler of a body of type `body`, which gives a value of type `result`.
    fn clause(&mut self, hop: &CstNode, body: &Ty, result: &Ty, env: &Env) {
        let mut env2 = env.clone();
        // The resumption of a clause, which the lowering matches by name.
        env2.insert("resume".to_owned(), Ty::Undetermined);
        env2.insert("resume-shallow".to_owned(), Ty::Undetermined);
        let mut want = result.clone();
        if is_return_clause(hop) {
            if let Some(ta) = hop.child_rule("TypeAnnotPar") {
                let written = self.expand_ty_checked(&read_type(ta));
                let written = instantiate(&written, &mut self.s);
                self.unify_at(ta.span.start, body, &written);
            }
            if let Some(p) = hop.child_rule("ParamId") {
                env2.insert(p.collect_text().trim().to_owned(), body.clone());
            }
        } else {
            let op = hop
                .child_rule("QIdentifier")
                .map(|q| self.resolve(q.collect_text().trim(), &Env::new()));
            let op = match op {
                Some(Found::EffectOp(_, t)) => instantiate(&t, &mut self.s),
                _ => Ty::Undetermined,
            };
            let names: Vec<&CstNode> = hop
                .child_rule("OpParams")
                .map(|ps| ps.child_rules("OpParam"))
                .unwrap_or_default();
            let (params, value) = match split_fun(&op) {
                Some((ps, ret)) => (ps.into_iter().map(|(_, t)| t).collect(), ret),
                None => (Vec::new(), op.clone()),
            };
            if !matches!(op, Ty::Undetermined) && params.len() != names.len() {
                let found = fun_ty(vec![Ty::Undetermined; names.len()], Ty::Undetermined);
                self.mismatch(hop.span.start, &op, &found);
            }
            let params = params
                .into_iter()
                .chain(std::iter::repeat(Ty::Undetermined));
            for (p, t) in names.into_iter().zip(params) {
                let t = if let Some(ta) = p.child_rule("TypeAnnot") {
                    let written = self.expand_ty_checked(&read_type(ta));
                    let written = instantiate(&written, &mut self.s);
                    self.unify_at(p.span.start, &t, &written);
                    written
                } else {
                    t
                };
                if let Some(p) = p.child_rule("ParamId") {
                    env2.insert(p.collect_text().trim().to_owned(), t);
                }
            }
            let sort = hop
                .child_rule("OpSortClause")
                .map(|s| s.collect_text().trim().to_owned());
            if sort.as_deref() == Some("fun") || hop.child_rule("BodyExpr").is_none() {
                want = value;
            } else {
                if sort
                    .as_deref()
                    .is_some_and(crate::lower::handler::is_raw_ctl_sort)
                {
                    env2.insert(
                        "rcontext".to_owned(),
                        resume_context_ty(value.clone(), result.clone()),
                    );
                }
                if !matches!(value, Ty::Undetermined) && value != unit_ty() {
                    let resume = fun_ty(vec![value], result.clone());
                    env2.insert("resume".to_owned(), resume.clone());
                    env2.insert("resume-shallow".to_owned(), resume);
                }
            }
        }
        if let Some(ble) = clause_block(hop) {
            let at = result_position(ble);
            let exp = (!matches!(want, Ty::Undetermined)).then_some(&want);
            let t = self.function_body(at, want.clone(), |ck| ck.block_expr(ble, &env2, exp));
            self.unify_at(at, &want, &t);
        }
    }

    /// The parameters, with the names of a call, and the result of a local function.
    fn local_signature(&mut self, fd: &CstNode) -> (Vec<Ty>, Ty) {
        let mut params = Vec::new();
        let annotated = fun_params_with(fd, |n| read_type_with(n, &mut || self.s.fresh()));
        for p in annotated {
            let t = match &p.annot {
                Some(t) => self.expand_ty_checked(t),
                None => self.s.fresh(),
            };
            params.push(param_ty(&p, t));
        }
        let ret = match fun_result(fd) {
            Some(t) => self.expand_ty_checked(&t),
            None => self.s.fresh(),
        };
        (params, ret)
    }

    /// Check the body of a local function against its signature.
    fn local_fun(&mut self, fd: &CstNode, params: &[Ty], ret: &Ty, env: &Env) {
        let infos = fun_params(fd);
        let tys: Vec<Ty> = split_fun(&fun_ty(params.to_vec(), ret.clone()))
            .map(|(ps, _)| ps.into_iter().map(|(_, t)| t).collect())
            .unwrap_or_default();
        let params_node = fd
            .child_rule("FunDef")
            .and_then(|d| d.child_rule("Parameters"));
        if let Some(node) = params_node {
            self.check_defaults(node, &infos, &tys, env.clone());
        }
        let mut env = env.clone();
        self.bind_params_in(params_node, &infos, &tys, &mut env);
        if let Some(be) = fd.child_rule("BodyExpr")
            && let Some(ble) = be.child_rule("BlockExpr")
        {
            let at = result_position(ble);
            let bt = self.function_body(at, ret.clone(), |ck| ck.block_expr(ble, &env, Some(ret)));
            self.unify_at(at, ret, &bt);
        }
    }

    fn lambda(&mut self, lam: &CstNode, env: &Env, exp: Option<&Ty>) -> Ty {
        let params = lam
            .child_rule("FunDef")
            .and_then(|d| d.child_rule("Parameters"))
            .map(read_params)
            .unwrap_or_default();
        let (exp_params, exp_ret) = match exp.and_then(|e| {
            let applied = self.s.apply(e);
            self.expand_type_at(&applied, 0, self.bodies, &self.scope.module)
                .ok()
        }) {
            Some(ref t) => match split_fun(t) {
                Some((eps, eret)) if eps.len() == params.len() => (Some(eps), Some(eret)),
                _ => (None, None),
            },
            None => (None, None),
        };
        let mut env2 = env.clone();
        let mut ps = Vec::with_capacity(params.len());
        for (i, p) in params.iter().enumerate() {
            let t = p
                .annot
                .as_ref()
                .map(|t| self.expand_ty_checked(t))
                .or_else(|| exp_params.as_ref().map(|eps| eps[i].1.clone()))
                .unwrap_or_else(|| self.s.fresh());
            ps.push(t);
        }
        let params_node = lam
            .child_rule("FunDef")
            .and_then(|d| d.child_rule("Parameters"));
        self.bind_params_in(params_node, &params, &ps, &mut env2);
        let ret = match lam
            .child_rule("BodyExpr")
            .and_then(|be| be.child_rule("BlockExpr"))
        {
            Some(ble) => {
                let ret = exp_ret.clone().unwrap_or_else(|| self.s.fresh());
                self.function_body(result_position(ble), ret, |ck| {
                    ck.block_expr(ble, &env2, exp_ret.as_ref())
                })
            }
            None => unit_ty(),
        };
        fun_ty(ps, ret)
    }

    /// The type of two branches, which are the same; the second one ends at `at`.
    fn join(&mut self, at: Pos, a: Ty, b: Ty) -> Ty {
        if matches!(self.s.apply(&a), Ty::Undetermined) {
            return b;
        }
        if self.unify_at(at, &a, &b) {
            a
        } else {
            Ty::Undetermined
        }
    }

    fn basic(&mut self, be: &CstNode, env: &Env, exp: Option<&Ty>) -> Ty {
        if let Some(ie) = be.child_rule("IfExpr") {
            if let Some(c) = ie.child_rule("NtlExpr") {
                let t = self.op_expr(c, true, env, None);
                self.unify_at(c.span.start, &Ty::con("bool"), &t);
            }
            if let Some(re) = ie.child_rule("ReturnExpr") {
                return self.return_expr(re, env);
            }
            let has_else = ie.child_rule("BlockExpr").is_some();
            let saved_err = self.error.clone();
            let saved_s = self.s.clone();
            let mut then_t = match ie
                .child_rule("ThenExpr")
                .and_then(|te| te.child_rule("BlockExpr"))
            {
                Some(ble) => self.block_expr(ble, env, exp),
                None => unit_ty(),
            };
            let mut else_t = match ie.child_rule("BlockExpr") {
                Some(eb) => self.block_expr(eb, env, exp),
                None => unit_ty(),
            };
            if exp.is_none()
                && saved_err.is_none()
                && self.error.is_some()
                && has_else
                && !matches!(self.s.apply(&else_t), Ty::Var(_) | Ty::Undetermined)
                && let Some(ble) = ie
                    .child_rule("ThenExpr")
                    .and_then(|te| te.child_rule("BlockExpr"))
            {
                self.error = None;
                self.s = saved_s;
                else_t = match ie.child_rule("BlockExpr") {
                    Some(eb) => self.block_expr(eb, env, None),
                    None => unit_ty(),
                };
                let hint = self.s.apply(&else_t);
                then_t = self.block_expr(ble, env, Some(&hint));
            }
            let at = |n: &CstNode| {
                n.child_rule("ThenExpr")
                    .and_then(|te| te.child_rule("BlockExpr"))
                    .or_else(|| n.child_rule("BlockExpr"))
                    .map_or(n.span.start, result_position)
            };
            let elifs = ie.child_rules("ElifPart");
            if !has_else && elifs.is_empty() {
                return unit_ty();
            }
            for el in elifs {
                if let Some(c) = el.child_rule("NtlExpr") {
                    let t = self.op_expr(c, true, env, None);
                    self.unify_at(c.span.start, &Ty::con("bool"), &t);
                }
                let et = match el
                    .child_rule("ThenExpr")
                    .and_then(|te| te.child_rule("BlockExpr"))
                {
                    Some(ble) => self.block_expr(ble, env, exp),
                    None => unit_ty(),
                };
                then_t = self.join(at(el), then_t, et);
            }
            let end = ie
                .child_rule("BlockExpr")
                .map_or(ie.span.start, result_position);
            return self.join(end, then_t, else_t);
        }
        if let Some(lam) = be.child_rule("Lambda") {
            return self.lambda(lam, env, exp);
        }
        if let Some(h) = be.child_rule("HandlerExpr") {
            return self.handler_value(h, env);
        }
        if let Some(me) = be.child_rule("MatchExpr") {
            let scrut = match me.child_rule("NtlExpr") {
                Some(n) => self.op_expr(n, true, env, None),
                None => Ty::Undetermined,
            };
            let rules = me
                .child_rule("MatchBraces")
                .and_then(|mb| mb.child_rule("MatchE").or_else(|| mb.child_rule("MatchI")))
                .map(|m| m.child_rules("MatchRule"))
                .unwrap_or_default();
            let mut result: Option<Ty> = None;
            for mr in rules {
                let mut env2 = env.clone();
                if let Some(pn) = mr.child_rule("Pattern") {
                    self.bind_pattern(pn, &scrut, &mut env2);
                }
                let Some(guards) = mr.child_rule("Guards") else {
                    continue;
                };
                let arm = if let Some(ble) = guards.child_rule("BlockExpr") {
                    self.block_expr(ble, &env2, exp)
                } else if guards.child_rule("GuardBar").is_some() {
                    let mut arm: Option<Ty> = None;
                    for gb in guards.child_rules("GuardBar") {
                        for e in gb.child_rules("Expr") {
                            let t = self.expr(e, &env2, None);
                            self.unify_at(e.span.start, &Ty::con("bool"), &t);
                        }
                        if let Some(ble) = gb.child_rule("BlockExpr") {
                            let t = self.block_expr(ble, &env2, exp);
                            arm = Some(match arm {
                                None => t,
                                Some(a) => self.join(result_position(ble), a, t),
                            });
                        }
                    }
                    arm.unwrap_or(Ty::Undetermined)
                } else if let Some(blk) = guards.child_rule("Block") {
                    self.block(blk, &env2, exp)
                } else {
                    Ty::Undetermined
                };
                result = Some(match result {
                    None => arm,
                    Some(r) => self.join(guards_position(guards), r, arm),
                });
            }
            return result.unwrap_or(Ty::Undetermined);
        }
        if let Some(oe) = be.child_rule("OpExpr") {
            return self.op_expr(oe, false, env, exp);
        }
        // The lowering rejects the other forms (ADR 0307).
        Ty::Undetermined
    }

    fn op_expr(&mut self, node: &CstNode, is_ntl: bool, env: &Env, exp: Option<&Ty>) -> Ty {
        let p_kind = if is_ntl {
            "NtlPrefixExpr"
        } else {
            "PrefixExpr"
        };
        let pres = node.child_rules(p_kind);
        let ops = node.child_rules("OperatorVar");
        if ops.is_empty() {
            return match pres.first() {
                Some(p) => self.prefix(p, is_ntl, env, exp),
                None => Ty::Undetermined,
            };
        }
        if let Some(op0) = ops.first()
            && op0.collect_text().trim() == ":="
        {
            let rhs = self.op_rhs_type(&pres[1..], &ops[1..], is_ntl, env);
            if let Some(ae) = pres[0].child_rule(if is_ntl { "NtlAppExpr" } else { "AppExpr" })
                && let Some(idx_node) = ae.child_rules("Indexer").pop()
                && let Some(idx_e) = idx_node.child_rule("Expr")
            {
                let recv = if let Some(atom) = ae.child_rule("Atom")
                    && ae.child_rules("DotSuffix").is_empty()
                    && ae.child_rules("Indexer").len() == 1
                    && let Some(ic) = atom.child_rule("IdCon")
                    && let Found::Local(t) = self.resolve(ic.collect_text().trim(), env)
                {
                    t
                } else {
                    self.app_prefix_until_last_indexer(ae, env)
                };
                let idx = self.expr(idx_e, env, None);
                let args = [
                    Actual::new(pres[0], recv),
                    Actual::new(idx_e, idx),
                    Actual::new(pres[1], rhs),
                ];
                self.check_index_assign(op0, &args, env);
                return unit_ty();
            }
            let lhs = self.prefix(pres[0], is_ntl, env, None);
            let lhs = self.s.apply(&lhs);
            let target = match lhs.spine() {
                (Ty::Con(c), args) if c == "ref" && args.len() == 2 => args[1],
                _ => &lhs,
            };
            self.unify_at(pres[1].span.start, target, &rhs);
            return unit_ty();
        }
        let tys: Vec<Ty> = pres
            .iter()
            .map(|p| self.prefix(p, is_ntl, env, None))
            .collect();
        let mut it = tys.into_iter();
        let Some(first) = it.next() else {
            return Ty::Undetermined;
        };
        let pairs: Vec<(String, Ty)> = ops
            .iter()
            .enumerate()
            .map(|(i, o)| op_key(o.collect_text().trim(), i))
            .zip(it)
            .collect();
        let mut pos = 0;
        fold_infix(
            first,
            &pairs,
            1,
            &mut pos,
            &|op| op_prec(op_of_key(op).0),
            &mut |l, op, r| {
                let (o, i) = op_of_key(op);
                self.binary((ops[i], pres[i + 1]), o, l, r, env)
            },
        )
    }

    fn op_rhs_type(&mut self, pres: &[&CstNode], ops: &[&CstNode], is_ntl: bool, env: &Env) -> Ty {
        let tys: Vec<Ty> = pres
            .iter()
            .map(|p| self.prefix(p, is_ntl, env, None))
            .collect();
        let mut it = tys.into_iter();
        let Some(first) = it.next() else {
            return unit_ty();
        };
        if ops.is_empty() {
            return first;
        }
        let pairs: Vec<(String, Ty)> = ops
            .iter()
            .enumerate()
            .map(|(i, o)| op_key(o.collect_text().trim(), i))
            .zip(it)
            .collect();
        let mut pos = 0;
        fold_infix(
            first,
            &pairs,
            1,
            &mut pos,
            &|op| op_prec(op_of_key(op).0),
            &mut |l, op, r| {
                let (o, i) = op_of_key(op);
                self.binary((ops[i], pres[i + 1]), o, l, r, env)
            },
        )
    }

    fn app_prefix_until_last_indexer(&mut self, ae: &CstNode, env: &Env) -> Ty {
        let Some(atom) = ae.child_rule("Atom") else {
            return Ty::Undetermined;
        };
        self.atom(atom, env, None)
    }

    fn check_index_assign(&mut self, op_node: &CstNode, args: &[Actual], env: &Env) {
        if self.scope.module == ModulePath::from_dotted("std/core/vector")
            && let Found::Funcs(unsafe_cands) = self.resolve("unsafe-assign/@index", env)
        {
            let saved_q = std::mem::replace(&mut self.quiet, true);
            let saved_plans = self.plans.clone();
            let saved_s = self.s.clone();
            self.select_call(
                (op_node, "unsafe-assign/@index"),
                &unsafe_cands,
                args,
                None,
                env,
                &mut Vec::new(),
            );
            self.quiet = saved_q;
            if self.plans.contains_key(&key(op_node)) {
                return;
            }
            self.plans = saved_plans;
            self.s = saved_s;
        }
        self.call(
            op_node,
            "assign/@index",
            args.to_vec(),
            None,
            env,
            &mut Vec::new(),
        );
    }

    /// A binary operator: the builtin operation on `int`, `float64`, `bool` and `char` (and
    /// `++` on strings), and otherwise the overload of `(op)` that the operand types select
    /// (`int64`, `ADR 0058`, `ADR 0066`).
    fn binary(
        &mut self,
        (node, right): (&CstNode, &CstNode),
        op: &str,
        l: Ty,
        r: Ty,
        env: &Env,
    ) -> Ty {
        // The left operand may be any of the operands before the operator.
        let both = |l: Ty, r: Ty| [Actual::new(node, l), Actual::new(right, r)];
        let builtin = |t: &Ty| match t {
            Ty::Con(c) => {
                matches!(c.as_str(), "int" | "float64" | "bool" | "char" | "ssize_t")
                    || (c == "string" && op == "++")
            }
            _ => false,
        };
        let (la, ra) = (self.s.apply(&l), self.s.apply(&r));
        let overloadable = op != ":=";
        let is_logical = matches!(op, "&&" | "||");
        if overloadable {
            let name = format!("({op})");
            match self.resolve(&name, env) {
                Found::Local(t) => {
                    let t = self.local_type(t);
                    let ret = self.call_type(node, &t, &both(l, r));
                    self.plans
                        .insert(key(node), Plan::Value(ImplicitVal::Local(name)));
                    return ret;
                }
                Found::Funcs(cands)
                    if !(builtin(la.spine().0)
                        && builtin(ra.spine().0)
                        && has_operation(op, &la, &ra)) =>
                {
                    if op == "++"
                        && matches!(la.spine().0, Ty::Con(c) if c == "path")
                        && matches!(ra.spine().0, Ty::Con(c) if c == "path")
                        && let Found::Funcs(slash_cands) = self.resolve("(/)", env)
                    {
                        let quiet = std::mem::replace(&mut self.quiet, true);
                        let saved_s = self.s.clone();
                        let t = self.select_call(
                            (node, &name),
                            &cands,
                            &both(l.clone(), r.clone()),
                            None,
                            env,
                            &mut Vec::new(),
                        );
                        self.quiet = quiet;
                        if self.plans.contains_key(&key(node)) {
                            return t;
                        }
                        self.s = saved_s;
                        return self.select_call(
                            (node, "(/)"),
                            &slash_cands,
                            &both(l, r),
                            None,
                            env,
                            &mut Vec::new(),
                        );
                    }
                    if op == "++"
                        && (matches!(la, Ty::Undetermined) || matches!(ra, Ty::Undetermined))
                    {
                        let quiet = std::mem::replace(&mut self.quiet, true);
                        let saved_s = self.s.clone();
                        let t = self.select_call(
                            (node, &name),
                            &cands,
                            &both(l.clone(), r.clone()),
                            None,
                            env,
                            &mut Vec::new(),
                        );
                        self.quiet = quiet;
                        if self.plans.contains_key(&key(node)) {
                            return t;
                        }
                        self.s = saved_s;
                        return Ty::Undetermined;
                    }
                    if is_logical {
                        let quiet = std::mem::replace(&mut self.quiet, true);
                        let saved_s = self.s.clone();
                        let t = self.select_call(
                            (node, &name),
                            &cands,
                            &both(l.clone(), r.clone()),
                            None,
                            env,
                            &mut Vec::new(),
                        );
                        self.quiet = quiet;
                        if self.plans.contains_key(&key(node)) {
                            return t;
                        }
                        self.s = saved_s;
                    } else {
                        return self.select_call(
                            (node, &name),
                            &cands,
                            &both(l, r),
                            None,
                            env,
                            &mut Vec::new(),
                        );
                    }
                }
                Found::Funcs(cands) if cands.iter().any(|c| c.in_env) => {
                    let pool: Vec<Cand> = cands.into_iter().filter(|c| c.in_env).collect();
                    let quiet = std::mem::replace(&mut self.quiet, true);
                    let t = self.select_call(
                        (node, &name),
                        &pool,
                        &both(l.clone(), r.clone()),
                        None,
                        env,
                        &mut Vec::new(),
                    );
                    self.quiet = quiet;
                    if self.plans.contains_key(&key(node)) {
                        return t;
                    }
                }
                _ => {}
            }
        }
        // Both operands have the same type, which a later expression may determine (ADR 0309).
        let same = self.unify_at(right.span.start, &l, &r);
        let operand = match self.s.apply(&l) {
            _ if !same => Ty::Undetermined,
            Ty::Undetermined => r.clone(),
            _ => l.clone(),
        };
        self.plans.insert(key(node), Plan::RawOp(operand));
        combine_types(&mut self.s, l, op, r)
    }

    fn prefix(&mut self, pre: &CstNode, is_ntl: bool, env: &Env, exp: Option<&Ty>) -> Ty {
        let a_kind = if is_ntl { "NtlAppExpr" } else { "AppExpr" };
        let ops = pre.child_rules("PrefixOp");
        let Some(ae) = pre.child_rule(a_kind) else {
            return Ty::Undetermined;
        };
        let t = self.app(ae, env, if ops.is_empty() { exp } else { None }, None);
        ops.into_iter()
            .rev()
            .fold(t, |t, op| self.prefix_op(op, t, env))
    }

    /// A prefix operator: `!` reads a reference or negates a `bool`; any other operand selects
    /// the definition of `(!)` or `(~)` by its type (ADR 0225).
    fn prefix_op(&mut self, node: &CstNode, operand: Ty, env: &Env) -> Ty {
        let op = node.collect_text().trim().to_owned();
        if op == "!" {
            let t = self.s.apply(&operand);
            match t.spine() {
                (Ty::Con(c), args)
                    if matches!(c.as_str(), "ref" | "local-var") && args.len() == 2 =>
                {
                    self.plans.insert(key(node), Plan::Deref);
                    return args[1].clone();
                }
                (Ty::Con(c), _) if c == "bool" => {
                    self.plans.insert(key(node), Plan::RawOp(Ty::con("bool")));
                    return t;
                }
                _ => {}
            }
        }
        let name = format!("({op})");
        if env.contains_key(&name) {
            self.plans
                .insert(key(node), Plan::Value(ImplicitVal::Local(name.clone())));
        }
        self.call(
            node,
            &name,
            vec![Actual::new(node, operand)],
            None,
            env,
            &mut Vec::new(),
        )
    }

    /// `e : type`, where `t` is the type of `e`. A type variable may be any type.
    fn annotation(&mut self, ae: &CstNode, t: &Ty) {
        if let Some(scheme) = ae.child_rule("PTypeScheme") {
            let written = self.expand_ty_checked(&read_type(scheme));
            let written = instantiate(&written, &mut self.s);
            self.unify_at(ae.span.start, &written, t);
        }
    }

    fn args<'n>(
        &mut self,
        ap: &'n CstNode,
        env: &Env,
        pending: &mut Vec<Pending<'n>>,
    ) -> Vec<Actual> {
        let mut out = Vec::new();
        for arg in ap.child_rules("Argument") {
            if let Some(e) = arg.child_rule("Expr") {
                let name = arg
                    .child_rule("IdCon")
                    .map(|n| n.collect_text().trim().to_owned());
                let t = self.arg_expr(e, env, pending);
                out.push(Actual {
                    name,
                    ..Actual::new(e, t)
                });
            } else if let Some(ae) = arg.child_rule("AExpr")
                && let Some(e) = ae.child_rule("Expr")
            {
                let t = self.arg_expr(e, env, pending);
                self.annotation(ae, &t);
                out.push(Actual::new(e, t));
            }
        }
        out
    }

    /// An argument. A function argument (`fn(x) ...`, or a block `{ ... }`, which is a
    /// function of no parameters) gets a function type of fresh variables, and its body is
    /// checked after the call selected its callee, with the parameter types the callee gives
    /// (ADR 0058).
    fn arg_expr<'n>(&mut self, e: &'n CstNode, env: &Env, pending: &mut Vec<Pending<'n>>) -> Ty {
        let lam = e.child_rule("Lambda").or_else(|| {
            e.child_rule("BasicExpr")
                .and_then(|b| b.child_rule("Lambda"))
        });
        if let Some(n) = e.child_rule("Block").or(lam) {
            return self.defer(n, env, pending);
        }
        if is_bare_wildcard(e) {
            return self.expr_inner(e, env, None);
        }
        let wilds = collect_wildcards(e);
        if !wilds.is_empty() {
            let params: Vec<(Key, Ty)> = wilds.iter().map(|w| (key(w), self.s.fresh())).collect();
            let ps: Vec<Ty> = params.iter().map(|(_, t)| t.clone()).collect();
            let ret = self.s.fresh();
            let t = fun_ty(ps, ret.clone());
            pending.push(Pending {
                kind: PendingKind::WildcardLambda(e, params),
                ret,
                env: env.clone(),
                eff_args: Vec::new(),
            });
            return t;
        }
        if let Some(ic) = bare_idcon(e) {
            let raw = ic.collect_text().trim().to_owned();
            if !matches!(raw.as_str(), "True" | "true" | "False" | "false")
                && let Found::Funcs(cands) = self.resolve(&raw, env)
                && !cands.is_empty()
                && (cands.len() > 1
                    || cands
                        .iter()
                        .any(|c| !c.is_val && c.ty.as_ref().and_then(split_fun).is_some()))
            {
                let ret = self.s.fresh();
                pending.push(Pending {
                    kind: PendingKind::FuncVal { ic, raw },
                    ret: ret.clone(),
                    env: env.clone(),
                    eff_args: Vec::new(),
                });
                return ret;
            }
        }
        if let Some(ic) = bare_zero_arg_call(e) {
            let raw = ic.collect_text().trim().to_owned();
            if let Found::Funcs(cands) = self.resolve(&raw, env)
                && cands
                    .iter()
                    .filter(|c| {
                        c.ty.as_ref().and_then(split_fun).is_none_or(|(params, _)| {
                            params.iter().all(|(n, _)| is_implicit(n) || is_optional(n))
                        })
                    })
                    .count()
                    > 1
            {
                let ret = self.s.fresh();
                pending.push(Pending {
                    kind: PendingKind::ZeroArgCall { ic, raw },
                    ret: ret.clone(),
                    env: env.clone(),
                    eff_args: Vec::new(),
                });
                return ret;
            }
        }
        if let Some(le) = bare_atom(e, "ListExpr")
            && le
                .child_rules("AExpr")
                .iter()
                .any(|ae| !ae.child_rule("Expr").is_some_and(is_literal_or_list))
        {
            let elem = self.s.fresh();
            pending.push(Pending {
                kind: PendingKind::List(le),
                ret: elem.clone(),
                env: env.clone(),
                eff_args: Vec::new(),
            });
            return list_ty(elem);
        }
        self.expr(e, env, None)
    }

    fn defer<'n>(&mut self, n: &'n CstNode, env: &Env, pending: &mut Vec<Pending<'n>>) -> Ty {
        let params = if n.kind == "Lambda" {
            n.child_rule("FunDef")
                .and_then(|d| d.child_rule("Parameters"))
                .map(read_params)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let ps: Vec<Ty> = params
            .iter()
            .map(|p| {
                p.annot
                    .as_ref()
                    .map(|t| self.expand_ty_checked(t))
                    .unwrap_or_else(|| self.s.fresh())
            })
            .collect();
        let ret = self.s.fresh();
        let t = fun_ty(ps.clone(), ret.clone());
        pending.push(Pending {
            kind: PendingKind::LambdaOrBlock(n, params.into_iter().zip(ps).collect()),
            ret,
            env: env.clone(),
            eff_args: Vec::new(),
        });
        t
    }

    /// The rest of the block after `with`, whose body is checked as that of a function argument.
    fn defer_rest<'n>(&mut self, rest: Rest<'n>, env: &Env, pending: &mut Vec<Pending<'n>>) -> Ty {
        let binder = with_binder(rest.with).unwrap_or_default();
        let mut env = env.clone();
        let mut params = Vec::new();
        if let Some(binder) = binder {
            let t = match binder.annot {
                Some(ta) => self.expand_ty_checked(&read_type(ta)),
                None => self.s.fresh(),
            };
            if let Some(name) = binder.name {
                env.insert(name, t.clone());
            }
            params.push(t);
        }
        let ret = self.s.fresh();
        pending.push(Pending {
            kind: PendingKind::Rest(rest),
            ret: ret.clone(),
            env,
            eff_args: Vec::new(),
        });
        fun_ty(params, ret)
    }

    /// Check the bodies of the deferred function arguments.
    fn finish(&mut self, pending: Vec<Pending<'_>>) {
        for p in pending {
            match p.kind {
                PendingKind::LambdaOrBlock(node, params) => {
                    let mut env2 = p.env;
                    let params_node = node
                        .child_rule("FunDef")
                        .and_then(|d| d.child_rule("Parameters"));
                    let (infos, tys): (Vec<_>, Vec<_>) = params.into_iter().unzip();
                    self.bind_params_in(params_node, &infos, &tys, &mut env2);
                    let ble = node
                        .child_rule("BodyExpr")
                        .and_then(|be| be.child_rule("BlockExpr"));
                    let at = result_position(ble.unwrap_or(node));
                    let ret = p.ret.clone();
                    let pushed_eff = !p.eff_args.is_empty();
                    if pushed_eff {
                        self.eff_row_args.push(p.eff_args);
                    }
                    let bt = match ble {
                        _ if node.kind != "Lambda" => {
                            self.function_body(at, ret, |ck| ck.block(node, &env2, Some(&p.ret)))
                        }
                        Some(ble) => self
                            .function_body(at, ret, |ck| ck.block_expr(ble, &env2, Some(&p.ret))),
                        None => unit_ty(),
                    };
                    if pushed_eff {
                        self.eff_row_args.pop();
                    }
                    self.unify_at(at, &p.ret, &bt);
                }
                PendingKind::Rest(rest) => {
                    let at = rest_position(rest.with, rest.body);
                    let t = self.function_body(at, p.ret.clone(), |ck| {
                        ck.rest(rest.body, &p.env, Some(&p.ret))
                    });
                    self.unify_at(at, &p.ret, &t);
                }
                PendingKind::WildcardLambda(node, params) => {
                    let saved: Vec<_> = params
                        .into_iter()
                        .map(|(k, t)| (k, self.wildcards.insert(k, t)))
                        .collect();
                    let at = result_position(node);
                    let ret = p.ret.clone();
                    let bt =
                        self.function_body(at, ret, |ck| ck.expr_inner(node, &p.env, Some(&p.ret)));
                    for (k, prev) in saved {
                        match prev {
                            Some(t) => {
                                self.wildcards.insert(k, t);
                            }
                            None => {
                                self.wildcards.remove(&k);
                            }
                        }
                    }
                    self.unify_at(at, &p.ret, &bt);
                }
                PendingKind::FuncVal { ic, raw } => {
                    let want = self.s.apply(&p.ret);
                    if let Some(v) = self.function_value(ic, &raw, &want, &p.env, 1) {
                        self.plans.insert(key(ic), Plan::Value(v));
                    }
                }
                PendingKind::ZeroArgCall { ic, raw } => {
                    let want = self.s.apply(&p.ret);
                    let exp = (!matches!(want, Ty::Var(_))).then_some(&want);
                    let mut nested = Vec::new();
                    let t = self.call(ic, &raw, Vec::new(), exp, &p.env, &mut nested);
                    self.finish(nested);
                    self.unify_at(ic.span.start, &p.ret, &t);
                }
                PendingKind::List(le) => {
                    let applied = self.s.apply(&p.ret);
                    let elem_exp = (!matches!(applied, Ty::Var(_))).then_some(&applied);
                    let mut elem = applied.clone();
                    for ae in le.child_rules("AExpr") {
                        if let Some(e) = ae.child_rule("Expr") {
                            let t = self.expr(e, &p.env, elem_exp);
                            if !self.unify_at(e.span.start, &elem, &t) {
                                elem = Ty::Undetermined;
                            }
                        }
                    }
                }
                PendingKind::CallImplicit {
                    node,
                    arg_idx,
                    name,
                } => {
                    let want = self.s.apply(&p.ret);
                    if let Some(v) = self.implicit(node, &name, &want, &p.env, 1)
                        && let Some(Plan::Call { args, .. } | Plan::Apply { args, .. }) =
                            self.plans.get_mut(&key(node))
                        && let Some(slot) = args.get_mut(arg_idx)
                    {
                        *slot = Arg::Implicit(v);
                    }
                }
            }
        }
    }

    /// An application, with the rest of the block after `with` as the last argument of its last
    /// call (ADR 0327).
    fn app(&mut self, ae: &CstNode, env: &Env, exp: Option<&Ty>, with: Option<Rest<'_>>) -> Ty {
        let Some(atom) = ae.child_rule("Atom") else {
            return Ty::Undetermined;
        };
        let suffixes: Vec<&CstNode> = ae
            .children
            .iter()
            .filter(|c| {
                !c.is_token
                    && matches!(
                        c.kind.as_str(),
                        "DotSuffix" | "Applier" | "Indexer" | "Block" | "Lambda"
                    )
            })
            .collect();
        if suffixes.len() >= 2
            && let Some(ic) = atom.child_rule("IdCon")
            && ic.collect_text().trim() == "while"
            && suffixes[0].kind == "Block"
            && suffixes[1].kind == "Block"
        {
            for (block, want) in suffixes.iter().zip([Ty::con("bool"), unit_ty()]) {
                let ret = self.s.fresh();
                let at = result_position(block);
                let t = self.function_body(at, ret, |ck| ck.block(block, env, None));
                self.unify_at(at, &want, &t);
            }
            return unit_ty();
        }
        let (lead, steps) = group_suffixes(&suffixes);
        let ic = atom.child_rule("IdCon");
        let first_applier = steps.first().is_some_and(|s| s.node.kind == "Applier");
        let copies = first_applier
            && lead.is_empty()
            && ic.is_some_and(|ic| self.names_a_structure(ic.collect_text().trim(), env));
        let direct_call = ic.is_some()
            && (!lead.is_empty() || first_applier && !copies || steps.is_empty() && with.is_some());
        let skip = usize::from(direct_call && lead.is_empty() && !steps.is_empty());
        let n_rest = steps.len() - skip;
        let mut initial_pending = Vec::new();
        let mut cur = if direct_call && let Some(ic) = ic {
            let raw = ic.collect_text().trim().to_owned();
            self.hole_in_arguments(&raw, &suffixes, env);
            let mut pending = Vec::new();
            let mut args = Vec::new();
            let prev_suppress = self.suppress_deref;
            if raw == "@byref" || raw.ends_with("/@byref") {
                self.suppress_deref = true;
            }
            if skip == 1 {
                args = self.args(steps[0].node, env, &mut pending);
                args.extend(self.trailing(&steps[0].trailing, env, &mut pending));
            } else {
                args.extend(self.trailing(&lead, env, &mut pending));
            }
            if n_rest == 0
                && let Some(rest) = with
            {
                args.push(Actual::new(
                    rest.with,
                    self.defer_rest(rest, env, &mut pending),
                ));
            }
            self.suppress_deref = prev_suppress;
            let dot_hint = if n_rest > 0
                && steps[skip].node.kind == "DotSuffix"
                && matches!(self.resolve(&raw, env), Found::Funcs(ref cands) if cands.len() > 1)
            {
                self.next_dot_receiver_hint(steps[skip].node, env)
            } else {
                None
            };
            let call_exp = if n_rest == 0 { exp } else { dot_hint.as_ref() };
            let t = self.call(ic, &raw, args, call_exp, env, &mut pending);
            self.finish(pending);
            t
        } else if n_rest > 0
            && steps[skip].node.kind == "DotSuffix"
            && let Some(ic) = ic
            && let raw = ic.collect_text().trim()
            && !matches!(raw, "True" | "true" | "False" | "false")
            && let Found::Funcs(cands) = self.resolve(raw, env)
            && cands.len() > 1
            && cands.iter().all(|c| c.in_env || !c.is_val)
        {
            let t = self.s.fresh();
            initial_pending.push(Pending {
                kind: PendingKind::FuncVal {
                    ic,
                    raw: raw.to_owned(),
                },
                ret: t.clone(),
                env: env.clone(),
                eff_args: Vec::new(),
            });
            t
        } else {
            let exp = exp.filter(|_| suffixes.is_empty() && with.is_none());
            let t = self.atom(atom, env, exp);
            match with {
                Some(rest) if steps.is_empty() => self.call_with_rest(t, rest, env),
                _ => t,
            }
        };
        let rest = &steps[skip..];
        for (i, st) in rest.iter().enumerate() {
            let last = i + 1 == rest.len();
            match st.node.kind.as_str() {
                "DotSuffix" => {
                    let dot_pending = if i == 0 {
                        std::mem::take(&mut initial_pending)
                    } else {
                        Vec::new()
                    };
                    cur = self.dot(
                        Actual::new(ae, cur),
                        (st.node, &st.trailing),
                        with.filter(|_| last),
                        env,
                        if last { exp } else { None },
                        dot_pending,
                    );
                }
                "Indexer" => {
                    let idx_ty = st
                        .node
                        .child_rule("Expr")
                        .map(|e| self.expr(e, env, None))
                        .unwrap_or(Ty::Undetermined);
                    cur = self.call(
                        st.node,
                        "@index",
                        vec![Actual::new(ae, cur), Actual::new(st.node, idx_ty)],
                        if last { exp } else { None },
                        env,
                        &mut Vec::new(),
                    );
                    if last && let Some(rest) = with {
                        cur = self.call_with_rest(cur, rest, env);
                    }
                }
                "Applier" => {
                    cur = self.apply_applier(
                        cur,
                        st.node,
                        &st.trailing,
                        with.filter(|_| last),
                        env,
                        if last { exp } else { None },
                    );
                }
                _ => {}
            }
        }
        cur
    }

    fn apply_applier<'n>(
        &mut self,
        cur: Ty,
        ap: &'n CstNode,
        trailing: &[&'n CstNode],
        with: Option<Rest<'n>>,
        env: &Env,
        exp: Option<&Ty>,
    ) -> Ty {
        let mut pending = Vec::new();
        let mut args = self.args(ap, env, &mut pending);
        args.extend(self.trailing(trailing, env, &mut pending));
        if let Some(rest) = with {
            args.push(Actual::new(
                rest.with,
                self.defer_rest(rest, env, &mut pending),
            ));
        }
        if self.is_structure(&cur) {
            let out = self.copy(ap, cur, args, exp, env, &mut pending);
            self.finish(pending);
            return out;
        }
        let out = self.call_function_value(ap, cur, &args);
        self.finish(pending);
        out
    }

    /// Koka 3.2.9 takes no hole in the arguments of a constructor that are not one for each field
    /// in their order, or of one that has a field with a default value (ADR 0327).
    fn hole_in_arguments(&mut self, raw: &str, suffixes: &[&CstNode], env: &Env) {
        let (Some(at), [args]) = (self.context, suffixes) else {
            return;
        };
        if !has_hole(args) {
            return;
        }
        let Found::Ctor(_, t) = self.resolve(raw, env) else {
            return;
        };
        let fields = split_fun(&t).map(|(fields, _)| fields).unwrap_or_default();
        let args = args.child_rules("Argument");
        let in_order = args.iter().zip(&fields).all(|(arg, (field, _))| {
            arg.child_rule("IdCon")
                .is_none_or(|n| param_raw_name(field) == Some(n.collect_text().trim()))
        });
        if !in_order || fields.iter().any(|(field, _)| is_optional(field)) {
            self.fail(ill_formed_context(at));
        }
    }

    /// Whether `t` is a type a call copies (ADR 0316): a type constructor other than a function.
    fn is_structure(&self, t: &Ty) -> bool {
        let t = self.s.apply(t);
        let t = self
            .expand_type_at(&t, 0, true, &self.scope.module)
            .unwrap_or(t);
        matches!(t.spine().0, Ty::Con(c) if !c.starts_with("->"))
    }

    /// Whether `raw` is a local binding or a `val` whose value a call copies.
    fn names_a_structure(&mut self, raw: &str, env: &Env) -> bool {
        match self.resolve(raw, env) {
            Found::Local(t) => {
                let t = self.local_type(t);
                match t.spine() {
                    (Ty::Con(c), args) if c == "local-var" && args.len() == 2 => {
                        self.is_structure(args[1])
                    }
                    _ => self.is_structure(&t),
                }
            }
            Found::Funcs(cands) => {
                cands.iter().all(|c| c.is_val)
                    && cands.iter().all(|c| {
                        c.ty.as_ref()
                            .and_then(split_fun)
                            .is_some_and(|(_, t)| self.is_structure(&t))
                    })
            }
            _ => false,
        }
    }

    /// `s(k = 3)`: the copy of the value of type `this` with the named fields changed
    /// (ADR 0316). An argument without a name is an error.
    fn copy<'n>(
        &mut self,
        node: &'n CstNode,
        this: Ty,
        args: Vec<Actual>,
        expected: Option<&Ty>,
        env: &Env,
        pending: &mut Vec<Pending<'n>>,
    ) -> Ty {
        let cands = match self.resolve(COPY_NAME, env) {
            Found::Funcs(cands) if args.iter().all(|a| a.name.is_some()) => cands,
            Found::Funcs(_) => {
                // The first parameter of the copy is the value itself.
                if let Some(a) = args.iter().find(|a| a.name.is_none()) {
                    self.mismatch(a.at, &this, &a.ty);
                }
                return Ty::Undetermined;
            }
            _ => {
                let this = self.s.apply(&this);
                self.fail(format!(
                    "{}:{}: a value of type `{}` is not a function",
                    node.span.start.line,
                    node.span.start.column,
                    show_ty(&this)
                ));
                return Ty::Undetermined;
            }
        };
        let args: Vec<Actual> = std::iter::once(Actual::new(node, this))
            .chain(args)
            .collect();
        self.select_call((node, COPY_NAME), &cands, &args, expected, env, pending)
    }

    /// The types of trailing lambdas (`{ ... }` and `fn(x) ...` after a call), deferred.
    fn trailing<'n>(
        &mut self,
        lams: &[&'n CstNode],
        env: &Env,
        pending: &mut Vec<Pending<'n>>,
    ) -> Vec<Actual> {
        lams.iter()
            .map(|l| Actual::new(l, self.defer(l, env, pending)))
            .collect()
    }

    /// Infer a receiver type hint from the following `.method(...)` suffix so overloaded
    /// receiver calls (e.g. `empty().compile`) can disambiguate before the dot step runs.
    fn next_dot_receiver_hint(&mut self, ds: &CstNode, env: &Env) -> Option<Ty> {
        let method = ds.child_rule("IdCon")?.collect_text();
        let method = method.trim();
        let Found::Funcs(cands) = self.resolve(method, env) else {
            return None;
        };
        if cands.is_empty() {
            return None;
        }
        let mut first_ty: Option<Ty> = None;
        let mut first_head: Option<String> = None;
        for c in &cands {
            let scheme = c.ty.as_ref()?;
            let t = match scheme {
                Ty::App(m, local) if **m == Ty::con(LOCAL_SCHEME) => {
                    instantiate(local, &mut self.s)
                }
                _ if c.in_env => scheme.clone(),
                _ => instantiate(scheme, &mut self.s),
            };
            let (params, _) = split_fun(&t)?;
            let (_, recv_ty) = params.first()?;
            if cands.len() == 1 {
                return Some(recv_ty.clone());
            }
            let head = match recv_ty.spine().0 {
                Ty::Con(name) => name.clone(),
                _ => return None,
            };
            match &first_head {
                None => {
                    first_head = Some(head);
                    first_ty = Some(recv_ty.clone());
                }
                Some(prev) if prev == &head => {}
                Some(_) => return None,
            }
        }
        first_ty
    }

    /// `x.f(...)` as `f(x, ...)`, and the methods the lowering matches by name.
    fn dot<'n>(
        &mut self,
        recv: Actual,
        (ds, trailing): (&'n CstNode, &[&'n CstNode]),
        with: Option<Rest<'n>>,
        env: &Env,
        exp: Option<&Ty>,
        mut pending: Vec<Pending<'n>>,
    ) -> Ty {
        let Some(method_node) = ds.child_rule("IdCon") else {
            if is_dotted_applier(ds)
                && let Some(ap) = ds.child_rule("Applier")
            {
                self.finish(pending);
                return self.apply_applier(recv.ty, ap, trailing, with, env, exp);
            }
            self.finish(pending);
            return Ty::Undetermined;
        };
        let mut args = vec![recv];
        if let Some(ap) = ds.child_rule("Applier") {
            args.extend(self.args(ap, env, &mut pending));
        }
        args.extend(self.trailing(trailing, env, &mut pending));
        if let Some(rest) = with {
            args.push(Actual::new(
                rest.with,
                self.defer_rest(rest, env, &mut pending),
            ));
        }
        let method = method_node.collect_text().trim().to_owned();
        if let Some(action) = match method.as_str() {
            "resume" => Some(ResumeContextAction::Resume),
            "resume-shallow" => Some(ResumeContextAction::ResumeShallow),
            "finalize" => Some(ResumeContextAction::Finalize),
            _ => None,
        } && let Some((value_ty, result_ty)) =
            split_resume_context_ty(&self.s.apply(&args[0].ty))
        {
            let callee = match action {
                ResumeContextAction::Resume | ResumeContextAction::ResumeShallow => {
                    fun_ty(vec![value_ty], result_ty)
                }
                ResumeContextAction::Finalize => fun_ty(vec![result_ty.clone()], result_ty),
            };
            let t = self.call_type(method_node, &callee, &args[1..]);
            self.finish(pending);
            self.plans
                .insert(key(method_node), Plan::ResumeContext(action));
            return t;
        }
        // A dotted `x.resume(y)` / `x.resume-shallow(y)` that is not `rcontext` refers to a
        // user-declared function/method, not the enclosing clause's bare `resume` binding.
        let dot_env;
        let lookup_env = if matches!(method.as_str(), "resume" | "resume-shallow")
            && matches!(env.get(&method), Some(Ty::Undetermined))
        {
            dot_env = Env::new();
            &dot_env
        } else {
            env
        };
        if !matches!(self.resolve(&method, lookup_env), Found::Funcs(_)) {
            self.finish(std::mem::take(&mut pending));
            match method.as_str() {
                "show" => return Ty::con("string"),
                "length" | "int" => return Ty::con("int"),
                "float64" => return Ty::con("float64"),
                "vector" => return Ty::Undetermined,
                _ => {}
            }
        }
        let t = self.call(method_node, &method, args, exp, lookup_env, &mut pending);
        self.finish(pending);
        t
    }

    fn atom(&mut self, atom: &CstNode, env: &Env, exp: Option<&Ty>) -> Ty {
        if let Some(lit) = atom_literal(atom) {
            return literal_type(lit);
        }
        if let Some(te) = atom.child_rule("TupleExpr") {
            let aes = te.child_rules("AExpr");
            let mut items = Vec::with_capacity(aes.len());
            for ae in &aes {
                let annot = ae.child_rule("PTypeScheme").map(|scheme| {
                    let written = self.expand_ty_checked(&read_type(scheme));
                    instantiate(&written, &mut self.s)
                });
                let inner_exp = annot
                    .as_ref()
                    .or_else(|| (aes.len() == 1).then_some(exp).flatten());
                let t = match ae.child_rule("Expr") {
                    Some(e) => self.expr(e, env, inner_exp),
                    None => Ty::Undetermined,
                };
                if let Some(written) = annot {
                    self.unify_at(ae.span.start, &written, &t);
                }
                items.push(t);
            }
            return match items.len() {
                0 => unit_ty(),
                1 => items.pop().unwrap_or(Ty::Undetermined),
                _ => tuple_ty(items),
            };
        }
        if let Some(le) = atom.child_rule("ListExpr") {
            let exp_elem = exp.and_then(|t| match self.s.apply(t) {
                Ty::App(h, e) if *h == Ty::con("list") => Some((*e).clone()),
                _ => None,
            });
            let mut elem = exp_elem.clone().unwrap_or_else(|| self.s.fresh());
            for ae in le.child_rules("AExpr") {
                if let Some(e) = ae.child_rule("Expr") {
                    let t = self.expr(e, env, exp_elem.as_ref());
                    if !self.unify_at(e.span.start, &elem, &t) {
                        elem = Ty::Undetermined;
                    }
                }
            }
            return list_ty(elem);
        }
        if atom.children.iter().any(is_context_hole) {
            let h = self.s.fresh();
            if self.hole_ty.is_none() {
                self.hole_ty = Some(h.clone());
            }
            return h;
        }
        if let Some(mask) = atom.child_rule("InjectExpr") {
            if let Some(b) = mask.child_rule("Block") {
                let ret = exp.cloned().unwrap_or_else(|| self.s.fresh());
                return self.function_body(result_position(b), ret, |ck| ck.block(b, env, exp));
            }
            let Some(e) = mask.child_rule("Expr") else {
                return Ty::Undetermined;
            };
            let action = self.expr(e, env, None);
            return split_fun(&self.s.apply(&action)).map_or(Ty::Undetermined, |(_, ret)| ret);
        }
        if let Some(ne) = atom.child_rule("NtlExpr")
            && atom.children.iter().any(|c| c.is_token && c.text == "ctx")
        {
            let prev_hole = self.hole_ty.take();
            let outer = self.context.replace(atom.span.start);
            let res_ty = self.op_expr(ne, true, env, None);
            let hole_ty = self.hole_ty.take().unwrap_or_else(|| res_ty.clone());
            self.hole_ty = prev_hole;
            self.context = outer;
            return Ty::apps(Ty::con("cctx"), vec![res_ty, hole_ty]);
        }
        if let Some(ic) = atom.child_rule("IdCon") {
            let raw = ic.collect_text().trim().to_owned();
            if matches!(raw.as_str(), "True" | "true" | "False" | "false") {
                return Ty::con("bool");
            }
            return match self.resolve(&raw, env) {
                Found::Local(t) => {
                    let ta = self.local_type(t);
                    if !self.suppress_deref
                        && let (Ty::Con(c), args) = ta.spine()
                        && c == "local-var"
                        && args.len() == 2
                    {
                        self.plans.insert(key(ic), Plan::Deref);
                        args[1].clone()
                    } else {
                        if let Some(v @ ImplicitVal::LocalFn { .. }) =
                            self.local_value(ic, &raw, &ta, env, 1)
                        {
                            self.plans.insert(key(ic), Plan::Value(v));
                        }
                        split_fun(&ta)
                            .map(|(ps, ret)| explicit_fun(&ps, &ret))
                            .unwrap_or(ta)
                    }
                }
                Found::Ctor(_, t) => {
                    let t = instantiate(&t, &mut self.s);
                    split_fun(&t)
                        .map(|(ps, ret)| explicit_fun(&ps, &ret))
                        .unwrap_or(t)
                }
                Found::EffectOp(sym, t) => {
                    let inst = instantiate(&t, &mut self.s);
                    match split_fun(&inst) {
                        Some((ps, ret)) => {
                            let arity = ps.len();
                            self.plans.insert(
                                key(ic),
                                Plan::Value(ImplicitVal::Global {
                                    sym,
                                    arity,
                                    args: (0..arity).map(Arg::Given).collect(),
                                    value: false,
                                }),
                            );
                            explicit_fun(&ps, &ret)
                        }
                        None => inst,
                    }
                }
                Found::Other => {
                    let declared = env
                        .keys()
                        .find(|name| matches_callable_stem(name, &raw))
                        .cloned()
                        .or_else(|| match self.resolve_mode(&raw, env, true) {
                            Found::Funcs(candidates) => {
                                candidates.into_iter().next().map(|c| c.name)
                            }
                            _ => None,
                        });
                    if let Some(declared) = declared {
                        let pos = ic.span.start;
                        self.fail(format!(
                            "{}:{}: identifier `{raw}` should be cased as `{declared}`",
                            pos.line, pos.column
                        ));
                    }
                    Ty::Undetermined
                }
                Found::Funcs(cands) => {
                    // A name whose every definition takes arguments is a function value;
                    // otherwise the lowering calls it with no arguments.
                    if !cands.iter().all(|c| c.in_env || !c.is_val) {
                        return self.select_call(
                            (ic, &raw),
                            &cands,
                            &[],
                            exp,
                            env,
                            &mut Vec::new(),
                        );
                    }
                    let want = exp.cloned().unwrap_or_else(|| self.s.fresh());
                    match self.function_value(ic, &raw, &want, env, 1) {
                        Some(v) => {
                            self.plans.insert(key(ic), Plan::Value(v));
                            want
                        }
                        None => Ty::Undetermined,
                    }
                }
            };
        }
        if is_wildcard_atom(atom) {
            return self
                .wildcards
                .get(&key(atom))
                .cloned()
                .unwrap_or(Ty::Undetermined);
        }
        Ty::Undetermined
    }

    fn bind_pattern(&mut self, pn: &CstNode, t: &Ty, env: &mut Env) {
        let mut pat_ty = t.clone();
        if let Some(ta) = pn.child_rule("TypeAnnot") {
            let a = read_type(ta);
            let a = self.expand_ty_checked(&a);
            self.unify_at(pn.span.start, &a, t);
            pat_ty = a;
        }
        if let Some(pa) = pn.child_rule("PatAtom") {
            self.bind_pat_atom(pa, &pat_ty, env);
        }
    }

    fn bind_pat_atom(&mut self, pa: &CstNode, t: &Ty, env: &mut Env) {
        let nps = pa.child_rules("NamedPattern");
        if let Some(tok) = pa
            .children
            .iter()
            .find(|c| c.is_token && c.kind == "ConTok")
        {
            let (chosen_sym, ct, disambiguated) = if let Some(ct) = self.ctors.get(&tok.text) {
                (None, Some(ct.clone()), false)
            } else {
                let cands = self.imported_ctor_types(&tok.text);
                if cands.len() > 1 {
                    let picked = cands.iter().find(|(_, ct)| {
                        let saved_s = self.s.clone();
                        let saved_trial = self.trial;
                        let saved_failed = self.trial_failed;
                        let saved_quiet = self.quiet;
                        self.trial = true;
                        self.trial_failed = false;
                        self.quiet = false;
                        let inst = instantiate(ct, &mut self.s);
                        let (fields, result) =
                            split_fun(&inst).unwrap_or_else(|| (Vec::new(), inst));
                        self.unify_at(pa.span.start, t, &result);
                        let arity_ok = field_slots(pa, &tok.text, &fields, &nps).is_ok();
                        let ok = !self.trial_failed && arity_ok;
                        self.s = saved_s;
                        self.trial = saved_trial;
                        self.trial_failed = saved_failed;
                        self.quiet = saved_quiet;
                        ok
                    });
                    if let Some((sym, ct)) = picked {
                        (Some(sym.clone()), Some(ct.clone()), true)
                    } else {
                        let (sym, ct) = &cands[0];
                        (Some(sym.clone()), Some(ct.clone()), true)
                    }
                } else {
                    match cands.into_iter().next() {
                        Some((sym, ct)) => (Some(sym), Some(ct), false),
                        None => (None, None, false),
                    }
                }
            };
            let Some(ct) = ct.map(|ct| instantiate(&ct, &mut self.s)) else {
                for p in nps.iter().filter_map(|np| np.child_rule("Pattern")) {
                    self.bind_pattern(p, &Ty::Undetermined, env);
                }
                return;
            };
            let (fields, result) = split_fun(&ct).unwrap_or_else(|| (Vec::new(), ct));
            self.unify_at(pa.span.start, t, &result);
            let slots = match field_slots(pa, &tok.text, &fields, &nps) {
                Ok(slots) => slots,
                Err(error) => return self.fail(error),
            };
            for (slot, (_, ft)) in slots.iter().zip(&fields) {
                if let Some(p) = slot.and_then(|i| nps[i].child_rule("Pattern")) {
                    self.bind_pattern(p, ft, env);
                }
            }
            let named = nps.iter().any(|np| np.child_rule("Identifier").is_some());
            let need_slots = named || nps.len() < slots.len();
            if disambiguated && let Some(sym) = chosen_sym {
                self.plans.insert(
                    key(pa),
                    Plan::PatCtor {
                        sym,
                        slots: need_slots.then_some(slots),
                    },
                );
            } else if need_slots {
                self.plans.insert(key(pa), Plan::Fields(slots));
            }
            return;
        }
        if let Some(lit) = pa.child_rule("Literal") {
            self.unify_at(pa.span.start, t, &literal_type(lit));
            return;
        }
        if let Some(qi) = pa.child_rule("QIdentifier") {
            env.insert(qi.collect_text().trim().to_owned(), t.clone());
            if let Some(inner) = pa.child_rule("Pattern") {
                self.bind_pattern(inner, t, env);
            }
            return;
        }
        if is_list_pattern(pa) {
            let elem = self.s.fresh();
            let elem = if self.unify_at(pa.span.start, t, &list_ty(elem.clone())) {
                elem
            } else {
                Ty::Undetermined
            };
            for p in pa.child_rules("Pattern") {
                self.bind_pattern(p, &elem, env);
            }
            return;
        }
        if pa.has_token("(") {
            match nps.len() {
                0 => {}
                1 => {
                    if let Some(p) = nps[0].child_rule("Pattern") {
                        self.bind_pattern(p, t, env);
                    }
                }
                n => {
                    let items: Vec<Ty> = (0..n).map(|_| self.s.fresh()).collect();
                    let items = if self.unify_at(pa.span.start, t, &tuple_ty(items.clone())) {
                        items
                    } else {
                        vec![Ty::Undetermined; n]
                    };
                    for (np, it) in nps.iter().zip(items) {
                        if let Some(p) = np.child_rule("Pattern") {
                            self.bind_pattern(p, &it, env);
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone)]
enum PendingKind<'n> {
    LambdaOrBlock(&'n CstNode, Vec<(ParamInfo, Ty)>),
    /// The rest of a block after `with`. Its parameter is in the environment.
    Rest(Rest<'n>),
    /// An expression containing unbound `_` wildcard parameters (e.g. `_.show.println`).
    WildcardLambda(&'n CstNode, Vec<(Key, Ty)>),
    FuncVal {
        ic: &'n CstNode,
        raw: String,
    },
    ZeroArgCall {
        ic: &'n CstNode,
        raw: String,
    },
    List(&'n CstNode),
    CallImplicit {
        node: &'n CstNode,
        arg_idx: usize,
        name: String,
    },
}

/// A function argument whose checking is deferred until the call selects its callee.
#[derive(Clone)]
struct Pending<'n> {
    kind: PendingKind<'n>,
    ret: Ty,
    env: Env,
    eff_args: Vec<(String, Vec<Ty>)>,
}

/// The argument of a constructor pattern that each field takes: those without a name in the
/// order of the fields, then the named ones (ADR 0327).
fn field_slots(
    pa: &CstNode,
    ctor: &str,
    fields: &[Param],
    nps: &[&CstNode],
) -> Result<Vec<Option<usize>>, String> {
    if nps.len() > fields.len() {
        let Pos { line, column, .. } = pa.span.start;
        return Err(format!(
            "{line}:{column}: `{ctor}` has {} fields, but {} patterns are written",
            fields.len(),
            nps.len()
        ));
    }
    let name = |i: usize| nps[i].child_rule("Identifier");
    let mut slots: Vec<Option<usize>> = (0..nps.len())
        .filter(|&i| name(i).is_none())
        .map(Some)
        .collect();
    let positional = slots.len();
    slots.resize(fields.len(), None);
    for i in 0..nps.len() {
        let Some(id) = name(i) else { continue };
        let Pos { line, column, .. } = id.span.start;
        let text = id.collect_text();
        let field = text.trim();
        let slot = (positional..fields.len())
            .find(|&f| param_raw_name(&fields[f].0) == Some(field))
            .ok_or_else(|| {
                format!("{line}:{column}: `{ctor}` has no field `{field}` left to match")
            })?;
        if slots[slot].replace(i).is_some() {
            return Err(format!(
                "{line}:{column}: field `{field}` is matched more than once"
            ));
        }
    }
    Ok(slots)
}

/// Whether the `hole` of the `ctx` around `node` is in it.
fn has_hole(node: &CstNode) -> bool {
    if node.is_token {
        return is_context_hole(node);
    }
    let context = node.kind == "Atom" && node.has_token("ctx");
    !context && node.children.iter().any(has_hole)
}

/// Where the value of the rest of a block starts.
fn rest_position(ws: &CstNode, body: RestBody<'_>) -> Pos {
    match body {
        RestBody::Stmts(stmts) => stmts.last().map_or(ws.span.end, |s| s.span.start),
        RestBody::Block(ble) => result_position(ble),
    }
}

fn bare_zero_arg_call(e: &CstNode) -> Option<&CstNode> {
    let oe = e.child_rule("BasicExpr")?.child_rule("OpExpr")?;
    if !oe.child_rules("OperatorVar").is_empty() {
        return None;
    }
    let pre = oe.child_rule("PrefixExpr")?;
    if !pre.child_rules("PrefixOp").is_empty() {
        return None;
    }
    let ae = pre.child_rule("AppExpr")?;
    let suffixes: Vec<&CstNode> = ae
        .children
        .iter()
        .filter(|c| !c.is_token && c.kind != "Atom")
        .collect();
    let [ap] = suffixes.as_slice() else {
        return None;
    };
    if ap.kind != "Applier" || !ap.child_rules("Argument").is_empty() {
        return None;
    }
    ae.child_rule("Atom")?.child_rule("IdCon")
}

fn bare_atom<'n>(e: &'n CstNode, rule: &str) -> Option<&'n CstNode> {
    let oe = e.child_rule("BasicExpr")?.child_rule("OpExpr")?;
    if !oe.child_rules("OperatorVar").is_empty() {
        return None;
    }
    let pre = oe.child_rule("PrefixExpr")?;
    if !pre.child_rules("PrefixOp").is_empty() {
        return None;
    }
    let ae = pre.child_rule("AppExpr")?;
    if ae.children.iter().any(|c| {
        !c.is_token
            && matches!(
                c.kind.as_str(),
                "DotSuffix" | "Applier" | "Indexer" | "Block" | "Lambda"
            )
    }) {
        return None;
    }
    ae.child_rule("Atom")?.child_rule(rule)
}

fn is_literal_or_list(e: &CstNode) -> bool {
    if bare_atom(e, "Literal").is_some() {
        return true;
    }
    bare_atom(e, "ListExpr").is_some_and(|le| {
        le.child_rules("AExpr")
            .iter()
            .all(|ae| ae.child_rule("Expr").is_some_and(is_literal_or_list))
    })
}

fn bare_idcon(e: &CstNode) -> Option<&CstNode> {
    bare_atom(e, "IdCon")
}

/// Whether `atom` is a bare `_` wildcard in expression position (not `_foo`).
pub(crate) fn is_wildcard_atom(atom: &CstNode) -> bool {
    atom.kind == "Atom"
        && atom
            .children
            .iter()
            .any(|c| c.is_token && c.kind == "WildcardTok" && c.text == "_")
}

/// Whether `e` is just a bare `_` expression (with no operators or suffixes).
pub(crate) fn is_bare_wildcard(e: &CstNode) -> bool {
    let Some(oe) = e
        .child_rule("BasicExpr")
        .and_then(|b| b.child_rule("OpExpr"))
    else {
        return false;
    };
    if !oe.child_rules("OperatorVar").is_empty() {
        return false;
    }
    let Some(pre) = oe.child_rule("PrefixExpr") else {
        return false;
    };
    if !pre.child_rules("PrefixOp").is_empty() {
        return false;
    }
    let Some(ae) = pre.child_rule("AppExpr") else {
        return false;
    };
    if ae.children.iter().any(|c| {
        !c.is_token
            && matches!(
                c.kind.as_str(),
                "DotSuffix" | "Applier" | "Indexer" | "Block" | "Lambda" | "LambdaLine"
            )
    }) {
        return false;
    }
    ae.child_rule("Atom").is_some_and(is_wildcard_atom)
}

/// Collect unbound `_` wildcard `Atom` nodes belonging to `node`'s implicit lambda, in
/// left-to-right source order. Bare `_` arguments bubble up to the enclosing expression
/// (`foo(_, 2)` -> `fn(x) foo(x, 2)`, `zipwith(_, _)` -> `fn(x, y) zipwith(x, y)`), while
/// compound arguments (`_.show.println`, `_ + 1`, `inc(_)`) form their own lambdas.
pub(crate) fn collect_wildcards(node: &CstNode) -> Vec<&CstNode> {
    fn walk<'n>(node: &'n CstNode, out: &mut Vec<&'n CstNode>) {
        if node.is_token {
            return;
        }
        match node.kind.as_str() {
            "Lambda" | "LambdaLine" | "Block" | "HandlerExpr" | "OpClauses" | "MatchRule"
            | "WithStat" | "WithExpr" | "ValExpr" | "LocalFunDecl" | "LocalValDecl" | "VarDecl"
            | "FunDef" | "Pattern" | "PatAtom" | "ParamId" | "Binder" | "PType" | "PTypeScheme"
            | "TId" | "TLabel" | "DefaultExpr" | "OpParams" | "ReturnExpr" => {
                return;
            }
            "Atom" if is_wildcard_atom(node) => {
                out.push(node);
                return;
            }
            "Atom" if node.has_token("ctx") => return,
            "AppExpr" => {
                // Keep `(_ + 1)(41)` scoped to the parenthesized expression rather than lifting
                // `_` past the applier.
                let skip_paren = node.child_rule("Atom").is_some_and(|a| {
                    a.child_rule("TupleExpr")
                        .is_some_and(|te| te.child_rules("AExpr").len() == 1)
                }) && node.child_rule("Applier").is_some();
                for c in &node.children {
                    if skip_paren && c.kind == "Atom" {
                        continue;
                    }
                    walk(c, out);
                }
                return;
            }
            "Argument" => {
                let expr = node.child_rule("Expr").or_else(|| {
                    node.child_rule("AExpr")
                        .and_then(|ae| ae.child_rule("Expr"))
                });
                if let Some(e) = expr
                    && is_bare_wildcard(e)
                {
                    walk(e, out);
                }
                return;
            }
            _ => {}
        }
        for c in &node.children {
            walk(c, out);
        }
    }
    let mut out = Vec::new();
    walk(node, &mut out);
    out
}

/// How a call fills one parameter.
enum Slot {
    Given(usize),
    Implicit(String, Ty),
    Default(usize),
}

/// Fill the parameters with the arguments: named implicit arguments by name, then the
/// positional ones in order over the explicit parameters and, when more are given, over
/// the implicit ones. `None` when the arguments do not fit the parameters.
fn assign_args(params: &[Param], args: &[Actual]) -> Option<Vec<Slot>> {
    let mut slots: Vec<Option<Slot>> = params.iter().map(|_| None).collect();
    let mut positional = Vec::new();
    for (i, arg) in args.iter().enumerate() {
        match &arg.name {
            Some(n) => {
                let p = if let Some(imp) = n.strip_prefix('?') {
                    params
                        .iter()
                        .position(|(pn, _)| is_implicit(pn) && param_raw_name(pn) == Some(imp))?
                } else {
                    params
                        .iter()
                        .position(|(pn, _)| !is_implicit(pn) && param_raw_name(pn) == Some(n))
                        .or_else(|| {
                            params
                                .iter()
                                .position(|(pn, _)| param_raw_name(pn) == Some(n))
                        })?
                };
                if slots[p].is_some() {
                    return None;
                }
                slots[p] = Some(Slot::Given(i));
            }
            None => positional.push(i),
        }
    }
    // The explicit parameters, and those with a default value, in their order.
    let explicit: Vec<usize> = (0..params.len())
        .filter(|&p| !is_implicit(&params[p].0) && slots[p].is_none())
        .collect();
    let required = explicit
        .iter()
        .filter(|&&p| !is_optional(&params[p].0))
        .count();
    let implicit: Vec<usize> = (0..params.len())
        .filter(|&p| is_implicit(&params[p].0) && slots[p].is_none())
        .collect();
    if positional.len() < required || positional.len() > explicit.len() + implicit.len() {
        return None;
    }
    for (p, a) in explicit.iter().chain(&implicit).zip(&positional) {
        slots[*p] = Some(Slot::Given(*a));
    }
    Some(
        slots
            .into_iter()
            .zip(params)
            .enumerate()
            .map(|(p, (s, (n, t)))| {
                s.unwrap_or_else(|| {
                    if is_optional(n) {
                        Slot::Default(p)
                    } else {
                        Slot::Implicit(n.clone().unwrap_or_default(), t.clone())
                    }
                })
            })
            .collect(),
    )
}

/// Whether a locally qualified name has the `default` qualifier.
fn is_default(name: &str) -> bool {
    name.split('/').rev().skip(1).any(|q| q == "default")
}

fn push_cand(out: &mut Vec<Cand>, c: Cand) {
    if !out.iter().any(|o| o.sym == c.sym) {
        out.push(c);
    }
}

fn bind_param(env: &mut Env, p: &ParamInfo, t: Ty) {
    if p.implicit {
        env.insert(format!("?{}", p.name), t);
    } else {
        env.insert(p.name.clone(), with_names(&t, &p.names));
    }
}

/// `t` with the names of its parameters, when it is a function type of as many parameters.
fn with_names(t: &Ty, names: &[Option<String>]) -> Ty {
    match split_fun(t) {
        Some((params, ret)) if params.len() == names.len() => {
            let params = params.into_iter().zip(names).map(|p| match p {
                ((None, t), Some(name)) => named_param(name, t),
                ((marker, t), _) => marked(&marker, &t),
            });
            fun_ty(params.collect(), ret)
        }
        _ => t.clone(),
    }
}

/// The names of the parameters of the function type an annotation writes.
fn written_names(n: &CstNode) -> Option<Vec<Option<String>>> {
    if n.kind != "TArrow" {
        return ["PTypeScheme", "ParameterType", "PType", "TArrow"]
            .iter()
            .find_map(|k| n.child_rule(k))
            .and_then(written_names);
    }
    n.child_rule("TResult")?;
    let params = n.child_rule("TAtom")?.child_rules("ParamTypeX");
    let name = |p: &CstNode| {
        p.child_rule("ParamId")
            .map(|n| n.collect_text().trim().to_owned())
            .filter(|n| !n.starts_with('?') && n != "_")
    };
    Some(params.into_iter().map(name).collect())
}

/// The names of the parameters of a function expression.
fn lambda_names(ble: &CstNode) -> Option<Vec<Option<String>>> {
    let e = ble.child_rule("Expr")?;
    let lam = e
        .child_rule("Lambda")
        .or_else(|| e.child_rule("BasicExpr")?.child_rule("Lambda"))?;
    let params = lam.child_rule("FunDef")?.child_rule("Parameters")?;
    let name = |p: ParamInfo| (!p.implicit && p.name != "_").then_some(p.name);
    Some(read_params(params).into_iter().map(name).collect())
}

/// The name a pattern consists of.
fn pattern_name(pn: &CstNode) -> Option<String> {
    let pa = pn.child_rule("PatAtom")?;
    pa.child_rule("Pattern").is_none().then_some(())?;
    Some(
        pa.child_rule("QIdentifier")?
            .collect_text()
            .trim()
            .to_owned(),
    )
}

/// Where the expression starts whose value a block, or an expression in a block, has.
fn result_position(node: &CstNode) -> Pos {
    let block = if node.kind == "Block" {
        Some(node)
    } else {
        node.child_rule("Expr").unwrap_or(node).child_rule("Block")
    };
    let mut seqs = Vec::new();
    if let Some(sts) = block.and_then(|b| b.find_first("Statements")) {
        collect_stmt_seqs(sts, &mut seqs);
    }
    seqs.last().map_or(node, |s| *s).span.start
}

/// Where the value of a match rule starts.
fn guards_position(guards: &CstNode) -> Pos {
    guards
        .child_rule("BlockExpr")
        .or_else(|| guards.child_rule("Block"))
        .or_else(|| guards.child_rule("GuardBar")?.child_rule("BlockExpr"))
        .map_or(guards.span.start, result_position)
}

/// The type of a local function as the environment holds it.
fn local_scheme(t: &Ty) -> Ty {
    Ty::app(Ty::con(LOCAL_SCHEME), t.clone())
}

fn metas(t: &Ty, out: &mut BTreeSet<u32>) {
    match t {
        Ty::Meta(m) => {
            out.insert(*m);
        }
        Ty::App(f, a) => {
            metas(f, out);
            metas(a, out);
        }
        _ => {}
    }
}

/// `generalize`, but for the metavariables of the surrounding function.
fn generalize_except(t: &Ty, outer: &BTreeSet<u32>) -> Ty {
    match t {
        Ty::Meta(m) if outer.contains(m) => t.clone(),
        Ty::App(f, a) => Ty::app(generalize_except(f, outer), generalize_except(a, outer)),
        _ => generalize(t),
    }
}

/// Whether the lowering computes `op` on builtin operands without a selected definition
/// (`combine_op` and `combine_koka_op`, ADR 0225).
fn has_operation(op: &str, l: &Ty, r: &Ty) -> bool {
    let both = |c: &str| con_name(l) == Some(c) && con_name(r) == Some(c);
    let either = |c: &str| con_name(l) == Some(c) || con_name(r) == Some(c);
    match op {
        "/" => !both("ssize_t"),
        "&&" | "||" | "+" | "-" | "*" => true,
        "==" | "!=" | "<" | "<=" | ">" | ">=" => true,
        "++" => both("string"),
        "%" => !either("float64") && !both("ssize_t"),
        _ => false,
    }
}

fn combine_types(s: &mut Subst, l: Ty, op: &str, r: Ty) -> Ty {
    let trial = |s: &mut Subst, a: &Ty, b: &Ty| {
        let mut t = s.clone();
        if unify(&mut t, a, b).is_ok() {
            *s = t;
            true
        } else {
            false
        }
    };
    match op {
        "&&" | "||" | "==" | "!=" | "<" | "<=" | ">" | ">=" => Ty::con("bool"),
        "++" => {
            if trial(s, &l, &r) {
                l
            } else {
                Ty::Undetermined
            }
        }
        "+" | "-" | "*" | "/" | "%" => {
            let is = |t: &Ty, c: &str| con_name(&s.apply(t)) == Some(c);
            if is(&l, "float64") || is(&r, "float64") {
                Ty::con("float64")
            } else if matches!(s.apply(&l), Ty::Undetermined) {
                r
            } else if trial(s, &l, &r) {
                l
            } else {
                Ty::Undetermined
            }
        }
        _ => Ty::Undetermined,
    }
}
