//! CST -> `FrontendCoreModule` lowering for Haskell, directed by the inferred types
//! (ADR 0049).
//!
//! The lowering reads the results of `infer`: how each name resolves, which
//! dictionaries its class predicates take, what each numeric literal becomes, and which
//! `Monad` dictionary each `do` block uses. It knows no names of the base library except
//! the reserved `prim'` builtins, the constructors of the builtin types (`Bool`, lists,
//! tuples, `ErrorCall`) and the functions that desugaring uses (`concatMap`, the
//! `enumFrom` family).
//!
//! Values follow one representation:
//!
//! - Every function value is a closure of one argument; known functions are called
//!   directly with all their arguments, partial applications become closures.
//! - Arguments, constructor fields and `let` bindings are delayed in thunks; the places
//!   that need a value in weak head normal form force it.
//! - `Bool` is a boolean, `()` the unit literal, `Int` and `Char` are scalars, and
//!   `Double` is a 64-bit float; the uniform value representation (ADR 0053, ADR 0067)
//!   boxes them at untyped boundaries. Lists, tuples and data types are constructors.
//! - An `IO a` is a closure that takes the unit value and runs the action.
//! - A class dictionary is a constructor with the superclass dictionaries and then the
//!   methods.

use crate::fixed::{FixedInt, FixedOp, IntConst, div_rem, fixed_prim, mul_add};
use crate::infer::specialize::{Version, version_symbol};
use crate::infer::{
    CtorInfo, Group, Key, LitTy, Occ, PatSynBuilder, Resolved, SynonymUpdate, TypeInfo,
    UnboxedKind, ValKind, cases_alts, check_tuple_args, dict_ctor_name, field_name, funbind_head,
    group_decls, guarded_alts, is_conname, is_negated, key, name_of, op_fixities_of, op_nodes,
    op_text, parse_unboxed_expr, pat_items, pattern_binders, text, top_decls, tuple_con,
    view_parts, wild_field_key,
};
use crate::infer::{LibBody, ModuleEnv, Program, body_decls};
use crate::normalize::normalize_tree;
use crate::types::{
    ClassDefault, Dict, Fixity, InstInfo, OWN_DICT, OpTree, Scheme, Ty, base_of, fold_ops,
    resolve_ops,
};
use mimoid::frontend_ir::{
    CycleMode, FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendValType,
    InlineHint, IntKind, MAX_EXACT_INT_WORDS, PrimOp,
};
use mimoid::mcore::{CafDecl, OriginId, Purity, RuntimeOrigin};
use mimoid_lang_common::ast_kit::{collect_free_vars, collect_free_vars_with};
use mimoid_lang_common::cli::{THREAD_ENTRY, system_effect_without_c};
use mimoid_lang_common::exact;
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, call_closure, case_expr, closure, ctor_hash, float_lit,
    host_call, if_else, int, join_expr, jump_expr, let_in, let_rec, make_con, make_module, prim,
    prim_of_kind, prim_w64, rename_func_refs_map, rt_host_effect, simple_fn, str_lit, throw_expr,
    try_catch, unescape_haskell_string, unit, var, visit_mut,
};
use mimoid_lang_common::names::{derived_symbol, symbol, symbol_part};
use mimoid_lang_common::peghs::CstNode;
#[cfg(feature = "peghs")]
use mimoid_lang_common::peghs::PeghsGrammar;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
#[cfg(feature = "peghs")]
use std::sync::OnceLock;

mod coerce;
mod foreign;
mod host;

type E = FrontendExpr;
type R<T> = Result<T, String>;

pub const HASKELL_GRAMMAR: &str = include_str!("../grammar/Haskell.hpeg");
pub const HASKELL_TRIVIA: &[&str] = &["Ws", "Comment"];

const TAG_NIL: u32 = 100;
const TAG_CONS: u32 = 101;
const NIL: &str = "Nil";
const CONS: &str = "Cons";
/// The module of the exceptions of the compiler (ADR 0190).
pub(crate) const EXCEPTION_MODULE: &str = "GHC.Internal.Exception";
/// The constructor that `Data.ByteString.Internal` shows in place of the one it has.
const BYTE_STRING_BS: &str = "Data.ByteString.Internal.BS";
/// The constructor that it has (ADR 0198).
const BYTES_SLICE: &str = "Data.ByteString.Internal.BytesSlice";

#[cfg(feature = "peghs")]
fn grammar() -> Result<&'static PeghsGrammar, String> {
    static GRAMMAR: OnceLock<PeghsGrammar> = OnceLock::new();
    if let Some(g) = GRAMMAR.get() {
        return Ok(g);
    }
    let loaded = PeghsGrammar::load(HASKELL_GRAMMAR, None)?;
    let _ = GRAMMAR.set(loaded);
    GRAMMAR
        .get()
        .ok_or_else(|| "failed to cache Haskell grammar".to_owned())
}

#[cfg(not(feature = "peghs"))]
fn peghs_disabled_err() -> String {
    "libpeghs support is disabled (enable the `peghs` feature or use `compile_program_with_parser_and_options`)".to_owned()
}

pub fn dump_cst(source: &str) -> Result<String, String> {
    dump_cst_with_path(source, None)
}

pub fn dump_cst_with_path(source: &str, path: Option<&Path>) -> Result<String, String> {
    #[cfg(feature = "peghs")]
    {
        let preprocessed =
            crate::extensions::mark_standalone_implicit(crate::cpp::preprocess(source, path)?);
        dump_cst_preprocessed(&preprocessed)
    }
    #[cfg(not(feature = "peghs"))]
    {
        let _ = (source, path);
        Err(peghs_disabled_err())
    }
}

/// [`dump_cst`] for text that CPP has already gone through (ADR 0189).
pub fn dump_cst_preprocessed(text: &str) -> Result<String, String> {
    let mut root = parse_tree(text)?;
    crate::magic_hash::unmark(&mut root);
    Ok(root.debug_tree(8))
}

pub fn parse_module_with_path(source: &str, path: Option<&Path>) -> Result<CstNode, String> {
    #[cfg(feature = "peghs")]
    {
        let preprocessed =
            crate::extensions::mark_standalone_implicit(crate::cpp::preprocess(source, path)?);
        parse_preprocessed(&preprocessed)
    }
    #[cfg(not(feature = "peghs"))]
    {
        let _ = (source, path);
        Err(peghs_disabled_err())
    }
}

/// Parses text that CPP has already gone through (ADR 0189).
pub(crate) fn parse_preprocessed(text: &str) -> Result<CstNode, String> {
    let mut root = parse_tree(text)?;
    crate::magic_hash::unmark(&mut root);
    normalize_tree(&mut root)?;
    Ok(root)
}

/// The tree as the grammar gives it.
pub(crate) fn parse_tree(text: &str) -> Result<CstNode, String> {
    #[cfg(feature = "peghs")]
    {
        let parsed = grammar()?.parse_cst(text, HASKELL_TRIVIA);
        Ok(parsed
            .map_err(|e| crate::magic_hash::unmark_text(&e.to_string()))?
            .cst)
    }
    #[cfg(not(feature = "peghs"))]
    {
        let _ = text;
        Err(peghs_disabled_err())
    }
}

/// Callback type for an external `peg-hs` CBOR CST parser hook.
pub type CborParserFn = dyn Fn(&str, &str) -> Result<Vec<u8>, String>;

/// Preprocess `source` and parse it into a [`CstNode`] via an external parser returning
/// `peg-hs` CBOR CST bytes (ADR 0119).
#[allow(clippy::type_complexity)]
pub fn parse_module_with_parser(
    source: &str,
    path: Option<&Path>,
    parser: &CborParserFn,
) -> Result<CstNode, String> {
    let preprocessed =
        crate::extensions::mark_standalone_implicit(crate::cpp::preprocess(source, path)?);
    parse_preprocessed_with_parser(&preprocessed, parser)
}

/// [`parse_preprocessed`] with an external parser.
#[allow(clippy::type_complexity)]
pub(crate) fn parse_preprocessed_with_parser(
    text: &str,
    parser: &CborParserFn,
) -> Result<CstNode, String> {
    let cbor = parser(HASKELL_GRAMMAR, text)?;
    let mut root = mimoid_lang_common::peghs::decode_cbor_cst(&cbor, HASKELL_TRIVIA)?;
    crate::magic_hash::unmark(&mut root);
    normalize_tree(&mut root)?;
    Ok(root)
}

pub fn parse_module(source: &str) -> Result<CstNode, String> {
    parse_module_with_path(source, None)
}

/// Type-checks one source file with the base library modules it imports, then lowers
/// the program into one module (ADR 0049).
pub fn compile_source(
    path: &Path,
    source: &str,
    _is_entry: bool,
) -> Result<FrontendCoreModule, String> {
    let mut mods = crate::program::compile_program(&[(path.to_path_buf(), source.to_owned())])?;
    mods.pop()
        .ok_or_else(|| "no module was produced".to_owned())
}

/// A module to lower: its inference results and the CST they were computed on.
pub struct LowerModule<'a> {
    pub name: &'a str,
    pub sym: &'a str,
    pub is_lib: bool,
    /// The path as the caller gave it. `None` for a module of the base library.
    pub path: Option<&'a std::path::Path>,
    pub is_entry: bool,
    pub root: &'a CstNode,
    pub info: &'a TypeInfo,
    pub inline_hints: &'a BTreeMap<String, InlineHint>,
    /// For a base library module whose bodies are inferred and lowered at their first use
    /// (ADR 0283).
    pub env: Option<&'a RefCell<ModuleEnv>>,
}

impl<'a> LowerModule<'a> {
    /// Runs `f` with the inference results `info` of this module, or of one body of it.
    fn lower<T>(
        &self,
        prog: &Program,
        out: &mut Out,
        info: &TypeInfo,
        f: impl FnOnce(&mut Lw) -> R<T>,
    ) -> R<T> {
        let start = out.funcs.len();
        let mut lw = Lw {
            prog,
            info,
            module: self.name,
            msym: self.sym,
            is_lib: self.is_lib,
            root: self.root,
            inline_hints: self.inline_hints,
            out,
            scopes: Vec::new(),
            group_scopes: 0..0,
            whnf_vars: BTreeSet::new(),
            local_fns: BTreeMap::new(),
            rec_dicts: Vec::new(),
            closed_rec_dicts: Vec::new(),
            version: None,
        };
        let result = f(&mut lw).map_err(|e| self.error(&e))?;
        lw.finish_local_fns(start);
        if self.is_lib {
            let added: Vec<String> = out.funcs[start..].iter().map(|f| f.name.clone()).collect();
            out.lib_funcs.extend(added);
        }
        Ok(result)
    }

    fn error(&self, e: &str) -> String {
        crate::program::name_module_error(self.name, self.path, e)
    }
}

/// A function of a base library module that is made at its first use.
enum LibFn<'a> {
    Fun(String, Vec<&'a CstNode>),
    Default(String, &'a CstNode, String, Vec<&'a CstNode>),
    Method(usize, &'a CstNode, String, Vec<&'a CstNode>),
    /// A default method that the uses of one instance share.
    Shared(usize, String),
    Dictionary(usize),
    /// An instance of `Typeable`, which has no declaration (ADR 0190).
    Typeable(usize),
    /// The version of the number of a function, a method or a dictionary (ADR 0201).
    Version(Box<LibFn<'a>>, usize),
}

/// Infers and lowers the functions of the modules with an environment that the others use, or
/// that `named` has (ADR 0283). Returns their names, in that order.
fn lower_used(
    prog: &Program,
    mods: &[LowerModule],
    out: &mut Out,
    named: impl IntoIterator<Item = String>,
) -> R<Vec<String>> {
    let mut waiting: BTreeMap<String, (&LowerModule, LibFn)> = BTreeMap::new();
    for m in mods.iter().filter(|m| m.env.is_some()) {
        let functions = m.lower(prog, out, m.info, |lw| lw.library_functions(m.root))?;
        waiting.extend(functions.into_iter().map(|(sym, f)| (sym, (m, f))));
    }
    if waiting.is_empty() {
        return Ok(Vec::new());
    }
    // Where the functions of `out` are, up to `indexed`.
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    let mut indexed = 0;
    let mut queue: VecDeque<String> = named.into_iter().collect();
    let mut seen: BTreeSet<String> = queue.iter().cloned().collect();
    let mut found = BTreeSet::new();
    for f in out
        .funcs
        .iter()
        .filter(|f| !out.lib_funcs.contains(&f.name))
    {
        collect_expr_refs(&f.body, &mut found);
    }
    for f in runtime_funcs() {
        collect_expr_refs(&f.body, &mut found);
    }
    let mut lowered = Vec::new();
    // The functions with a mask, by the name of the function without it that they replace.
    let mut masked = BTreeMap::new();
    for m in mods.iter().filter(|m| m.env.is_some()) {
        let pairs = m.lower(prog, out, m.info, |lw| Ok(lw.masked_functions(m.root)))?;
        masked.extend(pairs);
    }
    loop {
        for name in std::mem::take(&mut found) {
            if !seen.contains(&name) {
                seen.insert(name.clone());
                queue.push_back(name);
            }
        }
        let Some(name) = queue.pop_front() else {
            let next = masked
                .keys()
                .find(|name| has_other_threads(out) && index.contains_key(*name))
                .cloned();
            let Some((name, by)) = next.and_then(|name| masked.remove_entry(&name)) else {
                return Ok(lowered);
            };
            let (m, f) = waiting
                .remove(&by)
                .ok_or("internal: no function with a mask")?;
            lowered.push(by.clone());
            lower_library_function(prog, m, out, &f)?;
            put_in_place(out, &name, &by, index[&name], indexed);
            for (i, f) in out.funcs.iter().enumerate().skip(indexed) {
                index.insert(f.name.clone(), i);
                collect_expr_refs(&f.body, &mut found);
            }
            indexed = out.funcs.len();
            continue;
        };
        if let Some((m, f)) = waiting.remove(&name) {
            lowered.push(name.clone());
            lower_library_function(prog, m, out, &f)?;
        }
        for (i, f) in out.funcs.iter().enumerate().skip(indexed) {
            index.insert(f.name.clone(), i);
        }
        indexed = out.funcs.len();
        if let Some(&i) = index.get(&name) {
            collect_expr_refs(&out.funcs[i].body, &mut found);
        }
    }
}

/// Whether the functions of `out` can start a thread or throw an exception to one. The safepoints
/// of [`needs_safepoints`] need this.
fn has_other_threads(out: &Out) -> bool {
    HOST_IO.iter().any(|e| {
        matches!(e.op, "rt_thread_fork" | "rt_thread_throw_to") && out.host_io.contains(e.helper)
    })
}

/// Gives the function `by` the name `name`. The functions from `start` on were made for `by`, and
/// what they call `name` is the function at `plain`, which gets another name (ADR 0250).
fn put_in_place(out: &mut Out, name: &str, by: &str, plain: usize, start: usize) {
    let other = format!("{name}_plain");
    let renames = BTreeMap::from([
        (name.to_owned(), other.clone()),
        (by.to_owned(), name.to_owned()),
    ]);
    for f in &mut out.funcs[start..] {
        rename_func_refs_map(&mut f.body, &renames);
        if f.name == by {
            name.clone_into(&mut f.name);
        }
    }
    out.lib_funcs.insert(other.clone());
    out.funcs[plain].name = other;
}

/// The type information of `f`, whose body may wait for its inference.
fn body_info<'a>(prog: &Program, m: &LowerModule<'a>, f: &LibFn) -> R<Cow<'a, TypeInfo>> {
    let Some(env) = m.env else {
        return Ok(Cow::Borrowed(m.info));
    };
    let (body, clauses) = match f {
        LibFn::Fun(n, cls) if env.borrow().is_pending(n) => (LibBody::Fun(n), cls),
        LibFn::Default(class, cb, method, cls) => (LibBody::Default(class, cb, method), cls),
        LibFn::Method(i, ib, method, cls) => (LibBody::Method(*i, ib, method), cls),
        LibFn::Version(f, _) => return body_info(prog, m, f),
        _ => return Ok(Cow::Borrowed(m.info)),
    };
    let info = env.borrow_mut().infer_body(prog, body, clauses);
    info.map(Cow::Owned).map_err(|e| m.error(&e))
}

fn lower_library_function(prog: &Program, m: &LowerModule, out: &mut Out, f: &LibFn) -> R<()> {
    let info = body_info(prog, m, f)?;
    let LibFn::Version(of, i) = f else {
        return m.lower(prog, out, &info, |lw| lw.lower_library_function(f));
    };
    let of_instance = |i: &usize, n: usize| {
        let names = (0..n).map(|i| format!("_ctx{i}")).collect();
        (prog.versions.instances.get(i), names)
    };
    let (versions, params): (_, Vec<String>) = match &**of {
        LibFn::Fun(n, _) => {
            let sym = m.lower(prog, out, &info, |lw| Ok(lw.top_sym(n)))?;
            let params = info.binding_dicts.get(n).cloned().unwrap_or_default();
            (prog.versions.functions.get(&sym), params)
        }
        LibFn::Method(i, ..) | LibFn::Dictionary(i) => {
            of_instance(i, prog.instances[*i].context.len())
        }
        _ => return Err("internal: a version of another function".to_owned()),
    };
    let version = versions
        .and_then(|v| v.get(*i))
        .ok_or("internal: no such version")?;
    let own: BTreeMap<String, Dict> = std::iter::zip(params, &version.dicts)
        .filter_map(|(p, d)| Some((p, d.clone()?)))
        .collect();
    let info = info.with_dicts(prog, &own);
    m.lower(prog, out, &info, |lw| {
        lw.version = Some((*i, own));
        lw.lower_library_function(of)
    })
}

/// The numbers of the versions of the function `name` that have no function in its place.
fn versions_to_make(versions: Option<&Vec<Version>>, name: &str) -> Vec<usize> {
    let versions = versions.into_iter().flatten().enumerate();
    versions
        .filter(|(_, v)| !v.by.contains_key(name))
        .map(|(i, _)| i)
        .collect()
}

fn is_state_token_ty(ty: &Ty) -> bool {
    matches!(
        ty.spine().0,
        Ty::Con(c) if c == "State#" || c == "GHC.Exts.State#" || c == "GHC.Prim.State#"
    )
}

/// Whether the values of `ty` are never thunks. The name of such a type ends with `#`.
pub(crate) fn is_unlifted_ty(ty: &Ty) -> bool {
    match ty.spine().0 {
        Ty::Con(c) => c.ends_with('#') || c.starts_with("_UTuple") || c.starts_with("_USum"),
        _ => false,
    }
}

/// What the right-hand side of a local pattern binding is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rhs {
    Lifted,
    Unlifted,
    /// See [`is_lazy_single`].
    LazySingle,
}

/// Whether `ty` is an unboxed tuple with one field besides the state token, and that field can
/// be a thunk. Its value is the field itself, so the value must not be forced (ADR 0292).
fn is_lazy_single(ty: &Ty) -> bool {
    single_field(ty).is_some_and(|one| !is_unlifted_ty(one) || is_lazy_single(one))
}

/// Whether the field of the [`is_lazy_single`] `ty` is a tuple of the same kind.
fn is_nested_single(ty: &Ty) -> bool {
    single_field(ty).is_some_and(is_lazy_single)
}

/// The field of an unboxed tuple with one field besides the state token.
fn single_field(ty: &Ty) -> Option<&Ty> {
    let (head, args) = ty.spine();
    if !matches!(head, Ty::Con(c) if c.starts_with("_UTuple")) {
        return None;
    }
    let mut fields = args.into_iter().filter(|t| !is_state_token_ty(t));
    let one = fields.next()?;
    fields.next().is_none().then_some(one)
}

/// Lowers all modules of a program into one module.
pub fn lower_program(prog: &Program, mods: &[LowerModule]) -> R<FrontendCoreModule> {
    lower_program_with_exports(prog, mods, &[], false)
}

/// Lowers all modules of a program into one module, restricting `is_pub` to `exports`
/// when `exports` is non-empty and generating eta-expanded wrappers for point-free exports.
/// `keep_all_instances` keeps the dictionary of every instance (ADR 0240).
pub fn lower_program_with_exports(
    prog: &Program,
    mods: &[LowerModule],
    exports: &[String],
    keep_all_instances: bool,
) -> R<FrontendCoreModule> {
    Ok(lower_program_with_ffi(prog, mods, exports, keep_all_instances, true)?.0)
}

/// [`lower_program_with_exports`] with the C side of the `foreign` declarations (ADR 0184).
/// `for_host` makes the public functions take and give a `ByteString` as its bytes, for a
/// caller that is not a frontend (ADR 0198).
pub fn lower_program_with_ffi(
    prog: &Program,
    mods: &[LowerModule],
    exports: &[String],
    keep_all_instances: bool,
    for_host: bool,
) -> R<(FrontendCoreModule, Option<crate::ffi::HaskellFfi>)> {
    let (core, ffi, _) = lower_used_program(prog, mods, exports, keep_all_instances, for_host)?;
    Ok((core, ffi))
}

/// [`lower_program_with_ffi`], and the names of the functions of the modules with an
/// environment that were lowered.
pub(crate) fn lower_used_program(
    prog: &Program,
    mods: &[LowerModule],
    exports: &[String],
    keep_all_instances: bool,
    for_host: bool,
) -> R<(
    FrontendCoreModule,
    Option<crate::ffi::HaskellFfi>,
    Vec<String>,
)> {
    let mut out = Out {
        exact_names: Fresh::with_prefix("_int"),
        ..Out::default()
    };
    register_ctors(prog, &mut out.ctors);
    // What a call needs to know about the function that it calls.
    for m in mods.iter().filter(|m| m.env.is_some()) {
        m.lower(prog, &mut out, m.info, |lw| {
            lw.note_strictness(&top_bindings(m.root));
            Ok(())
        })?;
    }
    for m in mods.iter().filter(|m| m.env.is_none()) {
        m.lower(prog, &mut out, m.info, |lw| lw.lower_decls(m.is_entry))?;
        let functions = m.lower(prog, &mut out, m.info, |lw| lw.waiting_functions(m.root))?;
        for (_, f) in functions {
            if matches!(f, LibFn::Version(..)) {
                lower_library_function(prog, m, &mut out, &f)?;
            }
        }
    }
    // An export can name a function of any module.
    let exported = exports.iter().flat_map(|exp| {
        let symbols = prog
            .ifaces
            .values()
            .filter_map(|iface| match &iface.values.get(exp)?.kind {
                ValKind::Fn { sym, .. } => Some(sym.clone()),
                _ => None,
            });
        std::iter::once(exp.clone()).chain(symbols)
    });
    let dictionaries = prog
        .instances
        .iter()
        .filter(|_| keep_all_instances)
        .map(|i| i.sym.clone());
    // The wrappers of the exports call them, and no body does.
    let conversions = host::conversion_syms()
        .into_iter()
        .filter(|_| for_host && !exports.is_empty());
    let named = exported.chain(dictionaries).chain(conversions);
    let lowered = lower_used(prog, mods, &mut out, named)?;
    for f in &mut out.funcs {
        if out.forced_inline.contains(&f.name) && f.inline_hint != InlineHint::Never {
            f.inline_hint = InlineHint::Always;
        }
    }
    out.funcs.extend(runtime_funcs());
    for e in HOST_IO.iter().filter(|e| out.host_io.contains(e.helper)) {
        let mut params: Vec<String> = (0..e.params.len()).map(|i| format!("a{i}")).collect();
        let args = params.iter().map(|a| force(var(a))).collect();
        params.push("w".to_owned());
        let body = host_call(None, e.op, args);
        out.funcs.push(simple_fn(e.helper, false, params, body));
    }
    let ctors = std::mem::take(&mut out.ctors);
    let mut core = make_module("haskell", ctors, std::mem::take(&mut out.funcs));
    core.host_effects.clear();
    let entry_name = mods.iter().find(|m| m.is_entry).map(|m| m.name);
    // The modules whose exports a caller can use: those that it passed, and the entry, which is
    // a library module when that is what the caller compiles.
    let caller_modules: BTreeSet<&str> = mods
        .iter()
        .filter(|m| m.is_entry || !m.is_lib)
        .map(|m| m.name)
        .collect();
    foreign::hide_export_bindings(&mut core, &out);
    let renames = apply_exports(
        &mut core,
        prog,
        entry_name,
        &caller_modules,
        exports,
        for_host,
    )?;
    foreign::add_exports(&mut core, &mut out);
    let mut ffi = None;
    if !out.host_io.is_empty() || !out.foreign.is_empty() {
        let reachable = reachable_funcs(&core, &out.user_funcs, !exports.is_empty());
        ffi = std::mem::take(&mut out.foreign).finish(&mut core, &reachable);
        for e in HOST_IO.iter().filter(|e| out.host_io.contains(e.helper)) {
            // A function that is not reachable keeps a body without the effect, because its
            // callers pass the closure-target validation before the dead-code elimination.
            let body = if reachable.contains(e.helper) {
                body_without_host(e.op, &reachable, !exports.is_empty())
            } else {
                Some(E::IntLit(RC_UNSUPPORTED))
            };
            match body {
                None => core.host_effects.push(rt_host_effect(e.op, e.params)),
                Some(body) => {
                    if let Some(f) = core.funcs.iter_mut().find(|f| f.name == e.helper) {
                        f.body = body;
                    }
                }
            }
        }
    }
    if needs_safepoints(&core.host_effects) {
        core.funcs.push(thread_entry());
        out.user_funcs.insert(THREAD_ENTRY.to_owned());
    } else {
        run_without_holding_turn(&mut core);
    }
    let kept_dictionaries: BTreeSet<&str> = if keep_all_instances {
        prog.instances.iter().map(|i| i.sym.as_str()).collect()
    } else {
        BTreeSet::new()
    };
    drop_unreachable_lib_funcs(
        &mut core,
        &out.lib_funcs,
        !exports.is_empty(),
        &kept_dictionaries,
    );
    let mut candidates = out.caf_candidates;
    for c in &mut candidates {
        if let Some(inner) = renames.get(&c.func) {
            c.func.clone_from(inner);
        }
    }
    let mut roots = Vec::new();
    if exports.is_empty() && core.funcs.iter().any(|f| f.name == "mimoid_entry") {
        roots.push("mimoid_entry".to_owned());
        roots.extend(out.user_funcs);
    } else {
        roots.extend(
            core.funcs
                .iter()
                .filter(|f| f.is_pub)
                .map(|f| f.name.clone()),
        );
    }
    roots.extend(kept_dictionaries.iter().map(|&name| name.to_owned()));
    declare_cafs(&mut core, candidates, roots)?;
    Ok((core, ffi, lowered))
}

/// Drops the base library functions that no root reaches (ADR 0178). The roots are
/// `mimoid_entry`, the public functions when `exports` were given, and every function
/// outside `lib_funcs`. Library builds without `mimoid_entry` and exports keep everything.
fn drop_unreachable_lib_funcs(
    core: &mut FrontendCoreModule,
    lib_funcs: &BTreeSet<String>,
    has_exports: bool,
    kept_dictionaries: &BTreeSet<&str>,
) {
    let has_entry = core.funcs.iter().any(|f| f.name == "mimoid_entry");
    if !has_entry && !has_exports {
        return;
    }
    let by_name: BTreeMap<&str, &FrontendFunc> =
        core.funcs.iter().map(|f| (f.name.as_str(), f)).collect();
    let mut stack: Vec<&str> = core
        .funcs
        .iter()
        .filter(|f| {
            f.name == "mimoid_entry"
                || (has_exports && f.is_pub)
                || !lib_funcs.contains(&f.name)
                || kept_dictionaries.contains(f.name.as_str())
        })
        .map(|f| f.name.as_str())
        .collect();
    let mut reached: BTreeSet<String> = BTreeSet::new();
    while let Some(name) = stack.pop() {
        if !reached.insert(name.to_owned()) {
            continue;
        }
        if let Some(f) = by_name.get(name) {
            let mut refs = BTreeSet::new();
            collect_expr_refs(&f.body, &mut refs);
            for r in refs {
                if !reached.contains(&r)
                    && let Some((key, _)) = by_name.get_key_value(r.as_str())
                {
                    stack.push(key);
                }
            }
        }
    }
    core.funcs
        .retain(|f| !lib_funcs.contains(&f.name) || reached.contains(&f.name));
}

/// Declares the `candidates` that a function in `roots` can reach as values that are
/// evaluated once (ADR 0220).
fn declare_cafs(
    core: &mut FrontendCoreModule,
    candidates: Vec<CafCandidate>,
    roots: Vec<String>,
) -> R<()> {
    let reachable = reachable_from(core, roots);
    let mut index: BTreeMap<String, usize> = core
        .funcs
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.clone(), i))
        .collect();
    let mut declared = BTreeSet::new();
    for CafCandidate { func, source_name } in candidates {
        let Some(&i) = index.get(&func) else {
            continue;
        };
        let f = &core.funcs[i];
        if !f.params.is_empty()
            || !reachable.contains(&func)
            || needs_no_work(&f.body)
            || !declared.insert(func.clone())
        {
            continue;
        }
        if core.caf_body_has_effects(f)? {
            // Haskell runs the effects of `unsafePerformIO` once, and the declaration only
            // allows them in a function that the body calls.
            let hidden = derived_symbol(&func, "effects");
            let call = app(hidden.clone(), Vec::new());
            let body = std::mem::replace(&mut core.funcs[i].body, call);
            index.insert(hidden.clone(), core.funcs.len());
            core.funcs.push(simple_fn(hidden, false, Vec::new(), body));
        }
        let origin = OriginId(u32::try_from(core.origins.len()).map_err(|e| e.to_string())?);
        core.origins.push(RuntimeOrigin {
            cyclic_message: format!("mimoid: {source_name} depends on its own value\n"),
        });
        core.cafs.push(CafDecl {
            func,
            origin: Some(origin),
        });
    }
    Ok(())
}

/// Whether `body` is a value that takes no memory of its own, so that keeping it gains
/// nothing.
fn needs_no_work(body: &E) -> bool {
    match body {
        E::IntLit(_) | E::BoolLit(_) | E::FloatLit(_) | E::StrLit(_) | E::UnitLit => true,
        E::MakeCon { fields, .. } => fields.is_empty(),
        E::Closure { captures, .. } => captures.is_empty(),
        _ => false,
    }
}

fn type_arity_and_ret(ty: &Ty) -> (usize, &Ty) {
    let mut cur = ty;
    let mut arity = 0usize;
    while let Ty::App(f, res) = cur
        && let Ty::App(arr, _) = f.as_ref()
        && matches!(arr.as_ref(), Ty::Con(c) if c == "->" || c == "Prelude.->")
    {
        arity += 1;
        cur = res;
    }
    (arity, cur)
}

/// The types of the arguments of a function.
fn arg_types(ty: &Ty) -> Vec<&Ty> {
    let mut cur = ty;
    let mut out = Vec::new();
    while let Ty::App(f, res) = cur
        && let Ty::App(arr, arg) = f.as_ref()
        && matches!(arr.as_ref(), Ty::Con(c) if c == "->" || c == "Prelude.->")
    {
        out.push(arg.as_ref());
        cur = res;
    }
    out
}

fn host_return(host: &mut host::HostConversions, res: E, ret_ty: &Ty) -> E {
    host.result(res.clone(), ret_ty)
        .unwrap_or_else(|| force_return(res, ret_ty))
}

fn force_return(res: E, ret_ty: &Ty) -> E {
    let (head, args) = ret_ty.spine();
    if let Ty::Con(c) = head
        && c.starts_with('(')
        && c.ends_with(')')
        && c.contains(',')
        && args.len() >= 2
    {
        let k = args.len();
        let (tag, name) = tuple_ctor(k);
        let fs: Vec<String> = (0..k).map(|i| format!("_rf{i}")).collect();
        let forced_names: Vec<String> = (0..k).map(|i| format!("_rfv{i}")).collect();
        let forced_vars: Vec<E> = forced_names.iter().map(var).collect();
        let mut body = make_con(tag, name.clone(), forced_vars);
        for (f, fv) in fs.iter().zip(forced_names.iter()).rev() {
            body = let_in(fv, force(var(f)), body);
        }
        return case_expr(force(res), vec![alt(tag, &name, fs, body)], None);
    }
    force(res)
}

