//! CST -> `FrontendCoreModule` lowering for OCaml 5 via `libpeghs` (`OCaml.hpeg`).

mod ctors;
mod format_forwarders;
mod labelled;
mod packages;
mod scanf;
mod variant_patterns;

pub(crate) use ctors::{again, library_modules, record, variant};
#[cfg(test)]
pub(crate) use labelled::signature_labels;

use crate::compare;
use crate::exit;
use crate::externs;
use crate::files;
use crate::gate::{self, FormErrors};
use crate::labels::{self, Vars};
use crate::numbers;
use crate::printf::{self, Conversion, ConversionKind, FormatPart, Padding, Precision, Side, Sign};
use crate::stdlib;
use mimoid::frontend_ir::{
    CafDecl, CycleMode, FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc,
    FrontendHandler, FrontendRecBinding, HandlerKind, OriginId, PrimOp, RuntimeOrigin,
};
use mimoid_lang_common::ast_kit::{
    FieldPat, FieldRef, Pat, PatArm, collect_free_vars, compile_pat_arms_or, read_field,
    resolve_group_captures,
};
use mimoid_lang_common::cli::{ModuleFrontend, SourceEncoding, SourceText};
use mimoid_lang_common::escape;
use mimoid_lang_common::hex_float::{ldexp, read_hex_float};
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, call_closure, case_expr, clean_sym, ctor_hash, float_lit,
    handle_expr, if_else, int, let_in, make_con, make_module, perform, prim, resume_expr,
    rt_putstr, simple_fn, str_lit, str_of_bytes, stub_extern_func, throw_expr, try_catch, unit,
    unsupported, var, while_loop,
};
use mimoid_lang_common::labels::{LabelType, ParamLabel, Space};
use mimoid_lang_common::lazy_value::{self, RecValues};
use mimoid_lang_common::names::{
    ExportedName, ModuleEntry, ModuleInterface, ModulePath, NameEnv, NameKind, derived_symbol,
    generated_symbol, qualified_symbol,
};
use mimoid_lang_common::peghs::{
    CstNode, PeghsGrammar, Pos, unknown_module, unresolved_name, unsupported_declaration,
};
use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, OnceLock, RwLock};

pub(crate) const OCAML_GRAMMAR: &str = include_str!("../grammar/OCaml.hpeg");
const OCAML_TRIVIA: &[&str] = &["Ws", "Comment", "LineDirective", "Shebang"];

/// The thunk of a lazy value, whose module has [`LAZY_CYCLE_MESSAGE`] as its only origin.
const LAZY_CYCLE: CycleMode = CycleMode::BlackholeAt(OriginId(0));
const LAZY_CYCLE_MESSAGE: &str =
    "ocaml: a lazy value needs its own value (CamlinternalLazy.Undefined)\n";

const TAG_NIL: u32 = 100;
const TAG_CONS: u32 = 101;
const TAG_NONE: u32 = 102;
const TAG_SOME: u32 = 103;
const TAG_TUPLE2: u32 = 104;
pub(crate) const TAG_TUPLE3: u32 = 105;
const TAG_TUPLE4: u32 = 106;

/// Standard-library modules whose `open`, `let open` and `module U = M` are skipped instead
/// of reported as an unknown module (ADR 0052). Since ADR 0064 this holds only for the modules
/// the embedded standard library does not have (`Printf`, `Format`, `Sys`, ..); an embedded
/// module is resolved like an input. A module among the inputs with the same name takes
/// precedence.
pub const STDLIB_MODULES: &[&str] = &[
    "Stdlib",
    "Arg",
    "Array",
    "ArrayLabels",
    "Atomic",
    "Bigarray",
    "Bool",
    "Buffer",
    "Bytes",
    "BytesLabels",
    "Callback",
    "Char",
    "Complex",
    "Condition",
    "Digest",
    "Domain",
    "Dynarray",
    "Effect",
    "Either",
    "Ephemeron",
    "Filename",
    "Float",
    "Format",
    "Fun",
    "Gc",
    "Hashtbl",
    "In_channel",
    "Int",
    "Int32",
    "Int64",
    "Lazy",
    "Lexing",
    "List",
    "ListLabels",
    "Map",
    "Marshal",
    "MoreLabels",
    "Mutex",
    "Nativeint",
    "Obj",
    "Oo",
    "Option",
    "Out_channel",
    "Parsing",
    "Pqueue",
    "Printexc",
    "Printf",
    "Queue",
    "Random",
    "Result",
    "Scanf",
    "Semaphore",
    "Seq",
    "Set",
    "Stack",
    "StdLabels",
    "String",
    "StringLabels",
    "Sys",
    "Type",
    "Uchar",
    "Unit",
    "Weak",
];

/// The longest `;` sequence that is lowered as one chain of `let`s (ADR 0059).
const SEQ_CHAIN_MAX: usize = 256;

fn is_stdlib_module(path: &[String]) -> bool {
    path.first()
        .is_some_and(|m| STDLIB_MODULES.contains(&m.as_str()) && stdlib::find_name(m).is_none())
}

fn grammar() -> Result<&'static PeghsGrammar, String> {
    static GRAMMAR: OnceLock<PeghsGrammar> = OnceLock::new();
    if let Some(g) = GRAMMAR.get() {
        return Ok(g);
    }
    let loaded = PeghsGrammar::load(OCAML_GRAMMAR, None)?;
    let _ = GRAMMAR.set(loaded);
    GRAMMAR
        .get()
        .ok_or_else(|| "failed to cache OCaml grammar".to_owned())
}

pub fn dump_cst(source: &str) -> Result<String, String> {
    let out = grammar()?.parse_cst(source, OCAML_TRIVIA)?;
    Ok(out.cst.debug_tree(8))
}

/// The OCaml frontend for the two-phase CLI driver (ADR 0052).
pub const FRONTEND: ModuleFrontend = ModuleFrontend {
    parse: |src| {
        let parsed = parse(&src.text);
        if parsed.is_err() && src.path.extension().is_some_and(|ext| ext == "mli") {
            labelled::parse_signature(&src.text).or(parsed)
        } else {
            parsed
        }
    },
    collect_interface: |src, cst, idx| collect_interface(&src.path, cst, idx),
    compile_source: compile_source_text,
    dump_cst,
    compile_library: Some(compile_library),
    infer: None,
};

pub fn parse(source: &str) -> Result<CstNode, String> {
    Ok(grammar()?.parse_cst(source, OCAML_TRIVIA)?.cst)
}

/// An `external` (ADR 0064): its primitive (the first string of the declaration), its arity
/// (the arrows of its type) and whether it returns a `float`.
#[derive(Debug, Clone)]
pub(crate) struct ExternInfo {
    pub(crate) prim: String,
    pub(crate) arity: usize,
    pub(crate) ret_float: bool,
}

/// The number of arrows of a type at the top level and the type after the last one.
fn arrow_arity(ty: &str) -> (usize, String) {
    let bytes = ty.as_bytes();
    let mut depth = 0i32;
    let mut parts = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'-' if depth == 0 && bytes.get(i + 1) == Some(&b'>') => {
                parts.push(&ty[start..i]);
                start = i + 2;
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&ty[start..]);
    let last = parts.last().map_or("", |p| p.trim()).to_owned();
    (parts.len() - 1, last)
}

/// The name and the `ExternInfo` of `external name : ty = "prim" ..`.
fn primitive_decl(pd: &CstNode) -> Option<(String, ExternInfo)> {
    let name = clean_val_ident(pd.child_rule("ValIdent")?);
    let ty = pd.child_rule("PossiblyPolyType")?.collect_text();
    let sc = pd.child_rule("StringConst")?;
    let lit = find_first_token_kind(sc, "StringLit")?;
    let prim = lit.text.trim().trim_matches('"').to_owned();
    let (arity, ret) = arrow_arity(&ty);
    let ret_float = ret == "float";
    Some((
        name,
        ExternInfo {
            prim,
            arity,
            ret_float,
        },
    ))
}

/// The `external`s of the module `path` whose body is `st` and of its nested modules, by
/// symbol (ADR 0064).
fn structure_externs(path: &ModulePath, st: Option<&CstNode>, out: &mut Vec<(String, ExternInfo)>) {
    let items = flat_items(st);
    for si in &items {
        if let Some(pd) = si
            .child_rule("LocalStructureItem")
            .and_then(|l| l.child_rule("PrimitiveDecl"))
            && let Some((name, info)) = primitive_decl(pd)
        {
            out.push((qualified_symbol(path, &name), info));
        }
    }
    for (name, body) in nested_structs(&items) {
        structure_externs(&path.child(&name), body, out);
    }
}

/// The `external`s of a module file and its nested modules, by symbol.
pub(crate) fn module_externs(path: &ModulePath, cst: &CstNode) -> Vec<(String, ExternInfo)> {
    let mut out = Vec::new();
    structure_externs(path, cst.child_rule("Structure"), &mut out);
    out
}