/// Adds the functions that a caller uses. Returns the new names of the functions whose names
/// they take.
fn apply_exports(
    core: &mut FrontendCoreModule,
    prog: &Program,
    entry_name: Option<&str>,
    caller_modules: &BTreeSet<&str>,
    exports: &[String],
    for_host: bool,
) -> R<BTreeMap<String, String>> {
    let find_scheme_by_sym = |sym_name: &str| -> Option<&Scheme> {
        prog.ifaces.values().find_map(|iface| {
            iface.values.values().find_map(|vi| match &vi.kind {
                ValKind::Fn { sym, .. } if sym == sym_name => Some(&vi.scheme),
                _ => None,
            })
        })
    };

    // Dictionaries that an exported function takes before its arguments (ADR 0166). Without
    // an export list every library function gets a wrapper too, but callers only use the
    // exports of `caller_modules`.
    let dict_count = |sym_name: &str| -> usize {
        prog.ifaces
            .iter()
            .filter(|(m, _)| !exports.is_empty() || caller_modules.contains(m.as_str()))
            .find_map(|(_, iface)| {
                iface.values.values().find_map(|vi| match &vi.kind {
                    ValKind::Fn { sym, .. } if sym == sym_name => Some(vi.scheme.preds.len()),
                    _ => None,
                })
            })
            .unwrap_or(0)
    };

    let resolved: Vec<(String, String, Option<&Scheme>)> = if exports.is_empty() {
        if core.funcs.iter().any(|f| f.name == "mimoid_entry") {
            return Ok(BTreeMap::new());
        }
        core.funcs
            .iter()
            .filter(|f| f.is_pub && f.name != "main" && f.name != "mimoid_entry")
            .map(|f| {
                let sym = f.name.clone();
                let scheme = find_scheme_by_sym(&sym);
                (sym.clone(), sym, scheme)
            })
            .collect()
    } else {
        let mut out = Vec::with_capacity(exports.len());
        for exp in exports {
            if core.funcs.iter().any(|f| f.name == *exp) {
                let scheme = find_scheme_by_sym(exp);
                out.push((exp.clone(), exp.clone(), scheme));
                continue;
            }
            let entry_match = entry_name
                .and_then(|en| prog.ifaces.get(en))
                .and_then(|iface| iface.values.get(exp))
                .and_then(|vi| match &vi.kind {
                    ValKind::Fn { sym, .. } => Some((sym.clone(), &vi.scheme)),
                    _ => None,
                });
            if let Some((sym, scheme)) = entry_match {
                out.push((exp.clone(), sym, Some(scheme)));
                continue;
            }
            let mut matches: BTreeMap<String, &Scheme> = BTreeMap::new();
            for iface in prog.ifaces.values() {
                if let Some(vi) = iface.values.get(exp)
                    && let ValKind::Fn { sym, .. } = &vi.kind
                {
                    matches.entry(sym.clone()).or_insert(&vi.scheme);
                }
            }
            match matches.len() {
                1 => {
                    let (sym, scheme) = matches.into_iter().next().unwrap();
                    out.push((exp.clone(), sym, Some(scheme)));
                }
                0 => return Err(format!("exported symbol '{exp}' not found")),
                _ => {
                    let candidates: Vec<&str> = matches.keys().map(String::as_str).collect();
                    return Err(format!(
                        "ambiguous exported symbol '{exp}': {}",
                        candidates.join(", ")
                    ));
                }
            }
        }
        out
    };

    let mut renames: BTreeMap<String, String> = BTreeMap::new();
    let mut wrappers = Vec::with_capacity(resolved.len());
    let mut host = host::HostConversions::new(core, for_host);

    for (exp, internal_sym, scheme) in resolved {
        let idx = core
            .funcs
            .iter()
            .position(|f| f.name == internal_sym)
            .ok_or_else(|| format!("exported symbol '{exp}' not found"))?;
        let orig_arity = core.funcs[idx].params.len();
        let n_dicts = dict_count(&internal_sym);

        let callee_sym = if internal_sym == exp {
            let inner_name = derived_symbol(&exp, "inner");
            core.funcs[idx].name = inner_name.clone();
            core.funcs[idx].is_pub = false;
            renames.insert(exp.clone(), inner_name.clone());
            inner_name
        } else {
            internal_sym
        };

        if let Some(scheme) = scheme {
            // A frontend reads the declared type.
            let known = for_host.then(|| host::known_type(prog, scheme));
            let ty = known.as_ref().unwrap_or(&scheme.ty);
            let (type_arity, ret_ty) = type_arity_and_ret(ty);
            let type_arity = n_dicts + type_arity;
            let mut param_types = vec![FrontendValType::Unknown; n_dicts];
            let arg_tys = arg_types(ty);
            param_types.extend(arg_tys.iter().map(|t| host.param_type(t)));
            if n_dicts > 0 && orig_arity < type_arity {
                // As a call in Haskell: the arguments stay unevaluated, and those that the
                // definition does not name go to the function value one at a time.
                let params: Vec<String> = (0..type_arity).map(|i| format!("_arg{i}")).collect();
                let (values, binds) = host.params(&params, &arg_tys);
                let callee = app(callee_sym, values[..orig_arity].iter().map(var).collect());
                let res = values[orig_arity..]
                    .iter()
                    .fold(callee, |f, p| call_closure(force(f), vec![var(p)]));
                let body = host::bind_all(binds, host_return(&mut host, res, ret_ty));
                let mut wrapper = simple_fn(exp.clone(), true, params, body);
                wrapper.param_types = param_types;
                wrappers.push(wrapper);
            } else if orig_arity < type_arity {
                let params: Vec<String> = (0..type_arity).map(|i| format!("_arg{i}")).collect();
                let (values, binds) = host.params(&params, &arg_tys);
                let first_args: Vec<E> =
                    values[..orig_arity].iter().map(|p| force(var(p))).collect();
                let rest_args: Vec<E> =
                    values[orig_arity..].iter().map(|p| force(var(p))).collect();
                let callee = force(E::App {
                    func: callee_sym,
                    args: first_args,
                    is_tail: false,
                });
                let res = call_closure(callee, rest_args);
                let body = host::bind_all(binds, host_return(&mut host, res, ret_ty));
                let mut wrapper = simple_fn(exp.clone(), true, params, body);
                wrapper.param_types = param_types;
                wrappers.push(wrapper);
            } else {
                let params: Vec<String> = (0..orig_arity).map(|i| format!("_arg{i}")).collect();
                let (values, binds) = host.params(&params, &arg_tys);
                let args: Vec<E> = values.iter().map(var).collect();
                let res = E::App {
                    func: callee_sym,
                    args,
                    is_tail: false,
                };
                let body = host::bind_all(binds, host_return(&mut host, res, ret_ty));
                let mut wrapper = simple_fn(exp.clone(), true, params, body);
                wrapper.param_types = core.funcs[idx].param_types.clone();
                for (slot, pt) in wrapper.param_types.iter_mut().zip(param_types) {
                    if pt != FrontendValType::Unknown {
                        *slot = pt;
                    }
                }
                wrappers.push(wrapper);
            }
        } else {
            let params: Vec<String> = (0..orig_arity).map(|i| format!("_arg{i}")).collect();
            let args: Vec<E> = params.iter().map(var).collect();
            let res = E::App {
                func: callee_sym,
                args,
                is_tail: false,
            };
            let mut wrapper = simple_fn(exp.clone(), true, params, force(res));
            wrapper.param_types = core.funcs[idx].param_types.clone();
            wrappers.push(wrapper);
        }
    }

    if !renames.is_empty() {
        for f in &mut core.funcs {
            rename_func_refs_map(&mut f.body, &renames);
        }
    }
    host.finish(&mut wrappers, &renames);
    core.funcs.extend(wrappers);

    if !exports.is_empty() {
        for f in &mut core.funcs {
            f.is_pub = exports.iter().any(|e| e == &f.name);
        }
    }
    Ok(renames)
}

fn register_ctors(prog: &Program, reg: &mut CtorRegistry) {
    reg.register_fixed(NIL, TAG_NIL, 0);
    reg.register_fixed(CONS, TAG_CONS, 2);
    for n in 2..=15 {
        let (tag, name) = tuple_ctor(n);
        reg.register_fixed(name, tag, n);
    }
    for n in 0..=16 {
        let name = format!("_UTuple{n}");
        reg.register_fixed(name.clone(), ctor_hash(&name), n);
    }
    for k in 2..=6 {
        for i in 0..k {
            let name = format!("_USum{k}_{i}");
            reg.register_fixed(name.clone(), ctor_hash(&name), 1);
        }
    }
    for ((m, c), ci) in &prog.ctors {
        if m == "Prelude" && (c == "True" || c == "False") {
            continue;
        }
        let (tag, n) = ctor_ir(m, c);
        reg.register_fixed(n, tag, ci.slots());
    }
    for (name, ci) in &prog.classes {
        let n = dict_ctor_name(name);
        reg.register_fixed(n.clone(), ctor_hash(&n), ci.supers.len() + ci.methods.len());
    }
}

fn tuple_ctor(n: usize) -> (u32, String) {
    let name = format!("_Tuple{n}");
    let tag = match n {
        2 => 105,
        3 => 106,
        4 => 107,
        _ => ctor_hash(&name),
    };
    (tag, name)
}

/// Functions and constructors of the whole program.
#[derive(Default)]
struct Out {
    funcs: Vec<FrontendFunc>,
    ctors: CtorRegistry,
    /// Names of generated helper functions (partial applications, constructor and
    /// builtin wrappers), so that each is made once.
    made: BTreeSet<String>,
    /// Shared static `Text` literals per module: `(module_sym, text) -> 0-arg fn name`.
    text_lits: BTreeMap<(String, String), String>,
    /// As `text_lits`, for the primitive string literals with a byte above `0x7F`.
    addr_lits: BTreeMap<(String, String), String>,
    counter: usize,
    /// Names for the expressions of `mimoid_lang_common::exact`.
    exact_names: Fresh,
    /// Functions forced inline via `GHC.Exts.inline`.
    forced_inline: BTreeSet<String>,
    /// User-parameter indices (after dictionary params) that are strict (`!` / unlifted).
    strict_params: BTreeMap<String, BTreeSet<usize>>,
    /// Functions whose return type is unlifted (`Int#`, `Word#`, `Word32#`, `State#`, etc.).
    unlifted_ret_funcs: BTreeSet<String>,
    /// The helpers of [`HOST_IO`] that the program refers to.
    host_io: BTreeSet<&'static str>,
    /// The functions of [`Self::unlifted_ret_funcs`] whose result is an [`is_lazy_single`].
    lazy_single_funcs: BTreeSet<String>,
    /// The `foreign` declarations (ADR 0184).
    foreign: foreign::Foreign,
    /// Top-level function names emitted from non-library (user) modules.
    user_funcs: BTreeSet<String>,
    /// Names of every function pushed to `funcs` while lowering a base library module (ADR 0178).
    lib_funcs: BTreeSet<String>,
    /// Functions to evaluate once (ADR 0220). [`declare_cafs`] drops those that take
    /// arguments, need no work or are not used.
    caf_candidates: Vec<CafCandidate>,
}

struct CafCandidate {
    func: String,
    /// The name in the message about a value that depends on itself.
    source_name: String,
}

fn collect_effect_arg_refs(
    arg: &mimoid::frontend_ir::EffectKeyArgExpr<E>,
    out: &mut BTreeSet<String>,
) {
    use mimoid::frontend_ir::EffectKeyArgExpr;
    match arg {
        EffectKeyArgExpr::Type { args, .. } | EffectKeyArgExpr::Tuple(args) => {
            for child in args {
                collect_effect_arg_refs(child, out);
            }
        }
        EffectKeyArgExpr::FromValue { value, .. } | EffectKeyArgExpr::RuntimeWitness(value) => {
            collect_expr_refs(value, out);
        }
        EffectKeyArgExpr::Literal(_) | EffectKeyArgExpr::EvidenceParam(_) => {}
    }
}

fn collect_expr_refs(expr: &E, out: &mut BTreeSet<String>) {
    match expr {
        E::App { func, args, .. } => {
            out.insert(func.clone());
            for a in args {
                collect_expr_refs(a, out);
            }
        }
        E::Closure { func, captures } => {
            out.insert(func.clone());
            for c in captures {
                collect_expr_refs(c, out);
            }
        }
        E::Let { value, body, .. } | E::LetThunk { value, body, .. } => {
            collect_expr_refs(value, out);
            collect_expr_refs(body, out);
        }
        E::LetRec { bindings, body } => {
            for b in bindings {
                collect_expr_refs(&b.value, out);
            }
            collect_expr_refs(body, out);
        }
        E::Force(e) | E::Resume(e) | E::Throw(e) | E::Assume { body: e, .. } => {
            collect_expr_refs(e, out);
        }
        E::Join { body, cont, .. } => {
            collect_expr_refs(body, out);
            collect_expr_refs(cont, out);
        }
        E::Jump { args, .. } | E::Prim { args, .. } | E::BuiltinCall { args, .. } => {
            for a in args {
                collect_expr_refs(a, out);
            }
        }
        E::MakeCon { fields, .. } => {
            for f in fields {
                collect_expr_refs(f, out);
            }
        }
        E::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_expr_refs(scrutinee, out);
            for a in alts {
                collect_expr_refs(&a.body, out);
            }
            if let Some(d) = default {
                collect_expr_refs(d, out);
            }
        }
        E::If {
            cond,
            then_br,
            else_br,
        } => {
            collect_expr_refs(cond, out);
            collect_expr_refs(then_br, out);
            collect_expr_refs(else_br, out);
        }
        E::CallClosure { closure, args, .. } => {
            collect_expr_refs(closure, out);
            for a in args {
                collect_expr_refs(a, out);
            }
        }
        E::HostCall { args, .. } => {
            for a in args {
                collect_expr_refs(a, out);
            }
        }
        E::Perform {
            args, effect_key, ..
        } => {
            for a in args {
                collect_expr_refs(a, out);
            }
            if let Some(key) = effect_key {
                for arg in &key.args {
                    collect_effect_arg_refs(arg, out);
                }
            }
        }
        E::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_expr_refs(body, out);
            for h in handlers {
                if let Some(mimoid::frontend_ir::EffectKeyMatchExpr::Exact(key)) = &h.effect_match {
                    for arg in &key.args {
                        collect_effect_arg_refs(arg, out);
                    }
                }
                collect_expr_refs(&h.body, out);
            }
            if let Some((_, r)) = ret {
                collect_expr_refs(r, out);
            }
        }
        E::While { cond, body } => {
            collect_expr_refs(cond, out);
            collect_expr_refs(body, out);
        }
        E::TryCatch { body, handler, .. } => {
            collect_expr_refs(body, out);
            collect_expr_refs(handler, out);
        }
        E::RecordMake { fields } => {
            for (_, v) in fields {
                collect_expr_refs(v, out);
            }
        }
        E::RecordGet { record, .. } => collect_expr_refs(record, out),
        E::RecordSet { record, value, .. } => {
            collect_expr_refs(record, out);
            collect_expr_refs(value, out);
        }
        E::Var(name) => {
            out.insert(name.clone());
        }
        E::IntLit(_)
        | E::BoolLit(_)
        | E::StrLit(_)
        | E::HostOpaqueLit { .. }
        | E::BigIntLit { .. }
        | E::FloatLit(_)
        | E::UnitLit
        | E::Erased => {}
        E::MakeEffectWitness { arg } => collect_effect_arg_refs(arg, out),
    }
}

fn reachable_funcs(
    core: &FrontendCoreModule,
    user_funcs: &BTreeSet<String>,
    has_exports: bool,
) -> BTreeSet<String> {
    let mut stack: Vec<String> = Vec::new();
    if has_exports {
        for f in &core.funcs {
            if f.is_pub {
                stack.push(f.name.clone());
            }
        }
    } else if core.funcs.iter().any(|f| f.name == "mimoid_entry") {
        stack.push("mimoid_entry".to_owned());
        for name in user_funcs {
            stack.push(name.clone());
        }
    } else {
        for name in user_funcs {
            stack.push(name.clone());
        }
    }
    reachable_from(core, stack)
}

/// The functions `stack` and those that they refer to, directly or not.
fn reachable_from(core: &FrontendCoreModule, mut stack: Vec<String>) -> BTreeSet<String> {
    let by_name: BTreeMap<&str, &FrontendFunc> =
        core.funcs.iter().map(|f| (f.name.as_str(), f)).collect();
    let mut visited = BTreeSet::new();
    while let Some(name) = stack.pop() {
        if !visited.insert(name.clone()) {
            continue;
        }
        if let Some(f) = by_name.get(name.as_str()) {
            let mut refs = BTreeSet::new();
            collect_expr_refs(&f.body, &mut refs);
            for r in refs {
                if !visited.contains(&r) {
                    stack.push(r);
                }
            }
        }
    }
    visited
}

// ---------------------------------------------------------------------------
// Expression helpers
// ---------------------------------------------------------------------------

/// A constructor application emitted directly as `MakeCon`.
fn con(tag: u32, name: impl Into<String>, fields: Vec<E>) -> E {
    make_con(tag, name, fields)
}

fn force(e: E) -> E {
    match e {
        E::Force(_)
        | E::IntLit(_)
        | E::BigIntLit { .. }
        | E::BoolLit(_)
        | E::FloatLit(_)
        | E::StrLit(_)
        | E::UnitLit
        | E::MakeCon { .. }
        | E::Closure { .. } => e,
        other => E::Force(Box::new(other)),
    }
}

fn is_atomic(e: &E) -> bool {
    match e {
        E::Var(_)
        | E::IntLit(_)
        | E::BigIntLit { .. }
        | E::BoolLit(_)
        | E::FloatLit(_)
        | E::StrLit(_)
        | E::UnitLit => true,
        E::Closure { captures, .. } => captures.iter().all(is_atomic),
        E::MakeCon { fields, .. } => fields.iter().all(is_atomic),
        _ => false,
    }
}

fn is_unlifted_con_expr(e: &E) -> bool {
    match e {
        E::MakeCon { ctor_name, .. } => {
            ctor_name.starts_with("_UTuple") || ctor_name.starts_with("_USum")
        }
        E::Let { body, .. } | E::LetThunk { body, .. } | E::LetRec { body, .. } => {
            is_unlifted_con_expr(body)
        }
        E::Force(inner) => is_unlifted_con_expr(inner),
        E::If {
            then_br, else_br, ..
        } => is_unlifted_con_expr(then_br) && is_unlifted_con_expr(else_br),
        E::Case { alts, default, .. } => {
            !alts.is_empty()
                && alts.iter().all(|a| is_unlifted_con_expr(&a.body))
                && default
                    .as_deref()
                    .is_none_or(|d| matches!(d, E::Throw(_)) || is_unlifted_con_expr(d))
        }
        _ => false,
    }
}

struct Bind {
    name: String,
    value: E,
    strict: bool,
    pure: bool,
}

fn is_pure_scalar_primop(op: PrimOp) -> bool {
    matches!(
        op,
        PrimOp::Add
            | PrimOp::Sub
            | PrimOp::Mul
            | PrimOp::Neg
            | PrimOp::Eq
            | PrimOp::Ne
            | PrimOp::Lt
            | PrimOp::Le
            | PrimOp::Gt
            | PrimOp::Ge
            | PrimOp::BitAnd
            | PrimOp::BitOr
            | PrimOp::BitXor
            | PrimOp::BitNot
            | PrimOp::Shl
            | PrimOp::AShr
            | PrimOp::LShr
            | PrimOp::ULt
            | PrimOp::ULe
            | PrimOp::UGt
            | PrimOp::UGe
            | PrimOp::FAdd
            | PrimOp::FSub
            | PrimOp::FMul
            | PrimOp::FDiv
            | PrimOp::FNeg
            | PrimOp::FSqrt
            | PrimOp::FAbs
            | PrimOp::FEq
            | PrimOp::FNe
            | PrimOp::FLt
            | PrimOp::FLe
            | PrimOp::FGt
            | PrimOp::FGe
            | PrimOp::IntToFloat
            | PrimOp::FloatToInt
            | PrimOp::FRound32
    )
}

fn strip_pap_suffix(sym: &str) -> &str {
    if let Some((prefix, suffix)) = sym.rsplit_once("__1pap")
        && !suffix.is_empty()
        && suffix.bytes().all(|b| b.is_ascii_digit())
    {
        prefix
    } else {
        sym
    }
}

fn extract_inline_target(e: &E) -> Option<String> {
    match e {
        E::Closure { func, .. } | E::App { func, .. } => Some(strip_pap_suffix(func).to_owned()),
        E::Force(inner) => extract_inline_target(inner),
        E::Let { body, .. } | E::LetThunk { body, .. } | E::LetRec { body, .. } => {
            extract_inline_target(body)
        }
        _ => None,
    }
}

/// Wraps `body` in the bindings of `binds`, the first outermost.
fn wrap(binds: Vec<Bind>, body: E) -> E {
    binds.into_iter().rev().fold(body, |b, bind| {
        if bind.strict {
            if bind.pure {
                E::Let {
                    name: bind.name,
                    value: Box::new(bind.value),
                    body: Box::new(b),
                    purity: None,
                }
            } else {
                let_strict(bind.name, bind.value, b)
            }
        } else {
            E::LetThunk {
                name: bind.name,
                cycle_mode: CycleMode::Blackhole,
                value: Box::new(bind.value),
                body: Box::new(b),
            }
        }
    })
}

fn alt(tag: u32, ctor_name: &str, bindings: Vec<String>, body: E) -> FrontendAlt {
    FrontendAlt {
        tag,
        ctor_name: ctor_name.to_owned(),
        bindings,
        body,
    }
}

fn nil() -> E {
    make_con(TAG_NIL, NIL, Vec::new())
}

fn cons(h: E, t: E) -> E {
    con(TAG_CONS, CONS, vec![h, t])
}

/// The code points of a compiler-made message.
fn code_points(s: &str) -> Vec<u32> {
    s.chars().map(u32::from).collect()
}

/// Code points as a list of characters, built at compile time. Only the outer cell needs
/// the `con` wrapper: the inner cells are fields, never the result of an alternative.
fn str_list(s: &[u32]) -> E {
    let ch = |c: u32| int(i64::from(c));
    match s.split_first() {
        None => nil(),
        Some((&first, rest)) => {
            let tail = rest
                .iter()
                .rev()
                .fold(nil(), |acc, &c| make_con(TAG_CONS, CONS, vec![ch(c), acc]));
            cons(ch(first), tail)
        }
    }
}

/// The characters of a string that are written as nested `Cons` at most (ADR 0219).
const INLINE_STRING_CHARS: usize = 2048;
/// The elements in one chunk of a list expression (ADR 0219).
const LIST_CHUNK: usize = 128;
/// The base library module that unpacks the strings of more than `INLINE_STRING_CHARS`.
pub(crate) const LITERAL_MODULE: &str = "Mimoid.Literal";

/// Whether a string literal below `n` has more than `INLINE_STRING_CHARS` characters. A
/// primitive one (`"…"#`) does not count: it is a constant whatever its length is.
pub(crate) fn has_long_string(n: &CstNode) -> bool {
    if n.kind != "StrLit" {
        return n.children.iter().any(has_long_string);
    }
    let raw = text(n);
    raw.len() > INLINE_STRING_CHARS
        && !raw.trim_end().ends_with('#')
        && str_lit_text(n).is_ok_and(|s| s.len() > INLINE_STRING_CHARS)
}

/// The bytes that `unpackLitWide` reads: seven bits of the number of a character in each of
/// three, the highest first. Each byte is ASCII, so surrogates fit into the constant.
fn wide_text(s: &[u32]) -> String {
    s.iter()
        .flat_map(|&c| [c >> 14, c >> 7, c])
        .map(|bits| char::from((bits & 0x7F) as u8))
        .collect()
}

/// The kinds of the failures of a program (ADR 0190).
#[derive(Clone, Copy, Debug)]
enum Failure {
    ErrorCall,
    PatternMatch,
    RecSel,
    RecCon,
    NoMethod,
    UserError,
    DivideByZero,
    Overflow,
    Underflow,
    RatioZeroDenominator,
}

impl Failure {
    /// The function or the value of `GHC.Internal.Exception` that makes the thrown value.
    fn function(self) -> &'static str {
        match self {
            Failure::ErrorCall => "errorCallFailure",
            Failure::PatternMatch => "patternMatchFailure",
            Failure::RecSel => "recSelFailure",
            Failure::RecCon => "recConFailure",
            Failure::NoMethod => "noMethodFailure",
            Failure::UserError => "userErrorFailure",
            Failure::DivideByZero => "divideByZeroFailure",
            Failure::Overflow => "overflowFailure",
            Failure::Underflow => "underflowFailure",
            Failure::RatioZeroDenominator => "ratioZeroDenominatorFailure",
        }
    }

    /// `E::Throw` of the exception with the message `args`. The failure stays a `Throw`,
    /// because `is_unlifted_con_expr` looks for it.
    fn throw(self, args: Vec<E>) -> E {
        throw_expr(force(app(exception_sym(self.function()), args)))
    }
}

/// The symbol of the top-level `name` of `GHC.Internal.Exception`.
fn exception_sym(name: &str) -> String {
    format!("{}__{name}", clean_hs_sym(EXCEPTION_MODULE))
}

/// The failure `kind` of the program, with the message `msg`.
fn hs_failure(kind: Failure, msg: &str) -> E {
    kind.throw(vec![match kind {
        Failure::ErrorCall | Failure::UserError => str_list(&code_points(msg)),
        _ => str_lit(msg),
    }])
}

/// The failure of a match, with the message of GHC without the place in the source.
fn match_failure(msg: impl fmt::Display) -> E {
    hs_failure(Failure::PatternMatch, &format!("{msg}\n"))
}

/// The failure of the match of `pattern` in a binding or in a lazy pattern.
fn pattern_failure(pattern: &str) -> E {
    match_failure(format_args!("Non-exhaustive patterns in {pattern}"))
}

/// The failure of a record construction that leaves out `field`.
fn missing_field(field: &str) -> E {
    hs_failure(
        Failure::RecCon,
        &format!("Missing field in record construction {field}\n"),
    )
}

/// The failure of a match in an `IO` action.
const DO_FAILURE: &str = "Pattern match failure in 'do' block";

/// The pattern `n` as GHC shows it in the message of a failure: without the strictness mark,
/// the laziness mark and the parentheses around the whole.
fn pattern_text(n: &CstNode) -> String {
    fn tokens(n: &CstNode, out: &mut Vec<String>) {
        if n.children.is_empty() {
            out.extend(n.text.split_whitespace().map(str::to_owned));
        }
        for c in &n.children {
            tokens(c, out);
        }
    }
    let mut all = Vec::new();
    tokens(n, &mut all);
    let mut ts = &all[..];
    loop {
        ts = match ts {
            [mark, rest @ ..] if mark == "!" || mark == "~" => rest,
            [open, inner @ .., close] if open == "(" && close == ")" => {
                let mut depth = 0;
                let is_pair = inner.iter().all(|t| {
                    depth += i32::from(t == "(") - i32::from(t == ")");
                    depth >= 0
                });
                let is_tuple = {
                    let mut depth = 0;
                    inner.iter().any(|t| {
                        depth += i32::from(t == "(" || t == "[") - i32::from(t == ")" || t == "]");
                        depth == 0 && t == ","
                    })
                };
                if inner.is_empty() || !is_pair || is_tuple {
                    break;
                }
                inner
            }
            _ => break,
        };
    }
    let mut out = String::new();
    for (i, t) in ts.iter().enumerate() {
        let after = i.checked_sub(1).map(|j| ts[j].as_str());
        let is_tight = matches!(after, None | Some("(" | "[" | "!" | "~" | "@"))
            || matches!(t.as_str(), ")" | "]" | "," | "@");
        if !is_tight {
            out.push(' ');
        }
        out.push_str(t);
    }
    out
}

/// The value of a pattern binding.
#[derive(Clone)]
struct PatBinding {
    pat: Pat,
    /// The pattern for the message of the failure.
    text: String,
    value: E,
    kind: Rhs,
}

/// The text of the list that `str_list` makes.
fn literal_text(mut e: &E) -> Option<String> {
    let mut out = String::new();
    loop {
        match e {
            E::MakeCon { tag, fields, .. } if *tag == TAG_NIL && fields.is_empty() => {
                return Some(out);
            }
            E::MakeCon { tag, fields, .. } if *tag == TAG_CONS => {
                let [E::IntLit(c), rest] = fields.as_slice() else {
                    return None;
                };
                out.push(char::from_u32(u32::try_from(*c).ok()?)?);
                e = rest;
            }
            _ => return None,
        }
    }
}

/// The value of an unboxed integer literal, which has the suffix `#` or `##`.
fn parse_unboxed_int_lit(s: &str) -> i64 {
    let s = s.trim_end_matches('#');
    let value = s.strip_prefix('-').map(|s| IntConst::parse(s).negate());
    value
        .unwrap_or_else(|| IntConst::parse(s))
        .fixed(FixedInt::INT)
}

/// The value of an unboxed literal with a fraction, which has the suffix `#` or `##`. GHC
/// keeps the literal as a rational number, so `-0.0##` is not a negative zero.
fn parse_unboxed_float_lit(s: &str) -> R<f64> {
    let lit = FracConst::parse(s.trim_end_matches('#'))?;
    let value = if s.ends_with("##") {
        lit.double()?
    } else {
        f64::from(lit.float()?)
    };
    Ok(if value == 0.0 { 0.0 } else { value })
}

/// The literal as an exact integer.
fn exact_lit(i: &IntConst) -> R<E> {
    let (neg, words) = i.to_exact()?;
    Ok(exact::lit_words(neg, words))
}

/// The error `e` at the start of `node`.
pub(crate) fn located(node: &CstNode, e: &str) -> String {
    let start = &node.span.start;
    format!("{}:{}: {e}", start.line, start.column)
}

/// The boxed numeric literal that is the whole of the term `ae`, in the type `ty`. A fraction
/// counts only where its negation is a constant of its own.
fn direct_num_lit(ae: &CstNode, ty: &LitTy) -> Option<NumLit> {
    let mut terms = ae.children.iter().filter(|c| !c.is_token);
    let se = terms.next().filter(|se| se.kind == "SimpleExpr")?;
    let mut parts = se.children.iter().filter(|c| !c.is_token);
    let lit = parts.next().filter(|lit| lit.kind == "Literal")?;
    if terms.next().is_some() || parts.next().is_some() {
        return None;
    }
    if *ty == LitTy::Rational
        && let Some(f) = lit.child_rule("FloatLit")
    {
        return FracConst::parse(&text(f)).ok().map(NumLit::Frac);
    }
    let raw = text(lit.child_rule("IntLit")?);
    (!raw.ends_with('#')).then(|| NumLit::Int(IntConst::parse(&raw)))
}

/// The value of `0x1.8p1`, rounded once to the nearest number with `precision` bits.
/// `None` is a literal without digits, or an exponent out of the range of `i64`.
fn hex_float(digits: &str, precision: u32, min_exponent: i64) -> Option<f64> {
    let digits = digits.to_ascii_lowercase();
    let (mantissa, exponent) = digits.split_once('p').unwrap_or((&digits, "0"));
    let mut exponent: i64 = exponent.parse().ok()?;
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    exponent = exponent.checked_sub(4 * i64::try_from(fraction.len()).ok()?)?;
    let mut bits: u128 = 0;
    for c in whole.chars().chain(fraction.chars()) {
        let d = u128::from(c.to_digit(16)?);
        if bits >> 120 == 0 {
            bits = bits << 4 | d;
        } else {
            // The lowest bit only says that the rest is not zero.
            bits |= u128::from(d != 0);
            exponent = exponent.checked_add(4)?;
        }
    }
    if bits == 0 {
        return Some(0.0);
    }
    let width = 128 - bits.leading_zeros();
    // The exponent of the last bit that the result keeps.
    let last = exponent
        .checked_add(i64::from(width) - i64::from(precision))?
        .max(min_exponent);
    let drop = last - exponent;
    if drop > 0 {
        let drop = u32::try_from(drop).unwrap_or(u32::MAX);
        let (kept, rest, half) = if drop > 127 {
            (0, 1, 2)
        } else {
            (bits >> drop, bits & ((1 << drop) - 1), 1 << (drop - 1))
        };
        bits = kept + u128::from(rest > half || (rest == half && kept & 1 == 1));
        exponent = last;
    }
    // Every step is exact, until the value is infinite.
    let mut value = bits as f64;
    for _ in 0..exponent.unsigned_abs().min(2200) {
        value *= if exponent < 0 { 0.5 } else { 2.0 };
    }
    Some(value)
}

/// A literal with a fraction or an exponent as it is written, until its type is known (ADR 0188).
/// The value is `digits * 10^exponent`, or `digits * 2^exponent` for hexadecimal digits.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FracConst {
    digits: String,
    hexadecimal: bool,
    exponent: i64,
    negated: bool,
}

impl FracConst {
    fn parse(s: &str) -> R<Self> {
        let text = s.replace('_', "").trim().to_ascii_lowercase();
        let bad = || format!("bad floating literal '{s}'");
        let (hexadecimal, number) = match text.strip_prefix("0x") {
            Some(h) => (true, h),
            None => (false, text.as_str()),
        };
        let (mantissa, exponent) = number
            .split_once(if hexadecimal { 'p' } else { 'e' })
            .unwrap_or((number, "0"));
        let exponent: i64 = match exponent.parse() {
            Ok(e) => e,
            // Beyond every bound, but the places of the fraction still fit.
            Err(_) if !hexadecimal && exponent.starts_with('-') => i64::MIN / 2,
            Err(_) if !hexadecimal => i64::MAX / 2,
            Err(_) => return Err(bad()),
        };
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let places = i64::try_from(fraction.len()).map_err(|_| bad())?;
        Ok(Self {
            digits: format!("{whole}{fraction}"),
            hexadecimal,
            exponent: exponent
                .checked_sub(if hexadecimal { 4 * places } else { places })
                .ok_or_else(bad)?,
            negated: false,
        })
    }

    fn negate(self) -> Self {
        Self {
            negated: !self.negated,
            ..self
        }
    }

    fn written(&self) -> String {
        if self.hexadecimal {
            format!("0x{}p{}", self.digits, self.exponent)
        } else {
            format!("{}e{}", self.digits, self.exponent)
        }
    }

    /// The number, rounded once to binary64.
    fn double(&self) -> R<f64> {
        let v = if self.hexadecimal {
            self.hex_float(53, -1074)?
        } else {
            let bad = |e| format!("bad floating literal '{}': {e}", self.written());
            self.written().parse().map_err(bad)?
        };
        Ok(if self.negated { -v } else { v })
    }

    /// The number, rounded once to binary32.
    fn float(&self) -> R<f32> {
        let v = if self.hexadecimal {
            self.hex_float(24, -149)? as f32
        } else {
            let bad = |e| format!("bad floating literal '{}': {e}", self.written());
            self.written().parse().map_err(bad)?
        };
        Ok(if self.negated { -v } else { v })
    }

    fn hex_float(&self, precision: u32, min_exponent: i64) -> R<f64> {
        hex_float(
            &format!("{}p{}", self.digits, self.exponent),
            precision,
            min_exponent,
        )
        .ok_or_else(|| format!("bad floating literal '{}'", self.written()))
    }

    /// The magnitudes of the reduced numerator and denominator, the lowest word first. An error
    /// when one is beyond the range of the exact integers.
    fn ratio(&self) -> R<(Vec<u64>, Vec<u64>)> {
        self.exact_ratio().ok_or_else(|| {
            format!(
                "bad fractional literal '{}': the numerator and the denominator of a Rational must \
                 be less than 2^{}",
                self.written(),
                64 * MAX_EXACT_INT_WORDS
            )
        })
    }

    /// The number as a constant of type `Rational`.
    fn rational(&self) -> R<E> {
        let (num, den) = self.ratio()?;
        Ok(rational_lit(self.negated, num, den))
    }

    fn exact_ratio(&self) -> Option<(Vec<u64>, Vec<u64>)> {
        let radix = if self.hexadecimal { 16 } else { 10 };
        let digits = self.digits.trim_end_matches('0');
        let zeros = i64::try_from(self.digits.len() - digits.len()).ok()?;
        let mut num = IntConst {
            digits: digits.to_owned(),
            radix,
            negated: false,
        }
        .magnitude()?;
        let mut den = vec![1];
        if num.is_empty() {
            return Some((num, den));
        }
        let step = if self.hexadecimal { 4 } else { 1 };
        let exponent = self.exponent.checked_add(step * zeros)?;
        // The powers of 5 and of 2 that the other side of the fraction gets.
        let mut fives = if self.hexadecimal {
            0
        } else {
            exponent.unsigned_abs()
        };
        let mut twos = exponent.unsigned_abs();
        if exponent < 0 {
            // `num` has no factor 10, so it loses factors of only one kind.
            let mut quotient = num.clone();
            while fives > 0 && div_rem(&mut quotient, 5) == 0 {
                num.clone_from(&quotient);
                fives -= 1;
            }
            let low = num.iter().take_while(|w| **w == 0).count();
            let common = twos.min(64 * low as u64 + u64::from(num[low].trailing_zeros()));
            num.drain(..(common / 64) as usize);
            div_rem(&mut num, 1 << (common % 64));
            twos -= common;
        }
        let side = if exponent < 0 { &mut den } else { &mut num };
        while fives > 0 {
            let n = fives.min(27);
            mul_add(side, 5u64.pow(n as u32), 0)?;
            fives -= n;
        }
        mul_add(side, 1 << (twos % 64), 0)?;
        let words = usize::try_from(twos / 64).ok()?;
        if side.len().checked_add(words)? > MAX_EXACT_INT_WORDS {
            return None;
        }
        side.splice(0..0, std::iter::repeat_n(0, words));
        Some((num, den))
    }
}

/// The constant `num :% den` of type `Rational` (ADR 0188).
fn rational_lit(negated: bool, num: Vec<u64>, den: Vec<u64>) -> E {
    let (tag, name) = ctor_ir("Prelude", ":%");
    let fields = vec![
        exact::lit_words(negated && !num.is_empty(), num),
        exact::lit_words(false, den),
    ];
    con(tag, name, fields)
}

/// The code points of a string literal. A primitive literal (`"…"#`) holds bytes, so its
/// characters stop at `'\xFF'` (ADR 0213).
pub(crate) fn str_lit_text(lit: &CstNode) -> R<Vec<u32>> {
    let raw = text(lit);
    let primitive = raw.trim_end().strip_suffix('#');
    let raw = primitive.unwrap_or(&raw);
    let inner = raw
        .strip_prefix('"')
        .and_then(|x| x.strip_suffix('"'))
        .unwrap_or("");
    let decoded = unescape_haskell_string(inner)?;
    if primitive.is_some() && decoded.iter().any(|&c| c > 0xFF) {
        return Err("primitive string literal must contain only characters <= '\\xFF'".to_owned());
    }
    Ok(decoded)
}

/// The code points as Rust text, with each surrogate replaced by `U+FFFD`, as
/// `Data.Text.pack` does.
fn scalar_text(s: &[u32]) -> String {
    s.iter()
        .map(|&c| char::from_u32(c).unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

fn extract_str_lit_from_simple_expr(se: &CstNode) -> R<Option<Vec<u32>>> {
    if !se.child_rules("RecordBraces").is_empty() {
        return Ok(None);
    }
    if let Some(lit) = se.child_rule("Literal")
        && let Some(s) = lit.child_rule("StrLit")
    {
        return Ok(Some(str_lit_text(s)?));
    }
    if let Some(be) = se.child_rule("BracketedExpr")
        && be.child_rule("TupleSection").is_none()
        && !be
            .children
            .iter()
            .any(|c| (c.is_token && c.text.trim() == "$") || (!c.is_token && c.kind == "InfixOp"))
    {
        let es = be.child_rules("Expr");
        if es.len() == 1
            && let Some(oe) = es[0].child_rule("OpExpr")
            && oe.child_rules("InfixOp").is_empty()
        {
            let nts = oe.child_rules("NegTerm");
            if nts.len() == 1
                && let Some(ae) = nts[0].child_rule("AppExpr")
                && ae.child_rule("CaseExpr").is_none()
                && ae.child_rule("DoExpr").is_none()
                && ae.child_rule("LetExpr").is_none()
                && ae.child_rule("IfExpr").is_none()
                && ae.child_rule("LamExpr").is_none()
            {
                let ses = ae.child_rules("SimpleExpr");
                if ses.len() == 1 {
                    return extract_str_lit_from_simple_expr(ses[0]);
                }
            }
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// Constructors
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Ctor {
    Bool(bool),
    Unit,
    Nil,
    Cons,
    Tuple(usize),
    /// A `newtype`: its value is the value of its field, and a match evaluates nothing.
    Identity,
    /// `I#`, `W#`, `C#`, `D#`, `F#`, `Ptr` and `ByteArray`: `data` constructors without a cell. A
    /// match evaluates the value (ADR 0271).
    Boxed,
    Data {
        name: String,
        /// Its symbol (ADR 0281).
        sym: String,
        tag: u32,
        arity: usize,
        /// Which fields are evaluated first; empty when none is.
        strict_fields: Vec<bool>,
        /// The type has other constructors.
        many: bool,
    },
}

/// The tag and the name of a constructor in the IR. An operator is spelled as in the names
/// of functions, and the characters without a spelling there by their codes (ADR 0223).
fn ctor_ir(module: &str, name: &str) -> (u32, String) {
    let raw = format!("{module}.{name}");
    let tag = ctor_hash(&raw);
    if name == ":" || !name.starts_with(':') {
        return (tag, raw);
    }
    let spelled: String = name
        .chars()
        .map(|c| match clean_hs_sym(&c.to_string()).as_str() {
            "_" => format!("_x{:x}", u32::from(c)),
            s => s.to_owned(),
        })
        .collect();
    (tag, format!("{module}.{spelled}"))
}

fn utuple_ctor(n: usize) -> Ctor {
    let name = format!("_UTuple{n}");
    Ctor::Data {
        tag: ctor_hash(&name),
        sym: name.clone(),
        name,
        arity: n,
        strict_fields: Vec::new(),
        many: false,
    }
}

fn usum_ctor(k: usize, i: usize) -> Ctor {
    let name = format!("_USum{k}_{i}");
    Ctor::Data {
        tag: ctor_hash(&name),
        sym: name.clone(),
        name,
        arity: 1,
        strict_fields: Vec::new(),
        many: true,
    }
}

impl Ctor {
    fn arity(&self) -> usize {
        match self {
            Ctor::Bool(_) | Ctor::Unit | Ctor::Nil => 0,
            Ctor::Identity | Ctor::Boxed => 1,
            Ctor::Cons => 2,
            Ctor::Tuple(n) => *n,
            Ctor::Data { arity, .. } => *arity,
        }
    }

    /// Tag and IR name of a constructor that is a heap object.
    fn heap(&self) -> Option<(u32, String)> {
        match self {
            Ctor::Nil => Some((TAG_NIL, NIL.to_owned())),
            Ctor::Cons => Some((TAG_CONS, CONS.to_owned())),
            Ctor::Tuple(n) => Some(tuple_ctor(*n)),
            Ctor::Data { name, tag, .. } => Some((*tag, name.clone())),
            Ctor::Bool(_) | Ctor::Unit | Ctor::Identity | Ctor::Boxed => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Patterns
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Pat {
    Wild,
    Var(String),
    /// A dictionary in a value, for the dictionary parameter of the name (ADR 0183).
    Dict(String),
    As(String, Box<Pat>),
    Bang(Box<Pat>),
    /// `~p`: the match is delayed until a variable of `p` is used (ADR 0223).
    /// The text is the pattern in the message of the failure.
    Lazy(Box<Pat>, String),
    Con(Ctor, Vec<Pat>),
    Char(i64),
    UnboxedInt(i64),
    /// A numeric literal: its value and the key of its `Literal` node.
    Num(NumLit, crate::infer::Key),
    /// An overloaded string literal pattern: its code points and the key of its `Literal` node.
    Str(Vec<u32>, crate::infer::Key),
    /// A pattern of type `String` with more than `INLINE_STRING_CHARS` characters (ADR 0219).
    LongStr(Vec<u32>),
    /// Erased `State#` pattern variables alongside the remaining inner pattern.
    ErasedStateVars(Vec<String>, Box<Pat>),
    /// View pattern `(expr -> pat)` (ADR 0136).
    View(CstNode, Box<Pat>),
    /// A pattern whose variables, which no source name equals, are matched against the other
    /// patterns in this order: the fields of a record pattern in the order in which they are
    /// written (ADR 0183), which a view pattern can depend on (ADR 0136).
    InOrder(Box<Pat>, Vec<(String, Pat)>),
    /// Pattern synonym match `P p1 ... pk` lowered via matcher symbol (ADR 0136).
    Syn(String, usize, Vec<Dict>, Vec<Pat>),
}

/// The pattern without the names in front of it.
fn under_as(p: &Pat) -> &Pat {
    match p {
        Pat::As(_, inner) => under_as(inner),
        _ => p,
    }
}

fn collect_pat_vars(p: &Pat, out: &mut Vec<String>) {
    match p {
        Pat::Var(v) => out.push(v.clone()),
        Pat::As(v, inner) => {
            out.push(v.clone());
            collect_pat_vars(inner, out);
        }
        Pat::Bang(inner) | Pat::Lazy(inner, _) => collect_pat_vars(inner, out),
        Pat::View(_, inner) => collect_pat_vars(inner, out),
        Pat::InOrder(_, rest) => {
            for (_, p) in rest {
                collect_pat_vars(p, out);
            }
        }
        Pat::Con(_, args) | Pat::Syn(_, _, _, args) => {
            for a in args {
                collect_pat_vars(a, out);
            }
        }
        Pat::ErasedStateVars(vars, inner) => {
            out.extend(vars.iter().cloned());
            collect_pat_vars(inner, out);
        }
        Pat::Wild
        | Pat::Dict(_)
        | Pat::Char(_)
        | Pat::UnboxedInt(_)
        | Pat::Num(_, _)
        | Pat::Str(_, _)
        | Pat::LongStr(_) => {}
    }
}

#[derive(Clone, Debug)]
enum NumLit {
    Int(IntConst),
    Frac(FracConst),
}

impl NumLit {
    fn negate(self) -> Self {
        match self {
            NumLit::Int(i) => NumLit::Int(i.negate()),
            NumLit::Frac(f) => NumLit::Frac(f.negate()),
        }
    }

    /// The value of the literal in a type whose literals are values. `None` for a type that
    /// goes through `fromInteger` or `fromRational`.
    fn value(&self, ty: &LitTy) -> R<Option<E>> {
        Ok(Some(match (ty, self) {
            (LitTy::Dict(_), _) => return Ok(None),
            (LitTy::Int, NumLit::Int(i)) => int(i.fixed(FixedInt::INT)),
            (LitTy::Integer, NumLit::Int(i)) => exact_lit(i)?,
            (LitTy::Fixed(t), NumLit::Int(i)) => int(i.fixed(*t)),
            (LitTy::Double, NumLit::Int(i)) => float_lit(i.double()?),
            (LitTy::Float, NumLit::Int(i)) => float_lit(f64::from(i.float()?)),
            (LitTy::Rational, NumLit::Int(i)) => {
                let (negated, num) = i.to_exact()?;
                rational_lit(negated, num, vec![1])
            }
            (LitTy::Double, NumLit::Frac(f)) => float_lit(f.double()?),
            (LitTy::Float, NumLit::Frac(f)) => float_lit(f64::from(f.float()?)),
            (LitTy::Rational, NumLit::Frac(f)) => f.rational()?,
            (LitTy::Int | LitTy::Integer | LitTy::Fixed(_), NumLit::Frac(_)) => {
                return Err("internal: a fraction of an integer type".to_owned());
            }
        }))
    }
}

fn str_pat(s: &[u32]) -> Pat {
    s.iter()
        .rev()
        .fold(Pat::Con(Ctor::Nil, Vec::new()), |acc, &c| {
            Pat::Con(Ctor::Cons, vec![Pat::Char(i64::from(c)), acc])
        })
}

/// A clause: argument patterns, right-hand side, `where` clause.
struct Clause<'c> {
    pats: Vec<Pat>,
    rhs: &'c CstNode,
    wc: Option<&'c CstNode>,
}

// ---------------------------------------------------------------------------
// Builtins
// ---------------------------------------------------------------------------

/// The number of arguments of a reserved builtin (`prim'` dropped).
fn prim_arity(name: &str) -> Option<usize> {
    Some(match name {
        "addInt" | "subInt" | "mulInt" | "eqInt" | "neInt" | "ltInt" | "leInt" | "gtInt"
        | "geInt" | "sameIORef" | "sameObject" | "addDouble" | "subDouble" | "mulDouble"
        | "divDouble" | "eqDouble" | "neDouble" | "ltDouble" | "leDouble" | "gtDouble"
        | "geDouble" | "eqChar" | "neChar" | "ltChar" | "leChar" | "gtChar" | "geChar"
        | "ioBind" | "ioThen" | "seq" | "writeIORef" | "catch" | "andInt" | "orInt" | "xorInt"
        | "shiftLInt" | "shiftRInt" | "lshrWord" | "ultWord" | "rawQuotInt" | "rawRemInt"
        | "rawQuotWord" | "rawRemWord" | "addInteger" | "subInteger" | "mulInteger"
        | "eqInteger" | "ltInteger" | "leInteger" | "quotInteger" | "remInteger"
        | "shiftLInteger" | "shiftRInteger" | "packedByte" | "bytesGet" | "bytesGetU32"
        | "arrayGet" | "arrayNew" | "typeEq" | "strAppend" | "typeRep" => 2,
        "bytesSet" | "bytesSetU32" | "arraySet" => 3,
        "raiseDivideByZero" | "raiseOverflow" | "raiseUnderflow" | "raiseRatioZeroDenominator" => 0,
        "bytesFill" | "arrayCopyOne" | "bytesPutChar" => 4,
        "bytesCopy" => 5,
        "negInteger" | "integerIsSmall" | "integerSmallVal" | "intToInteger" | "integerBits"
        | "integerToDecimal" | "packedLen" | "negInt" | "negDouble" | "absDouble"
        | "sqrtDouble" | "intToDouble" | "truncDouble" | "doubleToFloat" | "floatToDouble"
        | "doubleToBits" | "bitsToDouble" | "intToInt" | "ord" | "chr" | "ioPure" | "error"
        | "raiseUserError" | "strPack" | "typeName" | "throw" | "newIORef" | "readIORef"
        | "throwIO" | "bytesLen" | "arrayLen" | "runIO" | "unsafeCoerce" | "bytesNew" => 1,
        _ => {
            return fixed_prim(name).map(|(op, _)| op.arity()).or_else(|| {
                HOST_IO
                    .iter()
                    .find(|e| e.prim == name)
                    .map(|e| e.params.len())
            });
        }
    })
}

fn binop(name: &str) -> Option<PrimOp> {
    Some(match name {
        "addInt" => PrimOp::Add,
        "subInt" => PrimOp::Sub,
        "mulInt" => PrimOp::Mul,
        // Two references are the same if they have the same address.
        "eqInt" | "eqChar" | "sameIORef" => PrimOp::Eq,
        "neInt" | "neChar" => PrimOp::Ne,
        "ltInt" | "ltChar" => PrimOp::Lt,
        "leInt" | "leChar" => PrimOp::Le,
        "gtInt" | "gtChar" => PrimOp::Gt,
        "geInt" | "geChar" => PrimOp::Ge,
        "addDouble" => PrimOp::FAdd,
        "subDouble" => PrimOp::FSub,
        "mulDouble" => PrimOp::FMul,
        "divDouble" => PrimOp::FDiv,
        "eqDouble" => PrimOp::FEq,
        "neDouble" => PrimOp::FNe,
        "ltDouble" => PrimOp::FLt,
        "leDouble" => PrimOp::FLe,
        "gtDouble" => PrimOp::FGt,
        "geDouble" => PrimOp::FGe,
        "strAppend" => PrimOp::Append,
        "andInt" => PrimOp::BitAnd,
        "orInt" => PrimOp::BitOr,
        "xorInt" => PrimOp::BitXor,
        "shiftLInt" => PrimOp::Shl,
        "shiftRInt" => PrimOp::AShr,
        "lshrWord" => PrimOp::LShr,
        "ultWord" => PrimOp::ULt,
        // These do not check the divisor (ADR 0204).
        "rawQuotInt" => PrimOp::Div,
        "rawRemInt" => PrimOp::Mod,
        "rawQuotWord" => PrimOp::UDiv,
        "rawRemWord" => PrimOp::UMod,
        _ => return None,
    })
}

fn unop(name: &str) -> Option<PrimOp> {
    Some(match name {
        "negInt" => PrimOp::Neg,
        "negDouble" => PrimOp::FNeg,
        "absDouble" => PrimOp::FAbs,
        "sqrtDouble" => PrimOp::FSqrt,
        "intToDouble" => PrimOp::IntToFloat,
        "truncDouble" => PrimOp::FloatToInt,
        "doubleToFloat" => PrimOp::FRound32,
        "doubleToBits" => PrimOp::FloatToBits,
        "bitsToDouble" => PrimOp::BitsToFloat,
        _ => return None,
    })
}

/// The builtin `name` of `Integer` on the arguments that `next` gives (ADR 0175, root ADR 0185).
fn exact_prim(names: &mut Fresh, name: &str, next: &mut impl FnMut() -> E) -> Option<E> {
    let binary: fn(&mut Fresh, E, E) -> E = match name {
        "addInteger" => exact::add,
        "subInteger" => exact::sub,
        "mulInteger" => exact::mul,
        "eqInteger" => |f, x, y| exact::cmp(f, PrimOp::Eq, x, y),
        "ltInteger" => |f, x, y| exact::cmp(f, PrimOp::Lt, x, y),
        "leInteger" => |f, x, y| exact::cmp(f, PrimOp::Le, x, y),
        "quotInteger" => |_, x, y| exact::quot(x, y),
        "remInteger" => |_, x, y| exact::rem(x, y),
        "shiftLInteger" => |_, x, n| exact::shl(x, n),
        "shiftRInteger" => |_, x, n| exact::shr(x, n),
        "packedByte" => |_, s, i| prim(PrimOp::StrByteAt, vec![s, i]),
        "negInteger" => return Some(exact::neg(names, force(next()))),
        "intToInteger" => return Some(exact::tag(names, force(next()))),
        "integerIsSmall" => return Some(prim(PrimOp::ExactIsSmall, vec![force(next())])),
        "integerSmallVal" => return Some(exact::raw(force(next()))),
        "integerBits" => return Some(exact::bit_length(force(next()))),
        "integerToDecimal" => return Some(exact::builtin("to_decimal", vec![force(next())])),
        "packedLen" => return Some(prim(PrimOp::StrLen, vec![force(next())])),
        _ => return None,
    };
    let x = force(next());
    let y = force(next());
    Some(binary(names, x, y))
}

/// The canonical form of the low bits of `e`, an evaluated 64-bit integer.
fn normalize(ty: FixedInt, e: E) -> E {
    let unused = 64 - i64::from(ty.bits);
    if unused == 0 {
        e
    } else if ty.signed {
        let shifted = prim(PrimOp::Shl, vec![e, int(unused)]);
        prim(PrimOp::AShr, vec![shifted, int(unused)])
    } else {
        prim(PrimOp::BitAnd, vec![e, int((1 << ty.bits) - 1)])
    }
}

/// A unary operation of a fixed-width type on an evaluated value.
fn fixed_unop(op: FixedOp, ty: FixedInt, a: E) -> E {
    match op {
        FixedOp::Neg => normalize(ty, prim_w64(PrimOp::Neg, vec![a])),
        FixedOp::Not => normalize(ty, prim(PrimOp::BitXor, vec![a, int(-1)])),
        FixedOp::Narrow => normalize(ty, a),
        _ => a,
    }
}

/// An IO builtin that is one host effect. Its arguments are evaluated, and it returns the number
/// of the effect.
struct HostIo {
    prim: &'static str,
    helper: &'static str,
    op: &'static str,
    params: &'static [FrontendValType],
}

const fn host_io(
    prim: &'static str,
    helper: &'static str,
    op: &'static str,
    params: &'static [FrontendValType],
) -> HostIo {
    HostIo {
        prim,
        helper,
        op,
        params,
    }
}

/// The host effects of the library, which a program declares only if it reaches them.
const HOST_IO: &[HostIo] = {
    const P: FrontendValType = FrontendValType::HeapPtr;
    const I: FrontendValType = FrontendValType::Scalar;
    &[
        host_io(
            "doesFileExist",
            "_hs_io_does_file_exist",
            "rt_does_file_exist",
            &[P],
        ),
        host_io(
            "pathIsSymbolicLink",
            "_hs_io_path_is_symlink",
            "rt_path_is_symlink",
            &[P],
        ),
        host_io("fileSize", "_hs_io_file_size", "rt_file_size", &[P]),
        host_io(
            "readFileInto",
            "_hs_io_read_file_into",
            "rt_read_file_into",
            &[P, P, I],
        ),
        host_io(
            "hGetSomeInto",
            "_hs_io_hget_some_into",
            "rt_hget_some_into",
            &[I, P, I],
        ),
        host_io(
            "hPutBytes",
            "_hs_io_hput_bytes",
            "rt_hput_bytes",
            &[I, P, I],
        ),
        host_io("hOpen", "_hs_io_hopen", "rt_hopen", &[P, I]),
        host_io("hClose", "_hs_io_hclose", "rt_hclose", &[I]),
        host_io("hCheck", "_hs_io_hcheck", "rt_hcheck", &[I, I]),
        host_io("hWait", "_hs_io_hwait", "rt_hwait", &[I, I]),
        host_io(
            "monotonicNow",
            "_hs_io_monotonic_now",
            "rt_monotonic_now",
            &[],
        ),
        host_io(
            "handleEncoding",
            "_hs_io_handle_encoding",
            "rt_handle_encoding",
            &[I],
        ),
        host_io(
            "handleSetEncoding",
            "_hs_io_handle_set_encoding",
            "rt_handle_set_encoding",
            &[I, I],
        ),
        host_io("argInto", "_hs_io_arg_into", "rt_arg_into", &[I, P, I]),
        host_io("envInto", "_hs_io_env_into", "rt_env_into", &[P, P, I]),
        host_io("threadFork", THREAD_FORK, "rt_thread_fork", &[P]),
        host_io("threadSelf", "_hs_io_thread_self", "rt_thread_self", &[]),
        host_io("threadPark", "_hs_io_thread_park", "rt_thread_park", &[]),
        host_io(
            "threadUnpark",
            "_hs_io_thread_unpark",
            "rt_thread_unpark",
            &[I],
        ),
        host_io("threadYield", "_hs_io_thread_yield", "rt_thread_yield", &[]),
        host_io(
            "threadDelay",
            "_hs_io_thread_delay",
            "rt_thread_delay",
            &[I],
        ),
        host_io(
            "threadThrowTo",
            "_hs_io_thread_throw_to",
            "rt_thread_throw_to",
            &[I, P],
        ),
        host_io(
            "threadGetMask",
            "_hs_io_thread_get_mask",
            "rt_thread_get_mask",
            &[],
        ),
        host_io(
            "threadSetMask",
            "_hs_io_thread_set_mask",
            "rt_thread_set_mask",
            &[I],
        ),
        host_io(
            "threadRaisePending",
            "_hs_io_thread_raise_pending",
            "rt_thread_raise_pending",
            &[I],
        ),
        host_io(
            "threadHoldDelta",
            "_hs_io_thread_hold_delta",
            "rt_thread_hold_delta",
            &[I],
        ),
        host_io(
            "threadGetExcAsync",
            "_hs_io_thread_get_exc_async",
            "rt_thread_get_exc_async",
            &[],
        ),
        host_io(
            "threadSetExcAsync",
            "_hs_io_thread_set_exc_async",
            "rt_thread_set_exc_async",
            &[I],
        ),
        host_io("procSpawn", "_hs_io_proc_spawn", "rt_proc_spawn", &[P, P]),
        host_io("procWait", "_hs_io_proc_wait", "rt_proc_wait", &[I, I]),
        host_io(
            "procSignal",
            "_hs_io_proc_signal",
            "rt_proc_signal",
            &[I, I],
        ),
        host_io("pipe", "_hs_io_pipe", "rt_pipe", &[P]),
        host_io("getPid", "_hs_io_getpid", "rt_getpid", &[]),
        host_io("pathStat", "_hs_io_path_stat", "rt_path_stat", &[P, I, I]),
        host_io(
            "pathAccess",
            "_hs_io_path_access",
            "rt_path_access",
            &[P, I],
        ),
        host_io("pathMkdir", "_hs_io_path_mkdir", "rt_path_mkdir", &[P, I]),
        host_io("pathUnlink", "_hs_io_path_unlink", "rt_path_unlink", &[P]),
        host_io("pathRmdir", "_hs_io_path_rmdir", "rt_path_rmdir", &[P]),
        host_io(
            "pathRename",
            "_hs_io_path_rename",
            "rt_path_rename",
            &[P, P],
        ),
        host_io("pathChmod", "_hs_io_path_chmod", "rt_path_chmod", &[P, I]),
        host_io(
            "pathSymlink",
            "_hs_io_path_symlink",
            "rt_path_symlink",
            &[P, P],
        ),
        host_io("pathCopy", "_hs_io_path_copy", "rt_path_copy", &[P, P]),
        host_io("dirInto", "_hs_io_dir_into", "rt_dir_into", &[P, P, I]),
        host_io(
            "readlinkInto",
            "_hs_io_readlink_into",
            "rt_readlink_into",
            &[P, P, I],
        ),
        host_io(
            "realpathInto",
            "_hs_io_realpath_into",
            "rt_realpath_into",
            &[P, P, I],
        ),
        host_io("cwdInto", "_hs_io_cwd_into", "rt_cwd_into", &[P, I]),
        host_io("chdir", "_hs_io_chdir", "rt_chdir", &[P]),
        host_io("homeInto", "_hs_io_home_into", "rt_home_into", &[P, I]),
    ]
};

/// The helper that starts a thread (ADR 0216).
const THREAD_FORK: &str = "_hs_io_thread_fork";

/// Returns whether a lowered Haskell program requires opt-in safepoints (root ADR 0250).
#[must_use]
pub fn needs_safepoints(host_effects: &[mimoid::FrontendHostEffect]) -> bool {
    host_effects
        .iter()
        .any(|h| matches!(h.op.as_str(), "rt_thread_fork" | "rt_thread_throw_to"))
}

/// Makes `prim'holdTurn` the action itself, in a program where no other thread can get the turn
/// (ADR 0250).
fn run_without_holding_turn(core: &mut FrontendCoreModule) {
    let name = exception_sym("0prim_qholdTurn");
    if let Some(f) = core.funcs.iter_mut().find(|f| f.name == name) {
        f.body = var(&f.params[0]);
        f.inline_hint = InlineHint::Always;
    }
}

/// The function that `threads.c` calls to run the action of a thread. The action handles every
/// exception itself (ADR 0216).
fn thread_entry() -> FrontendFunc {
    let run = call_closure(force(var("action")), vec![unit()]);
    let mut f = simple_fn(
        THREAD_ENTRY,
        true,
        p("action"),
        let_in("_", force(run), int(0)),
    );
    f.ret_type = FrontendValType::Scalar;
    f
}

/// The number of a host effect that the environment does not have.
const RC_UNSUPPORTED: i64 = -3;
const RC_CLOSED: i64 = -9;
const RC_WRONG_WAY: i64 = -10;

/// The body of the helper of `op` in a program whose handles do not change: none that opens or
/// closes a handle needs a check of the host, and none that sets an encoding has another than
/// `utf8` (ADR 0196). A program that starts no thread, or that has `exports` and so becomes a
/// library, is the only thread, and a library has no processes (ADR 0216).
fn body_without_host(op: &str, reachable: &BTreeSet<String>, exports: bool) -> Option<E> {
    let needs_threads = op.starts_with("rt_thread_") && op != "rt_thread_delay";
    if (exports || (needs_threads && !reachable.contains(THREAD_FORK)))
        && let Some(n) = system_effect_without_c(op)
    {
        return Some(int(n));
    }
    let handle = || force(var("a0"));
    let is = |n: i64, e: E| prim_w64(PrimOp::Eq, vec![e, int(n)]);
    match op {
        "rt_handle_encoding" if !reachable.contains("_hs_io_handle_set_encoding") => Some(int(0)),
        "rt_hcheck"
            if ![
                "_hs_io_hopen",
                "_hs_io_hclose",
                "_hs_io_proc_spawn",
                "_hs_io_pipe",
            ]
            .iter()
            .any(|helper| reachable.contains(*helper)) =>
        {
            // The number of the way that the handle does not have.
            let wrong = |n: i64| if_else(is(n, force(var("a1"))), int(RC_WRONG_WAY), int(0));
            let output = if_else(
                is(1, handle()),
                wrong(0),
                if_else(is(2, handle()), wrong(0), int(RC_CLOSED)),
            );
            Some(if_else(is(0, handle()), wrong(1), output))
        }
        _ => None,
    }
}

/// Writes the character number `c` to the bytes `b` at `i` in the encoding `e` of a handle (ADR
/// 0196: 0 is UTF-8, 1 is UTF-8 with escaped bytes, 2 is one byte). The result is the number of
/// bytes, or 0 if the encoding does not have the character.
fn put_char() -> E {
    let op = |op: PrimOp, a: E, b: E| prim_w64(op, vec![a, b]);
    let below = |n: i64| op(PrimOp::Lt, var("n"), int(n));
    let bits = |shift: i64| {
        op(
            PrimOp::BitAnd,
            op(PrimOp::AShr, var("n"), int(shift)),
            int(63),
        )
    };
    let put = |back: i64, byte: E, rest: E| {
        let place = op(PrimOp::Add, var("i"), int(back));
        let_in(
            "_u",
            prim(PrimOp::BytesSet, vec![var("b"), place, byte]),
            rest,
        )
    };
    let more = |n: i64| op(PrimOp::Add, int(128), bits(n));
    let lead = |lead: i64, shift: i64| {
        op(
            PrimOp::Add,
            int(lead),
            op(PrimOp::AShr, var("n"), int(shift)),
        )
    };
    let is = |a: E, n: i64| op(PrimOp::Eq, a, int(n));
    // U+D800 to U+DFFF are no characters; U+DC80 to U+DCFF stand for the bytes 0x80 to 0xFF.
    let surrogate = if_else(
        is(var("e"), 1),
        if_else(
            is(op(PrimOp::AShr, var("n"), int(7)), 0xDC80 >> 7),
            int(1),
            int(0),
        ),
        int(0),
    );
    let width = if_else(
        below(128),
        if_else(below(0), int(0), int(1)),
        if_else(
            is(var("e"), 2),
            int(1),
            if_else(
                below(0x800),
                int(2),
                if_else(
                    below(0x10000),
                    if_else(
                        is(op(PrimOp::AShr, var("n"), int(11)), 27),
                        surrogate,
                        int(3),
                    ),
                    if_else(below(0x110000), int(4), int(0)),
                ),
            ),
        ),
    );
    let one = put(0, op(PrimOp::BitAnd, var("n"), int(255)), int(1));
    let two = put(0, lead(192, 6), put(1, more(0), int(2)));
    let three = put(0, lead(224, 12), put(1, more(6), put(2, more(0), int(3))));
    let four = put(
        0,
        lead(240, 18),
        put(1, more(12), put(2, more(6), put(3, more(0), int(4)))),
    );
    let width_is = |n: i64| is(var("k"), n);
    let write = if_else(
        width_is(1),
        one,
        if_else(
            width_is(0),
            int(0),
            if_else(width_is(2), two, if_else(width_is(3), three, four)),
        ),
    );
    ["b", "i", "e"].into_iter().rev().fold(
        let_in("n", force(var("c")), let_in("k", width, write)),
        |body, name| let_in(name, force(var(name)), body),
    )
}

/// IO builtins: the helper that runs the action, given the arguments and the world.
fn io_helper(name: &str) -> Option<&'static str> {
    Some(match name {
        "ioPure" => "_hs_io_pure",
        "ioBind" => "_hs_io_bind",
        "ioThen" => "_hs_io_then",
        "newIORef" => "_hs_io_newref",
        "readIORef" => "_hs_io_readref",
        "writeIORef" => "_hs_io_writeref",
        "catch" => "_hs_io_catch",
        "throwIO" => "_hs_io_throw",
        "bytesNew" => "_hs_io_bytesnew",
        "bytesSet" => "_hs_io_bytesset",
        "bytesSetU32" => "_hs_io_bytessetu32",
        "bytesPutChar" => "_hs_io_bytesputchar",
        "bytesFill" => "_hs_io_bytesfill",
        "bytesCopy" => "_hs_io_bytescopy",
        "arrayNew" => "_hs_io_arraynew",
        "arraySet" => "_hs_io_arrayset",
        _ => return HOST_IO.iter().find(|e| e.prim == name).map(|e| e.helper),
    })
}

fn p(n: &str) -> Vec<String> {
    n.split(',').map(str::to_owned).collect()
}

/// `case t of { Prim'TyCon c1 c2 -> con; Prim'TyApp a1 a2 -> application }`.
fn type_rep_case(t: &str, c: [&str; 2], con: E, a: [&str; 2], application: E) -> E {
    let alternative = |ctor: &str, names: [&str; 2], body| {
        let name = format!("{EXCEPTION_MODULE}.{ctor}");
        alt(
            ctor_hash(&name),
            &name,
            names.map(str::to_owned).into(),
            body,
        )
    };
    case_expr(
        var(t),
        vec![
            alternative("Prim'TyCon", c, con),
            alternative("Prim'TyApp", a, application),
        ],
        None,
    )
}

/// The strings `parts` after each other.
fn append<const N: usize>(parts: [E; N]) -> E {
    parts
        .into_iter()
        .reduce(|a, b| prim(PrimOp::Append, vec![a, b]))
        .unwrap_or_else(|| str_lit(""))
}

/// The runtime helpers of the IO builtins.
fn runtime_funcs() -> Vec<FrontendFunc> {
    let run = |m: E, w: &str| call_closure(force(m), vec![var(w)]);
    vec![
        simple_fn("_hs_io_pure", false, p("x,w"), var("x")),
        {
            let mut f = simple_fn(
                "_hs_io_bind",
                false,
                p("m,k,w"),
                let_in(
                    "a",
                    run(var("m"), "w"),
                    run(call_closure(force(var("k")), vec![var("a")]), "w"),
                ),
            );
            f.inline_hint = InlineHint::Always;
            f
        },
        {
            let mut f = simple_fn(
                "_hs_io_then",
                false,
                p("m,n,w"),
                let_in("_u", run(var("m"), "w"), run(var("n"), "w")),
            );
            f.inline_hint = InlineHint::Always;
            f
        },
        simple_fn(
            "_hs_list_to_str",
            false,
            p("acc,xs"),
            case_expr(
                force(var("xs")),
                vec![
                    alt(TAG_NIL, NIL, Vec::new(), var("acc")),
                    alt(
                        TAG_CONS,
                        CONS,
                        p("h,t"),
                        app(
                            "_hs_list_to_str",
                            vec![
                                prim(
                                    PrimOp::Append,
                                    vec![
                                        var("acc"),
                                        prim(PrimOp::CharToStr, vec![force(var("h"))]),
                                    ],
                                ),
                                var("t"),
                            ],
                        ),
                    ),
                ],
                None,
            ),
        ),
        simple_fn(
            "_hs_io_newref",
            false,
            p("x,w"),
            prim(PrimOp::RefNew, vec![var("x")]),
        ),
        simple_fn(
            "_hs_io_readref",
            false,
            p("r,w"),
            prim(PrimOp::RefGet, vec![force(var("r"))]),
        ),
        simple_fn(
            "_hs_io_writeref",
            false,
            p("r,x,w"),
            let_in(
                "_u",
                prim(PrimOp::RefSet, vec![force(var("r")), var("x")]),
                unit(),
            ),
        ),
        simple_fn(
            "_hs_io_catch",
            false,
            p("m,h,w"),
            try_catch(
                run(var("m"), "w"),
                "e",
                run(call_closure(force(var("h")), vec![var("e")]), "w"),
            ),
        ),
        // The two alternatives of a `TypeRep` are written here without a failure, so that a
        // program that throws nothing keeps no exception of the library.
        simple_fn(
            "_hs_type_name",
            false,
            p("t"),
            type_rep_case(
                "t",
                ["m", "n"],
                if_else(
                    prim_w64(
                        PrimOp::Eq,
                        vec![prim(PrimOp::StrLen, vec![var("m")]), int(0)],
                    ),
                    var("n"),
                    append([var("m"), str_lit("."), var("n")]),
                ),
                ["f", "a"],
                append([
                    app("_hs_type_name", vec![force(var("f"))]),
                    str_lit(" ("),
                    app("_hs_type_name", vec![force(var("a"))]),
                    str_lit(")"),
                ]),
            ),
        ),
        // Different types have different names.
        simple_fn(
            "_hs_type_eq",
            false,
            p("t,u"),
            type_rep_case(
                "t",
                ["m", "n"],
                type_rep_case(
                    "u",
                    ["k", "l"],
                    if_else(
                        prim(PrimOp::StrEq, vec![var("n"), var("l")]),
                        prim(PrimOp::StrEq, vec![var("m"), var("k")]),
                        bool_lit(false),
                    ),
                    ["_g", "_b"],
                    bool_lit(false),
                ),
                ["_f", "_a"],
                prim(
                    PrimOp::StrEq,
                    vec![
                        app("_hs_type_name", vec![var("t")]),
                        app("_hs_type_name", vec![var("u")]),
                    ],
                ),
            ),
        ),
        simple_fn("_hs_io_throw", false, p("e,w"), throw_expr(force(var("e")))),
        simple_fn(
            "_hs_io_bytesnew",
            false,
            p("n,w"),
            prim(PrimOp::BytesNew, vec![force(var("n"))]),
        ),
        simple_fn(
            "_hs_io_bytesset",
            false,
            p("b,i,x,w"),
            let_in(
                "_u",
                prim(
                    PrimOp::BytesSet,
                    vec![force(var("b")), force(var("i")), force(var("x"))],
                ),
                unit(),
            ),
        ),
        simple_fn("_hs_io_bytesputchar", false, p("b,i,e,c,w"), put_char()),
        simple_fn(
            "_hs_io_bytessetu32",
            false,
            p("b,i,x,w"),
            let_in(
                "_u",
                prim(
                    PrimOp::BytesSetU32,
                    vec![force(var("b")), force(var("i")), force(var("x"))],
                ),
                unit(),
            ),
        ),
        simple_fn(
            "_hs_io_bytesfill",
            false,
            p("b,off,len,x,w"),
            let_in(
                "_u",
                prim(
                    PrimOp::BytesFill,
                    vec![
                        force(var("b")),
                        force(var("off")),
                        force(var("len")),
                        force(var("x")),
                    ],
                ),
                unit(),
            ),
        ),
        simple_fn(
            "_hs_io_bytescopy",
            false,
            p("d,doff,s,soff,n,w"),
            let_in(
                "_u",
                prim(
                    PrimOp::BytesCopy,
                    vec![
                        force(var("d")),
                        force(var("doff")),
                        force(var("s")),
                        force(var("soff")),
                        force(var("n")),
                    ],
                ),
                unit(),
            ),
        ),
        simple_fn(
            "_hs_io_arraynew",
            false,
            p("n,x,w"),
            prim(PrimOp::ArrayNew, vec![force(var("n")), var("x")]),
        ),
        simple_fn(
            "_hs_io_arrayset",
            false,
            p("a,i,x,w"),
            let_in(
                "_u",
                prim(
                    PrimOp::ArraySet,
                    vec![force(var("a")), force(var("i")), var("x")],
                ),
                unit(),
            ),
        ),
    ]
}

// ---------------------------------------------------------------------------
// The lowering of one module
// ---------------------------------------------------------------------------

struct Lw<'a> {
    prog: &'a Program,
    info: &'a TypeInfo,
    module: &'a str,
    msym: &'a str,
    is_lib: bool,
    root: &'a CstNode,
    inline_hints: &'a BTreeMap<String, InlineHint>,
    out: &'a mut Out,
    /// Local names in scope: Haskell name to IR variable.
    scopes: Vec<BTreeMap<String, String>>,
    /// While the pattern of a pattern binding is matched, the scopes that its view patterns do
    /// not see: from the one of its group to the one before its own variables (ADR 0288).
    group_scopes: Range<usize>,
    /// IR variables known to already be in weak head normal form (ADR 0146).
    whnf_vars: BTreeSet<String>,
    /// The local functions lifted so far, by IR variable (ADR 0187).
    local_fns: BTreeMap<String, LocalFn>,
    /// The dictionaries that refer to themselves and enclose the expression, by the name in
    /// `Dict::Rec`, and the ones that the enclosing patterns take from values.
    rec_dicts: Vec<(String, E)>,
    /// The functions of those without dictionary parameters.
    closed_rec_dicts: Vec<(Dict, String)>,
    /// The number of the version that is lowered, and the dictionaries that it knows, by their
    /// parameters (ADR 0201).
    version: Option<(usize, BTreeMap<String, Dict>)>,
}

/// A local function lifted to the top level (ADR 0187).
struct LocalFn {
    /// The lifted function.
    sym: String,
    /// The outer variables it takes before its own arguments. `None` until its group is
    /// lowered. A capture list can contain the `captures_of` of another function.
    captures: Option<BTreeSet<String>>,
    /// The parameters for dictionaries, which come before the arguments (ADR 0221).
    dicts: Vec<String>,
    /// The number of dictionaries and arguments.
    arity: usize,
    /// The closure for the function used as a value, once made.
    value: Option<E>,
}

/// A local function to lift, or a local value that takes dictionaries.
struct LocalFnDecl<'a> {
    ir: String,
    name: &'a str,
    source: LocalFnSource<'a>,
    /// The parameters for dictionaries.
    dicts: Vec<String>,
    /// The number of arguments.
    args: usize,
}

enum LocalFnSource<'a> {
    Clauses(&'a [&'a CstNode]),
    /// The variable of the name in a pattern binding.
    Pattern(&'a CstNode),
}

/// A variable that stands for the captures of the lifted function `ir`. They are not known
/// while the function itself is lowered; `expand_captures` replaces it in the end.
fn captures_of(ir: &str) -> String {
    format!("{CAPTURES_OF}{ir}")
}

/// No IR variable starts with this.
const CAPTURES_OF: &str = "%captures:";

/// `vars` without the variables that stand for captures, and without repetition.
fn expand_captures<'v>(
    vars: impl IntoIterator<Item = &'v String>,
    fns: &'v BTreeMap<String, LocalFn>,
) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut stack: Vec<&String> = vars.into_iter().collect();
    stack.reverse();
    while let Some(v) = stack.pop() {
        if !seen.insert(v) {
            continue;
        }
        match v.strip_prefix(CAPTURES_OF) {
            Some(ir) => stack.extend(fns[ir].captures.iter().flatten().rev()),
            None => out.push(v.clone()),
        }
    }
    out
}

fn expand_captures_in(e: &mut E, fns: &BTreeMap<String, LocalFn>) {
    let expand = |vars: &[E]| -> Vec<E> {
        let names: Vec<String> = vars.iter().filter_map(var_name).cloned().collect();
        expand_captures(&names, fns).into_iter().map(var).collect()
    };
    visit_mut(e, &mut |e| match e {
        // A call of a lifted function has them as its first argument.
        E::App { args, .. } if args.first().is_some_and(stands_for_captures) => {
            let captures = expand(&args[..1]);
            args.splice(..1, captures);
        }
        // `make_lambda` made this closure, so it captures only variables.
        E::Closure { captures, .. } if captures.iter().any(stands_for_captures) => {
            *captures = expand(captures);
        }
        _ => {}
    });
}

fn var_name(e: &E) -> Option<&String> {
    match e {
        E::Var(v) => Some(v),
        _ => None,
    }
}

fn stands_for_captures(e: &E) -> bool {
    var_name(e).is_some_and(|v| v.starts_with(CAPTURES_OF))
}

impl Lw<'_> {
    fn fresh(&mut self, base: &str) -> String {
        self.out.counter += 1;
        format!("{}_{}", clean_hs_sym(base), self.out.counter)
    }

    fn lifted_name(&mut self) -> String {
        self.out.counter += 1;
        derived_symbol(self.msym, &format!("lam{}", self.out.counter))
    }

    fn push_fn(&mut self, name: String, params: Vec<String>, body: E) {
        if !self.is_lib {
            self.out.user_funcs.insert(name.clone());
        }
        self.out.funcs.push(simple_fn(name, true, params, body));
    }

    /// Evaluates the function `func` once, if it turns out to be a value. `name` is its name
    /// in this module.
    fn caf_candidate(&mut self, func: &str, name: impl std::fmt::Display) {
        self.out.caf_candidates.push(CafCandidate {
            func: func.to_owned(),
            source_name: format!("{}.{name}", self.module),
        });
    }

    fn push_fn_with_hint(&mut self, hs_name: &str, name: String, params: Vec<String>, body: E) {
        if !self.is_lib {
            self.out.user_funcs.insert(name.clone());
        }
        // Only the base library can name its `prim'` functions. As private functions they get
        // types for their parameters from their calls.
        let is_pub = !(self.is_lib && hs_name.starts_with("prim'"));
        let mut f = simple_fn(name, is_pub, params, body);
        if let Some(&hint) = self.inline_hints.get(hs_name) {
            f.inline_hint = hint;
        }
        self.out.funcs.push(f);
    }

    fn bind_local(&mut self, hs: &str, ir: &str) {
        if let Some(s) = self.scopes.last_mut() {
            s.insert(hs.to_owned(), ir.to_owned());
        }
    }

    fn lookup_local(&self, hs: &str) -> R<String> {
        self.scopes
            .iter()
            .rev()
            .find_map(|s| s.get(hs).cloned())
            .ok_or_else(|| format!("internal: local '{hs}' is not in scope"))
    }

    fn with_scope<T>(&mut self, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        self.scopes.push(BTreeMap::new());
        let r = f(self);
        self.scopes.pop();
        r
    }

    /// Runs `f`, which matches the pattern of a binding in the group with the scope `group`.
    fn binding_pattern<T>(&mut self, group: usize, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        let scopes = group..self.scopes.len();
        let outer = std::mem::replace(&mut self.group_scopes, scopes);
        let r = f(self);
        self.group_scopes = outer;
        r
    }

    /// Runs `f` without the scopes in `group_scopes`.
    fn outside_group<T>(&mut self, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        let range = std::mem::take(&mut self.group_scopes);
        let hidden: Vec<_> = self.scopes[range.clone()]
            .iter_mut()
            .map(std::mem::take)
            .collect();
        let r = f(self);
        for (scope, names) in self.scopes[range.clone()].iter_mut().zip(hidden) {
            *scope = names;
        }
        self.group_scopes = range;
        r
    }

    fn occ(&self, n: &CstNode) -> R<&Occ> {
        self.info
            .occs
            .get(&key(n))
            .ok_or_else(|| format!("internal: no type information for '{}'", text(n)))
    }

    /// The symbol of a top-level function of this module (as `infer::fn_symbol`).
    fn top_sym(&self, raw: &str) -> String {
        crate::infer::qualify_fn_symbol(self.msym, raw)
    }

    // -- delaying and calling --------------------------------------------------

    fn is_safe_prim_arg(&self, e: &E) -> bool {
        match e {
            E::IntLit(_) | E::BoolLit(_) | E::FloatLit(_) | E::StrLit(_) | E::UnitLit => true,
            E::Prim { op, args, .. } => {
                is_pure_scalar_primop(*op) && args.iter().all(|a| self.is_safe_prim_arg(a))
            }
            E::App { func, .. } => self.out.unlifted_ret_funcs.contains(func),
            E::Force(inner) => self.is_safe_prim_arg(inner),
            _ => false,
        }
    }

    fn is_strict_scalar_or_unlifted(&self, e: &E) -> bool {
        if is_unlifted_con_expr(e) {
            return true;
        }
        match e {
            E::App { func, .. } => self.out.unlifted_ret_funcs.contains(func),
            E::Prim { op, args, .. } => {
                is_pure_scalar_primop(*op) && args.iter().all(|a| self.is_safe_prim_arg(a))
            }
            E::Force(inner) => self.is_strict_scalar_or_unlifted(inner),
            _ => false,
        }
    }

    fn is_lazy_single_call(&self, e: &E) -> bool {
        matches!(e, E::App { func, .. } if self.out.lazy_single_funcs.contains(func))
    }

    /// An atomic expression for `e`: `e` itself, or a thunk/let bound in `binds`.
    fn delay(&mut self, e: E, binds: &mut Vec<Bind>) -> E {
        if is_atomic(&e) {
            e
        } else if self.is_strict_scalar_or_unlifted(&e) {
            let t = self.fresh("_s");
            let lazy = self.is_lazy_single_call(&e);
            binds.push(Bind {
                name: t.clone(),
                value: if lazy { e } else { force(e) },
                strict: true,
                pure: true,
            });
            if !lazy {
                self.whnf_vars.insert(t.clone());
            }
            var(t)
        } else {
            let t = self.fresh("_t");
            binds.push(Bind {
                name: t.clone(),
                value: force(e),
                strict: false,
                pure: false,
            });
            var(t)
        }
    }

    /// A strict atomic expression for `e`: `e` itself if non-var atomic or known WHNF var, or a strict `Let`.
    /// The result of an [`is_lazy_single`] stays unevaluated.
    fn delay_strict(&mut self, e: E, binds: &mut Vec<Bind>) -> E {
        if self.is_lazy_single_call(&e) {
            return self.delay(e, binds);
        }
        if (is_atomic(&e) && !matches!(e, E::Var(_)))
            || matches!(&e, E::Var(v) if self.whnf_vars.contains(v))
        {
            e
        } else {
            let t = self.fresh("_s");
            let pure = self.is_strict_scalar_or_unlifted(&e);
            binds.push(Bind {
                name: t.clone(),
                value: force(e),
                strict: true,
                pure,
            });
            self.whnf_vars.insert(t.clone());
            var(t)
        }
    }

    /// A variable bound to `e`.
    fn delay_var(&mut self, e: E, binds: &mut Vec<Bind>) -> String {
        match &e {
            E::Var(v) => v.clone(),
            _ => {
                let strict = self.is_strict_scalar_or_unlifted(&e);
                let lazy = self.is_lazy_single_call(&e);
                let t = self.fresh(if strict { "_s" } else { "_t" });
                binds.push(Bind {
                    name: t.clone(),
                    value: if lazy { e } else { force(e) },
                    strict,
                    pure: strict,
                });
                if strict && !lazy {
                    self.whnf_vars.insert(t.clone());
                }
                t
            }
        }
    }

    /// Applies a function value to arguments, one closure call each.
    fn call_value(&mut self, f: E, args: Vec<E>) -> E {
        let mut binds = Vec::new();
        let mut cur = f;
        for a in args {
            let a = self.delay(a, &mut binds);
            cur = call_closure(force(cur), vec![a]);
        }
        wrap(binds, cur)
    }

    /// Calls the known function `sym`, which takes the arguments `pre` and then `arity`
    /// more.
    fn call_known(&mut self, sym: &str, pre: Vec<E>, args: Vec<E>, arity: usize) -> E {
        let mut binds = Vec::new();
        let pre: Vec<E> = pre.into_iter().map(|d| self.delay(d, &mut binds)).collect();
        if arity == 0 {
            let f = app(sym, pre);
            let r = self.call_value(f, args);
            return wrap(binds, r);
        }
        if args.len() >= arity {
            let mut args = args;
            let rest = args.split_off(arity);
            let strict_set = self.out.strict_params.get(sym).cloned();
            let now: Vec<E> = args
                .into_iter()
                .enumerate()
                .map(|(i, a)| {
                    if strict_set.as_ref().is_some_and(|s| s.contains(&i)) {
                        self.delay_strict(a, &mut binds)
                    } else {
                        self.delay(a, &mut binds)
                    }
                })
                .collect();
            let call = app(sym, pre.into_iter().chain(now).collect());
            let r = self.call_value(call, rest);
            return wrap(binds, r);
        }
        let total = pre.len() + arity;
        let now: Vec<E> = args
            .into_iter()
            .map(|a| self.delay(a, &mut binds))
            .collect();
        let supplied: Vec<E> = pre.into_iter().chain(now).collect();
        let r = self.pap(sym, total, supplied);
        wrap(binds, r)
    }

    /// A closure for `sym` applied to the atomic `supplied` arguments, of `total`.
    fn pap(&mut self, sym: &str, total: usize, supplied: Vec<E>) -> E {
        let f = self.pap_fn(sym, total, supplied.len());
        closure(f, supplied)
    }

    fn pap_fn(&mut self, sym: &str, total: usize, k: usize) -> String {
        let name = derived_symbol(sym, &format!("pap{k}"));
        if !self.out.made.insert(name.clone()) {
            return name;
        }
        let params: Vec<String> = (0..=k).map(|i| format!("a{i}")).collect();
        let args: Vec<E> = params.iter().map(var).collect();
        let body = if k + 1 == total {
            app(sym, args)
        } else {
            let next = self.pap_fn(sym, total, k + 1);
            closure(next, args)
        };
        self.out
            .funcs
            .push(simple_fn(name.clone(), false, params, body));
        name
    }

    /// The free variables of `e` other than `bound`. The captures of a lifted function whose
    /// group is not finished are one variable, the `captures_of` the function.
    fn free_vars(&self, e: &E, bound: &[String]) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let bound = bound.iter().cloned().collect();
        collect_free_vars_with(e, &bound, &|v| self.known_captures(v), &mut out);
        out
    }

    fn known_captures(&self, v: &str) -> Option<Vec<String>> {
        let captures = self.local_fns[v.strip_prefix(CAPTURES_OF)?]
            .captures
            .as_ref()?;
        Some(
            captures
                .iter()
                .flat_map(|c| self.known_captures(c).unwrap_or_else(|| vec![c.clone()]))
                .collect(),
        )
    }

    /// The local function `ir`, lifted to the top level, applied to `args`.
    fn call_local_fn(&mut self, ir: String, args: Vec<E>) -> E {
        let f = &self.local_fns[&ir];
        let (sym, arity) = (f.sym.clone(), f.arity);
        if args.len() >= arity {
            return self.call_known(&sym, vec![var(captures_of(&ir))], args, arity);
        }
        // A lifted function of the group does not have the closures of the group.
        let f = if f.captures.is_none() {
            self.local_fn_value(&ir)
        } else {
            var(ir)
        };
        self.call_value(f, args)
    }

    /// A closure that calls the lifted local function `ir`.
    fn local_fn_value(&mut self, ir: &str) -> E {
        let f = &self.local_fns[ir];
        if let Some(e) = &f.value {
            return e.clone();
        }
        let (sym, arity) = (f.sym.clone(), f.arity);
        let xs: Vec<String> = (0..arity).map(|_| self.fresh("_a")).collect();
        let args = [captures_of(ir)].iter().chain(&xs).map(var).collect();
        let e = self.make_lambda(xs, app(sym, args));
        if let Some(f) = self.local_fns.get_mut(ir) {
            f.value = Some(e.clone());
        }
        e
    }

    /// Lifts the local functions `fns` of one group, given as the IR variable, the name and
    /// the clauses. Their names are in scope.
    fn lift_local_fns(&mut self, fns: &[LocalFnDecl]) -> R<()> {
        for d in fns {
            self.out.counter += 1;
            let kind = format!("loc{}_{}", self.out.counter, symbol_part(d.name));
            let f = LocalFn {
                sym: derived_symbol(self.msym, &kind),
                captures: None,
                dicts: d.dicts.clone(),
                arity: d.dicts.len() + d.args,
                value: None,
            };
            self.local_fns.insert(d.ir.clone(), f);
        }
        let mut captures = BTreeMap::new();
        for d in fns {
            let ir = &d.ir;
            let xs: Vec<String> = (0..d.args).map(|_| self.fresh("_a")).collect();
            let body = match d.source {
                LocalFnSource::Clauses(cls) => self.fun_body(d.name, cls, &xs)?,
                LocalFnSource::Pattern(pb) => self.pat_binding_variable(pb, d.name)?,
            };
            let xs: Vec<String> = d.dicts.iter().cloned().chain(xs).collect();
            captures.insert(captures_of(ir), self.free_vars(&body, &xs));
            let params = [captures_of(ir)].into_iter().chain(xs).collect();
            let sym = self.local_fns[ir].sym.clone();
            self.out.funcs.push(simple_fn(sym, false, params, body));
        }
        for LocalFnDecl { ir, .. } in fns {
            // What a function captures includes what the functions that it calls capture.
            let mut seen = BTreeSet::new();
            let mut stack = vec![captures_of(ir)];
            while let Some(v) = stack.pop() {
                if seen.insert(v.clone()) {
                    stack.extend(captures.get(&v).into_iter().flatten().cloned());
                }
            }
            seen.retain(|v| !captures.contains_key(v));
            if let Some(f) = self.local_fns.get_mut(ir) {
                f.captures = Some(seen);
            }
        }
        Ok(())
    }

    /// Replaces the variables that stand for captures in the functions from `start` on.
    fn finish_local_fns(&mut self, start: usize) {
        for f in &mut self.out.funcs[start..] {
            if f.params.iter().any(|p| p.starts_with(CAPTURES_OF)) {
                f.params = expand_captures(&f.params, &self.local_fns);
                f.param_types = vec![FrontendValType::Unknown; f.params.len()];
            }
            expand_captures_in(&mut f.body, &self.local_fns);
        }
    }

    /// A lambda of one argument per parameter, lifted to top-level functions.
    fn make_lambda(&mut self, params: Vec<String>, body: E) -> E {
        params.into_iter().rev().fold(body, |e, p| {
            let caps: Vec<String> = self
                .free_vars(&e, std::slice::from_ref(&p))
                .into_iter()
                .collect();
            let name = self.lifted_name();
            let fparams: Vec<String> = caps.iter().cloned().chain([p]).collect();
            self.out
                .funcs
                .push(simple_fn(name.clone(), false, fparams, e));
            closure(name, caps.into_iter().map(var).collect())
        })
    }

    // -- constructors ----------------------------------------------------------

    fn ctor(&self, module: &str, name: &str) -> R<Ctor> {
        if module == "Prelude" {
            match name {
                "True" => return Ok(Ctor::Bool(true)),
                "False" => return Ok(Ctor::Bool(false)),
                ":" => return Ok(Ctor::Cons),
                "[]" => return Ok(Ctor::Nil),
                _ => {}
            }
        }
        // `Ptr` and `ByteArray` are newtypes in the base library, but not in GHC.
        if matches!(
            (module, name),
            ("GHC.Exts", "I#" | "W#" | "C#" | "D#" | "F#" | "Ptr")
                | ("Data.Array.Byte", "ByteArray")
        ) {
            return Ok(Ctor::Boxed);
        }
        let ci = self
            .prog
            .ctors
            .get(&(module.to_owned(), name.to_owned()))
            .ok_or_else(|| format!("internal: unknown constructor '{module}.{name}'"))?;
        if ci.is_newtype {
            return Ok(Ctor::Identity);
        }
        let (tag, ir) = ctor_ir(module, name);
        Ok(Ctor::Data {
            tag,
            name: ir,
            sym: symbol(module.split('.').chain([name])),
            arity: ci.slots(),
            strict_fields: vec![false; ci.scheme.preds.len()]
                .into_iter()
                .chain(ci.strict_fields.iter().copied())
                .collect(),
            many: ci.siblings.len() > 1,
        })
    }

    fn build_con(&mut self, c: &Ctor, fields: Vec<E>) -> E {
        match c {
            Ctor::Bool(b) => bool_lit(*b),
            Ctor::Unit => unit(),
            Ctor::Identity | Ctor::Boxed => fields.into_iter().next().unwrap_or_else(unit),
            Ctor::Data { name, .. } if name == BYTE_STRING_BS => {
                let module = clean_hs_sym("Data.ByteString.Internal");
                let from_foreign = crate::infer::qualify_fn_symbol(&module, "fromForeign");
                self.call_known(&from_foreign, Vec::new(), fields, 2)
            }
            _ => {
                let (tag, name) = c.heap().unwrap_or((0, String::new()));
                if let Ctor::Tuple(n) = c
                    && *n > 4
                {
                    self.out.ctors.register_fixed(name.clone(), tag, *n);
                }
                let strict_fields: &[bool] = match c {
                    Ctor::Data { strict_fields, .. } => strict_fields,
                    _ => &[],
                };
                let mut binds = Vec::new();
                let fs: Vec<E> = fields
                    .into_iter()
                    .enumerate()
                    .map(|(i, f)| {
                        if strict_fields.get(i).copied().unwrap_or(false) {
                            self.delay_strict(f, &mut binds)
                        } else {
                            self.delay(f, &mut binds)
                        }
                    })
                    .collect();
                wrap(binds, con(tag, name, fs))
            }
        }
    }

    fn build_unboxed_con(&mut self, c: &Ctor, fields: Vec<E>) -> E {
        match c {
            Ctor::Bool(b) => bool_lit(*b),
            Ctor::Unit => unit(),
            Ctor::Identity | Ctor::Boxed => fields.into_iter().next().unwrap_or_else(unit),
            _ => {
                let (tag, name) = c.heap().unwrap_or((0, String::new()));
                let mut binds = Vec::new();
                let fs: Vec<E> = fields
                    .into_iter()
                    .map(|f| {
                        if is_unlifted_con_expr(&f) {
                            self.delay_strict(f, &mut binds)
                        } else {
                            self.delay(f, &mut binds)
                        }
                    })
                    .collect();
                wrap(binds, make_con(tag, name, fs))
            }
        }
    }

    fn utuple_state_mask(&self, ue: &CstNode, len: usize) -> Vec<bool> {
        self.info
            .types
            .get(&key(ue))
            .map(|ty| {
                let (head, args) = ty.spine();
                if matches!(head, Ty::Con(c) if c.starts_with("_UTuple")) && args.len() == len {
                    args.iter().map(|t| is_state_token_ty(t)).collect()
                } else {
                    vec![false; len]
                }
            })
            .unwrap_or_else(|| vec![false; len])
    }

    fn wrap_state_effects(&mut self, state_exprs: Vec<E>, body: E) -> E {
        state_exprs.into_iter().rev().fold(body, |acc, st| {
            if matches!(st, E::UnitLit) {
                acc
            } else {
                let name = self.fresh("_st");
                let_strict(name, force(st), acc)
            }
        })
    }

    fn ctor_apply(&mut self, c: &Ctor, args: Vec<E>) -> E {
        let ar = c.arity();
        if args.len() >= ar {
            let mut args = args;
            let rest = args.split_off(ar);
            let v = self.build_con(c, args);
            return self.call_value(v, rest);
        }
        let f = self.ctor_fn(c);
        let mut binds = Vec::new();
        let sup: Vec<E> = args
            .into_iter()
            .map(|a| self.delay(a, &mut binds))
            .collect();
        let r = self.pap(&f, ar, sup);
        wrap(binds, r)
    }

    /// A function that builds constructor `c` from its fields.
    fn ctor_fn(&mut self, c: &Ctor) -> String {
        let name = match c {
            Ctor::Data { sym, .. } => format!("_hs_mk_{sym}"),
            _ => format!("_hs_mk_{}", c.heap().map_or(String::new(), |(_, ir)| ir)),
        };
        if self.out.made.insert(name.clone()) {
            let params: Vec<String> = (0..c.arity()).map(|i| format!("f{i}")).collect();
            let body = self.build_con(c, params.iter().map(var).collect());
            self.out
                .funcs
                .push(simple_fn(name.clone(), false, params, body));
        }
        name
    }

    // -- builtins --------------------------------------------------------------

    /// A reserved builtin applied to its arguments.
    fn prim_apply(&mut self, raw: &str, args: Vec<E>) -> R<E> {
        let name = raw.trim_start_matches("prim'");
        let ar = prim_arity(name).ok_or_else(|| format!("unknown builtin '{raw}'"))?;
        if args.len() >= ar {
            let mut args = args;
            let rest = args.split_off(ar);
            let v = self.prim_body(name, args)?;
            return Ok(self.call_value(v, rest));
        }
        let f = self.prim_fn(name)?;
        let mut binds = Vec::new();
        let sup: Vec<E> = args
            .into_iter()
            .map(|a| self.delay(a, &mut binds))
            .collect();
        let r = self.pap(&f, ar, sup);
        Ok(wrap(binds, r))
    }

    fn prim_fn(&mut self, name: &str) -> R<String> {
        let f = format!("_hs_prim_{name}");
        if self.out.made.insert(f.clone()) {
            let ar = prim_arity(name).unwrap_or(0);
            let params: Vec<String> = (0..ar).map(|i| format!("a{i}")).collect();
            let body = self.prim_body(name, params.iter().map(var).collect())?;
            self.out
                .funcs
                .push(simple_fn(f.clone(), false, params, body));
        }
        Ok(f)
    }

    /// The saturated builtin `name` (without `prim'`) on `args`.
    fn prim_body(&mut self, name: &str, args: Vec<E>) -> R<E> {
        let mut it = args.into_iter();
        let mut next = || it.next().unwrap_or(E::UnitLit);
        if name == "sameObject" {
            let a = next();
            let b = next();
            return Ok(prim(PrimOp::Eq, vec![a, b]));
        }
        if let Some(op) = binop(name) {
            let a = force(next());
            let b = force(next());
            // The operands of `sameIORef` are references, which have no integer kind.
            let kind = if name == "sameIORef" {
                IntKind::Unresolved
            } else {
                IntKind::Wrap64
            };
            return Ok(prim_of_kind(op, kind, vec![a, b]));
        }
        if let Some(op) = unop(name) {
            return Ok(prim_w64(op, vec![force(next())]));
        }
        if let Some(e) = exact_prim(&mut self.out.exact_names, name, &mut next) {
            return Ok(e);
        }
        if let Some((op, ty)) = fixed_prim(name) {
            let a = next();
            return Ok(match op.arity() {
                1 => fixed_unop(op, ty, force(a)),
                _ => self.fixed_binop(op, ty, a, next()),
            });
        }
        if let Some(h) = io_helper(name) {
            if let Some(e) = HOST_IO.iter().find(|e| e.helper == h) {
                self.out.host_io.insert(e.helper);
            }
            let ar = prim_arity(name).unwrap_or(0);
            let mut binds = Vec::new();
            let caps: Vec<E> = (0..ar).map(|_| next()).collect::<Vec<_>>();
            let caps: Vec<E> = caps
                .into_iter()
                .map(|a| self.delay(a, &mut binds))
                .collect();
            return Ok(wrap(binds, closure(h, caps)));
        }
        Ok(match name {
            // The result has the same representation as the argument.
            "ord" | "chr" | "floatToDouble" | "intToInt" => force(next()),
            "error" | "raiseUserError" => {
                let mut binds = Vec::new();
                let m = self.delay(next(), &mut binds);
                let kind = match name {
                    "error" => Failure::ErrorCall,
                    _ => Failure::UserError,
                };
                wrap(binds, kind.throw(vec![m]))
            }
            "raiseDivideByZero" => Failure::DivideByZero.throw(Vec::new()),
            "raiseOverflow" => Failure::Overflow.throw(Vec::new()),
            "raiseUnderflow" => Failure::Underflow.throw(Vec::new()),
            "raiseRatioZeroDenominator" => Failure::RatioZeroDenominator.throw(Vec::new()),
            // Throws the value itself, with no closure of an action.
            "throw" => throw_expr(force(next())),
            "strPack" => {
                let s = next();
                if let Some(text) = literal_text(&s) {
                    return Ok(str_lit(text));
                }
                let mut binds = Vec::new();
                let s = self.delay(s, &mut binds);
                wrap(binds, app("_hs_list_to_str", vec![str_lit(""), s]))
            }
            // The dictionary of `Typeable` is the `TypeRep`.
            "typeRep" => force(next()),
            "typeName" => app("_hs_type_name", vec![force(next())]),
            "typeEq" => {
                let t = force(next());
                app("_hs_type_eq", vec![t, force(next())])
            }
            "seq" => {
                let a = next();
                let b = next();
                let t = self.fresh("_seq");
                let_strict(t, force(a), b)
            }
            "bytesLen" => prim(PrimOp::BytesLen, vec![force(next())]),
            "bytesGet" => {
                let b = force(next());
                let i = force(next());
                prim(PrimOp::BytesGet, vec![b, i])
            }
            "bytesGetU32" => {
                let b = force(next());
                let i = force(next());
                prim(PrimOp::BytesGetU32, vec![b, i])
            }
            "arrayLen" => prim(PrimOp::ArrayLen, vec![force(next())]),
            "arrayGet" => {
                let a = force(next());
                let i = force(next());
                prim(PrimOp::ArrayGet, vec![a, i])
            }
            // Copies one element at once, without evaluating it (ADR 0205).
            "arrayCopyOne" => {
                let [dst, i, src, j] = [(); 4].map(|()| force(next()));
                let x = self.fresh("_x");
                let done = self.fresh("_u");
                let set = prim(PrimOp::ArraySet, vec![dst, i, var(x.clone())]);
                let_in(
                    x,
                    prim(PrimOp::ArrayGet, vec![src, j]),
                    let_in(done, set, unit()),
                )
            }
            "runIO" => call_closure(force(next()), vec![unit()]),
            "unsafeCoerce" => next(),
            _ => return Err(format!("unknown builtin 'prim'{name}'")),
        })
    }

    /// A binary operation of a fixed-width type. The operands are in the canonical form of
    /// the type, and so is the result.
    fn fixed_binop(&mut self, op: FixedOp, ty: FixedInt, a: E, b: E) -> E {
        let unsigned = ty.is_unsigned_64();
        let pick = |signed_op, unsigned_op| if unsigned { unsigned_op } else { signed_op };
        let (prim_op, wraps) = match op {
            FixedOp::Add => (PrimOp::Add, true),
            FixedOp::Sub => (PrimOp::Sub, true),
            FixedOp::Mul => (PrimOp::Mul, true),
            FixedOp::Shl => (PrimOp::Shl, true),
            FixedOp::Shr => (pick(PrimOp::AShr, PrimOp::LShr), false),
            FixedOp::And => (PrimOp::BitAnd, false),
            FixedOp::Or => (PrimOp::BitOr, false),
            FixedOp::Xor => (PrimOp::BitXor, false),
            FixedOp::Eq => (PrimOp::Eq, false),
            FixedOp::Ne => (PrimOp::Ne, false),
            FixedOp::Lt => (pick(PrimOp::Lt, PrimOp::ULt), false),
            FixedOp::Le => (pick(PrimOp::Le, PrimOp::ULe), false),
            FixedOp::Gt => (pick(PrimOp::Gt, PrimOp::UGt), false),
            FixedOp::Ge => (pick(PrimOp::Ge, PrimOp::UGe), false),
            _ => return self.division(op, ty, a, b),
        };
        let r = prim_w64(prim_op, vec![force(a), force(b)]);
        if wraps { normalize(ty, r) } else { r }
    }

    /// `quot`, `rem`, `div`, or `mod`. A divisor of zero, and a quotient that the type cannot
    /// represent, throw. A literal divisor other than 0 and -1 needs no check.
    fn division(&mut self, op: FixedOp, ty: FixedInt, a: E, b: E) -> E {
        let safe = matches!(b, E::IntLit(i) if i != 0 && (i != -1 || !ty.signed));
        if safe {
            let a_name = self.fresh("_n");
            return match op {
                FixedOp::Div | FixedOp::Mod if ty.signed => let_strict(
                    a_name.clone(),
                    force(a),
                    self.quotient(op, ty, var(a_name), b),
                ),
                _ => self.quotient(op, ty, force(a), b),
            };
        }
        let n = self.fresh("_n");
        let d = self.fresh("_d");
        let is = |v: &String, i: i64| prim_w64(PrimOp::Eq, vec![var(v), int(i)]);
        let by_zero = |rest| if_else(is(&d, 0), Failure::DivideByZero.throw(Vec::new()), rest);
        let quotient = self.quotient(op, ty, var(&n), var(&d));
        // GHC evaluates the dividend after the check for zero.
        let body = if ty.signed {
            let by_minus_one = match op {
                FixedOp::Rem | FixedOp::Mod => int(0),
                _ => if_else(
                    is(&n, ty.min_value()),
                    Failure::Overflow.throw(Vec::new()),
                    prim_w64(PrimOp::Neg, vec![var(&n)]),
                ),
            };
            if is_atomic(&a) {
                // One unsigned comparison finds both 0 and -1.
                let above = prim_w64(PrimOp::Add, vec![var(&d), int(1)]);
                if_else(
                    prim(PrimOp::ULt, vec![above, int(2)]),
                    by_zero(let_strict(n.clone(), force(a.clone()), by_minus_one)),
                    let_strict(n.clone(), force(a), quotient),
                )
            } else {
                let checked = if_else(is(&d, -1), by_minus_one, quotient);
                by_zero(let_strict(n.clone(), force(a), checked))
            }
        } else {
            by_zero(let_strict(n.clone(), force(a), quotient))
        };
        let_strict(d.clone(), force(b), body)
    }

    /// The division of two values that are evaluated, by a divisor that needs no check.
    fn quotient(&mut self, op: FixedOp, ty: FixedInt, a: E, b: E) -> E {
        let (div, rem) = if ty.is_unsigned_64() {
            (PrimOp::UDiv, PrimOp::UMod)
        } else {
            (PrimOp::Div, PrimOp::Mod)
        };
        let floors = ty.signed && matches!(op, FixedOp::Div | FixedOp::Mod);
        if !floors {
            let is_quotient = matches!(op, FixedOp::Quot | FixedOp::Div);
            return prim(if is_quotient { div } else { rem }, vec![a, b]);
        }
        // The remainder of the truncating division is moved to the sign of the divisor.
        let r = self.fresh("_r");
        let moves = |r: E, b: &E| match b {
            E::IntLit(i) if *i > 0 => prim_w64(PrimOp::Lt, vec![r, int(0)]),
            E::IntLit(_) => prim_w64(PrimOp::Gt, vec![r, int(0)]),
            _ => if_else(
                prim_w64(PrimOp::Eq, vec![r.clone(), int(0)]),
                E::BoolLit(false),
                prim_w64(
                    PrimOp::Lt,
                    vec![prim(PrimOp::BitXor, vec![r, b.clone()]), int(0)],
                ),
            ),
        };
        let test = moves(var(&r), &b);
        if op == FixedOp::Mod {
            let moved = prim_w64(PrimOp::Add, vec![var(&r), b.clone()]);
            return let_strict(
                r.clone(),
                prim(rem, vec![a, b]),
                if_else(test, moved, var(&r)),
            );
        }
        let q = self.fresh("_q");
        let moved = prim_w64(PrimOp::Sub, vec![var(&q), int(1)]);
        let rest = prim_w64(
            PrimOp::Sub,
            vec![a.clone(), prim_w64(PrimOp::Mul, vec![var(&q), b.clone()])],
        );
        let body = let_strict(r, rest, if_else(test, moved, var(&q)));
        let_strict(q, prim(div, vec![a, b]), body)
    }

    // -- dictionaries ----------------------------------------------------------

    fn class(&self, c: &str) -> R<&crate::types::ClassInfo> {
        self.prog
            .classes
            .get(c)
            .ok_or_else(|| format!("internal: unknown class '{c}'"))
    }

    fn instance(&self, i: usize) -> &InstInfo {
        &self.prog.instances[i]
    }

    /// The function of the default of method `m` of the class `class`.
    fn default_sym(&self, class: &str, m: &str) -> R<String> {
        self.prog
            .default_syms
            .get(&(class.to_owned(), m.to_owned()))
            .cloned()
            .ok_or_else(|| format!("internal: no symbol for the default of '{class}.{m}'"))
    }

    /// The function of method `m` that instance `i` defines.
    fn inst_method_sym(&self, i: usize, m: &str) -> R<String> {
        self.prog
            .inst_method_syms
            .get(&(i, m.to_owned()))
            .cloned()
            .ok_or_else(|| format!("internal: no symbol for method '{m}' of an instance"))
    }

    /// The function of method `m` that instance `i` defines, in a version of the instance, and
    /// its arity.
    fn method_function(&self, i: usize, version: Option<usize>, m: &str) -> R<(String, usize)> {
        let sym = self.inst_method_sym(i, m)?;
        let arity = || {
            let method = self.instance(i).methods.iter().find(|x| x.0 == m);
            method.map_or(0, |x| x.1)
        };
        let Some(v) = version else {
            return Ok((sym, arity()));
        };
        let by = self.prog.versions.instances.get(&i);
        Ok(match by.and_then(|vs| vs.get(v)?.by.get(m)) {
            Some(by) => by.clone(),
            None => (version_symbol(&sym, v), arity()),
        })
    }

    /// The version of the instance `inst` for the dictionaries `args`, and those that it takes.
    fn instance_version(&self, inst: usize, args: &[Dict]) -> Option<(usize, Vec<Dict>)> {
        let versions = self.prog.versions.instances.get(&inst);
        self.prog.version_for(versions, args)
    }

    /// `dicts` as arguments of a matcher or a builder.
    fn dict_args(&mut self, dicts: &[Dict], binds: &mut Vec<Bind>) -> R<Vec<E>> {
        dicts
            .iter()
            .map(|d| {
                let e = self.dict_expr(d)?;
                Ok(self.delay(e, binds))
            })
            .collect()
    }

    fn dict_expr(&mut self, d: &Dict) -> R<E> {
        Ok(match d {
            Dict::Inst { inst, args } => {
                let sym = self.instance(*inst).sym.clone();
                let (sym, args) = match self.instance_version(*inst, args) {
                    Some((v, rest)) => (version_symbol(&sym, v), rest),
                    None => (sym, args.clone()),
                };
                let a = args
                    .iter()
                    .map(|x| self.dict_expr(x))
                    .collect::<R<Vec<_>>>()?;
                let mut binds = Vec::new();
                let a: Vec<E> = a.into_iter().map(|x| self.delay(x, &mut binds)).collect();
                wrap(binds, app(sym, a))
            }
            Dict::Param(n) => match self.rec_dicts.iter().rev().find(|(m, _)| m == n) {
                Some((_, e)) => e.clone(),
                None => var(n.clone()),
            },
            Dict::Rec { name, dict } => return self.rec_dict(name, dict),
            Dict::Super { dict, class, index } => {
                let inner = self.dict_expr(dict)?;
                force(self.select(inner, class, *index)?)
            }
            Dict::Symbol(s) => {
                let mut binds = Vec::new();
                let text = self.delay(str_list(s), &mut binds);
                let name = dict_ctor_name(crate::infer::kinds::KNOWN_SYMBOL);
                wrap(binds, con(ctor_hash(&name), name, vec![text]))
            }
            Dict::Natural(digits) => {
                let name = dict_ctor_name(crate::infer::kinds::KNOWN_NAT);
                let value = exact_lit(&IntConst::parse(digits))?;
                con(ctor_hash(&name), name, vec![value])
            }
        })
    }

    /// The dictionary `dict`, which refers to itself as `name` (ADR 0221). Without dictionary
    /// parameters it is a global, built once; else each evaluation of the expression builds it.
    fn rec_dict(&mut self, name: &str, dict: &Dict) -> R<E> {
        if !dict.is_closed(&mut vec![name]) {
            let v = self.fresh("_rec");
            self.rec_dicts.push((name.to_owned(), var(v.clone())));
            let e = self.dict_expr(dict);
            self.rec_dicts.pop();
            return Ok(let_rec(
                vec![(v.clone(), CycleMode::Blackhole, force(e?))],
                var(v),
            ));
        }
        if let Some((_, sym)) = self.closed_rec_dicts.iter().find(|(d, _)| d == dict) {
            return Ok(app(sym.clone(), Vec::new()));
        }
        let sym = derived_symbol(self.msym, &format!("dict{}", self.closed_rec_dicts.len()));
        self.closed_rec_dicts.push((dict.clone(), sym.clone()));
        self.rec_dicts
            .push((name.to_owned(), app(sym.clone(), Vec::new())));
        let e = self.dict_expr(dict);
        self.rec_dicts.pop();
        self.caf_candidate(
            &sym,
            format_args!("dictionary {}", self.closed_rec_dicts.len()),
        );
        self.push_fn(sym.clone(), Vec::new(), e?);
        Ok(app(sym, Vec::new()))
    }

    /// Field `idx` of a dictionary of class `class`.
    fn select(&mut self, d: E, class: &str, idx: usize) -> R<E> {
        let ci = self.class(class)?;
        let n = ci.supers.len() + ci.methods.len();
        let name = dict_ctor_name(class);
        let fs: Vec<String> = (0..n).map(|i| format!("_df{i}")).collect();
        let body = var(fs[idx].clone());
        Ok(case_expr(
            force(d),
            vec![alt(ctor_hash(&name), &name, fs, body)],
            None,
        ))
    }

    /// Method `m` of class `class` from dictionary `d`, applied to `args`.
    fn method(&mut self, class: &str, m: &str, d: &Dict, args: Vec<E>) -> R<E> {
        self.method_with_dicts(class, m, d, &[], args)
    }

    /// The dictionaries `dicts` of `InstInfo::default_dicts` in the instance with the
    /// dictionary `own`, for a method that gets the dictionaries `extra`.
    fn default_dicts(&mut self, dicts: &[Dict], own: E, extra: Vec<E>) -> R<Vec<E>> {
        let outer = self.rec_dicts.len();
        self.rec_dicts.push((OWN_DICT.to_owned(), own));
        let extra = extra.into_iter().enumerate();
        self.rec_dicts
            .extend(extra.map(|(i, e)| (format!("_mctx{i}"), e)));
        let r = self.dict_exprs(dicts);
        self.rec_dicts.truncate(outer);
        r
    }

    fn method_with_dicts(
        &mut self,
        class: &str,
        m: &str,
        d: &Dict,
        extra_dicts: &[Dict],
        args: Vec<E>,
    ) -> R<E> {
        let ci = self.class(class)?.clone();
        let mi = ci
            .method_index(m)
            .ok_or_else(|| format!("internal: '{m}' is not a method of '{class}'"))?;
        let extra = extra_dicts
            .iter()
            .map(|x| self.dict_expr(x))
            .collect::<R<Vec<_>>>()?;
        let inside = self.prog.inside_newtypes(d);
        let d = inside.as_ref().unwrap_or(d);
        if let Dict::Inst { inst, args: dargs } = d {
            let ii = self.instance(*inst).clone();
            if let Some((_, _, alias)) = ii.methods.iter().find(|x| x.0 == m) {
                if let Some(pn) = alias
                    && let Some(par) = prim_arity(pn.trim_start_matches("prim'"))
                    && args.len() >= par
                {
                    return self.prim_apply(pn, args);
                }
                let (version, dargs) = match self.instance_version(*inst, dargs) {
                    Some((v, rest)) => (Some(v), rest),
                    None => (None, dargs.clone()),
                };
                let (sym, arity) = self.method_function(*inst, version, m)?;
                let mut ctx = self.dict_exprs(&dargs)?;
                ctx.extend(extra);
                return Ok(self.call_known(&sym, ctx, args, arity));
            }
            if self.prog.shares_default(*inst, m) {
                return Ok(self.call_known(&self.inst_method_sym(*inst, m)?, extra, args, 0));
            }
            let signed = ii.default_dicts.get(m);
            // With a context, the dictionary has the method applied to all that it needs.
            if let Some(default) = ci.default_of(m)
                && ii.via.is_none()
                && (signed.is_none() || dargs.is_empty())
            {
                let sym = self.default_sym(class, m)?;
                let de = self.dict_expr(d)?;
                let mut ctx = vec![de.clone()];
                match signed {
                    None => ctx.extend(extra),
                    Some(dicts) => ctx.extend(self.default_dicts(dicts, de, extra)?),
                }
                return Ok(self.call_known(&sym, ctx, args, default.arity));
            }
        }
        let de = self.dict_expr(d)?;
        let f = self.select(de, class, ci.supers.len() + mi)?;
        let mut all_args = extra;
        all_args.extend(args);
        Ok(self.call_value(f, all_args))
    }
}