/// The `external`s of the library metadata `lib`, by symbol.
fn lib_meta_extern_map(lib: &[stdlib::LibMetaRef<'_>]) -> BTreeMap<String, ExternInfo> {
    lib.iter().flat_map(|m| m.externs.iter().cloned()).collect()
}

/// The modules a file names: every component of every module path in it (ADR 0064). They are
/// the roots of the embedded standard library the file needs.
fn module_roots(cst: &CstNode) -> Vec<ModulePath> {
    let mut names = BTreeSet::new();
    for kind in ["ModLongident", "ModExtLongident"] {
        for ml in cst.find_all(kind) {
            for part in ml.collect_text().split('.') {
                let part = part.trim();
                if part.starts_with(|c: char| c.is_ascii_uppercase()) {
                    names.insert(part.to_owned());
                }
            }
        }
    }
    if names.contains("Printf")
        || cst
            .find_all("ValIdent")
            .iter()
            .any(|v| v.collect_text().trim() == "bprintf")
    {
        names.insert("Buffer".to_owned());
    }
    names.into_iter().map(|n| ModulePath(vec![n])).collect()
}

/// The body of the function an `external` lowers to, from the table (ADR 0064).
fn extern_fn(
    fresh: &mut Fresh,
    sym: &str,
    info: &ExternInfo,
    build: externs::Builder,
) -> FrontendFunc {
    let params: Vec<String> = (0..info.arity).map(|_| fresh.fresh("_xa")).collect();
    let args: Vec<FrontendExpr> = params.iter().map(var).collect();
    let body = build(fresh, &args);
    simple_fn(sym, true, params, body)
}

/// Defines a function that calls `f` with an expression, then with each expression in it.
macro_rules! expr_walker {
    ($name:ident, $expr:ty, $iter:ident) => {
        pub(crate) fn $name(e: $expr, f: &mut dyn FnMut($expr)) {
            use FrontendExpr as E;
            f(e);
            match e {
                E::Var(_)
                | E::IntLit(_)
                | E::BoolLit(_)
                | E::StrLit(_)
                | E::HostOpaqueLit { .. }
                | E::BigIntLit { .. }
                | E::FloatLit(_)
                | E::UnitLit
                | E::MakeEffectWitness { .. } => {}
                E::Erased => {}
                E::Let { value, body, .. } | E::LetThunk { value, body, .. } => {
                    $name(value, f);
                    $name(body, f);
                }
                E::LetRec { bindings, body } => {
                    bindings
                        .$iter()
                        .for_each(|FrontendRecBinding { value, .. }| $name(value, f));
                    $name(body, f);
                }
                E::Force(x) | E::Resume(x) | E::Throw(x) | E::Assume { body: x, .. } => {
                    $name(x, f);
                }
                E::Join { body, cont, .. } => {
                    $name(body, f);
                    $name(cont, f);
                }
                E::Jump { args, .. }
                | E::Prim { args, .. }
                | E::MakeCon { fields: args, .. }
                | E::BuiltinCall { args, .. }
                | E::HostCall { args, .. }
                | E::App { args, .. }
                | E::Closure { captures: args, .. }
                | E::Perform { args, .. } => args.$iter().for_each(|a| $name(a, f)),
                E::CallClosure { closure, args, .. } => {
                    $name(closure, f);
                    args.$iter().for_each(|a| $name(a, f));
                }
                E::Case {
                    scrutinee,
                    alts,
                    default,
                } => {
                    $name(scrutinee, f);
                    alts.$iter()
                        .for_each(|FrontendAlt { body, .. }| $name(body, f));
                    if let Some(d) = default {
                        $name(d, f);
                    }
                }
                E::If {
                    cond,
                    then_br,
                    else_br,
                } => {
                    $name(cond, f);
                    $name(then_br, f);
                    $name(else_br, f);
                }
                E::Handle {
                    body,
                    handlers,
                    ret,
                } => {
                    $name(body, f);
                    handlers
                        .$iter()
                        .for_each(|FrontendHandler { body, .. }| $name(body, f));
                    if let Some((_, r)) = ret {
                        $name(r, f);
                    }
                }
                E::While { cond, body } => {
                    $name(cond, f);
                    $name(body, f);
                }
                E::TryCatch { body, handler, .. } => {
                    $name(body, f);
                    $name(handler, f);
                }
                E::RecordMake { fields } => {
                    fields.$iter().for_each(|(_, v)| $name(v, f));
                }
                E::RecordGet { record, .. } => $name(record, f),
                E::RecordSet { record, value, .. } => {
                    $name(record, f);
                    $name(value, f);
                }
            }
        }
    };
}
expr_walker!(for_each_expr, &FrontendExpr, iter);
expr_walker!(for_each_expr_mut, &mut FrontendExpr, iter_mut);

/// Calls `f` with the name in each `App` and `Closure` of `e`.
pub(crate) fn for_each_ref(e: &FrontendExpr, f: &mut dyn FnMut(&String)) {
    for_each_expr(e, &mut |e| {
        if let FrontendExpr::App { func, .. } | FrontendExpr::Closure { func, .. } = e {
            f(func);
        }
    });
}

/// [`for_each_ref`], to change the names.
pub(crate) fn for_each_ref_mut(e: &mut FrontendExpr, f: &mut dyn FnMut(&mut String)) {
    for_each_expr_mut(e, &mut |e| {
        if let FrontendExpr::App { func, .. } | FrontendExpr::Closure { func, .. } = e {
            f(func);
        }
    });
}

/// The functions and values each `App` and `Closure` of `e` names.
fn collect_refs(e: &FrontendExpr, out: &mut Vec<String>) {
    for_each_ref(e, &mut |s| out.push(s.clone()));
}

/// A definition of a library module that the lowering can be asked for.
enum LibDef {
    /// A `let` item (all of its `and` bindings), and how many steps of its module it sees.
    Let(&'static CstNode, usize),
    /// An `external`.
    Extern(&'static CstNode),
}

/// The lowering context of one module (or nested module) of the library.
struct LibCtx {
    file: String,
    ctx: LowerCtx,
}

/// Build the lowering contexts of the module `path` whose body is `st` and of its nested
/// modules, and index their definitions by symbol.
fn lib_contexts(
    file: &str,
    path: &ModulePath,
    st: Option<&'static CstNode>,
    mut ctx: LowerCtx,
    ctxs: &mut Vec<LibCtx>,
    index: &mut BTreeMap<String, (usize, LibDef)>,
) {
    let items = flat_items(st);
    ctx.register_items(&items);
    for si in &items {
        let Some(lsi) = si.child_rule("LocalStructureItem") else {
            continue;
        };
        if let Some(decl) = lsi.child_rule("OpenDecl") {
            let _ = ctx.open_module(decl);
        } else if let Some(mb) = lsi.child_rule("ModuleBinding")
            && let Some((name, target)) = module_alias(lsi)
        {
            let _ = ctx.bind_module_alias(mb, name, &target);
        }
    }
    let me = ctxs.len();
    let mut nested = Vec::new();
    for si in &items {
        if let Some(lbn) = si
            .child_rule("LetBindings")
            .and_then(|lb| lb.child_rule("LetBindingsNoExt"))
        {
            let before = ctx.scope_len();
            ctx.define_let(lbn);
            let seen = if lbn.has_token("rec") {
                ctx.scope_len()
            } else {
                before
            };
            for (name, at, _) in let_names(lbn) {
                index.insert(ctx.def_sym(&name, at), (me, LibDef::Let(lbn, seen)));
            }
        } else if let Some(lsi) = si.child_rule("LocalStructureItem") {
            if let Some(pd) = lsi.child_rule("PrimitiveDecl")
                && let Some((name, info)) = primitive_decl(pd)
            {
                let at = name_offset(pd);
                ctx.define(&name, at, info.arity);
                index.insert(ctx.def_sym(&name, at), (me, LibDef::Extern(pd)));
            } else if has_exceptions(lsi) {
                ctx.define_exceptions(lsi);
            } else if let Some(path) = lsi.child_rule("OpenDecl").and_then(plain_module_path) {
                ctx.bring_names_of(&path);
            } else if let Some((name, body)) = nested_struct(lsi) {
                nested.push((name, body, ctx.frames.clone()));
            }
        } else if let Some(path) = si.child_rule("IncludeStmt").and_then(plain_module_path) {
            ctx.bring_names_of(&path);
        }
    }
    let template = ctx.clone();
    ctxs.push(LibCtx {
        file: file.to_owned(),
        ctx,
    });
    for (name, body, outer) in nested {
        let inner = path.child(&name);
        let mut child = LowerCtx {
            frames: with_new_frame(&outer),
            module_path: inner.clone(),
            module_fns: BTreeMap::new(),
            shadow: BTreeMap::new(),
            funcs: Vec::new(),
            eta_cache: BTreeMap::new(),
            local_mod_vars: BTreeMap::new(),
            package_signatures: BTreeMap::new(),
            local_packages: BTreeMap::new(),
            fresh: Fresh::with_prefix(generated_symbol(&inner, template.input_index, "")),
            ..template.clone()
        };
        child.own_externs = BTreeMap::new();
        lib_contexts(file, &inner, body, child, ctxs, index);
    }
}

/// The constructors of each type of the library module `index`, in the order written (ADR 0286).
pub(crate) fn library_types(index: usize) -> Result<Vec<String>, String> {
    fn walk(path: &ModulePath, st: Option<&CstNode>, at: usize, out: &mut Vec<String>) {
        let items = flat_items(st);
        let mut ctx = LowerCtx::new(path.clone(), at, Rc::default());
        ctx.register_items(&items);
        out.extend(ctx.ctor_order.take());
        for (name, body) in nested_structs(&items) {
            walk(&path.child(&name), body, at, out);
        }
    }
    let m = stdlib::module(index)?;
    let (st, at) = (m.cst.child_rule("Structure"), stdlib::input_index(m.index));
    let mut out = Vec::new();
    walk(&m.path, st, at, &mut out);
    Ok(out)
}

/// Add the library code the lowered inputs reach (ADR 0064): each definition of an embedded
/// module that a lowered function names, transitively, is lowered in the context of its
/// module. An `external` lowers to a function built from the table.
fn add_library(
    csts: &[CstNode],
    env: &NameEnv,
    mut mods: Vec<FrontendCoreModule>,
) -> Result<Vec<FrontendCoreModule>, String> {
    let mut roots: Vec<ModulePath> = csts.iter().flat_map(module_roots).collect();
    if csts.is_empty() {
        let mut refs = Vec::new();
        for m in &mods {
            for f in &m.funcs {
                collect_refs(&f.body, &mut refs);
            }
        }
        let mut seen_roots = BTreeSet::new();
        for sym in refs {
            if let Some((head, _)) = sym.split_once("__")
                && head.starts_with(|c: char| c.is_ascii_uppercase())
                && seen_roots.insert(head.to_owned())
            {
                roots.push(ModulePath(vec![head.to_owned()]));
            }
        }
        roots.extend(user_functor_roots());
    }
    let (full_env, lib) = stdlib::with_library_meta(env, &roots)?;
    if lib.is_empty() {
        return Ok(mods);
    }
    let full_env = Rc::new(full_env);
    let lib_externs = Rc::new(lib_meta_extern_map(&lib));
    let program = Rc::new(OnceCell::from(ctors::Program::new(env)));
    let mut ctxs: Vec<LibCtx> = Vec::new();
    let mut index: BTreeMap<String, (usize, LibDef)> = BTreeMap::new();
    let mut loaded_mods: BTreeSet<usize> = BTreeSet::new();
    let mut queue: Vec<String> = Vec::new();
    for m in &mods {
        for f in &m.funcs {
            collect_refs(&f.body, &mut queue);
        }
    }
    let mut done: BTreeSet<String> = BTreeSet::new();
    let mut lowered: BTreeSet<usize> = BTreeSet::new();
    while let Some(sym) = queue.pop() {
        if !done.insert(sym.clone()) {
            continue;
        }
        if sym == files::AT_EXIT {
            // The entry calls it (ADR 0279).
            queue.push(files::DO_AT_EXIT.to_owned());
        }
        if !index.contains_key(&sym)
            && let Some((head, _)) = sym.split_once("__")
            && !env.has_module(&ModulePath(vec![head.to_owned()]))
            && let Some(idx) = stdlib::find_name(head)
            && loaded_mods.insert(idx)
        {
            let m = stdlib::module(idx)?;
            let mut ctx = LowerCtx::new(
                m.path.clone(),
                stdlib::input_index(m.index),
                full_env.clone(),
            );
            ctx.lib_externs = lib_externs.clone();
            ctx.program = program.clone();
            ctx.file.clone_from(&m.file);
            lib_contexts(
                &m.file,
                &m.path,
                m.cst.child_rule("Structure"),
                ctx,
                &mut ctxs,
                &mut index,
            );
        }
        let Some((ci, def)) = index.get(&sym) else {
            continue;
        };
        let item = match def {
            LibDef::Let(n, _) | LibDef::Extern(n) => *n as *const CstNode as usize,
        };
        if !lowered.insert(item) {
            continue;
        }
        let lc = &mut ctxs[*ci];
        let before = lc.ctx.funcs.len();
        match def {
            LibDef::Let(lbn, seen) => {
                lc.ctx.see_only(*seen);
                lc.ctx.lower_top_let_bindings(lbn)
            }
            LibDef::Extern(pd) => lc.ctx.lower_extern(pd),
        }
        .map_err(|e| format!("{}: {e}", lc.file))?;
        for f in &lc.ctx.funcs[before..] {
            collect_refs(&f.body, &mut queue);
        }
    }
    for lc in ctxs {
        if !lc.ctx.funcs.is_empty() {
            mods.push(lc.ctx.into_module());
        }
    }
    Ok(mods)
}

/// Add the library code that the lowered inputs reach, and the entry that runs their top level.
pub fn compile_library(
    sources: &[SourceText],
    csts: &[CstNode],
    env: &NameEnv,
    mods: Vec<FrontendCoreModule>,
) -> Result<Vec<FrontendCoreModule>, String> {
    let mut mods = add_library(csts, env, mods)?;
    numbers::add_functions(&mut mods);
    compare::add_functions(&mut mods)?;
    files::add_init(sources, &mut mods)?;
    Ok(mods)
}
/// The modules and names one file defines (ADR 0052): the file module, then each nested
/// `module M = struct .. end` as its own entry with its full path (ADR 0056). Without an
/// `.mli`, every name is public; a signature on a nested module is ignored. `module U = M`
/// aliases are listed as `NameKind::Module` names whose symbol is the dotted target path.
/// `include M` is recorded in the entry's `includes`, resolved against the nested modules of
/// this file from the including module outward; `include struct .. end` is part of the module.
#[derive(Clone)]
struct FunctorDef {
    owner_module: ModulePath,
    params: Vec<String>,
    body: CstNode,
    owner_aliases: BTreeMap<String, ModulePath>,
    /// The values its body sees: those written before the functor (ADR 0285).
    scope: Arc<Vec<Frame>>,
    of_library: bool,
    /// The functor of `MoreLabels` that stands for this one, whose signature has labels.
    signature: Option<ModulePath>,
}

impl FunctorDef {
    /// The entry of the result `target`, with the types that the signature gives.
    fn declared_entry(&self, target: &ModulePath) -> Option<ModuleEntry> {
        let labels = stdlib::functor_labels(self.signature.as_ref()?)?;
        let mut entry = ModuleEntry::new(target.clone(), Vec::new());
        entry.labels.clone_from(labels);
        Some(entry)
    }
}

enum FunctorArgSpec<'a> {
    Unit,
    Expr(&'a CstNode),
}

fn stdlib_functors() -> &'static RwLock<BTreeMap<ModulePath, FunctorDef>> {
    static MAP: OnceLock<RwLock<BTreeMap<ModulePath, FunctorDef>>> = OnceLock::new();
    MAP.get_or_init(|| RwLock::new(BTreeMap::new()))
}

fn user_functors() -> &'static RwLock<BTreeMap<ModulePath, FunctorDef>> {
    static MAP: OnceLock<RwLock<BTreeMap<ModulePath, FunctorDef>>> = OnceLock::new();
    MAP.get_or_init(|| RwLock::new(BTreeMap::new()))
}

fn register_functor_def(input_index: usize, path: ModulePath, def: FunctorDef) {
    let of_library = stdlib::is_library_index(input_index);
    let def = FunctorDef { of_library, ..def };
    let map = if of_library {
        stdlib_functors()
    } else {
        user_functors()
    };
    if let Ok(mut guard) = map.write() {
        guard.insert(path, def);
    }
}

fn find_functor_def(path: &ModulePath) -> Option<FunctorDef> {
    find_functor_def_at(path).or_else(|| {
        // The modules in `MoreLabels` are aliases, with other signatures.
        let (first, rest) = path.0.split_first()?;
        if first != stdlib::MORE_LABELS || rest.is_empty() {
            return None;
        }
        let mut def = find_functor_def_at(&ModulePath(rest.to_vec()))?;
        def.signature = Some(path.clone());
        Some(def)
    })
}

fn find_functor_def_at(path: &ModulePath) -> Option<FunctorDef> {
    if let Ok(guard) = user_functors().read()
        && let Some(def) = guard.get(path).cloned()
    {
        return Some(def);
    }
    if let Ok(guard) = stdlib_functors().read()
        && let Some(def) = guard.get(path).cloned()
    {
        return Some(def);
    }
    if let Some(top) = path.0.first()
        && let Some(idx) = stdlib::find_name(top)
    {
        let _ = stdlib::module(idx);
        if let Ok(guard) = stdlib_functors().read() {
            return guard.get(path).cloned();
        }
    }
    None
}

fn user_functor_roots() -> Vec<ModulePath> {
    if let Ok(guard) = user_functors().read() {
        return guard
            .values()
            .flat_map(|def| module_roots(&def.body))
            .collect();
    }
    Vec::new()
}

fn extend_name_env(env: &mut Rc<NameEnv>, extra: Vec<ModuleEntry>) {
    if extra.is_empty() {
        return;
    }
    let mut modules: BTreeMap<ModulePath, ModuleEntry> = env.modules.clone();
    for mut entry in extra {
        if let Some(prev) = modules.get(&entry.path) {
            for (k, v) in &prev.labels {
                entry.labels.entry(k.clone()).or_insert_with(|| v.clone());
            }
            if entry.signature_public.is_none() {
                entry.signature_public.clone_from(&prev.signature_public);
            }
        }
        modules.insert(entry.path.clone(), entry);
    }
    let iface = ModuleInterface {
        input_index: 0,
        modules: modules.into_values().collect(),
    };
    *env = Rc::new(NameEnv::from_interfaces(&[iface]));
}

pub fn collect_interface(
    path: &Path,
    cst: &CstNode,
    input_index: usize,
) -> Result<ModuleInterface, String> {
    collect_with_aliases(path, cst, input_index, &BTreeMap::new())
}

pub(crate) fn collect_with_aliases(
    path: &Path,
    cst: &CstNode,
    input_index: usize,
    aliases: &BTreeMap<String, ModulePath>,
) -> Result<ModuleInterface, String> {
    let module = module_path_from_path(path);
    if cst.child_rule("Signature").is_some() {
        let mut modules: Vec<_> = labelled::labels_from_signature(&module, cst, input_index)
            .into_iter()
            .map(|(path, labels)| ModuleEntry {
                labels,
                ..ModuleEntry::new(path, Vec::new())
            })
            .collect();
        format_forwarders::note_interface(path, &module, cst, &mut modules);
        return Ok(ModuleInterface {
            input_index,
            modules,
        });
    }
    let st = cst.child_rule("Structure");
    let mut nested = BTreeSet::new();
    nested_module_paths(&module, st, &mut nested)?;
    let mut modules = Vec::new();
    collect_module(
        &module,
        st,
        input_index,
        &nested,
        aliases,
        &root_frames(&module),
        &mut modules,
    )?;
    if path.extension().is_some_and(|e| e == "mli") {
        hide_records(&module, st, &mut modules);
        format_forwarders::note_interface(path, &module, cst, &mut modules);
    }
    if let Some(top) = modules.iter_mut().find(|m| m.path == module) {
        let cells = cell_keys(cst).into_iter();
        top.labels
            .extend(cells.map(|key| (key, LabelType::Unknown)));
    }
    if !stdlib::is_library_index(input_index) {
        let inner = ctors::inner_variants(cst, &module, &modules);
        if let Some(top) = modules.iter_mut().find(|m| m.path == module) {
            top.labels.extend(inner);
        }
    }
    Ok(ModuleInterface {
        input_index,
        modules,
    })
}

/// The record types of `module` that its `.mli`, whose body is `st`, declares without their
/// fields (ADR 0287): each has a field of no name.
fn hide_records(module: &ModulePath, st: Option<&CstNode>, modules: &mut [ModuleEntry]) {
    let Some(entry) = modules.iter_mut().find(|m| m.path == *module) else {
        return;
    };
    for si in flat_items(st) {
        let Some(td) = si
            .child_rule("LocalStructureItem")
            .and_then(|l| l.child_rule("TypeDecls"))
        else {
            continue;
        };
        let mut decls = vec![td];
        decls.extend(td.child_rules("AndTypeDecl"));
        for decl in decls {
            let fields = decl
                .child_rule("TypeKind")
                .and_then(|k| k.child_rule("NonEmptyTypeKind"))
                .and_then(|k| k.child_rule("LabelDecls"));
            if let (Some(name), None) = (decl.child_rule("Lid"), fields) {
                let name = name.collect_text();
                entry.names.push(ExportedName {
                    name: String::new(),
                    symbol: qualified_symbol(module, &format!("{RECORD_CTOR}{}", name.trim())),
                    kind: NameKind::Field {
                        tag: 0,
                        arity: 0,
                        index: 0,
                        mutable: false,
                        decl: 0,
                    },
                    public: false,
                });
            }
        }
    }
}

/// Push the entry of the module `module` whose body is `st`, then those of its nested modules.
/// `outer` holds the values its body sees from outside.
#[allow(clippy::too_many_arguments)]
fn collect_module(
    module: &ModulePath,
    st: Option<&CstNode>,
    input_index: usize,
    nested: &BTreeSet<ModulePath>,
    outer_aliases: &BTreeMap<String, ModulePath>,
    outer: &Arc<Vec<Frame>>,
    out: &mut Vec<ModuleEntry>,
) -> Result<(), String> {
    let mut ctx = LowerCtx::new(module.clone(), input_index, Rc::new(NameEnv::default()));
    let items = try_flat_items(st)?;
    ctx.register_items(&items);
    ctx.frames = with_new_frame(outer);
    ctx.aliases.clone_from(outer_aliases);
    let mut declared = Vars::new();
    let mut labels = BTreeMap::new();
    let mut nested_scopes = Vec::new();
    let mut fn_exports: Vec<ExportedName> = ctx
        .module_fns
        .iter()
        .map(|(name, &arity)| ExportedName {
            name: name.clone(),
            symbol: ctx.top_sym(name),
            kind: if arity == 0 {
                NameKind::Value
            } else {
                NameKind::Function { arity }
            },
            public: true,
        })
        .collect();
    let mut ctor_exports = ctx.exception_exports();
    let mut field_exports = ctx.field_exports();
    let mut local_aliases = outer_aliases.clone();
    let mut exported_aliases = Vec::new();
    let mut includes = Vec::new();
    for (name, _) in nested_structs(&items) {
        exported_aliases.push(ExportedName {
            name: name.clone(),
            symbol: module.child(&name).dotted(),
            kind: NameKind::Module,
            public: true,
        });
    }
    for si in &items {
        if let Some(lbn) = si
            .child_rule("LetBindings")
            .and_then(|lb| lb.child_rule("LetBindingsNoExt"))
        {
            ctx.note_let(lbn)?;
            ctx.define_let(lbn);
        } else if let Some(lsi) = si.child_rule("LocalStructureItem") {
            if let Some(vd) = lsi.child_rule("ValueDescription")
                && let (Some(name), Some(ty)) =
                    (vd.child_rule("ValIdent"), vd.child_rule("PossiblyPolyType"))
            {
                let ty = ctx.read_labels(&BTreeMap::new(), |r| r.type_of(ty));
                declared.insert(clean_val_ident(name), ty);
            }
            if let Some(pd) = lsi.child_rule("PrimitiveDecl")
                && let Some((name, info)) = primitive_decl(pd)
            {
                ctx.note_primitive(pd);
                ctx.define(&name, name_offset(pd), info.arity);
            } else if let Some(path) = lsi.child_rule("OpenDecl").and_then(plain_module_path) {
                let m = resolve_interface_module(module, &path, nested, &local_aliases);
                ctx.push_names_of(m);
            } else if let Some(td) = lsi.child_rule("TypeDecls") {
                ctx.note_types(td);
            } else if has_exceptions(lsi) {
                ctx.define_exceptions(lsi);
            } else if nested_struct(lsi).is_some() {
                nested_scopes.push(ctx.frames.clone());
            }
        }
        if let Some(lsi) = si.child_rule("LocalStructureItem")
            && let Some(mb) = lsi.child_rule("ModuleBinding")
            && let Some(mb_body) = mb.child_rule("ModuleBindingBody")
        {
            let name = mb
                .child_rule("ModuleName")
                .map(|m| m.collect_text().trim().to_owned())
                .unwrap_or_else(|| "_".to_owned());
            if let Some(def) = extract_functor_def(module, mb_body, &local_aliases, &ctx.frames) {
                register_functor_def(input_index, module.child(&name), def);
                continue;
            }
            if let Some((name, target)) = module_alias(lsi) {
                let resolved = resolve_interface_module(module, &target, nested, &local_aliases);
                local_aliases.insert(name.clone(), resolved.clone());
                ctx.aliases.insert(name.clone(), resolved.clone());
                exported_aliases.push(ExportedName {
                    name,
                    symbol: resolved.dotted(),
                    kind: NameKind::Module,
                    public: true,
                });
                continue;
            }
            if let Some((callee, args)) = parse_functor_app(mb_body) {
                let target = module.child(&name);
                let fpath = resolve_interface_module(module, &callee, nested, &local_aliases);
                if let Some(def) = find_functor_def(&fpath)
                    && args.len() >= def.params.len()
                {
                    collect_functor_inst(
                        &target,
                        &def,
                        &args,
                        module,
                        input_index,
                        nested,
                        &local_aliases,
                        &ctx.frames,
                        out,
                    )?;
                    exported_aliases.push(ExportedName {
                        name,
                        symbol: target.dotted(),
                        kind: NameKind::Module,
                        public: true,
                    });
                }
            }
        } else if let Some(inc) = si.child_rule("IncludeStmt") {
            if let Some(qual) = plain_module_path(inc) {
                let m = resolve_interface_module(module, &qual, nested, &local_aliases);
                ctx.push_names_of(m.clone());
                includes.push(m);
            } else if let Some((callee, args)) = parse_functor_app(inc) {
                let fpath = resolve_interface_module(module, &callee, nested, &local_aliases);
                if let Some(def) = find_functor_def(&fpath)
                    && args.len() >= def.params.len()
                {
                    let mut extra = Vec::new();
                    collect_functor_inst(
                        module,
                        &def,
                        &args,
                        module,
                        input_index,
                        nested,
                        &local_aliases,
                        &ctx.frames,
                        &mut extra,
                    )?;
                    for ent in extra {
                        if ent.path == *module {
                            labels.extend(ent.labels);
                            for n in ent.names {
                                match n.kind {
                                    NameKind::Function { .. } | NameKind::Value => {
                                        let arity = value_arity(&n.kind);
                                        ctx.push_def(&n.name, n.symbol.clone(), arity);
                                        fn_exports.push(n);
                                    }
                                    NameKind::Constructor { .. } => ctor_exports.push(n),
                                    NameKind::Module => exported_aliases.push(n),
                                    NameKind::Field { .. } => field_exports.push(n),
                                }
                            }
                            includes.extend(ent.includes);
                        } else {
                            out.push(ent);
                        }
                    }
                }
            }
        }
    }
    let names = fn_exports
        .into_iter()
        .chain(ctor_exports)
        .chain(field_exports)
        .chain(exported_aliases)
        .collect();
    labels.extend(ctx.label_entries(declared));
    out.push(ModuleEntry {
        includes,
        labels,
        ..ModuleEntry::new(module.clone(), names)
    });
    for ((name, body), scope) in nested_structs(&items).into_iter().zip(nested_scopes) {
        collect_module(
            &module.child(&name),
            body,
            input_index,
            nested,
            &local_aliases,
            &scope,
            out,
        )?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn collect_functor_inst(
    target: &ModulePath,
    def: &FunctorDef,
    args: &[FunctorArgSpec<'_>],
    caller_module: &ModulePath,
    input_index: usize,
    nested: &BTreeSet<ModulePath>,
    caller_aliases: &BTreeMap<String, ModulePath>,
    caller_scope: &Arc<Vec<Frame>>,
    out: &mut Vec<ModuleEntry>,
) -> Result<(), String> {
    let mut inst_aliases = def.owner_aliases.clone();
    for (idx, (pname, arg)) in def.params.iter().zip(args).enumerate() {
        match arg {
            FunctorArgSpec::Unit => {}
            FunctorArgSpec::Expr(me) => {
                if let Some(path) = plain_module_path(me) {
                    let resolved =
                        resolve_interface_module(caller_module, &path, nested, caller_aliases);
                    inst_aliases.insert(pname.clone(), resolved);
                } else if let Some(body) = struct_of(me) {
                    let arg_mod = target.child(&format!("__arg_{idx}"));
                    let mut arg_nested = BTreeSet::new();
                    nested_module_paths(&arg_mod, body, &mut arg_nested)?;
                    collect_module(
                        &arg_mod,
                        body,
                        input_index,
                        &arg_nested,
                        caller_aliases,
                        caller_scope,
                        out,
                    )?;
                    inst_aliases.insert(pname.clone(), arg_mod);
                } else if let Some((sub_c, sub_a)) = parse_functor_app(me) {
                    let sub_path =
                        resolve_interface_module(caller_module, &sub_c, nested, caller_aliases);
                    if let Some(sub_def) = find_functor_def(&sub_path)
                        && sub_a.len() >= sub_def.params.len()
                    {
                        let arg_mod = target.child(&format!("__arg_{idx}"));
                        collect_functor_inst(
                            &arg_mod,
                            &sub_def,
                            &sub_a,
                            caller_module,
                            input_index,
                            nested,
                            caller_aliases,
                            caller_scope,
                            out,
                        )?;
                        inst_aliases.insert(pname.clone(), arg_mod);
                    }
                }
            }
        }
    }
    if let Some(body) = struct_of(&def.body) {
        let mut inst_nested = BTreeSet::new();
        nested_module_paths(target, body, &mut inst_nested)?;
        collect_module(
            target,
            body,
            input_index,
            &inst_nested,
            &inst_aliases,
            &def.scope,
            out,
        )?;
    } else if let Some((sub_c, sub_a)) = parse_functor_app(&def.body) {
        let sub_path = resolve_interface_module(&def.owner_module, &sub_c, nested, &inst_aliases);
        if let Some(sub_def) = find_functor_def(&sub_path)
            && sub_a.len() >= sub_def.params.len()
        {
            collect_functor_inst(
                target,
                &sub_def,
                &sub_a,
                &def.owner_module,
                input_index,
                nested,
                &inst_aliases,
                &def.scope,
                out,
            )?;
        }
    }
    if def.of_library {
        // The program does not see the types inside the functor.
        let constructor = Space::Constructor.key("");
        for entry in out.iter_mut().filter(|e| e.path.0.starts_with(&target.0)) {
            entry.labels.retain(|k, _| !k.starts_with(&constructor));
        }
    }
    if let Some(declared) = def.declared_entry(target)
        && let Some(entry) = out.iter_mut().find(|e| e.path == *target)
    {
        entry.labels.extend(declared.labels);
    }
    Ok(())
}

/// Every nested module path under `module` whose body is `st` (ADR 0056).
fn nested_module_paths(
    module: &ModulePath,
    st: Option<&CstNode>,
    out: &mut BTreeSet<ModulePath>,
) -> Result<(), String> {
    for (name, body) in nested_structs(&try_flat_items(st)?) {
        let path = module.child(&name);
        nested_module_paths(&path, body, out)?;
        out.insert(path);
    }
    Ok(())
}

/// The module that `qual` inside `from` names during interface collection: a nested module of
/// this file (excluding `from` and its enclosing modules), then multi-hop local `module U = M`
/// aliases, else the path as written (ADR 0056, ADR 0083).
fn resolve_interface_module(
    from: &ModulePath,
    qual: &[String],
    nested: &BTreeSet<ModulePath>,
    aliases: &BTreeMap<String, ModulePath>,
) -> ModulePath {
    let mut cur = qual.to_vec();
    let mut seen = BTreeSet::new();
    for _ in 0..32 {
        if !seen.insert(cur.clone()) {
            break;
        }
        if let Some(p) = from
            .ancestors()
            .map(|m| ModulePath(m.0.iter().chain(&cur).cloned().collect()))
            .find(|p| !from.0.starts_with(&p.0) && nested.contains(p))
        {
            return p;
        }
        if let Some((first, rest)) = cur.split_first()
            && let Some(target) = aliases.get(first)
        {
            let mut next = target.0.clone();
            next.extend(rest.iter().cloned());
            cur = next;
            continue;
        }
        break;
    }
    ModulePath(cur)
}

pub fn compile_source(
    path: &Path,
    cst: &CstNode,
    input_index: usize,
    is_entry: bool,
    env: &NameEnv,
) -> Result<FrontendCoreModule, String> {
    compile_source_text(&SourceText::utf8(path, ""), cst, input_index, is_entry, env)
}

/// [`compile_source`] for a [`SourceText`]: in a file read as Latin-1, character and string
/// literals are the original bytes (ADR 0059).
pub fn compile_source_text(
    src: &SourceText,
    cst: &CstNode,
    input_index: usize,
    _is_entry: bool,
    env: &NameEnv,
) -> Result<FrontendCoreModule, String> {
    compile_with_aliases(src, cst, input_index, env, BTreeMap::new(), None)
}

pub(crate) fn compile_with_aliases(
    src: &SourceText,
    cst: &CstNode,
    input_index: usize,
    env: &NameEnv,
    aliases: BTreeMap<String, ModulePath>,
    dependencies: Option<Vec<String>>,
) -> Result<FrontendCoreModule, String> {
    // An interface can parse as a structure when its declarations fit both grammars.
    if src.path.extension().is_some_and(|ext| ext == "mli") || cst.child_rule("Signature").is_some()
    {
        return Ok(make_module("ocaml", CtorRegistry::new(), Vec::new()));
    }
    let module = module_path_from_path(&src.path);
    let uses = dependencies.unwrap_or_else(|| files::used_inputs(cst, &module, env));
    let mut roots = module_roots(cst);
    roots.extend(user_functor_roots());
    let program = ctors::Program::new(env);
    let (env, lib) = stdlib::with_library_meta(env, &roots)?;
    let mut ctx = LowerCtx::new(module, input_index, Rc::new(env));
    ctx.aliases = aliases;
    ctx.program = Rc::new(OnceCell::from(program));
    if let Some(collision) = ctx.program().collision() {
        return Err(collision);
    }
    ctx.lib_externs = Rc::new(lib_meta_extern_map(&lib));
    ctx.latin1 = src.encoding == SourceEncoding::Latin1;
    ctx.file = src.path.display().to_string();
    ctx.source = Rc::from(src.text.as_str());
    gate::unsupported_forms(cst, &mut |form, node| ctx.unknown_form(form, node));
    let known = ctx.forms.borrow().is_empty();
    let lowered = ctx.lower_implementation(cst);
    let forms = ctx.forms.take();
    if !forms.is_empty() {
        return Err(gate::report(&forms, known, &ctx.file));
    }
    lowered?;
    if let Some(collision) = ctx.program().collision() {
        return Err(collision);
    }
    ctx.push_file_init(uses);
    if let Some(facts) = exit::facts(&ctx.module_path, cst, &|s| ctx.exception_symbol(s)) {
        let name = ctx.gen_sym(exit::FACTS);
        ctx.funcs.push(simple_fn(name, false, Vec::new(), facts));
    }
    Ok(ctx.into_module())
}

/// The constructors that every module of a program knows, with their fixed tags.
pub(crate) fn builtin_ctors() -> CtorRegistry {
    let mut ctors = CtorRegistry::new();
    for (name, _) in externs::PREDEF_EXCEPTIONS {
        if let Some((sym, tag, arity)) = externs::predef_exception(name) {
            ctors.register_fixed(sym, tag, arity);
        }
    }
    ctors.register_fixed("Nil", TAG_NIL, 0);
    ctors.register_fixed("_Cons", TAG_CONS, 2);
    ctors.register_fixed("None", TAG_NONE, 0);
    ctors.register_fixed("Some", TAG_SOME, 1);
    ctors.register_fixed("_Tuple2", TAG_TUPLE2, 2);
    ctors.register_fixed("_Tuple3", TAG_TUPLE3, 3);
    ctors.register_fixed("_Tuple4", TAG_TUPLE4, 4);
    ctors.register_fixed("_Bigarray", ctor_hash("_Bigarray"), 7);
    ctors.register_fixed(scanf::FAILURE, ctor_hash(scanf::FAILURE), 1);
    lazy_value::register(&mut ctors);
    ctors
}

/// The module path of a file: its stem with the first letter capitalized (ADR 0052).
pub(crate) fn module_path_from_path(path: &Path) -> ModulePath {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Main");
    let mut chars = stem.chars();
    let name = match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => "Main".to_owned(),
    };
    ModulePath(vec![name])
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum OptcompVal {
    Bool(bool),
    Int(i64),
    Tuple(Vec<OptcompVal>),
}

/// Find the `PostAttrs` attached directly to a `StructureItem`'s declaration.
fn item_post_attrs(si: &CstNode) -> Option<&CstNode> {
    if let Some(lb) = si.child_rule("LetBindings") {
        return lb
            .child_rule("LetBindingsNoExt")
            .unwrap_or(lb)
            .child_rule("PostAttrs");
    }
    if let Some(lsi) = si.child_rule("LocalStructureItem")
        && let Some(decl) = lsi.children.iter().find(|c| !c.is_token)
    {
        return decl.child_rule("PostAttrs");
    }
    if let Some(inc) = si.child_rule("IncludeStmt") {
        return inc.child_rule("PostAttrs");
    }
    None
}

fn optcomp_err(node: &CstNode) -> String {
    format!(
        "{}:{}: unsupported `[@@if ...]` attribute expression",
        node.span.start.line, node.span.start.column
    )
}

fn eval_optcomp_expr(node: &CstNode) -> Result<OptcompVal, String> {
    match node.kind.as_str() {
        "SeqExpr" | "Expr" | "TupleElem" | "ConcatExpr" | "ConsExpr" | "AddExpr" | "MulExpr"
        | "PowExpr" | "AppExpr" | "SimpleExpr" | "SimpleDot" => {
            if let Some(ch) = node.children.iter().find(|c| !c.is_token) {
                eval_optcomp_expr(ch)
            } else {
                Err(optcomp_err(node))
            }
        }
        "TupleExpr" => {
            let elems = node.child_rules("TupleElem");
            if elems.len() > 1 {
                let vals = elems
                    .into_iter()
                    .map(eval_optcomp_expr)
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(OptcompVal::Tuple(vals))
            } else if let Some(ch) = node.children.iter().find(|c| !c.is_token) {
                eval_optcomp_expr(ch)
            } else {
                Err(optcomp_err(node))
            }
        }
        "OrExpr" => {
            if let (Some(lhs), Some(rhs)) = (node.child_rule("AndExpr"), node.child_rule("OrExpr"))
            {
                let OptcompVal::Bool(a) = eval_optcomp_expr(lhs)? else {
                    return Err(optcomp_err(lhs));
                };
                if a {
                    return Ok(OptcompVal::Bool(true));
                }
                let OptcompVal::Bool(b) = eval_optcomp_expr(rhs)? else {
                    return Err(optcomp_err(rhs));
                };
                Ok(OptcompVal::Bool(b))
            } else if let Some(lhs) = node.child_rule("AndExpr") {
                eval_optcomp_expr(lhs)
            } else {
                Err(optcomp_err(node))
            }
        }
        "AndExpr" => {
            if let (Some(lhs), Some(rhs)) = (node.child_rule("CmpExpr"), node.child_rule("AndExpr"))
            {
                let OptcompVal::Bool(a) = eval_optcomp_expr(lhs)? else {
                    return Err(optcomp_err(lhs));
                };
                if !a {
                    return Ok(OptcompVal::Bool(false));
                }
                let OptcompVal::Bool(b) = eval_optcomp_expr(rhs)? else {
                    return Err(optcomp_err(rhs));
                };
                Ok(OptcompVal::Bool(b))
            } else if let Some(lhs) = node.child_rule("CmpExpr") {
                eval_optcomp_expr(lhs)
            } else {
                Err(optcomp_err(node))
            }
        }
        "CmpExpr" => {
            if let (Some(lhs), Some(op), Some(rhs)) = (
                node.child_rule("CmpExpr"),
                node.child_rule("Op0"),
                node.child_rule("ConcatExpr"),
            ) {
                let a = eval_optcomp_expr(lhs)?;
                let b = eval_optcomp_expr(rhs)?;
                let res = match op.collect_text().trim() {
                    "<" => a < b,
                    "<=" => a <= b,
                    ">" => a > b,
                    ">=" => a >= b,
                    "=" => a == b,
                    "<>" => a != b,
                    _ => return Err(optcomp_err(op)),
                };
                Ok(OptcompVal::Bool(res))
            } else if let Some(ch) = node.child_rule("ConcatExpr") {
                eval_optcomp_expr(ch)
            } else {
                Err(optcomp_err(node))
            }
        }
        "UnaryExpr" => {
            if node.has_token("-")
                && let Some(inner) = node.child_rule("UnaryExpr")
            {
                let OptcompVal::Int(n) = eval_optcomp_expr(inner)? else {
                    return Err(optcomp_err(inner));
                };
                Ok(OptcompVal::Int(-n))
            } else if let Some(ch) = node.child_rule("AppExpr") {
                eval_optcomp_expr(ch)
            } else {
                Err(optcomp_err(node))
            }
        }
        "AppCore" => {
            let las = node.child_rules("LabeledArg");
            if las.is_empty() {
                if let Some(se) = node.child_rule("SimpleExpr") {
                    return eval_optcomp_expr(se);
                }
                return Err(optcomp_err(node));
            }
            if las.len() == 1
                && let Some(fn_se) = node.child_rule("SimpleExpr")
                && fn_se.collect_text().trim() == "not"
                && let Some(arg_se) = las[0].child_rule("SimpleExpr")
            {
                let OptcompVal::Bool(b) = eval_optcomp_expr(arg_se)? else {
                    return Err(optcomp_err(arg_se));
                };
                return Ok(OptcompVal::Bool(!b));
            }
            Err(optcomp_err(node))
        }
        "SimpleAtom" => {
            if let Some(seq) = node.child_rule("SeqExpr") {
                return eval_optcomp_expr(seq);
            }
            if let Some(c) = node.child_rule("Constant") {
                if let Some(tok) = find_first_token_kind(c, "IntLit") {
                    let n = int_literal(tok, false)?;
                    return Ok(OptcompVal::Int(n));
                }
                return Err(optcomp_err(c));
            }
            if let Some(cl) = node.child_rule("ConstrLongident") {
                return match cl.collect_text().trim() {
                    "true" => Ok(OptcompVal::Bool(true)),
                    "false" => Ok(OptcompVal::Bool(false)),
                    _ => Err(optcomp_err(cl)),
                };
            }
            if let Some(vl) = node.child_rule("ValLongident") {
                if vl.collect_text().trim() == "ocaml_version" {
                    return Ok(OptcompVal::Tuple(vec![
                        OptcompVal::Int(5),
                        OptcompVal::Int(5),
                        OptcompVal::Int(2),
                    ]));
                }
                return Err(optcomp_err(vl));
            }
            Err(optcomp_err(node))
        }
        _ => Err(optcomp_err(node)),
    }
}

/// Evaluate `ppx_optcomp` `[@@if ...]` attributes on a `StructureItem` (ADR 0089).
fn item_optcomp_active(si: &CstNode) -> Result<bool, String> {
    let Some(post) = item_post_attrs(si) else {
        return Ok(true);
    };
    for attr in post.child_rules("PostItemAttribute") {
        let Some(aid) = attr.child_rule("AttrId") else {
            continue;
        };
        let id = aid.collect_text();
        let id = id.trim();
        if id != "if" && id != "optcomp.if" {
            continue;
        }
        let Some(payload) = attr.child_rule("Payload") else {
            return Err(optcomp_err(attr));
        };
        let Some(expr) = payload
            .child_rule("Structure")
            .and_then(|st| st.child_rule("StrExp"))
            .and_then(|sx| sx.child_rule("SeqExpr"))
        else {
            return Err(optcomp_err(attr));
        };
        let OptcompVal::Bool(active) = eval_optcomp_expr(expr)? else {
            return Err(optcomp_err(expr));
        };
        if !active {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The active `StructureItem`s of a `Structure` (filtering out false `[@@if ...]`).
fn try_items_of(st: Option<&CstNode>) -> Result<Vec<&CstNode>, String> {
    let Some(st) = st else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for se in st.child_rules("StructureElement") {
        if let Some(si) = se.child_rule("StructureItem")
            && item_optcomp_active(si)?
        {
            out.push(si);
        }
    }
    Ok(out)
}

/// Like [`try_items_of`], with the items of `include struct .. end` in place of the include
/// (ADR 0056, ADR 0089).
fn try_flat_items(st: Option<&CstNode>) -> Result<Vec<&CstNode>, String> {
    let mut out = Vec::new();
    for si in try_items_of(st)? {
        if let Some(body) = si.child_rule("IncludeStmt").and_then(struct_of) {
            out.extend(try_flat_items(body)?);
        } else {
            out.push(si);
        }
    }
    Ok(out)
}

/// Non-failing variant of [`try_flat_items`] for embedded standard-library pre-scans.
pub(crate) fn flat_items(st: Option<&CstNode>) -> Vec<&CstNode> {
    try_flat_items(st).unwrap_or_default()
}

type PatParamBindings = (Vec<String>, Vec<PatParam>);

/// A parameter whose pattern is not a name, or one that is optional with a default, or that
/// comes after one of those: its names are bound at the start of the body.
#[derive(Clone)]
struct PatParam {
    /// The variable of the parameter.
    var: String,
    /// The value when the argument is left out (ADR 0314).
    default: Option<Rc<CstNode>>,
    pat: Pat,
    /// What runs when the argument does not match.
    fail: FrontendExpr,
    /// The type of the parameter, and those of the names of the pattern.
    ty: LabelType,
    types: Vars,
    /// Original pattern node when it binds a first-class module parameter.
    package: Option<Rc<CstNode>>,
}

/// What runs when no case matches (ADR 0308).
enum Unmatched {
    /// The failure of a `match` or a `function`.
    Fail(FrontendExpr),
    /// The cases are those of a handler: the exception goes on.
    Raise,
}

/// Unwrap `ModuleBindingBody` (no functor args), `IncludeStmt`, `OpenDecl`, `ModuleExpr`,
/// `ModuleExprApp`, and `ParenModuleExpr` (stripping `: ModuleType` and attributes) into
/// the underlying `ModuleExprApp` (ADR 0083).
fn unwrap_module_app(node: &CstNode) -> Option<&CstNode> {
    if node.kind == "ModuleBindingBody" && node.child_rule("FunctorArg").is_some() {
        return None;
    }
    let me = match node.kind.as_str() {
        "ModuleExpr" => node,
        "ModuleExprApp" => {
            let children: Vec<&CstNode> = node
                .children
                .iter()
                .filter(|c| !c.is_token && c.kind != "Attribute")
                .collect();
            if let [pme] = children.as_slice()
                && pme.kind == "ParenModuleExpr"
                && let Some(inner) = pme.child_rule("ModuleExpr")
            {
                return unwrap_module_app(inner);
            }
            return Some(node);
        }
        "ParenModuleExpr" => node.child_rule("ModuleExpr")?,
        _ => {
            let rules: Vec<&CstNode> = node
                .children
                .iter()
                .filter(|c| {
                    !c.is_token
                        && !matches!(
                            c.kind.as_str(),
                            "Eq" | "Colon" | "ModuleType" | "ExtAttrs" | "PostAttrs"
                        )
                })
                .collect();
            let [me] = rules.as_slice() else {
                return None;
            };
            if me.kind != "ModuleExpr" {
                return None;
            }
            *me
        }
    };
    if me.has_token("functor") {
        return None;
    }
    let app = me.child_rule("ModuleExprApp")?;
    unwrap_module_app(app)
}

/// The body of `struct .. end` when `node` unwraps to `struct .. end` (ADR 0083).
pub(crate) fn struct_of(node: &CstNode) -> Option<Option<&CstNode>> {
    let app = unwrap_module_app(node)?;
    (app.has_token("struct") && app.child_rule("ModuleExprApp").is_none())
        .then(|| app.child_rule("Structure"))
}

/// Extract `FunctorDef` when `mb_body` has functor parameters (`FunctorArg+`) or `functor (...) -> ...`.
fn extract_functor_def(
    owner_module: &ModulePath,
    mb_body: &CstNode,
    owner_aliases: &BTreeMap<String, ModulePath>,
    scope: &Arc<Vec<Frame>>,
) -> Option<FunctorDef> {
    let mut params = Vec::new();
    let mut cur = mb_body;
    while let Some(fa) = cur.child_rule("FunctorArg") {
        let pname = fa
            .child_rule("ModuleName")
            .map(|m| m.collect_text().trim().to_owned())
            .unwrap_or_else(|| "_".to_owned());
        params.push(pname);
        cur = cur.child_rule("ModuleBindingBody")?;
    }
    let mut me = cur.child_rule("ModuleExpr")?;
    loop {
        if me.has_token("functor") {
            if let Some(fas) = me.child_rule("FunctorArgs") {
                for fa in fas.child_rules("FunctorArg") {
                    let pname = fa
                        .child_rule("ModuleName")
                        .map(|m| m.collect_text().trim().to_owned())
                        .unwrap_or_else(|| "_".to_owned());
                    params.push(pname);
                }
            }
            me = me.child_rule("ModuleExpr")?;
            continue;
        }
        if let Some(app) = me.child_rule("ModuleExprApp") {
            let children: Vec<&CstNode> = app
                .children
                .iter()
                .filter(|c| !c.is_token && c.kind != "Attribute")
                .collect();
            if let [pme] = children.as_slice()
                && pme.kind == "ParenModuleExpr"
                && let Some(inner) = pme.child_rule("ModuleExpr")
                && inner.has_token("functor")
            {
                me = inner;
                continue;
            }
        }
        break;
    }
    if params.is_empty() {
        return None;
    }
    Some(FunctorDef {
        owner_module: owner_module.clone(),
        params,
        body: me.clone(),
        owner_aliases: owner_aliases.clone(),
        scope: scope.clone(),
        of_library: false,
        signature: None,
    })
}

/// Parse `F(Arg1)(Arg2)...` from `node` into `(callee_path, args)`.
fn parse_functor_app<'a>(node: &'a CstNode) -> Option<(Vec<String>, Vec<FunctorArgSpec<'a>>)> {
    let mut app = unwrap_module_app(node)?;
    let mut args = Vec::new();
    while let Some(callee) = app.child_rule("ModuleExprApp") {
        if let Some(pme) = app.child_rule("ParenModuleExpr") {
            let arg_me = pme.child_rule("ModuleExpr")?;
            args.push(FunctorArgSpec::Expr(arg_me));
        } else if app.child_rule("LP").is_some() && app.child_rule("RP").is_some() {
            args.push(FunctorArgSpec::Unit);
        } else if app.child_rule("Attribute").is_some() {
            app = callee;
            continue;
        } else {
            return None;
        }
        app = callee;
    }
    if args.is_empty() {
        return None;
    }
    let unwrapped = unwrap_module_app(app)?;
    let ml = unwrapped.child_rule("ModLongident")?;
    args.reverse();
    let path = ml
        .collect_text()
        .trim()
        .split('.')
        .map(ToOwned::to_owned)
        .collect();
    Some((path, args))
}

/// The name and body of `module M = struct .. end` (or `module M : S = struct .. end`).
fn nested_struct(lsi: &CstNode) -> Option<(String, Option<&CstNode>)> {
    let mb = lsi.child_rule("ModuleBinding")?;
    let name = mb
        .child_rule("ModuleName")?
        .collect_text()
        .trim()
        .to_owned();
    let body = struct_of(mb.child_rule("ModuleBindingBody")?)?;
    Some((name, body))
}

/// The nested modules among `items`, in source order.
pub(crate) fn nested_structs<'a>(items: &[&'a CstNode]) -> Vec<(String, Option<&'a CstNode>)> {
    items
        .iter()
        .filter_map(|si| nested_struct(si.child_rule("LocalStructureItem")?))
        .collect()
}

/// `module U = A.B` or `module U = (A.B : S)` without functor arguments: `(U, [A, B])`.
fn module_alias(lsi: &CstNode) -> Option<(String, Vec<String>)> {
    let mb = lsi.child_rule("ModuleBinding")?;
    let name = mb
        .child_rule("ModuleName")?
        .collect_text()
        .trim()
        .to_owned();
    let target = plain_module_path(mb.child_rule("ModuleBindingBody")?)?;
    Some((name, target))
}

/// The path of a node that unwraps to `ModLongident` (ADR 0083: also strips `(M : S)`).
pub(crate) fn plain_module_path(node: &CstNode) -> Option<Vec<String>> {
    let app = unwrap_module_app(node)?;
    if app.child_rule("ModuleExprApp").is_some() {
        return None;
    }
    if app.collect_text().trim_start().starts_with("(val") {
        let mls = app.find_all("ModLongident");
        let ml = mls.last()?;
        return Some(
            ml.collect_text()
                .trim()
                .split('.')
                .map(ToOwned::to_owned)
                .collect(),
        );
    }
    let ml = app.child_rule("ModLongident")?;
    Some(
        ml.collect_text()
            .trim()
            .split('.')
            .map(ToOwned::to_owned)
            .collect(),
    )
}

/// A `CtorRegistry` entry: symbol -> (tag, arity).
type CtorEntry = (String, (u32, usize));

/// Where a module qualifier `M` in `M.x` points.
enum ModRef {
    /// The module being lowered (including `let module` structures flattened into it).
    Own,
    /// A module among the inputs.
    Input(ModulePath),
}

#[derive(Debug, Clone)]
enum Binding {
    Val {
        var: String,
        is_float: bool,
    },
    LocalFn {
        sym: String,
        caps: Vec<String>,
        arity: usize,
        ret_float: bool,
    },
}

/// The bound parameters of a local function, and the names its body sees.
#[derive(Default)]
struct LocalFnHead {
    pvars: Vec<String>,
    pat_params: Vec<PatParam>,
    /// The argument that the cases of `function` match.
    match_arg: Option<String>,
    env: BTreeMap<String, Binding>,
    scope: BTreeSet<String>,
    mod_vars: BTreeMap<String, String>,
    packages: BTreeMap<String, packages::Package>,
}

#[derive(Debug, Clone)]
struct TypedExpr {
    expr: FrontendExpr,
    is_float: bool,
}

impl TypedExpr {
    fn scalar(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
        }
    }

    fn float(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: true,
        }
    }
}

/// A record type.
#[derive(Debug, Clone)]
struct RecordDef {
    /// The symbol of the type.
    decl: String,
    /// The constructor of the values, by the names of the fields (ADR 0311).
    ctor: String,
    tag: u32,
    /// In the order of their names, as a value holds them.
    fields: Vec<String>,
    /// Whether each field holds a cell: it is `mutable` in some type with the same fields.
    mutable: Vec<bool>,
    /// Where its declaration starts.
    at: usize,
    /// The module that declares it.
    home: ModulePath,
}

impl RecordDef {
    fn field(&self, index: usize) -> FieldRef {
        FieldRef {
            ctor: self.ctor.clone(),
            tag: self.tag,
            arity: self.fields.len(),
            index,
            mutable: self.mutable[index],
        }
    }

    fn has_exactly(&self, labels: &[String]) -> bool {
        self.fields.len() == labels.len() && labels.iter().all(|l| self.fields.contains(l))
    }
}

/// An exception, or a constructor that `+=` adds.
#[derive(Debug, Clone)]
struct ExceptionDef {
    name: String,
    /// The symbol of its declaration.
    symbol: String,
    arity: usize,
    /// Where its declaration starts.
    at: usize,
    /// The module that declares it.
    home: ModulePath,
}

/// Starts the name of the constructor of a record type.
const RECORD_CTOR: &str = "_Rec_";

/// The modules every module opens: `Stdlib` (ADR 0064), unless the module is `Stdlib`.
fn implicit_opens(module: &ModulePath, env: &NameEnv) -> Vec<ModulePath> {
    let std = ModulePath(vec![stdlib::STDLIB.to_owned()]);
    if module.0.first() != Some(&std.0[0]) && env.has_module(&std) {
        vec![std]
    } else {
        Vec::new()
    }
}

#[derive(Clone)]
struct LowerCtx {
    ctors: CtorRegistry,
    funcs: Vec<FrontendFunc>,
    fresh: Fresh,
    /// The exceptions of this module and of the modules around it, in the order written.
    exceptions: Vec<ExceptionDef>,
    /// Those of the expressions around the current one, with the number of `opens` before each.
    local_exceptions: Vec<(usize, ExceptionDef)>,
    /// What the place of a constructor says about it, by the offset of its name. The lowering of
    /// the constructor takes it out.
    wants: Rc<RefCell<BTreeMap<usize, ctors::Want>>>,
    /// What the names of all inputs say together, one for all copies.
    program: Rc<OnceCell<ctors::Program>>,
    records: Vec<RecordDef>,
    /// The record types of the inner modules that are done.
    seen_records: Vec<RecordDef>,
    /// The nested modules of this file that are not defined yet: a name before them means
    /// another module.
    later_modules: BTreeSet<ModulePath>,
    fn_ret_float: BTreeMap<String, bool>,
    module_path: ModulePath,
    input_index: usize,
    /// Top-level functions and values of this module: source name -> arity.
    module_fns: BTreeMap<String, usize>,
    eta_cache: BTreeMap<String, String>,
    /// The functions evaluated at most once (ADR 0285).
    cafs: Vec<String>,
    /// What the top level of this file runs, in the order written.
    init: Vec<InitStep>,
    /// Local bindings captured by a `let module` structure or functor argument expression.
    local_module_env: Option<(BTreeMap<String, Binding>, BTreeSet<String>)>,
    /// Extra SSA capture variables prepended to local-module / functor functions.
    sym_caps: BTreeMap<String, Vec<String>>,
    /// Whether a module inside an expression is being lowered: its values are computed at
    /// each reference (ADR 0285).
    in_local_module: bool,
    /// The values in scope: one frame for each enclosing module, this module last.
    frames: Arc<Vec<Frame>>,
    /// Names of all inputs (ADR 0052).
    env: Rc<NameEnv>,
    /// Modules brought in by `open`, in order; a later one shadows an earlier one.
    opens: Vec<ModulePath>,
    /// `module U = M` aliases and `let module M = struct .. end` names (-> this module).
    aliases: BTreeMap<String, ModulePath>,
    /// The file was read as Latin-1: literals are its original bytes (ADR 0059).
    latin1: bool,
    /// The `external`s of the embedded standard library, by symbol (ADR 0064).
    lib_externs: Rc<BTreeMap<String, ExternInfo>>,
    /// The `external`s of this module, by symbol.
    own_externs: BTreeMap<String, ExternInfo>,
    /// Top-level names this module defines more than once: name -> the definitions in source
    /// order, each with the start of its name and its symbol (ADR 0064).
    shadow: BTreeMap<String, Vec<(usize, String)>>,
    /// Where the `open`s of local opens (`let open M in`, `M.( e )`) start in `opens`: their
    /// names hide the names of this module (ADR 0064 `I7`).
    local_open_base: Option<usize>,
    /// First-class module bindings `(module A)` -> runtime ID variable name (ADR 0114).
    local_mod_vars: BTreeMap<String, String>,
    package_signatures: BTreeMap<(ModulePath, String), Option<packages::PackageSig>>,
    local_packages: BTreeMap<String, packages::Package>,
    /// Top-level string / `format_of_string` constants: symbol -> literal value (ADR 0114).
    const_strs: BTreeMap<String, String>,
    format_forwarders: BTreeMap<String, format_forwarders::Forwarder>,
    /// The name of the file, for `Assert_failure` and `Match_failure`.
    file: String,
    /// The text of the file, empty when it is not known.
    source: Rc<str>,
    /// The offset of an expression in parentheses, and the start of the outermost ones.
    parens: Option<(usize, Pos)>,
    /// The forms of the file that are not known, one set for all copies.
    forms: Rc<RefCell<FormErrors>>,
    /// The types of the file, as [`compare::add_functions`] reads them, one list for all copies
    /// (ADR 0286).
    ctor_order: Rc<RefCell<Vec<String>>>,
    /// The labels of the functions of the file, one table for all copies (ADR 0314).
    labels: Rc<RefCell<labelled::LabelTable>>,
    /// Whether the code is the body of a functor of the standard library.
    library_code: bool,
}

/// One step of the top level of a file (ADR 0285).
#[derive(Debug, Clone)]
enum InitStep {
    /// Evaluate a value.
    Value(String),
    /// Call a function without parameters and drop its result.
    Effect(String),
}

/// The values that the structure of one module has brought into scope so far (ADR 0285). Its
/// steps are numbered in the order written.
#[derive(Debug, Clone, Default)]
struct Frame {
    /// The definitions of each name: the step, the symbol and the arity.
    defs: BTreeMap<String, Vec<(usize, String, usize)>>,
    /// The modules of `open` and `include`.
    modules: Vec<(usize, ModulePath)>,
    variant_types: BTreeMap<String, Option<variant_patterns::VariantTags>>,
    /// The record types.
    /// The exceptions, and the constructors that `+=` adds.
    exceptions: Vec<(usize, ExceptionDef)>,
    len: usize,
    /// The number of steps that the expression being lowered sees.
    seen: usize,
}

impl Frame {
    fn step(&mut self) -> usize {
        self.len += 1;
        self.seen = self.len;
        self.len - 1
    }

    /// The latest value `name` among the steps seen. `of_module` looks in one module.
    fn find(
        &self,
        name: &str,
        of_module: impl Fn(&ModulePath) -> Option<(String, usize)>,
    ) -> Option<(String, usize)> {
        let def = self
            .defs
            .get(name)
            .and_then(|ds| ds.iter().rev().find(|d| d.0 < self.seen));
        self.modules
            .iter()
            .rev()
            .filter(|(at, _)| *at < self.seen)
            .take_while(|(at, _)| def.is_none_or(|d| d.0 < *at))
            .find_map(|(_, m)| of_module(m))
            .or_else(|| def.map(|(_, sym, arity)| (sym.clone(), *arity)))
    }

    /// The latest exception `name` among the steps seen (ADR 0311).
    fn find_exception(
        &self,
        name: &str,
        of_module: impl Fn(&ModulePath) -> Option<(String, usize)>,
    ) -> Option<(String, usize)> {
        let own = self
            .exceptions
            .iter()
            .rev()
            .find(|(at, e)| *at < self.seen && e.name == name);
        self.modules
            .iter()
            .rev()
            .filter(|(at, _)| *at < self.seen)
            .take_while(|(at, _)| own.is_none_or(|e| e.0 < *at))
            .find_map(|(_, m)| of_module(m))
            .or_else(|| own.map(|(_, e)| (e.symbol.clone(), e.arity)))
    }
}

/// The frames a file starts with: `Stdlib`, which every other module opens, and its own.
fn root_frames(module: &ModulePath) -> Arc<Vec<Frame>> {
    let mut std = Frame::default();
    if module.0.first().is_none_or(|m| m != stdlib::STDLIB) {
        let at = std.step();
        std.modules
            .push((at, ModulePath(vec![stdlib::STDLIB.to_owned()])));
    }
    Arc::new(vec![std, Frame::default()])
}

/// `outer` with the frame of a module inside it.
fn with_new_frame(outer: &[Frame]) -> Arc<Vec<Frame>> {
    Arc::new(outer.iter().cloned().chain([Frame::default()]).collect())
}

fn value_arity(kind: &NameKind) -> usize {
    match kind {
        NameKind::Function { arity } => *arity,
        _ => 0,
    }
}

/// Where the name that a declaration defines starts.
fn name_offset(decl: &CstNode) -> usize {
    decl.child_rule("ValIdent")
        .unwrap_or(decl)
        .span
        .start
        .offset
}

impl LowerCtx {
    fn new(module_path: ModulePath, input_index: usize, env: Rc<NameEnv>) -> Self {
        let ctors = builtin_ctors();
        let opens = implicit_opens(&module_path, &env);
        let frames = root_frames(&module_path);
        Self {
            ctors,
            funcs: Vec::new(),
            fresh: Fresh::with_prefix(generated_symbol(&module_path, input_index, "")),
            exceptions: Vec::new(),
            local_exceptions: Vec::new(),
            wants: Rc::default(),
            program: Rc::default(),
            records: Vec::new(),
            seen_records: Vec::new(),
            later_modules: BTreeSet::new(),
            fn_ret_float: BTreeMap::new(),
            module_path,
            input_index,
            module_fns: BTreeMap::new(),
            eta_cache: BTreeMap::new(),
            cafs: Vec::new(),
            init: Vec::new(),
            local_module_env: None,
            sym_caps: BTreeMap::new(),
            in_local_module: false,
            frames,
            opens,
            env,
            aliases: BTreeMap::new(),
            latin1: false,
            lib_externs: Rc::new(BTreeMap::new()),
            own_externs: BTreeMap::new(),
            shadow: BTreeMap::new(),
            local_open_base: None,
            local_mod_vars: BTreeMap::new(),
            package_signatures: BTreeMap::new(),
            local_packages: BTreeMap::new(),
            const_strs: BTreeMap::new(),
            format_forwarders: BTreeMap::new(),
            file: String::new(),
            source: Rc::from(""),
            parens: None,
            forms: Rc::default(),
            ctor_order: Rc::default(),
            labels: Rc::default(),
            library_code: false,
        }
    }

    /// `raise (<exception> (file, line, column))`. The column is in bytes, from 0.
    fn raise_at(&mut self, exception: &str, at: Pos) -> FrontendExpr {
        let chars = at.column.saturating_sub(1);
        let line = self.source.lines().nth(at.line.saturating_sub(1));
        let column = match line {
            // Latin-1 has one byte for each character.
            Some(line) if !self.latin1 => line.chars().take(chars).map(char::len_utf8).sum(),
            _ => chars,
        };
        let at = vec![str_lit(&self.file), int(at.line as i64), int(column as i64)];
        let at = make_con(TAG_TUPLE3, "_Tuple3", at);
        let (sym, tag, _) = externs::predef_exception(exception).unwrap();
        self.ctors.register_fixed(sym.clone(), tag, 1);
        throw_expr(make_con(tag, sym, vec![at]))
    }

    /// What runs when nothing matches: `Match_failure` with the position `at` (ADR 0308).
    fn match_failure(&mut self, at: Pos) -> FrontendExpr {
        self.raise_at("Match_failure", at)
    }

    /// The start of the expression `node`, with the parentheses around it.
    fn start_of(&self, node: &CstNode) -> Pos {
        self.parens
            .filter(|(inner, _)| *inner == node.span.start.offset)
            .map_or(node.span.start, |(_, outer)| outer)
    }

    /// Report a form that this lowering does not know (ADR 0277). The embedded standard library
    /// keeps the forms that `adr0277_i8_library_forms_are_listed` counts.
    fn unknown_form(&self, form: &str, node: &CstNode) {
        if !stdlib::is_library_index(self.input_index) {
            self.forms.borrow_mut().insert(gate::form_error(form, node));
        }
    }

    fn unknown_expr(&self, form: &str, node: &CstNode) -> TypedExpr {
        self.unknown_form(form, node);
        TypedExpr::scalar(unit())
    }

    fn unknown_pat(&self, form: &str, node: &CstNode) -> Pat {
        self.unknown_form(form, node);
        Pat::Wild
    }

    /// A copy for lowering a match arm: same tables, no functions of its own yet.
    fn snapshot(&self) -> Self {
        Self {
            funcs: Vec::new(),
            eta_cache: BTreeMap::new(),
            cafs: Vec::new(),
            init: Vec::new(),
            ..self.clone()
        }
    }

    /// Keep the constructors that a match-arm snapshot registered.
    fn merge_ctors(&mut self, ctors: impl IntoIterator<Item = CtorEntry>) {
        for (name, (tag, arity)) in ctors {
            if !self.ctors.ctors.contains_key(&name) {
                self.ctors.register_fixed(name, tag, arity);
            }
        }
    }

    /// The symbol of a top-level definition of this module (ADR 0052).
    fn top_sym(&self, name: &str) -> String {
        qualified_symbol(&self.module_path, name)
    }

    /// The symbol of a name the lowering generates (ADR 0052).
    fn gen_sym(&self, name: &str) -> String {
        generated_symbol(&self.module_path, self.input_index, name)
    }

    /// Pass 1: register types, exceptions, extensions, and top-level let names.
    /// A name defined by several top-level `let`s gets one symbol per definition: the last
    /// one the symbol of the name, the others a symbol of their own (ADR 0064).
    fn register_items(&mut self, items: &[&CstNode]) {
        self.register_items_inner(items, None);
    }

    fn register_items_inner(
        &mut self,
        items: &[&CstNode],
        claimed: Option<&BTreeMap<String, usize>>,
    ) {
        let mut defs: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        let mut pending_externs: Vec<(String, usize, ExternInfo)> = Vec::new();
        for si in items {
            if let Some(lsi) = si.child_rule("LocalStructureItem") {
                self.register_local_structure_item(lsi, false);
                if let Some(pd) = lsi.child_rule("PrimitiveDecl")
                    && let Some((name, info)) = primitive_decl(pd)
                {
                    let at = name_offset(pd);
                    self.module_fns.insert(name.clone(), info.arity);
                    defs.entry(name.clone()).or_default().push(at);
                    pending_externs.push((name, at, info));
                }
            } else if let Some(lb) = si.child_rule("LetBindings")
                && let Some(lbn) = lb.child_rule("LetBindingsNoExt")
            {
                for b in let_binding_bodies(lbn) {
                    if let Some(vi) = b.child_rule("ValIdent")
                        && b.child_rule("StrictBinding")
                            .is_none_or(|sb| count_strict_arity(sb) == 0)
                        && let Some(se) = b
                            .child_rule("StrictBinding")
                            .and_then(|sb| sb.child_rule("SeqExpr"))
                            .or_else(|| b.child_rule("SeqExpr"))
                        && let Some(s) = extract_static_format_rhs(se)
                    {
                        self.const_strs
                            .insert(self.top_sym(&clean_val_ident(vi)), s);
                    }
                }
                for (name, at, arity) in let_names(lbn) {
                    self.module_fns.insert(name.clone(), arity);
                    defs.entry(name).or_default().push(at);
                }
            }
        }
        for (name, ds) in defs {
            let is_claimed = claimed.is_some_and(|c| c.contains_key(&name));
            if ds.len() < 2 && !is_claimed {
                continue;
            }
            let last = ds.len() - 1;
            let v = ds
                .into_iter()
                .enumerate()
                .map(|(k, at)| {
                    let sym = if k == last && !is_claimed {
                        self.top_sym(&name)
                    } else {
                        let suffix = self.fresh.fresh("");
                        self.top_sym(&format!("{name}__shadowed{k}_{suffix}"))
                    };
                    (at, sym)
                })
                .collect();
            self.shadow.insert(name, v);
        }
        for (name, at, info) in pending_externs {
            let sym = self.def_sym(&name, at);
            self.own_externs.insert(sym, info);
        }
    }

    fn frame(&mut self) -> &mut Frame {
        let frames = Arc::make_mut(&mut self.frames);
        if frames.is_empty() {
            frames.push(Frame::default());
        }
        let last = frames.len() - 1;
        &mut frames[last]
    }

    fn scope_len(&self) -> usize {
        self.frames.last().map_or(0, |f| f.len)
    }

    /// Hide the steps of this module from `seen` on.
    fn see_only(&mut self, seen: usize) {
        self.frame().seen = seen;
    }

    fn push_def(&mut self, name: &str, sym: String, arity: usize) {
        let frame = self.frame();
        let at = frame.step();
        frame
            .defs
            .entry(name.to_owned())
            .or_default()
            .push((at, sym, arity));
    }

    /// The definition of `name` at `at` comes into scope.
    fn define(&mut self, name: &str, at: usize, arity: usize) {
        self.push_def(name, self.def_sym(name, at), arity);
    }

    fn define_let(&mut self, lbn: &CstNode) {
        for (name, at, arity) in let_names(lbn) {
            self.define(&name, at, arity);
        }
    }

    /// The exceptions that `lsi` declares come into scope.
    fn define_exceptions(&mut self, lsi: &CstNode) {
        let at = lsi.span.start.offset;
        let new: Vec<ExceptionDef> = self
            .exceptions
            .iter()
            .filter(|e| e.at == at && e.home == self.module_path)
            .cloned()
            .collect();
        for e in new {
            let frame = self.frame();
            let at = frame.step();
            frame.exceptions.push((at, e));
        }
    }

    /// The exceptions of this module, the last one of each name.
    fn exception_exports(&self) -> Vec<ExportedName> {
        let own = self
            .exceptions
            .iter()
            .filter(|e| e.home == self.module_path);
        let latest: BTreeMap<&str, &ExceptionDef> = own.map(|e| (e.name.as_str(), e)).collect();
        latest
            .into_values()
            .map(|e| ExportedName {
                name: e.name.clone(),
                symbol: e.symbol.clone(),
                kind: NameKind::Constructor {
                    tag: ctor_hash(&e.symbol),
                    arity: e.arity,
                },
                public: true,
            })
            .collect()
    }

    fn push_names_of(&mut self, module: ModulePath) {
        let frame = self.frame();
        let at = frame.step();
        frame.modules.push((at, module));
    }

    /// The values of the module `path` come into scope (`open`, `include`).
    fn bring_names_of(&mut self, path: &[String]) {
        if let Some(ModRef::Input(m)) = self.resolve_module_ref(path) {
            self.push_names_of(m);
        }
    }

    /// The symbol of the definition of `name` whose name starts at `at`.
    fn def_sym(&self, name: &str, at: usize) -> String {
        self.shadow
            .get(name)
            .and_then(|ds| ds.iter().find(|d| d.0 == at))
            .map_or_else(|| self.top_sym(name), |d| d.1.clone())
    }

    fn lower_implementation(&mut self, root: &CstNode) -> Result<(), String> {
        let Some(st) = root.child_rule("Structure") else {
            return Ok(());
        };
        self.register_items(&try_flat_items(Some(st))?);
        self.lower_structure(Some(st))
    }

    /// Pass 2 over a registered structure: lower its let bindings, expressions, nested modules
    /// and includes; report any other declaration that produces code as unsupported, in source
    /// order (ADR 0051).
    fn lower_structure(&mut self, st: Option<&CstNode>) -> Result<(), String> {
        let Some(st) = st else {
            return Ok(());
        };
        for (name, _) in nested_structs(&try_flat_items(Some(st))?) {
            self.later_modules.insert(self.module_path.child(&name));
        }
        for ch in st.children.iter().filter(|c| !c.is_token) {
            match ch.kind.as_str() {
                "StrExp" => self.lower_str_exp(ch)?,
                "StructureElement" => {
                    if let Some(e) = ch.child_rule("StrExp") {
                        self.lower_str_exp(e)?;
                    }
                    if let Some(si) = ch.child_rule("StructureItem")
                        && item_optcomp_active(si)?
                    {
                        self.lower_structure_item(si)?;
                    }
                }
                _ => return Err(unsupported_declaration(ch)),
            }
        }
        Ok(())
    }

    /// An expression at the top level runs in its turn, and its value is dropped (ADR 0285).
    fn lower_str_exp(&mut self, e: &CstNode) -> Result<(), String> {
        if self.in_local_module {
            return Err(unsupported_declaration(e));
        }
        let Some(se) = e.child_rule("SeqExpr") else {
            return Err(unsupported_declaration(e));
        };
        let res = self.lower_seq_expr(se, &BTreeMap::new(), &BTreeSet::new())?;
        self.push_effect(res.expr);
        Ok(())
    }

    /// Define the top-level value `sym` (ADR 0285). It is evaluated once, in its turn, unless
    /// building it again gives the same value for no more work.
    fn push_value(&mut self, sym: String, e: FrontendExpr) {
        if self.in_local_module || is_constant(&e) {
            self.funcs.push(simple_fn(sym, true, Vec::new(), e));
        } else {
            self.push_caf(sym, true, e);
        }
    }

    /// The body of a function in the table of CAFs only calls another one: the table does not
    /// take a body that writes or calls the host itself (ADR 0162).
    fn push_caf(&mut self, sym: String, is_pub: bool, e: FrontendExpr) {
        let hidden = derived_symbol(&sym, "once");
        self.funcs.push(simple_fn(&hidden, false, Vec::new(), e));
        self.funcs
            .push(simple_fn(&sym, is_pub, Vec::new(), app(hidden, Vec::new())));
        self.cafs.push(sym.clone());
        self.init.push(InitStep::Value(sym));
    }

    /// Run `e` at this point of the top level.
    fn push_effect(&mut self, e: FrontendExpr) {
        let sym = if self
            .init
            .iter()
            .any(|step| matches!(step, InitStep::Effect(_)))
        {
            self.fresh.fresh("main_entry")
        } else {
            self.gen_sym("main_entry")
        };
        self.funcs.push(simple_fn(&sym, true, Vec::new(), e));
        self.init.push(InitStep::Effect(sym));
    }

    /// The function that runs the top level of this file. `compile_library` takes it out: its
    /// parameters are the files that this one uses.
    fn push_file_init(&mut self, uses: Vec<String>) {
        if self.init.is_empty() && uses.is_empty() {
            return;
        }
        let steps = std::mem::take(&mut self.init);
        let body = steps.into_iter().rev().fold(int(0), |rest, step| {
            let (InitStep::Value(f) | InitStep::Effect(f)) = step;
            let_in(self.fresh.fresh("_i"), app(f, Vec::new()), rest)
        });
        self.funcs
            .push(simple_fn(self.gen_sym(files::FILE_INIT), false, uses, body));
    }

    fn into_module(mut self) -> FrontendCoreModule {
        let types = self.ctor_order.take();
        let types: BTreeSet<String> = types.into_iter().collect();
        let types: Vec<String> = types.into_iter().collect();
        if !types.is_empty() {
            // A space keeps the name apart from every name of a program.
            let name = format!("{} {}", self.gen_sym(""), compare::CTOR_ORDER);
            self.funcs.push(simple_fn(name, false, types, int(0)));
        }
        let mut m = make_module("ocaml", self.ctors, self.funcs);
        m.cafs = self
            .cafs
            .into_iter()
            .map(|func| CafDecl { func, origin: None })
            .collect();
        let mut is_lazy = false;
        for f in &m.funcs {
            for_each_expr(&f.body, &mut |e| {
                is_lazy |= match e {
                    FrontendExpr::LetThunk { cycle_mode, .. } => *cycle_mode == LAZY_CYCLE,
                    FrontendExpr::LetRec { bindings, .. } => {
                        bindings.iter().any(|b| b.cycle_mode == LAZY_CYCLE)
                    }
                    _ => false,
                };
            });
        }
        if is_lazy {
            m.origins = vec![RuntimeOrigin {
                cyclic_message: LAZY_CYCLE_MESSAGE.to_owned(),
            }];
        }
        m
    }

    /// `module M = struct .. end`: lower the structure as the module `<current>.M` (ADR 0056).
    /// The names, constructors, `open`s and aliases of the nested module end with it; those of
    /// the enclosing modules stay visible inside it.
    fn lower_nested_module(&mut self, name: &str, body: Option<&CstNode>) -> Result<(), String> {
        let inner = self.module_path.child(name);
        let frames = with_new_frame(&self.frames);
        let saved_frames = std::mem::replace(&mut self.frames, frames);
        let saved_path = std::mem::replace(&mut self.module_path, inner);
        let saved_fns = std::mem::take(&mut self.module_fns);
        let saved_shadow = std::mem::take(&mut self.shadow);
        let saved_opens = self.opens.len();
        let saved_aliases = self.aliases.clone();
        let saved_records = self.records.len();
        self.register_items(&try_flat_items(body)?);
        let res = self.lower_structure(body);
        self.frames = saved_frames;
        self.module_path = saved_path;
        self.module_fns = saved_fns;
        self.shadow = saved_shadow;
        self.opens.truncate(saved_opens);
        self.aliases = saved_aliases;
        self.seen_records
            .extend(self.records.drain(saved_records..));
        res
    }

    /// Snapshot the current module's functions, values, constructors, and nested modules into a
    /// [`ModuleEntry`] and add it to `self.env` so subsequent items and callers can resolve
    /// functor instantiations or local `let module` bindings (ADR 0083).
    fn export_current_module_entry(
        &self,
        nested_items: &[&CstNode],
        includes: Vec<ModulePath>,
    ) -> ModuleEntry {
        let mut names: Vec<ExportedName> = self
            .module_fns
            .iter()
            .map(|(name, &arity)| {
                let symbol = self
                    .frames
                    .last()
                    .and_then(|f| f.defs.get(name))
                    .and_then(|ds| ds.last())
                    .map_or_else(|| self.top_sym(name), |(_, sym, _)| sym.clone());
                ExportedName {
                    name: name.clone(),
                    symbol,
                    kind: if arity == 0 {
                        NameKind::Value
                    } else {
                        NameKind::Function { arity }
                    },
                    public: true,
                }
            })
            .collect();
        names.extend(self.exception_exports());
        names.extend(self.field_exports());
        for (n, _) in nested_structs(nested_items) {
            names.push(ExportedName {
                name: n.clone(),
                symbol: self.module_path.child(&n).dotted(),
                kind: NameKind::Module,
                public: true,
            });
        }
        for (aname, apath) in &self.aliases {
            if apath != &self.module_path {
                names.push(ExportedName {
                    name: aname.clone(),
                    symbol: apath.dotted(),
                    kind: NameKind::Module,
                    public: true,
                });
            }
        }
        let mut entry = ModuleEntry::new(self.module_path.clone(), names);
        entry.includes = includes;
        entry.labels = self.label_entries_of(&entry);
        entry
    }

    fn resolve_functor_ref(&self, decl: &CstNode, callee: &[String]) -> Result<FunctorDef, String> {
        let mut cands = Vec::new();
        if let Some(ModRef::Input(p)) = self.resolve_module_ref(callee) {
            cands.push(p);
        } else if let Some(ModRef::Own) = self.resolve_module_ref(callee) {
            cands.push(self.module_path.clone());
        }
        if let Some((first, rest)) = callee.split_first()
            && let Some(target) = self.aliases.get(first)
        {
            let mut p = target.clone();
            p.0.extend(rest.iter().cloned());
            cands.push(p);
        }
        for anc in self.module_path.ancestors() {
            let mut p = anc.0.clone();
            p.extend(callee.iter().cloned());
            cands.push(ModulePath(p));
        }
        for open in self.opens.iter().rev() {
            let mut p = open.0.clone();
            p.extend(callee.iter().cloned());
            cands.push(ModulePath(p));
        }
        cands.push(ModulePath(callee.to_vec()));
        for cand in cands {
            if let Some(def) = find_functor_def(&cand) {
                return Ok(def);
            }
        }
        Err(unknown_module(decl, &callee.join(".")))
    }

    fn bind_functor_args(
        &mut self,
        node: &CstNode,
        target: &ModulePath,
        def: &FunctorDef,
        args: &[FunctorArgSpec<'_>],
    ) -> Result<BTreeMap<String, ModulePath>, String> {
        let mut arg_aliases = def.owner_aliases.clone();
        for (idx, (pname, arg)) in def.params.iter().zip(args).enumerate() {
            match arg {
                FunctorArgSpec::Unit => {}
                FunctorArgSpec::Expr(me) => {
                    if let Some(path) = plain_module_path(me) {
                        let resolved = match self.resolve_module_ref(&path) {
                            Some(ModRef::Own) => self.module_path.clone(),
                            Some(ModRef::Input(p)) => p,
                            None if is_stdlib_module(&path) => ModulePath(path),
                            None => return Err(unknown_module(node, &path.join("."))),
                        };
                        arg_aliases.insert(pname.clone(), resolved);
                    } else if let Some(body) = struct_of(me) {
                        let arg_name = format!("__arg_{idx}_{}", self.fresh.fresh(""));
                        let arg_path = target.child(&arg_name);
                        let outer_frames = if self.in_local_module {
                            self.frames_in_expression()
                        } else {
                            self.frames.as_ref().clone()
                        };
                        self.lower_module_body_at(
                            &arg_path,
                            body,
                            self.aliases.clone(),
                            &[],
                            &outer_frames,
                        )?;
                        arg_aliases.insert(pname.clone(), arg_path);
                    } else if let Some((sub_c, sub_a)) = parse_functor_app(me) {
                        let sub_def = self.resolve_functor_ref(node, &sub_c)?;
                        let arg_name = format!("__arg_{idx}_{}", self.fresh.fresh(""));
                        let arg_path = target.child(&arg_name);
                        self.lower_functor_inst(node, &arg_path, &sub_def, &sub_a)?;
                        arg_aliases.insert(pname.clone(), arg_path);
                    } else {
                        return Err(unsupported_declaration(me));
                    }
                }
            }
        }
        Ok(arg_aliases)
    }

    /// Lower the body of a module that is not written at the path `target`: the argument or the
    /// result of a functor, or a module in an expression. `outer` holds the values it sees.
    /// The frames of the module, and one of the `let exception`s around this expression.
    fn frames_in_expression(&self) -> Vec<Frame> {
        let mut frame = Frame::default();
        for (_, e) in &self.local_exceptions {
            let at = frame.step();
            frame.exceptions.push((at, e.clone()));
        }
        self.frames.iter().cloned().chain([frame]).collect()
    }

    fn lower_module_body_at(
        &mut self,
        target: &ModulePath,
        body: Option<&CstNode>,
        body_aliases: BTreeMap<String, ModulePath>,
        extra_opens: &[ModulePath],
        outer: &[Frame],
    ) -> Result<(), String> {
        let saved_frames = std::mem::replace(&mut self.frames, with_new_frame(outer));
        let saved_exceptions = std::mem::take(&mut self.local_exceptions);
        let saved_path = std::mem::replace(&mut self.module_path, target.clone());
        let saved_fns = std::mem::take(&mut self.module_fns);
        let saved_shadow = std::mem::take(&mut self.shadow);
        let saved_opens = self.opens.len();
        let saved_aliases = std::mem::replace(&mut self.aliases, body_aliases);
        let saved_records = self.records.len();
        for o in extra_opens {
            if !self.opens.contains(o) {
                self.opens.push(o.clone());
            }
        }
        let items = try_flat_items(body)?;
        self.register_items(&items);
        let res = self.lower_structure(body);
        let mut entry = self.export_current_module_entry(&items, Vec::new());
        for si in &items {
            if let Some(inc) = si.child_rule("IncludeStmt")
                && let Some(qual) = plain_module_path(inc)
            {
                let inc_path = match self.resolve_module_ref(&qual) {
                    Some(ModRef::Own) => self.module_path.clone(),
                    Some(ModRef::Input(p)) => p,
                    None => ModulePath(qual),
                };
                entry.includes.push(inc_path);
            }
        }
        self.frames = saved_frames;
        self.module_path = saved_path;
        self.module_fns = saved_fns;
        self.shadow = saved_shadow;
        self.opens.truncate(saved_opens);
        self.aliases = saved_aliases;
        self.seen_records
            .extend(self.records.drain(saved_records..));
        self.local_exceptions = saved_exceptions;
        extend_name_env(&mut self.env, vec![entry]);
        res
    }

    fn lower_functor_inst(
        &mut self,
        node: &CstNode,
        target: &ModulePath,
        def: &FunctorDef,
        args: &[FunctorArgSpec<'_>],
    ) -> Result<(), String> {
        if args.len() < def.params.len() {
            return Err(unsupported_declaration(node));
        }
        if let Some(declared) = def.declared_entry(target) {
            extend_name_env(&mut self.env, vec![declared]);
        }
        let arg_aliases = self.bind_functor_args(node, target, def, args)?;
        let saved_local_module_env = self.local_module_env.take();
        let res = if let Some(body) = struct_of(&def.body) {
            let is_of_library = self.is_of_library(def);
            let outside = std::mem::replace(&mut self.library_code, is_of_library);
            let res = self.lower_module_body_at(
                target,
                body,
                arg_aliases,
                std::slice::from_ref(&def.owner_module),
                &def.scope,
            );
            self.library_code = outside;
            res
        } else if let Some((sub_c, sub_a)) = parse_functor_app(&def.body) {
            let sub_def = self.resolve_functor_ref(node, &sub_c)?;
            self.lower_functor_inst(node, target, &sub_def, &sub_a)
        } else if let Some(alias_path) = plain_module_path(&def.body) {
            let mut full = alias_path;
            if let Some((first, rest)) = full.split_first()
                && let Some(mapped) = arg_aliases.get(first)
            {
                let mut next = mapped.0.clone();
                next.extend(rest.iter().cloned());
                full = next;
            }
            let entry = ModuleEntry {
                includes: vec![ModulePath(full)],
                ..ModuleEntry::new(target.clone(), Vec::new())
            };
            extend_name_env(&mut self.env, vec![entry]);
            Ok(())
        } else {
            Err(unsupported_declaration(&def.body))
        };
        self.local_module_env = saved_local_module_env;
        res
    }

    /// Whether `def` is a functor of the standard library that no input defines again.
    fn is_of_library(&self, def: &FunctorDef) -> bool {
        let top = ModulePath(def.owner_module.0.iter().take(1).cloned().collect());
        def.of_library && stdlib::find(&top).is_some()
    }

    fn lower_functor_include(
        &mut self,
        node: &CstNode,
        def: &FunctorDef,
        args: &[FunctorArgSpec<'_>],
    ) -> Result<(), String> {
        if args.len() < def.params.len() {
            return Err(unsupported_declaration(node));
        }
        let cur = self.module_path.clone();
        let arg_aliases = self.bind_functor_args(node, &cur, def, args)?;
        let Some(body) = struct_of(&def.body) else {
            return Err(unsupported_declaration(&def.body));
        };
        let saved_opens = self.opens.len();
        let saved_aliases = self.aliases.clone();
        if !self.opens.contains(&def.owner_module) {
            self.opens.push(def.owner_module.clone());
        }
        self.aliases.extend(arg_aliases);
        let saved_fns = self.module_fns.clone();
        let saved_shadow = std::mem::take(&mut self.shadow);
        let items = try_flat_items(body)?;
        self.register_items_inner(&items, Some(&saved_fns));
        let saved_frames = std::mem::replace(&mut self.frames, with_new_frame(&def.scope));
        let res = self.lower_structure(body);
        let included = std::mem::replace(&mut self.frames, saved_frames);
        self.shadow = saved_shadow;
        for (k, v) in saved_fns {
            self.module_fns.insert(k, v);
        }
        for (name, defs) in included.last().map(|f| &f.defs).into_iter().flatten() {
            if let Some((_, sym, arity)) = defs.last() {
                self.push_def(name, sym.clone(), *arity);
            }
        }
        let entry = self.export_current_module_entry(&items, Vec::new());
        extend_name_env(&mut self.env, vec![entry]);
        self.opens.truncate(saved_opens);
        self.aliases = saved_aliases;
        res
    }

    /// `include M` (ADR 0056): the names of an input or nested module come in through the
    /// name environment; a standard-library module is skipped; any other module is unknown.
    /// `include struct .. end` and `include (M : S)` and `include F(X)` are lowered (ADR 0083).
    fn lower_include(&mut self, inc: &CstNode) -> Result<(), String> {
        if let Some(body) = struct_of(inc) {
            return self.lower_structure(body);
        }
        if let Some((callee, args)) = parse_functor_app(inc) {
            let def = self.resolve_functor_ref(inc, &callee)?;
            return self.lower_functor_include(inc, &def, &args);
        }
        let Some(path) = plain_module_path(inc) else {
            return Err(unsupported_declaration(inc));
        };
        match self.resolve_module_ref(&path) {
            Some(_) => {
                self.bring_names_of(&path);
                Ok(())
            }
            None if is_stdlib_module(&path) => Ok(()),
            None => Err(unknown_module(inc, &path.join("."))),
        }
    }

    /// Classify one `StructureItem` (ADR 0051).
    /// Lowered: `let` without an extension, `module M = struct .. end` and `include` (ADR 0056).
    /// Resolved (ADR 0052): `open M`, `module U = M`.
    /// No-code: `type` (also `+=`), `exception`, `val`, `module type`, `class type`, floating
    /// attributes.
    /// Everything else is an unsupported declaration.
    fn lower_structure_item(&mut self, si: &CstNode) -> Result<(), String> {
        let Some(item) = si.children.iter().find(|c| !c.is_token) else {
            return Ok(());
        };
        self.define_exceptions(item);
        match item.kind.as_str() {
            "LetBindings" => match item.child_rule("LetBindingsNoExt") {
                Some(lbn) if lbn.has_token("rec") => {
                    self.note_let(lbn)?;
                    self.define_let(lbn);
                    self.lower_top_let_bindings(lbn)
                }
                Some(lbn) => {
                    self.note_let(lbn)?;
                    self.lower_top_let_bindings(lbn)?;
                    self.define_let(lbn);
                    Ok(())
                }
                None => Err(unsupported_declaration(item)),
            },
            "LocalStructureItem" => {
                let Some(decl) = item.children.iter().find(|c| !c.is_token) else {
                    return Ok(());
                };
                match decl.kind.as_str() {
                    "OpenDecl" => {
                        self.open_module(decl)?;
                        if let Some(path) = plain_module_path(decl) {
                            self.bring_names_of(&path);
                        }
                        Ok(())
                    }
                    "ModuleBinding" => {
                        let mb_body = decl.child_rule("ModuleBindingBody");
                        let name = decl
                            .child_rule("ModuleName")
                            .map(|m| m.collect_text().trim().to_owned())
                            .unwrap_or_else(|| "_".to_owned());
                        self.later_modules.remove(&self.module_path.child(&name));
                        if let Some(mb_body) = mb_body
                            && let Some(def) = extract_functor_def(
                                &self.module_path,
                                mb_body,
                                &self.aliases,
                                &self.frames,
                            )
                        {
                            register_functor_def(
                                self.input_index,
                                self.module_path.child(&name),
                                def,
                            );
                            Ok(())
                        } else if let Some((alias_name, target)) = module_alias(item) {
                            self.bind_module_alias(decl, alias_name, &target)
                        } else if let Some((nested_name, body)) = nested_struct(item) {
                            self.lower_nested_module(&nested_name, body)
                        } else if let Some(mb_body) = mb_body
                            && let Some((callee, args)) = parse_functor_app(mb_body)
                        {
                            let def = self.resolve_functor_ref(decl, &callee)?;
                            let target = self.module_path.child(&name);
                            self.lower_functor_inst(decl, &target, &def, &args)
                        } else {
                            Err(unsupported_declaration(decl))
                        }
                    }
                    "TypeDecls" => {
                        self.note_types(decl);
                        self.note_variant_types(decl);
                        Ok(())
                    }
                    "ModuleTypeDecl" => {
                        self.note_package_signature(decl);
                        Ok(())
                    }
                    "StrTypeExtension" | "StrExceptionDecl" | "SigExceptionDecl"
                    | "ValueDescription" | "ClassTypeDecls" | "FloatingAttribute" => Ok(()),
                    "PrimitiveDecl" => {
                        self.note_primitive(decl);
                        self.lower_extern(decl)?;
                        if let Some((name, info)) = primitive_decl(decl) {
                            self.define(&name, name_offset(decl), info.arity);
                        }
                        Ok(())
                    }
                    _ => Err(unsupported_declaration(decl)),
                }
            }
            "IncludeStmt" => self.lower_include(item),
            _ => Err(unsupported_declaration(item)),
        }
    }

    /// Lower an `external` declaration (ADR 0107): map `%` and `caml_*` primitives through
    /// `externs::lookup`, or emit a function that stops the program when it is called
    /// (ADR 0259).
    fn lower_extern(&mut self, pd: &CstNode) -> Result<(), String> {
        let Some((name, info)) = primitive_decl(pd) else {
            return Err(unsupported_declaration(pd));
        };
        let sym = self.def_sym(&name, name_offset(pd));
        self.fn_ret_float.insert(sym.clone(), info.ret_float);
        let f = if info.prim == "caml_obj_tag" {
            compare::obj_tag(&mut self.ctors, &sym)
        } else {
            match externs::lookup(&info.prim) {
                Some(build) => extern_fn(&mut self.fresh, &sym, &info, build),
                None => stub_extern_func(
                    &mut self.fresh,
                    &sym,
                    info.arity,
                    &format!("unsupported external `{}`", info.prim),
                ),
            }
        };
        self.funcs.push(f);
        Ok(())
    }

    /// The `external` the symbol `sym` names, if it is one.
    fn extern_info(&self, sym: &str) -> Option<&ExternInfo> {
        self.own_externs
            .get(sym)
            .or_else(|| self.lib_externs.get(sym))
    }

    /// Returns whether a reference to `sym` returns a `float` (ADR 0107).
    fn check_extern(&self, sym: &str, _node: &CstNode) -> Result<bool, String> {
        match self.extern_info(sym) {
            Some(info) => Ok(info.ret_float),
            None => Ok(self.fn_ret_float.get(sym).copied().unwrap_or(false)),
        }
    }

    /// Register the types, exceptions and extensions of `lsi`. With `flatten_modules` (a `let
    /// module` structure), those of a module binding's structure are registered in this module.
    fn register_local_structure_item(&mut self, lsi: &CstNode, flatten_modules: bool) {
        let at = lsi.span.start.offset;
        if let Some(td) = lsi.child_rule("TypeDecls") {
            self.register_type_decls(td);
        }
        if let Some(ste) = lsi.child_rule("StrTypeExtension") {
            for ec in ste.child_rules("ExtConstructor") {
                let alias = ec.child_rule("ConstrLongident");
                if let Some(cd) = ec.child_rule("ConstructorDecl") {
                    self.register_exception_decl(cd, at, flatten_modules);
                } else if let (Some(ci), Some(target)) = (ec.child_rule("ConstrIdent"), alias) {
                    self.register_exception_alias(ci, target, at, flatten_modules);
                }
            }
        }
        if let Some(sed) = lsi.child_rule("SigExceptionDecl") {
            self.register_exception_decl(sed, at, flatten_modules);
        }
        // `exception X = Y`: `X` names the constructor `Y` (ADR 0064), such as the exceptions of
        // the compiler that `stdlib.ml` exports again.
        if let Some(sed) = lsi.child_rule("StrExceptionDecl")
            && let Some(ci) = sed.child_rule("ConstrIdent")
            && let Some(target) = sed.child_rule("ConstrLongident")
        {
            self.register_exception_alias(ci, target, at, flatten_modules);
        }
        if flatten_modules && let Some(mb) = lsi.child_rule("ModuleBinding") {
            for inner_lsi in mb.find_all("LocalStructureItem") {
                self.register_local_structure_item(inner_lsi, true);
            }
        }
    }

    /// Register the exception that `decl`, which has a name and arguments, declares.
    fn register_exception_decl(&mut self, decl: &CstNode, at: usize, local: bool) {
        let Some(name) = decl.child_rule("ConstrIdent") else {
            return;
        };
        let name = name.collect_text().trim().to_owned();
        self.register_inline_record(&name, decl);
        self.register_exception(&name, constructor_decl_arity(decl), at, local);
    }

    fn register_exception_alias(
        &mut self,
        name: &CstNode,
        target: &CstNode,
        at: usize,
        local: bool,
    ) {
        let name = name.collect_text().trim().to_owned();
        match self.exception_of_alias(target.collect_text().trim()) {
            Some((symbol, arity)) => self.push_exception(&name, symbol, arity, at, local),
            None => self.register_exception(&name, 1, at, local),
        }
    }

    fn register_type_decls(&mut self, td: &CstNode) {
        let at = td.span.start.offset;
        // First TypeDecl in TypeDecls
        let tname = td
            .child_rule("Lid")
            .map(|l| l.collect_text().trim().to_owned())
            .unwrap_or_else(|| "rec".to_owned());
        if let Some(tk) = td.child_rule("TypeKind")
            && let Some(netk) = tk.child_rule("NonEmptyTypeKind")
        {
            self.register_non_empty_type_kind(&tname, netk, at);
        }
        for atd in td.child_rules("AndTypeDecl") {
            let nm = atd
                .child_rule("Lid")
                .map(|l| l.collect_text().trim().to_owned())
                .unwrap_or_else(|| "rec".to_owned());
            if let Some(tk) = atd.child_rule("TypeKind")
                && let Some(netk) = tk.child_rule("NonEmptyTypeKind")
            {
                self.register_non_empty_type_kind(&nm, netk, at);
            }
        }
    }

    fn register_record_fields(&mut self, decl: String, lds: &CstNode, at: usize) {
        let mut written = Vec::new();
        for ld in lds.child_rules("LabelDecl") {
            if let Some(lid) = ld.child_rule("Lid") {
                let name = lid.collect_text().trim().to_owned();
                written.push((name, ld.has_token("mutable")));
            }
        }
        if matches!(written.as_slice(), [(name, _)] if name == "contents") {
            // It may be a `ref`, whose value is a cell.
            return;
        }
        let order: Vec<&str> = written.iter().map(|(name, _)| name.as_str()).collect();
        let order = order.join(" ");
        written.sort();
        let (fields, mutable): (Vec<String>, Vec<bool>) = written.into_iter().unzip();
        let (ctor, tag) = self.register_record(&fields);
        self.ctor_order
            .borrow_mut()
            .push(format!("{} {tag} {order}", compare::RECORD));
        let record = RecordDef {
            decl,
            ctor,
            tag,
            fields,
            mutable,
            at,
            home: self.module_path.clone(),
        };
        self.records.push(self.with_cells(record));
    }

    /// `record` with the fields that hold a cell in some type of the program.
    fn with_cells(&self, mut record: RecordDef) -> RecordDef {
        for (field, mutable) in record.fields.iter().zip(&mut record.mutable) {
            *mutable |= self.is_cell(&record.ctor, field);
        }
        record
    }

    fn register_non_empty_type_kind(&mut self, tname: &str, netk: &CstNode, at: usize) {
        if let Some(cds) = netk.child_rule("ConstructorDecls") {
            let mut order = Vec::new();
            for cd in cds.child_rules("ConstructorDecl") {
                order.extend(self.register_constructor_decl(cd));
            }
            if !order.is_empty() {
                let types = format!("{} {}", compare::VARIANT, order.join(" "));
                self.ctor_order.borrow_mut().push(types);
            }
        } else if let Some(lds) = netk.child_rule("LabelDecls") {
            // A value of `ref` is a cell.
            if tname == "ref" && self.module_path.0 == [stdlib::STDLIB] {
                return;
            }
            let decl = match netk
                .child_rule("CoreType")
                .and_then(|ct| self.manifest_record(&ct.collect_text()))
            {
                Some(decl) => decl,
                None => self.top_sym(&format!("{RECORD_CTOR}{tname}")),
            };
            self.register_record_fields(decl, lds, at);
        }
    }

    /// The symbol of the record type `M.u` that `type t = M.u = { .. }` declares again.
    fn manifest_record(&self, manifest: &str) -> Option<String> {
        let last = manifest
            .split_whitespace()
            .last()?
            .trim_matches(|c| c == '(' || c == ')');
        let (module, name) = match last.rsplit_once('.') {
            Some((m, name)) => {
                let path: Vec<String> = m.split('.').map(|p| p.trim().to_owned()).collect();
                let module = match self.resolve_module_ref(&path) {
                    Some(ModRef::Input(m)) => m,
                    Some(ModRef::Own) => self.module_path.clone(),
                    None => ModulePath(path),
                };
                (module, name)
            }
            None => (self.module_path.clone(), last),
        };
        Some(qualified_symbol(&module, &format!("{RECORD_CTOR}{name}")))
    }

    /// The names of the fields of the record types that this module declares.
    fn field_exports(&self) -> Vec<ExportedName> {
        self.records
            .iter()
            .enumerate()
            .filter(|(_, r)| r.home == self.module_path)
            .flat_map(|(decl, r)| {
                r.fields
                    .iter()
                    .enumerate()
                    .map(move |(index, name)| ExportedName {
                        name: name.clone(),
                        symbol: r.decl.clone(),
                        kind: NameKind::Field {
                            tag: r.tag,
                            arity: r.fields.len(),
                            index,
                            mutable: r.mutable[index],
                            decl,
                        },
                        public: true,
                    })
            })
            .collect()
    }

    /// The record types of `module`, by its public fields, in the order written. The types it
    /// includes come before its own.
    fn records_of(&self, module: &ModulePath) -> Vec<RecordDef> {
        let own = qualified_symbol(module, RECORD_CTOR);
        let mut found: BTreeMap<(bool, usize, &str), (RecordDef, usize)> = BTreeMap::new();
        let names = self.env.names(module).unwrap_or_default();
        let hidden: BTreeSet<&str> = names
            .iter()
            .filter(|n| n.name.is_empty())
            .map(|n| n.symbol.as_str())
            .collect();
        for n in names {
            let NameKind::Field {
                tag,
                arity,
                index,
                mutable,
                decl,
            } = n.kind
            else {
                continue;
            };
            if !n.public || index >= arity || hidden.contains(n.symbol.as_str()) {
                continue;
            }
            let key = (n.symbol.starts_with(&own), decl, n.symbol.as_str());
            let (def, known) = found.entry(key).or_insert_with(|| {
                let def = RecordDef {
                    decl: n.symbol.clone(),
                    ctor: String::new(),
                    tag,
                    fields: vec![String::new(); arity],
                    mutable: vec![false; arity],
                    at: 0,
                    home: module.clone(),
                };
                (def, 0)
            });
            // A `.mli` declares the fields again.
            if def.fields[index].is_empty() {
                def.fields[index].clone_from(&n.name);
                def.mutable[index] = mutable;
                *known += 1;
            }
        }
        found
            .into_values()
            .filter(|(def, known)| *known == def.fields.len())
            .map(|(def, _)| {
                let (ctor, tag) = record(&def.fields);
                self.with_cells(RecordDef { ctor, tag, ..def })
            })
            .collect()
    }

    /// The record types that the record of an expression or a pattern with `labels` may have:
    /// every type of the program that has all of them. A qualified label narrows the search to
    /// its module.
    fn records_with(&mut self, labels: &[Vec<String>]) -> Vec<RecordDef> {
        let mut seen = BTreeSet::new();
        let mut found = self.record_types(labels);
        found.retain(|r| seen.insert(r.tag));
        for r in &found {
            self.ctors
                .register_fixed(r.ctor.clone(), r.tag, r.fields.len());
        }
        found
    }

    fn record_types(&self, labels: &[Vec<String>]) -> Vec<RecordDef> {
        let mut found: Vec<RecordDef> = Vec::new();
        let mut add = |r: RecordDef| {
            if found.iter().all(|f| f.decl != r.decl) {
                found.push(r);
            }
        };
        let qualified = labels.iter().find(|l| l.len() > 1);
        let module = qualified.map(|l| self.resolve_module_ref(&l[..l.len() - 1]));
        match module {
            Some(Some(ModRef::Input(m))) => self.records_of(&m).into_iter().for_each(&mut add),
            Some(Some(ModRef::Own)) => self
                .records
                .iter()
                .filter(|r| r.home == self.module_path)
                .cloned()
                .for_each(&mut add),
            Some(None) => {}
            None => {
                self.records.iter().cloned().for_each(&mut add);
                self.seen_records.iter().cloned().for_each(&mut add);
                if let Some(name) = labels.first().and_then(|l| l.last()) {
                    for (m, n) in self.env.fields_named(name) {
                        self.records_of(m)
                            .into_iter()
                            .filter(|r| r.decl == n.symbol)
                            .for_each(&mut add);
                    }
                }
            }
        }
        found.retain(|r| {
            labels
                .iter()
                .all(|l| l.last().is_some_and(|l| r.fields.contains(l)))
        });
        found
    }

    /// The field `label` in each type that may have it.
    fn fields_for(&mut self, label: &[String]) -> Vec<FieldRef> {
        let Some(name) = label.last() else {
            return Vec::new();
        };
        self.records_with(&[label.to_vec()])
            .iter()
            .filter_map(|r| Some(r.field(r.fields.iter().position(|f| f == name)?)))
            .collect()
    }

    /// The type of `{ l1 = ..; l2 = .. }`: any one of the program with exactly these fields
    /// (ADR 0311).
    fn record_to_make(&mut self, labels: &[Vec<String>]) -> Option<RecordDef> {
        let names: Vec<String> = labels.iter().filter_map(|l| l.last().cloned()).collect();
        let found = self.records_with(labels);
        let own = found.into_iter().find(|r| r.has_exactly(&names));
        own.or_else(|| self.library_record(&names))
    }

    /// A record type of a library module that the program does not name.
    fn library_record(&mut self, names: &[String]) -> Option<RecordDef> {
        let mut fields = names.to_vec();
        fields.sort();
        let (ctor, tag) = record(&fields);
        library_modules(tag).next()?;
        let mutable = vec![false; fields.len()];
        self.ctors.register_fixed(ctor.clone(), tag, fields.len());
        let record = RecordDef {
            decl: ctor.clone(),
            ctor,
            tag,
            fields,
            mutable,
            at: 0,
            home: ModulePath::default(),
        };
        Some(self.with_cells(record))
    }

    /// Register a constructor of a type, and return its tag and its name.
    fn register_constructor_decl(&mut self, cd: &CstNode) -> Option<String> {
        let name = ctors::constructor_name(cd)?;
        self.register_inline_record(&name, cd);
        let (_, tag, _) = self.register_variant(&name, constructor_decl_arity(cd));
        Some(format!("{tag}:{name}"))
    }

    /// Register the record of a constructor `A of { .. }`.
    fn register_inline_record(&mut self, name: &str, decl: &CstNode) {
        if let Some(lds) = decl
            .child_rule("GeneralizedArgs")
            .and_then(|ga| ga.child_rule("ConstructorArguments"))
            .and_then(|ca| ca.child_rule("LabelDecls"))
        {
            let symbol = self.top_sym(&format!("{RECORD_CTOR}{name}"));
            self.register_record_fields(symbol, lds, decl.span.start.offset);
        }
    }

    /// `open M` (top level or `let open M in`): push the module, skip a standard-library
    /// module, or report an unknown module (ADR 0052).
    fn open_module(&mut self, decl: &CstNode) -> Result<(), String> {
        let Some(path) = plain_module_path(decl) else {
            return Ok(());
        };
        match self.resolve_module_ref(&path) {
            Some(ModRef::Own) => self.opens.push(self.module_path.clone()),
            Some(ModRef::Input(p)) => self.opens.push(p),
            None if is_stdlib_module(&path) => self.opens.push(ModulePath(path)),
            None => return Err(unknown_module(decl, &path.join("."))),
        }
        Ok(())
    }

    /// `module U = M`: record the alias, or report an unknown module (ADR 0052). An alias of a
    /// standard-library module is kept so that `U.f` matches the builtin `M.f`.
    fn bind_module_alias(
        &mut self,
        decl: &CstNode,
        name: String,
        target: &[String],
    ) -> Result<(), String> {
        let path = match self.resolve_module_ref(target) {
            Some(ModRef::Own) => self.module_path.clone(),
            Some(ModRef::Input(p)) => p,
            None if is_stdlib_module(target) => ModulePath(target.to_vec()),
            None => return Err(unknown_module(decl, &target.join("."))),
        };
        self.aliases.insert(name, path);
        Ok(())
    }

    /// `ProgramEnv::find_nested_module` among the modules that are already defined.
    fn find_nested_module(&self, qual: &[String]) -> Option<ModulePath> {
        let from = &self.module_path;
        from.ancestors()
            .map(|m| ModulePath(m.0.iter().chain(qual).cloned().collect()))
            .find(|p| {
                !qual.is_empty()
                    && !from.0.starts_with(&p.0)
                    && !self.later_modules.iter().any(|l| p.0.starts_with(&l.0))
                    && self.env.has_module(p)
            })
    }

    /// Resolve the qualifier `M` of `M.x`: nested modules, multi-hop module aliases across
    /// scopes and modules, input modules, and opened modules (ADR 0052, ADR 0056, ADR 0083).
    fn resolve_module_ref(&self, qual: &[String]) -> Option<ModRef> {
        let classify = |p: ModulePath| -> Option<ModRef> {
            if p == self.module_path {
                Some(ModRef::Own)
            } else if self.env.has_module(&p) {
                Some(ModRef::Input(p))
            } else {
                None
            }
        };
        let opened_child = |o: &ModulePath, cur: &[String]| {
            let mut nested = o.clone();
            nested.0.extend(cur.iter().cloned());
            if classify(nested.clone()).is_some() {
                return Some(nested.0);
            }
            let alias = self
                .env
                .lookup_public_kind(o, &cur[0], |k| matches!(k, NameKind::Module))?;
            let mut p = ModulePath::from_dotted(&alias.symbol).0;
            p.extend(cur[1..].iter().cloned());
            Some(p)
        };
        let opened = |cur: &[String]| self.opens.iter().rev().find_map(|o| opened_child(o, cur));
        let structure_opened = |cur: &[String]| {
            self.frames.iter().rev().find_map(|frame| {
                frame
                    .modules
                    .iter()
                    .rev()
                    .filter(|(at, _)| *at < frame.seen)
                    .find_map(|(_, module)| opened_child(module, cur))
            })
        };
        let mut cur = qual.to_vec();
        let mut seen: BTreeSet<Vec<String>> = BTreeSet::new();
        for hop in 0..32 {
            if !seen.insert(cur.clone()) {
                break;
            }
            if cur.is_empty() {
                return None;
            }
            if hop == 0
                && let Some(target) = self.aliases.get(&cur[0])
                && *target != self.module_path
            {
                let mut next = target.0.clone();
                next.extend(cur[1..].iter().cloned());
                if next != cur {
                    cur = next;
                    continue;
                }
            }
            if let Some(p) = self.find_nested_module(&cur) {
                return classify(p);
            }
            // `open StdLabels` hides the module `List` of the library.
            if hop == 0
                && let Some(next) = opened(&cur)
                && next != cur
            {
                cur = next;
                continue;
            }
            if hop == 0
                && let Some(next) = structure_opened(&cur)
                && next != cur
            {
                cur = next;
                continue;
            }
            if let Some(r) = classify(ModulePath(cur.clone())) {
                return Some(r);
            }
            let mut next_step = None;
            for split_idx in (1..cur.len()).rev() {
                let prefix = &cur[..split_idx];
                let alias_name = &cur[split_idx];
                let more = &cur[split_idx + 1..];
                let prefix_mod = self
                    .find_nested_module(prefix)
                    .unwrap_or_else(|| ModulePath(prefix.to_vec()));
                if let Some(alias) = self
                    .env
                    .lookup_public_kind(&prefix_mod, alias_name, |k| matches!(k, NameKind::Module))
                {
                    let mut next = ModulePath::from_dotted(&alias.symbol).0;
                    next.extend(more.iter().cloned());
                    if next != cur {
                        next_step = Some(next);
                        break;
                    }
                }
            }
            if let Some(next) = next_step {
                cur = next;
                continue;
            }
            if let Some(target) = self.aliases.get(&cur[0]) {
                let mut next = target.0.clone();
                next.extend(cur[1..].iter().cloned());
                if next != cur {
                    cur = next;
                    continue;
                }
            }
            if let Some(next) = opened(&cur)
                && next != cur
            {
                cur = next;
                continue;
            }
            return None;
        }
        None
    }

    /// The qualifier of a builtin path with aliases expanded (`module P = Printf` makes
    /// `P.printf` the builtin `Printf.printf`), or an opened `Format` function.
    fn builtin_path(&self, path: &[String]) -> String {
        match path.split_first() {
            Some((first, rest)) if !rest.is_empty() => match self.aliases.get(first) {
                Some(target) if target != &self.module_path => {
                    let mut p = target.0.clone();
                    p.extend(rest.iter().cloned());
                    p.join(".")
                }
                _ => path.join("."),
            },
            Some((first, _)) => {
                let is_format = matches!(
                    first.as_str(),
                    "fprintf"
                        | "printf"
                        | "eprintf"
                        | "sprintf"
                        | "asprintf"
                        | "ksprintf"
                        | "kasprintf"
                        | "pp_print_list"
                );
                let is_printf = matches!(
                    first.as_str(),
                    "fprintf"
                        | "printf"
                        | "eprintf"
                        | "sprintf"
                        | "bprintf"
                        | "ksprintf"
                        | "kbprintf"
                        | "ifprintf"
                        | "ibprintf"
                        | "ikfprintf"
                );
                for m in self.opens.iter().rev() {
                    if m.0.as_slice() == ["Format"] && is_format {
                        return format!("Format.{first}");
                    }
                    if m.0.as_slice() == ["Printf"] && is_printf {
                        return format!("Printf.{first}");
                    }
                }
                path.join(".")
            }
            _ => path.join("."),
        }
    }

    fn resolve_static_format(&self, expr: &FrontendExpr) -> Option<String> {
        match expr {
            FrontendExpr::StrLit(s) => Some(s.clone()),
            FrontendExpr::Var(sym) => self.const_strs.get(sym).cloned(),
            FrontendExpr::App { func, args, .. } if args.is_empty() => {
                self.const_strs.get(func).cloned()
            }
            _ => None,
        }
    }

    /// Whether `name` is already bound in the current module frame or active local opens.
    fn resolve_in_current_frame(&self, name: &str) -> bool {
        let is_value = |k: &NameKind| matches!(k, NameKind::Function { .. } | NameKind::Value);
        let foreign = |m: &ModulePath| self.env.lookup_public_kind(m, name, is_value).is_some();
        if let Some(base) = self.local_open_base
            && self.opens[base.min(self.opens.len())..]
                .iter()
                .rev()
                .any(foreign)
        {
            return true;
        }
        self.frames.last().is_some_and(|f| {
            f.find(name, |m| foreign(m).then(|| (String::new(), 0)))
                .is_some()
        })
    }

    fn captured_local_binding(&self, name: &str) -> Option<Binding> {
        let (outer_env, _) = self.local_module_env.as_ref()?;
        if self.resolve_in_current_frame(name) {
            return None;
        }
        outer_env.get(name).cloned()
    }

    fn sym_captures(&self, sym: &str) -> Vec<String> {
        self.sym_caps.get(sym).cloned().unwrap_or_default()
    }

    fn merged_local_module_env(
        &self,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> (BTreeMap<String, Binding>, BTreeSet<String>) {
        let Some((outer_env, outer_scope)) = &self.local_module_env else {
            return (env.clone(), scope.clone());
        };
        let mut merged_env = outer_env
            .iter()
            .filter(|(k, _)| !self.resolve_in_current_frame(k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<BTreeMap<_, _>>();
        for (k, v) in env {
            merged_env.insert(k.clone(), v.clone());
        }
        let mut merged_scope = outer_scope.clone();
        merged_scope.extend(scope.iter().cloned());
        (merged_env, merged_scope)
    }

    fn propagate_local_module_captures(
        &mut self,
        first_func: usize,
        outer_scope: &BTreeSet<String>,
    ) {
        if outer_scope.is_empty() || first_func >= self.funcs.len() {
            return;
        }
        let funcs = &mut self.funcs[first_func..];
        let mut by_name: BTreeMap<String, usize> = BTreeMap::new();
        for (i, f) in funcs.iter().enumerate() {
            by_name.insert(f.name.clone(), i);
        }
        let mut caps: Vec<BTreeSet<String>> = Vec::with_capacity(funcs.len());
        let mut edges: Vec<Vec<usize>> = Vec::with_capacity(funcs.len());
        for f in funcs.iter() {
            let bound: BTreeSet<String> = f.params.iter().cloned().collect();
            let mut fvs = BTreeSet::new();
            collect_free_vars(&f.body, &bound, &mut fvs);
            fvs.retain(|v| outer_scope.contains(v));
            caps.push(fvs);
            let mut refs = Vec::new();
            collect_refs(&f.body, &mut refs);
            edges.push(
                refs.iter()
                    .filter_map(|r| by_name.get(r).copied())
                    .collect(),
            );
        }
        loop {
            let mut changed = false;
            for i in 0..funcs.len() {
                for &j in &edges[i] {
                    if i != j {
                        let reached = caps[j].clone();
                        let before = caps[i].len();
                        caps[i].extend(reached);
                        changed |= caps[i].len() != before;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let mut added_caps: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (f, needed) in funcs.iter_mut().zip(caps) {
            let extra: Vec<String> = needed
                .into_iter()
                .filter(|v| !f.params.contains(v))
                .collect();
            if !extra.is_empty() {
                let mut new_params = extra.clone();
                new_params.append(&mut f.params);
                f.params = new_params;
                let mut new_types =
                    vec![mimoid::frontend_ir::FrontendValType::Unknown; extra.len()];
                new_types.append(&mut f.param_types);
                f.param_types = new_types;
                self.sym_caps.insert(f.name.clone(), extra.clone());
                added_caps.insert(f.name.clone(), extra);
            }
        }
        if added_caps.is_empty() {
            return;
        }
        self.eta_cache
            .retain(|sym, eta| !added_caps.contains_key(sym) && !added_caps.contains_key(eta));
        for f in funcs.iter_mut() {
            for_each_expr_mut(&mut f.body, &mut |e| match e {
                FrontendExpr::App { func, args, .. } => {
                    if let Some(extra) = added_caps.get(func) {
                        let mut new_args: Vec<FrontendExpr> = extra.iter().map(var).collect();
                        new_args.append(args);
                        *args = new_args;
                    }
                }
                FrontendExpr::Closure { func, captures } => {
                    if let Some(extra) = added_caps.get(func) {
                        let mut new_caps: Vec<FrontendExpr> = extra.iter().map(var).collect();
                        new_caps.append(captures);
                        *captures = new_caps;
                    }
                }
                _ => {}
            });
        }
    }

    /// Resolve a function or value reference that is not a local variable: the latest binding,
    /// `open` or `include` before it that has the name, in this module, then in the enclosing
    /// modules outward, then `Stdlib` (ADR 0285); a qualified path through its module (ADR
    /// 0052). Returns `(symbol, arity)`.
    fn resolve_value(&self, path: &[String]) -> Option<(String, usize)> {
        self.find_value(path).map(|(sym, arity, _)| (sym, arity))
    }

    /// [`LowerCtx::resolve_value`], with the module whose names have it. It is `None` for a
    /// definition of the file in the modules around the reference.
    fn find_value(&self, path: &[String]) -> Option<(String, usize, Option<ModulePath>)> {
        let home = RefCell::new(None);
        let (sym, arity) = self.find_value_noting(path, &home)?;
        Some((sym, arity, home.into_inner()))
    }

    fn find_value_noting(
        &self,
        path: &[String],
        home: &RefCell<Option<ModulePath>>,
    ) -> Option<(String, usize)> {
        let (name, qual) = path.split_last()?;
        let is_value = |k: &NameKind| matches!(k, NameKind::Function { .. } | NameKind::Value);
        let pair = |n: &ExportedName| (n.symbol.clone(), value_arity(&n.kind));
        let foreign = |m: &ModulePath| {
            let found = self.env.lookup_public_kind(m, name, is_value).map(pair)?;
            home.replace(Some(m.clone()));
            Some(found)
        };
        let local_opens = || {
            let base = self.local_open_base?;
            self.opens[base.min(self.opens.len())..]
                .iter()
                .rev()
                .find_map(foreign)
        };
        if qual.is_empty() {
            return local_opens()
                .or_else(|| self.frames.iter().rev().find_map(|f| f.find(name, foreign)));
        }
        match self.resolve_module_ref(qual)? {
            ModRef::Own => self
                .frames
                .last()
                .and_then(|f| f.find(name, foreign))
                .or_else(|| foreign(&self.module_path)),
            ModRef::Input(m) => foreign(&m),
        }
    }

    fn lower_top_let_bindings(&mut self, lbn: &CstNode) -> Result<(), String> {
        let is_rec = lbn.has_token("rec");
        let mut cyclic = Vec::new();
        let bodies = let_binding_bodies(lbn);
        let alone = bodies.len() == 1;
        for b in bodies {
            let Some(vi) = b.child_rule("ValIdent") else {
                self.lower_top_pattern(b)?;
                continue;
            };
            let sym = self.def_sym(&clean_val_ident(vi), vi.span.start.offset);
            let sb = b.child_rule("StrictBinding");
            if let Some(sb) = sb
                && count_strict_arity(sb) > 0
            {
                if let Some(body) = self.lazy_function(&clean_val_ident(vi)) {
                    self.funcs
                        .push(simple_fn(sym, true, vec!["x".to_owned()], body));
                    continue;
                }
                if !is_rec && self.note_format_forwarder(&clean_val_ident(vi), &sym, sb)? {
                    continue;
                }
                self.lower_top_function(b, sb, sym, is_rec, alone)?;
                continue;
            }
            let Some(se) = sb.unwrap_or(b).child_rule("SeqExpr") else {
                return Err(unsupported_declaration(b));
            };
            let (funcs, etas) = (self.funcs.len(), is_rec.then(|| self.eta_cache.clone()));
            let (env, scope) = (
                BTreeMap::new(),
                self.local_module_env
                    .as_ref()
                    .map_or_else(BTreeSet::new, |(_, s)| s.clone()),
            );
            self.want_type_of_binding(b);
            let res = self.lower_seq_expr(se, &env, &scope)?;
            let declared = self.read_labels(&env, |r| r.declared(b));
            let res = self.use_declared(se, &declared, res, &env, &scope)?;
            if let Some(etas) = etas
                && !self.in_local_module
                && !is_constant(&res.expr)
            {
                self.funcs.truncate(funcs);
                self.eta_cache = etas;
                cyclic.push((clean_val_ident(vi), sym, se));
                continue;
            }
            match &res.expr {
                FrontendExpr::StrLit(s) => {
                    self.const_strs.insert(sym.clone(), s.clone());
                }
                FrontendExpr::App { func, args, .. }
                    if func == "Stdlib__format_of_string" && args.len() == 1 =>
                {
                    if let FrontendExpr::StrLit(s) = &args[0] {
                        self.const_strs.insert(sym.clone(), s.clone());
                    }
                }
                _ => {}
            }
            if sb.is_some() {
                self.fn_ret_float.insert(sym.clone(), res.is_float);
            }
            self.push_value(sym, res.expr);
        }
        self.lower_cyclic_values(&cyclic)
    }

    /// The body of the function `name x` of the module `Lazy`. The source of the module reads and
    /// writes the headers of values, so these functions are made here (ADR 0298).
    fn lazy_function(&mut self, name: &str) -> Option<FrontendExpr> {
        if !stdlib::is_library_index(self.input_index) || self.module_path.0 != ["Lazy"] {
            return None;
        }
        let f = &mut self.fresh;
        Some(match name {
            "force_val" => lazy_value::force_keeping_errors(f, var("x")),
            "from_fun" => {
                let value = call_closure(var("x"), vec![unit()]);
                lazy_value::delay_keeping_errors(f, LAZY_CYCLE, value)
            }
            "from_val" => lazy_value::from_value(var("x")),
            "is_val" => lazy_value::is_known(f, var("x")),
            _ => return None,
        })
    }

    /// `let f x = e`, `let f = function ..` or `let f x = function ..`.
    fn lower_top_function(
        &mut self,
        b: &CstNode,
        sb: &CstNode,
        sym: String,
        is_rec: bool,
        alone: bool,
    ) -> Result<(), String> {
        let saved_mod_vars = self.local_mod_vars.clone();
        let saved_packages = self.local_packages.clone();
        let mut env = BTreeMap::new();
        let mut scope = self
            .local_module_env
            .as_ref()
            .map_or_else(BTreeSet::new, |(_, s)| s.clone());
        let (mut pnames, pat_params) = match sb.child_rule("FunParams") {
            Some(fp) => {
                let calls = labels::body_with_calls(
                    sb,
                    is_rec,
                    b.child_rule("ValIdent")
                        .filter(|_| alone)
                        .map(clean_val_ident),
                );
                self.bind_fun_params(fp, calls, &mut env, &mut scope)?
            }
            None => (Vec::new(), Vec::new()),
        };
        if let Some((mc, at)) = extract_function_match_cases(sb) {
            let arg_v = self.fresh.fresh("_farg");
            scope.insert(arg_v.clone());
            pnames.push(arg_v.clone());
            let body = self.wrap_param_patterns(&pat_params, &env, &scope, |s, e2, s2| {
                s.lower_match_cases(&arg_v, mc, at, e2, s2)
                    .map(TypedExpr::scalar)
            });
            self.local_mod_vars = saved_mod_vars;
            self.local_packages = saved_packages;
            self.funcs.push(simple_fn(sym, true, pnames, body?.expr));
            return Ok(());
        }
        let Some(se) = sb
            .child_rule("FunBody")
            .and_then(|fb| fb.child_rule("SeqExpr"))
        else {
            self.local_mod_vars = saved_mod_vars;
            self.local_packages = saved_packages;
            return Err(unsupported_declaration(b));
        };
        let declared = self.read_labels(&env, |r| r.declared(b));
        let res = self.wrap_param_patterns(&pat_params, &env, &scope, |s, e2, s2| {
            let res = s.lower_seq_expr(se, e2, s2)?;
            s.use_declared(se, &declared, res, e2, s2)
        });
        self.local_mod_vars = saved_mod_vars;
        self.local_packages = saved_packages;
        let res = res?;
        self.fn_ret_float.insert(sym.clone(), res.is_float);
        self.funcs.push(simple_fn(sym, true, pnames, res.expr));
        Ok(())
    }

    /// The values of a `let rec` that are not functions may contain one another: one CAF builds
    /// them all with a local `let rec`, and each name takes its value from it (ADR 0285).
    fn lower_cyclic_values(&mut self, values: &[(String, String, &CstNode)]) -> Result<(), String> {
        let mut env = BTreeMap::new();
        let mut vars = Vec::with_capacity(values.len());
        for (name, _, _) in values {
            let v = self.fresh.fresh(&format!("_{}", clean_sym(name)));
            env.insert(
                name.clone(),
                Binding::Val {
                    var: v.clone(),
                    is_float: false,
                },
            );
            vars.push(v);
        }
        let scope: BTreeSet<String> = vars.iter().cloned().collect();
        let mut group = RecValues::new(vars.iter().cloned());
        for ((_, _, se), v) in values.iter().zip(&vars) {
            let rhs = self.lower_seq_expr(se, &env, &scope)?;
            group.add(&mut self.fresh, v.clone(), rhs.expr);
        }
        let syms: Vec<String> = values.iter().map(|(_, sym, _)| sym.clone()).collect();
        let all = self.tuple_of(vars.iter().map(var).collect());
        if !syms.is_empty() {
            self.push_values_from(syms, group.around(all));
        }
        Ok(())
    }

    /// A top-level binding whose left side is a pattern (ADR 0285).
    fn lower_top_pattern(&mut self, b: &CstNode) -> Result<(), String> {
        let (Some(pat_n), Some(se)) = (
            b.child_rule("Pattern")
                .or_else(|| b.child_rule("SimplePattern")),
            b.child_rule("SeqExpr"),
        ) else {
            return Err(unsupported_declaration(b));
        };
        let text = pat_n.collect_text();
        let no_match = matches!(text.trim(), "()" | "_");
        if self.in_local_module {
            // The expression is left out, as before ADR 0285.
            return if no_match {
                Ok(())
            } else {
                Err(unsupported_declaration(b))
            };
        }
        let (env, scope) = (BTreeMap::new(), BTreeSet::new());
        self.want_type_of_binding(b);
        let rhs = self.lower_seq_expr(se, &env, &scope)?;
        if no_match {
            self.push_effect(rhs.expr);
            return Ok(());
        }
        let place = self.read_labels(&env, |r| r.pattern_type(pat_n));
        let rhs = self.use_value(se, &place, rhs, &env, &scope)?;
        let pat = self.lower_binding_pattern(pat_n)?;
        let names = pattern_names(pat_n);
        let found = self.tuple_of(names.iter().map(|(name, _)| var(name)).collect());
        let sv = self.fresh.fresh("_lp");
        let arm: PatArm<'_> = (
            pat,
            None,
            Box::new(|bound: &BTreeMap<String, String>, _: &_, _: &mut _| {
                let get = |e: &FrontendExpr| match e {
                    FrontendExpr::Var(name) => var(bound.get(name).unwrap_or(name)),
                    _ => e.clone(),
                };
                match &found {
                    FrontendExpr::MakeCon {
                        tag,
                        ctor_name,
                        fields,
                        ..
                    } => make_con(*tag, ctor_name.clone(), fields.iter().map(get).collect()),
                    e => get(e),
                }
            }),
        );
        let scope = BTreeSet::from([sv.clone()]);
        let fail = self.match_failure(pattern_start(pat_n));
        let empty = BTreeMap::new();
        let body = compile_pat_arms_or(&sv, vec![arm], fail, &empty, &scope, &mut self.fresh);
        let body = let_in(sv, rhs.expr, body);
        if names.is_empty() {
            self.push_effect(body);
        } else {
            let syms = names.iter().map(|(n, at)| self.def_sym(n, *at)).collect();
            self.push_values_from(syms, body);
        }
        Ok(())
    }

    /// The pattern on the left side of a `let`.
    fn lower_binding_pattern(&mut self, node: &CstNode) -> Result<Pat, String> {
        if node.kind == "Pattern" {
            self.lower_pattern(node)
        } else {
            self.lower_simple_pattern(node)
        }
    }

    /// `e` alone, or the tuple of several.
    fn tuple_of(&mut self, mut es: Vec<FrontendExpr>) -> FrontendExpr {
        match es.len() {
            0 => unit(),
            1 => es.remove(0),
            n => {
                let (tag, ctor) = self.tuple_ctor(n);
                make_con(tag, ctor, es)
            }
        }
    }

    fn tuple_ctor(&mut self, n: usize) -> (u32, String) {
        let (tag, name) = tuple_key(n);
        if n > 4 {
            self.ctors.register_fixed(name.clone(), tag, n);
        }
        (tag, name)
    }

    /// Define the values `syms`, which `e` computes together: `e` is the value of the only one,
    /// or the tuple of all. The names of a tuple are functions that take their value from it.
    fn push_values_from(&mut self, mut syms: Vec<String>, e: FrontendExpr) {
        if syms.len() == 1 {
            return self.push_value(syms.remove(0), e);
        }
        let all = self.fresh.fresh("values");
        self.push_caf(all.clone(), false, e);
        let (tag, ctor_name) = self.tuple_ctor(syms.len());
        let bindings: Vec<String> = syms.iter().map(|_| self.fresh.fresh("_v")).collect();
        for (sym, v) in syms.into_iter().zip(&bindings) {
            let alt = FrontendAlt {
                tag,
                ctor_name: ctor_name.clone(),
                bindings: bindings.clone(),
                body: var(v),
            };
            let get = case_expr(app(all.clone(), Vec::new()), vec![alt], None);
            self.funcs.push(simple_fn(sym, true, Vec::new(), get));
        }
    }

    fn lower_seq_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(first) = node.child_rule("Expr") else {
            return Ok(self.unknown_expr("expression", node));
        };
        // `e1; e2; ..` nests to the right in the CST; walk it without recursion.
        // Each item's temporary is named right after the item is lowered, as before.
        let mut heads: Vec<(String, FrontendExpr)> = Vec::new();
        let mut last = self.lower_expr(first, env, scope)?;
        let mut cur = node;
        while let Some(tail) = cur.child_rule("SeqExpr") {
            heads.push((self.fresh.fresh("_seq"), last.expr));
            let Some(expr_n) = tail.child_rule("Expr") else {
                last = TypedExpr::scalar(unit());
                break;
            };
            last = self.lower_expr(expr_n, env, scope)?;
            cur = tail;
        }
        Ok(TypedExpr {
            expr: self.sequence(heads, last.expr, scope),
            is_float: last.is_float,
        })
    }

    /// `let _ = e1 in let _ = e2 in .. last`. More than [`SEQ_CHAIN_MAX`] heads are cut into
    /// runs of at most that many, each lowered as a function of its own that the sequence
    /// calls, so that the expression depth stays within the mcore limit (ADR 0059) and the
    /// locals of one function within the Wasm limit, now that a call such as `print_int 1`
    /// is a call of the standard library (ADR 0064).
    fn sequence(
        &mut self,
        heads: Vec<(String, FrontendExpr)>,
        last: FrontendExpr,
        scope: &BTreeSet<String>,
    ) -> FrontendExpr {
        let chain = |heads: Vec<(String, FrontendExpr)>, last: FrontendExpr| {
            heads
                .into_iter()
                .rev()
                .fold(last, |body, (tmp, head)| let_in(tmp, head, body))
        };
        if heads.len() <= SEQ_CHAIN_MAX {
            return chain(heads, last);
        }
        let mut runs: Vec<(String, FrontendExpr)> = Vec::new();
        let mut rest = heads;
        while !rest.is_empty() {
            let tail = rest.split_off(rest.len().min(SEQ_CHAIN_MAX));
            let mut run = std::mem::replace(&mut rest, tail);
            let Some((name, run_last)) = run.pop() else {
                break;
            };
            let body = chain(run, run_last);
            let arg = self.fresh.fresh("_run");
            let clo = self.lift_closure(vec![arg], body, scope);
            runs.push((name, call_closure(clo, vec![unit()])));
        }
        self.sequence(runs, last, scope)
    }

    fn lower_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        // SimpleExpr <- rhs (array field assignment `a.(i) <- v`)
        if let Some(se) = node.child_rule("SimpleExpr")
            && let Some(rhs_e) = node.child_rule("Expr")
        {
            let place = se
                .child_rule("SimpleDot")
                .and_then(|sd| sd.child_rule("LabelLongident"))
                .map_or(LabelType::Unknown, |l| self.field_type(&label_path(l)));
            let rhs = self.lower_expr(rhs_e, env, scope)?;
            let rhs = self.use_value(rhs_e, &place, rhs, env, scope)?.expr;
            if let Some(sd) = se.child_rule("SimpleDot")
                && let Some(arr_sd) = sd.child_rule("SimpleDot")
                && let Some(idx_seq) = sd.child_rule("SeqExpr")
            {
                let arr = self.lower_simple_dot(arr_sd, env, scope)?.expr;
                if sd.child_rule("LC").is_some() {
                    let idxs = self.lower_bigarray_indices(idx_seq, env, scope)?;
                    return Ok(TypedExpr::scalar(self.lower_bigarray_access(
                        arr,
                        idxs,
                        Some(rhs),
                    )));
                }
                let idx = self.lower_seq_expr(idx_seq, env, scope)?.expr;
                // `a.(i) <- v` is `Array.set a i v`.
                if self.is_redefined("Array", "set", env) {
                    let path = ["Array".to_owned(), "set".to_owned()];
                    let args = [arr, idx, rhs].map(TypedExpr::scalar).to_vec();
                    return self.lower_ocaml_call(node, &path, &[], args, env, scope);
                }
                return Ok(TypedExpr::scalar(
                    self.checked_access("%array_safe_set", vec![arr, idx, rhs]),
                ));
            }
            if let Some(sd) = se.child_rule("SimpleDot")
                && let Some(base_sd) = sd.child_rule("SimpleDot")
                && let Some(ll) = sd.child_rule("LabelLongident")
            {
                let base = self.lower_simple_dot(base_sd, env, scope)?.expr;
                let label = label_path(ll);
                let (b, v) = (self.fresh.fresh("_ar"), self.fresh.fresh("_av"));
                let with_cell = self.with_field_cell(&label, var(&b), |cell| {
                    prim(PrimOp::RefSet, vec![cell, var(&v)])
                });
                if let Some(set) = with_cell {
                    return Ok(TypedExpr::scalar(let_in(b, base, let_in(v, rhs, set))));
                }
            }
            let (line, column, text) = gate::form_error("assignment", node);
            if stdlib::is_library_index(self.input_index) {
                return Err(format!("{line}:{column}: {text}"));
            }
            return Ok(self.unknown_expr("assignment", node));
        }
        // TupleExpr := Expr (ref assignment)
        if let Some(te) = node.child_rule("TupleExpr") {
            if let Some(rhs_e) = node.child_rule("Expr") {
                let lhs = self.lower_tuple_expr(te, env, scope)?;
                let rhs = self.lower_expr(rhs_e, env, scope)?;
                let rhs = self.use_value(rhs_e, &LabelType::Unknown, rhs, env, scope)?;
                if let Some(call) =
                    self.lower_redefined_operator(":=", node, &[&lhs, &rhs], env, scope)?
                {
                    return Ok(call);
                }
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::RefSet,
                    vec![lhs.expr, rhs.expr],
                )));
            }
            return self.lower_tuple_expr(te, env, scope);
        }
        Ok(self.unknown_expr("expression", node))
    }

    fn lower_tuple_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let elems = node.child_rules("TupleElem");
        if !elems.is_empty() {
            let mut exprs = Vec::with_capacity(elems.len());
            for el in elems {
                if let Some(oe) = el.child_rule("OrExpr") {
                    let e = self.lower_or_expr(oe, env, scope)?;
                    let e = self.use_value(oe, &LabelType::Unknown, e, env, scope)?;
                    exprs.push(e.expr);
                } else if let Some(se) = el.child_rule("SimpleExpr") {
                    exprs.push(self.lower_simple_expr(se, env, scope)?.expr);
                }
            }
            let (tag, cname) = self.tuple_ctor(exprs.len());
            return Ok(TypedExpr::scalar(make_con(tag, cname, exprs)));
        }
        if let Some(oe) = node.child_rule("OrExpr") {
            return self.lower_or_expr(oe, env, scope);
        }
        Ok(self.unknown_expr("expression", node))
    }

    fn lower_or_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let lhs = self.lower_and_expr(node.child_rule("AndExpr").unwrap(), env, scope)?;
        if let Some(rhs) = node.child_rule("OrExpr") {
            let r = self.lower_or_expr(rhs, env, scope)?;
            let op = if node.child_rule("BarBar").is_some() {
                "||"
            } else {
                "or"
            };
            if let Some(call) = self.lower_redefined_operator(op, node, &[&lhs, &r], env, scope)? {
                return Ok(call);
            }
            return Ok(TypedExpr::scalar(if_else(lhs.expr, bool_lit(true), r.expr)));
        }
        Ok(lhs)
    }

    fn lower_and_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let lhs = self.lower_cmp_expr(node.child_rule("CmpExpr").unwrap(), env, scope)?;
        if let Some(rhs) = node.child_rule("AndExpr") {
            let r = self.lower_and_expr(rhs, env, scope)?;
            let op = if node.child_rule("AmpAmp").is_some() {
                "&&"
            } else {
                "&"
            };
            if let Some(call) = self.lower_redefined_operator(op, node, &[&lhs, &r], env, scope)? {
                return Ok(call);
            }
            return Ok(TypedExpr::scalar(if_else(
                lhs.expr,
                r.expr,
                bool_lit(false),
            )));
        }
        Ok(lhs)
    }

    fn lower_cmp_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let rhs_n = node.child_rule("ConcatExpr").unwrap();
        let rhs = self.lower_concat_expr(rhs_n, env, scope)?;
        if let Some(lhs_n) = node.child_rule("CmpExpr") {
            let lhs = self.lower_cmp_expr(lhs_n, env, scope)?;
            let op_txt = node
                .child_rule("Op0")
                .map(|t| t.collect_text())
                .unwrap_or_else(|| "=".to_owned());
            let op_txt = op_txt.trim();
            let (mut lhs, rhs) = self.operands(op_txt, (lhs_n, lhs), (rhs_n, rhs), env, scope)?;
            if op_txt == "|>" && !self.is_redefined(stdlib::STDLIB, "(|>)", env) {
                let (x, call) =
                    self.apply_operand((rhs_n, &rhs), (lhs_n, lhs), true, env, scope)?;
                if let Some(call) = call {
                    return Ok(call);
                }
                lhs = x;
            }
            if let Some(call) =
                self.lower_redefined_operator(op_txt, node, &[&lhs, &rhs], env, scope)?
            {
                return Ok(call);
            }
            if !matches!(op_txt, "=" | "==" | "<>" | "!=" | "<" | "<=" | ">" | ">=")
                && let Some(op) = node.child_rule("Op0")
            {
                return self.lower_operator_call(op, lhs, rhs, env, scope);
            }
            let float_op = match op_txt {
                "=" | "==" => PrimOp::FEq,
                "<>" | "!=" => PrimOp::FNe,
                "<" => PrimOp::FLt,
                "<=" => PrimOp::FLe,
                ">" => PrimOp::FGt,
                _ => PrimOp::FGe,
            };
            return Ok(TypedExpr::scalar(match op_txt {
                _ if lhs.is_float || rhs.is_float => prim(float_op, vec![lhs.expr, rhs.expr]),
                "==" => compare::same(lhs.expr, rhs.expr),
                "!=" => compare::not_same(lhs.expr, rhs.expr),
                _ => compare::operator(&mut self.fresh, op_txt, lhs.expr, rhs.expr),
            }));
        }
        Ok(rhs)
    }

    fn lower_concat_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let lhs_n = node.child_rule("ConsExpr").unwrap();
        let lhs = self.lower_cons_expr(lhs_n, env, scope)?;
        if let Some(rhs) = node.child_rule("ConcatExpr") {
            let r = self.lower_concat_expr(rhs, env, scope)?;
            let op = node
                .child_rule("Op1")
                .map(|t| t.collect_text())
                .unwrap_or_else(|| "^".to_owned());
            let (lhs, mut r) = self.operands(op.trim(), (lhs_n, lhs), (rhs, r), env, scope)?;
            if op.trim() == "@@" && !self.is_redefined(stdlib::STDLIB, "(@@)", env) {
                let (x, call) = self.apply_operand((lhs_n, &lhs), (rhs, r), false, env, scope)?;
                if let Some(call) = call {
                    return Ok(call);
                }
                r = x;
            }
            if let Some(call) =
                self.lower_redefined_operator(op.trim(), node, &[&lhs, &r], env, scope)?
            {
                return Ok(call);
            }
            if op.trim() == "^" {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::Append,
                    vec![lhs.expr, r.expr],
                )));
            }
            if let Some(op) = node.child_rule("Op1") {
                return self.lower_operator_call(op, lhs, r, env, scope);
            }
            return Ok(TypedExpr::scalar(lhs.expr));
        }
        Ok(lhs)
    }

    fn lower_cons_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let head_n = node.child_rule("AddExpr").unwrap();
        let head = self.lower_add_expr(head_n, env, scope)?;
        if let Some(tail) = node.child_rule("ConsExpr") {
            let head = self.use_value(head_n, &LabelType::Unknown, head, env, scope)?;
            let t = self.lower_cons_expr(tail, env, scope)?;
            return Ok(TypedExpr::scalar(make_con(
                TAG_CONS,
                "_Cons",
                vec![head.expr, t.expr],
            )));
        }
        Ok(head)
    }

    fn lower_add_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let rhs_n = node.child_rule("MulExpr").unwrap();
        let rhs = self.lower_mul_expr(rhs_n, env, scope)?;
        if let Some(lhs_n) = node.child_rule("AddExpr") {
            let lhs = self.lower_add_expr(lhs_n, env, scope)?;
            let op = node
                .child_rule("Op2")
                .map(|t| t.collect_text())
                .unwrap_or_else(|| "+".to_owned());
            let (lhs, rhs) = self.operands(op.trim(), (lhs_n, lhs), (rhs_n, rhs), env, scope)?;
            if let Some(call) =
                self.lower_redefined_operator(op.trim(), node, &[&lhs, &rhs], env, scope)?
            {
                return Ok(call);
            }
            return Ok(match op.trim() {
                "+." => TypedExpr::float(prim(PrimOp::FAdd, vec![lhs.expr, rhs.expr])),
                "-." => TypedExpr::float(prim(PrimOp::FSub, vec![lhs.expr, rhs.expr])),
                "+" => self.int_operation(PrimOp::Add, lhs, rhs),
                "-" => self.int_operation(PrimOp::Sub, lhs, rhs),
                _ => match node.child_rule("Op2") {
                    Some(op) => self.lower_operator_call(op, lhs, rhs, env, scope)?,
                    None => lhs,
                },
            });
        }
        Ok(rhs)
    }

    fn lower_mul_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let rhs_n = node.child_rule("PowExpr").unwrap();
        let rhs = self.lower_pow_expr(rhs_n, env, scope)?;
        if let Some(lhs_n) = node.child_rule("MulExpr") {
            let lhs = self.lower_mul_expr(lhs_n, env, scope)?;
            let op = node
                .child_rule("Op3")
                .map(|t| t.collect_text())
                .unwrap_or_else(|| "*".to_owned());
            let (lhs, rhs) = self.operands(op.trim(), (lhs_n, lhs), (rhs_n, rhs), env, scope)?;
            if let Some(call) =
                self.lower_redefined_operator(op.trim(), node, &[&lhs, &rhs], env, scope)?
            {
                return Ok(call);
            }
            return Ok(match op.trim() {
                "*." => TypedExpr::float(prim(PrimOp::FMul, vec![lhs.expr, rhs.expr])),
                "/." => TypedExpr::float(prim(PrimOp::FDiv, vec![lhs.expr, rhs.expr])),
                "*" => self.int_operation(PrimOp::Mul, lhs, rhs),
                "/" => self.int_operation(PrimOp::Div, lhs, rhs),
                "mod" => self.int_operation(PrimOp::Mod, lhs, rhs),
                "land" => TypedExpr::scalar(prim(PrimOp::BitAnd, vec![lhs.expr, rhs.expr])),
                "lor" => TypedExpr::scalar(prim(PrimOp::BitOr, vec![lhs.expr, rhs.expr])),
                "lxor" => TypedExpr::scalar(prim(PrimOp::BitXor, vec![lhs.expr, rhs.expr])),
                _ => match node.child_rule("Op3") {
                    Some(op) => self.lower_operator_call(op, lhs, rhs, env, scope)?,
                    None => lhs,
                },
            });
        }
        Ok(rhs)
    }

    fn int_operation(&mut self, op: PrimOp, lhs: TypedExpr, rhs: TypedExpr) -> TypedExpr {
        TypedExpr::scalar(numbers::operation(&mut self.fresh, op, lhs.expr, rhs.expr))
    }

    fn lower_pow_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let lhs_n = node.child_rule("UnaryExpr").unwrap();
        let lhs = self.lower_unary_expr(lhs_n, env, scope)?;
        if let (Some(rhs_n), Some(op_n)) = (node.child_rule("PowExpr"), node.child_rule("Op4")) {
            let rhs = self.lower_pow_expr(rhs_n, env, scope)?;
            let op = op_n.collect_text();
            let op = op.trim();
            let (lhs, rhs) = self.operands(op, (lhs_n, lhs), (rhs_n, rhs), env, scope)?;
            if let Some(call) =
                self.lower_redefined_operator(op, node, &[&lhs, &rhs], env, scope)?
            {
                return Ok(call);
            }
            if op == "lsl" {
                return Ok(self.int_operation(PrimOp::Shl, lhs, rhs));
            }
            if op == "lsr" {
                return Ok(self.int_operation(PrimOp::LShr, lhs, rhs));
            }
            if op == "asr" {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::AShr,
                    vec![lhs.expr, rhs.expr],
                )));
            }
            return self.lower_operator_call(op_n, lhs, rhs, env, scope);
        }
        Ok(lhs)
    }

    /// `a op b` for an operator without a primitive of its own (`|>`, `@@`, `@`, `**`, a
    /// user-defined operator): a call of the function `( op )` (ADR 0064).
    fn lower_operator_call(
        &mut self,
        op: &CstNode,
        lhs: TypedExpr,
        rhs: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let name = format!("({})", op.collect_text().trim());
        self.lower_ocaml_call(op, &[name], &[], vec![lhs, rhs], env, scope)
    }

    /// Whether the name `name` means something else than the value of the module `library` of
    /// the standard library: `let ( + ) a b = ..`, a parameter, an `open`.
    fn is_redefined(&self, library: &str, name: &str, env: &BTreeMap<String, Binding>) -> bool {
        let is_value = |k: &NameKind| matches!(k, NameKind::Function { .. } | NameKind::Value);
        let path = if library == stdlib::STDLIB {
            if env.contains_key(name) || self.captured_local_binding(name).is_some() {
                return true;
            }
            vec![name.to_owned()]
        } else {
            vec![library.to_owned(), name.to_owned()]
        };
        let library = ModulePath(vec![library.to_owned()]);
        self.resolve_value(&path).is_some_and(|(sym, _)| {
            self.env
                .lookup_public_kind(&library, name, is_value)
                .is_none_or(|n| n.symbol != sym)
        })
    }

    /// The call of the operator `op` when the program defines it again; a primitive computes
    /// the operator of the standard library.
    fn lower_redefined_operator(
        &mut self,
        op: &str,
        node: &CstNode,
        args: &[&TypedExpr],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Option<TypedExpr>, String> {
        let name = format!("({op})");
        if !self.is_redefined(stdlib::STDLIB, &name, env) {
            return Ok(None);
        }
        let args = args.iter().map(|a| (*a).clone()).collect();
        self.lower_ocaml_call(node, &[name], &[], args, env, scope)
            .map(Some)
    }

    fn lower_unary_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(inner) = node.child_rule("UnaryExpr") {
            let v = self.lower_unary_expr(inner, env, scope)?;
            // `-1` is a constant, and `-x` is `( ~- ) x`.
            let op = [
                ("MinusDot", "~-."),
                ("Minus", "~-"),
                ("PlusDot", "~+."),
                ("Plus", "~+"),
            ]
            .into_iter()
            .find(|(token, _)| node.child_rule(token).is_some());
            let is_constant = inner
                .find_first("Constant")
                .is_some_and(|c| c.collect_text().trim() == inner.collect_text().trim());
            if let Some((_, op)) = op.filter(|_| !is_constant)
                && let Some(call) = self.lower_redefined_operator(op, node, &[&v], env, scope)?
            {
                return Ok(call);
            }
            if node.child_rule("MinusDot").is_some() {
                return Ok(TypedExpr::float(prim(PrimOp::FNeg, vec![v.expr])));
            }
            if node.child_rule("Minus").is_some() {
                if v.is_float {
                    return Ok(TypedExpr::float(prim(PrimOp::FNeg, vec![v.expr])));
                }
                // The sign is part of the literal, also around parentheses.
                if let FrontendExpr::IntLit(_) = v.expr
                    && let Some(t) = find_first_token_kind(inner, "IntLit")
                {
                    return Ok(TypedExpr::scalar(int(int_literal(t, true)?)));
                }
                return Ok(TypedExpr::scalar(numbers::negate(v.expr)));
            }
            return Ok(v);
        }
        if let Some(ae) = node.child_rule("AppExpr") {
            return self.lower_app_expr(ae, env, scope);
        }
        Ok(self.unknown_expr("expression", node))
    }

    fn lower_app_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(inner) = node.child_rule("AppExpr") {
            return self.lower_app_expr(inner, env, scope);
        }
        if let Some(ac) = node.child_rule("AppCore") {
            return self.lower_app_core(ac, env, scope);
        }
        Ok(self.unknown_expr("expression", node))
    }

    /// Whether `path` is a function that raises its first argument.
    fn is_raise(&self, path: &[String], env: &BTreeMap<String, Binding>) -> bool {
        let name = path.last().map_or("", String::as_str);
        if !matches!(name, "raise" | "raise_notrace" | "raise_with_backtrace")
            || env.contains_key(&path[0])
        {
            return false;
        }
        self.resolve_value(path).is_none_or(|(sym, _)| {
            [
                "Stdlib__raise",
                "Stdlib__raise_notrace",
                "Printexc__raise_with_backtrace",
            ]
            .contains(&sym.as_str())
        })
    }

    fn lower_app_core(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(oe) = node.child_rule("OpenExpr") {
            return self.lower_open_expr(oe, env, scope);
        }
        if let Some(label) = node.child_rule("Tag")
            && let Some(arg) = node.child_rule("SimpleExpr")
        {
            let value = self.lower_simple_expr(arg, env, scope)?;
            let value = self.use_value(arg, &LabelType::Unknown, value, env, scope)?;
            let (name, tag) = self.variant_constructor(label, 1);
            return Ok(TypedExpr::scalar(make_con(tag, name, vec![value.expr])));
        }
        if let Some(cl) = node.child_rule("ConstrLongident")
            && let Some(arg_se) = node.child_rule("SimpleExpr")
        {
            let arg = self.lower_simple_expr(arg_se, env, scope)?;
            let arg = self.use_value(arg_se, &LabelType::Unknown, arg, env, scope)?;
            let (cname, tag, arity) = self.ctor_to_make(cl, Some(arg_se))?;
            let fields = match &arg.expr {
                FrontendExpr::MakeCon { fields, .. } if arity > 1 && fields.len() == arity => {
                    fields.clone()
                }
                _ => vec![arg.expr],
            };
            return Ok(TypedExpr::scalar(make_con(tag, cname, fields)));
        }
        let las = node.child_rules("LabeledArg");
        if las.is_empty() {
            let text = node.collect_text();
            if node.has_token("lazy")
                && let Some(se) = node.child_rule("SimpleExpr")
            {
                let e = self.lower_simple_expr(se, env, scope)?;
                let e = self.use_value(se, &LabelType::Unknown, e, env, scope)?.expr;
                return Ok(TypedExpr::scalar(if is_constant(&e) || is_ready(se) {
                    lazy_value::from_value(e)
                } else {
                    lazy_value::delay_keeping_errors(&mut self.fresh, LAZY_CYCLE, e)
                }));
            }
            if node.child_rule("ExtAttrs").is_some()
                && text.trim_start().starts_with("assert")
                && let Some(se) = node.child_rule("SimpleExpr")
            {
                let cond = self.lower_simple_expr(se, env, scope)?.expr;
                let fail = self.raise_at("Assert_failure", node.span.start);
                return Ok(TypedExpr::scalar(if_else(cond, unit(), fail)));
            }
            if let Some(se) = node.child_rule("SimpleExpr") {
                return self.lower_simple_expr(se, env, scope);
            }
            return Ok(self.unknown_expr("expression", node));
        }
        let fn_se = node.child_rule("SimpleExpr").unwrap();
        let written: Vec<(ParamLabel, Cow<'_, CstNode>)> =
            las.iter().map(|la| labels::argument(la)).collect();
        let arg_labels: Vec<ParamLabel> = written.iter().map(|(l, _)| l.clone()).collect();
        let arg_nodes: Vec<&CstNode> = written.iter().map(|(_, e)| e.as_ref()).collect();
        let starts: Vec<Pos> = las.iter().map(|la| la.span.start).collect();
        let fn_ty = self.read_labels(env, |r| r.expr(fn_se));
        let plan = self.plan_call(fn_se, &fn_ty, &arg_labels, &starts)?;
        let path = simple_expr_path(fn_se);
        // `lower_builtin_call` reads the record of the handlers of an effect from its source,
        // and reports its forms.
        let handlers = path.as_ref().is_some_and(|path| {
            arg_nodes.len() == 3
                && matches!(
                    path.last().map(String::as_str),
                    Some("try_with" | "match_with")
                )
                && !env.contains_key(&path[0])
                && self.resolve_value(path).is_none()
        });
        if let (Some(path), Some(first)) = (&path, arg_nodes.first())
            && self.is_raise(path, env)
        {
            self.want_exception(first);
        }
        let param_pkgs = self.callee_param_packages(fn_se, env);
        let mut args = Vec::with_capacity(arg_nodes.len());
        for (i, an) in arg_nodes.iter().enumerate() {
            let forms = (handlers && i == 2).then(|| self.forms.borrow().clone());
            let expected_pkg = param_pkgs.as_ref().and_then(|pkgs| {
                plan.fills
                    .iter()
                    .position(
                        |f| matches!(f, labels::Fill::Arg(j) | labels::Fill::Some(j) if *j == i),
                    )
                    .and_then(|param_idx| pkgs.get(param_idx)?.as_deref())
            });
            let arg = if let (Some(slots), Some((sa, module))) =
                (expected_pkg, packages::unwrap_unannotated_pack(an))
            {
                self.lower_pack_with_slots(sa, module, Some(slots))?
            } else {
                self.lower_simple_expr(an, env, scope)?
            };
            args.push(self.use_value(an, &plan.args[i], arg, env, scope)?);
            if let Some(forms) = forms {
                self.forms.replace(forms);
            }
        }

        if let Some(path) = path {
            return self.call_with_plan(&plan, args, scope, |s, args| {
                s.lower_ocaml_call(fn_se, &path, &arg_nodes, args, env, scope)
            });
        }

        let callee = self.lower_simple_expr(fn_se, env, scope)?;
        let call = |callee: FrontendExpr, args: Vec<TypedExpr>| {
            let args = args.into_iter().map(|a| a.expr).collect();
            Ok(TypedExpr::scalar(call_closure(callee, args)))
        };
        if plan.is_in_order() {
            return self.call_with_plan(&plan, args, scope, |_, args| call(callee.expr, args));
        }
        let fv = self.fresh.fresh("_lf");
        let mut inside = scope.clone();
        inside.insert(fv.clone());
        let f = var(&fv);
        let result = self.call_with_plan(&plan, args, &inside, |_, args| call(f, args))?;
        Ok(TypedExpr::scalar(let_in(fv, callee.expr, result.expr)))
    }

    /// A call `f a b`: local binding, then `resolve_value`, then builtins (ADR 0052).
    fn lower_ocaml_call(
        &mut self,
        fn_node: &CstNode,
        path: &[String],
        arg_nodes: &[&CstNode],
        args: Vec<TypedExpr>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if path.len() == 1 {
            let raw = &path[0];
            if let Some(binding) = env
                .get(raw)
                .cloned()
                .or_else(|| self.captured_local_binding(raw))
            {
                match binding {
                    Binding::LocalFn {
                        sym,
                        caps,
                        arity,
                        ret_float,
                    } => {
                        let mut arg_exprs: Vec<FrontendExpr> =
                            args.into_iter().map(|a| a.expr).collect();
                        if arg_exprs.len() < arity {
                            let rem = arity - arg_exprs.len();
                            return Ok(TypedExpr::scalar(
                                self.partial_app_closure(&sym, arg_exprs, caps, rem),
                            ));
                        }
                        if arg_exprs.len() > arity {
                            let rest = arg_exprs.split_off(arity);
                            let mut full_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
                            full_args.extend(arg_exprs);
                            return Ok(TypedExpr::scalar(call_closure(app(sym, full_args), rest)));
                        }
                        let mut full_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
                        full_args.extend(arg_exprs);
                        return Ok(TypedExpr {
                            expr: app(sym, full_args),
                            is_float: ret_float,
                        });
                    }
                    Binding::Val { var: v, .. } => {
                        return Ok(TypedExpr::scalar(call_closure(
                            var(&v),
                            args.into_iter().map(|a| a.expr).collect(),
                        )));
                    }
                }
            }
        }

        if self.is_package_path(path) {
            let callee = self
                .package_value(path)
                .ok_or_else(|| unresolved_name(fn_node))?;
            return Ok(TypedExpr::scalar(call_closure(
                callee,
                args.into_iter().map(|arg| arg.expr).collect(),
            )));
        }
        let joined = self.builtin_path(path);
        if let Some((sym, arity)) = self.resolve_value(path) {
            if self.format_forwarders.contains_key(&sym) {
                return self.lower_format_forwarder_call(&sym, args);
            }
            let ret_f = self.check_extern(&sym, fn_node)?;
            let caps = self.sym_captures(&sym);
            let mut arg_exprs: Vec<FrontendExpr> = args.into_iter().map(|a| a.expr).collect();
            if arg_exprs.len() < arity {
                let rem = arity - arg_exprs.len();
                return Ok(TypedExpr::scalar(
                    self.partial_app_closure(&sym, arg_exprs, caps, rem),
                ));
            }
            if arg_exprs.len() > arity {
                let rest = arg_exprs.split_off(arity);
                let mut full_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
                full_args.extend(arg_exprs);
                return Ok(TypedExpr::scalar(call_closure(app(sym, full_args), rest)));
            }
            let mut full_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
            full_args.extend(arg_exprs);
            return Ok(TypedExpr {
                expr: app(sym, full_args),
                is_float: ret_f,
            });
        }

        if joined == "Scanf.sscanf" && self.resolve_module_ref(&path[..path.len() - 1]).is_none() {
            let at = arg_nodes
                .get(1)
                .map_or(fn_node.span.start, |node| node.span.start);
            return self.lower_static_scan(&args, at);
        }
        if let Some(res) = self.lower_builtin_call(&joined, arg_nodes, &args, env, scope)? {
            return Ok(res);
        }
        Err(unresolved_name(fn_node))
    }

    /// A call of a function of `Printf` or `Format` (ADR 0256), whose format is the argument
    /// `at`. The values are computed once, as they are written. If there are fewer than the
    /// format takes, the result is a function of the others; if there are more, they go to the
    /// result.
    fn lower_format_call(
        &mut self,
        joined: &str,
        arg_nodes: &[&CstNode],
        args: &[TypedExpr],
        at: usize,
    ) -> Result<TypedExpr, String> {
        let start = arg_nodes[at].span.start;
        let format = self
            .resolve_static_format(&args[at].expr)
            .ok_or_else(|| format_forwarders::dynamic_format(start, joined))?;
        self.lower_known_format(joined, args, at, start, &format)
    }

    fn lower_known_format(
        &mut self,
        joined: &str,
        args: &[TypedExpr],
        at: usize,
        start: Pos,
        format: &str,
    ) -> Result<TypedExpr, String> {
        let parts = printf::parse(format, joined.starts_with("Format."))
            .ok_or_else(|| format!("{}:{}: invalid format `{format}`", start.line, start.column))?;
        // `asprintf` passes a formatter that writes to a string, which `Format` does not have.
        let no_formatter = matches!(joined, "Format.asprintf" | "Format.kasprintf");
        let stops = parts.iter().find_map(|p| match p {
            FormatPart::Unsupported(text) => Some(text.as_str()),
            FormatPart::Conv(c) if no_formatter => match c.kind {
                ConversionKind::Custom => Some("%a"),
                ConversionKind::Continuation => Some("%t"),
                _ => None,
            },
            _ => None,
        });

        let mut lets: Vec<(String, FrontendExpr)> = Vec::new();
        for arg in args[..at].iter().chain(&args[at + 1..]) {
            lets.push((self.fresh.fresh("_fa"), arg.expr.clone()));
        }
        let mut names: Vec<String> = lets.iter().map(|(name, _)| name.clone()).collect();
        let result = if let Some(text) = stops {
            unsupported(
                &mut self.fresh,
                &format!("unsupported format `{text}` in `{joined}`"),
            )
        } else {
            let scope: BTreeSet<String> = names.iter().cloned().collect();
            let mut values = names.split_off(at);
            let arity = parts.iter().map(|p| match p {
                FormatPart::Conv(c) => c.arity(),
                _ => 0,
            });
            let arity: usize = arity.sum();
            let rest = values.split_off(arity.min(values.len()));
            let params: Vec<String> = (values.len()..arity)
                .map(|_| self.fresh.fresh("_fp"))
                .collect();
            values.extend(params.iter().cloned());
            let body = self.format_body(joined, &parts, &names, &values);
            let full = if params.is_empty() {
                body
            } else {
                self.lift_closure(params, body, &scope)
            };
            if rest.is_empty() {
                full
            } else {
                call_closure(full, rest.iter().map(var).collect())
            }
        };
        let expr = lets
            .into_iter()
            .rev()
            .fold(result, |body, (name, value)| let_in(name, value, body));
        Ok(TypedExpr::scalar(expr))
    }

    /// What `joined` does once it has all the `values`. `before` are the arguments before the
    /// format.
    fn format_body(
        &mut self,
        joined: &str,
        parts: &[FormatPart],
        before: &[String],
        values: &[String],
    ) -> FrontendExpr {
        match joined {
            "Printf.ifprintf" | "Printf.ibprintf" => return unit(),
            "Printf.ikfprintf" => return call_closure(var(&before[0]), vec![var(&before[1])]),
            _ => {}
        }
        let to_string = joined.ends_with("sprintf") || joined == "Format.kasprintf";
        let out = if to_string {
            unit()
        } else if joined == "Format.kfprintf" && before.len() >= 2 {
            var(&before[1])
        } else if let Some(out) = before.first() {
            var(out)
        } else {
            let (module, name) = match joined {
                "Printf.printf" => ("Stdlib", "stdout"),
                "Printf.eprintf" => ("Stdlib", "stderr"),
                "Format.printf" => ("Format", "std_formatter"),
                _ => ("Format", "err_formatter"),
            };
            self.resolve_value(&[module.to_owned(), name.to_owned()])
                .map_or_else(unit, |(sym, _)| app(sym, Vec::new()))
        };
        let mut values = values.iter().map(var);
        let mut next = || values.next().unwrap_or_else(unit);
        let mut steps: Vec<(String, FrontendExpr)> = Vec::new();
        let mut text: Vec<FrontendExpr> = Vec::new();
        for part in parts {
            let conv = match part {
                FormatPart::Lit(s) => {
                    text.push(str_lit(s));
                    continue;
                }
                FormatPart::Newline => {
                    text.push(str_lit("\n"));
                    continue;
                }
                FormatPart::Unsupported(_) => continue,
                FormatPart::Conv(conv) => conv,
            };
            let call = match conv.kind {
                ConversionKind::Custom => {
                    let f = next();
                    call_closure(f, vec![out.clone(), next()])
                }
                ConversionKind::Continuation => call_closure(next(), vec![out.clone()]),
                _ => {
                    text.push(converted(conv, &mut next));
                    continue;
                }
            };
            if !to_string && !text.is_empty() {
                let write = self.write_format(joined, &out, concat(std::mem::take(&mut text)));
                steps.push((self.fresh.fresh("_fw"), write));
            }
            let name = self.fresh.fresh("_fc");
            if to_string {
                text.push(var(&name));
            }
            steps.push((name, call));
        }
        let last = if to_string {
            let s = concat(text);
            match before.first() {
                Some(k) => call_closure(var(k), vec![s]),
                None => s,
            }
        } else if joined == "Format.kfprintf" {
            let cont = call_closure(var(&before[0]), vec![out.clone()]);
            if text.is_empty() {
                cont
            } else {
                let write = self.write_format(joined, &out, concat(text));
                let_in(self.fresh.fresh("_fw"), write, cont)
            }
        } else if text.is_empty() {
            unit()
        } else {
            self.write_format(joined, &out, concat(text))
        };
        steps
            .into_iter()
            .rev()
            .fold(last, |body, (name, step)| let_in(name, step, body))
    }

    /// Write `s`, a part of the output of the function `joined`, to `out`.
    fn write_format(&mut self, joined: &str, out: &FrontendExpr, s: FrontendExpr) -> FrontendExpr {
        let (module, name, arity) = match joined {
            "Format.printf" => ("Stdlib", "print_string", 1),
            "Printf.eprintf" | "Format.eprintf" => ("Stdlib", "prerr_string", 1),
            "Format.fprintf" | "Format.kfprintf" => ("Format", "pp_print_string", 2),
            "Printf.fprintf" => ("Stdlib", "output_string", 2),
            "Printf.bprintf" => ("Buffer", "add_string", 2),
            _ => ("", "", 0),
        };
        if arity > 0
            && let Some((sym, n)) = self.resolve_value(&[module.to_owned(), name.to_owned()])
            && n == arity
        {
            let args = if arity == 1 {
                vec![s]
            } else {
                vec![out.clone(), s]
            };
            return app(sym, args);
        }
        let_in(self.fresh.fresh("_pf"), rt_putstr(s), unit())
    }

    /// Calls of builtin functions that the lowering matches by name (ADR 0052 step 5).
    /// The primitive `prim`, which checks its length, with each argument evaluated once.
    fn lower_checked_new(&mut self, prim: &str, args: &[TypedExpr]) -> TypedExpr {
        let build = externs::lookup(prim).expect("allocation primitive");
        let names: Vec<String> = args.iter().map(|_| self.fresh.fresh("_new")).collect();
        let vars: Vec<FrontendExpr> = names.iter().map(var).collect();
        let body = build(&mut self.fresh, &vars);
        let expr = names
            .into_iter()
            .zip(args)
            .rev()
            .fold(body, |body, (name, arg)| {
                let_in(name, arg.expr.clone(), body)
            });
        TypedExpr::scalar(expr)
    }

    fn lower_builtin_call(
        &mut self,
        joined: &str,
        arg_nodes: &[&CstNode],
        args: &[TypedExpr],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Option<TypedExpr>, String> {
        match joined {
            "ref" if args.len() == 1 => {
                return Ok(Some(TypedExpr::scalar(prim(
                    PrimOp::RefNew,
                    vec![args[0].expr.clone()],
                ))));
            }
            "not" if args.len() == 1 => {
                return Ok(Some(TypedExpr::scalar(if_else(
                    args[0].expr.clone(),
                    bool_lit(false),
                    bool_lit(true),
                ))));
            }
            "int_of_float" if args.len() == 1 => {
                let whole = prim(PrimOp::FloatToInt, vec![args[0].expr.clone()]);
                return Ok(Some(TypedExpr::scalar(numbers::wrap_int(whole))));
            }
            "float_of_int" if args.len() == 1 => {
                return Ok(Some(TypedExpr::float(prim(
                    PrimOp::IntToFloat,
                    vec![args[0].expr.clone()],
                ))));
            }
            "Char.chr" | "Char.code" if args.len() == 1 => {
                return Ok(Some(TypedExpr::scalar(args[0].expr.clone())));
            }
            "Array.make" if args.len() == 2 => {
                return Ok(Some(self.lower_checked_new("caml_array_make", args)));
            }
            "Bytes.make" if args.len() == 2 => {
                return Ok(Some(
                    self.lower_checked_new("caml_create_bytes", &args[..1]),
                ));
            }
            "Bytes.get" if args.len() == 2 => {
                return Ok(Some(TypedExpr::scalar(prim(
                    PrimOp::BytesGet,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                ))));
            }
            "Bytes.set" if args.len() == 3 => {
                return Ok(Some(TypedExpr::scalar(prim(
                    PrimOp::BytesSet,
                    vec![
                        args[0].expr.clone(),
                        args[1].expr.clone(),
                        args[2].expr.clone(),
                    ],
                ))));
            }
            "print_int" if args.len() == 1 => {
                let pv = self.fresh.fresh("_pi");
                return Ok(Some(TypedExpr::scalar(let_in(
                    pv,
                    rt_putstr(prim(PrimOp::IntToStr, vec![args[0].expr.clone()])),
                    unit(),
                ))));
            }
            "print_string" if args.len() == 1 => {
                let pv = self.fresh.fresh("_ps");
                return Ok(Some(TypedExpr::scalar(let_in(
                    pv,
                    rt_putstr(args[0].expr.clone()),
                    unit(),
                ))));
            }
            "print_endline" if args.len() == 1 => {
                let pv = self.fresh.fresh("_pe");
                return Ok(Some(TypedExpr::scalar(let_in(
                    pv,
                    mimoid_lang_common::ir::rt_println(args[0].expr.clone(), &mut self.fresh),
                    unit(),
                ))));
            }
            "string_of_int" if args.len() == 1 => {
                return Ok(Some(TypedExpr::scalar(prim(
                    PrimOp::IntToStr,
                    vec![args[0].expr.clone()],
                ))));
            }
            "print_char" if args.len() == 1 => {
                // A char is one byte: write it as a one-byte string (ADR 0059).
                let buf = self.fresh.fresh("_pcb");
                let set = prim(
                    PrimOp::BytesSet,
                    vec![var(&buf), int(0), args[0].expr.clone()],
                );
                let body = let_in(
                    self.fresh.fresh("_pcs"),
                    set,
                    let_in(self.fresh.fresh("_pc"), rt_putstr(var(&buf)), unit()),
                );
                return Ok(Some(TypedExpr::scalar(let_in(
                    buf,
                    prim(PrimOp::BytesNew, vec![int(1)]),
                    body,
                ))));
            }
            "print_newline" => {
                let pv = self.fresh.fresh("_pnl");
                return Ok(Some(TypedExpr::scalar(let_in(
                    pv,
                    rt_putstr(str_lit("\n")),
                    unit(),
                ))));
            }
            "format_of_string" | "Stdlib.format_of_string" if args.len() == 1 => {
                return Ok(Some(args[0].clone()));
            }
            "Printf.printf" | "Printf.eprintf" | "Printf.sprintf" | "Format.printf"
            | "Format.eprintf" | "Format.sprintf" | "Format.asprintf"
                if !args.is_empty() =>
            {
                return self.lower_format_call(joined, arg_nodes, args, 0).map(Some);
            }
            "Printf.ksprintf" | "Printf.fprintf" | "Printf.bprintf" | "Printf.ifprintf"
            | "Printf.ibprintf" | "Format.ksprintf" | "Format.kasprintf" | "Format.fprintf"
                if args.len() >= 2 =>
            {
                return self.lower_format_call(joined, arg_nodes, args, 1).map(Some);
            }
            "Printf.ikfprintf" | "Format.kfprintf" if args.len() >= 3 => {
                return self.lower_format_call(joined, arg_nodes, args, 2).map(Some);
            }
            "raise" if args.len() == 1 => {
                return Ok(Some(TypedExpr::scalar(throw_expr(args[0].expr.clone()))));
            }
            "perform" if arg_nodes.len() == 1 => {
                let (eff_op, eff_args) = self.extract_performed_effect(arg_nodes[0], env, scope)?;
                return Ok(Some(TypedExpr::scalar(perform(None, eff_op, eff_args))));
            }
            "continue" if args.len() >= 2 => {
                return Ok(Some(TypedExpr::scalar(resume_expr(args[1].expr.clone()))));
            }
            "try_with" | "match_with" | "Effect.Deep.try_with" | "Effect.Deep.match_with"
                if arg_nodes.len() == 3 =>
            {
                let comp = call_closure(args[0].expr.clone(), vec![args[1].expr.clone()]);
                let (handlers, ret_opt) =
                    self.extract_effect_handler_record(arg_nodes[2], env, scope)?;
                return Ok(Some(TypedExpr::scalar(handle_expr(
                    comp, handlers, ret_opt,
                ))));
            }
            _ => {}
        }
        Ok(None)
    }

    fn extract_performed_effect(
        &mut self,
        se: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<(String, Vec<FrontendExpr>), String> {
        let inner = unwrap_simple_parens_seq(se);
        // Look inside `inner` for `AppCore -> ConstrLongident (SimpleExpr)?`
        if let Some(ac) = inner.find_first("AppCore")
            && let Some(cl) = ac.child_rule("ConstrLongident")
        {
            self.want_exception(ac);
            let (op, _, _) = self.ctor_to_make(cl, ac.child_rule("SimpleExpr"))?;
            let arg = if let Some(s) = ac.child_rule("SimpleExpr") {
                vec![self.lower_simple_expr(s, env, scope)?.expr]
            } else {
                Vec::new()
            };
            return Ok((op, arg));
        }
        if let Some(cl) = inner.find_first("ConstrLongident") {
            self.want_exception(inner);
            return Ok((self.ctor_to_make(cl, None)?.0, Vec::new()));
        }
        Err(unresolved_name(inner))
    }

    #[allow(clippy::type_complexity)]
    fn extract_effect_handler_record(
        &mut self,
        rec_se: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<(Vec<FrontendHandler>, Option<(String, Box<FrontendExpr>)>), String> {
        let Some(rc) = rec_se.find_first("RecordExprContent") else {
            return Ok((Vec::new(), None));
        };
        let mut handlers = Vec::new();
        let mut ret_opt = None;

        for field in rc.child_rules("RecordExprField") {
            let fname = field
                .child_rule("LabelLongident")
                .map(|l| l.collect_text().trim().to_owned())
                .unwrap_or_default();
            let Some(val_e) = field.child_rule("Expr") else {
                continue;
            };
            if fname == "retc" {
                // retc = (fun x -> x * 2)
                if let Some(oe) = val_e.find_first("OpenExpr")
                    && oe.has_token("fun")
                    && let Some(fb) = oe.child_rule("FunBody")
                    && let Some(se) = fb.child_rule("SeqExpr")
                {
                    let pnames = oe
                        .child_rule("FunParams")
                        .map(extract_fun_params)
                        .unwrap_or_else(|| vec!["_r".to_owned()]);
                    let rv = self.fresh.fresh(&format!("_{}", clean_sym(&pnames[0])));
                    let mut env2 = env.clone();
                    env2.insert(
                        pnames[0].clone(),
                        Binding::Val {
                            var: rv.clone(),
                            is_float: false,
                        },
                    );
                    let mut s2 = scope.clone();
                    s2.insert(rv.clone());
                    let ret_e = self.lower_seq_expr(se, &env2, &s2)?.expr;
                    ret_opt = Some((rv, Box::new(ret_e)));
                }
            } else if fname == "effc" {
                // effc = fun (type a) (eff : a Effect.t) -> match eff with | Ctor [p] -> Some (fun k -> ...) | _ -> None
                if let Some(mcs) = val_e.find_first("MatchCases") {
                    for mc in mcs.child_rules("MatchCase") {
                        let Some(pat_n) = mc.child_rule("Pattern") else {
                            continue;
                        };
                        self.want_exceptions(pat_n);
                        let pat = self.lower_pattern(pat_n)?;
                        let Pat::Con { ctor, args, .. } = pat else {
                            continue;
                        };
                        let Some(arm_seq) = mc.child_rule("SeqExpr") else {
                            continue;
                        };
                        // Find inner `fun (k : ...) -> <handler_body>` inside `Some (...)`
                        let Some(cont_fun_oe) = arm_seq.find_first("OpenExpr") else {
                            continue;
                        };
                        let Some(fb) = cont_fun_oe.child_rule("FunBody") else {
                            continue;
                        };
                        let Some(body_seq) = fb.child_rule("SeqExpr") else {
                            continue;
                        };
                        let mut env2 = env.clone();
                        let mut s2 = scope.clone();
                        let mut params = Vec::new();
                        for a in args {
                            let pname = match a {
                                Pat::Var(v) => v,
                                _ => "_p".to_owned(),
                            };
                            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
                            env2.insert(
                                pname,
                                Binding::Val {
                                    var: pv.clone(),
                                    is_float: false,
                                },
                            );
                            s2.insert(pv.clone());
                            params.push(pv);
                        }
                        // The continuation parameter `k` is local to the handler; `continue k v`
                        // lowers to a resume of `v` and does not read `k`.
                        for k in cont_fun_oe
                            .child_rule("FunParams")
                            .map(extract_fun_params)
                            .unwrap_or_default()
                        {
                            env2.insert(
                                k.clone(),
                                Binding::Val {
                                    var: clean_sym(&k),
                                    is_float: false,
                                },
                            );
                        }
                        let h_body = self.lower_seq_expr(body_seq, &env2, &s2)?.expr;
                        handlers.push(FrontendHandler {
                            op: ctor,
                            effect_match: None,
                            params,
                            kind: HandlerKind::GeneralCont,
                            body: h_body,
                        });
                    }
                }
            }
        }
        Ok((handlers, ret_opt))
    }

    fn lower_open_expr(
        &mut self,
        oe: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(lsi) = oe.child_rule("LocalStructureItem")
            && let Some(body_seq) = oe.child_rule("SeqExpr")
        {
            return self.lower_local_structure_item_in(lsi, body_seq, env, scope);
        }
        if let Some(lb) = oe.child_rule("LetBindings")
            && let Some(lbn) = lb.child_rule("LetBindingsNoExt")
            && let Some(body_seq) = oe.child_rule("SeqExpr")
        {
            return self.lower_local_let_in(lbn, body_seq, env, scope);
        }
        if let Some((operator, name, rhs, body)) = gate::variable_binding_operator(oe) {
            return self.lower_binding_operator(operator, name, rhs, body, env, scope);
        }
        if oe.has_token("function")
            && let Some(mc) = oe.child_rule("MatchCases")
        {
            let av = self.fresh.fresh("_farg");
            let mut s2 = scope.clone();
            s2.insert(av.clone());
            let body = self.lower_match_cases(&av, mc, oe.span.start, env, &s2)?;
            return Ok(TypedExpr::scalar(self.lift_closure(vec![av], body, scope)));
        }
        if oe.has_token("fun")
            && let Some(fb) = oe.child_rule("FunBody")
        {
            let saved_mod_vars = self.local_mod_vars.clone();
            let saved_packages = self.local_packages.clone();
            let mut env2 = env.clone();
            let mut scope2 = scope.clone();
            let (mut pvars, pat_params) = if let Some(fp) = oe.child_rule("FunParams") {
                self.bind_fun_params(fp, None, &mut env2, &mut scope2)?
            } else {
                (Vec::new(), Vec::new())
            };
            let declared = oe.child_rule("AtomicType").map(|t| self.type_at(t, env));
            let declared = declared.unwrap_or(LabelType::Unknown);
            let body_res = if let Some(se) = fb.child_rule("SeqExpr") {
                self.wrap_param_patterns(&pat_params, &env2, &scope2, |s, e3, s3| {
                    let res = s.lower_seq_expr(se, e3, s3)?;
                    s.use_declared(se, &declared, res, e3, s3)
                })
                .map(|t| t.expr)
            } else if let Some(mc) = fb.child_rule("MatchCases") {
                let av = self.fresh.fresh("_farg");
                scope2.insert(av.clone());
                pvars.push(av.clone());
                self.wrap_param_patterns(&pat_params, &env2, &scope2, |s, e3, s3| {
                    s.lower_match_cases(&av, mc, fb.span.start, e3, s3)
                        .map(TypedExpr::scalar)
                })
                .map(|t| t.expr)
            } else {
                Ok(unit())
            };
            self.local_mod_vars = saved_mod_vars;
            self.local_packages = saved_packages;
            let body_e = body_res?;
            return Ok(TypedExpr::scalar(self.lift_closure(pvars, body_e, scope)));
        }
        if oe.has_token("match")
            && let Some(se) = oe.child_rule("SeqExpr")
            && let Some(mc) = oe.child_rule("MatchCases")
        {
            let at = self.start_of(oe);
            let scrut = self.lower_seq_expr(se, env, scope)?;
            let scrut = self.use_value(se, &LabelType::Unknown, scrut, env, scope)?;
            let scrut = scrut.expr;
            let result = self.read_labels(env, |r| r.expr(oe));
            let sv = self.fresh.fresh("_m");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let (values, exns) = split_exception_cases(mc);
            if !exns.is_empty() && values.is_empty() {
                self.forms.borrow_mut().insert((
                    oe.span.start.line,
                    oe.span.start.column,
                    "match without a value case".to_owned(),
                ));
            }
            if !exns.is_empty() {
                let ex = self.fresh.fresh("_ex");
                s2.insert(ex.clone());
                let r = self.fresh.fresh("_r");
                let t = self.fresh.fresh("_t");
                let ok = self.ctors.get_or_register("_Returned", 1);
                let ng = self.ctors.get_or_register("_Raised", 1);
                let fail = Unmatched::Fail(self.match_failure(at));
                let on_value = self.lower_cases(&sv, values, fail, &result, env, &s2)?;
                let on_exn = self.lower_cases(&ex, exns, Unmatched::Raise, &result, env, &s2)?;
                let run = try_catch(
                    let_in(&t, scrut, make_con(ok, "_Returned", vec![var(&t)])),
                    &ex,
                    make_con(ng, "_Raised", vec![var(&ex)]),
                );
                let alt = |tag, name: &str, b: &String, body| FrontendAlt {
                    tag,
                    ctor_name: name.to_owned(),
                    bindings: vec![b.clone()],
                    body,
                };
                let alts = vec![
                    alt(ok, "_Returned", &sv, on_value),
                    alt(ng, "_Raised", &ex, on_exn),
                ];
                return Ok(TypedExpr::scalar(let_in(
                    &r,
                    run,
                    case_expr(var(&r), alts, None),
                )));
            }
            let body = self.lower_match_cases(&sv, mc, at, env, &s2)?;
            return Ok(TypedExpr::scalar(let_in(sv, scrut, body)));
        }
        if oe.has_token("try")
            && let Some(se) = oe.child_rule("SeqExpr")
            && let Some(mc) = oe.child_rule("MatchCases")
        {
            let result = self.read_labels(env, |r| r.expr(oe));
            let try_t = self.lower_seq_expr(se, env, scope)?;
            let try_t = self.use_value(se, &result, try_t, env, scope)?;
            let ex_v = self.fresh.fresh("_ex");
            let mut s2 = scope.clone();
            s2.insert(ex_v.clone());
            let cases = whole_cases(mc);
            let handler_e = self.lower_cases(&ex_v, cases, Unmatched::Raise, &result, env, &s2)?;
            return Ok(TypedExpr {
                expr: try_catch(try_t.expr, ex_v, handler_e),
                is_float: try_t.is_float,
            });
        }
        if oe.has_token("if") {
            let cond_s = oe.child_rule("SeqExpr").unwrap();
            let cond = self.lower_seq_expr(cond_s, env, scope)?.expr;
            let exprs = oe.child_rules("Expr");
            let result = self.read_labels(env, |r| r.expr(oe));
            let then_t = self.lower_expr(exprs[0], env, scope)?;
            let then_t = self.use_value(exprs[0], &result, then_t, env, scope)?;
            let else_t = if let Some(e1) = exprs.get(1) {
                let else_t = self.lower_expr(e1, env, scope)?;
                self.use_value(e1, &result, else_t, env, scope)?
            } else {
                TypedExpr::scalar(unit())
            };
            return Ok(TypedExpr {
                expr: if_else(cond, then_t.expr, else_t.expr),
                is_float: then_t.is_float || else_t.is_float,
            });
        }
        if oe.has_token("for") {
            return self.lower_for(oe, env, scope);
        }
        if oe.has_token("while") {
            let seqs = oe.child_rules("SeqExpr");
            let cond = self.lower_seq_expr(seqs[0], env, scope)?.expr;
            let body = self.lower_seq_expr(seqs[1], env, scope)?.expr;
            return Ok(TypedExpr::scalar(while_loop(cond, body)));
        }
        Ok(self.unknown_expr("expression", oe))
    }

    // `let<op> x = rhs in body` is `(let<op>) rhs (fun x -> body)`.
    fn lower_binding_operator(
        &mut self,
        operator: &CstNode,
        name: &CstNode,
        rhs: &CstNode,
        body: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let symbol = format!("({})", operator.text);
        let mut identifier = operator.clone();
        identifier.text = symbol.clone();
        let callee = labels::name_expr(&identifier);
        let operator_ty = self.read_labels(env, |r| r.expr(&callee));
        let plan = self.plan_call(
            &callee,
            &operator_ty,
            &[ParamLabel::Plain, ParamLabel::Plain],
            &[rhs.span.start, body.span.start],
        )?;
        let argument = self.lower_seq_expr(rhs, env, scope)?;
        let argument = self.use_value(rhs, &plan.args[0], argument, env, scope)?;
        let param = self.fresh.fresh("_letop");
        let mut inside = env.clone();
        inside.insert(
            clean_val_ident(name),
            Binding::Val {
                var: param.clone(),
                is_float: false,
            },
        );
        let mut body_scope = scope.clone();
        body_scope.insert(param.clone());
        let saved_mod_vars = self.local_mod_vars.clone();
        let saved_packages = self.local_packages.clone();
        let (param_ty, result_ty) = match &plan.args[1] {
            LabelType::Fn(params, result) => (params.first().map(|(_, ty)| ty), result.as_ref()),
            _ => (None, &LabelType::Unknown),
        };
        self.note_local(&param, param_ty);
        let lowered = self
            .lower_seq_expr(body, &inside, &body_scope)
            .and_then(|value| self.use_value(body, result_ty, value, &inside, &body_scope));
        self.local_mod_vars = saved_mod_vars;
        self.local_packages = saved_packages;
        let continuation = self.lift_closure(vec![param], lowered?.expr, scope);
        self.call_with_plan(
            &plan,
            vec![argument, TypedExpr::scalar(continuation)],
            scope,
            |ctx, args| ctx.lower_ocaml_call(&callee, &[symbol], &[rhs, body], args, env, scope),
        )
    }

    /// `for i = lo to hi do body done` (and `downto`): `lo` and `hi` are evaluated once,
    /// then the body runs for each `i` (ADR 0064, for the loops of the standard library).
    fn lower_for(
        &mut self,
        oe: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let seqs = oe.child_rules("SeqExpr");
        let [lo_s, hi_s, body_s] = seqs.as_slice() else {
            return Err(unsupported_declaration(oe));
        };
        let name = oe
            .child_rule("Pattern")
            .and_then(|p| p.find_first("ValIdent"))
            .map_or_else(|| "_".to_owned(), clean_val_ident);
        let lo = self.lower_seq_expr(lo_s, env, scope)?.expr;
        let hi = self.lower_seq_expr(hi_s, env, scope)?.expr;
        let lo_v = self.fresh.fresh("_flo");
        let hi_v = self.fresh.fresh("_fhi");
        let cell = self.fresh.fresh("_fi");
        let iv = self.fresh.fresh(&format!("_{}", clean_sym(&name)));
        let mut env2 = env.clone();
        env2.insert(
            name,
            Binding::Val {
                var: iv.clone(),
                is_float: false,
            },
        );
        let mut scope2 = scope.clone();
        scope2.insert(iv.clone());
        let body = self.lower_seq_expr(body_s, &env2, &scope2)?.expr;
        let down = oe.has_token("downto");
        let (cmp, step) = if down {
            (PrimOp::Ge, PrimOp::Sub)
        } else {
            (PrimOp::Le, PrimOp::Add)
        };
        let get = || prim(PrimOp::RefGet, vec![var(&cell)]);
        let next = prim(
            PrimOp::RefSet,
            vec![var(&cell), prim(step, vec![get(), int(1)])],
        );
        let loop_body = let_in(iv, get(), let_in(self.fresh.fresh("_fb"), body, next));
        let l = while_loop(prim(cmp, vec![get(), var(&hi_v)]), loop_body);
        Ok(TypedExpr::scalar(let_in(
            lo_v.clone(),
            lo,
            let_in(
                hi_v,
                hi,
                let_in(
                    cell.clone(),
                    prim(PrimOp::RefNew, vec![var(&lo_v)]),
                    let_in(self.fresh.fresh("_fl"), l, unit()),
                ),
            ),
        )))
    }

    /// `let open M in e`, `let module U = M in e` and `let module M = struct .. end in e`:
    /// the open or alias holds only in `e`. The structure is flattened into this module and
    /// `M` names this module inside `e`.
    fn lower_local_structure_item_in(
        &mut self,
        lsi: &CstNode,
        body_seq: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let saved_opens = self.opens.len();
        let saved_base = self.local_open_base;
        let saved_exceptions = self.local_exceptions.len();
        let saved_aliases = self.aliases.clone();
        let saved_local = self.in_local_module;
        let mut env_in = None;
        let mut shadowed_package = None;
        if let Some(decl) = lsi.child_rule("OpenDecl") {
            if let Some(path) = plain_module_path(decl) {
                env_in = Some(self.enter_local_open(decl, &path, env)?);
            }
        } else if let Some(mb) = lsi.child_rule("ModuleBinding") {
            let mb_body = mb.child_rule("ModuleBindingBody");
            let name = mb
                .child_rule("ModuleName")
                .map(|m| m.collect_text().trim().to_owned())
                .unwrap_or_else(|| "_".to_owned());
            if let Some(unpack) = mb_body.and_then(packages::unpack_expression) {
                return self.lower_unpack(mb, name, unpack, body_seq, env, scope);
            }
            shadowed_package = Some((name.clone(), self.local_packages.remove(&name)));
            if let Some(mb_body) = mb_body
                && let Some(def) =
                    extract_functor_def(&self.module_path, mb_body, &self.aliases, &self.frames)
            {
                register_functor_def(self.input_index, self.module_path.child(&name), def);
            } else if let Some((alias_name, target)) = module_alias(lsi) {
                self.bind_module_alias(mb, alias_name, &target)?;
            } else if let Some((_, body)) = nested_struct(lsi) {
                self.in_local_module = true;
                let saved_lme = self.local_module_env.clone();
                let (merged_env, merged_scope) = self.merged_local_module_env(env, scope);
                let first_func = self.funcs.len();
                self.local_module_env = Some((merged_env, merged_scope.clone()));
                let local_mod = self
                    .module_path
                    .child(&self.fresh.fresh(&format!("__lm_{name}")));
                let lowered = self.lower_module_body_at(
                    &local_mod,
                    body,
                    self.aliases.clone(),
                    std::slice::from_ref(&self.module_path.clone()),
                    &self.frames_in_expression(),
                );
                self.local_module_env = saved_lme;
                lowered?;
                self.propagate_local_module_captures(first_func, &merged_scope);
                self.aliases.insert(name, local_mod);
            } else if let Some(mb_body) = mb_body
                && let Some((callee, args)) = parse_functor_app(mb_body)
            {
                self.in_local_module = true;
                let saved_lme = self.local_module_env.clone();
                let (merged_env, merged_scope) = self.merged_local_module_env(env, scope);
                let first_func = self.funcs.len();
                self.local_module_env = Some((merged_env, merged_scope.clone()));
                let def = self.resolve_functor_ref(mb, &callee)?;
                let local_mod = self
                    .module_path
                    .child(&self.fresh.fresh(&format!("__lm_{name}")));
                let lowered = self.lower_functor_inst(mb, &local_mod, &def, &args);
                self.local_module_env = saved_lme;
                lowered?;
                self.propagate_local_module_captures(first_func, &merged_scope);
                self.aliases.insert(name, local_mod);
            } else {
                return Err(unsupported_declaration(mb));
            }
        } else {
            self.register_local_structure_item(lsi, true);
            if let Some(td) = lsi.child_rule("TypeDecls") {
                self.note_types(td);
            }
        }
        self.in_local_module = saved_local;
        let res = self.lower_seq_expr(body_seq, env_in.as_ref().unwrap_or(env), scope);
        self.opens.truncate(saved_opens);
        self.local_open_base = saved_base;
        self.local_exceptions.truncate(saved_exceptions);
        self.aliases = saved_aliases;
        if let Some((name, previous)) = shadowed_package {
            self.restore_local_package(name, previous);
        }
        res
    }

    /// Open `path` for an expression (`let open M in e`, `M.( e )`; ADR 0064 `I7`): the
    /// names of `M` hide the names of this module and the local names bound outside `e`,
    /// which the returned environment leaves out. A standard-library module the library
    /// does not have is skipped; any other unknown module is reported (ADR 0052).
    fn enter_local_open(
        &mut self,
        node: &CstNode,
        path: &[String],
        env: &BTreeMap<String, Binding>,
    ) -> Result<BTreeMap<String, Binding>, String> {
        let before = self.opens.len();
        match self.resolve_module_ref(path) {
            Some(ModRef::Own) => self.opens.push(self.module_path.clone()),
            Some(ModRef::Input(p)) => self.opens.push(p),
            None if is_stdlib_module(path) => self.opens.push(ModulePath(path.to_vec())),
            None => return Err(unknown_module(node, &path.join("."))),
        }
        let Some(opened) = self.opens.get(before).cloned() else {
            return Ok(env.clone());
        };
        if self.local_open_base.is_none() {
            self.local_open_base = Some(before);
        }
        let hidden: BTreeSet<&str> = self
            .env
            .names(&opened)
            .unwrap_or_default()
            .iter()
            .filter(|n| matches!(n.kind, NameKind::Function { .. } | NameKind::Value))
            .map(|n| n.name.as_str())
            .collect();
        Ok(env
            .iter()
            .filter(|(k, _)| !hidden.contains(k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect())
    }

    fn lower_local_let_in(
        &mut self,
        lbn: &CstNode,
        body_seq: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let is_rec = lbn.has_token("rec");
        let mut bodies = Vec::new();
        if let Some(b) = lbn.child_rule("LetBindingBody") {
            bodies.push(b);
        }
        for and_b in lbn.child_rules("AndLetBinding") {
            if let Some(b) = and_b.child_rule("LetBindingBody") {
                bodies.push(b);
            }
        }
        // OCaml reads `let p = e in b` as `match e with p -> b` when `p` has a constructor.
        let has_attributes = lbn
            .child_rules("Attrs")
            .into_iter()
            .chain(lbn.child_rules("PostAttrs"))
            .any(|a| !a.children.is_empty());
        let as_match = (!is_rec && bodies.len() == 1 && !has_attributes)
            .then(|| binding_pattern(bodies[0]))
            .flatten()
            .filter(|p| has_constructor(p))
            .map(|_| self.start_of(lbn));
        let (types, evidence) = self.read_labels(env, |r| r.let_vars_with_evidence(lbn));
        let mut env_after = env.clone();
        let mut scope_after = scope.clone();

        let mut fn_defs = Vec::new();
        let mut val_defs = Vec::new();
        let single_binding = bodies.len() == 1;
        for b in bodies {
            if let Some(vi) = b.child_rule("ValIdent") {
                let raw = clean_val_ident(vi);
                if let Some(sb) = b.child_rule("StrictBinding")
                    && (sb.child_rule("FunParams").is_some()
                        || extract_function_match_cases(sb).is_some())
                {
                    fn_defs.push((raw, sb));
                    continue;
                }
                val_defs.push((Some(raw), b));
            } else {
                val_defs.push((None, b));
            }
        }

        // In `let rec`, pre-register value placeholders in `env_after` / `scope_after`
        // before lowering functions or value RHSs so cyclic and mixed `let rec` resolve.
        let mut rec_val_vars: Vec<(usize, String)> = Vec::new();
        if is_rec {
            for (idx, (raw_opt, _)) in val_defs.iter().enumerate() {
                if let Some(raw) = raw_opt
                    && raw != "_"
                {
                    let vn = self.fresh.fresh(&format!("_{}", clean_sym(raw)));
                    self.note_local(&vn, types.get(raw));
                    env_after.insert(
                        raw.clone(),
                        Binding::Val {
                            var: vn.clone(),
                            is_float: false,
                        },
                    );
                    scope_after.insert(vn.clone());
                    rec_val_vars.push((idx, vn));
                }
            }
        }

        // For non-recursive `let ... and ...`, evaluate value RHSs before updating `env_after`.
        let non_rec_vals: Vec<(Option<String>, &CstNode, TypedExpr)> = if is_rec {
            Vec::new()
        } else {
            val_defs
                .iter()
                .map(|(raw_opt, b)| {
                    let rhs_se = b
                        .child_rule("StrictBinding")
                        .and_then(|sb| sb.child_rule("SeqExpr"))
                        .or_else(|| b.child_rule("SeqExpr"));
                    let rhs = match rhs_se {
                        Some(s) => {
                            self.want_type_of_binding(b);
                            let rhs = self.lower_seq_expr(s, env, scope)?;
                            self.use_bound(b, s, rhs, env, scope)?
                        }
                        None => TypedExpr::scalar(unit()),
                    };
                    Ok((raw_opt.clone(), *b, rhs))
                })
                .collect::<Result<Vec<_>, String>>()?
        };

        if !fn_defs.is_empty() {
            // In a recursive group, each function may need the captures of other functions
            // that it calls. The first pass marks those captures, and the second passes them.
            let needs_markers = is_rec && fn_defs.len() > 1;
            let mut group = Vec::with_capacity(fn_defs.len());
            for (raw, sb) in &fn_defs {
                let sym = self.fresh.fresh(&clean_sym(raw));
                self.note_local(&sym, types.get(raw));
                self.note_callback_evidence(&sym, evidence.get(raw).map(Vec::as_slice));
                self.note_param_packages(&sym, sb);
                let marker = needs_markers.then(|| format!("{sym}__caps"));
                env_after.insert(
                    raw.clone(),
                    Binding::LocalFn {
                        sym: sym.clone(),
                        caps: marker.iter().cloned().collect(),
                        arity: count_strict_arity(sb),
                        ret_float: false,
                    },
                );
                group.push((raw.clone(), *sb, sym, marker));
            }
            let markers: Vec<String> = group.iter().filter_map(|g| g.3.clone()).collect();
            let mut first_pass = Vec::with_capacity(group.len());
            let mut free = Vec::with_capacity(group.len());
            let (rhs_env, rhs_scope) = if is_rec {
                (&env_after, &scope_after)
            } else {
                (env, scope)
            };
            for (raw, sb, _, _) in &group {
                let saved_mod_vars = self.local_mod_vars.clone();
                let saved_packages = self.local_packages.clone();
                let mut head = LocalFnHead {
                    env: rhs_env.clone(),
                    scope: rhs_scope.clone(),
                    ..LocalFnHead::default()
                };
                head.scope.extend(markers.iter().cloned());
                if let Some(fp) = sb.child_rule("FunParams") {
                    (head.pvars, head.pat_params) = self.bind_fun_params(
                        fp,
                        labels::body_with_calls(sb, is_rec, single_binding.then(|| raw.clone())),
                        &mut head.env,
                        &mut head.scope,
                    )?;
                }
                if extract_function_match_cases(sb).is_some() {
                    let av = self.fresh.fresh("_farg");
                    head.scope.insert(av.clone());
                    head.pvars.push(av.clone());
                    head.match_arg = Some(av);
                }
                head.mod_vars = self.local_mod_vars.clone();
                head.packages = self.local_packages.clone();
                let first_inner = self.funcs.len();
                let etas = self.eta_cache.clone();
                let body = self.lower_local_fn_body(sb, &head)?;
                let inner_funcs = self.funcs.split_off(first_inner);
                let etas = std::mem::replace(&mut self.eta_cache, etas);
                self.local_mod_vars = saved_mod_vars;
                self.local_packages = saved_packages;
                let bound: BTreeSet<String> = head.pvars.iter().cloned().collect();
                let mut fvs = BTreeSet::new();
                collect_free_vars(&body, &bound, &mut fvs);
                fvs.retain(|v| scope_after.contains(v) || markers.contains(v));
                free.push(fvs);
                first_pass.push((head, body, inner_funcs, etas));
            }
            let group_caps = resolve_group_captures(&markers, &free);
            for (k, (raw, _, sym, _)) in group.iter().enumerate() {
                let binding = Binding::LocalFn {
                    sym: sym.clone(),
                    caps: group_caps[k].clone(),
                    arity: first_pass[k].0.pvars.len(),
                    ret_float: false,
                };
                for env in first_pass
                    .iter_mut()
                    .map(|(head, ..)| &mut head.env)
                    .chain([&mut env_after])
                {
                    // A parameter may hide the name of a function of the group.
                    if matches!(env.get(raw), Some(Binding::LocalFn { sym: s, .. }) if s == sym) {
                        env.insert(raw.clone(), binding.clone());
                    }
                }
            }
            for (k, (head, first_body, inner_funcs, etas)) in first_pass.into_iter().enumerate() {
                let (_, sb, sym, _) = &group[k];
                let relower =
                    !group_caps[k].is_empty() || free[k].iter().any(|v| markers.contains(v));
                // The functions of the first pass call this one without its captures.
                if !relower {
                    self.funcs.extend(inner_funcs);
                    self.eta_cache.extend(etas);
                }
                let body = if relower {
                    let saved_mod_vars =
                        std::mem::replace(&mut self.local_mod_vars, head.mod_vars.clone());
                    let saved_packages =
                        std::mem::replace(&mut self.local_packages, head.packages.clone());
                    let body = self.lower_local_fn_body(sb, &head);
                    self.local_mod_vars = saved_mod_vars;
                    self.local_packages = saved_packages;
                    body?
                } else {
                    first_body
                };
                let mut full_params = group_caps[k].clone();
                full_params.extend(head.pvars);
                self.funcs
                    .push(simple_fn(sym.clone(), false, full_params, body));
            }
        }

        if is_rec && !rec_val_vars.is_empty() {
            let mut group = RecValues::new(rec_val_vars.iter().map(|(_, v)| v.clone()));
            let mut extra_pat_defs = Vec::new();
            let rec_map: BTreeMap<usize, String> = rec_val_vars.into_iter().collect();
            for (idx, (_raw_opt, b)) in val_defs.iter().enumerate() {
                let rhs_se = b
                    .child_rule("StrictBinding")
                    .and_then(|sb| sb.child_rule("SeqExpr"))
                    .or_else(|| b.child_rule("SeqExpr"));
                let rhs = match rhs_se {
                    Some(s) => {
                        let rhs = self.lower_seq_expr(s, &env_after, &scope_after)?;
                        self.use_bound(b, s, rhs, &env_after, &scope_after)?
                    }
                    None => TypedExpr::scalar(unit()),
                };
                if let Some(vn) = rec_map.get(&idx) {
                    group.add(&mut self.fresh, vn.clone(), rhs.expr);
                } else {
                    extra_pat_defs.push((*b, rhs));
                }
            }
            let body = if extra_pat_defs.is_empty() {
                self.lower_seq_expr(body_seq, &env_after, &scope_after)?
            } else {
                let (b0, rhs0) = extra_pat_defs.remove(0);
                if let Some(pat_n) = binding_pattern(b0) {
                    let at = pattern_start(pat_n);
                    let pats = [(pat_n, rhs0, at)];
                    self.lower_pat_let_chain(&pats, body_seq, &env_after, &scope_after)?
                } else {
                    self.lower_seq_expr(body_seq, &env_after, &scope_after)?
                }
            };
            return Ok(TypedExpr {
                expr: group.around(body.expr),
                is_float: body.is_float,
            });
        }

        if !non_rec_vals.is_empty() {
            let mut simple_wraps: Vec<(String, FrontendExpr)> = Vec::new();
            let mut pat_bindings: Vec<(&CstNode, TypedExpr, Pos)> = Vec::new();
            for (raw_opt, b, rhs) in non_rec_vals {
                if let Some(pat_n) = binding_pattern(b) {
                    let at = as_match.unwrap_or_else(|| pattern_start(pat_n));
                    pat_bindings.push((pat_n, rhs, at));
                } else if let Some(raw) = raw_opt {
                    let vn = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                    self.note_local(&vn, types.get(&raw));
                    env_after.insert(
                        raw,
                        Binding::Val {
                            var: vn.clone(),
                            is_float: rhs.is_float,
                        },
                    );
                    scope_after.insert(vn.clone());
                    simple_wraps.push((vn, rhs.expr));
                } else {
                    let vn = self.fresh.fresh("_w");
                    simple_wraps.push((vn, rhs.expr));
                }
            }
            let tail =
                self.lower_pat_let_chain(&pat_bindings, body_seq, &env_after, &scope_after)?;
            let wrapped = simple_wraps
                .into_iter()
                .rev()
                .fold(tail.expr, |acc, (vn, e)| let_in(vn, e, acc));
            return Ok(TypedExpr {
                expr: wrapped,
                is_float: tail.is_float,
            });
        }

        self.lower_seq_expr(body_seq, &env_after, &scope_after)
    }

    /// Bind the patterns `pats` to their values, in the order written. The positions are those of
    /// the failures.
    fn lower_pat_let_chain(
        &mut self,
        pats: &[(&CstNode, TypedExpr, Pos)],
        body_seq: &CstNode,
        env_after: &BTreeMap<String, Binding>,
        scope_after: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if pats.is_empty() {
            return self.lower_seq_expr(body_seq, env_after, scope_after);
        }
        let (pat_n, rhs, at) = &pats[0];
        let rest = &pats[1..];
        let pat = self.lower_binding_pattern(pat_n)?;
        let fail = self.match_failure(*at);
        let sv = self.fresh.fresh("_lp");
        let mut next_scope = scope_after.clone();
        next_scope.insert(sv.clone());
        let err_slot: RefCell<Option<String>> = RefCell::new(None);
        let sub_ctors: RefCell<Vec<CtorEntry>> = RefCell::new(Vec::new());
        let sub_funcs: RefCell<Vec<FrontendFunc>> = RefCell::new(Vec::new());
        let types = self.read_labels(env_after, |r| r.bound_pattern(pat_n).1);
        let tmpl = self.snapshot();
        let body_fn =
            |p_env: &BTreeMap<String, String>, p_scope: &BTreeSet<String>, fr: &mut Fresh| {
                tmpl.note_pattern(&types, p_env);
                let mut env2 = env_after.clone();
                for (k, v) in p_env {
                    env2.insert(
                        k.clone(),
                        Binding::Val {
                            var: v.clone(),
                            is_float: false,
                        },
                    );
                }
                let mut sub = LowerCtx {
                    fresh: fr.clone(),
                    ..tmpl.snapshot()
                };
                for (k, v) in p_env {
                    if k.starts_with(|c: char| c.is_ascii_uppercase()) {
                        sub.local_mod_vars.insert(k.clone(), v.clone());
                    }
                }
                sub.note_bound_package(pat_n, p_env);
                let res = sub
                    .lower_pat_let_chain(rest, body_seq, &env2, p_scope)
                    .map(|t| t.expr)
                    .unwrap_or_else(|e| {
                        err_slot.borrow_mut().get_or_insert(e);
                        unit()
                    });
                *fr = sub.fresh;
                sub_ctors.borrow_mut().extend(sub.ctors.ctors);
                sub_funcs.borrow_mut().extend(sub.funcs);
                res
            };
        let arm: PatArm<'_> = (pat, None, Box::new(body_fn));
        let empty = BTreeMap::new();
        let compiled =
            compile_pat_arms_or(&sv, vec![arm], fail, &empty, &next_scope, &mut self.fresh);
        self.merge_ctors(sub_ctors.into_inner());
        self.funcs.extend(sub_funcs.into_inner());
        if let Some(e) = err_slot.into_inner() {
            return Err(e);
        }
        Ok(TypedExpr::scalar(let_in(sv, rhs.expr.clone(), compiled)))
    }

    /// `body` applied to the cell of the mutable field `label` of `base`.
    fn with_field_cell(
        &mut self,
        label: &[String],
        base: FrontendExpr,
        body: impl Fn(FrontendExpr) -> FrontendExpr,
    ) -> Option<FrontendExpr> {
        let mut fields = self.fields_for(label);
        fields.retain(|f| f.mutable);
        let is_ref = label == ["contents"];
        if fields.is_empty() && !is_ref {
            return None;
        }
        let v = self.fresh.fresh("_ab");
        let alts: Vec<FrontendAlt> = fields
            .into_iter()
            .map(|f| {
                let bindings: Vec<String> = (0..f.arity).map(|_| self.fresh.fresh("_af")).collect();
                FrontendAlt {
                    tag: f.tag,
                    ctor_name: f.ctor,
                    body: body(var(&bindings[f.index])),
                    bindings,
                }
            })
            .collect();
        let default = is_ref.then(|| body(var(&v)));
        let e = if alts.is_empty() {
            default?
        } else {
            case_expr(var(&v), alts, default)
        };
        Some(let_in(v, base, e))
    }

    fn lower_simple_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(op) = node.children.iter().find(|c| c.kind == "HashOpTok")
            && let Some(l) = node.child_rule("SimpleExpr")
            && let Some(r) = node.child_rule("SimpleDot")
        {
            let lv = self.lower_simple_expr(l, env, scope)?;
            let rv = self.lower_simple_dot(r, env, scope)?;
            let text = op.collect_text();
            let (lv, rv) = self.operands(text.trim(), (l, lv), (r, rv), env, scope)?;
            return self.lower_operator_call(op, lv, rv, env, scope);
        }
        if let Some(sd) = node.child_rule("SimpleDot") {
            return self.lower_simple_dot(sd, env, scope);
        }
        Ok(self.unknown_expr("expression", node))
    }

    fn lower_simple_dot(
        &mut self,
        sd: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(inner_sd) = sd.child_rule("SimpleDot") {
            let base = self.lower_simple_dot(inner_sd, env, scope)?;
            if let Some(idx_seq) = sd.child_rule("SeqExpr") {
                if sd.child_rule("LC").is_some() {
                    let idxs = self.lower_bigarray_indices(idx_seq, env, scope)?;
                    return Ok(TypedExpr::scalar(
                        self.lower_bigarray_access(base.expr, idxs, None),
                    ));
                }
                let idx = self.lower_seq_expr(idx_seq, env, scope)?;
                // `s.[i]` is `String.get s i`, and `a.(i)` is `Array.get a i`.
                let string = sd.child_rule("LB").is_some();
                let module = if string { "String" } else { "Array" };
                if self.is_redefined(module, "get", env) {
                    let path = [module.to_owned(), "get".to_owned()];
                    return self.lower_ocaml_call(sd, &path, &[], vec![base, idx], env, scope);
                }
                let idx = idx.expr;
                if string {
                    let get = externs::lookup("%string_safe_get").unwrap();
                    let (sv, iv) = (self.fresh.fresh("_ss"), self.fresh.fresh("_si"));
                    let e = get(&mut self.fresh, &[var(&sv), var(&iv)]);
                    return Ok(TypedExpr::scalar(let_in(
                        &iv,
                        idx,
                        let_in(&sv, base.expr, e),
                    )));
                }
                return Ok(TypedExpr::scalar(
                    self.checked_access("%array_safe_get", vec![base.expr, idx]),
                ));
            }
            if let Some(ll) = sd.child_rule("LabelLongident") {
                let label = label_path(ll);
                let fields = self.fields_for(&label);
                let is_ref = label == ["contents"];
                if !fields.is_empty() {
                    // A `ref` is a cell, not a record.
                    let v = self.fresh.fresh("_rb");
                    let read = read_field(&v, &fields, is_ref, &mut self.fresh);
                    return Ok(TypedExpr::scalar(let_in(v, base.expr, read)));
                }
                if is_ref {
                    return Ok(TypedExpr::scalar(prim(PrimOp::RefGet, vec![base.expr])));
                }
            }
            if stdlib::is_library_index(self.input_index) {
                return Ok(base);
            }
            return Ok(self.unknown_expr("field access", sd));
        }
        if let Some(sa) = sd.child_rule("SimpleAtom") {
            return self.lower_simple_atom(sa, env, scope);
        }
        Ok(self.unknown_expr("expression", sd))
    }

    /// The primitive `name` of `args`, which are computed in order before the index is checked.
    fn checked_access(&mut self, name: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
        let vars: Vec<String> = args.iter().map(|_| self.fresh.fresh("_aa")).collect();
        let params: Vec<FrontendExpr> = vars.iter().map(var).collect();
        let access = externs::lookup(name).expect("array primitive")(&mut self.fresh, &params);
        vars.into_iter()
            .zip(args)
            .rev()
            .fold(access, |body, (v, arg)| let_in(v, arg, body))
    }

    fn lower_bigarray_indices(
        &mut self,
        idx_seq: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<FrontendExpr>, String> {
        if let Some(e) = idx_seq.child_rule("Expr")
            && idx_seq.child_rule("SeqExpr").is_none()
            && let Some(te) = e.child_rule("TupleExpr")
        {
            let elems = te.child_rules("TupleElem");
            if !elems.is_empty() {
                let mut exprs = Vec::with_capacity(elems.len());
                for el in elems {
                    if let Some(oe) = el.child_rule("OrExpr") {
                        exprs.push(self.lower_or_expr(oe, env, scope)?.expr);
                    } else if let Some(se) = el.child_rule("SimpleExpr") {
                        exprs.push(self.lower_simple_expr(se, env, scope)?.expr);
                    }
                }
                return Ok(exprs);
            }
        }
        Ok(vec![self.lower_seq_expr(idx_seq, env, scope)?.expr])
    }

    fn lower_bigarray_access(
        &mut self,
        ba: FrontendExpr,
        idxs: Vec<FrontendExpr>,
        rhs: Option<FrontendExpr>,
    ) -> FrontendExpr {
        let is_set = rhs.is_some();
        let prim_name = match (is_set, idxs.len()) {
            (false, 1) => "%caml_ba_ref_1",
            (false, 2) => "%caml_ba_ref_2",
            (false, 3) => "%caml_ba_ref_3",
            (false, _) => "caml_ba_get_generic",
            (true, 1) => "%caml_ba_set_1",
            (true, 2) => "%caml_ba_set_2",
            (true, 3) => "%caml_ba_set_3",
            (true, _) => "caml_ba_set_generic",
        };
        let mut args = vec![ba];
        if (1..=3).contains(&idxs.len()) {
            args.extend(idxs);
        } else {
            let arr_v = self.fresh.fresh("_ba_idx");
            let mut cur = var(&arr_v);
            for (k, ex) in idxs.iter().enumerate().rev() {
                let s = self.fresh.fresh("_as");
                cur = let_in(
                    s,
                    prim(
                        PrimOp::ArraySet,
                        vec![var(&arr_v), int(k as i64), ex.clone()],
                    ),
                    cur,
                );
            }
            let idx_arr = let_in(
                arr_v,
                prim(PrimOp::ArrayNew, vec![int(idxs.len() as i64), int(0)]),
                cur,
            );
            args.push(idx_arr);
        }
        if let Some(val) = rhs {
            args.push(val);
        }
        externs::lookup(prim_name).expect("bigarray access primitive")(&mut self.fresh, &args)
    }

    /// A simple expression, with `M.( e )`, `M.[ e ]`, `M.[| e |]` and `M.{ e }` lowered
    /// as `let open M in` the same expression (ADR 0064 `I7`).
    fn lower_simple_atom(
        &mut self,
        sa: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(ml) = sa
            .child_rule("ModLongident")
            .filter(|_| sa.child_rule("ModuleExpr").is_none())
        else {
            return self.lower_simple_atom_body(sa, env, scope);
        };
        let path: Vec<String> = ml
            .collect_text()
            .trim()
            .split('.')
            .map(|p| p.trim().to_owned())
            .collect();
        let saved = (self.opens.len(), self.local_open_base);
        let res = self
            .enter_local_open(ml, &path, env)
            .and_then(|env_in| self.lower_simple_atom_body(sa, &env_in, scope));
        self.opens.truncate(saved.0);
        self.local_open_base = saved.1;
        res
    }

    fn lower_simple_atom_body(
        &mut self,
        sa: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(label) = sa.child_rule("Tag") {
            let (name, tag) = self.variant_constructor(label, 0);
            return Ok(TypedExpr::scalar(make_con(tag, name, Vec::new())));
        }
        if let Some(op) = sa.children.iter().find(|c| c.kind == "PrefixOpTok")
            && let Some(inner) = sa.child_rule("SimpleAtom")
        {
            let x = self.lower_simple_atom(inner, env, scope)?;
            let x = self.use_value(inner, &LabelType::Unknown, x, env, scope)?;
            let name = format!("({})", op.collect_text().trim());
            return self.lower_ocaml_call(op, &[name], &[], vec![x], env, scope);
        }
        // !r
        if sa.child_rule("Bang").is_some()
            && let Some(inner) = sa.child_rule("SimpleAtom")
        {
            let r = self.lower_simple_atom(inner, env, scope)?;
            if let Some(call) = self.lower_redefined_operator("!", sa, &[&r], env, scope)? {
                return Ok(call);
            }
            return Ok(TypedExpr::scalar(prim(PrimOp::RefGet, vec![r.expr])));
        }
        // [| e1; e2; ... |]
        if sa.child_rule("LBracketBar").is_some() {
            let mut items = Vec::new();
            if let Some(esl) = sa.child_rule("ExprSemiList") {
                for e in esl.child_rules("Expr") {
                    let item = self.lower_expr(e, env, scope)?;
                    let item = self.use_value(e, &LabelType::Unknown, item, env, scope)?;
                    items.push(item.expr);
                }
            }
            let arr_v = self.fresh.fresh("_arr");
            let len = items.len() as i64;
            let mut body = var(&arr_v);
            for (idx, it) in items.into_iter().enumerate().rev() {
                let sv = self.fresh.fresh("_as");
                body = let_in(
                    sv,
                    prim(PrimOp::ArraySet, vec![var(&arr_v), int(idx as i64), it]),
                    body,
                );
            }
            return Ok(TypedExpr::scalar(let_in(
                &arr_v,
                prim(PrimOp::ArrayNew, vec![int(len), int(0)]),
                body,
            )));
        }
        // [] or [e1; e2; ...]
        if sa.child_rule("LB").is_some() {
            if let Some(esl) = sa.child_rule("ExprSemiList") {
                let mut cur = make_con(TAG_NIL, "Nil", Vec::new());
                let es: Vec<&CstNode> = esl.child_rules("Expr");
                for e in es.into_iter().rev() {
                    let v = self.lower_expr(e, env, scope)?;
                    let v = self.use_value(e, &LabelType::Unknown, v, env, scope)?;
                    cur = make_con(TAG_CONS, "_Cons", vec![v.expr, cur]);
                }
                return Ok(TypedExpr::scalar(cur));
            }
            return Ok(TypedExpr::scalar(make_con(TAG_NIL, "Nil", Vec::new())));
        }
        // { f1 = v1; f2 } and { base with f1 = v1 }
        if let Some(rc) = sa.child_rule("RecordExprContent") {
            return self.lower_record(sa, rc, env, scope);
        }
        // (module struct ... end) first-class module value (ADR 0114)
        if let Some(module) = sa.child_rule("ModuleExpr") {
            return self.lower_pack(sa, module);
        }
        // [%atomic.loc e.f]: the cell of the field.
        if let Some(ext) = sa.child_rule("Extension")
            && ext
                .child_rule("AttrId")
                .is_some_and(|a| a.collect_text().trim() == "atomic.loc")
            && let Some(sd) = ext.find_first("SimpleDot")
            && let Some(base_sd) = sd.child_rule("SimpleDot")
            && let Some(ll) = sd.child_rule("LabelLongident")
        {
            let base = self.lower_simple_dot(base_sd, env, scope)?.expr;
            let label = label_path(ll);
            if let Some(cell) = self.with_field_cell(&label, base, |c| c) {
                return Ok(TypedExpr::scalar(cell));
            }
        }
        // [%extension_constructor M.C] (ADR 0114)
        if let Some(ext) = sa.child_rule("Extension")
            && ext
                .child_rule("AttrId")
                .is_some_and(|a| a.collect_text().trim() == "extension_constructor")
            && let Some(cl) = ext.find_first("ConstrLongident")
        {
            let full = cl.collect_text().trim().to_owned();
            if let Some((mod_name, ctor_name)) = full.split_once('.')
                && let Some(mod_var) = self.local_mod_vars.get(mod_name)
            {
                return Ok(TypedExpr::scalar(make_con(
                    TAG_TUPLE2,
                    "_Tuple2",
                    vec![str_lit(ctor_name), var(mod_var)],
                )));
            }
            let (sym, tag, _) = self.extension(cl)?;
            return Ok(TypedExpr::scalar(make_con(
                TAG_TUPLE2,
                "_Tuple2",
                vec![str_lit(&sym), int(i64::from(tag))],
            )));
        }
        // (SeqExpr)
        if let Some(se) = sa.child_rule("SeqExpr") {
            if let Some(inner) = in_parens(sa).map(|e| e.span.start.offset)
                && self.parens.is_none_or(|(seen, _)| seen != inner)
            {
                self.parens = Some((inner, sa.span.start));
            }
            let constraint = sa.child_rule("TypeConstraint");
            if let Some(ty) = constraint.and_then(|tc| tc.child_rule("CoreType")) {
                self.want_type(se, ty);
            }
            let e = self.lower_seq_expr(se, env, scope)?;
            let Some(tc) = constraint else {
                return Ok(e);
            };
            let declared = self.read_labels(env, |r| r.constraint(tc));
            return self.use_declared(se, &declared, e, env, scope);
        }
        // ()
        if sa.child_rule("LP").is_some() {
            return Ok(TypedExpr::scalar(unit()));
        }
        // Constant
        if let Some(c) = sa.child_rule("Constant") {
            if let Some(bytes) = string_constant(c, self.latin1)? {
                return Ok(TypedExpr::scalar(str_of_bytes(bytes, &mut self.fresh)));
            }
            return lower_constant(c);
        }
        // ConstrLongident (0-arg ctor like [], (), Empty, None, Rbset_ml.Empty, true, false)
        if let Some(cl) = sa.child_rule("ConstrLongident") {
            let full = cl.collect_text().trim().to_owned();
            if full == "()" {
                return Ok(TypedExpr::scalar(unit()));
            }
            let short = short_ctor_name(&full);
            if short == "true" {
                return Ok(TypedExpr::scalar(bool_lit(true)));
            }
            if short == "false" {
                return Ok(TypedExpr::scalar(bool_lit(false)));
            }
            if let Some((mod_name, _)) = full.split_once('.')
                && let Some(mod_var) = self.local_mod_vars.get(mod_name)
            {
                return Ok(TypedExpr::scalar(var(mod_var)));
            }
            let (cname, tag, _) = self.ctor_to_make(cl, None)?;
            return Ok(TypedExpr::scalar(make_con(tag, cname, Vec::new())));
        }
        // ValLongident
        if let Some(vl) = sa.child_rule("ValLongident") {
            let path = val_longident_path(vl);
            if path.len() == 1
                && let Some(b) = env
                    .get(&path[0])
                    .cloned()
                    .or_else(|| self.captured_local_binding(&path[0]))
            {
                return Ok(self.eval_binding(&b));
            }
            if self.is_package_path(&path) {
                return self
                    .package_value(&path)
                    .map(TypedExpr::scalar)
                    .ok_or_else(|| unresolved_name(vl));
            }
            if let Some((sym, arity)) = self.resolve_value(&path) {
                self.reject_format_forwarder_value(&sym)?;
                let ret_f = self.check_extern(&sym, vl)?;
                let caps = self.sym_captures(&sym);
                if arity == 0 {
                    return Ok(TypedExpr {
                        expr: app(sym, caps.into_iter().map(var).collect()),
                        is_float: ret_f,
                    });
                }
                return Ok(TypedExpr::scalar(self.eta_closure(&sym, caps, arity)));
            }
            return Err(unresolved_name(vl));
        }
        // begin end
        if sa.has_token("begin") {
            return Ok(TypedExpr::scalar(unit()));
        }
        Ok(self.unknown_expr("expression", sa))
    }

    /// `{ l1 = e1; l2 }` and `{ e with l1 = e1 }`.
    fn lower_record(
        &mut self,
        sa: &CstNode,
        rc: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let fields = rc.child_rules("RecordExprField");
        let labels: Vec<_> = fields
            .iter()
            .map(|field| {
                field
                    .child_rule("LabelLongident")
                    .map(label_path)
                    .unwrap_or_default()
            })
            .collect();
        let names: Vec<_> = labels
            .iter()
            .filter_map(|label| label.last().cloned())
            .collect();
        let base = rc.child_rule("SimpleExpr");
        let literal_records = if base.is_none() {
            self.record_types(&labels)
                .into_iter()
                .filter(|record| record.has_exactly(&names))
                .collect()
        } else {
            Vec::new()
        };
        let mut values = BTreeMap::new();
        for (rf, label) in fields.into_iter().zip(&labels) {
            let name = label.last().cloned().unwrap_or_default();
            let place = if literal_records.is_empty() {
                self.field_type(label)
            } else {
                self.field_type_in(label, &literal_records)
            };
            let value = if let Some(e) = rf.child_rule("Expr") {
                let value = self.lower_expr(e, env, scope)?;
                self.use_value(e, &place, value, env, scope)?.expr
            } else if let Some(b) = env
                .get(&name)
                .cloned()
                .or_else(|| self.captured_local_binding(&name))
            {
                self.eval_binding(&b).expr
            } else if let Some((sym, 0)) = self.resolve_value(std::slice::from_ref(&name)) {
                let caps = self.sym_captures(&sym);
                app(sym, caps.into_iter().map(var).collect())
            } else if let Some((sym, arity)) = self.resolve_value(std::slice::from_ref(&name)) {
                self.reject_format_forwarder_value(&sym)?;
                let caps = self.sym_captures(&sym);
                if caps.is_empty() {
                    var(&sym)
                } else {
                    self.eta_closure(&sym, caps, arity)
                }
            } else {
                self.unknown_expr("record field", rf).expr
            };
            let name_only = rf.child_rule("Expr").is_none();
            let pun = rf.child_rule("LabelLongident").filter(|_| name_only);
            let value = match pun.and_then(|l| l.child_rule("Lid")) {
                Some(lid) => {
                    let e = labels::name_expr(lid);
                    let value = TypedExpr::scalar(value);
                    self.use_value(&e, &place, value, env, scope)?.expr
                }
                None => value,
            };
            values.insert(name, value);
        }
        if let Some(base) = base {
            let base = self.lower_simple_expr(base, env, scope)?.expr;
            let recs = self.records_with(&labels);
            if recs.is_empty() {
                return Ok(self.unknown_expr("record", sa));
            }
            let base_v = self.fresh.fresh("_rb");
            let mut lets = vec![(base_v.clone(), base)];
            lets.extend(self.in_order_written(&names, &mut values));
            let copy = match recs.as_slice() {
                [rec] => self.copy_record(rec, var(base_v), &values),
                _ => self.copy_one_of(&recs, var(base_v), values),
            };
            return Ok(TypedExpr::scalar(with_lets(lets, copy)));
        }
        let rec = self.record_to_make(&labels);
        if let Some(rec) = rec {
            let lets = self.in_order_written(&names, &mut values);
            let args = rec
                .fields
                .iter()
                .map(|f| values.get(f).cloned().unwrap_or_else(unit))
                .zip(&rec.mutable)
                .map(|(v, m)| if *m { prim(PrimOp::RefNew, vec![v]) } else { v })
                .collect();
            let made = make_con(rec.tag, rec.ctor, args);
            return Ok(TypedExpr::scalar(with_lets(lets, made)));
        }
        if names == ["contents"]
            && let Some(v) = values.remove("contents")
        {
            return Ok(TypedExpr::scalar(prim(PrimOp::RefNew, vec![v])));
        }
        if !stdlib::is_library_index(self.input_index) {
            let names: Vec<String> = names.iter().map(|n| format!("`{n}`")).collect();
            self.forms.borrow_mut().insert((
                sa.span.start.line,
                sa.span.start.column,
                format!("no record type has exactly the fields {}", names.join(", ")),
            ));
        }
        Ok(TypedExpr::scalar(unit()))
    }

    /// The values of the fields `names`, in the order written, when a record holds them in another
    /// one: `values` gets the variables of the returned bindings.
    fn in_order_written(
        &mut self,
        names: &[String],
        values: &mut BTreeMap<String, FrontendExpr>,
    ) -> Vec<(String, FrontendExpr)> {
        let mut lets = Vec::new();
        if names.is_sorted() {
            return lets;
        }
        for name in names {
            if let Some(value) = values.get_mut(name)
                && !is_constant(value)
                && !matches!(value, FrontendExpr::Var(_))
            {
                let v = self.fresh.fresh("_rv");
                lets.push((v.clone(), std::mem::replace(value, var(v))));
            }
        }
        lets
    }

    /// `{ base with .. }` for a record of the type `rec`.
    fn copy_record(
        &mut self,
        rec: &RecordDef,
        base: FrontendExpr,
        values: &BTreeMap<String, FrontendExpr>,
    ) -> FrontendExpr {
        let base_v = self.fresh.fresh("_ru");
        let args = rec
            .fields
            .iter()
            .enumerate()
            .map(|(i, f)| match values.get(f) {
                Some(v) => v.clone(),
                None => read_field(&base_v, &[rec.field(i)], false, &mut self.fresh),
            })
            .zip(&rec.mutable)
            .map(|(v, m)| if *m { prim(PrimOp::RefNew, vec![v]) } else { v })
            .collect();
        let copy = make_con(rec.tag, rec.ctor.clone(), args);
        let_in(base_v, base, copy)
    }

    /// `{ base with .. }` for a record whose type its tag tells among `recs`.
    fn copy_one_of(
        &mut self,
        recs: &[RecordDef],
        base: FrontendExpr,
        values: BTreeMap<String, FrontendExpr>,
    ) -> FrontendExpr {
        let base_v = self.fresh.fresh("_ru");
        let mut lets = Vec::new();
        let mut vars = BTreeMap::new();
        for (name, value) in values {
            let v = self.fresh.fresh("_rv");
            vars.insert(name, v.clone());
            lets.push((v, value));
        }
        let alts = recs
            .iter()
            .map(|rec| {
                let bindings: Vec<String> =
                    rec.fields.iter().map(|_| self.fresh.fresh("_f")).collect();
                let args = rec
                    .fields
                    .iter()
                    .zip(&bindings)
                    .zip(&rec.mutable)
                    .map(|((f, b), m)| match (vars.get(f), m) {
                        (Some(v), true) => prim(PrimOp::RefNew, vec![var(v)]),
                        (Some(v), false) => var(v),
                        (None, true) => {
                            prim(PrimOp::RefNew, vec![prim(PrimOp::RefGet, vec![var(b)])])
                        }
                        (None, false) => var(b),
                    })
                    .collect();
                FrontendAlt {
                    tag: rec.tag,
                    ctor_name: rec.ctor.clone(),
                    bindings,
                    body: make_con(rec.tag, rec.ctor.clone(), args),
                }
            })
            .collect();
        let body = lets
            .into_iter()
            .rev()
            .fold(case_expr(var(&base_v), alts, None), |b, (v, e)| {
                let_in(v, e, b)
            });
        let_in(base_v, base, body)
    }

    fn eta_closure(&mut self, sym: &str, caps: Vec<String>, arity: usize) -> FrontendExpr {
        if caps.is_empty()
            && let Some(cached) = self.eta_cache.get(sym)
        {
            return mimoid_lang_common::ir::closure(cached, Vec::new());
        }
        let eta = self.fresh.fresh(&format!("_eta_{sym}"));
        let mut full_params = caps.clone();
        let mut call_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
        for _ in 0..arity {
            let ap = self.fresh.fresh("_ea");
            call_args.push(var(&ap));
            full_params.push(ap);
        }
        self.funcs
            .push(simple_fn(&eta, false, full_params, app(sym, call_args)));
        if caps.is_empty() {
            self.eta_cache.insert(sym.to_owned(), eta.clone());
        }
        mimoid_lang_common::ir::closure(eta, caps.into_iter().map(var).collect())
    }

    fn partial_app_closure(
        &mut self,
        sym: &str,
        supplied: Vec<FrontendExpr>,
        caps: Vec<String>,
        rem_arity: usize,
    ) -> FrontendExpr {
        let pap = self.fresh.fresh(&format!("_pap_{sym}"));
        let mut sup_vars = Vec::with_capacity(supplied.len());
        for _ in &supplied {
            sup_vars.push(self.fresh.fresh("_ps"));
        }
        let mut full_params = caps.clone();
        full_params.extend(sup_vars.clone());
        let mut rem_params = Vec::with_capacity(rem_arity);
        for _ in 0..rem_arity {
            rem_params.push(self.fresh.fresh("_pa"));
        }
        full_params.extend(rem_params.clone());
        let mut call_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
        call_args.extend(sup_vars.iter().map(var));
        call_args.extend(rem_params.into_iter().map(var));
        self.funcs
            .push(simple_fn(&pap, false, full_params, app(sym, call_args)));
        let mut clo_caps: Vec<FrontendExpr> = caps.into_iter().map(var).collect();
        clo_caps.extend(sup_vars.iter().map(var));
        let mut res = mimoid_lang_common::ir::closure(pap, clo_caps);
        for (sv, se) in sup_vars.into_iter().zip(supplied).rev() {
            res = let_in(sv, se, res);
        }
        res
    }

    fn eval_binding(&mut self, b: &Binding) -> TypedExpr {
        match b {
            Binding::Val { var: v, is_float } => TypedExpr {
                expr: var(v),
                is_float: *is_float,
            },
            Binding::LocalFn {
                sym,
                caps,
                arity,
                ret_float,
            } => {
                if *arity == 0 && caps.is_empty() {
                    TypedExpr {
                        expr: app(sym, Vec::new()),
                        is_float: *ret_float,
                    }
                } else {
                    TypedExpr::scalar(self.eta_closure(sym, caps.clone(), *arity))
                }
            }
        }
    }

    /// The cases `mcs` of the `match` or the `function` at `at`.
    fn lower_match_cases(
        &mut self,
        sv: &str,
        mcs: &CstNode,
        at: Pos,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let fail = self.match_failure(at);
        let cases = whole_cases(mcs);
        let result = self.read_labels(env, |r| r.cases(LabelType::Unknown, &cases));
        self.lower_cases(sv, cases, Unmatched::Fail(fail), &result, env, scope)
    }

    /// The arms of `cases`, whose values have the type `result`.
    fn lower_cases(
        &mut self,
        sv: &str,
        cases: Vec<Case<'_>>,
        unmatched: Unmatched,
        result: &LabelType,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let arm_funcs = Rc::new(RefCell::new(Vec::new()));
        // Errors inside an arm are reported after the arms are compiled (ADR 0052 `I3`).
        let err_slot: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        // Constructors first registered inside an arm (e.g. from another module).
        let arm_ctors: Rc<RefCell<Vec<CtorEntry>>> = Rc::new(RefCell::new(Vec::new()));
        let mut arms: Vec<PatArm<'static>> = Vec::new();
        let again = throw_expr(var(sv));
        if matches!(unmatched, Unmatched::Raise)
            && let Some((ctor, tag, _)) = externs::predef_exception(externs::EXIT)
        {
            // No handler of the program sees `exit` (ADR 0279).
            let again = again.clone();
            let args = vec![Pat::Wild];
            let exit = Pat::Con { ctor, tag, args };
            arms.push((exit, None, Box::new(move |_, _, _| again)));
        }
        let is_for_exceptions = matches!(unmatched, Unmatched::Raise);
        for (pat_node, mc) in cases {
            if is_for_exceptions {
                self.want_exceptions(pat_node);
            }
            let local_mod_ctor_var = pat_node
                .find_first("ConstrLongident")
                .filter(|cl| cl.collect_text().trim() == pat_node.collect_text().trim())
                .and_then(|cl| {
                    let full = cl.collect_text();
                    let (mod_name, _) = full.trim().split_once('.')?;
                    self.local_mod_vars.get(mod_name).cloned()
                });
            let pat = if local_mod_ctor_var.is_some() {
                Pat::Wild
            } else {
                match pat_node.kind.as_str() {
                    "PatGen" => self.lower_pat_gen(pat_node)?,
                    "PatTuple" => self.lower_pat_tuple(pat_node)?,
                    _ => self.lower_pattern(pat_node)?,
                }
            };
            let guard_seq = mc.child_rule("SeqExpr").filter(|_| mc.has_token("when"));
            let body_seq = mc.child_rules("SeqExpr").into_iter().last().cloned();

            let types = self.read_labels(env, |r| r.pattern_vars(pat_node, &LabelType::Unknown));
            let types = Rc::new(types);
            let (types_g, result) = (types.clone(), result.clone());
            let oe = env.clone();
            let tmpl = self.snapshot();
            let af_g = arm_funcs.clone();
            let af_b = arm_funcs.clone();
            let err_g = err_slot.clone();
            let err_b = err_slot.clone();
            let ac_g = arm_ctors.clone();
            let ac_b = arm_ctors.clone();

            type GuardCb = Box<
                dyn FnOnce(
                    &BTreeMap<String, String>,
                    &BTreeSet<String>,
                    &mut Fresh,
                ) -> FrontendExpr,
            >;
            let sv_owned = sv.to_owned();
            let guard_cb: Option<GuardCb> = match (guard_seq.cloned(), local_mod_ctor_var) {
                (None, None) => None,
                (None, Some(mv)) => Some(Box::new(move |_, _, _| {
                    prim(PrimOp::Eq, vec![var(&sv_owned), var(&mv)])
                })),
                (Some(gs), mod_var_opt) => {
                    let oe2 = oe.clone();
                    let tmpl2 = tmpl.snapshot();
                    Some(Box::new(
                        move |p_env: &BTreeMap<String, String>,
                              p_scope: &BTreeSet<String>,
                              fr: &mut Fresh| {
                            let mut sub = LowerCtx {
                                fresh: fr.clone(),
                                ..tmpl2
                            };
                            let mut env2 = oe2;
                            sub.note_pattern(&types_g, p_env);
                            for (k, v) in p_env {
                                env2.insert(
                                    k.clone(),
                                    Binding::Val {
                                        var: v.clone(),
                                        is_float: false,
                                    },
                                );
                                if k.starts_with(|c: char| c.is_ascii_uppercase()) {
                                    sub.local_mod_vars.insert(k.clone(), v.clone());
                                }
                            }
                            let r = sub.lower_seq_expr(&gs, &env2, p_scope);
                            *fr = sub.fresh;
                            af_g.borrow_mut().extend(sub.funcs);
                            ac_g.borrow_mut().extend(sub.ctors.ctors);
                            let g = r.map(|t| t.expr).unwrap_or_else(|e| {
                                err_g.borrow_mut().get_or_insert(e);
                                bool_lit(false)
                            });
                            if let Some(mv) = mod_var_opt {
                                if_else(
                                    prim(PrimOp::Eq, vec![var(&sv_owned), var(&mv)]),
                                    g,
                                    bool_lit(false),
                                )
                            } else {
                                g
                            }
                        },
                    ))
                }
            };

            arms.push((
                pat,
                guard_cb,
                Box::new(move |p_env, p_scope, fr| {
                    let mut sub = LowerCtx {
                        fresh: fr.clone(),
                        ..tmpl
                    };
                    let mut env2 = oe;
                    sub.note_pattern(&types, p_env);
                    for (k, v) in p_env {
                        env2.insert(
                            k.clone(),
                            Binding::Val {
                                var: v.clone(),
                                is_float: false,
                            },
                        );
                        if k.starts_with(|c: char| c.is_ascii_uppercase()) {
                            sub.local_mod_vars.insert(k.clone(), v.clone());
                        }
                    }
                    let e = body_seq
                        .as_ref()
                        .map(|bs| {
                            sub.lower_seq_expr(bs, &env2, p_scope)
                                .and_then(|t| sub.use_value(bs, &result, t, &env2, p_scope))
                                .map(|t| t.expr)
                                .unwrap_or_else(|e| {
                                    err_b.borrow_mut().get_or_insert(e);
                                    unit()
                                })
                        })
                        .unwrap_or_else(unit);
                    *fr = sub.fresh;
                    af_b.borrow_mut().extend(sub.funcs);
                    ac_b.borrow_mut().extend(sub.ctors.ctors);
                    e
                }),
            ));
        }
        let on_fail = match unmatched {
            Unmatched::Fail(e) => e,
            Unmatched::Raise => again,
        };
        let empty = BTreeMap::new();
        let res = compile_pat_arms_or(sv, arms, on_fail, &empty, scope, &mut self.fresh);
        self.funcs.extend(arm_funcs.borrow_mut().drain(..));
        self.merge_ctors(arm_ctors.borrow_mut().drain(..));
        if let Some(e) = err_slot.borrow_mut().take() {
            return Err(e);
        }
        Ok(res)
    }

    fn lower_pattern(&mut self, node: &CstNode) -> Result<Pat, String> {
        if let Some(inner) = node.child_rule("Pattern") {
            let p = self.lower_pattern(inner)?;
            if node.has_token("as")
                && let Some(vi) = node.child_rule("ValIdent")
            {
                let bound = Pat::As(clean_val_ident(vi), Box::new(p));
                // `p as x :: z` is `(p as x) :: z` (ADR 0064 `I8`).
                if let Some(tail) = node.child_rule("PatCons") {
                    let t = self.lower_pat_cons(tail)?;
                    return Ok(Pat::Con {
                        ctor: "_Cons".to_owned(),
                        tag: TAG_CONS,
                        args: vec![bound, t],
                    });
                }
                return Ok(bound);
            }
            if let Some(pt) = node.child_rule("PatTuple") {
                let p2 = self.lower_pat_tuple(pt)?;
                return Ok(Pat::Or(Box::new(p), Box::new(p2)));
            }
            return Ok(p);
        }
        if let Some(pt) = node.child_rule("PatTuple") {
            return self.lower_pat_tuple(pt);
        }
        Ok(self.unknown_pat("pattern", node))
    }

    fn lower_pat_tuple(&mut self, node: &CstNode) -> Result<Pat, String> {
        let elems = node.child_rules("PatTupleElem");
        if !elems.is_empty() {
            let mut pats = Vec::with_capacity(elems.len());
            for el in elems {
                let pcs = el.child_rules("PatCons");
                if !pcs.is_empty() {
                    let mut p = self.lower_pat_cons(pcs[0])?;
                    for vi in el.child_rules("ValIdent") {
                        p = Pat::As(clean_val_ident(vi), Box::new(p));
                    }
                    if let Some(tail) = pcs.get(1) {
                        let t = self.lower_pat_cons(tail)?;
                        p = Pat::Con {
                            ctor: "_Cons".to_owned(),
                            tag: TAG_CONS,
                            args: vec![p, t],
                        };
                    }
                    pats.push(p);
                } else if let Some(sp) = el.child_rule("SimplePattern") {
                    pats.push(self.lower_simple_pattern(sp)?);
                }
            }
            let (tag, cname) = self.tuple_ctor(pats.len());
            return Ok(Pat::Con {
                ctor: cname,
                tag,
                args: pats,
            });
        }
        if let Some(pc) = node.child_rule("PatCons") {
            return self.lower_pat_cons(pc);
        }
        Ok(self.unknown_pat("pattern", node))
    }

    fn lower_pat_cons(&mut self, node: &CstNode) -> Result<Pat, String> {
        let pg = self.lower_pat_gen(node.child_rule("PatGen").unwrap())?;
        if let Some(tail) = node.child_rule("PatCons") {
            let t = self.lower_pat_cons(tail)?;
            return Ok(Pat::Con {
                ctor: "_Cons".to_owned(),
                tag: TAG_CONS,
                args: vec![pg, t],
            });
        }
        Ok(pg)
    }

    /// The same OCaml label and payload arity denote one constructor across modules.
    fn variant_constructor(&mut self, label: &CstNode, arity: usize) -> (String, u32) {
        let label = label.collect_text();
        let label = label.trim().trim_start_matches('`').trim_start();
        self.named_variant_constructor(label, arity)
    }

    fn named_variant_constructor(&mut self, label: &str, arity: usize) -> (String, u32) {
        let name = format!("_0PolyVariant_{arity}_{label}");
        let tag = self.ctors.get_or_register(&name, arity);
        (name, tag)
    }

    fn lower_pat_gen(&mut self, node: &CstNode) -> Result<Pat, String> {
        if let Some(label) = node.child_rule("Tag")
            && let Some(arg) = node.child_rule("PatGen")
        {
            let (ctor, tag) = self.variant_constructor(label, 1);
            return Ok(Pat::Con {
                ctor,
                tag,
                args: vec![self.lower_pat_gen(arg)?],
            });
        }
        if let Some(cl) = node.child_rule("ConstrLongident") {
            let arg = node.child_rule("PatGen");
            let arg = arg.or_else(|| node.child_rule("SimplePattern"));
            let inner = match arg {
                Some(pg) if pg.kind == "PatGen" => self.lower_pat_gen(pg)?,
                Some(sp) => self.lower_simple_pattern(sp)?,
                None => Pat::Wild,
            };
            return self.ctor_pattern(cl, arg, &inner);
        }
        if let Some(sp) = node.child_rule("SimplePattern") {
            let inner = self.lower_simple_pattern(sp)?;
            return Ok(if node.has_token("lazy") {
                Pat::Lazy(Box::new(inner))
            } else {
                inner
            });
        }
        Ok(self.unknown_pat("pattern", node))
    }

    /// The pattern of the constructor `cl` whose argument `arg` has the pattern `inner`. It is for
    /// every constructor that may have the name (ADR 0311).
    fn ctor_pattern(
        &mut self,
        cl: &CstNode,
        arg: Option<&CstNode>,
        inner: &Pat,
    ) -> Result<Pat, String> {
        let ctors = self.ctors_to_match(cl, arg)?;
        let parts = ctors.into_iter().map(|(ctor, tag, arity)| {
            let args = match inner {
                _ if arg.is_none() => Vec::new(),
                Pat::Con { args, .. } if arity > 1 && args.len() == arity => args.clone(),
                Pat::Wild => vec![Pat::Wild; arity],
                whole => vec![whole.clone()],
            };
            Pat::Con { ctor, tag, args }
        });
        let both = |a, b| Pat::Or(Box::new(a), Box::new(b));
        Ok(parts.reduce(both).unwrap_or(Pat::Wild))
    }

    fn lower_simple_pattern(&mut self, sp: &CstNode) -> Result<Pat, String> {
        if sp.child_rule("Hash").is_some() {
            return Ok(self.lower_variant_type_pattern(sp));
        }
        if let Some(label) = sp.child_rule("Tag") {
            let (ctor, tag) = self.variant_constructor(label, 0);
            return Ok(Pat::Con {
                ctor,
                tag,
                args: Vec::new(),
            });
        }
        let raw = sp.collect_text();
        let trimmed = raw.trim();
        if trimmed == "()" || trimmed == "_" {
            return Ok(Pat::Wild);
        }
        if trimmed == "[]" {
            return Ok(Pat::Con {
                ctor: "Nil".to_owned(),
                tag: TAG_NIL,
                args: Vec::new(),
            });
        }
        if let Some(p) = sp.child_rule("Pattern") {
            if let Some(ty) = sp.child_rule("CoreType") {
                self.want_type(p, ty);
            }
            return self.lower_pattern(p);
        }
        if let Some(sdp) = sp.child_rule("SimpleDelimitedPattern")
            && let Some(rpc) = sdp.child_rule("RecordPatContent")
        {
            let mut labels = Vec::new();
            let mut pats = Vec::new();
            for field in rpc.child_rules("RecordPatField") {
                let label = field
                    .child_rule("LabelLongident")
                    .map(label_path)
                    .unwrap_or_default();
                let name = label.last().cloned().unwrap_or_default();
                pats.push(match field.child_rule("Pattern") {
                    Some(p) => self.lower_pattern(p)?,
                    None => Pat::Var(name),
                });
                labels.push(label);
            }
            let recs = self.records_with(&labels);
            let is_ref = labels == [["contents"]];
            let index = |r: &RecordDef, label: &[String]| {
                let name = label.last()?;
                r.fields.iter().position(|f| f == name)
            };
            return Ok(match recs.as_slice() {
                [] if is_ref && pats.len() == 1 => Pat::Ref(Box::new(pats.remove(0))),
                [] => self.unknown_pat("record pattern", sp),
                [rec] if !is_ref => {
                    let mut args = vec![Pat::Wild; rec.fields.len()];
                    for (label, pat) in labels.iter().zip(pats) {
                        if let Some(i) = index(rec, label) {
                            args[i] = if rec.mutable[i] {
                                Pat::Ref(Box::new(pat))
                            } else {
                                pat
                            };
                        }
                    }
                    Pat::Con {
                        ctor: rec.ctor.clone(),
                        tag: rec.tag,
                        args,
                    }
                }
                _ => Pat::Fields(
                    labels
                        .iter()
                        .zip(pats)
                        .map(|(label, pat)| FieldPat {
                            alts: recs
                                .iter()
                                .filter_map(|r| Some(r.field(index(r, label)?)))
                                .collect(),
                            cell: is_ref,
                            pat,
                        })
                        .collect(),
                ),
            });
        }
        // `[p1; p2]` is `p1 :: p2 :: []` (ADR 0064, for the patterns of the standard library).
        if let Some(sdp) = sp.child_rule("SimpleDelimitedPattern")
            && sdp.child_rule("LB").is_some()
        {
            let mut tail = Pat::Con {
                ctor: "Nil".to_owned(),
                tag: TAG_NIL,
                args: Vec::new(),
            };
            for p in sdp.child_rules("Pattern").into_iter().rev() {
                let head = self.lower_pattern(p)?;
                tail = Pat::Con {
                    ctor: "_Cons".to_owned(),
                    tag: TAG_CONS,
                    args: vec![head, tail],
                };
            }
            return Ok(tail);
        }
        if let Some([first, last]) = gate::char_range(sp) {
            if let (FrontendExpr::IntLit(a), FrontendExpr::IntLit(b)) =
                (&lower_constant(first)?.expr, &lower_constant(last)?.expr)
            {
                // Like OCaml, `'z'..'a'` is `'a'..'z'`.
                return Ok(Pat::IntRange(*a.min(b), *a.max(b)));
            }
            return Ok(self.unknown_pat("range pattern", sp));
        }
        if let Some(sc) = sp.child_rule("SignedConstant")
            && let Some(c) = sc.child_rule("Constant")
        {
            if let Some(bytes) = string_constant(c, self.latin1)? {
                let text = String::from_utf8(bytes);
                return Ok(text.map_or_else(|e| Pat::Bytes(e.into_bytes()), Pat::Str));
            }
            let te = lower_constant(c)?;
            return Ok(match &te.expr {
                FrontendExpr::IntLit(n) => Pat::Int(*n),
                FrontendExpr::BoolLit(b) => Pat::Bool(*b),
                FrontendExpr::FloatLit(f) => Pat::Float(*f),
                _ => self.unknown_pat("pattern", sp),
            });
        }
        if let Some(sc) = sp.child_rule("SignedConstant")
            && sc.child_rule("Constant").is_none()
        {
            let negative = sc.collect_text().trim_start().starts_with('-');
            if let Some(t) = find_first_token_kind(sc, "IntLit") {
                return Ok(Pat::Int(int_literal(t, negative)?));
            }
            if let Some(t) = find_first_token_kind(sc, "FloatLit") {
                let sign = if negative { "-" } else { "" };
                return Ok(Pat::Float(parse_ocaml_float_lit(&format!(
                    "{sign}{}",
                    t.text.trim()
                ))?));
            }
        }
        if let Some(mn) = sp.child_rule("ModuleName") {
            return Ok(Pat::Var(mn.collect_text().trim().to_owned()));
        }
        if let Some(cl) = sp.child_rule("ConstrLongident") {
            let short = short_ctor_name(&cl.collect_text());
            if short == "true" {
                return Ok(Pat::Bool(true));
            }
            if short == "false" {
                return Ok(Pat::Bool(false));
            }
            return self.ctor_pattern(cl, None, &Pat::Wild);
        }
        if let Some(vi) = sp.child_rule("ValIdent") {
            return Ok(Pat::Var(clean_val_ident(vi)));
        }
        // `M.[]` and `M.()`
        if sp.child_rule("LB").is_some() {
            return Ok(Pat::Con {
                ctor: "Nil".to_owned(),
                tag: TAG_NIL,
                args: Vec::new(),
            });
        }
        if sp.child_rule("LP").is_some() && !sp.has_token("module") {
            return Ok(Pat::Wild);
        }
        Ok(self.unknown_pat("pattern", sp))
    }

    /// `calls` is the body, when the type of a parameter may be read from its calls (ADR 0314).
    fn bind_fun_params(
        &mut self,
        fp: &CstNode,
        calls: Option<labels::ParamCalls<'_>>,
        env: &mut BTreeMap<String, Binding>,
        scope: &mut BTreeSet<String>,
    ) -> Result<PatParamBindings, String> {
        let mut pvars = Vec::new();
        let mut pat_params = Vec::new();
        let mut infos = self.read_labels(env, |r| r.params(fp, calls)).into_iter();
        for p in fp.child_rules("FunParam") {
            let Some(spp) = p.child_rule("SimpleParamPattern") else {
                continue;
            };
            let info = infos.next().expect("one for each parameter");
            let default = spp.child_rule("SeqExpr").map(|d| Rc::new(d.clone()));
            let mut direct_var: Option<String> = None;
            let pat_opt = if let Some(pat_n) = spp.child_rule("Pattern") {
                Some(self.lower_pattern(pat_n)?)
            } else if let Some(sp) = spp.child_rule("SimplePattern") {
                let p = self.lower_simple_pattern(sp)?;
                match p {
                    Pat::Var(v) => {
                        direct_var = Some(v);
                        None
                    }
                    Pat::Wild => None,
                    other => Some(other),
                }
            } else {
                None
            };
            if let Some(pat) = pat_opt {
                let pv = self.fresh.fresh("_p");
                scope.insert(pv.clone());
                pvars.push(pv.clone());
                let fail = self.match_failure(p.span.start);
                pat_params.push(PatParam {
                    var: pv,
                    default,
                    pat,
                    fail,
                    ty: info.ty,
                    types: info.vars,
                    package: spp
                        .child_rule("Pattern")
                        .or_else(|| spp.child_rule("SimplePattern"))
                        .cloned()
                        .map(Rc::new),
                });
            } else {
                let name = direct_var.unwrap_or_else(|| param_name(spp));
                let pv = self.fresh.fresh(&format!("_{}", clean_sym(&name)));
                // A default sees the parameters before it, and not those after it.
                let after_default = pat_params.iter().any(|p: &PatParam| p.default.is_some());
                if default.is_some() || after_default {
                    scope.insert(pv.clone());
                    pvars.push(pv.clone());
                    pat_params.push(PatParam {
                        var: pv,
                        default,
                        pat: Pat::Var(name),
                        fail: unit(),
                        ty: info.ty,
                        types: info.vars,
                        package: spp
                            .child_rule("Pattern")
                            .or_else(|| spp.child_rule("SimplePattern"))
                            .cloned()
                            .map(Rc::new),
                    });
                    continue;
                }
                self.note_local(&pv, info.vars.get(&name));
                if name.starts_with(|c: char| c.is_ascii_uppercase()) {
                    self.local_mod_vars.insert(name.clone(), pv.clone());
                }
                if let Some(node) = spp
                    .child_rule("Pattern")
                    .or_else(|| spp.child_rule("SimplePattern"))
                {
                    self.note_pattern_package(node, &name, &pv);
                }
                env.insert(
                    name,
                    Binding::Val {
                        var: pv.clone(),
                        is_float: false,
                    },
                );
                scope.insert(pv.clone());
                pvars.push(pv);
            }
        }
        Ok((pvars, pat_params))
    }

    /// The body of a local function whose parameters `head` binds.
    fn lower_local_fn_body(
        &mut self,
        sb: &CstNode,
        head: &LocalFnHead,
    ) -> Result<FrontendExpr, String> {
        self.wrap_param_patterns(&head.pat_params, &head.env, &head.scope, |s, env, scope| {
            if let Some(av) = &head.match_arg
                && let Some((cases, at)) = extract_function_match_cases(sb)
            {
                s.lower_match_cases(av, cases, at, env, scope)
                    .map(TypedExpr::scalar)
            } else if let Some(se) = sb
                .child_rule("FunBody")
                .and_then(|fb| fb.child_rule("SeqExpr"))
                .or_else(|| sb.child_rule("SeqExpr"))
            {
                let declared = sb.child_rule("TypeConstraint");
                let declared = declared.map(|tc| s.read_labels(env, |r| r.constraint(tc)));
                let declared = declared.unwrap_or(LabelType::Unknown);
                let e = s.lower_seq_expr(se, env, scope)?;
                s.use_declared(se, &declared, e, env, scope)
            } else {
                Ok(TypedExpr::scalar(unit()))
            }
        })
        .map(|t| t.expr)
    }

    fn wrap_param_patterns<F>(
        &mut self,
        pats: &[PatParam],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        build: F,
    ) -> Result<TypedExpr, String>
    where
        F: FnOnce(
            &mut Self,
            &BTreeMap<String, Binding>,
            &BTreeSet<String>,
        ) -> Result<TypedExpr, String>,
    {
        if pats.is_empty() {
            return build(self, env, scope);
        }
        let PatParam {
            var: sv,
            default,
            pat,
            fail,
            ty,
            types,
            package,
        } = pats[0].clone();
        if let Some(default) = default {
            let value = self.lower_seq_expr(&default, env, scope)?;
            let value = self.use_value(&default, &ty, value, env, scope)?;
            let (v, given) = (self.fresh.fresh("_d"), self.fresh.fresh("_dv"));
            let alt = |tag, name: &str, bindings, body| FrontendAlt {
                tag,
                ctor_name: name.to_owned(),
                bindings,
                body,
            };
            let alts = vec![
                alt(TAG_NONE, "None", Vec::new(), value.expr),
                alt(TAG_SOME, "Some", vec![given.clone()], var(&given)),
            ];
            let mut pats = pats.to_vec();
            pats[0].var.clone_from(&v);
            pats[0].default = None;
            let mut inside = scope.clone();
            inside.insert(v.clone());
            let body = self.wrap_param_patterns(&pats, env, &inside, build)?;
            let value = case_expr(var(sv), alts, None);
            return Ok(TypedExpr::scalar(let_in(v, value, body.expr)));
        }
        let rest = &pats[1..];
        let err_slot: RefCell<Option<String>> = RefCell::new(None);
        let sub_ctors: RefCell<Vec<CtorEntry>> = RefCell::new(Vec::new());
        let sub_funcs: RefCell<Vec<FrontendFunc>> = RefCell::new(Vec::new());
        let tmpl = self.snapshot();
        let mut build_opt = Some(build);
        let body_fn =
            |p_env: &BTreeMap<String, String>, p_scope: &BTreeSet<String>, fr: &mut Fresh| {
                tmpl.note_pattern(&types, p_env);
                let mut env2 = env.clone();
                for (k, v) in p_env {
                    env2.insert(
                        k.clone(),
                        Binding::Val {
                            var: v.clone(),
                            is_float: false,
                        },
                    );
                }
                let mut sub = LowerCtx {
                    fresh: fr.clone(),
                    ..tmpl.snapshot()
                };
                for (k, v) in p_env {
                    if k.starts_with(|c: char| c.is_ascii_uppercase()) {
                        sub.local_mod_vars.insert(k.clone(), v.clone());
                    }
                }
                if let Some(node) = package.as_deref() {
                    sub.note_bound_package(node, p_env);
                }
                let b = build_opt.take().expect("param pattern arm called once");
                let res = sub
                    .wrap_param_patterns(rest, &env2, p_scope, b)
                    .map(|t| t.expr)
                    .unwrap_or_else(|e| {
                        err_slot.borrow_mut().get_or_insert(e);
                        unit()
                    });
                *fr = sub.fresh;
                sub_ctors.borrow_mut().extend(sub.ctors.ctors);
                sub_funcs.borrow_mut().extend(sub.funcs);
                res
            };
        let arm: PatArm<'_> = (pat, None, Box::new(body_fn));
        let empty = BTreeMap::new();
        let compiled = compile_pat_arms_or(&sv, vec![arm], fail, &empty, scope, &mut self.fresh);
        self.merge_ctors(sub_ctors.into_inner());
        self.funcs.extend(sub_funcs.into_inner());
        if let Some(e) = err_slot.into_inner() {
            return Err(e);
        }
        Ok(TypedExpr::scalar(compiled))
    }

    fn lift_closure(
        &mut self,
        params: Vec<String>,
        body: FrontendExpr,
        outer_scope: &BTreeSet<String>,
    ) -> FrontendExpr {
        let bound: BTreeSet<String> = params.iter().cloned().collect();
        let mut fvs = BTreeSet::new();
        collect_free_vars(&body, &bound, &mut fvs);
        let caps: Vec<String> = fvs
            .into_iter()
            .filter(|v| outer_scope.contains(v))
            .collect();
        let lam_name = self.fresh.fresh("_lam");
        let mut full_params = caps.clone();
        full_params.extend(params);
        self.funcs
            .push(simple_fn(&lam_name, false, full_params, body));
        mimoid_lang_common::ir::closure(lam_name, caps.into_iter().map(var).collect())
    }
}

/// Whether `e` of `lazy e` is a variable or a function: OCaml computes it at once, so
/// `Lazy.is_val` is true.
fn is_ready(e: &CstNode) -> bool {
    match e.kind.as_str() {
        "ValLongident" => true,
        "OpenExpr" => e.has_token("fun") || e.has_token("function"),
        _ => {
            let is_paren = |c: &&CstNode| matches!(c.kind.as_str(), "LP" | "RP" | "Attribute");
            let mut parts = e.children.iter().filter(|c| !is_paren(c));
            parts.next().is_some_and(is_ready) && parts.next().is_none()
        }
    }
}

/// `body` after `lets`, which are computed in order.
fn with_lets(lets: Vec<(String, FrontendExpr)>, body: FrontendExpr) -> FrontendExpr {
    lets.into_iter()
        .rev()
        .fold(body, |body, (v, e)| let_in(v, e, body))
}

/// Whether building the value again gives the same value for no more work (ADR 0285).
fn is_constant(e: &FrontendExpr) -> bool {
    match e {
        FrontendExpr::IntLit(_)
        | FrontendExpr::BoolLit(_)
        | FrontendExpr::FloatLit(_)
        | FrontendExpr::StrLit(_)
        | FrontendExpr::UnitLit => true,
        FrontendExpr::Prim {
            op: PrimOp::Neg | PrimOp::FNeg,
            args,
            ..
        } => args.iter().all(is_constant),
        FrontendExpr::MakeCon { fields, .. } => fields.is_empty(),
        FrontendExpr::Closure { captures, .. } => captures.is_empty(),
        _ => false,
    }
}

/// The names that the bindings of a top-level `let` define, in source order: each with the start
/// of the name and the arity.
fn let_names(lbn: &CstNode) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    for b in let_binding_bodies(lbn) {
        if let Some(vi) = b.child_rule("ValIdent") {
            let arity = b.child_rule("StrictBinding").map_or(0, count_strict_arity);
            out.push((clean_val_ident(vi), vi.span.start.offset, arity));
        } else if let Some(pat) = b
            .child_rule("Pattern")
            .or_else(|| b.child_rule("SimplePattern"))
        {
            out.extend(pattern_names(pat).into_iter().map(|(n, at)| (n, at, 0)));
        }
    }
    out
}

/// The variables of a pattern, each once, with the start of the name.
fn pattern_names(pat: &CstNode) -> Vec<(String, usize)> {
    fn go(node: &CstNode, out: &mut Vec<(String, usize)>) {
        let name = match node.kind.as_str() {
            "CoreType" | "ModuleType" => return,
            "ValIdent" => Some((clean_val_ident(node), node.span.start.offset)),
            // `{ x }` is `{ x = x }`.
            "RecordPatField" if node.child_rule("Pattern").is_none() => node
                .child_rule("LabelLongident")
                .map(|l| (short_ctor_name(&l.collect_text()), l.span.start.offset)),
            _ => {
                node.children.iter().for_each(|c| go(c, out));
                None
            }
        };
        if let Some(name) = name
            && !out.iter().any(|(n, _)| *n == name.0)
        {
            out.push(name);
        }
    }
    let mut out = Vec::new();
    go(pat, &mut out);
    out
}

/// The `LetBindingBody`s of `let .. and ..`, in source order.
pub(crate) fn let_binding_bodies(lbn: &CstNode) -> Vec<&CstNode> {
    lbn.child_rule("LetBindingBody")
        .into_iter()
        .chain(
            lbn.child_rules("AndLetBinding")
                .into_iter()
                .filter_map(|ab| ab.child_rule("LetBindingBody")),
        )
        .collect()
}

pub(crate) fn extract_function_match_cases(sb: &CstNode) -> Option<(&CstNode, Pos)> {
    if let Some(fb) = sb.child_rule("FunBody")
        && let Some(mc) = fb.child_rule("MatchCases")
    {
        return Some((mc, fb.span.start));
    }
    if let Some(se) = sb.child_rule("SeqExpr")
        && se.child_rule("SeqExpr").is_none()
        && let Some(e) = se.child_rule("Expr")
        && let Some(te) = e.child_rule("TupleExpr")
        && let Some(ore) = te.child_rule("OrExpr")
        && let Some(ande) = ore.child_rule("AndExpr")
        && let Some(cmpe) = ande.child_rule("CmpExpr")
        && let Some(conce) = cmpe.child_rule("ConcatExpr")
        && let Some(conse) = conce.child_rule("ConsExpr")
        && let Some(adde) = conse.child_rule("AddExpr")
        && let Some(mule) = adde.child_rule("MulExpr")
        && let Some(powe) = mule.child_rule("PowExpr")
        && let Some(une) = powe.child_rule("UnaryExpr")
        && let Some(ae) = une.child_rule("AppExpr")
        && let Some(ac) = ae.child_rule("AppCore")
        && let Some(oe) = ac.child_rule("OpenExpr")
        && oe.has_token("function")
    {
        return Some((oe.child_rule("MatchCases")?, oe.span.start));
    }
    None
}

fn count_strict_arity(sb: &CstNode) -> usize {
    let fp_cnt = sb
        .child_rule("FunParams")
        .map(|fp| extract_fun_params(fp).len())
        .unwrap_or(0);
    let extra = usize::from(extract_function_match_cases(sb).is_some());
    fp_cnt + extra
}

/// The name of a value: the text of the identifier, an operator in parentheses without its
/// spaces (`( + )` and `(+)` are the same name).
pub(crate) fn clean_val_ident(vi: &CstNode) -> String {
    canonical_val_name(&vi.collect_text())
}

fn canonical_val_name(text: &str) -> String {
    let t = text.trim();
    if t.starts_with('(') {
        t.chars().filter(|c| !c.is_whitespace()).collect()
    } else {
        t.to_owned()
    }
}

/// The path of a `ValLongident`: the module path, then the value name.
pub(crate) fn val_longident_path(vl: &CstNode) -> Vec<String> {
    let mut path: Vec<String> = vl
        .child_rule("ModLongident")
        .map(|ml| {
            ml.collect_text()
                .trim()
                .split('.')
                .map(|p| p.trim().to_owned())
                .collect()
        })
        .unwrap_or_default();
    match vl.child_rule("ValIdent") {
        Some(vi) => path.push(clean_val_ident(vi)),
        None => path.push(vl.collect_text().trim().to_owned()),
    }
    path
}

/// The constructors of the types the compiler predefines (`list`, `option`, `bool`, `unit`),
/// which the lowering builds with fixed tags: a type that exports them again does not
/// define them (ADR 0064).
/// Whether `lsi` declares exceptions or constructors with `+=`.
fn has_exceptions(lsi: &CstNode) -> bool {
    ["SigExceptionDecl", "StrExceptionDecl", "StrTypeExtension"]
        .iter()
        .any(|kind| lsi.child_rule(kind).is_some())
}

/// The keys of the `mutable` fields of all record types in `cst` (ADR 0311).
fn cell_keys(cst: &CstNode) -> Vec<String> {
    let mut out = Vec::new();
    for decls in cst.find_all("LabelDecls") {
        let named = |d: &CstNode| Some(d.child_rule("Lid")?.collect_text().trim().to_owned());
        let decls = decls.child_rules("LabelDecl");
        let mut fields: Vec<String> = decls.iter().filter_map(|d| named(d)).collect();
        fields.sort();
        let (ctor, _) = record(&fields);
        let cells = decls.iter().filter(|d| d.has_token("mutable"));
        out.extend(cells.filter_map(|d| Some(ctors::cell_key(&ctor, &named(d)?))));
    }
    out
}

/// The tag and the symbol of a tuple of `n` parts.
pub(crate) fn tuple_key(n: usize) -> (u32, String) {
    let name = format!("_Tuple{n}");
    let tag = match n {
        2 => TAG_TUPLE2,
        3 => TAG_TUPLE3,
        4 => TAG_TUPLE4,
        _ => ctor_hash(&name),
    };
    (tag, name)
}

/// The arity of a `ConstructorDecl`.
fn constructor_decl_arity(cd: &CstNode) -> usize {
    cd.child_rule("GeneralizedArgs")
        .and_then(|ga| ga.child_rule("ConstructorArguments"))
        .map(|ca| ca.child_rules("AtomicType").len().max(1))
        .unwrap_or(0)
}

fn short_ctor_name(s: &str) -> String {
    s.trim().rsplit('.').next().unwrap_or(s.trim()).to_owned()
}

/// The names of the parameters of a function, one for each parameter other than `(type a)`.
fn extract_fun_params(fp: &CstNode) -> Vec<String> {
    fp.child_rules("FunParam")
        .into_iter()
        .filter_map(|p| p.child_rule("SimpleParamPattern"))
        .map(param_name)
        .collect()
}

fn param_name(spp: &CstNode) -> String {
    let wild = || "_".to_owned();
    if let Some(sp) = spp.child_rule("SimplePattern") {
        let txt = sp.collect_text();
        let tr = txt.trim();
        if tr == "()" || tr == "_" {
            wild()
        } else if let Some(vi) = sp.child_rule("ValIdent") {
            clean_val_ident(vi)
        } else if let Some(tok) = find_first_token_kind(sp, "LidTok") {
            tok.text.clone()
        } else {
            wild()
        }
    } else if let Some(l) = spp.child_rule("Lid") {
        l.collect_text().trim().to_owned()
    } else if let Some(pv) = spp.child_rule("PatternVar") {
        pv.child_rule("Lid")
            .map_or_else(wild, |l| l.collect_text().trim().to_owned())
    } else if let Some(pat) = spp.child_rule("Pattern") {
        pat.find_first("ValIdent")
            .map_or_else(wild, clean_val_ident)
    } else {
        wild()
    }
}

/// The pattern on the left side of a `let` that is not a name.
fn binding_pattern(body: &CstNode) -> Option<&CstNode> {
    body.child_rule("Pattern")
        .or_else(|| body.child_rule("SimplePattern"))
}

/// Whether OCaml reads a part of the pattern `node` as a constructor, such as `Some`, `[]`, `::`
/// and `()`.
fn has_constructor(node: &CstNode) -> bool {
    let is_constructor = match node.kind.as_str() {
        "ConstrLongident" => true,
        "ColonColon" | "LB" => true,
        "SimplePattern" => {
            node.child_rule("LP").is_some()
                && node.child_rule("Pattern").is_none()
                && !node.has_token("module")
        }
        "CoreType" | "Attribute" | "LabelLongident" | "ModLongident" => return false,
        _ => false,
    };
    is_constructor || node.children.iter().any(has_constructor)
}

/// The only rule under `node`, when nothing but attributes stands next to it.
pub(crate) fn only_rule(node: &CstNode) -> Option<&CstNode> {
    let mut parts = node.children.iter().filter(|c| c.kind != "Attribute");
    let only = parts.next().filter(|c| !c.is_token)?;
    parts.next().is_none().then_some(only)
}

/// The start of the pattern `node`. OCaml leaves out the parentheses of `(p : t)`.
fn pattern_start(node: &CstNode) -> Pos {
    let inner = if node.kind == "SimplePattern" && node.child_rule("CoreType").is_some() {
        node.child_rule("Pattern")
    } else {
        only_rule(node)
    };
    inner.map_or(node.span.start, pattern_start)
}

/// The expression with a keyword, such as `match`, that is all of what the parentheses or the
/// `begin` and `end` of `atom` hold.
fn in_parens(atom: &CstNode) -> Option<&CstNode> {
    let has_only_parens = ["TypeConstraint", "ModLongident", "PrefixOpTok", "Bang"]
        .iter()
        .all(|other| atom.child_rule(other).is_none());
    let content = atom.child_rule("SeqExpr").filter(|_| has_only_parens)?;
    std::iter::successors(Some(content), |e| {
        if e.kind == "SimpleAtom" {
            e.child_rule("SeqExpr").and_then(|_| in_parens(e))
        } else {
            only_rule(e)
        }
    })
    .find(|e| e.kind == "OpenExpr")
}

fn unwrap_simple_parens_seq(se: &CstNode) -> &CstNode {
    if let Some(sd) = se.child_rule("SimpleDot")
        && let Some(sa) = sd.child_rule("SimpleAtom")
        && let Some(inner_seq) = sa.child_rule("SeqExpr")
        && let Some(e) = inner_seq.child_rule("Expr")
    {
        return e;
    }
    se
}

pub(crate) fn simple_expr_path(se: &CstNode) -> Option<Vec<String>> {
    let sd = se.child_rule("SimpleDot")?;
    let sa = sd.child_rule("SimpleAtom")?;
    let vl = sa.child_rule("ValLongident")?;
    Some(val_longident_path(vl))
}

/// The pattern of an arm, and the `MatchCase` it belongs to.
pub(crate) type Case<'a> = (&'a CstNode, &'a CstNode);

pub(crate) fn whole_cases(cases: &CstNode) -> Vec<Case<'_>> {
    cases
        .child_rules("MatchCase")
        .into_iter()
        .map(|mc| (mc.child_rule("Pattern").unwrap(), mc))
        .collect()
}

/// The value cases and the exception cases of a `match`, each in the order written. A case
/// whose pattern joins both kinds with `|` is in both (ADR 0278).
fn split_exception_cases(cases: &CstNode) -> (Vec<Case<'_>>, Vec<Case<'_>>) {
    let (mut values, mut raised) = (Vec::new(), Vec::new());
    for (pat, mc) in whole_cases(cases) {
        let (v, r) = split_exceptions(pat);
        values.extend(v.into_iter().map(|p| (p, mc)));
        raised.extend(
            r.into_iter()
                .filter_map(|p| Some((p.child_rule("PatGen")?, mc))),
        );
    }
    (values, raised)
}

/// The outermost alternatives of `p`: the patterns of values, and the `exception p` nodes.
pub(crate) fn split_exceptions(p: &CstNode) -> (Vec<&CstNode>, Vec<&CstNode>) {
    let one = |kind: &str| p.child_rule(kind).into_iter().collect::<Vec<_>>();
    let parts = match p.kind.as_str() {
        "Pattern" if p.child_rule("PatTuple").is_some() || p.child_rule("Attribute").is_some() => {
            let mut parts = one("Pattern");
            parts.extend(p.child_rule("PatTuple"));
            parts
        }
        "PatTuple" => one("PatCons"),
        "PatCons" if p.child_rule("PatCons").is_none() => one("PatGen"),
        "PatGen" if p.has_token("exception") => return (Vec::new(), vec![p]),
        "PatGen" if p.child_rule("ConstrLongident").is_none() => one("SimplePattern"),
        "SimplePattern"
            if p.child_rule("CoreType").is_none() && p.child_rule("ModLongident").is_none() =>
        {
            one("Pattern")
        }
        _ => Vec::new(),
    };
    let (mut values, mut raised) = (Vec::new(), Vec::new());
    for part in parts {
        let (v, r) = split_exceptions(part);
        values.extend(v);
        raised.extend(r);
    }
    if raised.is_empty() {
        values = vec![p];
    }
    (values, raised)
}

/// The parts of `M.N.label`.
pub(crate) fn label_path(label: &CstNode) -> Vec<String> {
    let text = label.collect_text();
    text.split('.').map(|p| p.trim().to_owned()).collect()
}

/// The bytes of a string constant. In a file read as Latin-1, a character from U+0080 to U+00FF
/// is the original byte (ADR 0059).
fn string_constant(c: &CstNode, latin1: bool) -> Result<Option<Vec<u8>>, String> {
    if c.children.iter().any(|t| t.kind == "QuotedStringTok") {
        let t = c.collect_text();
        let t = t.trim();
        let bar = t.find('|').unwrap_or(0);
        let text = &t[bar + 1..t.len() - bar - 1];
        return Ok(Some(escape::bytes(text, latin1)));
    }
    let Some(tok) = find_first_token_kind(c, "StringLit") else {
        return Ok(None);
    };
    let inner = tok
        .text
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(&tok.text);
    escape::ocaml(inner, latin1)
        .map(Some)
        .map_err(|e| escape::at(tok, &e))
}

fn lower_constant(c: &CstNode) -> Result<TypedExpr, String> {
    if let Some(tok) = find_first_token_kind(c, "CharLit") {
        let inner = tok
            .text
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .unwrap_or("");
        let code = match inner.strip_prefix('\\') {
            Some(_) => {
                let bytes = escape::ocaml(inner, true).map_err(|e| escape::at(tok, &e))?;
                match bytes[..] {
                    [b] if !inner.starts_with("\\u") => i64::from(b),
                    // OCaml keeps an unknown escape only in a string.
                    _ => return Err(escape::at(tok, &format!("invalid escape `{inner}`"))),
                }
            }
            // A line end in the source is one character.
            None if inner.ends_with('\n') => 10,
            None => inner.chars().next().map_or(0, |ch| ch as i64),
        };
        return Ok(TypedExpr::scalar(int(code)));
    }
    if let Some(tok) = find_first_token_kind(c, "FloatLit") {
        let v = parse_ocaml_float_lit(&tok.text)?;
        return Ok(TypedExpr::float(float_lit(v)));
    }
    if let Some(tok) = find_first_token_kind(c, "IntLit") {
        return Ok(TypedExpr::scalar(int(int_literal(tok, false)?)));
    }
    Err(escape::at(c, &format!("unsupported literal `{}`", c.kind)))
}

/// The value of an integer literal, after a minus sign when `negative`.
fn int_literal(tok: &CstNode, negative: bool) -> Result<i64, String> {
    let sign = if negative { "-" } else { "" };
    numbers::literal(&format!("{sign}{}", tok.text.trim())).map_err(|e| escape::at(tok, &e))
}

fn static_text(inner: &str) -> Option<String> {
    String::from_utf8(escape::ocaml(inner, false).ok()?).ok()
}

fn extract_static_format_rhs(se: &CstNode) -> Option<String> {
    let txt = se.collect_text();
    let trimmed = txt.trim();
    if let Some(rest) = trimmed.strip_prefix("format_of_string") {
        let rest = rest.trim();
        if rest.starts_with('"') && rest.ends_with('"') && rest.len() >= 2 {
            return static_text(&rest[1..rest.len() - 1]);
        }
    }
    if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        return static_text(&trimmed[1..trimmed.len() - 1]);
    }
    None
}

/// A floating point literal. A hexadecimal one is rounded as OCaml 5.5.2 does: the first 15
/// digits, with the last bit set if a digit after them is not zero, go to the nearest number,
/// and scaling to a subnormal number rounds again (ADR 0227).
#[doc(hidden)]
pub fn parse_ocaml_float_lit(raw: &str) -> Result<f64, String> {
    let clean: String = raw.trim().chars().filter(|ch| *ch != '_').collect();
    let (neg, rest) = if let Some(r) = clean.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = clean.strip_prefix('+') {
        (false, r)
    } else {
        (false, clean.as_str())
    };
    let Some(hex) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) else {
        return clean
            .parse::<f64>()
            .map_err(|e| format!("bad OCaml float '{raw}': {e}"));
    };
    let hex = read_hex_float(hex).ok_or_else(|| format!("bad OCaml float '{raw}'"))?;
    let zeros = hex.digits.iter().take_while(|d| **d == 0).count();
    let digits = &hex.digits[zeros..];
    let (kept, dropped) = digits.split_at(digits.len().min(15));
    let m = kept.iter().fold(0_u64, |m, d| (m << 4) | u64::from(*d));
    let sticky = u64::from(dropped.iter().any(|d| *d != 0));
    let v = ldexp((m | sticky) as f64, hex.e + 4 * dropped.len() as i64);
    Ok(if neg { -v } else { v })
}

pub(crate) fn find_first_token_kind<'a>(n: &'a CstNode, kind: &str) -> Option<&'a CstNode> {
    if n.is_token && n.kind == kind {
        return Some(n);
    }
    for ch in &n.children {
        if let Some(hit) = find_first_token_kind(ch, kind) {
            return Some(hit);
        }
    }
    None
}