/// The value of `values` whose index is `first` less than the variable `i`.
fn pick(i: &str, first: i64, values: &[E]) -> E {
    if let [value] = values {
        return value.clone();
    }
    let (low, high) = values.split_at(values.len() / 2);
    let middle = first + low.len() as i64;
    if_else(
        prim_w64(PrimOp::Lt, vec![var(i), int(middle)]),
        pick(i, first, low),
        pick(i, middle, high),
    )
}

impl Lw<'_> {
    fn dict_exprs(&mut self, dicts: &[Dict]) -> R<Vec<E>> {
        dicts.iter().map(|d| self.dict_expr(d)).collect()
    }

    // -- names -------------------------------------------------------------------

    /// The occurrence `n` applied to `args`.
    fn occ_apply(&mut self, n: &CstNode, args: Vec<E>) -> R<E> {
        let o = self.occ(n)?.clone();
        if o.module == "GHC.Exts" && matches!(o.name.as_str(), "tagToEnum#" | "dataToTag#") {
            return self.enum_tag(&o, args).map_err(|e| located(n, &e));
        }
        if let Some(e) = self.coercion(&o, &args).map_err(|e| located(n, &e))? {
            return Ok(e);
        }
        self.occ_apply_occ(&o, args)
    }

    /// `tagToEnum#` or `dataToTag#`, which need the type at the use (ADR 0204).
    fn enum_tag(&mut self, o: &Occ, args: Vec<E>) -> R<E> {
        let name = &o.name;
        let to_enum = name == "tagToEnum#";
        let Some(arg) = args.into_iter().next() else {
            return Err(format!("'{name}' must be applied to an argument"));
        };
        let (from, to) =
            o.ty.as_fun()
                .ok_or("internal: a tag function has no arrow")?;
        let ty = if to_enum { to } else { from };
        let ctors = self
            .ctors_of(ty)
            .filter(|cs| !to_enum || cs.iter().all(|c| c.arity() == 0))
            .ok_or_else(|| {
                let (place, kind) = if to_enum {
                    ("result", "an enumeration")
                } else {
                    ("argument", "a data type")
                };
                format!("the {place} type of '{name}' must be known to be {kind}, but it is '{ty}'")
            })?;
        if to_enum {
            let i = self.fresh("_i");
            let values: Vec<E> = ctors
                .iter()
                .map(|c| self.build_con(c, Vec::new()))
                .collect();
            return Ok(let_strict(i.clone(), force(arg), pick(&i, 0, &values)));
        }
        if let [Ctor::Bool(first), _] = ctors[..] {
            let tag = |b: bool| int(i64::from(b != first));
            return Ok(if_else(force(arg), tag(true), tag(false)));
        }
        let mut alts = Vec::new();
        for (i, c) in ctors.iter().enumerate() {
            let (tag, name) = c.heap().ok_or("internal: a constructor without a tag")?;
            let fields = (0..c.arity()).map(|_| self.fresh("_p")).collect();
            alts.push(alt(tag, &name, fields, int(i as i64)));
        }
        Ok(case_expr(force(arg), alts, None))
    }

    /// The constructors of the data type `ty`, in declaration order.
    fn ctors_of(&self, ty: &Ty) -> Option<Vec<Ctor>> {
        let name = ty.head_con()?;
        let of_type = |c: &&Arc<crate::infer::CtorInfo>| c.type_name == name && !c.is_newtype;
        let first = self.prog.ctors.values().find(of_type)?;
        let ctor = |n: &String| self.ctor(&first.module, n).ok();
        first.siblings.iter().map(ctor).collect()
    }

    fn occ_apply_occ(&mut self, o: &Occ, args: Vec<E>) -> R<E> {
        match &o.resolved {
            Resolved::Local => {
                let v = self.lookup_local(&o.name)?;
                Ok(if let Some(f) = self.local_fns.get(&v) {
                    // A use in the group of the function passes on its dictionaries.
                    let mut all: Vec<E> = if o.dicts.is_empty() {
                        f.dicts.iter().map(var).collect()
                    } else {
                        o.dicts
                            .iter()
                            .map(|d| self.dict_expr(d))
                            .collect::<R<_>>()?
                    };
                    all.extend(args);
                    self.call_local_fn(v, all)
                } else {
                    let mut all = self.dict_exprs(&o.dicts)?;
                    all.extend(args);
                    self.call_value(var(v), all)
                })
            }
            Resolved::Global(ValKind::Ctor) => {
                let c = self.ctor(&o.module, &o.name)?;
                let mut all = self.dict_exprs(&o.dicts)?;
                all.extend(args);
                Ok(self.ctor_apply(&c, all))
            }
            Resolved::Global(ValKind::Fn { sym, arity }) => {
                if o.module == "GHC.Exts" && o.name == "inline" && !args.is_empty() {
                    let mut args = args;
                    let first = args.remove(0);
                    if let Some(target) = extract_inline_target(&first) {
                        self.out.forced_inline.insert(target);
                    }
                    return Ok(self.call_value(first, args));
                }
                if o.module == "Prelude" && o.name == "seq" && args.len() >= 2 {
                    let mut args = args;
                    let rest = args.split_off(2);
                    let v = self.prim_body("seq", args)?;
                    return Ok(self.call_value(v, rest));
                }
                if o.module == "Prelude"
                    && matches!(o.name.as_str(), "&&" | "||")
                    && args.len() == 2
                {
                    // The second operand stays in the tail position of the branch (ADR 0295).
                    let mut args = args.into_iter();
                    let (Some(first), Some(second)) = (args.next(), args.next()) else {
                        unreachable!()
                    };
                    return Ok(if o.name == "&&" {
                        if_else(force(first), second, E::BoolLit(false))
                    } else {
                        if_else(force(first), E::BoolLit(true), second)
                    });
                }
                if o.module == "Prelude"
                    && o.name == "fromIntegral"
                    && let [from, to] = &o.dicts[..]
                    && let Some(r) = self.convert_number(from, to, &args)?
                {
                    return Ok(r);
                }
                let dicts: Vec<Dict> = if o.dicts.is_empty() && o.module == self.module {
                    // A recursive call of an overloaded binding without a signature
                    // passes the binding's own dictionary parameters.
                    let own = self.version.as_ref().map(|(_, own)| own);
                    let dict = |p: &String| {
                        let known = own.and_then(|own| own.get(p)).cloned();
                        known.unwrap_or_else(|| Dict::Param(p.clone()))
                    };
                    let params = self.info.binding_dicts.get(&o.name);
                    params.into_iter().flatten().map(dict).collect()
                } else {
                    o.dicts.clone()
                };
                let versions = self.prog.versions.functions.get(sym);
                let (sym, arity, dicts) = match self.prog.version_for(versions, &dicts) {
                    Some((i, rest)) => match versions.and_then(|vs| vs[i].by.get(&o.name)) {
                        Some((by, arity)) => (by.clone(), *arity, rest),
                        None => (version_symbol(sym, i), *arity, rest),
                    },
                    None => (sym.clone(), *arity, dicts),
                };
                let dicts = self.dict_exprs(&dicts)?;
                Ok(self.call_known(&sym, dicts, args, arity))
            }
            Resolved::Global(ValKind::Method { class }) => {
                let d = o
                    .dicts
                    .first()
                    .ok_or_else(|| format!("internal: method '{}' without dictionary", o.name))?;
                self.method_with_dicts(class, &o.name, d, &o.dicts[1..], args)
            }
            Resolved::Global(ValKind::Prim) => {
                let mut all = self.dict_exprs(&o.dicts)?;
                all.extend(args);
                self.prim_apply(&o.name, all)
            }
        }
    }

    /// `fromIntegral` from a type with the `Integral` dictionary `from` to one with the `Num`
    /// dictionary `to`, when both types are known. An `Int` or a fixed-width integer becomes
    /// another number of 64 bits without an `Integer` between them (ADR 0175).
    fn convert_number(&mut self, from: &Dict, to: &Dict, args: &[E]) -> R<Option<E>> {
        let (Some(source), Some(target)) = (self.dict_type(from), self.dict_type(to)) else {
            return Ok(None);
        };
        let raw = |name: &str| match name {
            "Prelude.Int" => Some(FixedInt::INT),
            _ => FixedInt::from_type_name(name),
        };
        if let Some(source) = raw(source) {
            let unsigned = source.is_unsigned_64();
            let function = match target {
                "Prelude.Double" if unsigned => Some("prim'wordBitsToDouble"),
                "Prelude.Float" if unsigned => Some("prim'wordBitsToFloat"),
                "Prelude.Float" => Some("prim'intToFloat"),
                _ => None,
            };
            if let Some(f) = function {
                return self.prelude_call(f, Vec::new(), args.to_vec()).map(Some);
            }
            let builtin = match target {
                "Prelude.Int" => Some("prim'intToInt".to_owned()),
                "Prelude.Double" => Some("prim'intToDouble".to_owned()),
                _ => raw(target).map(|_| {
                    let short = target.rsplit('.').next().unwrap_or(target);
                    format!("prim'narrow{short}")
                }),
            };
            if let Some(b) = builtin {
                return self.prim_apply(&b, args.to_vec()).map(Some);
            }
        }
        let Some((x, rest)) = args.split_first() else {
            return Ok(None);
        };
        let exact =
            self.method_with_dicts("Prelude.Integral", "toInteger", from, &[], vec![x.clone()])?;
        let r = self.method_with_dicts("Prelude.Num", "fromInteger", to, &[], vec![exact])?;
        Ok(Some(self.call_value(r, rest.to_vec())))
    }

    /// The type constructor at the head of the instance that `d` names.
    fn dict_type(&self, d: &Dict) -> Option<&str> {
        match d {
            Dict::Inst { inst, .. } => self.prog.instances[*inst].head_con(),
            _ => None,
        }
    }

    /// A function of the Prelude used by desugaring.
    fn prelude_call(&mut self, name: &str, dicts: Vec<E>, args: Vec<E>) -> R<E> {
        self.lib_call("Prelude", name, dicts, args)
    }

    /// A function that the library module `module` exports, used by desugaring.
    fn lib_call(&mut self, module: &str, name: &str, dicts: Vec<E>, args: Vec<E>) -> R<E> {
        let v = self
            .prog
            .ifaces
            .get(module)
            .and_then(|i| i.values.get(name))
            .ok_or_else(|| format!("internal: {module} lacks '{name}'"))?;
        match &v.kind {
            ValKind::Fn { sym, arity } => {
                let (sym, arity) = (sym.clone(), *arity);
                Ok(self.call_known(&sym, dicts, args, arity))
            }
            _ => Err(format!("internal: Prelude '{name}' is not a function")),
        }
    }

    // -- expressions -------------------------------------------------------------

    fn expr(&mut self, e: &CstNode) -> R<E> {
        let oe = e.child_rule("OpExpr").ok_or("empty expression")?;
        self.op_expr(oe)
    }

    fn op_expr(&mut self, oe: &CstNode) -> R<E> {
        let nts = oe.child_rules("NegTerm");
        let ops = op_nodes(oe);
        if let [nt] = nts[..]
            && ops.is_empty()
            && !is_negated(nt)
        {
            return self.app_expr(nt.child_rule("AppExpr").ok_or("empty term")?);
        }
        let neg: Vec<bool> = nts.iter().map(|nt| is_negated(nt)).collect();
        let tree = resolve_ops(&neg, &op_fixities_of(&ops, |o| self.op_fixity(o))?)?;
        self.op_tree(&tree, &nts, &ops)
    }

    fn op_fixity(&self, op: &CstNode) -> R<Fixity> {
        let fixity = self.info.fixities.get(&key(op)).copied();
        fixity.ok_or_else(|| format!("internal: '{}' has no fixity", op_text(op)))
    }

    fn op_tree(&mut self, t: &OpTree, nts: &[&CstNode], ops: &[&CstNode]) -> R<E> {
        match t {
            OpTree::Term(i) => {
                let ae = nts[*i].child_rule("AppExpr").ok_or("empty term")?;
                self.app_expr(ae)
            }
            OpTree::Neg(i, inner) => self.negation(nts[*i], inner, nts, ops),
            OpTree::Op(l, i, r) => {
                let a = self.op_tree(l, nts, ops)?;
                let b = self.op_tree(r, nts, ops)?;
                let b = self.quantified(|| key(ops[*i]), b);
                self.occ_apply(ops[*i], vec![a, b])
            }
        }
    }

    /// The negation of `inner` by the `-` of `nt`.
    fn negation(
        &mut self,
        nt: &CstNode,
        inner: &OpTree,
        nts: &[&CstNode],
        ops: &[&CstNode],
    ) -> R<E> {
        let lit = self.info.lits.get(&key(nt)).cloned();
        if let OpTree::Term(_) = inner
            && let Some(lt) = &lit
            && !matches!(lt, LitTy::Dict(_))
            && let Some(ae) = nt.child_rule("AppExpr")
            && let Some(c) = direct_num_lit(ae, lt)
        {
            return self.num_lit(c.negate(), lt).map_err(|e| located(nt, &e));
        }
        let e = self.op_tree(inner, nts, ops)?;
        let Some(lt) = lit else {
            return Ok(match e {
                E::IntLit(i) => int(i.wrapping_neg()),
                _ => prim(PrimOp::Neg, vec![force(e)]),
            });
        };
        Ok(match lt {
            LitTy::Int => match e {
                E::IntLit(i) => int(i.wrapping_neg()),
                _ => prim_w64(PrimOp::Neg, vec![force(e)]),
            },
            LitTy::Integer => exact::neg(&mut self.out.exact_names, force(e)),
            LitTy::Fixed(t) => normalize(t, prim_w64(PrimOp::Neg, vec![force(e)])),
            LitTy::Double | LitTy::Float => match e {
                E::FloatLit(f) => float_lit(-f),
                _ => prim(PrimOp::FNeg, vec![force(e)]),
            },
            LitTy::Rational => self.prelude_call("prim'negRational", Vec::new(), vec![e])?,
            LitTy::Dict(d) => self.method("Prelude.Num", "negate", &d, vec![e])?,
        })
    }

    fn app_expr(&mut self, ae: &CstNode) -> R<E> {
        if let Some(c) = ae.child_rule("CaseExpr") {
            return self.case_expr(c);
        }
        if let Some(d) = ae.child_rule("DoExpr") {
            return self.do_expr(d);
        }
        if let Some(l) = ae.child_rule("LetExpr") {
            let blk = l.child_rule("Block").ok_or("bad let")?;
            let body = l.child_rule("Expr").ok_or("bad let")?;
            let decls = blk.child_rules("LetDecl");
            return self.scoped_group(&decls, |s| s.expr(body));
        }
        if let Some(i) = ae.child_rule("IfExpr") {
            return self.if_expr(i);
        }
        if let Some(l) = ae.child_rule("LamExpr") {
            return self.lam_expr(l);
        }
        let ses = ae.child_rules("SimpleExpr");
        let (head, rest) = ses.split_first().ok_or("empty application")?;
        if rest.len() == 1
            && let Some(qn) = head.child_rule("QName")
            && head.child_rule("RecordBraces").is_none()
        {
            let o = self.occ(qn)?;
            if matches!(o.resolved, Resolved::Global(ValKind::Fn { .. }))
                && o.module == "Data.Text.Internal"
                && o.name == "pack"
                && let Some(s) = extract_str_lit_from_simple_expr(rest[0])?
            {
                return self.static_text_lit(&s);
            }
        }
        let args = rest
            .iter()
            .map(|a| {
                let e = self.simple_expr(a)?;
                Ok(self.quantified(|| key(a), e))
            })
            .collect::<R<Vec<_>>>()?;
        match head.child_rule("QName") {
            Some(qn) if head.child_rule("RecordBraces").is_none() => self.occ_apply(qn, args),
            _ => {
                let f = self.simple_expr(head)?;
                Ok(self.call_value(f, args))
            }
        }
    }

    /// The value `e` of the node `at`. It is a function of its dictionaries if the parameter or
    /// the field that takes it has a quantified type with constraints (ADR 0183).
    fn quantified(&mut self, at: impl FnOnce() -> Key, e: E) -> E {
        if self.info.quantified_args.is_empty() {
            return e;
        }
        match self.info.quantified_args.get(&at()) {
            Some(dicts) => self.make_lambda(dicts.clone(), e),
            None => e,
        }
    }

    /// The value that `fb` gives to a field.
    fn field_value(&mut self, fb: &CstNode) -> R<E> {
        let (at, e) = match fb.child_rule("Expr") {
            Some(e) => (e, self.expr(e)?),
            None => (fb, self.occ_apply(fb, Vec::new())?),
        };
        Ok(self.quantified(|| key(at), e))
    }

    fn simple_expr(&mut self, se: &CstNode) -> R<E> {
        let recs = se.child_rules("RecordBraces");
        if !recs.is_empty() {
            return self.record_expr(se, &recs);
        }
        self.simple_atom(se)
    }

    fn simple_atom(&mut self, se: &CstNode) -> R<E> {
        if let Some(name) = se.child_rule("ImplicitName") {
            let occ = self.occ(name)?;
            let d = occ
                .dicts
                .first()
                .ok_or("missing implicit parameter evidence")?
                .clone();
            return self.dict_expr(&d);
        }
        if se.child_rule("LazyPat").is_some() {
            return Err(format!(
                "unexpected lazy pattern in expression: '{}'",
                text(se)
            ));
        }
        if se.child_rule("BangPat").is_some() {
            return Err(format!(
                "unexpected bang pattern in expression: '{}'",
                text(se)
            ));
        }
        if let Some(lit) = se.child_rule("Literal") {
            return self.literal(lit);
        }
        if let Some(ue) = se.child_rule("UnboxedExpr") {
            return self.unboxed_expr(ue);
        }
        if let Some(be) = se.child_rule("BracketedExpr") {
            return self.bracketed(be);
        }
        if let Some(le) = se.child_rule("ListExpr") {
            return self.list_expr(le);
        }
        if let Some(qn) = se.child_rule("QName") {
            return self.occ_apply(qn, Vec::new());
        }
        Err(format!(
            "unexpected pattern syntax in an expression: '{}'",
            text(se)
        ))
    }

    fn unboxed_expr(&mut self, ue: &CstNode) -> R<E> {
        match parse_unboxed_expr(ue)? {
            UnboxedKind::Tuple(es) => {
                let mask = self.utuple_state_mask(ue, es.len());
                let mut state_exprs = Vec::new();
                let mut value_exprs = Vec::new();
                for (e, is_state) in es.into_iter().zip(mask) {
                    let lowered = self.expr(e)?;
                    if is_state {
                        state_exprs.push(lowered);
                    } else {
                        value_exprs.push(lowered);
                    }
                }
                let result = match value_exprs.len() {
                    0 => unit(),
                    1 => {
                        let e = value_exprs.into_iter().next().unwrap();
                        let ty = self.info.types.get(&key(ue));
                        if matches!(
                            &e,
                            E::Prim {
                                op: PrimOp::ArrayGet,
                                ..
                            }
                        ) {
                            // The read happens now, and does not evaluate the element.
                            e
                        } else if ty.is_some_and(is_nested_single) {
                            // Making the inner tuple runs now, and does not evaluate its field.
                            e
                        } else if ty.is_none_or(is_lazy_single) {
                            let mut binds = Vec::new();
                            let e = self.delay(e, &mut binds);
                            wrap(binds, e)
                        } else {
                            e
                        }
                    }
                    n => self.build_unboxed_con(&utuple_ctor(n), value_exprs),
                };
                Ok(self.wrap_state_effects(state_exprs, result))
            }
            UnboxedKind::Sum { total, index, expr } => {
                let e = self.expr(expr)?;
                Ok(self.build_unboxed_con(&usum_ctor(total, index), vec![e]))
            }
        }
    }

    fn is_text_isstring_dict(&self, d: &Dict) -> bool {
        self.is_isstring_dict_of(d, "Data.Text.Internal")
    }

    /// Whether `d` is the instance of `IsString` that `module` declares.
    fn is_isstring_dict_of(&self, d: &Dict, module: &str) -> bool {
        if let Dict::Inst { inst, args } = d
            && args.is_empty()
        {
            let ii = self.instance(*inst);
            return ii.class == "Data.String.IsString" && ii.module == module;
        }
        false
    }

    fn static_text_lit(&mut self, s: &[u32]) -> R<E> {
        let s = scalar_text(s);
        let key = (self.msym.to_owned(), s.clone());
        if let Some(fn_name) = self.out.text_lits.get(&key) {
            return Ok(app(fn_name.clone(), Vec::new()));
        }
        let idx = self.out.text_lits.len();
        let fn_name = derived_symbol(self.msym, &format!("text{idx}"));
        self.out.text_lits.insert(key, fn_name.clone());
        let text_ctor = self.ctor("Data.Text.Internal", "Text")?;
        let byte_len = s.len() as i64;
        let body = self.build_con(&text_ctor, vec![str_lit(&s), int(0), int(byte_len)]);
        self.out
            .funcs
            .push(simple_fn(fn_name.clone(), false, Vec::new(), body));
        Ok(app(fn_name, Vec::new()))
    }

    /// The address of the `bytes`. A string of the intermediate representation is UTF-8, so
    /// one with a byte above `0x7F` is converted, once (ADR 0204).
    fn addr_lit(&mut self, bytes: &[u32]) -> R<E> {
        let s = scalar_text(bytes);
        let addr_ctor = self.ctor("GHC.Exts", "Addr#")?;
        if s.is_ascii() {
            return Ok(self.build_con(&addr_ctor, vec![str_lit(s), unit(), int(0)]));
        }
        let key = (self.msym.to_owned(), s.clone());
        if let Some(fn_name) = self.out.addr_lits.get(&key) {
            return Ok(app(fn_name.clone(), Vec::new()));
        }
        let fn_name = derived_symbol(self.msym, &format!("addr{}", self.out.addr_lits.len()));
        self.out.addr_lits.insert(key, fn_name.clone());
        let len = int(bytes.len() as i64);
        let decoded = self.lib_call(
            "GHC.Exts",
            "prim'latin1Bytes",
            Vec::new(),
            vec![str_lit(s), len],
        )?;
        let b = self.fresh("_b");
        let addr = self.build_con(&addr_ctor, vec![var(&b), unit(), int(0)]);
        self.out.funcs.push(simple_fn(
            fn_name.clone(),
            false,
            Vec::new(),
            let_strict(b, force(decoded), addr),
        ));
        self.caf_candidate(&fn_name, "a string literal");
        Ok(app(fn_name, Vec::new()))
    }

    fn str_lit_expr(&mut self, s: &[u32], is_string: &Dict) -> R<E> {
        if self.is_text_isstring_dict(is_string) {
            self.static_text_lit(s)
        } else {
            let chars = self.string(s)?;
            self.method("Data.String.IsString", "fromString", is_string, vec![chars])
        }
    }

    /// The `String` of the code points. A long one is a constant that the program unpacks while
    /// it reads the list (ADR 0219).
    fn string(&mut self, s: &[u32]) -> R<E> {
        if s.len() <= INLINE_STRING_CHARS {
            return Ok(str_list(s));
        }
        let (unpack, bytes) = match s.iter().map(|&c| char::from_u32(c)).collect() {
            Some(utf8) => ("unpackLit", utf8),
            None => ("unpackLitWide", wide_text(s)),
        };
        self.lib_call(LITERAL_MODULE, unpack, Vec::new(), vec![str_lit(bytes)])
    }

    fn num_lit(&mut self, n: NumLit, ty: &LitTy) -> R<E> {
        if let Some(e) = n.value(ty)? {
            return Ok(e);
        }
        let LitTy::Dict(d) = ty else {
            return Err("internal: a numeric literal without a value".to_owned());
        };
        match n {
            NumLit::Int(i) => self.method("Prelude.Num", "fromInteger", d, vec![exact_lit(&i)?]),
            NumLit::Frac(f) => {
                self.method("Prelude.Fractional", "fromRational", d, vec![f.rational()?])
            }
        }
    }

    fn literal(&mut self, lit: &CstNode) -> R<E> {
        if let Some(i) = lit.child_rule("IntLit") {
            let raw = text(i);
            if raw.ends_with('#') {
                return Ok(int(parse_unboxed_int_lit(&raw)));
            }
            let ty = self.info.lits.get(&key(lit)).cloned();
            let ty = ty.ok_or("internal: no type for an integer literal")?;
            return self
                .num_lit(NumLit::Int(IntConst::parse(&raw)), &ty)
                .map_err(|e| located(lit, &e));
        }
        if let Some(f) = lit.child_rule("FloatLit") {
            let raw = text(f);
            if raw.ends_with('#') {
                return Ok(float_lit(parse_unboxed_float_lit(&raw)?));
            }
            let v = NumLit::Frac(FracConst::parse(&raw)?);
            let ty = self.info.lits.get(&key(lit)).cloned();
            return self
                .num_lit(v, &ty.unwrap_or(LitTy::Double))
                .map_err(|e| located(lit, &e));
        }
        if let Some(c) = lit.child_rule("CharLit") {
            return Ok(int(parse_hs_char(text(c).trim_end_matches('#'))?));
        }
        if let Some(s) = lit.child_rule("StrLit") {
            let is_addr = text(s).trim_end().ends_with('#');
            let text_val = str_lit_text(s)?;
            if is_addr && self.module == "Prelude" {
                return Ok(str_lit(scalar_text(&text_val)));
            }
            if is_addr {
                return self.addr_lit(&text_val);
            }
            if let Some(LitTy::Dict(d)) = self.info.lits.get(&key(lit)).cloned()
                && self.is_text_isstring_dict(&d)
            {
                return self.static_text_lit(&text_val);
            }
            let chars = self.string(&text_val)?;
            return match self.info.lits.get(&key(lit)).cloned() {
                Some(LitTy::Dict(d)) => {
                    self.method("Data.String.IsString", "fromString", &d, vec![chars])
                }
                Some(_) => Err("internal: a string literal of a numeric type".to_owned()),
                None => Ok(chars),
            };
        }
        Err(format!("unsupported literal '{}'", text(lit)))
    }

    fn bracketed(&mut self, be: &CstNode) -> R<E> {
        if let Some(ts) = be.child_rule("TupleSection") {
            let slots = ts.child_rules("TupleSlot");
            let mut binds = Vec::new();
            let mut params = Vec::new();
            let mut fields = Vec::with_capacity(slots.len());
            for sl in &slots {
                if let Some(e) = sl.child_rule("Expr") {
                    let ev = self.expr(e)?;
                    fields.push(self.delay(ev, &mut binds));
                } else {
                    let x = self.fresh("_tx");
                    params.push(x.clone());
                    fields.push(var(x));
                }
            }
            let body = self.build_con(&Ctor::Tuple(slots.len()), fields);
            return Ok(wrap(binds, self.make_lambda(params, body)));
        }
        let es = be.child_rules("Expr");
        let op = be
            .children
            .iter()
            .find(|c| (c.is_token && c.text.trim() == "$") || (!c.is_token && c.kind == "InfixOp"));
        if let Some(op) = op {
            let e = es.first().ok_or("bad section")?;
            let ev = self.expr(e)?;
            let op_first = be.children.iter().position(|c| std::ptr::eq(c, op))
                < be.children
                    .iter()
                    .position(|c| !c.is_token && c.kind == "Expr");
            if !op_first {
                return self.occ_apply(op, vec![ev]);
            }
            let mut binds = Vec::new();
            let ev = self.delay(ev, &mut binds);
            let x = self.fresh("_sx");
            let body = self.occ_apply(op, vec![var(x.clone()), ev])?;
            let lam = self.make_lambda(vec![x], body);
            return Ok(wrap(binds, lam));
        }
        match es.len() {
            0 => Ok(unit()),
            1 => self.expr(es[0]),
            n => {
                let fs = es.iter().map(|e| self.expr(e)).collect::<R<Vec<_>>>()?;
                Ok(self.build_con(&Ctor::Tuple(n), fs))
            }
        }
    }

    fn list_expr(&mut self, le: &CstNode) -> R<E> {
        let es = le.child_rules("Expr");
        let quals = le.child_rules("ListQual");
        if !quals.is_empty() {
            return self.list_comp(es[0], &quals);
        }
        let dots = le
            .children
            .iter()
            .position(|c| c.is_token && c.text.trim() == "..");
        let vals = es.iter().map(|e| self.expr(e)).collect::<R<Vec<_>>>()?;
        if let Some(dots) = dots {
            let is_expr = |c: &&CstNode| !c.is_token && c.kind == "Expr";
            let before = le.children[..dots].iter().filter(is_expr).count();
            let name = match (before, vals.len() - before) {
                (1, 0) => "enumFrom",
                (1, _) => "enumFromTo",
                (_, 0) => "enumFromThen",
                _ => "enumFromThenTo",
            };
            let d = self
                .info
                .enums
                .get(&key(le))
                .cloned()
                .ok_or("internal: no Enum dictionary for a sequence")?;
            return self.method("Prelude.Enum", name, &d, vals);
        }
        Ok(self.list_of(vals))
    }

    /// The list of `vals`. Each chunk of a long one ends in a variable bound to the next chunk,
    /// so that the depth does not grow with every element (ADR 0219).
    fn list_of(&mut self, mut vals: Vec<E>) -> E {
        let mut chunks = Vec::new();
        let mut tail = nil();
        while vals.len() > LIST_CHUNK {
            let last = vals.split_off((vals.len() - 1) / LIST_CHUNK * LIST_CHUNK);
            let chunk = self.list_chunk(last, tail);
            // Even a chunk of constants gets a binding: inside the one in front, it would be deep.
            let name = self.fresh("_t");
            tail = var(&name);
            chunks.push(Bind {
                name,
                value: force(chunk),
                strict: false,
                pure: false,
            });
        }
        let first = self.list_chunk(vals, tail);
        wrap(chunks, first)
    }

    /// The elements in front of `tail`, with their bindings around them.
    fn list_chunk(&mut self, vals: Vec<E>, tail: E) -> E {
        let mut binds = Vec::new();
        let items: Vec<E> = vals
            .into_iter()
            .map(|v| self.delay(v, &mut binds))
            .collect();
        let l = items.into_iter().rev().fold(tail, |acc, x| cons(x, acc));
        wrap(binds, l)
    }

    fn list_comp(&mut self, head: &CstNode, quals: &[&CstNode]) -> R<E> {
        let Some((q, rest)) = quals.split_first() else {
            let h = self.expr(head)?;
            return Ok(self.build_con(&Ctor::Cons, vec![h, nil()]));
        };
        if let Some(blk) = q.child_rule("Block") {
            let decls = blk.child_rules("LetDecl");
            return self.local_group(&decls, |s| s.list_comp(head, rest));
        }
        let es = q.child_rules("Expr");
        if es.len() == 2 {
            let src = self.expr(es[1])?;
            let pat = self.pat_expr(es[0])?;
            let pat = self.outermost(pat);
            let x = self.fresh("_gx");
            let inner =
                self.with_scope(|s| s.pat(&pat, &x, &nil(), &mut |s| s.list_comp(head, rest)))?;
            let f = self.make_lambda(vec![x], inner);
            return self.prelude_call("listConcatMap", Vec::new(), vec![f, src]);
        }
        let g = self.expr(es[0])?;
        let r = self.list_comp(head, rest)?;
        Ok(if_else(force(g), r, nil()))
    }

    fn if_expr(&mut self, ie: &CstNode) -> R<E> {
        let guards = ie.child_rules("GuardedCaseRhs");
        if !guards.is_empty() {
            return self.guards(
                &guards,
                &match_failure("Non-exhaustive guards in multi-way if"),
            );
        }
        let es = ie.child_rules("Expr");
        let c = self.expr(es[0])?;
        let a = self.expr(es[1])?;
        let b = self.expr(es[2])?;
        Ok(if_else(force(c), a, b))
    }

    /// Guards `| g1, g2, ... = e` tried in order, then `fail` (ADR 0136).
    fn guards(&mut self, gs: &[&CstNode], fail: &E) -> R<E> {
        let Some((g, rest)) = gs.split_first() else {
            return Ok(fail.clone());
        };
        let list = g
            .child_rule("GuardList")
            .map(|gl| gl.child_rules("Guard"))
            .unwrap_or_default();
        let body = g.child_rule("Expr").ok_or("bad guard")?;
        if rest.is_empty() {
            return self.lower_guard_list(&list, body, fail);
        }
        let next = self.guards(rest, fail)?;
        let label = self.fresh("_gnext");
        let jump = jump_expr(label.clone(), Vec::new());
        let this = self.lower_guard_list(&list, body, &jump)?;
        Ok(join_expr(label, Vec::new(), next, this))
    }

    fn lower_guard_list(&mut self, guards: &[&CstNode], body: &CstNode, fail: &E) -> R<E> {
        let Some((g, rest)) = guards.split_first() else {
            return self.expr(body);
        };
        if let Some(blk) = g.child_rule("Block") {
            let decls = blk.child_rules("LetDecl");
            return self.local_group(&decls, |s| s.lower_guard_list(rest, body, fail));
        }
        let es = g.child_rules("Expr");
        if es.len() == 2 {
            let src = self.expr(es[1])?;
            let pat = self.pat_expr(es[0])?;
            let pat = self.outermost(pat);
            let mut binds = Vec::new();
            let v = self.delay_var(src, &mut binds);
            let matched = self.with_scope(|s| {
                s.pat(&pat, &v, fail, &mut |s| {
                    s.lower_guard_list(rest, body, fail)
                })
            })?;
            return Ok(wrap(binds, matched));
        }
        let c = self.expr(es[0])?;
        let yes = self.lower_guard_list(rest, body, fail)?;
        Ok(match c {
            E::BoolLit(true) => yes,
            c => if_else(force(c), yes, fail.clone()),
        })
    }

    fn lam_expr(&mut self, l: &CstNode) -> R<E> {
        if let Some(alts) = cases_alts(l)? {
            let plain = self.info.cases_lambdas.contains(&key(l));
            let clauses = alts
                .iter()
                .map(|a| {
                    let named = plain.then(|| Ok(Pat::Var("cases".to_owned())));
                    Ok(Clause {
                        pats: named
                            .into_iter()
                            .chain(a.pats.iter().map(|p| {
                                let p = self.pat_simple(p)?;
                                Ok(self.outermost(p))
                            }))
                            .collect::<R<Vec<_>>>()?,
                        rhs: a.rhs,
                        wc: a.wc,
                    })
                })
                .collect::<R<Vec<_>>>()?;
            let xs: Vec<String> = clauses[0].pats.iter().map(|_| self.fresh("_lx")).collect();
            let fail = match_failure("Non-exhaustive patterns in \\cases");
            let body = self.match_clauses(&xs, &clauses, &fail)?;
            return Ok(if xs.is_empty() {
                body
            } else {
                self.make_lambda(xs, body)
            });
        }
        if let Some(blk) = l.child_rule("Block") {
            let x = self.fresh("_lc");
            let clauses = self.alt_clauses(&blk.child_rules("CaseAlt"))?;
            let fail = match_failure("Non-exhaustive patterns in \\case");
            let body = self.match_clauses(std::slice::from_ref(&x), &clauses, &fail)?;
            return Ok(self.make_lambda(vec![x], body));
        }
        let pats = l
            .child_rules("LamPat")
            .iter()
            .map(|lp| {
                let p = self.lam_pat(lp)?;
                Ok(self.outermost(p))
            })
            .collect::<R<Vec<_>>>()?;
        let body = l.child_rule("Expr").ok_or("bad lambda")?;
        let xs: Vec<String> = pats.iter().map(|_| self.fresh("_lx")).collect();
        let fail = match_failure("Non-exhaustive patterns in lambda");
        let inner = self.with_scope(|s| s.pats(&pats, &xs, &fail, &mut |s| s.expr(body)))?;
        Ok(self.make_lambda(xs, inner))
    }

    fn case_expr(&mut self, c: &CstNode) -> R<E> {
        let scrut = c.child_rule("Expr").ok_or("bad case")?;
        let se = self.expr(scrut)?;
        let blk = c.child_rule("Block").ok_or("bad case")?;
        let alts = blk.child_rules("CaseAlt");
        let clauses = self.alt_clauses(&alts)?;
        if let E::Var(v) = &se {
            return self.match_alts(v, &clauses);
        }
        let ty = self.info.types.get(&key(scrut));
        let lifted = !ty.is_some_and(is_unlifted_ty);
        if lifted && clauses.first().is_some_and(|c| !self.forces(&c.pats[0])) {
            let mut binds = Vec::new();
            let v = self.delay_var(se, &mut binds);
            let body = self.match_alts(&v, &clauses)?;
            return Ok(wrap(binds, body));
        }
        let s = self.fresh("_sc");
        if ty.is_some_and(is_lazy_single) {
            let body = self.match_alts(&s, &clauses)?;
            return Ok(let_strict(s, se, body));
        }
        let inserted = self.whnf_vars.insert(s.clone());
        let body = self.match_alts(&s, &clauses);
        if inserted {
            self.whnf_vars.remove(&s);
        }
        Ok(let_strict(s, force(se), body?))
    }

    /// Whether matching `p` always evaluates the value (ADR 0262).
    fn forces(&self, p: &Pat) -> bool {
        match under_as(p) {
            Pat::InOrder(record, _) => self.forces(record),
            Pat::Wild
            | Pat::Var(_)
            | Pat::Dict(_)
            | Pat::Lazy(..)
            | Pat::View(..)
            | Pat::Syn(..) => false,
            Pat::Con(Ctor::Identity, args) => args.first().is_some_and(|a| self.forces(a)),
            Pat::Num(_, k) => !matches!(self.info.lit_pats.get(k), Some((LitTy::Dict(_), _))),
            Pat::Str(_, k) => self
                .info
                .str_lit_pats
                .get(k)
                .is_some_and(|(d, _)| self.is_isstring_dict_of(d, "Data.String")),
            Pat::As(..)
            | Pat::Bang(_)
            | Pat::Con(..)
            | Pat::Char(_)
            | Pat::LongStr(_)
            | Pat::UnboxedInt(_)
            | Pat::ErasedStateVars(..) => true,
        }
    }

    fn alt_clauses<'c>(&mut self, alts: &[&'c CstNode]) -> R<Vec<Clause<'c>>> {
        alts.iter()
            .map(|a| {
                let at = a.child_rule("CaseAltAt").ok_or("bad alternative")?;
                let pat = at.child_rule("OpExpr").ok_or("bad alternative")?;
                let pat = self.pat_op(pat)?;
                Ok(Clause {
                    pats: vec![self.outermost(pat)],
                    rhs: at.child_rule("CaseRhs").ok_or("bad alternative")?,
                    wc: at.child_rule("WhereClause"),
                })
            })
            .collect()
    }

    fn match_alts(&mut self, s: &str, clauses: &[Clause]) -> R<E> {
        self.match_clauses(
            &[s.to_owned()],
            clauses,
            &match_failure("Non-exhaustive patterns in case"),
        )
    }

    fn record_expr(&mut self, se: &CstNode, recs: &[&CstNode]) -> R<E> {
        let head = se.child_rule("QName");
        let (mut cur, updates) = match head {
            Some(qn) if is_conname(&name_of(qn)) => {
                let o = self.occ(qn)?.clone();
                if let Some(ci) = self
                    .prog
                    .ctors
                    .get(&(o.module.clone(), o.name.clone()))
                    .cloned()
                {
                    let mut fields: Vec<Option<E>> = vec![None; ci.arity];
                    let mut has_dots = false;
                    for fb in recs[0].child_rules("FieldBind") {
                        if fb.has_token("..") {
                            has_dots = true;
                            continue;
                        }
                        let f = field_name(fb);
                        let idx = ci.fields.iter().position(|x| *x == f).ok_or_else(|| {
                            format!("constructor '{}' has no field '{f}'", ci.name)
                        })?;
                        let val = self.field_value(fb)?;
                        fields[idx] = Some(val);
                    }
                    if has_dots
                        && let Some(wilds) = self.info.wild_records.get(&key(recs[0])).cloned()
                    {
                        for (f, occ) in wilds {
                            if let Some(idx) = ci.fields.iter().position(|x| *x == f) {
                                let e = self.occ_apply_occ(&occ, Vec::new())?;
                                let at = || wild_field_key(recs[0], &f);
                                fields[idx] = Some(self.quantified(at, e));
                            }
                        }
                    }
                    let mut fs = self.dict_exprs(&o.dicts)?;
                    fs.extend(fields.into_iter().enumerate().map(|(i, f)| {
                        f.unwrap_or_else(|| {
                            missing_field(ci.fields.get(i).map_or("", String::as_str))
                        })
                    }));
                    let c = self.ctor(&o.module, &o.name)?;
                    (self.build_con(&c, fs), &recs[1..])
                } else if let Some(ps) = self
                    .prog
                    .pat_syns
                    .get(&(o.module.clone(), o.name.clone()))
                    .cloned()
                {
                    let mut fields: Vec<Option<E>> = vec![None; ps.params.len()];
                    let mut has_dots = false;
                    for fb in recs[0].child_rules("FieldBind") {
                        if fb.has_token("..") {
                            has_dots = true;
                            continue;
                        }
                        let f = field_name(fb);
                        let idx = ps.params.iter().position(|x| *x == f).ok_or_else(|| {
                            format!("pattern synonym '{}' has no field '{f}'", ps.name)
                        })?;
                        let val = self.field_value(fb)?;
                        fields[idx] = Some(val);
                    }
                    if has_dots
                        && let Some(wilds) = self.info.wild_records.get(&key(recs[0])).cloned()
                    {
                        for (f, occ) in wilds {
                            if let Some(idx) = ps.params.iter().position(|x| *x == f) {
                                fields[idx] = Some(self.occ_apply_occ(&occ, Vec::new())?);
                            }
                        }
                    }
                    let mut binds = Vec::new();
                    let fs: Vec<E> = fields
                        .into_iter()
                        .enumerate()
                        .map(|(i, f)| {
                            let e = f.unwrap_or_else(|| {
                                missing_field(ps.params.get(i).map_or("", String::as_str))
                            });
                            var(self.delay_var(e, &mut binds))
                        })
                        .collect();
                    let sym = ps
                        .builder_sym
                        .ok_or("internal: unidirectional record pattern synonym")?;
                    let dicts = self.dict_args(&o.dicts, &mut binds)?;
                    let fs = dicts.into_iter().chain(fs).collect();
                    (wrap(binds, app(sym, fs)), &recs[1..])
                } else {
                    return Err("internal: unknown record constructor".to_owned());
                }
            }
            _ => (self.simple_atom(se)?, recs),
        };
        for rb in updates {
            cur = self.record_update(cur, rb)?;
        }
        Ok(cur)
    }

    /// The value `s` taken apart with a pattern synonym and built again with `vals` for the
    /// fields `names`.
    fn synonym_update(
        &mut self,
        update: &SynonymUpdate,
        s: &str,
        names: &[String],
        vals: &[E],
    ) -> R<E> {
        let ps = &update.synonym;
        let builder = ps
            .builder_sym
            .clone()
            .ok_or("internal: update with a unidirectional pattern synonym")?;
        let olds: Vec<String> = ps.params.iter().map(|_| self.fresh("_rf")).collect();
        let pat = Pat::Syn(
            ps.match_sym.clone(),
            ps.params.len(),
            update.match_dicts.clone(),
            olds.iter().cloned().map(Pat::Var).collect(),
        );
        let fail = match_failure("Non-exhaustive patterns in record update");
        self.with_scope(|l| {
            l.pat(&pat, s, &fail, &mut |l| {
                let mut binds = Vec::new();
                let args = ps
                    .params
                    .iter()
                    .zip(&olds)
                    .map(|(f, old)| {
                        let e = match names.iter().position(|n| n == f) {
                            Some(i) => vals[i].clone(),
                            None => var(l.lookup_local(old)?),
                        };
                        Ok(var(l.delay_var(e, &mut binds)))
                    })
                    .collect::<R<Vec<_>>>()?;
                let dicts = l.dict_args(&update.build_dicts, &mut binds)?;
                let args = dicts.into_iter().chain(args).collect();
                Ok(wrap(binds, app(builder.clone(), args)))
            })
        })
    }

    fn record_update(&mut self, base: E, rb: &CstNode) -> R<E> {
        let fbs = rb.child_rules("FieldBind");
        let names: Vec<String> = fbs.iter().map(|fb| field_name(fb)).collect();
        let vals = fbs
            .iter()
            .map(|fb| self.field_value(fb))
            .collect::<R<Vec<_>>>()?;
        let mut binds = Vec::new();
        let vals: Vec<E> = vals
            .into_iter()
            .map(|v| self.delay(v, &mut binds))
            .collect();
        let s = self.delay_var(base, &mut binds);
        if let Some(ps) = self.info.synonym_updates.get(&key(rb)).cloned() {
            return Ok(wrap(binds, self.synonym_update(&ps, &s, &names, &vals)?));
        }
        let updates = self.info.record_updates.get(&key(rb)).cloned();
        let mut alts = Vec::new();
        for u in updates.ok_or("internal: a record update without constructors")? {
            let c = self.ctor(&u.ctor.module, &u.ctor.name)?;
            if let Ctor::Identity | Ctor::Boxed = c
                && let Some(new) = vals.first()
            {
                return Ok(wrap(binds, new.clone()));
            }
            let (tag, ir) = c.heap().unwrap_or((0, String::new()));
            let old_fields: Vec<String> = (0..u.ctor.arity).map(|i| format!("_rf{i}")).collect();
            let mut new_fields = self.dict_exprs(&u.new_dicts)?;
            new_fields.extend(u.ctor.fields.iter().zip(&old_fields).map(|(f, v)| {
                names
                    .iter()
                    .position(|n| n == f)
                    .map_or_else(|| var(v.clone()), |i| vals[i].clone())
            }));
            let fs = [u.old_dicts, old_fields].concat();
            let built = self.build_con(&c, new_fields);
            alts.push(alt(tag, &ir, fs, built));
        }
        Ok(wrap(
            binds,
            case_expr(
                force(var(s)),
                alts,
                Some(match_failure("Non-exhaustive patterns in record update")),
            ),
        ))
    }
}