/// The strings of `parts`, joined.
fn concat(parts: Vec<FrontendExpr>) -> FrontendExpr {
    parts
        .into_iter()
        .reduce(|all, part| prim(PrimOp::Append, vec![all, part]))
        .unwrap_or_else(|| str_lit(""))
}

/// The string that `conv` makes from the values that `next` returns, with the functions of
/// `src/mimoid_printf.ml` (ADR 0256).
fn converted(conv: &Conversion, next: &mut impl FnMut() -> FrontendExpr) -> FrontendExpr {
    let call = |name: &str, args| app(format!("{}__{name}", stdlib::PRINTF), args);
    let symbol = |c: char| int(i64::from(u32::from(c)));
    let number = |n: u64| int(i64::try_from(n).unwrap_or(i64::MAX));
    let width = match conv.padding {
        Padding::None => None,
        Padding::Literal { side, width } => Some((side, number(width))),
        Padding::Argument { side } => Some((side, next())),
    };
    let precision = match conv.precision {
        Precision::None => None,
        Precision::Literal(n) => Some(number(n)),
        Precision::Argument => Some(next()),
    };
    let value = next();
    let sign = symbol(match conv.sign {
        Sign::Minus => '-',
        Sign::Plus => '+',
        Sign::Space => ' ',
    });
    let s = match conv.kind {
        ConversionKind::Int { symbol: 'd', .. } if conv.sign == Sign::Minus && !conv.alternate => {
            prim(PrimOp::IntToStr, vec![value])
        }
        ConversionKind::Int { symbol: c, bits } => call(
            match bits {
                32 => "convert_int32",
                64 => "convert_int64",
                _ => "convert_int",
            },
            vec![symbol(c), sign, bool_lit(conv.alternate), value],
        ),
        ConversionKind::Float { symbol: c } => {
            let (c, default) = match c {
                'F' if conv.alternate => ('C', -6),
                'F' => ('F', 12),
                'h' | 'H' => (c, -6),
                _ => (c, 6),
            };
            let precision = precision.clone().unwrap_or_else(|| int(default));
            call("convert_float", vec![symbol(c), sign, precision, value])
        }
        ConversionKind::Str => value,
        ConversionKind::CamlStr => call("string_to_caml_string", vec![value]),
        ConversionKind::Char => call("char_string", vec![value]),
        ConversionKind::CamlChar => call("format_caml_char", vec![value]),
        ConversionKind::Bool => if_else(value, str_lit("true"), str_lit("false")),
        ConversionKind::Custom | ConversionKind::Continuation => value,
    };
    let s = match (conv.kind, precision) {
        (ConversionKind::Int { .. }, Some(p)) => call("fix_int_precision", vec![p, s]),
        _ => s,
    };
    match width {
        None => s,
        Some((side, width)) => {
            let name = match side {
                Side::Left => "pad_left",
                Side::Right => "pad_right",
                Side::Zeros => "pad_zeros",
            };
            call(name, vec![width, s])
        }
    }
}