impl Lw<'_> {
    // -- do blocks -----------------------------------------------------------------

    fn do_expr(&mut self, d: &CstNode) -> R<E> {
        let blk = d.child_rule("Block").ok_or("bad do")?;
        let stmts = blk.child_rules("DoStmt");
        // Without a dictionary, the block is only `let` and the last expression (ADR 0207).
        let Some(dict) = self.info.dos.get(&key(d)).cloned() else {
            return self.let_stmts(&stmts);
        };
        if self.is_io_monad(&dict) {
            let w = self.fresh("_w");
            let body = self.io_stmts(&stmts, &w)?;
            return Ok(self.make_lambda(vec![w], body));
        }
        self.do_stmts(&stmts, &dict)
    }

    /// `do { let d ; e }` is `let d in e`, and `do { e }` is `e`.
    fn scoped_group(&mut self, decls: &[&CstNode], body: impl FnOnce(&mut Self) -> R<E>) -> R<E> {
        if !decls
            .iter()
            .any(|decl| decl.child_rule("ImplicitBind").is_some())
        {
            return self.local_group(decls, body);
        }
        let binds = decls
            .iter()
            .map(|decl| {
                let bind = decl
                    .child_rule("ImplicitBind")
                    .ok_or("cannot mix implicit parameter and ordinary bindings")?;
                let rhs = bind.child_rule("Expr").ok_or("bad implicit binding")?;
                Ok(Bind {
                    name: crate::infer::implicit_binding_symbol(bind),
                    value: force(self.expr(rhs)?),
                    strict: false,
                    pure: false,
                })
            })
            .collect::<R<Vec<_>>>()?;
        Ok(wrap(binds, body(self)?))
    }

    fn let_stmts(&mut self, stmts: &[&CstNode]) -> R<E> {
        let (s, rest) = stmts.split_first().ok_or("empty do block")?;
        if let Some(blk) = s.child_rule("Block") {
            let decls = blk.child_rules("LetDecl");
            return self.scoped_group(&decls, |st| st.let_stmts(rest));
        }
        self.expr(s.child_rule("Expr").ok_or("bad statement")?)
    }

    fn is_io_monad(&self, d: &Dict) -> bool {
        matches!(d, Dict::Inst { inst, .. }
            if self.instance(*inst).head_con() == Some("Prelude.IO"))
    }

    /// `do` in IO: the statements run in order on the world `w`. This is the IO
    /// instance's `>>=` and `>>`, unfolded.
    fn io_stmts(&mut self, stmts: &[&CstNode], w: &str) -> R<E> {
        let (s, rest) = stmts.split_first().ok_or("empty do block")?;
        if rest.is_empty() && s.child_rule("Expr").is_none() {
            return Err("the last statement of a do block must be an expression".to_owned());
        }
        if let Some(blk) = s.child_rule("Block") {
            let decls = blk.child_rules("LetDecl");
            return self.scoped_group(&decls, |st| st.io_stmts(rest, w));
        }
        if let Some(pb) = s.child_rule("PatBindStmt") {
            let es = pb.child_rules("Expr");
            let m = self.expr(es[1])?;
            let pat = self.pat_expr(es[0])?;
            let pat = self.outermost(pat);
            let a = self.fresh("_a");
            let fail = hs_failure(Failure::UserError, DO_FAILURE);
            let body =
                self.with_scope(|st| st.pat(&pat, &a, &fail, &mut |st| st.io_stmts(rest, w)))?;
            return Ok(let_in(a, call_closure(force(m), vec![var(w)]), body));
        }
        let e = s.child_rule("Expr").ok_or("bad statement")?;
        let m = self.expr(e)?;
        let run = call_closure(force(m), vec![var(w)]);
        if rest.is_empty() {
            return Ok(run);
        }
        let next = self.io_stmts(rest, w)?;
        let u = self.fresh("_u");
        Ok(let_in(u, run, next))
    }

    /// `do` in another monad, through the dictionary's `>>=` and `>>`.
    fn do_stmts(&mut self, stmts: &[&CstNode], d: &Dict) -> R<E> {
        let (s, rest) = stmts.split_first().ok_or("empty do block")?;
        if rest.is_empty() && s.child_rule("Expr").is_none() {
            return Err("the last statement of a do block must be an expression".to_owned());
        }
        if let Some(blk) = s.child_rule("Block") {
            let decls = blk.child_rules("LetDecl");
            return self.scoped_group(&decls, |st| st.do_stmts(rest, d));
        }
        if let Some(pb) = s.child_rule("PatBindStmt") {
            let es = pb.child_rules("Expr");
            let m = self.expr(es[1])?;
            let pat = self.pat_expr(es[0])?;
            let pat = self.outermost(pat);
            let x = self.fresh("_x");
            let fail = self.do_fail(s)?;
            let body =
                self.with_scope(|st| st.pat(&pat, &x, &fail, &mut |st| st.do_stmts(rest, d)))?;
            let k = self.make_lambda(vec![x], body);
            return self.method("Prelude.Monad", ">>=", d, vec![m, k]);
        }
        let e = s.child_rule("Expr").ok_or("bad statement")?;
        let m = self.expr(e)?;
        if rest.is_empty() {
            return Ok(m);
        }
        let next = self.do_stmts(rest, d)?;
        self.method("Prelude.Monad", ">>", d, vec![m, next])
    }

    /// A failed pattern of the `do` binding `s`: `fail` of the monad (ADR 0201). A pattern
    /// that cannot fail has no dictionary, and its failure is not used.
    fn do_fail(&mut self, s: &CstNode) -> R<E> {
        let Some(d) = self.info.do_fails.get(&key(s)).cloned() else {
            return Ok(hs_failure(Failure::ErrorCall, DO_FAILURE));
        };
        let message = str_list(&code_points(DO_FAILURE));
        self.method("Prelude.MonadFail", "fail", &d, vec![message])
    }

    // -- patterns ----------------------------------------------------------------

    fn pat_expr(&mut self, e: &CstNode) -> R<Pat> {
        let oe = e.child_rule("OpExpr").ok_or("bad pattern")?;
        self.pat_op(oe)
    }

    fn pat_op(&mut self, oe: &CstNode) -> R<Pat> {
        let terms = oe
            .child_rules("NegTerm")
            .into_iter()
            .map(|nt| self.pat_term(nt))
            .collect::<R<Vec<_>>>()?;
        self.pat_ops(terms, &op_nodes(oe), oe)
    }

    fn pat_term(&mut self, nt: &CstNode) -> R<Pat> {
        let ae = nt.child_rule("AppExpr").ok_or("bad pattern")?;
        match (is_negated(nt), self.pat_app(ae)?) {
            (false, p) => Ok(p),
            (true, Pat::Num(n, k)) => Ok(Pat::Num(n.negate(), k)),
            (true, Pat::UnboxedInt(i)) => Ok(Pat::UnboxedInt(i.wrapping_neg())),
            (true, _) => Err(format!("unsupported pattern '{}'", text(nt))),
        }
    }

    /// Patterns joined by constructor operators, grouped by their fixities (ADR 0223).
    fn pat_ops(&mut self, terms: Vec<Pat>, ops: &[&CstNode], whole: &CstNode) -> R<Pat> {
        if ops.iter().any(|o| !is_conname(&op_text(o))) {
            return Err(format!("unsupported operator pattern '{}'", text(whole)));
        }
        let fixities = op_fixities_of(ops, |o| self.op_fixity(o))?;
        fold_ops(terms, &fixities, &mut |l, i, r| {
            if fixities[i].name == ":" {
                return Ok(Pat::Con(Ctor::Cons, vec![l, r]));
            }
            self.con_or_syn_pat(ops[i], vec![l, r])
        })
    }

    fn lazy_pat(&mut self, lp: &CstNode) -> R<Pat> {
        let inner = lp.child_rule("SimpleExpr").ok_or("bad lazy pattern")?;
        Ok(Pat::Lazy(
            Box::new(self.pat_simple(inner)?),
            pattern_text(inner),
        ))
    }

    fn pat_app(&mut self, ae: &CstNode) -> R<Pat> {
        let ses = ae.child_rules("SimpleExpr");
        if ses.len() == 1 {
            return self.pat_simple(ses[0]);
        }
        let head = ses.first().ok_or("bad pattern")?;
        if let Some(n) = tuple_con(head) {
            check_tuple_args(n, ses.len() - 1)?;
            let args = ses[1..]
                .iter()
                .map(|s| self.pat_simple(s))
                .collect::<R<Vec<_>>>()?;
            return Ok(Pat::Con(Ctor::Tuple(n), args));
        }
        let qn = head
            .child_rule("QName")
            .ok_or_else(|| format!("bad constructor pattern '{}'", text(ae)))?;
        let args = ses[1..]
            .iter()
            .map(|s| self.pat_simple(s))
            .collect::<R<Vec<_>>>()?;
        self.con_or_syn_pat(qn, args)
    }

    /// The fields `args` of the constructor pattern `qn` after the ones for its dictionaries.
    fn with_pattern_dicts(&self, qn: &CstNode, args: Vec<Pat>) -> Vec<Pat> {
        let dicts = self.info.pattern_dicts.get(&key(qn));
        dicts
            .into_iter()
            .flatten()
            .map(|n| Pat::Dict(n.clone()))
            .chain(args)
            .collect()
    }

    fn con_or_syn_pat(&self, qn: &CstNode, args: Vec<Pat>) -> R<Pat> {
        let o = self.occ(qn)?;
        if let crate::infer::Resolved::Global(crate::infer::ValKind::Fn { sym, arity }) =
            &o.resolved
        {
            return Ok(Pat::Syn(sym.clone(), *arity, o.dicts.clone(), args));
        }
        Ok(Pat::Con(
            self.ctor(&o.module, &o.name)?,
            self.with_pattern_dicts(qn, args),
        ))
    }

    fn pat_simple(&mut self, se: &CstNode) -> R<Pat> {
        if let Some(p) = se.child_rule("LazyPat") {
            return self.lazy_pat(p);
        }
        if let Some(bp) = se.child_rule("BangPat") {
            let inner = bp.child_rule("SimpleExpr").ok_or("bad bang pattern")?;
            return Ok(Pat::Bang(Box::new(self.pat_simple(inner)?)));
        }
        if let Some(ap) = se.child_rule("AsPat") {
            let v = ap.child_rule("VarId").map(text).unwrap_or_default();
            let inner = ap.child_rule("SimpleExpr").ok_or("bad as pattern")?;
            return Ok(Pat::As(v, Box::new(self.pat_simple(inner)?)));
        }
        if let Some(rb) = se.child_rule("RecordBraces") {
            let qn = se.child_rule("QName").ok_or("bad record pattern")?;
            let o = self.occ(qn)?.clone();
            let (fields, arity, label, syn_info) = if let Some(ci) = self
                .prog
                .ctors
                .get(&(o.module.clone(), o.name.clone()))
                .cloned()
            {
                (
                    ci.fields.clone(),
                    ci.arity,
                    format!("constructor '{}'", ci.name),
                    None,
                )
            } else if let Some(ps) = self
                .prog
                .pat_syns
                .get(&(o.module.clone(), o.name.clone()))
                .cloned()
            {
                let ar = ps.params.len();
                (
                    ps.params,
                    ar,
                    format!("pattern synonym '{}'", ps.name),
                    Some(ps.match_sym),
                )
            } else {
                return Err("internal: unknown record constructor".to_owned());
            };
            let mut args = vec![Pat::Wild; arity];
            let mut seen = BTreeSet::new();
            let mut written = Vec::new();
            let mut has_dots = false;
            for fb in rb.child_rules("FieldBind") {
                if fb.has_token("..") {
                    has_dots = true;
                    continue;
                }
                let f = field_name(fb);
                seen.insert(f.clone());
                let idx = fields
                    .iter()
                    .position(|x| *x == f)
                    .ok_or_else(|| format!("{label} has no field '{f}'"))?;
                written.push(idx);
                args[idx] = if let [e] = pat_items(fb)[..] {
                    self.pat_view_or_expr(e)?
                } else {
                    Pat::Var(f)
                };
            }
            if has_dots {
                for (idx, f) in fields.iter().enumerate() {
                    if !seen.contains(f) {
                        args[idx] = Pat::Var(f.clone());
                    }
                }
            }
            let mut rest = Vec::new();
            let binds_only = |p: &Pat| matches!(p, Pat::Var(_) | Pat::Wild | Pat::Lazy(..));
            if !written.is_sorted() && !args.iter().all(binds_only) {
                for i in written {
                    let field = format!("field {i}");
                    let p = std::mem::replace(&mut args[i], Pat::Var(field.clone()));
                    rest.push((field, p));
                }
            }
            let record = match syn_info {
                Some(match_sym) => Pat::Syn(match_sym, arity, o.dicts.clone(), args),
                None => Pat::Con(
                    self.ctor(&o.module, &o.name)?,
                    self.with_pattern_dicts(qn, args),
                ),
            };
            return Ok(if rest.is_empty() {
                record
            } else {
                Pat::InOrder(Box::new(record), rest)
            });
        }
        self.pat_common(se)
    }

    fn lam_pat(&mut self, lp: &CstNode) -> R<Pat> {
        if let Some(p) = lp.child_rule("LazyPat") {
            return self.lazy_pat(p);
        }
        if let Some(bp) = lp.child_rule("BangPat") {
            let inner = bp.child_rule("SimpleExpr").ok_or("bad bang pattern")?;
            return Ok(Pat::Bang(Box::new(self.pat_simple(inner)?)));
        }
        if let Some(ap) = lp.child_rule("AsPat") {
            let v = ap.child_rule("VarId").map(text).unwrap_or_default();
            let inner = ap.child_rule("SimpleExpr").ok_or("bad as pattern")?;
            return Ok(Pat::As(v, Box::new(self.pat_simple(inner)?)));
        }
        if lp.child_rule("RecordBraces").is_some() {
            return self.pat_simple(lp);
        }
        self.pat_common(lp)
    }

    /// Patterns shared by `SimpleExpr` and `LamPat`.
    fn pat_common(&mut self, n: &CstNode) -> R<Pat> {
        if n.child_rule("Underscore").is_some() {
            return Ok(Pat::Wild);
        }
        if let Some(lit) = n.child_rule("Literal") {
            return self.lit_pat(lit);
        }
        if let Some(ue) = n.child_rule("UnboxedExpr") {
            return self.unboxed_pat(ue);
        }
        if let Some(be) = n.child_rule("BracketedExpr") {
            return match pat_items(be).as_slice() {
                [] => Ok(Pat::Con(Ctor::Unit, Vec::new())),
                [one] => self.pat_view_or_expr(one),
                many => {
                    let ps = many
                        .iter()
                        .map(|item| self.pat_view_or_expr(item))
                        .collect::<R<Vec<_>>>()?;
                    Ok(Pat::Con(Ctor::Tuple(ps.len()), ps))
                }
            };
        }
        if let Some(le) = n.child_rule("ListExpr") {
            let ps = pat_items(le)
                .into_iter()
                .map(|e| self.pat_view_or_expr(e))
                .collect::<R<Vec<_>>>()?;
            return Ok(ps
                .into_iter()
                .rev()
                .fold(Pat::Con(Ctor::Nil, Vec::new()), |acc, p| {
                    Pat::Con(Ctor::Cons, vec![p, acc])
                }));
        }
        if let Some(qn) = n.child_rule("QName") {
            let name = name_of(qn);
            if is_conname(&name) {
                return self.con_or_syn_pat(qn, Vec::new());
            }
            return Ok(Pat::Var(name));
        }
        Err(format!("unsupported pattern '{}'", text(n)))
    }

    fn pat_view_or_expr(&mut self, n: &CstNode) -> R<Pat> {
        if n.kind == "ViewPat" {
            let (view, pat) = view_parts(n)?;
            let inner = self.pat_view_or_expr(pat)?;
            return Ok(Pat::View(view.clone(), Box::new(inner)));
        }
        self.pat_expr(n)
    }

    fn unboxed_pat(&mut self, ue: &CstNode) -> R<Pat> {
        match parse_unboxed_expr(ue)? {
            UnboxedKind::Tuple(es) => {
                let mask = self.utuple_state_mask(ue, es.len());
                let mut state_vars = Vec::new();
                let mut value_pats = Vec::new();
                for (e, is_state) in es.into_iter().zip(mask) {
                    let p = self.pat_view_or_expr(e)?;
                    if is_state {
                        collect_pat_vars(&p, &mut state_vars);
                    } else {
                        value_pats.push(p);
                    }
                }
                let inner = match value_pats.len() {
                    0 => Pat::Con(Ctor::Unit, Vec::new()),
                    1 => value_pats.into_iter().next().unwrap(),
                    n => Pat::Con(utuple_ctor(n), value_pats),
                };
                if state_vars.is_empty() {
                    Ok(inner)
                } else {
                    Ok(Pat::ErasedStateVars(state_vars, Box::new(inner)))
                }
            }
            UnboxedKind::Sum { total, index, expr } => {
                let p = self.pat_view_or_expr(expr)?;
                Ok(Pat::Con(usum_ctor(total, index), vec![p]))
            }
        }
    }

    fn lit_pat(&mut self, lit: &CstNode) -> R<Pat> {
        if let Some(i) = lit.child_rule("IntLit") {
            let raw = text(i);
            if raw.ends_with('#') {
                return Ok(Pat::UnboxedInt(parse_unboxed_int_lit(&raw)));
            }
            let i = IntConst::parse(&raw);
            if let Some((LitTy::Integer | LitTy::Rational | LitTy::Dict(_), _)) =
                self.info.lit_pats.get(&key(lit))
            {
                i.to_exact().map_err(|e| located(lit, &e))?;
            }
            return Ok(Pat::Num(NumLit::Int(i), key(lit)));
        }
        if let Some(f) = lit.child_rule("FloatLit") {
            let f = FracConst::parse(&text(f))?;
            if let Some((LitTy::Rational | LitTy::Dict(_), _)) = self.info.lit_pats.get(&key(lit)) {
                f.ratio().map_err(|e| located(lit, &e))?;
            }
            return Ok(Pat::Num(NumLit::Frac(f), key(lit)));
        }
        if let Some(c) = lit.child_rule("CharLit") {
            return Ok(Pat::Char(parse_hs_char(text(c).trim_end_matches('#'))?));
        }
        if let Some(s) = lit.child_rule("StrLit") {
            let k = key(lit);
            let text_val = str_lit_text(s)?;
            if self.info.str_lit_pats.contains_key(&k) {
                return Ok(Pat::Str(text_val, k));
            }
            return Ok(if text_val.len() > INLINE_STRING_CHARS {
                Pat::LongStr(text_val)
            } else {
                str_pat(&text_val)
            });
        }
        Err(format!("unsupported literal pattern '{}'", text(lit)))
    }

    /// Patterns of a function clause's left-hand side.
    fn lhs_pats(&mut self, lhs: &CstNode) -> R<Vec<Pat>> {
        let aes = lhs.child_rules("AppExpr");
        let pats = if is_infix_lhs(lhs) {
            vec![self.pat_app(aes[0])?, self.pat_app(aes[1])?]
        } else {
            let ses = aes.first().ok_or("bad binding")?.child_rules("SimpleExpr");
            ses[1..]
                .iter()
                .map(|s| self.pat_simple(s))
                .collect::<R<Vec<_>>>()?
        };
        Ok(pats.into_iter().map(|p| self.outermost(p)).collect())
    }

    /// The outermost pattern `p` of an argument, an alternative or a statement. `Strict` puts
    /// `!` before it, and reads `~p` as `p` without `Strict` (ADR 0183).
    fn outermost(&self, p: Pat) -> Pat {
        match p {
            p if !self.info.is_strict => p,
            Pat::Lazy(inner, _) => *inner,
            Pat::Bang(_) => p,
            p => Pat::Bang(Box::new(p)),
        }
    }

    /// The pattern of a pattern binding's left-hand side.
    fn lhs_pattern(&mut self, lhs: &CstNode) -> R<Pat> {
        let terms = lhs
            .child_rules("AppExpr")
            .into_iter()
            .map(|ae| self.pat_app(ae))
            .collect::<R<Vec<_>>>()?;
        self.pat_ops(terms, &lhs.child_rules("InfixOp"), lhs)
    }

    // -- matching ----------------------------------------------------------------

    /// Matches `p` against the variable `v`: `k` in the scope of its variables when it
    /// matches, `fail` otherwise.
    fn pat(&mut self, p: &Pat, v: &str, fail: &E, k: &mut dyn FnMut(&mut Self) -> R<E>) -> R<E> {
        match p {
            Pat::Wild => k(self),
            Pat::Var(x) => {
                self.bind_local(x, v);
                k(self)
            }
            Pat::Dict(n) => {
                self.rec_dicts.push((n.clone(), var(v)));
                let r = k(self);
                self.rec_dicts.pop();
                r
            }
            Pat::As(x, inner) => {
                self.bind_local(x, v);
                self.pat(inner, v, fail, k)
            }
            Pat::Bang(inner) => {
                let inserted = self.whnf_vars.insert(v.to_owned());
                let b = self.pat(inner, v, fail, k);
                if inserted {
                    self.whnf_vars.remove(v);
                }
                let t = self.fresh("_bang");
                Ok(let_strict(t, force(var(v)), b?))
            }
            Pat::Lazy(inner, text) => {
                if matches!(**inner, Pat::Var(_) | Pat::Wild) {
                    return self.pat(inner, v, fail, k);
                }
                let mut names = Vec::new();
                collect_pat_vars(inner, &mut names);
                let mut binds = Vec::new();
                for x in &names {
                    let value = force(self.select_binder(inner, text, v, x)?);
                    binds.push(Bind {
                        name: self.fresh(x),
                        value,
                        strict: false,
                        pure: false,
                    });
                }
                for (x, b) in names.iter().zip(&binds) {
                    self.bind_local(x, &b.name);
                }
                let body = k(self)?;
                Ok(wrap(binds, body))
            }
            Pat::InOrder(record, rest) => {
                let (fields, ps): (Vec<_>, Vec<_>) = rest.iter().cloned().unzip();
                self.pat(record, v, fail, &mut |s| {
                    let vs = fields
                        .iter()
                        .map(|f| s.lookup_local(f))
                        .collect::<R<Vec<_>>>()?;
                    s.pats(&ps, &vs, fail, k)
                })
            }
            Pat::View(view_node, inner) => {
                let f = self.outside_group(|s| s.expr(view_node))?;
                let applied = self.call_value(f, vec![var(v)]);
                let mut binds = Vec::new();
                let tmp = self.delay_var(applied, &mut binds);
                let body = self.pat(inner, &tmp, fail, k)?;
                Ok(wrap(binds, body))
            }
            Pat::Syn(match_sym, arity, dicts, args) => {
                let mut binds = Vec::new();
                let mut call = self.dict_args(dicts, &mut binds)?;
                call.push(var(v));
                let called = app(match_sym.clone(), call);
                if *arity == 0 {
                    let yes = k(self)?;
                    return Ok(wrap(binds, if_else(force(called), yes, fail.clone())));
                }
                let just_ctor = self.ctor("Prelude", "Just")?;
                let (just_tag, just_name) = just_ctor.heap().unwrap_or((0, String::new()));
                let inner_var = self.fresh("_ps_v");
                let body = if *arity == 1 {
                    self.pat(&args[0], &inner_var, fail, k)?
                } else {
                    let tup = Pat::Con(Ctor::Tuple(*arity), args.clone());
                    self.pat(&tup, &inner_var, fail, k)?
                };
                let matched = case_expr(
                    force(called),
                    vec![alt(just_tag, &just_name, vec![inner_var], body)],
                    Some(fail.clone()),
                );
                Ok(wrap(binds, matched))
            }
            Pat::Con(Ctor::Bool(b), _) => {
                let yes = k(self)?;
                Ok(if *b {
                    if_else(force(var(v)), yes, fail.clone())
                } else {
                    if_else(force(var(v)), fail.clone(), yes)
                })
            }
            // Without a cell to read, `()` is matched like `!_` and `I# p` like `!p` (ADR 0271).
            Pat::Con(Ctor::Unit | Ctor::Boxed, args) => {
                let inner = args.first().cloned().unwrap_or(Pat::Wild);
                if self.whnf_vars.contains(v) {
                    return self.pat(&inner, v, fail, k);
                }
                self.pat(&Pat::Bang(Box::new(inner)), v, fail, k)
            }
            Pat::Con(Ctor::Identity, args) => {
                if let Some(inner) = args.first() {
                    self.pat(inner, v, fail, k)
                } else {
                    k(self)
                }
            }
            Pat::ErasedStateVars(vars, inner) => {
                let mut unit_binds = Vec::new();
                for sv in vars {
                    let u = self.fresh("_st_u");
                    self.bind_local(sv, &u);
                    unit_binds.push(u);
                }
                let mut body = self.pat(inner, v, fail, k)?;
                for u in unit_binds.into_iter().rev() {
                    body = E::Let {
                        name: u,
                        value: Box::new(unit()),
                        body: Box::new(body),
                        purity: Some(Purity::TotalPure),
                    };
                }
                Ok(body)
            }
            Pat::Con(c, args) => {
                let (tag, name) = c.heap().unwrap_or((0, String::new()));
                if name == BYTE_STRING_BS && args.len() == 2 {
                    let fs: Vec<String> = args.iter().map(|_| self.fresh("_p")).collect();
                    let body = self.pats(args, &fs, fail, k)?;
                    let bytes = self.fresh("_bs");
                    let offset = self.fresh("_off");
                    let slice = self.ctor("Data.ByteString.Internal", "BytesSlice")?;
                    let addr_ctor = self.ctor("GHC.Exts", "Addr#")?;
                    let fp_ctor = self.ctor("GHC.ForeignPtr", "ForeignPtr")?;
                    let fpc_ctor = self.ctor("GHC.ForeignPtr", "PlainForeignPtr")?;
                    let slots = self.no_slots();
                    let addr_expr =
                        self.build_con(&addr_ctor, vec![var(&bytes), slots, var(&offset)]);
                    let fpc_expr = self.build_con(&fpc_ctor, Vec::new());
                    let fp_expr = self.build_con(&fp_ctor, vec![addr_expr, fpc_expr]);
                    let with_fp = let_strict(fs[0].clone(), fp_expr, body);
                    let (tag, name) = slice.heap().unwrap_or((0, String::new()));
                    let fields = vec![bytes, offset, fs[1].clone()];
                    let one = vec![alt(tag, &name, fields, with_fp)];
                    return Ok(case_expr(force(var(v)), one, None));
                }
                let fs: Vec<String> = args.iter().map(|_| self.fresh("_p")).collect();
                let mut body = self.pats(args, &fs, fail, k)?;
                if name == BYTES_SLICE {
                    // Every value has evaluated fields, also one that a frontend makes.
                    visit_mut(&mut body, &mut |e| {
                        if let E::Force(x) = e
                            && matches!(&**x, E::Var(v) if fs.contains(v))
                        {
                            *e = std::mem::replace(x, E::UnitLit);
                        }
                    });
                }
                let single = matches!(c, Ctor::Tuple(_) | Ctor::Data { many: false, .. });
                let default = (!single).then(|| fail.clone());
                let scrut = force(var(v));
                Ok(case_expr(scrut, vec![alt(tag, &name, fs, body)], default))
            }
            Pat::Char(c) | Pat::UnboxedInt(c) => {
                let yes = k(self)?;
                Ok(if_else(
                    prim_w64(PrimOp::Eq, vec![force(var(v)), int(*c)]),
                    yes,
                    fail.clone(),
                ))
            }
            Pat::Num(n, lk) => {
                let (lt, eq) = self
                    .info
                    .lit_pats
                    .get(lk)
                    .cloned()
                    .ok_or("internal: no type for a literal pattern")?;
                let lit = self.num_lit(n.clone(), &lt)?;
                let test = match lt {
                    LitTy::Int | LitTy::Fixed(_) => prim_w64(PrimOp::Eq, vec![force(var(v)), lit]),
                    LitTy::Integer => {
                        let names = &mut self.out.exact_names;
                        exact::cmp(names, PrimOp::Eq, force(var(v)), lit)
                    }
                    LitTy::Double | LitTy::Float => prim(PrimOp::FEq, vec![force(var(v)), lit]),
                    LitTy::Rational => {
                        let args = vec![var(v), lit];
                        force(self.prelude_call("prim'eqRational", Vec::new(), args)?)
                    }
                    LitTy::Dict(_) => {
                        force(self.method("Prelude.Eq", "==", &eq, vec![var(v), lit])?)
                    }
                };
                let yes = k(self)?;
                Ok(if_else(test, yes, fail.clone()))
            }
            Pat::Str(s, lk) => {
                let (is_string, eq) = self
                    .info
                    .str_lit_pats
                    .get(lk)
                    .cloned()
                    .ok_or("internal: no type for a string literal pattern")?;
                let lit_expr = self.str_lit_expr(s, &is_string)?;
                let test = force(self.method("Prelude.Eq", "==", &eq, vec![var(v), lit_expr])?);
                let yes = k(self)?;
                Ok(if_else(test, yes, fail.clone()))
            }
            Pat::LongStr(s) => {
                let lit = self.string(s)?;
                let test = self.lib_call(LITERAL_MODULE, "eqLit", Vec::new(), vec![var(v), lit])?;
                let yes = k(self)?;
                Ok(if_else(force(test), yes, fail.clone()))
            }
        }
    }

    fn pats(
        &mut self,
        ps: &[Pat],
        vs: &[String],
        fail: &E,
        k: &mut dyn FnMut(&mut Self) -> R<E>,
    ) -> R<E> {
        match (ps.split_first(), vs.split_first()) {
            (Some((p, prest)), Some((v, vrest))) => {
                self.pat(p, v, fail, &mut |s| s.pats(prest, vrest, fail, k))
            }
            _ => k(self),
        }
    }

    /// Clauses tried in order on the variables `scruts`, then `fail`.
    fn match_clauses(&mut self, scruts: &[String], clauses: &[Clause], fail: &E) -> R<E> {
        let Some((c, rest)) = clauses.split_first() else {
            return Ok(fail.clone());
        };
        if rest.is_empty() {
            return self.clause(scruts, c, fail);
        }
        let next = self.match_clauses(scruts, rest, fail)?;
        let label = self.fresh("_next");
        let jump = jump_expr(label.clone(), Vec::new());
        let this = self.clause(scruts, c, &jump)?;
        Ok(join_expr(label, Vec::new(), next, this))
    }

    fn clause(&mut self, scruts: &[String], c: &Clause, fail: &E) -> R<E> {
        self.with_scope(|s| s.pats(&c.pats, scruts, fail, &mut |s| s.rhs(c.rhs, c.wc, fail)))
    }

    /// A right-hand side (`FunRhs` or `CaseRhs`) with its `where` clause.
    fn rhs(&mut self, rhs: &CstNode, wc: Option<&CstNode>, fail: &E) -> R<E> {
        let body = |s: &mut Self| {
            if let Some(e) = rhs.child_rule("Expr") {
                return s.expr(e);
            }
            let gs: Vec<&CstNode> = rhs
                .child_rules("GuardedRhs")
                .into_iter()
                .chain(guarded_alts(rhs))
                .collect();
            s.guards(&gs, fail)
        };
        match wc.and_then(|w| w.child_rule("BlockAfter")) {
            Some(ba) => {
                let decls = ba.child_rules("TopDecl");
                self.local_group(&decls, body)
            }
            None => body(self),
        }
    }

    // -- bindings ----------------------------------------------------------------

    fn fun_clauses<'c>(&mut self, cls: &[&'c CstNode]) -> R<Vec<Clause<'c>>> {
        cls.iter()
            .map(|fb| {
                let fba = fb.child_rule("FunBindAt").ok_or("bad binding")?;
                let lhs = fba.child_rule("LhsExpr").ok_or("bad binding")?;
                Ok(Clause {
                    pats: self.lhs_pats(lhs)?,
                    rhs: fba.child_rule("FunRhs").ok_or("bad binding")?,
                    wc: fba.child_rule("WhereClause"),
                })
            })
            .collect()
    }

    /// The body of a function binding over the parameters `xs`.
    fn fun_body(&mut self, name: &str, cls: &[&CstNode], xs: &[String]) -> R<E> {
        let clauses = self.fun_clauses(cls)?;
        let fail = match_failure(format_args!("Non-exhaustive patterns in function {name}"));
        self.match_clauses(xs, &clauses, &fail)
    }

    /// The pattern and the right-hand side of the pattern binding `pb`.
    fn pat_binding(&mut self, pb: &CstNode) -> R<PatBinding> {
        let fba = pb.child_rule("FunBindAt").ok_or("bad binding")?;
        let lhs = fba.child_rule("LhsExpr").ok_or("bad binding")?;
        let rhs = fba.child_rule("FunRhs").ok_or("bad binding")?;
        let pat = self.lhs_pattern(lhs)?;
        let text = pattern_text(lhs);
        let fail = match &pat {
            Pat::Var(_) => {
                match_failure(format_args!("Non-exhaustive patterns in function {text}"))
            }
            _ => match_failure("Non-exhaustive guards in pattern binding"),
        };
        let value = self.rhs(rhs, fba.child_rule("WhereClause"), &fail)?;
        let ty = rhs
            .child_rule("Expr")
            .and_then(|expr| self.info.types.get(&key(expr)));
        let kind = if ty.is_some_and(is_lazy_single) {
            Rhs::LazySingle
        } else if ty.is_some_and(is_unlifted_ty) || self.info.unlifted_binds.contains(&key(pb)) {
            Rhs::Unlifted
        } else {
            Rhs::Lifted
        };
        Ok(PatBinding {
            pat,
            text,
            value,
            kind,
        })
    }

    /// [`Self::pat_binding`] of a local binding. `Strict` does not change the bindings of the top
    /// level.
    fn local_pat_binding(&mut self, pb: &CstNode) -> R<PatBinding> {
        let mut bound = self.pat_binding(pb)?;
        if self.info.is_strict && !matches!(bound.pat, Pat::Bang(_) | Pat::Lazy(..)) {
            bound.pat = Pat::Bang(Box::new(bound.pat));
        }
        Ok(bound)
    }

    /// The variable `b` of `pat` when it matches `src`. `text` is the pattern in the message
    /// of the failure.
    fn select_binder(&mut self, pat: &Pat, text: &str, src: &str, b: &str) -> R<E> {
        let fail = pattern_failure(text);
        let b = b.to_owned();
        self.with_scope(|s| s.pat(pat, src, &fail, &mut |s| Ok(var(s.lookup_local(&b)?))))
    }

    /// The variable `b` of a pattern binding that takes dictionaries. The variables share no
    /// value, because each use can have other dictionaries.
    fn pat_binding_variable(&mut self, pb: &CstNode, b: &str) -> R<E> {
        // The top level has no scopes to hide.
        let group = self.scopes.len().saturating_sub(1);
        self.with_scope(|s| {
            let bound = s.pat_binding(pb)?;
            let whole = s.fresh("_pb");
            let v = s.binding_pattern(group, |s| {
                s.select_binder(&bound.pat, &bound.text, &whole, b)
            })?;
            Ok(let_rec(
                vec![(whole, CycleMode::Blackhole, force(bound.value))],
                v,
            ))
        })
    }

    /// Whether pattern bindings are all strict, and no right-hand side uses a variable of its
    /// own pattern or of a later one.
    fn binds_in_order(&self, parts: &[PatBinding], names: &[Vec<String>]) -> R<bool> {
        let mut later = BTreeSet::new();
        for (part, names) in parts.iter().zip(names).rev() {
            for n in names {
                later.insert(self.lookup_local(n)?);
            }
            let mut fvs = BTreeSet::new();
            collect_free_vars(&part.value, &BTreeSet::new(), &mut fvs);
            if !(part.kind != Rhs::Lifted || matches!(part.pat, Pat::Bang(_)))
                || !later.is_disjoint(&fvs)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `let !p = e; ... in body` as `case e of !p -> ... body`, for [`Self::binds_in_order`].
    /// The match does not force the variables of `p`.
    fn strict_binds<F: FnOnce(&mut Self) -> R<E>>(
        &mut self,
        group: usize,
        parts: &[PatBinding],
        names: &[Vec<String>],
        body: &mut Option<F>,
    ) -> R<E> {
        let Some((part, rest)) = parts.split_first() else {
            let body = body.take().ok_or("internal: a pattern matched twice")?;
            return body(self);
        };
        let inner = match &part.pat {
            Pat::Bang(inner) => inner,
            pat => pat,
        };
        // The later right-hand sides already use these names.
        let mut aliases = Vec::new();
        if !rest.is_empty() {
            for n in &names[0] {
                aliases.push((n.clone(), self.lookup_local(n)?));
            }
        }
        let tmp = self.fresh("_pb");
        let fail = pattern_failure(&part.text);
        let lazy = part.kind == Rhs::LazySingle;
        if !lazy {
            self.whnf_vars.insert(tmp.clone());
        }
        let mut then = |s: &mut Self| -> R<E> {
            let bound = aliases
                .iter()
                .map(|(n, ir)| Ok((ir.clone(), s.lookup_local(n)?)))
                .collect::<R<Vec<_>>>()?;
            let b = s.strict_binds(group, rest, &names[1..], body)?;
            Ok(bound.into_iter().rev().fold(b, |b, (ir, v)| E::Let {
                name: ir,
                value: Box::new(var(v)),
                body: Box::new(b),
                purity: Some(Purity::TotalPure),
            }))
        };
        let matched = self.binding_pattern(group, |s| {
            s.with_scope(|s| {
                s.pat(inner, &tmp, &fail, &mut |s| {
                    let scopes = std::mem::take(&mut s.group_scopes);
                    let r = then(s);
                    s.group_scopes = scopes;
                    r
                })
            })
        });
        self.whnf_vars.remove(&tmp);
        let value = part.value.clone();
        let value = if lazy { value } else { force(value) };
        Ok(let_strict(tmp, value, matched?))
    }

    /// Local declarations (`let`, `where`), then `body` in their scope.
    fn local_group(&mut self, decls: &[&CstNode], body: impl FnOnce(&mut Self) -> R<E>) -> R<E> {
        let g: Group = group_decls(decls);
        let group = self.scopes.len();
        self.with_scope(|s| {
            for (n, _) in &g.funs {
                let ir = s.fresh(n);
                s.bind_local(n, &ir);
            }
            let (overloaded, pats): (Vec<&CstNode>, Vec<&CstNode>) = g
                .pats
                .iter()
                .partition(|pb| s.info.local_dicts.contains_key(&key(pb)));
            let pat_names: Vec<Vec<String>> = pats
                .iter()
                .map(|pb| {
                    let mut ns = BTreeSet::new();
                    pattern_binders(pb, &mut ns);
                    ns.into_iter().collect()
                })
                .collect();
            for n in pat_names.iter().flatten() {
                let ir = s.fresh(n);
                s.bind_local(n, &ir);
            }
            let mut overloaded_names = Vec::new();
            for pb in overloaded {
                let mut ns = BTreeSet::new();
                pattern_binders(pb, &mut ns);
                for n in ns {
                    let ir = s.fresh(&n);
                    s.bind_local(&n, &ir);
                    overloaded_names.push((ir, n, pb));
                }
            }
            let mut lifted: Vec<LocalFnDecl> = overloaded_names
                .iter()
                .map(|(ir, n, pb)| LocalFnDecl {
                    ir: ir.clone(),
                    name: n,
                    source: LocalFnSource::Pattern(pb),
                    dicts: s.info.local_dicts[&key(pb)].clone(),
                    args: 0,
                })
                .collect();
            let mut values: Vec<(String, &str, &[&CstNode])> = Vec::new();
            for (n, cls) in &g.funs {
                let ir = s.lookup_local(n)?;
                let arity = cls
                    .first()
                    .and_then(|fb| funbind_head(fb))
                    .map_or(0, |(_, arity)| arity);
                let dicts = cls
                    .first()
                    .and_then(|fb| s.info.local_dicts.get(&key(fb)))
                    .cloned()
                    .unwrap_or_default();
                if arity + dicts.len() > 0 {
                    lifted.push(LocalFnDecl {
                        ir,
                        name: n,
                        source: LocalFnSource::Clauses(cls),
                        dicts,
                        args: arity,
                    });
                } else {
                    values.push((ir, n, cls));
                }
            }
            s.lift_local_fns(&lifted)?;
            let mut binds: Vec<(String, CycleMode, E)> = Vec::new();
            let mut strict_vars = Vec::new();
            for (ir, n, cls) in values {
                let e = s.fun_body(n, cls, &[])?;
                if s.info.is_strict {
                    if pats.is_empty() && lifted.is_empty() && g.funs.len() == 1 {
                        let mut fvs = BTreeSet::new();
                        collect_free_vars(&e, &BTreeSet::new(), &mut fvs);
                        if !fvs.contains(&ir) {
                            let inserted = s.whnf_vars.insert(ir.clone());
                            let b = body(s);
                            if inserted {
                                s.whnf_vars.remove(&ir);
                            }
                            return Ok(let_strict(ir, force(e), b?));
                        }
                    }
                    strict_vars.push(ir.clone());
                }
                binds.push((ir, CycleMode::Blackhole, force(e)));
            }
            // Only a group without functions can become nested matches.
            let mut parts = Vec::new();
            if g.funs.is_empty() && lifted.is_empty() {
                for pb in &pats {
                    parts.push(s.local_pat_binding(pb)?);
                }
            }
            if parts.len() == 1 {
                let PatBinding {
                    pat,
                    value: e,
                    kind,
                    ..
                } = parts[0].clone();
                if kind != Rhs::LazySingle
                    && let Pat::Bang(inner) = &pat
                    && let Pat::Var(n) = &**inner
                {
                    let ir = s.lookup_local(n)?;
                    let mut fvs = BTreeSet::new();
                    collect_free_vars(&e, &BTreeSet::new(), &mut fvs);
                    if !fvs.contains(&ir) {
                        let is_pure_strict = s.is_strict_scalar_or_unlifted(&e)
                            || matches!(&e, E::Var(v) if s.whnf_vars.contains(v));
                        let inserted = s.whnf_vars.insert(ir.clone());
                        let b = body(s);
                        if inserted {
                            s.whnf_vars.remove(&ir);
                        }
                        let b = b?;
                        if is_pure_strict {
                            return Ok(E::Let {
                                name: ir,
                                value: Box::new(force(e)),
                                body: Box::new(b),
                                purity: None,
                            });
                        }
                        return Ok(let_strict(ir, force(e), b));
                    }
                }
                if kind != Rhs::LazySingle
                    && let Pat::Var(n) = &pat
                    && s.is_strict_scalar_or_unlifted(&e)
                {
                    let ir = s.lookup_local(n)?;
                    let mut fvs = BTreeSet::new();
                    collect_free_vars(&e, &BTreeSet::new(), &mut fvs);
                    if !fvs.contains(&ir) {
                        let b = body(s)?;
                        return Ok(E::Let {
                            name: ir,
                            value: Box::new(force(e)),
                            body: Box::new(b),
                            purity: None,
                        });
                    }
                }
            }
            if !parts.is_empty() && s.binds_in_order(&parts, &pat_names)? {
                return s.strict_binds(group, &parts, &pat_names, &mut Some(body));
            }
            let mut parts = parts.into_iter();
            for (pb, names) in pats.iter().zip(&pat_names) {
                let mut part = match parts.next() {
                    Some(part) => part,
                    None => s.local_pat_binding(pb)?,
                };
                if part.kind == Rhs::LazySingle {
                    // The variables share a cell, so that running `e` does not evaluate the field.
                    let field = s.fresh("_uf");
                    let c = utuple_ctor(1);
                    let (tag, name) = c.heap().ok_or("internal: no cell for a single result")?;
                    part.value = let_strict(
                        field.clone(),
                        part.value,
                        make_con(tag, name, vec![var(field)]),
                    );
                    part.pat = Pat::Con(c, vec![part.pat]);
                }
                let tmp = s.fresh("_pb");
                binds.push((tmp.clone(), CycleMode::Blackhole, force(part.value)));
                if part.kind != Rhs::Lifted {
                    strict_vars.push(tmp.clone());
                } else if let Pat::Bang(inner) = &part.pat {
                    // The match, not the variables: `let !(a, b) = e` leaves `b` lazy.
                    let fail = pattern_failure(&part.text);
                    let matched = s.fresh("_pm");
                    let check = s.binding_pattern(group, |s| {
                        s.with_scope(|s| {
                            let v = s.pat(inner, &tmp, &fail, &mut |_| Ok(unit()))?;
                            Ok(E::Let {
                                name: s.fresh("_bang"),
                                value: Box::new(force(var(&tmp))),
                                body: Box::new(v),
                                purity: Some(Purity::PartialPure),
                            })
                        })
                    })?;
                    binds.push((matched.clone(), CycleMode::Blackhole, check));
                    strict_vars.push(matched);
                }
                for n in names {
                    let ir = s.lookup_local(n)?;
                    let v = s.binding_pattern(group, |s| {
                        s.select_binder(&part.pat, &part.text, &tmp, n)
                    })?;
                    binds.push((ir.clone(), CycleMode::Blackhole, force(v)));
                    if part.kind == Rhs::Unlifted {
                        strict_vars.push(ir);
                    }
                }
            }
            let mut b = body(s)?;
            // Only a function that is used as a value needs a closure.
            let mut used = BTreeSet::new();
            for e in binds.iter().map(|(_, _, e)| e).chain([&b]) {
                collect_free_vars(e, &BTreeSet::new(), &mut used);
            }
            for LocalFnDecl { ir, .. } in &lifted {
                if used.contains(ir) {
                    let v = s.local_fn_value(ir);
                    binds.push((ir.clone(), CycleMode::Blackhole, v));
                }
            }
            for sv in strict_vars.into_iter().rev() {
                let t = s.fresh("_bang");
                b = let_strict(t, force(var(sv)), b);
            }
            Ok(if binds.is_empty() {
                b
            } else {
                let_rec(binds, b)
            })
        })
    }
}

fn let_strict(name: String, value: E, body: E) -> E {
    E::Let {
        name,
        value: Box::new(value),
        body: Box::new(body),
        purity: Some(Purity::PartialPure),
    }
}

/// Whether the left-hand side of an equation has its function as an operator.
fn is_infix_lhs(lhs: &CstNode) -> bool {
    lhs.child_rule("InfixOp").is_some() && lhs.child_rules("AppExpr").len() >= 2
}

/// The arguments on the left-hand side of an equation. An argument of an operator that is an
/// application is `None`.
fn lhs_args(lhs: &CstNode) -> Vec<Option<&CstNode>> {
    let aes = lhs.child_rules("AppExpr");
    if is_infix_lhs(lhs) {
        return aes
            .into_iter()
            .take(2)
            .map(|ae| match ae.child_rules("SimpleExpr")[..] {
                [se] => Some(se),
                _ => None,
            })
            .collect();
    }
    let ses = aes.first().map(|ae| ae.child_rules("SimpleExpr"));
    ses.unwrap_or_default()
        .into_iter()
        .skip(1)
        .map(Some)
        .collect()
}

/// The top-level bindings of a module.
fn top_bindings(root: &CstNode) -> Group<'_> {
    let binds: Vec<&CstNode> = top_decls(root)
        .into_iter()
        .filter(|td| td.child_rule("TypeSig").is_some() || td.child_rule("FunBind").is_some())
        .collect();
    group_decls(&binds)
}

impl Lw<'_> {
    // -- modules -----------------------------------------------------------------

    /// Records which functions take evaluated arguments or give values that are never thunks.
    fn note_strictness(&mut self, g: &Group) {
        for (n, cls) in &g.funs {
            let sym = self.top_sym(n);
            let versions = 0..self.prog.versions.functions.get(&sym).map_or(0, Vec::len);
            let mut strict_set = BTreeSet::new();
            if let Some(vi) = self
                .prog
                .ifaces
                .get(self.module)
                .and_then(|iface| iface.values.get(n))
            {
                let mut cur = &vi.scheme.ty;
                let mut idx = 0usize;
                while let Ty::App(f, res) = cur
                    && let Ty::App(arr, arg_ty) = f.as_ref()
                    && matches!(arr.as_ref(), Ty::Con(c) if c == "->" || c == "Prelude.->")
                {
                    if is_unlifted_ty(arg_ty) && !is_lazy_single(arg_ty) {
                        strict_set.insert(idx);
                    }
                    idx += 1;
                    cur = res;
                }
                if is_unlifted_ty(cur) {
                    let lazy = is_lazy_single(cur);
                    let versions = versions.clone().map(|i| version_symbol(&sym, i));
                    for name in versions.chain([sym.clone()]) {
                        if lazy {
                            self.out.lazy_single_funcs.insert(name.clone());
                        }
                        self.out.unlifted_ret_funcs.insert(name);
                    }
                }
            }
            strict_set.extend(self.strict_arguments(cls));
            if !strict_set.is_empty() {
                for i in versions {
                    let sym = version_symbol(&sym, i);
                    self.out.strict_params.insert(sym, strict_set.clone());
                }
                self.out.strict_params.insert(sym.clone(), strict_set);
            }
        }
    }

    /// The arguments with a bang pattern in every equation. The patterns may have no types yet.
    fn strict_arguments(&mut self, cls: &[&CstNode]) -> BTreeSet<usize> {
        let mut common: Option<BTreeSet<usize>> = None;
        for fb in cls {
            let Some(lhs) = fb
                .child_rule("FunBindAt")
                .and_then(|fba| fba.child_rule("LhsExpr"))
            else {
                return BTreeSet::new();
            };
            let strict: BTreeSet<usize> = lhs_args(lhs)
                .into_iter()
                .enumerate()
                .filter(|(_, p)| {
                    let strict = self.info.is_strict;
                    p.map_or(strict, |p| match self.pat_simple(p) {
                        Ok(pat) => matches!(self.outermost(pat), Pat::Bang(_)),
                        // A constructor of a body that is not inferred yet.
                        Err(_) if strict => p.child_rule("LazyPat").is_none(),
                        Err(_) => p.child_rule("BangPat").is_some(),
                    })
                })
                .map(|(i, _)| i)
                .collect();
            common = Some(match common {
                Some(c) => c.intersection(&strict).copied().collect(),
                None => strict,
            });
        }
        common.unwrap_or_default()
    }

    /// The functions of the module that wait for their first use, by symbol. Makes the others,
    /// which are the variables of patterns, `foreign` declarations, field selectors and
    /// pattern synonyms.
    fn library_functions<'a>(&mut self, root: &'a CstNode) -> R<Vec<(String, LibFn<'a>)>> {
        let decls = top_decls(root);
        let g = top_bindings(root);
        self.lower_patterns(&g)?;
        self.foreign_decls()?;
        self.field_selectors(&decls)?;
        self.lower_pat_syns()?;
        self.waiting_functions(root)
    }

    /// The functions `f'masked` of the library, as the symbols of `f` and of them (ADR 0250).
    fn masked_functions(&self, root: &CstNode) -> Vec<(String, String)> {
        let funs = top_bindings(root).funs;
        let pair = |(n, _): &(String, _)| {
            let plain = n.strip_suffix("'masked")?;
            Some((self.top_sym(plain), self.top_sym(n)))
        };
        funs.iter().filter_map(pair).collect()
    }

    fn waiting_functions<'a>(&self, root: &'a CstNode) -> R<Vec<(String, LibFn<'a>)>> {
        let decls = top_decls(root);
        let mut out = Vec::new();
        for (n, cls) in top_bindings(root).funs {
            let sym = self.top_sym(&n);
            for i in versions_to_make(self.prog.versions.functions.get(&sym), &n) {
                let f = LibFn::Fun(n.clone(), cls.clone());
                out.push((version_symbol(&sym, i), LibFn::Version(Box::new(f), i)));
            }
            out.push((sym, LibFn::Fun(n, cls)));
        }
        let mut instances = self.info.module_instances.iter();
        for td in decls {
            if let Some(cd) = td.child_rule("ClassDecl") {
                let cb = cd.child_rule("ClassBody").ok_or("bad class")?;
                let class = self.class_name(cb)?;
                for (m, cls) in body_decls(cb).funs {
                    let sym = self.default_sym(&class, &m)?;
                    out.push((sym, LibFn::Default(class.clone(), cb, m, cls)));
                }
            } else if let Some(id) = td.child_rule("InstanceDecl") {
                let ib = id.child_rule("InstBody").ok_or("bad instance")?;
                let i = *instances.next().ok_or("internal: instance count")?;
                let versions = self.prog.versions.instances.get(&i);
                for (m, cls) in body_decls(ib).funs {
                    let sym = self.inst_method_sym(i, &m)?;
                    for v in versions_to_make(versions, &m) {
                        let f = LibFn::Method(i, ib, m.clone(), cls.clone());
                        out.push((version_symbol(&sym, v), LibFn::Version(Box::new(f), v)));
                    }
                    out.push((sym, LibFn::Method(i, ib, m, cls)));
                }
                for v in versions_to_make(versions, "") {
                    let f = LibFn::Dictionary(i);
                    let sym = version_symbol(&self.instance(i).sym, v);
                    out.push((sym, LibFn::Version(Box::new(f), v)));
                }
                for m in self.shared_defaults(i)? {
                    out.push((self.inst_method_sym(i, &m)?, LibFn::Shared(i, m)));
                }
                out.push((self.instance(i).sym.clone(), LibFn::Dictionary(i)));
            }
        }
        for &i in &self.info.typeable_instances {
            out.push((self.instance(i).sym.clone(), LibFn::Typeable(i)));
        }
        Ok(out)
    }

    fn lower_library_function(&mut self, f: &LibFn) -> R<()> {
        match f {
            LibFn::Fun(n, cls) => self.lower_fun(n, cls),
            LibFn::Default(class, _, method, cls) => self.class_default(class, method, cls),
            LibFn::Method(i, _, method, cls) => self.instance_method(*i, method, cls),
            LibFn::Shared(i, method) => self.shared_default(*i, method),
            LibFn::Dictionary(i) => self.dictionary(*i),
            LibFn::Typeable(i) => self.typeable_instance(*i),
            LibFn::Version(..) => Err("internal: a version of a version".to_owned()),
        }
    }

    /// The symbol of the function `sym` in the version that is lowered.
    fn own_symbol(&self, sym: String) -> String {
        match &self.version {
            Some((i, _)) => version_symbol(&sym, *i),
            None => sym,
        }
    }

    /// The parameters `params` whose dictionaries the version that is lowered does not know.
    fn unknown_dicts(&self, mut params: Vec<String>) -> Vec<String> {
        if let Some((_, own)) = &self.version {
            params.retain(|p| !own.contains_key(p));
        }
        params
    }

    fn lower_decls(&mut self, is_entry: bool) -> R<()> {
        let decls = top_decls(self.root);
        let g = top_bindings(self.root);
        self.note_strictness(&g);
        for (n, cls) in &g.funs {
            self.lower_fun(n, cls)?;
        }
        self.lower_patterns(&g)?;
        self.foreign_decls()?;
        self.field_selectors(&decls)?;
        self.lower_pat_syns()?;
        let mut inst_i = 0;
        for td in &decls {
            if let Some(cd) = td.child_rule("ClassDecl") {
                let cb = cd.child_rule("ClassBody").ok_or("bad class")?;
                self.class_defaults(cb)?;
            } else if let Some(id) = td.child_rule("InstanceDecl") {
                let ib = id.child_rule("InstBody").ok_or("bad instance")?;
                let idx = *self
                    .info
                    .module_instances
                    .get(inst_i)
                    .ok_or("internal: instance count")?;
                inst_i += 1;
                self.instance_decl(idx, ib)?;
            }
        }
        for idx in self.info.typeable_instances.clone() {
            self.typeable_instance(idx)?;
        }
        let main = match self.info.main.clone() {
            _ if !is_entry => None,
            Some(o) => Some(match &o.resolved {
                // An overloaded `main` takes the dictionaries of `IO`.
                Resolved::Global(ValKind::Fn { sym, .. }) => {
                    app(sym.clone(), self.dict_exprs(&o.dicts)?)
                }
                _ => self.occ_apply_occ(&o, Vec::new())?,
            }),
            // The entry can be another module than `Main`.
            None => {
                let defined = g.funs.iter().any(|(n, _)| n == "main");
                defined.then(|| app(self.top_sym("main"), Vec::new()))
            }
        };
        if let Some(main) = main {
            let run = call_closure(force(main), vec![unit()]);
            let uncaught = app(
                exception_sym("uncaughtException"),
                vec![var("_hs_uncaught")],
            );
            let body = try_catch(
                let_in("_", run, int(0)),
                "_hs_uncaught",
                force(call_closure(force(uncaught), vec![unit()])),
            );
            self.out
                .funcs
                .push(simple_fn("_hs_main", false, Vec::new(), body));
            let mut entry = simple_fn(
                "mimoid_entry",
                true,
                Vec::new(),
                app("_hs_main", Vec::new()),
            );
            entry.ret_type = FrontendValType::Scalar;
            self.out.funcs.push(entry);
        }
        Ok(())
    }

    fn lower_fun(&mut self, n: &str, cls: &[&CstNode]) -> R<()> {
        let sym = self.own_symbol(self.top_sym(n));
        let dicts = self.info.binding_dicts.get(n).cloned().unwrap_or_default();
        let dicts = self.unknown_dicts(dicts);
        let arity = cls
            .first()
            .and_then(|fb| funbind_head(fb))
            .map_or(0, |h| h.1);
        let xs: Vec<String> = (0..arity).map(|i| format!("_x{i}")).collect();
        let body = self.with_scope(|s| s.fun_body(n, cls, &xs))?;
        let unlifted = self
            .prog
            .ifaces
            .get(self.module)
            .and_then(|iface| iface.values.get(n))
            .is_some_and(|vi| is_unlifted_ty(&vi.scheme.ty));
        if !unlifted {
            self.caf_candidate(&sym, n);
        }
        self.push_fn_with_hint(n, sym, dicts.into_iter().chain(xs).collect(), body);
        Ok(())
    }

    /// The variables that patterns bind.
    fn lower_patterns(&mut self, g: &Group) -> R<()> {
        for pb in &g.pats {
            let mut names = BTreeSet::new();
            pattern_binders(pb, &mut names);
            if names.is_empty() {
                continue;
            }
            let dicts = names
                .iter()
                .find_map(|n| self.info.binding_dicts.get(n))
                .cloned()
                .unwrap_or_default();
            if !dicts.is_empty() {
                for n in names {
                    let sym = self.top_sym(&n);
                    let body = self.pat_binding_variable(pb, &n)?;
                    self.push_fn_with_hint(&n, sym, dicts.clone(), body);
                }
                continue;
            }
            // The variables share the value that the pattern takes apart.
            let PatBinding {
                pat, text, value, ..
            } = self.with_scope(|s| s.pat_binding(pb))?;
            let mut in_order = Vec::new();
            collect_pat_vars(&pat, &mut in_order);
            let shared = self.lifted_name();
            self.caf_candidate(&shared, in_order.first().unwrap_or(&shared));
            self.push_fn(shared.clone(), Vec::new(), value);
            for n in names {
                let sym = self.top_sym(&n);
                let body = self.with_scope(|s| {
                    let mut tb = Vec::new();
                    let src = s.delay_var(app(shared.clone(), Vec::new()), &mut tb);
                    let v = s.select_binder(&pat, &text, &src, &n)?;
                    Ok(wrap(tb, v))
                })?;
                self.caf_candidate(&sym, &n);
                self.push_fn_with_hint(&n, sym, Vec::new(), body);
            }
        }
        Ok(())
    }

    /// Whether a constructor hides a type variable in the type of the field `f`.
    fn hides_field(&self, ctors: &[Arc<CtorInfo>], f: &str) -> bool {
        ctors.iter().any(|c| {
            let at = c.fields.iter().position(|x| x == f);
            at.is_some_and(|i| c.hides_field(i))
        })
    }

    fn field_selectors(&mut self, decls: &[&CstNode]) -> R<()> {
        let mut done = BTreeSet::new();
        for td in decls {
            let Some(dd) = td
                .child_rule("DataDecl")
                .or_else(|| td.child_rule("NewtypeDecl"))
            else {
                continue;
            };
            let ctors: Vec<Arc<CtorInfo>> = dd
                .child_rules("ConDef")
                .iter()
                .filter_map(|cd| cd.child_rule("ConId").map(text))
                .filter_map(|c| self.prog.ctors.get(&(self.module.to_owned(), c)).cloned())
                .collect();
            for f in ctors.iter().flat_map(|c| c.fields.clone()) {
                if !done.insert(f.clone()) || self.hides_field(&ctors, &f) {
                    continue;
                }
                let sym = self.top_sym(&f);
                if let [c] = ctors.as_slice()
                    && c.is_newtype
                {
                    let mut params: Vec<String> =
                        (0..c.field_dicts(0)).map(|j| format!("_fd{j}")).collect();
                    let args = params.iter().map(var).collect();
                    let body = force(self.call_value(var("_r"), args));
                    params.push("_r".to_owned());
                    self.push_fn(sym, params, body);
                    continue;
                }
                let mut alts = Vec::new();
                let mut dicts: Vec<String> = Vec::new();
                for c in &ctors {
                    let Some(i) = c.fields.iter().position(|x| *x == f) else {
                        continue;
                    };
                    let k = self.ctor(&c.module, &c.name)?;
                    let (tag, ir) = k.heap().unwrap_or((0, String::new()));
                    let fs: Vec<String> = (0..c.slots()).map(|j| format!("_sf{j}")).collect();
                    let field = var(fs[c.scheme.preds.len() + i].clone());
                    dicts = (0..c.field_dicts(i)).map(|j| format!("_fd{j}")).collect();
                    let args = dicts.iter().map(var).collect();
                    let body = force(self.call_value(field, args));
                    alts.push(alt(tag, &ir, fs, body));
                }
                let body = case_expr(
                    force(var("_r")),
                    alts,
                    Some(hs_failure(
                        Failure::RecSel,
                        &format!("No match in record selector {f}"),
                    )),
                );
                dicts.push("_r".to_owned());
                self.push_fn(sym, dicts, body);
            }
        }
        Ok(())
    }

    fn pat_to_expr(&mut self, p: &Pat) -> R<E> {
        match p {
            Pat::Var(x) => Ok(var(self.lookup_local(x)?)),
            Pat::Dict(n) => self.dict_expr(&Dict::Param(n.clone())),
            Pat::Bang(inner) => Ok(force(self.pat_to_expr(inner)?)),
            Pat::Con(c, args) => {
                let es = args
                    .iter()
                    .map(|a| self.pat_to_expr(a))
                    .collect::<R<Vec<_>>>()?;
                Ok(self.build_con(c, es))
            }
            Pat::Syn(match_sym, _, dicts, args) => {
                let ps = self
                    .prog
                    .pat_syns
                    .values()
                    .find(|p| p.match_sym == *match_sym)
                    .cloned()
                    .ok_or_else(|| {
                        format!("internal: unknown pattern synonym matcher '{match_sym}'")
                    })?;
                let sym = ps.builder_sym.ok_or_else(|| {
                    format!(
                        "unidirectional pattern synonym '{}' cannot be used in a builder",
                        ps.name
                    )
                })?;
                let mut binds = Vec::new();
                let mut es = self.dict_args(dicts, &mut binds)?;
                for a in args {
                    let e = self.pat_to_expr(a)?;
                    es.push(var(self.delay_var(e, &mut binds)));
                }
                Ok(wrap(binds, app(sym, es)))
            }
            Pat::Char(c) | Pat::UnboxedInt(c) => Ok(int(*c)),
            Pat::Num(n, lk) => {
                let (lt, _) = self
                    .info
                    .lit_pats
                    .get(lk)
                    .cloned()
                    .ok_or("internal: no type for a literal pattern")?;
                self.num_lit(n.clone(), &lt)
            }
            Pat::Str(s, lk) => {
                let (is_string, _) = self
                    .info
                    .str_lit_pats
                    .get(lk)
                    .cloned()
                    .ok_or("internal: no type for a string literal pattern")?;
                self.str_lit_expr(s, &is_string)
            }
            Pat::LongStr(s) => self.string(s),
            Pat::Wild
            | Pat::As(_, _)
            | Pat::Lazy(..)
            | Pat::View(_, _)
            | Pat::InOrder(_, _)
            | Pat::ErasedStateVars(_, _) => {
                Err("pattern cannot be used in an implicit bidirectional builder".to_owned())
            }
        }
    }

    /// The builder of a pattern synonym with `params` arguments, whose equations take `arity`
    /// arguments (ADR 0202). The result of the equations takes the other arguments, or is a
    /// function of the other arguments of the equations.
    fn pat_syn_clauses(
        &mut self,
        name: &str,
        params: usize,
        arity: usize,
        clauses: &[CstNode],
    ) -> R<(Vec<String>, E)> {
        let mut xs: Vec<String> = (0..params.max(arity)).map(|_| self.fresh("_a")).collect();
        let clauses: Vec<&CstNode> = clauses.iter().collect();
        let body = self.with_scope(|s| s.fun_body(name, &clauses, &xs[..arity]))?;
        if arity <= params {
            let rest = xs[arity..].iter().map(var).collect();
            let body = self.call_value(body, rest);
            return Ok((xs, body));
        }
        let more = xs.split_off(params);
        let body = self.make_lambda(more, body);
        Ok((xs, body))
    }

    fn lower_pat_syns(&mut self) -> R<()> {
        let syns = self.info.pat_syns.clone();
        for ps in syns {
            let rhs_pat = self.pat_expr(&ps.pat_rhs)?;
            let dicts = self
                .info
                .binding_dicts
                .get(&ps.name)
                .cloned()
                .unwrap_or_default();
            let with_dicts = |params: Vec<String>| -> Vec<String> {
                dicts.iter().cloned().chain(params).collect()
            };
            let scrut_var = "_ps_scrut".to_owned();
            let fail_expr = if ps.params.is_empty() {
                bool_lit(false)
            } else {
                let nothing_ctor = self.ctor("Prelude", "Nothing")?;
                self.build_con(&nothing_ctor, Vec::new())
            };
            let just_ctor = self.ctor("Prelude", "Just")?;
            let match_body = self.with_scope(|s| {
                s.pat(
                    &rhs_pat,
                    &scrut_var,
                    &fail_expr,
                    &mut |s| match ps.params.as_slice() {
                        [] => Ok(bool_lit(true)),
                        [p] => {
                            let pv = s.lookup_local(p)?;
                            Ok(s.build_con(&just_ctor, vec![var(pv)]))
                        }
                        many => {
                            let elems = many
                                .iter()
                                .map(|p| Ok(var(s.lookup_local(p)?)))
                                .collect::<R<Vec<_>>>()?;
                            let tup = s.build_con(&Ctor::Tuple(elems.len()), elems);
                            Ok(s.build_con(&just_ctor, vec![tup]))
                        }
                    },
                )
            })?;
            self.push_fn(
                ps.match_sym.clone(),
                with_dicts(vec![scrut_var]),
                match_body,
            );

            if let Some(builder_sym) = &ps.builder_sym {
                let (b_params, body) = match &ps.builder {
                    Some(PatSynBuilder::Expr(bp, be)) => {
                        let body = self.with_scope(|s| {
                            for p in bp {
                                s.bind_local(p, p);
                            }
                            s.expr(be)
                        })?;
                        (bp.clone(), body)
                    }
                    Some(PatSynBuilder::Clauses { arity, clauses }) => {
                        self.pat_syn_clauses(&ps.name, ps.params.len(), *arity, clauses)?
                    }
                    None => {
                        let bp = ps.params.clone();
                        let body = self.with_scope(|s| {
                            for p in &bp {
                                s.bind_local(p, p);
                            }
                            s.pat_to_expr(&rhs_pat)
                        })?;
                        (bp, body)
                    }
                };
                self.push_fn(builder_sym.clone(), with_dicts(b_params), body);
            }

            if ps.is_record {
                let (just_tag, just_name) = just_ctor.heap().unwrap_or((0, String::new()));
                for (i, f) in ps.params.iter().enumerate() {
                    let r_var = "_r".to_owned();
                    let args = with_dicts(vec![r_var.clone()]);
                    let called = app(ps.match_sym.clone(), args.iter().map(var).collect());
                    let inner = self.fresh("_ps_v");
                    let err_expr =
                        hs_failure(Failure::RecSel, &format!("No match in record selector {f}"));
                    let body = if ps.params.len() == 1 {
                        case_expr(
                            force(called),
                            vec![alt(
                                just_tag,
                                &just_name,
                                vec![inner.clone()],
                                force(var(inner)),
                            )],
                            Some(err_expr),
                        )
                    } else {
                        let fs: Vec<String> =
                            (0..ps.params.len()).map(|j| format!("_sf{j}")).collect();
                        let picked = force(var(fs[i].clone()));
                        let (t_tag, t_name) = Ctor::Tuple(ps.params.len())
                            .heap()
                            .unwrap_or((0, String::new()));
                        case_expr(
                            force(called),
                            vec![alt(
                                just_tag,
                                &just_name,
                                vec![inner.clone()],
                                case_expr(
                                    force(var(inner)),
                                    vec![alt(t_tag, &t_name, fs, picked)],
                                    None,
                                ),
                            )],
                            Some(err_expr),
                        )
                    };
                    let sym = self.top_sym(f);
                    self.push_fn(sym, args, body);
                }
            }
        }
        Ok(())
    }

    /// The qualified name of the class that `cb` declares.
    fn class_name(&self, cb: &CstNode) -> R<String> {
        let name = cb.child_rule("ConId").map(text).ok_or("bad class")?;
        Ok(format!("{}.{name}", self.module))
    }

    fn class_defaults(&mut self, cb: &CstNode) -> R<()> {
        let class = self.class_name(cb)?;
        for (m, cls) in &body_decls(cb).funs {
            self.class_default(&class, m, cls)?;
        }
        Ok(())
    }

    fn class_default(&mut self, class: &str, m: &str, cls: &[&CstNode]) -> R<()> {
        let ci = self.class(class)?.clone();
        {
            let arity = cls
                .first()
                .and_then(|fb| funbind_head(fb))
                .map_or(0, |h| h.1);
            let signature = ci.default_of(m).and_then(|d| d.signature.as_ref());
            let n_mctx = signature
                .or_else(|| ci.methods.iter().find(|(n, _)| n == m).map(|(_, s)| s))
                .map_or(0, |s| s.preds.len());
            let xs: Vec<String> = (0..arity).map(|i| format!("_x{i}")).collect();
            let body = self.with_scope(|s| s.fun_body(m, cls, &xs))?;
            let sym = self.default_sym(class, m)?;
            let params: Vec<String> = std::iter::once("_cls_dict".to_owned())
                .chain((0..n_mctx).map(|i| format!("_mctx{i}")))
                .chain(xs)
                .collect();
            self.push_fn(sym, params, body);
        }
        Ok(())
    }

    /// The dictionary of an instance of `Typeable`: the `TypeRep` of its type (ADR 0190).
    fn typeable_instance(&mut self, idx: usize) -> R<()> {
        let ii = self.instance(idx).clone();
        let ctx: Vec<String> = (0..ii.context.len()).map(|i| format!("_ctx{i}")).collect();
        let (ctor, args) = match ii.heads.as_slice() {
            [Ty::Con(c)] => {
                let name = base_of(c);
                let module = c.strip_suffix(name).unwrap_or("");
                (
                    "Prim'TyCon",
                    vec![str_lit(module.trim_end_matches('.')), str_lit(name)],
                )
            }
            _ => ("Prim'TyApp", ctx.iter().map(var).collect()),
        };
        let ctor = self.ctor(EXCEPTION_MODULE, ctor)?;
        let body = self.build_con(&ctor, args);
        if ctx.is_empty() {
            let head = ii.heads.iter().map(instance_head).collect::<String>();
            self.caf_candidate(&ii.sym, format_args!("Typeable {head}"));
        }
        self.push_fn(ii.sym, ctx, body);
        Ok(())
    }

    fn instance_decl(&mut self, idx: usize, ib: &CstNode) -> R<()> {
        for (m, cls) in &body_decls(ib).funs {
            self.instance_method(idx, m, cls)?;
        }
        for m in self.shared_defaults(idx)? {
            self.shared_default(idx, &m)?;
        }
        self.dictionary(idx)
    }

    /// The parameters for the dictionaries of the context of an instance.
    fn context_params(ii: &InstInfo) -> Vec<String> {
        (0..ii.context.len()).map(|i| format!("_ctx{i}")).collect()
    }

    fn instance_method(&mut self, idx: usize, m: &str, cls: &[&CstNode]) -> R<()> {
        let ii = self.instance(idx).clone();
        let ci = self.class(&ii.class)?.clone();
        let class_name = base_of(&ii.class);
        let ctx = Self::context_params(&ii);
        let arity = cls
            .first()
            .and_then(|fb| funbind_head(fb))
            .map_or(0, |h| h.1);
        let n_mctx = ci
            .methods
            .iter()
            .find(|(n, _)| n == m)
            .map_or(0, |(_, s)| s.preds.len());
        let xs: Vec<String> = (0..arity).map(|i| format!("_x{i}")).collect();
        let body = self.with_scope(|s| s.fun_body(m, cls, &xs))?;
        let params = self
            .unknown_dicts(ctx)
            .into_iter()
            .chain((0..n_mctx).map(|i| format!("_mctx{i}")))
            .chain(xs)
            .collect();
        let sym = self.own_symbol(self.inst_method_sym(idx, m)?);
        if ci
            .methods
            .iter()
            .any(|(n, s)| n == m && !is_unlifted_ty(&s.ty))
        {
            self.caf_candidate(&sym, format_args!("{class_name}.{m}"));
        }
        self.push_fn(sym, params, body);
        Ok(())
    }

    /// The default methods of which the instance `idx` has one shared value.
    fn shared_defaults(&self, idx: usize) -> R<Vec<String>> {
        let ci = self.class(&self.instance(idx).class)?;
        Ok(ci
            .defaults
            .iter()
            .filter(|d| self.prog.shares_default(idx, &d.method))
            .map(|d| d.method.clone())
            .collect())
    }

    fn shared_default(&mut self, idx: usize, m: &str) -> R<()> {
        let ii = self.instance(idx).clone();
        let class_name = base_of(&ii.class);
        let sym = self.inst_method_sym(idx, m)?;
        let this = app(ii.sym.clone(), Vec::new());
        let default = self.default_sym(&ii.class, m)?;
        let mut dicts = vec![this.clone()];
        if let Some(signed) = ii.default_dicts.get(m) {
            dicts.extend(self.default_dicts(signed, this, Vec::new())?);
        }
        let body = self.call_known(&default, dicts, Vec::new(), 0);
        self.caf_candidate(&sym, format_args!("{class_name}.{m}"));
        self.push_fn(sym, Vec::new(), body);
        Ok(())
    }

    fn dictionary(&mut self, idx: usize) -> R<()> {
        let mut ii = self.instance(idx).clone();
        ii.sym = self.own_symbol(ii.sym);
        let mut version = None;
        if let Some((i, own)) = &self.version {
            let known = |d: &mut Dict| *d = self.prog.known_dict(d, own);
            ii.supers.iter_mut().for_each(known);
            ii.default_dicts.values_mut().flatten().for_each(known);
            ii.via.iter_mut().map(|v| &mut v.dict).for_each(known);
            version = Some(*i);
        }
        let ci = self.class(&ii.class)?.clone();
        let class_name = base_of(&ii.class);
        let ctx = self.unknown_dicts(Self::context_params(&ii));
        // Superclass dictionaries, then the methods.
        let mut binds = Vec::new();
        let ctx_vars: Vec<E> = ctx.iter().map(var).collect();
        let this = self.fresh("_self");
        binds.push(Bind {
            name: this.clone(),
            value: force(app(ii.sym.clone(), ctx_vars.clone())),
            strict: false,
            pure: false,
        });
        let mut fields = Vec::new();
        for d in &ii.supers {
            let e = self.dict_expr(d)?;
            fields.push(self.delay(e, &mut binds));
        }
        for (mi, (m, ms)) in ci.methods.iter().enumerate() {
            let n_mctx = ms.preds.len();
            let f = if let Some(v) = &ii.via {
                let inside = self.dict_expr(&v.dict)?;
                self.select(inside, &ii.class, ci.supers.len() + mi)?
            } else if ii.methods.iter().any(|x| x.0 == *m) {
                let (sym, ar) = self.method_function(idx, version, m)?;
                if ar + n_mctx == 0 {
                    app(sym, ctx_vars.clone())
                } else {
                    self.pap(&sym, ctx.len() + n_mctx + ar, ctx_vars.clone())
                }
            } else if self.prog.shares_default(idx, m) {
                app(self.inst_method_sym(idx, m)?, Vec::new())
            } else if let Some(signed) = ii.default_dicts.get(m) {
                let sym = self.default_sym(&ii.class, m)?;
                let ar = ci.default_of(m).map_or(0, |d| d.arity);
                if n_mctx == 0 {
                    let own = var(this.clone());
                    let mut dicts = vec![own.clone()];
                    dicts.extend(self.default_dicts(signed, own, Vec::new())?);
                    self.call_known(&sym, dicts, Vec::new(), ar)
                } else {
                    // A function of the dictionaries of the method.
                    let mut dicts = vec![var(OWN_DICT)];
                    dicts.extend(self.dict_exprs(signed)?);
                    let body = self.call_known(&sym, dicts, Vec::new(), ar);
                    let params: Vec<String> = std::iter::once(OWN_DICT.to_owned())
                        .chain(ctx.iter().cloned())
                        .chain((0..n_mctx).map(|i| format!("_mctx{i}")))
                        .collect();
                    let sym = derived_symbol(&ii.sym, &format!("dm{mi}"));
                    let total = params.len();
                    self.push_fn(sym.clone(), params, body);
                    let mut own = vec![var(this.clone())];
                    own.extend(ctx_vars.iter().cloned());
                    self.pap(&sym, total, own)
                }
            } else if let Some(ClassDefault { arity: ar, .. }) = ci.default_of(m) {
                let sym = self.default_sym(&ii.class, m)?;
                if *ar + n_mctx == 0 {
                    app(sym, vec![var(this.clone())])
                } else {
                    self.pap(&sym, 1 + n_mctx + ar, vec![var(this.clone())])
                }
            } else {
                hs_failure(
                    Failure::NoMethod,
                    &format!("No instance nor default method for class operation {m}\n"),
                )
            };
            fields.push(self.delay(f, &mut binds));
        }
        let name = dict_ctor_name(&ii.class);
        let body = wrap(binds, con(ctor_hash(&name), name, fields));
        let head = ii
            .heads
            .iter()
            .map(instance_head)
            .collect::<Vec<_>>()
            .join(" ");
        self.caf_candidate(&ii.sym, format_args!("{class_name} {head}"));
        self.push_fn(ii.sym.clone(), ctx, body);
        Ok(())
    }
}

/// The head of an instance as it is written, without the modules of its types.
fn instance_head(head: &Ty) -> String {
    let text = head.unqualified().to_string();
    if text.contains(' ') && !text.starts_with(['[', '(']) {
        format!("({text})")
    } else {
        text
    }
}

pub(crate) fn clean_hs_sym(s: &str) -> String {
    let trimmed = s.trim();
    let mut out = String::with_capacity(trimmed.len() + 4);
    for ch in trimmed.chars() {
        match ch {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '_' => out.push(ch),
            '\'' => out.push_str("_p"),
            '.' => out.push_str("__"),
            '<' => out.push_str("_lt"),
            '>' => out.push_str("_gt"),
            '=' => out.push_str("_eq"),
            '*' => out.push_str("_st"),
            '+' => out.push_str("_pl"),
            '-' => out.push_str("_mn"),
            '/' => out.push_str("_dv"),
            '$' => out.push_str("_dl"),
            ':' => out.push_str("_cl"),
            '|' => out.push_str("_br"),
            '!' => out.push_str("_ex"),
            '&' => out.push_str("_am"),
            '^' => out.push_str("_ct"),
            _ => out.push('_'),
        }
    }
    if out.is_empty() {
        "_hs".to_owned()
    } else {
        out
    }
}

/// ADR 0049 I4: names starting with `prim'` are reserved for the base library.
pub(crate) fn check_reserved_names(blk: &CstNode) -> Result<(), String> {
    let names_in = |nodes: Vec<&CstNode>| -> Vec<String> {
        nodes
            .into_iter()
            .flat_map(|n| n.find_all("QName"))
            .map(clean_hs_name)
            .collect()
    };
    let sig_names = nested_rules(blk, "TypeSig")
        .into_iter()
        .flat_map(|ts| ts.child_rules("VarName"))
        .map(clean_hs_name);
    let lhs = nested_rules(blk, "FunBind")
        .into_iter()
        .filter_map(|fb| fb.child_rule("FunBindAt")?.child_rule("LhsExpr"))
        .collect();
    let binds = nested_rules(blk, "PatBindStmt")
        .into_iter()
        .filter_map(|pb| pb.child_rule("Expr"))
        .collect();
    sig_names
        .chain(names_in(lhs))
        .chain(names_in(nested_rules(blk, "LamPat")))
        .chain(names_in(binds))
        .find(|n| crate::types::base_of(n).starts_with("prim'"))
        .map_or(Ok(()), |n| {
            Err(format!(
                "reserved name '{n}': names starting with prim' are reserved for the base library"
            ))
        })
}

/// All descendant rules of `kind`, including ones nested inside a match.
fn nested_rules<'a>(node: &'a CstNode, kind: &str) -> Vec<&'a CstNode> {
    let own = (!node.is_token && node.kind == kind).then_some(node);
    own.into_iter()
        .chain(node.children.iter().flat_map(|c| nested_rules(c, kind)))
        .collect()
}

fn clean_hs_name(qn: &CstNode) -> String {
    let raw = qn.collect_text().trim().to_owned();
    if let Some(inner) = raw.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        return inner.trim().to_owned();
    }
    raw
}

fn parse_hs_char(raw: &str) -> R<i64> {
    let inner = raw
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .ok_or_else(|| format!("invalid Haskell character literal '{raw}'"))?;
    let decoded = unescape_haskell_string(inner)?;
    match decoded.as_slice() {
        &[c] => Ok(i64::from(c)),
        _ => Err(format!("invalid Haskell character literal '{raw}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
    use mimoid_lang_common::ir::make_mimoid_entry;

    fn candidate(func: &str) -> CafCandidate {
        CafCandidate {
            func: func.to_owned(),
            source_name: format!("Main.{func}"),
        }
    }

    /// A body that changes state or prints itself moves to a hidden function, because
    /// `cafs` takes no such body.
    #[test]
    fn adr0220_i1_direct_effects_move_to_a_hidden_function() {
        let value = |name: &str, body: E| simple_fn(name, false, Vec::new(), body);
        let print = |s: &str| host_call(None, "rt_putstr", vec![str_lit(s)]);
        let get = |cell: &str| prim(PrimOp::RefGet, vec![app(cell, Vec::new())]);
        let set = |n: i64| {
            let next = prim(PrimOp::Add, vec![get("cell"), int(n)]);
            prim(PrimOp::RefSet, vec![app("cell", Vec::new()), next])
        };
        let is_two = if_else(
            prim(PrimOp::Eq, vec![get("cell"), int(2)]),
            print(" two\n"),
            print(" other\n"),
        );
        let steps = [
            set(1),
            set(1),
            app("shown", vec![]),
            app("shown", vec![]),
            is_two,
        ];
        let main = steps
            .into_iter()
            .rev()
            .fold(int(0), |rest, step| let_in("_", step, rest));
        let mut core = make_module(
            "haskell",
            CtorRegistry::default(),
            vec![
                value("cell", prim(PrimOp::RefNew, vec![int(0)])),
                value("shown", let_in("_", print("E"), int(5))),
                value("number", int(3)),
                value(
                    "big",
                    E::BigIntLit {
                        words: vec![0, 1],
                        neg: false,
                    },
                ),
                value(
                    "_hs_main",
                    let_in(
                        "_",
                        app("number", vec![]),
                        let_in("_", app("big", vec![]), main),
                    ),
                ),
                make_mimoid_entry("_hs_main"),
            ],
        );
        let names = ["cell", "shown", "number", "big", "unused", "cell"];
        declare_cafs(
            &mut core,
            names.map(candidate).into(),
            vec!["mimoid_entry".to_owned()],
        )
        .expect("declare");
        core.validate().expect("valid");
        let cafs: Vec<&str> = core.cafs.iter().map(|c| c.func.as_str()).collect();
        assert_eq!(cafs, ["cell", "shown", "big"]);
        let exists = |name: &str| core.funcs.iter().any(|f| f.name == name);
        assert!(exists("cell__1effects") && exists("shown__1effects"));
        assert!(!exists("big__1effects"));
        assert_e2e_without_and_with_optimization(&[core], "E two\n");
    }
}
