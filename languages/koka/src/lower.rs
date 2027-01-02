//! CST -> `FrontendCoreModule` lowering for Koka 3 via `libpeghs` (`Koka.hpeg`).

use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendHandler, FrontendValType,
    HandlerKind, IntKind, PrimOp,
};
use mimoid_lang_common::ast_kit::{
    Pat, PatArm, collect_free_vars, compile_pat_arms_or, fold_infix,
};
use mimoid_lang_common::cli::{ModuleFrontend, SourceText};
use mimoid_lang_common::early_return;
use mimoid_lang_common::escape;
use mimoid_lang_common::hex_float::{ldexp, read_hex_float};
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, case_expr, clean_sym, ctor_hash, float_lit, handle_expr,
    if_else, int, let_in, make_con, make_mimoid_entry, make_module, perform, prim, prim_of_kind,
    resume_expr, rt_host_effect, rt_putstr, simple_fn, str_lit, stub_extern_func, throw_expr,
    try_catch, unit, unsupported, var, while_loop,
};
use mimoid_lang_common::names::{
    ExportedName, ModuleEntry, ModuleInterface, ModulePath, NameEnv, NameKind, generated_symbol,
    qualified_symbol,
};
use mimoid_lang_common::peghs::{
    CstNode, PeghsGrammar, Pos, unknown_module, unresolved_name, unsupported_declaration,
    unsupported_expression, unsupported_pattern,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;

use crate::exact;
use crate::externs;
use crate::stdlib::{self, LibModule};
use crate::typeck::{self, Arg, ImplicitVal, Plan};
use mimoid_lang_common::types::Ty;

pub(crate) mod handler;
pub(crate) mod mask;
mod operator_section;
mod unmatched;
pub(crate) use handler::{clause_block, handler_ops};
use unmatched::Places;

pub(crate) const KOKA_GRAMMAR: &str = include_str!("../grammar/Koka.hpeg");
const KOKA_TRIVIA: &[&str] = &[
    "Spaces",
    "Newline",
    "LineComment",
    "BlockComment",
    "LineDirective",
];

const TAG_NIL: u32 = 100;
const TAG_CONS: u32 = 101;
const TAG_NONE: u32 = 102;
const TAG_SOME: u32 = 103;
const TAG_TUPLE2: u32 = 104;
const TAG_TUPLE3: u32 = 105;
const TAG_TUPLE4: u32 = 106;
const TAG_TUPLE5: u32 = 107;

/// The functions the lowering matches by name (ADR 0052 resolution step 5): the resumptions
/// of a handler clause. Every other function comes from the standard library (ADR 0058).
const BUILTIN_FNS: &[&str] = &["resume", "resume-shallow"];

/// The builtin constructors: unqualified names with fixed tags (ADR 0052 `I2`).
fn builtin_ctor(name: &str) -> Option<(u32, usize)> {
    match name {
        "Nil" => Some((TAG_NIL, 0)),
        "Cons" => Some((TAG_CONS, 2)),
        "Nothing" => Some((TAG_NONE, 0)),
        "Just" => Some((TAG_SOME, 1)),
        _ => None,
    }
}

/// Koka's standard library is every module under `std/`. An `import` of such a module that
/// neither an input nor the embedded library defines is skipped (ADR 0052, ADR 0058).
pub(crate) fn is_stdlib_module(path: &ModulePath) -> bool {
    path.0.first().is_some_and(|c| c == "std")
}

fn grammar() -> Result<&'static PeghsGrammar, String> {
    static GRAMMAR: OnceLock<PeghsGrammar> = OnceLock::new();
    if let Some(g) = GRAMMAR.get() {
        return Ok(g);
    }
    let loaded = PeghsGrammar::load(KOKA_GRAMMAR, None)?;
    let _ = GRAMMAR.set(loaded);
    GRAMMAR
        .get()
        .ok_or_else(|| "failed to cache Koka grammar".to_owned())
}

pub fn dump_cst(source: &str) -> Result<String, String> {
    let out = grammar()?.parse_cst(source, KOKA_TRIVIA)?;
    Ok(out.cst.debug_tree(8))
}

/// The Koka frontend for the two-phase CLI driver (ADR 0052).
pub const FRONTEND: ModuleFrontend = ModuleFrontend {
    parse: |src| parse(&src.text),
    collect_interface: |src, cst, idx| collect_interface(&src.path, cst, idx),
    compile_source: |src, cst, idx, is_entry, env| {
        compile_source(&src.path, cst, idx, is_entry, env)
    },
    dump_cst,
    compile_library: Some(compile_library),
    infer: None,
};

pub fn parse(source: &str) -> Result<CstNode, String> {
    parse_tree(source).map(expand_sections)
}

/// The tree of `source` as the grammar gives it, before the operator sections are expanded.
///
/// # Errors
/// If the grammar does not accept `source`.
pub fn parse_tree(source: &str) -> Result<CstNode, String> {
    Ok(grammar()?.parse_cst(source, KOKA_TRIVIA)?.cst)
}

/// The tree that the lowering reads, from one that the grammar gave.
pub(crate) fn expand_sections(mut root: CstNode) -> CstNode {
    operator_section::expand(&mut root);
    root
}

const CONTEXT_WILDCARD_HOLE: &str = "ContextWildcardHole";

/// Return the frontend corresponding to a verified reference compiler (ADR 0371).
pub fn frontend_for_reference(version: &str) -> Result<ModuleFrontend, String> {
    match version {
        // Official Koka v3.1.3 macOS arm64 archive:
        // SHA-256 7864893d2bcb72c2cb3aaa82589d7d261f91aa7e4f549279cda1244e34d7cc30.
        "3.1.3" => Ok(ModuleFrontend {
            parse: |source| parse_context_wildcards(&source.text),
            dump_cst: |source| Ok(parse_context_wildcards(source)?.debug_tree(8)),
            ..FRONTEND
        }),
        _ => Err(format!(
            "no verified Koka syntax profile for reference version `{version}`"
        )),
    }
}

fn parse_context_wildcards(source: &str) -> Result<CstNode, String> {
    let mut root = parse(source)?;
    mark_context_wildcards(&mut root, false);
    Ok(root)
}

fn mark_context_wildcards(node: &mut CstNode, inside_context: bool) {
    let starts_context = matches!(node.kind.as_str(), "Atom" | "Indexer") && node.has_token("ctx");
    for child in &mut node.children {
        if inside_context && node.kind == "Atom" && child.is_token && child.text == "_" {
            child.kind = CONTEXT_WILDCARD_HOLE.to_owned();
        } else {
            let in_body = starts_context && child.kind == "NtlExpr";
            mark_context_wildcards(child, inside_context || in_body);
        }
    }
}

pub(crate) fn is_context_hole(node: &CstNode) -> bool {
    node.is_token && (node.text == "hole" || node.kind == CONTEXT_WILDCARD_HOLE)
}

/// The full module name (ADR 0052, ADR 0075): when an input has directories and its declared
/// header (or file stem) is a strict suffix of its file path, use the path components so
/// package-relative imports and identically named short headers in separate directories never
/// collide; standard-library modules and header overrides without matching dirs stay unchanged.
fn module_path(path: &Path, root: &CstNode) -> ModulePath {
    let declared = declared_module_name(root).unwrap_or_else(|| {
        ModulePath::from_dotted(
            &path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        )
    });
    if is_stdlib_module(&declared) {
        return declared;
    }
    let parts = file_module_parts(path);
    if parts.len() > 1 && parts.len() > declared.0.len() && parts.ends_with(&declared.0) {
        ModulePath(parts)
    } else {
        declared
    }
}

fn declared_module_name(root: &CstNode) -> Option<ModulePath> {
    root.child_rule("ModuleHead")
        .and_then(|mh| mh.child_rule("ModulePathTok"))
        .map(|mp| ModulePath::from_dotted(mp.collect_text().trim()))
}

fn file_module_parts(path: &Path) -> Vec<String> {
    let mut parts: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if let Some(last) = parts.last_mut()
        && let Some(stem) = Path::new(last.as_str()).file_stem()
    {
        *last = stem.to_string_lossy().into_owned();
    }
    parts.into_iter().filter(|p| !p.is_empty()).collect()
}

/// `pub` and `public` export a declaration; no visibility and `private` do not.
pub(crate) fn default_pub(root: &CstNode) -> bool {
    root.child_rule("ModuleHead").is_none()
}

pub(crate) fn is_pub_in(decl: &CstNode, default: bool) -> bool {
    decl.child_rule("Visibility")
        .map_or(default, |v| v.collect_text().trim() != "private")
}

fn is_pub(decl: &CstNode) -> bool {
    is_pub_in(decl, false)
}

pub(crate) fn top_decls(root: &CstNode) -> Vec<&CstNode> {
    root.child_rule("ProgramBody")
        .map(|pb| pb.find_all("TopDecl"))
        .unwrap_or_default()
}

/// The names one file defines in `module`. Functions, `val`s, `extern`s, field accessors and
/// constructors are qualified by the module path; effect operations are recorded as
/// `NameKind::Value` whose symbol is the qualified operation label used by `perform` and the
/// handlers. A `val` is a function of no parameters (ADR 0058).
fn declared_names(root: &CstNode, module: &ModulePath) -> Vec<ExportedName> {
    let default = default_pub(root);
    let mut out = Vec::new();
    let mut syms = SymGen::default();
    let mut func = |name: String, arity: usize, public: bool| {
        out.push(ExportedName {
            symbol: syms.sym(module, &name).1,
            name,
            kind: NameKind::Function { arity },
            public,
        });
    };
    for td in top_decls(root) {
        if let Some(pd) = td.child_rule("PureDecl") {
            if let Some(fd) = pd.child_rule("FunDecl")
                && let Some(qi) = fd.child_rule("QIdentifier")
            {
                let arity = fd
                    .child_rule("FunDef")
                    .and_then(|d| d.child_rule("Parameters"))
                    .map(|p| extract_koka_params(p).len())
                    .unwrap_or(0);
                func(
                    qi.collect_text().trim().to_owned(),
                    arity,
                    is_pub_in(pd, default),
                );
            } else if let Some(qi) = pd
                .child_rule("ValDecl")
                .and_then(|vd| vd.child_rule("Binder"))
                .and_then(|b| b.child_rule("QIdentifier"))
            {
                func(
                    qi.collect_text().trim().to_owned(),
                    0,
                    is_pub_in(pd, default),
                );
            }
        } else if let Some(ed) = td.child_rule("ExternDecl")
            && let Some(qi) = ed.child_rule("QIdentifier")
        {
            func(
                qi.collect_text().trim().to_owned(),
                extern_arity(ed),
                is_pub_in(ed, default),
            );
        }
    }
    for c in ctor_decls(root).iter().filter(|c| c.single) {
        for f in &c.fields {
            if let Some(name) = field_name(f) {
                let accessor_public = c.type_pub || is_pub(f);
                func(accessor_name(&c.type_name, &name), 1, accessor_public);
            }
        }
        if !c.fields.is_empty() {
            func(
                accessor_name(&c.type_name, COPY_NAME),
                c.fields.len() + 1,
                c.public,
            );
        }
    }
    for sf in shared_fields(root) {
        func(accessor_name(&sf.type_name, &sf.name), 1, sf.public);
    }
    drop(func);
    for c in ctor_decls(root).iter().filter(|c| !c.single) {
        let tname = tester_name(&c.name);
        if !syms.contains(&tname) {
            let symbol = syms.sym(module, &tname).1;
            out.push(ExportedName {
                symbol: symbol.clone(),
                name: tname,
                kind: NameKind::Function { arity: 1 },
                public: c.public && c.type_pub,
            });
            let (ctor_sym, tag) = ctor_symbol(module, &c.name);
            out.push(ExportedName {
                symbol: format!("{ctor_sym}\t{tag}\t{}", c.fields.len()),
                name: format!("{TESTER_PREFIX}{symbol}"),
                kind: NameKind::Value,
                public: false,
            });
        }
    }
    for c in ctor_decls(root) {
        let (symbol, tag) = ctor_symbol(module, &c.name);
        for name in std::iter::once(&c.name).chain(&c.alias) {
            out.push(ExportedName {
                name: name.clone(),
                kind: NameKind::Constructor {
                    tag,
                    arity: c.fields.len(),
                },
                symbol: symbol.clone(),
                public: c.public,
            });
        }
    }
    for td in top_decls(root) {
        if let Some(ed) = td.child_rule("EffectDecl") {
            let public = is_pub_in(ed, default);
            let eff_sym = mask::effect_decl_name(ed).map(|eff_name| {
                let sym = qualified_symbol(module, &eff_name);
                out.push(ExportedName {
                    name: mask::effect_decl_key(&eff_name),
                    symbol: sym.clone(),
                    kind: NameKind::Value,
                    public,
                });
                sym
            });
            for od in ed.find_all("OpDecl") {
                if let Some(id) = od.child_rule("Identifier") {
                    let name = id.collect_text().trim().to_owned();
                    let symbol = qualified_symbol(module, &name);
                    if let Some(eff_sym) = &eff_sym {
                        out.push(ExportedName {
                            name: mask::eff_of_op_key(&symbol),
                            symbol: eff_sym.clone(),
                            kind: NameKind::Value,
                            public: true,
                        });
                    }
                    if handler::declares_ctl(od) {
                        out.push(ExportedName {
                            name: handler::ctl_name(&symbol),
                            symbol: symbol.clone(),
                            kind: NameKind::Value,
                            public: true,
                        });
                    }
                    if handler::declares_fun(od) {
                        out.push(ExportedName {
                            name: handler::fun_name(&symbol),
                            symbol: symbol.clone(),
                            kind: NameKind::Value,
                            public: true,
                        });
                    }
                    out.push(ExportedName {
                        symbol,
                        name,
                        kind: NameKind::Value,
                        public,
                    });
                }
            }
        }
    }
    out
}

pub fn collect_interface(
    path: &Path,
    cst: &CstNode,
    input_index: usize,
) -> Result<ModuleInterface, String> {
    let module = module_path(path, cst);
    let mut names = declared_names(cst, &module);
    if input_index == 0 && defines_main(cst) {
        names.push(ExportedName {
            name: ENTRY_MAIN_MARKER.to_owned(),
            symbol: String::new(),
            kind: NameKind::Value,
            public: false,
        });
    }
    names.extend(typeck::type_names(cst, &module));
    names.push(ExportedName {
        name: SIGNATURE_IMPORTS.to_owned(),
        symbol: import_requests(cst)
            .map(|(_, alias, module)| format!("{alias}\t{module}\n"))
            .collect(),
        kind: NameKind::Value,
        public: false,
    });
    let defs = top_defs(cst, &module);
    for d in &defs {
        if let DefKind::Val(vd) = d.kind
            && !val_is_pure(vd, &defs, &mut BTreeSet::new())
        {
            names.push(ExportedName {
                name: format!("{IMPURE_PREFIX}{}", d.raw),
                symbol: d.sym.clone(),
                kind: NameKind::Value,
                public: true,
            });
        }
    }
    let mut entry = ModuleEntry::new(module, names);
    entry.suffix_includes = true;
    // `pub import m` re-exports the public names of `m` (`std/core`, ADR 0058).
    entry.includes = cst
        .find_all("ImportDecl")
        .into_iter()
        .filter(|d| is_pub(d))
        .filter_map(|d| d.child_rules("ModulePathTok").last().copied())
        .map(|mp| ModulePath::from_dotted(mp.collect_text().trim()))
        .collect();
    Ok(ModuleInterface {
        input_index,
        modules: vec![entry],
    })
}

/// One `import`: `import a/b` (alias `a/b`) or `import c = a/b` (alias `c`).
#[derive(Debug, Clone)]
pub(crate) struct Import {
    pub(crate) alias: ModulePath,
    pub(crate) module: ModulePath,
    /// A standard library module that no input defines (skipped, ADR 0052).
    pub(crate) skipped: bool,
}

/// What the lowering of one file resolves names against (ADR 0052).
pub(crate) struct Scope {
    pub(crate) module: ModulePath,
    pub(crate) env: Rc<NameEnv>,
    pub(crate) imports: Vec<Import>,
    /// The `val`s whose right-hand side may have effects: symbol to name (ADR 0058).
    #[allow(dead_code)]
    pub(crate) impure: Rc<BTreeMap<String, String>>,
    /// Whether the entry input defines `main` without parameters (ADR 0058).
    pub(crate) has_main: bool,
    /// Whether the module comes from the embedded standard library (ADR 0307).
    pub(crate) embedded: bool,
}

/// The prefix of the hidden names that mark a `val` with effects.
const IMPURE_PREFIX: &str = "%impure:";
/// The prefix of hidden metadata entries for auto-generated constructor testers (ADR 0078).
const TESTER_PREFIX: &str = "%tester:";

/// The `val`s with effects of all modules of `env`.
fn impure_vals(env: &NameEnv) -> BTreeMap<String, String> {
    env.modules
        .values()
        .flat_map(|m| m.names.iter())
        .filter_map(|n| {
            n.name
                .strip_prefix(IMPURE_PREFIX)
                .map(|raw| (n.symbol.clone(), raw.to_owned()))
        })
        .collect()
}

const ENTRY_MAIN_MARKER: &str = "%entry_main";

fn program_has_main(env: &NameEnv) -> bool {
    env.modules
        .values()
        .flat_map(|m| m.names.iter())
        .any(|n| n.name == ENTRY_MAIN_MARKER)
}

/// Whether a file defines `main` without parameters.
fn defines_main(root: &CstNode) -> bool {
    top_decls(root).into_iter().any(|td| {
        td.child_rule("PureDecl")
            .and_then(|pd| pd.child_rule("FunDecl"))
            .is_some_and(|fd| {
                fd.child_rule("QIdentifier")
                    .is_some_and(|q| q.collect_text().trim() == "main")
                    && fd
                        .child_rule("FunDef")
                        .and_then(|d| d.child_rule("Parameters"))
                        .is_none_or(|p| p.child_rules("Parameter").is_empty())
            })
    })
}

/// The modules a file imports, by their paths in the source.
fn import_paths(root: &CstNode) -> Vec<ModulePath> {
    root.find_all("ImportDecl")
        .into_iter()
        .filter_map(|d| d.child_rules("ModulePathTok").last().copied())
        .map(|mp| ModulePath::from_dotted(mp.collect_text().trim()))
        .collect()
}

/// The roots of the library one file needs: `std/core` and its imports.
fn library_roots(root: &CstNode) -> Vec<ModulePath> {
    let mut out = vec![ModulePath::from_dotted(stdlib::CORE)];
    out.extend(import_paths(root));
    out
}

const SIGNATURE_IMPORTS: &str = "%signature-imports";

fn implicit_core_import(env: &NameEnv, module: &ModulePath) -> Option<Import> {
    // Every module outside `std/core` imports `std/core` (ADR 0058).
    let core = ModulePath::from_dotted(stdlib::CORE);
    if stdlib::imports_core_implicitly(module) && env.has_module(&core) && *module != core {
        return Some(Import {
            alias: core.clone(),
            module: core,
            skipped: false,
        });
    }
    None
}

fn import_requests(root: &CstNode) -> impl Iterator<Item = (&CstNode, String, String)> {
    root.find_all("ImportDecl")
        .into_iter()
        .filter_map(|declaration| {
            let tokens = declaration.child_rules("ModulePathTok");
            let first = tokens.first()?;
            let alias = first.collect_text().trim().to_owned();
            let target = tokens.get(1).copied().or_else(|| {
                declaration
                    .child_rule("ImportCondBraces")?
                    .find_first("ImportCond")?
                    .child_rule("ModulePathTok")
            });
            let target = target.map_or_else(
                || alias.clone(),
                |token| token.collect_text().trim().to_owned(),
            );
            Some((declaration, alias, target))
        })
}

fn resolve_import(env: &NameEnv, from: &ModulePath, alias: &str, target: &str) -> Import {
    let requested = ModulePath::from_dotted(target);
    let module = env.resolve_suffix(from, &requested).unwrap_or(requested);
    Import {
        alias: ModulePath::from_dotted(alias),
        skipped: !env.has_module(&module),
        module,
    }
}

/// Imports used when a type encoded in the interface is expanded from another input.
pub(crate) fn signature_imports(env: &NameEnv, module: &ModulePath) -> Vec<Import> {
    implicit_core_import(env, module)
        .into_iter()
        .chain(
            env.lookup(module, SIGNATURE_IMPORTS)
                .into_iter()
                .flat_map(|entry| entry.symbol.lines())
                .filter_map(|line| line.split_once('\t'))
                .map(|(alias, target)| resolve_import(env, module, alias, target)),
        )
        .collect()
}

fn read_imports(root: &CstNode, env: &NameEnv, module: &ModulePath) -> Result<Vec<Import>, String> {
    let mut out: Vec<_> = implicit_core_import(env, module).into_iter().collect();
    for (declaration, alias, target) in import_requests(root) {
        let import = resolve_import(env, module, &alias, &target);
        if import.skipped && !is_stdlib_module(&import.module) {
            return Err(unknown_module(declaration, &target));
        }
        out.push(import);
    }
    Ok(out)
}

pub fn compile_source(
    path: &Path,
    cst: &CstNode,
    input_index: usize,
    is_entry: bool,
    env: &NameEnv,
) -> Result<FrontendCoreModule, String> {
    let module = module_path(path, cst);
    let (env, _lib) = stdlib::with_library(env, &library_roots(cst))?;
    let imports = read_imports(cst, &env, &module)?;
    let fresh = Fresh::with_prefix(generated_symbol(&module, input_index, ""));
    let impure = Rc::new(impure_vals(&env));
    let has_main = program_has_main(&env);
    let scope = Rc::new(Scope {
        module,
        env: Rc::new(env),
        imports,
        impure,
        has_main,
        embedded: false,
    });
    let checked = typeck::check(cst, &scope, false)?;
    let mut ctx = LowerCtx::new(scope, fresh, Rc::new(checked.plans), cst);
    ctx.lower_program(cst, is_entry, &checked.schemes)?;
    Ok(finish_module(ctx))
}

#[derive(Debug, Clone)]
enum Binding {
    Val { var: String, is_array: bool },
    MutCell { cell: String, is_array: bool },
    LocalFn(LocalFn),
}

/// A function defined in a block, lifted to a top-level function of its captures and then its
/// parameters.
#[derive(Debug, Clone)]
struct LocalFn {
    sym: String,
    caps: Vec<String>,
    arity: usize,
    /// The captures of the function that computes each default value (ADR 0309).
    defaults: Rc<BTreeMap<usize, Vec<String>>>,
}

#[derive(Debug, Clone)]
struct TypedExpr {
    expr: FrontendExpr,
    is_array: bool,
    is_str: bool,
    /// An argument that is written with a name, `x = e`.
    named: bool,
}

impl TypedExpr {
    fn scalar(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_array: false,
            is_str: false,
            named: false,
        }
    }

    fn text(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_array: false,
            is_str: true,
            named: false,
        }
    }
}

/// What a name refers to (ADR 0052 resolution order).
#[derive(Debug, Clone)]
enum Resolved {
    Local(Binding),
    Func {
        sym: String,
    },
    Ctor {
        sym: String,
        tag: u32,
        arity: usize,
    },
    /// An effect operation, by its qualified label.
    EffectOp(String),
    /// A function the lowering matches by name.
    Builtin(String),
}

/// Split `a/b/f` into `("a/b", "f")` and `a/(+)` into `("a", "(+)")`.
pub(crate) fn split_qualified(raw: &str) -> Option<(&str, &str)> {
    if raw.starts_with('(') {
        return None;
    }
    let i = raw.find("/(").or_else(|| raw.rfind('/'))?;
    Some((&raw[..i], &raw[i + 1..]))
}

pub(crate) fn ambiguous_name(node: &CstNode, modules: &[String]) -> String {
    format!(
        "{}:{}: ambiguous name `{}` (imported from {})",
        node.span.start.line,
        node.span.start.column,
        node.collect_text().trim(),
        modules.join(" and ")
    )
}

fn exported_to_resolved(n: &ExportedName) -> Option<Resolved> {
    match n.kind {
        NameKind::Function { .. } => Some(Resolved::Func {
            sym: n.symbol.clone(),
        }),
        NameKind::Constructor { tag, arity } => Some(Resolved::Ctor {
            sym: n.symbol.clone(),
            tag,
            arity,
        }),
        NameKind::Value => Some(Resolved::EffectOp(n.symbol.clone())),
        NameKind::Module | NameKind::Field { .. } => None,
    }
}

fn resolved_key(r: &Resolved) -> String {
    match r {
        Resolved::Func { sym, .. } | Resolved::Ctor { sym, .. } => sym.clone(),
        Resolved::EffectOp(label) => label.clone(),
        Resolved::Builtin(name) => name.clone(),
        Resolved::Local(_) => String::new(),
    }
}

fn builtin(raw: &str) -> Option<Resolved> {
    if BUILTIN_FNS.contains(&raw) {
        return Some(Resolved::Builtin(raw.to_owned()));
    }
    builtin_ctor(raw).map(|(tag, arity)| Resolved::Ctor {
        sym: raw.to_owned(),
        tag,
        arity,
    })
}

/// The owned state a match arm closure needs to lower its body.
struct SubCtx {
    ctors: CtorRegistry,
    known_ctors: BTreeMap<String, (String, u32, usize)>,
    effect_ops: BTreeMap<String, String>,
    mod_fns: BTreeMap<String, String>,
    tester_helpers: BTreeMap<String, String>,
    scope: Rc<Scope>,
    plans: Rc<BTreeMap<typeck::Key, Plan>>,
    places: Rc<Places>,
    source_module_name: Rc<str>,
}

impl SubCtx {
    fn into_ctx(self, fresh: Fresh) -> LowerCtx {
        LowerCtx {
            ctors: self.ctors,
            funcs: Vec::new(),
            fresh,
            known_ctors: self.known_ctors,
            effect_ops: self.effect_ops,
            mod_fns: self.mod_fns,
            tester_helpers: self.tester_helpers,
            cctx_emitted: false,
            reads_environment: false,
            ensures_directory: false,
            hole: None,
            wildcards: BTreeMap::new(),
            scope: self.scope,
            plans: self.plans,
            places: self.places,
            entry_target: None,
            source_module_name: self.source_module_name,
        }
    }
}

/// A match arm body or guard, lowered with the pattern variables bound.
type ArmFn =
    Box<dyn FnOnce(&BTreeMap<String, String>, &BTreeSet<String>, &mut Fresh) -> FrontendExpr>;

/// The first error raised inside a match arm closure, which must return an expression.
type ErrSlot = Rc<RefCell<Option<String>>>;

fn keep_first_error(slot: &ErrSlot, res: Result<FrontendExpr, String>) -> FrontendExpr {
    res.unwrap_or_else(|e| {
        slot.borrow_mut().get_or_insert(e);
        unit() // checked: `slot` reports the error
    })
}

fn take_error(slot: &ErrSlot) -> Result<(), String> {
    slot.borrow_mut().take().map_or(Ok(()), Err)
}

struct LowerCtx {
    ctors: CtorRegistry,
    funcs: Vec<FrontendFunc>,
    fresh: Fresh,
    /// `name -> (sym, tag, arity)` for constructors declared in this file.
    known_ctors: BTreeMap<String, (String, u32, usize)>,
    /// `name -> label` for effect operations declared in this file or named by a handler.
    effect_ops: BTreeMap<String, String>,
    /// `name -> sym` for functions declared in this file.
    mod_fns: BTreeMap<String, String>,
    tester_helpers: BTreeMap<String, String>,
    cctx_emitted: bool,
    /// Whether a function uses the host effect `rt_env_into`.
    reads_environment: bool,
    ensures_directory: bool,
    /// The variable for the `hole` of the `ctx` that is being lowered.
    hole: Option<String>,
    /// Unbound `_` atoms mapped to their implicit lambda parameters.
    wildcards: BTreeMap<typeck::Key, String>,
    scope: Rc<Scope>,
    /// The overloads and implicit arguments the type checker selected (ADR 0061).
    plans: Rc<BTreeMap<typeck::Key, Plan>>,
    /// What each match raises when no arm matches (ADR 0308).
    places: Rc<Places>,
    entry_target: Option<String>,
    /// The source module name, independent of internal path-based disambiguation (ADR 0381).
    source_module_name: Rc<str>,
}

impl LowerCtx {
    /// The state for the module `scope`, whose source is `root`.
    fn new(
        scope: Rc<Scope>,
        fresh: Fresh,
        plans: Rc<BTreeMap<typeck::Key, Plan>>,
        root: &CstNode,
    ) -> Self {
        let places = Rc::new(Places::of(root, &scope.module));
        let source_module_name = declared_module_name(root).map_or_else(
            || scope.module.0.last().cloned().unwrap_or_default(),
            |declared| declared.0.join("/"),
        );
        let mut ctors = CtorRegistry::new();
        ctors.register_fixed("Nil", TAG_NIL, 0);
        ctors.register_fixed("Cons", TAG_CONS, 2);
        ctors.register_fixed("Nothing", TAG_NONE, 0);
        ctors.register_fixed("Just", TAG_SOME, 1);
        ctors.register_fixed("_Tuple2", TAG_TUPLE2, 2);
        ctors.register_fixed("_Tuple3", TAG_TUPLE3, 3);
        ctors.register_fixed("_Tuple4", TAG_TUPLE4, 4);
        ctors.register_fixed("_Tuple5", TAG_TUPLE5, 5);

        Self {
            ctors,
            funcs: Vec::new(),
            fresh,
            known_ctors: BTreeMap::new(),
            effect_ops: BTreeMap::new(),
            mod_fns: BTreeMap::new(),
            tester_helpers: BTreeMap::new(),
            cctx_emitted: false,
            reads_environment: false,
            ensures_directory: false,
            hole: None,
            wildcards: BTreeMap::new(),
            scope,
            plans,
            places,
            entry_target: None,
            source_module_name: source_module_name.into(),
        }
    }

    /// A context for lowering a match arm or the tail of a destructuring `val`.
    fn sub_ctx(&self) -> SubCtx {
        SubCtx {
            ctors: self.ctors.clone(),
            known_ctors: self.known_ctors.clone(),
            effect_ops: self.effect_ops.clone(),
            mod_fns: self.mod_fns.clone(),
            tester_helpers: self.tester_helpers.clone(),
            scope: self.scope.clone(),
            plans: self.plans.clone(),
            places: self.places.clone(),
            source_module_name: Rc::clone(&self.source_module_name),
        }
    }

    /// Emit a local tester helper lazily when an auto-generated `is-<ctor>` predicate is
    /// actually referenced, keeping unreferenced data types free of extra IR (ADR 0051, ADR 0078).
    fn maybe_tester_sym(&mut self, sym: &str) -> String {
        if let Some(h) = self.tester_helpers.get(sym) {
            return h.clone();
        }
        let key = format!("{TESTER_PREFIX}{sym}");
        let meta = self.scope.env.modules.values().find_map(|m| {
            m.names
                .iter()
                .find(|n| n.name == key)
                .map(|n| n.symbol.clone())
        });
        let Some(meta) = meta else {
            return sym.to_owned();
        };
        let mut parts = meta.splitn(3, '\t');
        let Some(csym) = parts.next() else {
            return sym.to_owned();
        };
        let Ok(tag) = parts.next().unwrap_or("").parse::<u32>() else {
            return sym.to_owned();
        };
        let Ok(arity) = parts.next().unwrap_or("").parse::<usize>() else {
            return sym.to_owned();
        };
        self.ctors.register_fixed(csym.to_owned(), tag, arity);
        let helper = self.fresh.fresh(&format!("_tester_{}", clean_sym(sym)));
        let x = self.fresh.fresh("_rec");
        let binds: Vec<String> = (0..arity)
            .map(|i| self.fresh.fresh(&format!("_f{i}")))
            .collect();
        let body = case_expr(
            var(&x),
            vec![FrontendAlt {
                tag,
                ctor_name: csym.to_owned(),
                bindings: binds,
                body: FrontendExpr::BoolLit(true),
            }],
            Some(FrontendExpr::BoolLit(false)),
        );
        self.funcs.push(simple_fn(&helper, false, vec![x], body));
        self.tester_helpers.insert(sym.to_owned(), helper.clone());
        helper
    }

    /// Resolve a referenced name (ADR 0052): locals, the same module, imports, builtins.
    /// A qualified name `q/f` looks `q` up as a full module path, an import alias, then the
    /// tail of an imported module path. Nothing found is an `unresolved name` error.
    fn resolve(
        &mut self,
        node: &CstNode,
        raw: &str,
        env: &BTreeMap<String, Binding>,
    ) -> Result<Resolved, String> {
        let found = if let Some(b) = env.get(raw) {
            Some(Resolved::Local(b.clone()))
        } else {
            match split_qualified(raw) {
                None => self.resolve_unqualified(node, raw, env)?,
                Some((qual, base)) => self.resolve_qualified(node, qual, base)?,
            }
        };
        if let Some(Resolved::Ctor { sym, tag, arity }) = &found {
            self.ctors.register_fixed(sym.clone(), *tag, *arity);
        }
        found.ok_or_else(|| unresolved_name(node))
    }

    fn resolve_unqualified(
        &self,
        node: &CstNode,
        raw: &str,
        env: &BTreeMap<String, Binding>,
    ) -> Result<Option<Resolved>, String> {
        if let Some(b) = env.get(raw) {
            return Ok(Some(Resolved::Local(b.clone())));
        }
        if let Some(r) = self.same_module(raw) {
            return Ok(Some(r));
        }
        let mut found: BTreeMap<String, (Resolved, String)> = BTreeMap::new();
        for imp in self.scope.imports.iter().filter(|i| !i.skipped) {
            if let Some(n) = self.scope.env.lookup_public(&imp.module, raw)
                && let Some(r) = exported_to_resolved(n)
            {
                found.insert(n.symbol.clone(), (r, imp.module.dotted()));
            }
        }
        if found.len() > 1 {
            let mods: BTreeSet<String> = found.into_values().map(|(_, m)| m).collect();
            return Err(ambiguous_name(node, &mods.into_iter().collect::<Vec<_>>()));
        }
        if let Some((r, _)) = found.into_values().next() {
            return Ok(Some(r));
        }
        Ok(builtin(raw))
    }

    /// A definition of this file, or of another file with the same module header.
    fn same_module(&self, raw: &str) -> Option<Resolved> {
        if let Some(sym) = self.mod_fns.get(raw) {
            return Some(Resolved::Func { sym: sym.clone() });
        }
        if let Some((sym, tag, arity)) = self.known_ctors.get(raw) {
            return Some(Resolved::Ctor {
                sym: sym.clone(),
                tag: *tag,
                arity: *arity,
            });
        }
        if let Some(label) = self.effect_ops.get(raw) {
            return Some(Resolved::EffectOp(label.clone()));
        }
        self.scope
            .env
            .lookup(&self.scope.module, raw)
            .and_then(exported_to_resolved)
    }

    fn resolve_qualified(
        &self,
        node: &CstNode,
        qual: &str,
        base: &str,
    ) -> Result<Option<Resolved>, String> {
        let qpath = ModulePath::from_dotted(qual);
        let scope = &self.scope;
        let by_alias: Vec<&Import> = scope.imports.iter().filter(|i| i.alias == qpath).collect();
        let ends_with = |m: &ModulePath| m.0.ends_with(&qpath.0);
        let by_tail: Vec<&Import> = scope
            .imports
            .iter()
            .filter(|i| ends_with(&i.module))
            .collect();
        // Each stage is a list of `(module, skipped)` candidates.
        let stages: [Vec<(ModulePath, bool)>; 3] = [
            if scope.env.has_module(&qpath) {
                vec![(qpath.clone(), false)]
            } else {
                Vec::new()
            },
            by_alias
                .iter()
                .map(|i| (i.module.clone(), i.skipped))
                .collect(),
            by_tail
                .iter()
                .map(|i| (i.module.clone(), i.skipped))
                .chain(ends_with(&scope.module).then(|| (scope.module.clone(), false)))
                .collect(),
        ];
        let Some(cands) = stages.into_iter().find(|c| !c.is_empty()) else {
            if let Some((mod_qual, local_name)) = split_qualified(qual) {
                let local_full = format!("{local_name}/{base}");
                if let Some(r) = self.resolve_qualified(node, mod_qual, &local_full)? {
                    return Ok(Some(r));
                }
            }
            return Ok(is_stdlib_module(&qpath).then(|| builtin(base)).flatten());
        };
        if cands.iter().any(|(_, skipped)| *skipped) {
            return Ok(builtin(base));
        }
        let mut found: BTreeMap<String, (Resolved, String)> = BTreeMap::new();
        for (m, _) in cands {
            let r = if m == scope.module {
                self.same_module(base)
            } else {
                scope
                    .env
                    .lookup_public(&m, base)
                    .and_then(exported_to_resolved)
            };
            if let Some(r) = r {
                found.insert(resolved_key(&r), (r, m.dotted()));
            }
        }
        if found.is_empty() {
            for inc in included_modules(&scope.env, &scope.imports) {
                if ends_with(&inc)
                    && let Some(r) = scope
                        .env
                        .lookup_public(&inc, base)
                        .and_then(exported_to_resolved)
                {
                    found.insert(resolved_key(&r), (r, inc.dotted()));
                }
            }
        }
        if found.len() > 1 {
            let mods: BTreeSet<String> = found.into_values().map(|(_, m)| m).collect();
            return Err(ambiguous_name(node, &mods.into_iter().collect::<Vec<_>>()));
        }
        Ok(found.into_values().next().map(|(r, _)| r))
    }

    /// Register the constructors, effect operations and top-level definitions of a file.
    fn register_program(&mut self, root: &CstNode) {
        let module = self.scope.module.clone();
        for c in ctor_decls(root) {
            let arity = c.fields.len();
            let (sym, tag) = match core_fixed_ctor(&module, &c.name) {
                Some((sym, tag)) => (sym.to_owned(), tag),
                None => {
                    let sym = qualified_symbol(&module, &c.name);
                    let tag = self.ctors.get_or_register(&sym, arity);
                    (sym, tag)
                }
            };
            if let Some(alias) = &c.alias {
                self.known_ctors
                    .insert(alias.clone(), (sym.clone(), tag, arity));
            }
            self.known_ctors.insert(c.name.clone(), (sym, tag, arity));
        }
        for td in top_decls(root) {
            if let Some(ed) = td.child_rule("EffectDecl") {
                let eff_sym = mask::effect_decl_name(ed).map(|eff_name| {
                    let sym = qualified_symbol(&module, &eff_name);
                    self.effect_ops
                        .insert(mask::effect_decl_key(&eff_name), sym.clone());
                    sym
                });
                for od in ed.find_all("OpDecl") {
                    if let Some(id) = od.child_rule("Identifier") {
                        let name = id.collect_text().trim().to_owned();
                        let label = qualified_symbol(&module, &name);
                        if let Some(eff_sym) = &eff_sym {
                            self.effect_ops
                                .insert(mask::eff_of_op_key(&label), eff_sym.clone());
                        }
                        if handler::declares_ctl(od) {
                            self.effect_ops
                                .insert(handler::ctl_name(&label), label.clone());
                        }
                        if handler::declares_fun(od) {
                            self.effect_ops
                                .insert(handler::fun_name(&label), label.clone());
                        }
                        self.effect_ops.insert(name, label);
                    }
                }
            }
        }
        for d in top_defs(root, &module) {
            self.mod_fns.entry(d.raw.clone()).or_insert(d.sym.clone());
        }
    }

    fn lower_program(
        &mut self,
        root: &CstNode,
        is_entry: bool,
        schemes: &[(String, Ty, bool)],
    ) -> Result<(), String> {
        let module = self.scope.module.clone();
        self.register_program(root);

        // Lowered: `fun`, `val` (ADR 0058). No-code: `alias`, `type`/`struct` and `effect`
        // (registered above). Everything else (`extern`, ...) is an unsupported declaration
        // (ADR 0051); the `extern`s of an input are other languages' code (ADR 0058 `I6`).
        for td in top_decls(root) {
            let Some(decl) = td.children.iter().find(|c| !c.is_token) else {
                continue;
            };
            match decl.kind.as_str() {
                "PureDecl" | "AliasDecl" | "TypeDecl" | "EffectDecl" | "ExternDecl" => {}
                _ => return Err(unsupported_declaration(decl)),
            }
        }
        for d in top_defs(root, &module) {
            match d.kind {
                DefKind::Fun(fd) => {
                    self.lower_top_fun(fd, &d.sym, is_entry)?;
                    self.lower_defaults(fd, &d.sym)?;
                }
                DefKind::Val(vd) => self.lower_top_val(vd, &d.sym)?,
                DefKind::Extern(ed) => {
                    self.lower_extern_def(&d.key, &d.sym, ed)?;
                    self.lower_extern_defaults(ed, &d.sym)?;
                }
                DefKind::Accessor { .. } | DefKind::Tester { .. } | DefKind::Copy { .. } => {}
            }
        }
        for d in top_defs(root, &module) {
            match d.kind {
                DefKind::Accessor { .. } => self.lower_def(&d, &d.sym)?,
                DefKind::Copy { fields, .. } => {
                    self.lower_def(&d, &d.sym)?;
                    for p in 1..=fields {
                        self.lower_def(&d, &default_symbol(&d.sym, p))?;
                    }
                }
                _ => {}
            }
        }
        for c in ctor_decls(root) {
            let (sym, _) = ctor_symbol(&module, &c.name);
            self.lower_field_defaults(&c.fields, &sym)?;
        }

        if is_entry
            && let Some(ref target) = self.entry_target
            && !self.funcs.iter().any(|f| f.name == "mimoid_entry")
        {
            let print_result = schemes
                .iter()
                .find(|(sym, _, _)| sym == target)
                .and_then(|(_, ty, _)| typeck::split_fun(ty))
                .is_some_and(|(_, ret)| ret == Ty::con("string"));
            let entry = self.entry(&target.clone(), print_result);
            self.funcs.push(entry);
        }
        Ok(())
    }

    /// The entry of a program: it runs `target`, and writes an exception that nothing catches
    /// as Koka does, with the exit code 1 (ADR 0308).
    fn entry(&mut self, target: &str, print_result: bool) -> FrontendFunc {
        let [x, message, info, seq] =
            ["_uncaught", "_message", "_info", "_seq"].map(|n| self.fresh.fresh(n));
        let exn = ModulePath::from_dotted("std/core/exn");
        let (ctor_name, tag) = ctor_symbol(&exn, "Exception");
        self.ctors.register_fixed(ctor_name.clone(), tag, 2);
        let line = [
            str_lit("uncaught exception: "),
            var(&message),
            str_lit("\n"),
        ];
        let write = line
            .into_iter()
            .rev()
            .fold(int(1), |rest, s| let_in(&seq, rt_putstr(s), rest));
        let report = FrontendAlt {
            tag,
            ctor_name,
            bindings: vec![message, info],
            body: write,
        };
        let mut entry = make_mimoid_entry(target);
        let call = app(target, Vec::new());
        let success = if print_result {
            let result = self.fresh.fresh("_main_result");
            let_in(
                &result,
                call,
                let_in(
                    &seq,
                    rt_putstr(prim(PrimOp::Append, vec![var(&result), str_lit("\n")])),
                    int(0), // checked: process exit status 0 after main prints result
                ),
            )
        } else {
            let_in(&seq, call, int(0)) // checked: process exit status 0 after main completes
        };
        entry.body = try_catch(success, &x, case_expr(var(&x), vec![report], None));
        entry
    }

    /// Lower the definition `d` of a library module as the function `sym`: the definition, a
    /// default value of one of its parameters, or the initializer of a `val` (ADR 0058).
    fn lower_def(&mut self, d: &TopDef<'_>, sym: &str) -> Result<(), String> {
        match &d.kind {
            DefKind::Fun(fd) => {
                let full = format!("{}/{}", self.scope.module.0.join("/"), d.key);
                if sym == d.sym
                    && let Some(build) = externs::replaced(&full)
                {
                    // A definition replaced by mimoid operations (`finally`, ADR 0065).
                    let arity = fd
                        .child_rule("FunDef")
                        .and_then(|f| f.child_rule("Parameters"))
                        .map_or(0, |p| p.child_rules("Parameter").len());
                    let params: Vec<String> = (0..arity)
                        .map(|i| self.fresh.fresh(&format!("_r{i}")))
                        .collect();
                    let args: Vec<FrontendExpr> = params.iter().map(var).collect();
                    let body = build(&mut self.fresh, &args);
                    self.funcs.push(simple_fn(sym, true, params, body));
                    return Ok(());
                }
                if sym == d.sym {
                    return self.lower_top_fun(fd, sym, false);
                }
                let params = fd
                    .child_rule("FunDef")
                    .and_then(|f| f.child_rule("Parameters"))
                    .map(|p| p.child_rules("Parameter"))
                    .unwrap_or_default();
                for p in 0..params.len() {
                    if default_symbol(&d.sym, p) == sym {
                        self.lower_fun_default(
                            &params,
                            p,
                            &d.sym,
                            &BTreeMap::new(),
                            &BTreeSet::new(),
                        )?;
                    }
                }
                Ok(())
            }
            DefKind::Val(vd) => {
                // A `val` of the library is read from the entry's handler in a program with
                // `main`, and otherwise computed where it is read (see `compile_library`).
                if sym == d.sym {
                    let body = if self.scope.has_main {
                        perform(None, format!("{sym}{VAL_LABEL}"), Vec::new())
                    } else {
                        app(format!("{sym}{VAL_INIT}"), Vec::new())
                    };
                    self.funcs.push(simple_fn(sym, true, Vec::new(), body));
                } else {
                    let rhs = match vd.child_rule("BlockExpr") {
                        Some(ble) => {
                            self.lower_block_expr(ble, &BTreeMap::new(), &BTreeSet::new())?
                                .expr
                        }
                        None => self.stop_expression(vd)?.expr,
                    };
                    let rhs = self.outside_function(rhs)?;
                    self.funcs.push(simple_fn(sym, true, Vec::new(), rhs));
                }
                Ok(())
            }
            DefKind::Extern(ed) => {
                if sym == d.sym {
                    return self.lower_extern_def(&d.key, sym, ed);
                }
                let params = ed
                    .child_rule("ExternType")
                    .and_then(|et| et.child_rule("DeclParams"))
                    .map(|dp| dp.child_rules("DeclParam"))
                    .unwrap_or_default();
                for p in 0..params.len() {
                    if default_symbol(&d.sym, p) == sym {
                        self.lower_fun_default(
                            &params,
                            p,
                            &d.sym,
                            &BTreeMap::new(),
                            &BTreeSet::new(),
                        )?;
                    }
                }
                Ok(())
            }
            DefKind::Accessor { arms } => {
                let x = self.fresh.fresh("_rec");
                let mut alts = Vec::new();
                for (ctor, field) in arms {
                    let Some((csym, tag, arity)) = self.known_ctors.get(ctor).cloned() else {
                        return Ok(());
                    };
                    let binds: Vec<String> = (0..arity)
                        .map(|i| self.fresh.fresh(&format!("_f{i}")))
                        .collect();
                    alts.push(FrontendAlt {
                        tag,
                        ctor_name: csym,
                        bindings: binds.clone(),
                        body: var(&binds[*field]),
                    });
                }
                let body = case_expr(var(&x), alts, None);
                self.funcs.push(simple_fn(sym, true, vec![x], body));
                Ok(())
            }
            DefKind::Tester { ctor } => {
                let Some((csym, tag, arity)) = self.known_ctors.get(ctor).cloned() else {
                    return Ok(());
                };
                let x = self.fresh.fresh("_rec");
                let binds: Vec<String> = (0..arity)
                    .map(|i| self.fresh.fresh(&format!("_f{i}")))
                    .collect();
                let body = case_expr(
                    var(&x),
                    vec![FrontendAlt {
                        tag,
                        ctor_name: csym,
                        bindings: binds,
                        body: FrontendExpr::BoolLit(true),
                    }],
                    Some(FrontendExpr::BoolLit(false)),
                );
                self.funcs.push(simple_fn(sym, true, vec![x], body));
                Ok(())
            }
            DefKind::Copy { ctor, .. } => {
                let Some((csym, tag, arity)) = self.known_ctors.get(ctor).cloned() else {
                    return Ok(());
                };
                let x = self.fresh.fresh("_this");
                let fields: Vec<String> = (0..arity)
                    .map(|i| self.fresh.fresh(&format!("_f{i}")))
                    .collect();
                let mut params = vec![x.clone()];
                if sym == d.sym {
                    params.extend(fields.iter().cloned());
                    let body = make_con(tag, csym, fields.iter().map(var).collect());
                    self.funcs.push(simple_fn(sym, true, params, body));
                    return Ok(());
                }
                // The default of parameter `p`, field `p - 1`, gets the parameters before it.
                let Some(p) = (1..=arity).find(|p| default_symbol(&d.sym, *p) == sym) else {
                    return Ok(());
                };
                params.extend((1..p).map(|i| self.fresh.fresh(&format!("_p{i}"))));
                let body = case_expr(
                    var(&x),
                    vec![FrontendAlt {
                        tag,
                        ctor_name: csym,
                        body: var(&fields[p - 1]),
                        bindings: fields,
                    }],
                    None,
                );
                self.funcs.push(simple_fn(sym, true, params, body));
                Ok(())
            }
        }
    }

    /// The functions that compute the default values of the parameters of `fd` (ADR 0058).
    fn lower_defaults(&mut self, fd: &CstNode, sym: &str) -> Result<(), String> {
        let params = fd
            .child_rule("FunDef")
            .and_then(|f| f.child_rule("Parameters"))
            .map(|p| p.child_rules("Parameter"))
            .unwrap_or_default();
        for p in 0..params.len() {
            self.lower_fun_default(&params, p, sym, &BTreeMap::new(), &BTreeSet::new())?;
        }
        Ok(())
    }

    /// Lower the `DefaultExpr` of function parameter `p`, and give its captures from `scope`. The
    /// parameters before `p` are in scope, so that `rows = mslice.rows - top` works.
    fn lower_fun_default(
        &mut self,
        params: &[&CstNode],
        p: usize,
        sym: &str,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Option<Vec<String>>, String> {
        let Some(de) = params[p].find_first("DefaultExpr") else {
            return Ok(None);
        };
        let Some(e) = de.child_rule("Expr") else {
            return Ok(None);
        };
        let mut def_env = env.clone();
        let mut def_scope = scope.clone();
        let mut pvars = Vec::with_capacity(p);
        for par in &params[..p] {
            let (pname, is_arr, implicit) = extract_koka_param(par);
            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
            bind_param(
                &mut def_env,
                pname,
                implicit,
                Binding::Val {
                    var: pv.clone(),
                    is_array: is_arr,
                },
            );
            def_scope.insert(pv.clone());
            pvars.push(pv);
        }
        let body = self.lower_expr(e, &def_env, &def_scope)?.expr;
        let body = self.outside_function(body)?;
        let bound: BTreeSet<String> = pvars.iter().cloned().collect();
        let mut free = BTreeSet::new();
        collect_free_vars(&body, &bound, &mut free);
        let caps: Vec<String> = free.into_iter().filter(|v| scope.contains(v)).collect();
        let mut full = caps.clone();
        full.extend(pvars);
        self.funcs
            .push(simple_fn(default_symbol(sym, p), true, full, body));
        Ok(Some(caps))
    }

    /// The functions that compute the default values of the parameters of `ed` (ADR 0115).
    fn lower_extern_defaults(&mut self, ed: &CstNode, sym: &str) -> Result<(), String> {
        let params = ed
            .child_rule("ExternType")
            .and_then(|et| et.child_rule("DeclParams"))
            .map(|dp| dp.child_rules("DeclParam"))
            .unwrap_or_default();
        for p in 0..params.len() {
            self.lower_fun_default(&params, p, sym, &BTreeMap::new(), &BTreeSet::new())?;
        }
        Ok(())
    }

    /// Lower any `DefaultExpr` in `params` as `default_symbol(sym, p)` (ADR 0058, ADR 0076, ADR 0115).
    fn lower_field_defaults(&mut self, params: &[&CstNode], sym: &str) -> Result<(), String> {
        for p in 0..params.len() {
            self.lower_fun_default(params, p, sym, &BTreeMap::new(), &BTreeSet::new())?;
        }
        Ok(())
    }

    /// A top-level `val` of an input: the getter, which reads the value the program computed
    /// at its start, and the initializer (ADR 0058 `I5`).
    fn lower_top_val(&mut self, vd: &CstNode, sym: &str) -> Result<(), String> {
        let rhs = match vd.child_rule("BlockExpr") {
            Some(ble) => {
                self.lower_block_expr(ble, &BTreeMap::new(), &BTreeSet::new())?
                    .expr
            }
            None => self.stop_expression(vd)?.expr,
        };
        let rhs = self.outside_function(rhs)?;
        self.funcs.push(simple_fn(
            sym,
            true,
            Vec::new(),
            perform(None, format!("{sym}{VAL_LABEL}"), Vec::new()),
        ));
        self.funcs
            .push(simple_fn(format!("{sym}{VAL_INIT}"), true, Vec::new(), rhs));
        Ok(())
    }

    /// Effectful top-level `val` reads are allowed even without `main` (e.g. `--emit obj`,
    /// ADR 0115); the entry module executes the `val` initializers when linked.
    fn check_extern(&self, _node: &CstNode, _sym: &str) -> Result<(), String> {
        Ok(())
    }

    /// Lower an `extern` declaration (ADR 0107): map via `externs::lookup`, or emit a function
    /// that stops the program when it is called (ADR 0259).
    fn lower_extern_def(&mut self, key: &str, sym: &str, ed: &CstNode) -> Result<(), String> {
        let full = format!("{}/{}", self.scope.module.0.join("/"), key);
        let Some(build) = externs::lookup(&full) else {
            if is_identity_inline_extern(ed) {
                let p = self.fresh.fresh("_e0");
                self.funcs
                    .push(simple_fn(sym.to_owned(), true, vec![p.clone()], var(&p)));
                return Ok(());
            }
            let mut f = stub_extern_func(
                &mut self.fresh,
                sym,
                extern_arity(ed),
                &format!("unsupported extern `{full}`"),
            );
            let (_, rty) = typeck::extern_signature(ed);
            if matches!(&rty, Ty::Con(c) if c == "int") {
                f.ret_type = mimoid::frontend_ir::FrontendValType::SmallInt;
            } else if matches!(&rty, Ty::Con(c) if c == "float64") {
                f.ret_type = mimoid::frontend_ir::FrontendValType::Float64;
            }
            self.funcs.push(f);
            return Ok(());
        };
        self.reads_environment |= externs::reads_environment(&full);
        if externs::ensures_directory(&full) {
            self.ensures_directory = true;
            let types = ModulePath::from_dotted("std/core/types");
            let exn = ModulePath::from_dotted("std/core/exn");
            for (module, name, arity) in [
                (&types, "Ok", 1),
                (&types, "Error", 1),
                (&exn, "Exception", 2),
                (&exn, "ExnError", 0),
            ] {
                let (ctor_sym, tag) = ctor_symbol(module, name);
                self.ctors.register_fixed(ctor_sym, tag, arity);
            }
        }
        if full.starts_with("std/core/types/") && full.contains("cctx") && !self.cctx_emitted {
            self.cctx_emitted = true;
            self.funcs.extend(externs::cctx_helpers());
        }
        let params: Vec<String> = (0..extern_arity(ed))
            .map(|i| self.fresh.fresh(&format!("_e{i}")))
            .collect();
        // An entry on 64-bit integers gets the `int` parameters as 64-bit integers, and
        // its `int` result is made exact (ADR 0065).
        let (ptys, rty) = typeck::extern_signature(ed);
        let exact_ints = externs::takes_exact_ints(&full);
        let is_int = |t: &Ty| matches!(t, Ty::Con(c) if c == "int");
        let mut raws = Vec::new();
        let args: Vec<FrontendExpr> = params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                if !exact_ints && ptys.get(i).is_some_and(is_int) {
                    let u = self.fresh.fresh("_u");
                    raws.push((u.clone(), exact::untag(&mut self.fresh, var(p))));
                    var(u)
                } else {
                    var(p)
                }
            })
            .collect();
        let mut body = build(&mut self.fresh, &args);
        if !exact_ints && is_int(&rty) {
            body = exact::tag(&mut self.fresh, body);
        }
        for (u, e) in raws.into_iter().rev() {
            body = let_in(u, e, body);
        }
        self.funcs.push(simple_fn(sym, true, params, body));
        Ok(())
    }

    fn lower_top_fun(&mut self, fd: &CstNode, sym: &str, is_entry: bool) -> Result<(), String> {
        let raw = fd
            .child_rule("QIdentifier")
            .map(|q| q.collect_text().trim().to_owned())
            .ok_or("FunDecl missing QIdentifier")?;
        let sym = sym.to_owned();
        let mut env = BTreeMap::new();
        let mut scope = BTreeSet::new();
        let prep = self.prepare_koka_params(fd, &mut env, &mut scope)?;
        let pvars = prep.pvars;
        let body = self.lower_body_with_params(fd, &prep.matches, &env, &scope)?;
        if is_entry && raw == "main" && pvars.is_empty() {
            self.entry_target = Some(sym.clone());
        }
        self.funcs.push(simple_fn(sym, true, pvars, body));
        Ok(())
    }

    /// Prepare parameters and pattern matches for a `FunDecl`, `LocalFunDecl`, or `Lambda`.
    fn prepare_koka_params(
        &mut self,
        node: &CstNode,
        env: &mut BTreeMap<String, Binding>,
        scope: &mut BTreeSet<String>,
    ) -> Result<PreparedParams, String> {
        let params_node = node
            .child_rule("FunDef")
            .and_then(|d| d.child_rule("Parameters"));
        let params_info = params_node.map(extract_koka_params).unwrap_or_default();
        let param_pats: Vec<Option<&CstNode>> = params_node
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
        let mut pvars = Vec::with_capacity(params_info.len());
        let mut matches = Vec::new();
        for (k, (pname, is_arr, implicit)) in params_info.into_iter().enumerate() {
            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
            if let Some(Some(pa)) = param_pats.get(k) {
                let fail = self.unmatched(pa)?;
                matches.push((pv.clone(), self.lower_pat_atom(pa)?, fail));
            } else {
                bind_param(
                    env,
                    pname,
                    implicit,
                    Binding::Val {
                        var: pv.clone(),

                        is_array: is_arr,
                    },
                );
            }
            scope.insert(pv.clone());
            pvars.push(pv);
        }
        Ok(PreparedParams { pvars, matches })
    }

    fn lower_body_with_params(
        &mut self,
        node: &CstNode,
        matches: &[(String, Pat, FrontendExpr)],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        if let Some(be) = node.child_rule("BodyExpr")
            && let Some(ble) = be.child_rule("BlockExpr")
        {
            let body = if matches.is_empty() {
                self.lower_block_expr(ble, env, scope)?.expr
            } else {
                self.lower_matched_params(matches, ble, env, scope)?
            };
            self.function_body(body)
        } else {
            Ok(self.stop_expression(node)?.expr)
        }
    }

    /// The finished body of a function, whose `return`s it takes (ADR 0310). A block that is an
    /// argument, the rest of the block after `with` and a handler clause are functions too.
    fn function_body(&mut self, body: FrontendExpr) -> Result<FrontendExpr, String> {
        match early_return::eliminate(body, &mut self.fresh) {
            Ok(body) => Ok(body),
            Err(error) => Ok(self.stop_or_error(error)?.expr),
        }
    }

    /// An expression outside a function: a top-level `val`, or a default value.
    fn outside_function(&mut self, expr: FrontendExpr) -> Result<FrontendExpr, String> {
        match early_return::misplaced_return(&expr) {
            None => Ok(expr),
            Some(error) => Ok(self.stop_or_error(error)?.expr),
        }
    }

    /// `return e`. Its value goes to the function, so what is around it gets no type from it.
    fn lower_return(
        &mut self,
        re: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(e) = re.child_rule("Expr") else {
            return self.stop_expression(re);
        };
        let value = self.lower_expr(e, env, scope)?.expr;
        Ok(TypedExpr::scalar(early_return::early_return(re, value)))
    }

    /// Match each `(param, pattern)` in turn, then lower `ble` with the pattern variables.
    fn lower_matched_params(
        &mut self,
        matches: &[(String, Pat, FrontendExpr)],
        ble: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let Some(((pv, pat, fail), rest)) = matches.split_first() else {
            return Ok(self.lower_block_expr(ble, env, scope)?.expr);
        };
        let arm_funcs = Rc::new(RefCell::new(Vec::new()));
        let err_slot: ErrSlot = Rc::new(RefCell::new(None));
        let (af, err_c, oe, sub_state) = (
            arm_funcs.clone(),
            err_slot.clone(),
            env.clone(),
            self.sub_ctx(),
        );
        let rest = rest.to_vec();
        let ble = ble.clone();
        let body =
            move |p_env: &BTreeMap<String, String>, p_scope: &BTreeSet<String>, fr: &mut Fresh| {
                let mut sub = sub_state.into_ctx(fr.clone());
                let mut env2 = oe;
                for (k, v) in p_env {
                    env2.insert(
                        k.clone(),
                        Binding::Val {
                            var: v.clone(),
                            is_array: false,
                        },
                    );
                }
                let res = sub.lower_matched_params(&rest, &ble, &env2, p_scope);
                let e = keep_first_error(&err_c, res);
                *fr = sub.fresh;
                af.borrow_mut().extend(sub.funcs);
                e
            };
        let empty = BTreeMap::new();
        let out = compile_pat_arms_or(
            pv,
            vec![(pat.clone(), None, Box::new(body))],
            fail.clone(),
            &empty,
            scope,
            &mut self.fresh,
        );
        self.funcs.extend(arm_funcs.borrow_mut().drain(..));
        take_error(&err_slot)?;
        Ok(out)
    }

    /// What runs when nothing matches in `node` (ADR 0308).
    fn unmatched(&mut self, node: &CstNode) -> Result<FrontendExpr, String> {
        self.places.raise(node, &mut self.ctors)
    }

    /// A form without a lowering: an error, and in the embedded standard library, where the
    /// user cannot change it, code that stops with the same text (ADR 0307).
    fn stop_expression(&mut self, node: &CstNode) -> Result<TypedExpr, String> {
        self.stop_or_error(unsupported_expression(node))
    }

    fn stop_or_error(&mut self, error: String) -> Result<TypedExpr, String> {
        if !self.scope.embedded {
            return Err(error);
        }
        let text = self.with_library_path(&error);
        Ok(TypedExpr::scalar(unsupported(&mut self.fresh, &text)))
    }

    /// See [`Self::stop_expression`]: the embedded library stops where it tries the pattern.
    fn stop_pattern(&self, node: &CstNode) -> Result<Pat, String> {
        let error = unsupported_pattern(node);
        if self.scope.embedded {
            Ok(Pat::Unsupported(self.with_library_path(&error)))
        } else {
            Err(error)
        }
    }

    fn with_library_path(&self, error: &str) -> String {
        format!("{}.kk:{error}", self.scope.module.0.join("/"))
    }

    fn lower_block_expr(
        &mut self,
        ble: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        match ble.child_rule("Expr") {
            Some(e) => match e.child_rule("Block") {
                Some(blk) => self.lower_block(blk, env, scope),
                None => self.lower_expr(e, env, scope),
            },
            None => self.stop_expression(ble),
        }
    }

    fn lower_block(
        &mut self,
        blk: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(sts) = blk.find_first("Statements") else {
            return Ok(TypedExpr::scalar(unit())); // checked: `{}`
        };
        let mut seqs = Vec::new();
        collect_stmt_seqs(sts, &mut seqs);
        self.lower_stmt_list(&seqs, env, scope)
    }

    fn lower_stmt_list(
        &mut self,
        stmts: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if stmts.is_empty() {
            return Ok(TypedExpr::scalar(unit())); // checked: the block has ended
        }
        let st = stmts[0];
        let rest = &stmts[1..];

        if st.kind == "Expr" {
            return self.lower_expr(st, env, scope);
        }
        if let Some(ds) = declaration(st) {
            let fds = ds.child_rules("LocalFunDecl");
            if !fds.is_empty() {
                let mut env_after = env.clone();
                let mut placeholders = Vec::new();
                for lfd in &fds {
                    if let Some(fd) = lfd.child_rule("FunDecl")
                        && let Some(qi) = fd.child_rule("QIdentifier")
                    {
                        let raw = qi.collect_text().trim().to_owned();
                        let sym = self.fresh.fresh(&clean_sym(&raw));
                        let params = fd
                            .child_rule("FunDef")
                            .and_then(|d| d.child_rule("Parameters"))
                            .map(|p| p.child_rules("Parameter"))
                            .unwrap_or_default();
                        // A default value sees the names before the function.
                        let mut defaults = BTreeMap::new();
                        for p in 0..params.len() {
                            if let Some(caps) =
                                self.lower_fun_default(&params, p, &sym, env, scope)?
                            {
                                defaults.insert(p, caps);
                            }
                        }
                        let f = LocalFn {
                            sym,
                            caps: Vec::new(),
                            arity: params.len(),
                            defaults: Rc::new(defaults),
                        };
                        env_after.insert(raw.clone(), Binding::LocalFn(f.clone()));
                        placeholders.push((raw, fd, f));
                    }
                }
                for (raw, fd, mut f) in placeholders {
                    let mut inner_env = env_after.clone();
                    let mut inner_scope = scope.clone();
                    let prep = self.prepare_koka_params(fd, &mut inner_env, &mut inner_scope)?;
                    let raw_pvars = prep.pvars;
                    let matches = prep.matches;
                    let tmp_body =
                        self.lower_body_with_params(fd, &matches, &inner_env, &inner_scope)?;
                    let bound: BTreeSet<String> = raw_pvars.iter().cloned().collect();
                    let mut fvs = BTreeSet::new();
                    collect_free_vars(&tmp_body, &bound, &mut fvs);
                    let caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();

                    let final_body = if caps.is_empty() {
                        tmp_body
                    } else {
                        f.caps = caps.clone();
                        env_after.insert(raw.clone(), Binding::LocalFn(f.clone()));
                        inner_env.insert(raw, Binding::LocalFn(f.clone()));
                        self.lower_body_with_params(fd, &matches, &inner_env, &inner_scope)?
                    };
                    let mut full_params = caps.clone();
                    full_params.extend(raw_pvars);
                    self.funcs
                        .push(simple_fn(f.sym, false, full_params, final_body));
                }
                return self.lower_stmt_list(rest, &env_after, scope);
            }

            if let Some(lvd) = ds.child_rule("LocalValDecl") {
                let rhs = if let Some(ble) = lvd.child_rule("BlockExpr") {
                    self.lower_block_expr(ble, env, scope)?
                } else {
                    self.stop_expression(lvd)?
                };
                if let Some(pn) = lvd.child_rule("Pattern") {
                    let pat = self.lower_pattern(pn)?;
                    match pat {
                        Pat::Var(raw) => {
                            let vn = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                            let mut env2 = env.clone();
                            env2.insert(
                                raw,
                                Binding::Val {
                                    var: vn.clone(),
                                    is_array: rhs.is_array,
                                },
                            );
                            let mut s2 = scope.clone();
                            s2.insert(vn.clone());
                            let tail = self.lower_stmt_list(rest, &env2, &s2)?;
                            return Ok(TypedExpr {
                                expr: let_in(vn, rhs.expr, tail.expr),
                                ..tail
                            });
                        }
                        Pat::Wild => {
                            let vn = self.fresh.fresh("_w");
                            let tail = self.lower_stmt_list(rest, env, scope)?;
                            return Ok(TypedExpr {
                                expr: let_in(vn, rhs.expr, tail.expr),
                                ..tail
                            });
                        }
                        other_pat => {
                            // Destructuring e.g. `val (n, r) = parse-digits(cs1, 0)`
                            let sv = self.fresh.fresh("_vp");
                            let mut s2 = scope.clone();
                            s2.insert(sv.clone());
                            let tail_stmts: Vec<CstNode> =
                                rest.iter().map(|&n| n.clone()).collect();
                            let arm_funcs = Rc::new(RefCell::new(Vec::new()));
                            let af_c = arm_funcs.clone();
                            let err_slot: ErrSlot = Rc::new(RefCell::new(None));
                            let err_c = err_slot.clone();
                            let oe = env.clone();
                            let sub_state = self.sub_ctx();
                            let body_fn =
                                move |p_env: &BTreeMap<String, String>,
                                      p_scope: &BTreeSet<String>,
                                      fr: &mut Fresh| {
                                    let mut sub = sub_state.into_ctx(fr.clone());
                                    let mut env2 = oe;
                                    for (k, v) in p_env {
                                        env2.insert(
                                            k.clone(),
                                            Binding::Val {
                                                var: v.clone(),
                                                is_array: false,
                                            },
                                        );
                                    }
                                    let refs: Vec<&CstNode> = tail_stmts.iter().collect();
                                    let res = keep_first_error(
                                        &err_c,
                                        sub.lower_stmt_list(&refs, &env2, p_scope).map(|t| t.expr),
                                    );
                                    *fr = sub.fresh;
                                    af_c.borrow_mut().extend(sub.funcs);
                                    res
                                };
                            let empty = BTreeMap::new();
                            let fail = self.unmatched(lvd)?;
                            let compiled = compile_pat_arms_or(
                                &sv,
                                vec![(other_pat, None, Box::new(body_fn))],
                                fail,
                                &empty,
                                &s2,
                                &mut self.fresh,
                            );
                            self.funcs.extend(arm_funcs.borrow_mut().drain(..));
                            take_error(&err_slot)?;
                            return Ok(TypedExpr::scalar(let_in(sv, rhs.expr, compiled)));
                        }
                    }
                }
            }

            if let Some(vd) = ds.child_rule("VarDecl") {
                let raw = vd
                    .child_rule("Binder")
                    .and_then(|b| b.child_rule("QIdentifier"))
                    .map(|q| q.collect_text().trim().to_owned())
                    .unwrap_or_else(|| "_v".to_owned());
                let rhs = if let Some(ble) = vd.child_rule("BlockExpr") {
                    self.lower_block_expr(ble, env, scope)?
                } else {
                    self.stop_expression(vd)?
                };
                let vn = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                let mut env2 = env.clone();
                env2.insert(
                    raw,
                    Binding::MutCell {
                        cell: vn.clone(),
                        is_array: rhs.is_array,
                    },
                );
                let mut s2 = scope.clone();
                s2.insert(vn.clone());
                let tail = self.lower_stmt_list(rest, &env2, &s2)?;
                return Ok(TypedExpr {
                    expr: let_in(vn, prim(PrimOp::RefNew, vec![rhs.expr]), tail.expr),
                    ..tail
                });
            }

            if let Some(ws) = ds.child_rule("WithStat") {
                return self.lower_with(ws, env, scope, RestBody::Stmts(rest));
            }
        }

        if let Some(es) = st.child_rule("ExprStatement") {
            let head = if let Some(ws) = es.child_rule("WithStat")
                && let Some(ble) = es.child_rule("BlockExpr")
            {
                self.lower_with(ws, env, scope, RestBody::Block(ble))?
            } else if let Some(be) = es.child_rule("BasicExpr") {
                self.lower_basic_expr(be, env, scope)?
            } else if let Some(re) = es.child_rule("ReturnExpr") {
                self.lower_return(re, env, scope)?
            } else {
                self.stop_expression(es)?
            };
            if rest.is_empty() {
                return Ok(head);
            }
            let tmp = self.fresh.fresh("_seq");
            let tail = self.lower_stmt_list(rest, env, scope)?;
            return Ok(TypedExpr {
                expr: let_in(tmp, head.expr, tail.expr),
                ..tail
            });
        }

        self.stop_expression(st)
    }

    /// Give each operation a handler names the label of its declaration: an operation of
    /// this module or of an imported `pub` effect. An operation found nowhere visible (the
    /// effect of another module is not `pub`) gets a label qualified by this module, which the
    /// operation calls of this module then use. Exception handlers (`throw-exn`)
    /// lower to `try`/`catch` and name no operation.
    fn register_with_ops(&mut self, ws: &CstNode) {
        for hop in ws.find_all("HandlerOp") {
            if is_return_clause(hop) {
                continue;
            }
            let Some(qi) = hop.child_rule("QIdentifier") else {
                continue;
            };
            let raw = qi.collect_text().trim().to_owned();
            if raw == "throw-exn" || self.effect_ops.contains_key(&raw) {
                continue;
            }
            let label = match self.resolve(qi, &raw, &BTreeMap::new()) {
                Ok(Resolved::EffectOp(label)) => label,
                _ => qualified_symbol(
                    &self.scope.module,
                    split_qualified(&raw).map_or(raw.as_str(), |(_, b)| b),
                ),
            };
            self.effect_ops.insert(raw, label);
        }
    }

    fn op_label(&self, raw: &str) -> String {
        self.effect_ops
            .get(raw)
            .cloned()
            .unwrap_or_else(|| qualified_symbol(&self.scope.module, raw))
    }

    /// Lower `with e` and what runs under it.
    fn lower_with(
        &mut self,
        ws: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        body: RestBody<'_>,
    ) -> Result<TypedExpr, String> {
        let handler = with_handler(ws);
        if handler.is_none() && !runs_the_rest(ws) {
            let Some(e) = ws.child_rule("BasicExpr") else {
                // `with x <- named handler …`.
                return self.stop_expression(ws);
            };
            let rest = Rest { with: ws, body };
            return match with_callee(e) {
                Some(ae) => self.lower_app_expr(ae, env, scope, Some(rest)),
                None => {
                    let callee = self.lower_basic_expr(e, env, scope)?;
                    self.call_with_rest(callee, rest, env, scope)
                }
            };
        }
        self.register_with_ops(ws);
        let mut body = self.lower_rest(body, env, scope)?;
        body.expr = self.function_body(body.expr)?;
        match handler {
            Some(h) => self.handle(h, body, env, scope),
            None => Ok(body),
        }
    }

    fn lower_rest(
        &mut self,
        body: RestBody<'_>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        match body {
            RestBody::Stmts(stmts) => self.lower_stmt_list(stmts, env, scope),
            RestBody::Block(ble) => self.lower_block_expr(ble, env, scope),
        }
    }

    /// The rest of a block after `with e` as a function, whose parameter is the `x` of
    /// `with x <- e` (ADR 0327).
    fn rest_function(
        &mut self,
        rest: Rest<'_>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let mut inner_env = env.clone();
        let mut inner = scope.clone();
        let mut params = Vec::new();
        if let Some(binder) = with_binder(rest.with)? {
            let v = (self.fresh).fresh(&format!(
                "_{}",
                clean_sym(binder.name.as_deref().unwrap_or("w"))
            ));
            if let Some(name) = binder.name {
                let is_array = binder
                    .annot
                    .is_some_and(|t| t.collect_text().contains("vector"));
                let var = v.clone();
                inner_env.insert(name, Binding::Val { var, is_array });
            }
            inner.insert(v.clone());
            params.push(v);
        }
        let body = self.lower_rest(rest.body, &inner_env, &inner)?.expr;
        let body = self.function_body(body)?;
        Ok(TypedExpr::scalar(self.lift_closure(params, body, scope)))
    }

    fn call_with_rest(
        &mut self,
        callee: TypedExpr,
        rest: Rest<'_>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let rest = self.rest_function(rest, env, scope)?;
        Ok(TypedExpr::scalar(call_clo(callee.expr, vec![rest.expr])))
    }

    /// A block in the place of an expression: a function without parameters.
    fn lower_block_function(
        &mut self,
        blk: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let body = self.lower_block(blk, env, scope)?.expr;
        let body = self.function_body(body)?;
        Ok(TypedExpr::scalar(self.lift_closure(
            Vec::new(),
            body,
            scope,
        )))
    }

    fn lower_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if typeck::is_bare_wildcard(node) {
            return self.lower_expr_inner(node, env, scope);
        }
        let wilds = typeck::collect_wildcards(node);
        if !wilds.is_empty()
            && !wilds
                .iter()
                .all(|w| self.wildcards.contains_key(&typeck::key(w)))
        {
            let mut inner_scope = scope.clone();
            let mut params = Vec::with_capacity(wilds.len());
            let mut saved = Vec::with_capacity(wilds.len());
            for w in wilds {
                let p = self.fresh.fresh("_wild");
                let k = typeck::key(w);
                saved.push((k, self.wildcards.insert(k, p.clone())));
                inner_scope.insert(p.clone());
                params.push(p);
            }
            let body = self.lower_expr_inner(node, env, &inner_scope);
            for (k, prev) in saved {
                match prev {
                    Some(v) => {
                        self.wildcards.insert(k, v);
                    }
                    None => {
                        self.wildcards.remove(&k);
                    }
                }
            }
            let body = self.function_body(body?.expr)?;
            return Ok(TypedExpr::scalar(self.lift_closure(params, body, scope)));
        }
        self.lower_expr_inner(node, env, scope)
    }

    fn lower_expr_inner(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(we) = node.child_rule("WithExpr")
            && let Some(ws) = we.child_rule("WithStat")
            && let Some(ble) = we.child_rule("BlockExpr")
        {
            return self.lower_with(ws, env, scope, RestBody::Block(ble));
        }
        if let Some(blk) = node.child_rule("Block") {
            return self.lower_block_function(blk, env, scope);
        }
        if let Some(ve) = node.child_rule("ValExpr")
            && let Some(e) = ve.child_rule("Expr")
        {
            return self.lower_stmt_list(&[ve, e], env, scope);
        }
        if let Some(lam) = node.child_rule("Lambda") {
            return self.lower_lambda(lam, env, scope);
        }
        if let Some(re) = node.child_rule("ReturnExpr") {
            return self.lower_return(re, env, scope);
        }
        if let Some(be) = node.child_rule("BasicExpr") {
            return self.lower_basic_expr(be, env, scope);
        }
        self.stop_expression(sole_rule(node))
    }

    fn lower_lambda(
        &mut self,
        lam: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let mut env2 = env.clone();
        let mut scope2 = scope.clone();
        let prep = self.prepare_koka_params(lam, &mut env2, &mut scope2)?;
        let body = self.lower_body_with_params(lam, &prep.matches, &env2, &scope2)?;
        Ok(TypedExpr::scalar(
            self.lift_closure(prep.pvars, body, scope),
        ))
    }

    fn lower_basic_expr(
        &mut self,
        be: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(ie) = be.child_rule("IfExpr") {
            let cond = self
                .lower_ntl_expr(ie.child_rule("NtlExpr").unwrap(), env, scope)?
                .expr;
            if let Some(re) = ie.child_rule("ReturnExpr") {
                let t = self.lower_return(re, env, scope)?;
                return Ok(TypedExpr {
                    expr: if_else(cond, t.expr, unit()), // checked: no `else`
                    ..t
                });
            }
            let then_t = if let Some(te) = ie.child_rule("ThenExpr")
                && let Some(ble) = te.child_rule("BlockExpr")
            {
                self.lower_block_expr(ble, env, scope)?
            } else {
                self.stop_expression(ie)?
            };
            let mut else_t = if let Some(eb) = ie.child_rule("BlockExpr") {
                self.lower_block_expr(eb, env, scope)?
            } else {
                TypedExpr::scalar(unit()) // checked: no `else`
            };
            for el in ie.child_rules("ElifPart").into_iter().rev() {
                let ec = self
                    .lower_ntl_expr(el.child_rule("NtlExpr").unwrap(), env, scope)?
                    .expr;
                let et = if let Some(te) = el.child_rule("ThenExpr")
                    && let Some(ble) = te.child_rule("BlockExpr")
                {
                    self.lower_block_expr(ble, env, scope)?
                } else {
                    self.stop_expression(el)?
                };
                else_t = TypedExpr {
                    expr: if_else(ec, et.expr, else_t.expr),
                    is_array: et.is_array || else_t.is_array,
                    is_str: et.is_str || else_t.is_str,
                    named: false,
                };
            }
            return Ok(TypedExpr {
                expr: if_else(cond, then_t.expr, else_t.expr),
                is_array: then_t.is_array || else_t.is_array,
                is_str: then_t.is_str || else_t.is_str,
                named: false,
            });
        }

        if let Some(lam) = be.child_rule("Lambda") {
            return self.lower_lambda(lam, env, scope);
        }

        if let Some(h) = be.child_rule("HandlerExpr") {
            return self.handler_value(h, env, scope);
        }

        if let Some(me) = be.child_rule("MatchExpr") {
            let scrut = self
                .lower_ntl_expr(me.child_rule("NtlExpr").unwrap(), env, scope)?
                .expr;
            let sv = self.fresh.fresh("_m");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let mb = me.child_rule("MatchBraces").unwrap();
            let rules = mb
                .child_rule("MatchE")
                .or_else(|| mb.child_rule("MatchI"))
                .map(|m| m.child_rules("MatchRule"))
                .unwrap_or_default();
            let body = self.lower_match_rules(me, &sv, &rules, env, &s2)?;
            return Ok(TypedExpr::scalar(let_in(sv, scrut, body)));
        }

        if let Some(oe) = be.child_rule("OpExpr") {
            return self.lower_op_expr(oe, false, env, scope);
        }
        self.stop_expression(sole_rule(be))
    }

    fn lower_ntl_expr(
        &mut self,
        ne: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        self.lower_op_expr(ne, true, env, scope)
    }

    fn lower_op_expr(
        &mut self,
        node: &CstNode,
        is_ntl: bool,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let p_kind = if is_ntl {
            "NtlPrefixExpr"
        } else {
            "PrefixExpr"
        };
        let pres = node.child_rules(p_kind);
        let ops = node.child_rules("OperatorVar");
        if !ops.is_empty() && ops[0].collect_text().trim() == ":=" {
            let rhs_first = self.lower_prefix_expr(pres[1], is_ntl, env, scope)?;
            let rhs = if ops.len() == 1 {
                rhs_first
            } else {
                let mut pairs = Vec::with_capacity(ops.len() - 1);
                for (k, (op_n, rhs_n)) in ops[1..].iter().zip(pres[2..].iter()).enumerate() {
                    let r = self.lower_prefix_expr(rhs_n, is_ntl, env, scope)?;
                    pairs.push((op_key(op_n.collect_text().trim(), k + 1), r));
                }
                let mut err = None;
                let mut pos = 0;
                let out = fold_infix(
                    rhs_first,
                    &pairs,
                    1,
                    &mut pos,
                    &|op| op_prec(op_of_key(op).0),
                    &mut |l, op, r| {
                        let (o, i) = op_of_key(op);
                        self.combine_op(ops[i], o, l, r, env, &mut err)
                    },
                );
                if let Some(e) = err {
                    return Err(e);
                }
                out
            };
            return self.lower_assign(pres[0], ops[0], is_ntl, rhs, env, scope);
        }
        let first = self.lower_prefix_expr(pres[0], is_ntl, env, scope)?;
        if ops.is_empty() {
            return Ok(first);
        }
        let mut pairs = Vec::with_capacity(ops.len());
        for (i, (op_n, rhs_n)) in ops.iter().zip(pres.into_iter().skip(1)).enumerate() {
            let r = self.lower_prefix_expr(rhs_n, is_ntl, env, scope)?;
            pairs.push((op_key(op_n.collect_text().trim(), i), r));
        }
        // An operator the type checker selected an overload for calls it (`int64`, ADR 0058).
        let mut err = None;
        let mut pos = 0;
        let out = fold_infix(
            first,
            &pairs,
            1,
            &mut pos,
            &|op| op_prec(op_of_key(op).0),
            &mut |l, op, r| {
                let (o, i) = op_of_key(op);
                self.combine_op(ops[i], o, l, r, env, &mut err)
            },
        );
        err.map_or(Ok(out), Err)
    }

    /// A binary operator: the overload the type checker selected (`int64`, ADR 0058), or the
    /// operation of mimoid on the builtin type the checker determined (ADR 0309).
    fn combine_op(
        &mut self,
        node: &CstNode,
        op: &str,
        l: TypedExpr,
        r: TypedExpr,
        env: &BTreeMap<String, Binding>,
        err: &mut Option<String>,
    ) -> TypedExpr {
        let res = match self.plans.get(&typeck::key(node)).cloned() {
            Some(Plan::Call { .. } | Plan::Apply { .. } | Plan::Value(ImplicitVal::Local(_))) => {
                self.lower_koka_call(node, &format!("({op})"), vec![l, r], env)
            }
            Some(Plan::RawOp(Ty::Con(ty))) => match combine_koka_op(&ty, op, l, r) {
                Some(e) => Ok(e),
                None => self.stop_or_error(no_operation(node, op)),
            },
            _ => self.stop_or_error(no_operation(node, op)),
        };
        res.unwrap_or_else(|e| {
            err.get_or_insert(e);
            TypedExpr::scalar(unit()) // checked: `err` reports the operator
        })
    }

    fn lower_assign(
        &mut self,
        lhs_pre: &CstNode,
        op_node: &CstNode,
        is_ntl: bool,
        rhs: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let a_kind = if is_ntl { "NtlAppExpr" } else { "AppExpr" };
        let Some(ae) = lhs_pre.child_rule(a_kind) else {
            return self.stop_expression(lhs_pre);
        };
        // The lowered targets are `x`, `r` and `a[i]`.
        let suffixes = ae.children.iter().filter(|c| !c.is_token).count() - 1;
        let indexers = ae.child_rules("Indexer");
        if suffixes > 1 || suffixes != indexers.len() || !lhs_pre.child_rules("PrefixOp").is_empty()
        {
            return self.stop_expression(lhs_pre);
        }
        if let Some(atom) = ae.child_rule("Atom") {
            if indexers.is_empty()
                && let Some(ic) = atom.child_rule("IdCon")
                && let Some(Binding::MutCell { cell, .. }) = env.get(ic.collect_text().trim())
            {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::RefSet,
                    vec![var(cell), rhs.expr],
                )));
            }
            if indexers.is_empty()
                && let Some(ic) = atom.child_rule("IdCon")
                && let Some(Plan::Deref) = self.plans.get(&typeck::key(ic))
                && let Some(Binding::Val { var: cell, .. }) = env.get(ic.collect_text().trim())
            {
                // `x := v` of a parameter of the type `local-var` (ADR 0316).
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::RefSet,
                    vec![var(cell), rhs.expr],
                )));
            }
            if indexers.is_empty() {
                // `r := v` of a reference value (`set`, ADR 0058).
                let r = self.lower_atom(atom, env, scope)?;
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::RefSet,
                    vec![r.expr, rhs.expr],
                )));
            }
            if let [idx_e] = indexers[0].child_rules("Expr")[..] {
                let recv = if let Some(ic) = atom.child_rule("IdCon")
                    && let Some(b) = env.get(ic.collect_text().trim())
                {
                    match b {
                        Binding::MutCell { cell, .. } => TypedExpr::scalar(var(cell)),
                        Binding::Val { var: v, .. } => TypedExpr::scalar(var(v)),
                        _ => self.lower_atom(atom, env, scope)?,
                    }
                } else {
                    self.lower_atom(atom, env, scope)?
                };
                let idx = self.lower_expr(idx_e, env, scope)?;
                if matches!(
                    self.plans.get(&typeck::key(op_node)),
                    Some(Plan::Call { .. })
                ) {
                    return self.lower_koka_call(
                        op_node,
                        "assign/@index",
                        vec![recv, idx, rhs],
                        env,
                    );
                }
                return self.stop_or_error(no_operation(op_node, ":="));
            }
        }
        self.stop_expression(lhs_pre)
    }

    fn lower_prefix_expr(
        &mut self,
        pre: &CstNode,
        is_ntl: bool,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let a_kind = if is_ntl { "NtlAppExpr" } else { "AppExpr" };
        let mut cur = self.lower_app_expr(pre.child_rule(a_kind).unwrap(), env, scope, None)?;
        for po in pre.child_rules("PrefixOp").into_iter().rev() {
            let op = po.collect_text().trim().to_owned();
            cur = match self.plans.get(&typeck::key(po)) {
                // `!r` reads a reference (ADR 0058).
                Some(Plan::Deref) => TypedExpr::scalar(prim(PrimOp::RefGet, vec![cur.expr])),
                // `!b` of a `bool`.
                Some(Plan::RawOp(_)) => {
                    TypedExpr::scalar(if_else(cur.expr, bool_lit(false), bool_lit(true)))
                }
                // The definition the type checker selected (ADR 0225).
                Some(
                    Plan::Call { .. } | Plan::Apply { .. } | Plan::Value(ImplicitVal::Local(_)),
                ) => self.lower_koka_call(po, &format!("({op})"), vec![cur], env)?,
                _ => self.stop_or_error(no_operation(po, &op))?,
            };
        }
        Ok(cur)
    }

    /// An application, with the rest of the block after `with` as the last argument of its last
    /// call (ADR 0327).
    fn lower_app_expr(
        &mut self,
        ae: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        with: Option<Rest<'_>>,
    ) -> Result<TypedExpr, String> {
        let atom = ae.child_rule("Atom").ok_or("AppExpr missing Atom")?;
        // Every suffix is lowered: a node of an unknown kind is an error, not skipped (ADR 0063).
        let suffixes: Vec<&CstNode> = ae
            .children
            .iter()
            .filter(|c| !c.is_token && c.kind != "Atom")
            .map(|c| match c.kind.as_str() {
                "DotSuffix" | "Applier" | "Indexer" | "Block" | "Lambda" => Ok(c),
                _ => Err(unsupported_expression(c)),
            })
            .collect::<Result<_, _>>()?;

        // `while { cond } body`
        if suffixes.len() >= 2
            && let Some(ic) = atom.child_rule("IdCon")
            && ic.collect_text().trim() == "while"
            && suffixes[0].kind == "Block"
            && suffixes[1].kind == "Block"
        {
            let cond = self.lower_block(suffixes[0], env, scope)?.expr;
            let cond = self.function_body(cond)?;
            let body = self.lower_block(suffixes[1], env, scope)?.expr;
            let body = self.function_body(body)?;
            return Ok(TypedExpr::scalar(while_loop(cond, body)));
        }

        let (lead, steps) = group_suffixes(&suffixes);
        let ic = atom.child_rule("IdCon");
        let first_applier = steps.first().is_some_and(|s| s.node.kind == "Applier");
        let copy = |s: &CstNode| matches!(self.plans.get(&typeck::key(s)), Some(Plan::Call { .. }));
        let direct_call = ic.is_some()
            && (!lead.is_empty()
                || first_applier && !copy(steps[0].node)
                || steps.is_empty() && with.is_some());
        let skip = usize::from(direct_call && lead.is_empty() && !steps.is_empty());
        let mut cur = if direct_call && let Some(ic) = ic {
            let raw = ic.collect_text().trim().to_owned();
            let mut args = if skip == 1 {
                let mut args = self.extract_applier_args(steps[0].node, env, scope)?;
                args.extend(self.lower_trailing(&steps[0].trailing, env, scope)?);
                args
            } else {
                self.lower_trailing(&lead, env, scope)?
            };
            if steps.len() == skip
                && let Some(rest) = with
            {
                args.push(self.rest_function(rest, env, scope)?);
            }
            self.lower_koka_call(ic, &raw, args, env)?
        } else {
            let value = self.lower_atom(atom, env, scope)?;
            match with {
                Some(rest) if steps.is_empty() => self.call_with_rest(value, rest, env, scope)?,
                _ => value,
            }
        };

        for (i, st) in steps.iter().enumerate().skip(skip) {
            let with = with.filter(|_| i + 1 == steps.len());
            let s = st.node;
            match s.kind.as_str() {
                "DotSuffix" => {
                    cur = self.apply_dot_suffix(cur, st, with, env, scope)?;
                }
                "Indexer" => {
                    let [e] = s.child_rules("Expr")[..] else {
                        return self.stop_expression(s);
                    };
                    let idx = self.lower_expr(e, env, scope)?;
                    cur = if matches!(self.plans.get(&typeck::key(s)), Some(Plan::Call { .. })) {
                        self.lower_koka_call(s, "@index", vec![cur, idx], env)?
                    } else {
                        // The index is an `int`: an exact integer (ADR 0065).
                        let index = exact::untag(&mut self.fresh, idx.expr);
                        let get = if cur.is_array {
                            PrimOp::ArrayGet
                        } else {
                            PrimOp::StrByteAt
                        };
                        TypedExpr::scalar(prim(get, vec![cur.expr, index]))
                    };
                    if let Some(rest) = with {
                        cur = self.call_with_rest(cur, rest, env, scope)?;
                    }
                }
                "Applier" => {
                    cur = self.apply_applier(cur, s, &st.trailing, with, env, scope)?;
                }
                _ => return Err(unsupported_expression(s)),
            }
        }
        Ok(cur)
    }

    fn apply_applier(
        &mut self,
        cur: TypedExpr,
        ap: &CstNode,
        trailing: &[&CstNode],
        with: Option<Rest<'_>>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let mut args = self.extract_applier_args(ap, env, scope)?;
        args.extend(self.lower_trailing(trailing, env, scope)?);
        if let Some(rest) = with {
            args.push(self.rest_function(rest, env, scope)?);
        }
        // `s(k = 3)`: the copy of a structure (ADR 0316).
        if matches!(self.plans.get(&typeck::key(ap)), Some(Plan::Call { .. })) {
            args.insert(0, cur);
            return self.lower_koka_call(ap, COPY_NAME, args, env);
        }
        Ok(TypedExpr::scalar(call_clo(
            cur.expr,
            args.into_iter().map(|a| a.expr).collect(),
        )))
    }

    fn apply_dot_suffix(
        &mut self,
        recv: TypedExpr,
        step: &Step<'_>,
        with: Option<Rest<'_>>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let ds = step.node;
        let Some(method_node) = ds.child_rule("IdCon") else {
            // `f.(args)`: dot-call application of the receiver expression (ADR 0398).
            if is_dotted_applier(ds)
                && let Some(ap) = ds.child_rule("Applier")
            {
                return self.apply_applier(recv, ap, &step.trailing, with, env, scope);
            }
            return Err(unsupported_expression(ds));
        };
        let method = method_node.collect_text().trim().to_owned();
        let mut all_args = vec![recv];
        if let Some(ap) = ds.child_rule("Applier") {
            all_args.extend(self.extract_applier_args(ap, env, scope)?);
        }
        all_args.extend(self.lower_trailing(&step.trailing, env, scope)?);
        if let Some(rest) = with {
            all_args.push(self.rest_function(rest, env, scope)?);
        }
        if let Some(Plan::ResumeContext(action)) = self.plans.get(&typeck::key(method_node)) {
            let mut all_args = all_args.into_iter();
            let recv = all_args.next().expect("the receiver is the first argument");
            let resume_name = self.fresh.fresh("_rc_resume");
            let shallow_name = self.fresh.fresh("_rc_shallow");
            let finalize_name = self.fresh.fresh("_rc_finalize");
            let chosen = match action {
                typeck::ResumeContextAction::Resume => &resume_name,
                typeck::ResumeContextAction::ResumeShallow => &shallow_name,
                typeck::ResumeContextAction::Finalize => &finalize_name,
            };
            let (ctor_name, tag) = self.resume_context_ctor();
            let call = call_clo(var(chosen), all_args.map(|a| a.expr).collect());
            return Ok(TypedExpr::scalar(case_expr(
                recv.expr,
                vec![FrontendAlt {
                    tag,
                    ctor_name,
                    bindings: vec![resume_name, shallow_name, finalize_name],
                    body: call,
                }],
                None,
            )));
        }
        self.lower_koka_call(method_node, &method, all_args, env)
    }

    /// Trailing lambdas as closures: `{ ... }` takes no parameter (ADR 0058).
    fn lower_trailing(
        &mut self,
        lams: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<TypedExpr>, String> {
        let mut out = Vec::with_capacity(lams.len());
        for l in lams {
            out.push(if l.kind == "Lambda" {
                self.lower_lambda(l, env, scope)?
            } else {
                self.lower_block_function(l, env, scope)?
            });
        }
        Ok(out)
    }

    fn build_plan_call_args(
        &mut self,
        node: &CstNode,
        sym: &str,
        plan_args: &[Arg],
        args: Vec<TypedExpr>,
        env: &BTreeMap<String, Binding>,
        defaults: &BTreeMap<usize, Vec<String>>,
    ) -> Result<BuiltCallArgs, String> {
        // Koka computes the arguments without a name, then those with one, each as they are
        // written, and then the default values.
        let (named, mut order): (Vec<usize>, Vec<usize>) =
            (0..args.len()).partition(|&i| args[i].named);
        order.extend(named);
        let mut given: Vec<Option<FrontendExpr>> = args.into_iter().map(|a| Some(a.expr)).collect();
        let mut out = Vec::with_capacity(plan_args.len());
        let mut lets = Vec::new();
        let is_given = |a: &&Arg| matches!(a, Arg::Given(_));
        let default_first = (plan_args.iter())
            .skip_while(|a| !matches!(a, Arg::Default(_)))
            .any(|a| is_given(&a));
        let in_order = (plan_args.iter().filter(is_given))
            .zip(&order)
            .all(|(a, i)| *a == Arg::Given(*i));
        if default_first || !in_order {
            for i in order {
                if let Some(slot) = &mut given[i] {
                    let v = self.fresh.fresh("_named");
                    lets.push((v.clone(), std::mem::replace(slot, var(v))));
                }
            }
        }
        for a in plan_args {
            let expr = match a {
                Arg::Given(i) => given
                    .get_mut(*i)
                    .and_then(Option::take)
                    .ok_or_else(|| unsupported_expression(node))?,
                Arg::Implicit(v) => self.lower_implicit(node, v, env)?,
                Arg::Default(p) => {
                    // The captures of the default value, and the arguments before it.
                    let mut prev: Vec<FrontendExpr> =
                        defaults.get(p).into_iter().flatten().map(var).collect();
                    for slot in &mut out {
                        if !matches!(
                            slot,
                            FrontendExpr::Var(_)
                                | FrontendExpr::IntLit(_)
                                | FrontendExpr::BoolLit(_)
                                | FrontendExpr::UnitLit
                        ) {
                            let tmp = self.fresh.fresh("_da");
                            let rhs = std::mem::replace(slot, var(&tmp));
                            lets.push((tmp, rhs));
                        }
                        prev.push(slot.clone());
                    }
                    app(default_symbol(sym, *p), prev)
                }
            };
            out.push(expr);
        }
        Ok(BuiltCallArgs { lets, out })
    }

    fn wrap_lets(lets: Vec<(String, FrontendExpr)>, mut body: FrontendExpr) -> FrontendExpr {
        for (tmp, rhs) in lets.into_iter().rev() {
            body = let_in(tmp, rhs, body);
        }
        body
    }

    fn find_ctor_by_sym(&self, raw: &str, target_sym: &str) -> Option<(String, u32)> {
        let base = split_qualified(raw).map_or(raw, |(_, b)| b);
        if let Some((sym, tag, _)) = self.known_ctors.get(base)
            && sym == target_sym
        {
            return Some((sym.clone(), *tag));
        }
        for imp in self.scope.imports.iter().filter(|i| !i.skipped) {
            if let Some(n) = self.scope.env.lookup_public(&imp.module, base)
                && n.symbol == target_sym
                && let NameKind::Constructor { tag, .. } = n.kind
            {
                return Some((n.symbol.clone(), tag));
            }
        }
        None
    }

    fn lower_koka_call(
        &mut self,
        node: &CstNode,
        raw: &str,
        args: Vec<TypedExpr>,
        env: &BTreeMap<String, Binding>,
    ) -> Result<TypedExpr, String> {
        let arg_exprs = |args: Vec<TypedExpr>| args.into_iter().map(|a| a.expr).collect();
        if let Some(Plan::Call {
            sym,
            args: plan_args,
            ret,
        }) = self.plans.get(&typeck::key(node)).cloned()
        {
            if let Some((ctor_sym, tag)) =
                self.find_ctor_by_sym(raw, &sym)
                    .or_else(|| match self.resolve(node, raw, env) {
                        Ok(Resolved::Ctor { sym, tag, .. }) => Some((sym, tag)),
                        _ => None,
                    })
            {
                let built = self.build_plan_call_args(
                    node,
                    &ctor_sym,
                    &plan_args,
                    args,
                    env,
                    &BTreeMap::new(),
                )?;
                return Ok(TypedExpr::scalar(Self::wrap_lets(
                    built.lets,
                    make_con(tag, ctor_sym, built.out),
                )));
            }
            if plan_args.is_empty()
                && let Some(constant) = self.caller_compilation_constant(&sym, node)
            {
                return Ok(constant);
            }
            self.check_extern(node, &sym)?;
            let sym = self.maybe_tester_sym(&sym);
            let built =
                self.build_plan_call_args(node, &sym, &plan_args, args, env, &BTreeMap::new())?;
            let call = if self.is_effect_op_sym(&sym) {
                self.operate(sym, built.out)
            } else {
                app(sym, built.out)
            };
            return Ok(typed_by(Self::wrap_lets(built.lets, call), &ret));
        }
        if let Some(Plan::CallValue(sym)) = self.plans.get(&typeck::key(node)).cloned() {
            self.check_extern(node, &sym)?;
            let callee = app(sym, Vec::new());
            return Ok(TypedExpr::scalar(call_clo(callee, arg_exprs(args))));
        }
        if let Some(Plan::Apply {
            name,
            args: plan_args,
        }) = self.plans.get(&typeck::key(node)).cloned()
        {
            let (sym, caps, defaults) = match env.get(&name) {
                Some(Binding::LocalFn(f)) => (f.sym.clone(), f.caps.clone(), f.defaults.clone()),
                Some(b) => {
                    let callee = self.eval_binding(&b.clone()).expr;
                    let none = BTreeMap::new();
                    let built =
                        self.build_plan_call_args(node, &name, &plan_args, args, env, &none)?;
                    let call = call_clo(callee, built.out);
                    return Ok(TypedExpr::scalar(Self::wrap_lets(built.lets, call)));
                }
                None => {
                    let Ok(Resolved::EffectOp(label)) = self.resolve(node, raw, env) else {
                        return Err(unresolved_name(node));
                    };
                    let none = BTreeMap::new();
                    let built =
                        self.build_plan_call_args(node, &name, &plan_args, args, env, &none)?;
                    let args = built.out.into_iter().map(TypedExpr::scalar).collect();
                    let call = self.perform_operation(node, &label, args)?;
                    return Ok(TypedExpr::scalar(Self::wrap_lets(built.lets, call.expr)));
                }
            };
            let built = self.build_plan_call_args(node, &sym, &plan_args, args, env, &defaults)?;
            let mut full: Vec<FrontendExpr> = caps.iter().map(var).collect();
            full.extend(built.out);
            return Ok(TypedExpr::scalar(Self::wrap_lets(
                built.lets,
                app(sym, full),
            )));
        }
        if let Some(Plan::Value(ImplicitVal::Local(name))) =
            self.plans.get(&typeck::key(node)).cloned()
            && let Some(b) = env.get(&name)
        {
            return Ok(match b {
                Binding::LocalFn(LocalFn { sym, caps, .. }) => {
                    let mut full_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
                    full_args.extend(args.into_iter().map(|a| a.expr));
                    TypedExpr::scalar(app(sym, full_args))
                }
                _ => TypedExpr::scalar(call_clo(self.eval_binding(b).expr, arg_exprs(args))),
            });
        }
        if BUILTIN_FNS.contains(&raw) && !env.contains_key(raw) {
            return self
                .lower_builtin_call(raw, args)
                .ok_or_else(|| unresolved_name(node));
        }
        let resolved = match self.resolve(node, raw, env) {
            Ok(r) => r,
            Err(e) => {
                if self.scope.module.0.first().is_some_and(|s| s == "std")
                    && self.scope.imports.iter().any(|i| i.skipped)
                {
                    return Ok(TypedExpr::scalar(unsupported(
                        &mut self.fresh,
                        &format!("unresolved `{raw}`"),
                    )));
                }
                return Err(e);
            }
        };
        Ok(match resolved {
            Resolved::Local(Binding::LocalFn(LocalFn { sym, caps, .. })) => {
                let mut full_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
                full_args.extend(args.into_iter().map(|a| a.expr));
                TypedExpr::scalar(app(sym, full_args))
            }
            Resolved::Local(b) => {
                let mut callee = self.eval_binding(&b).expr;
                // The function in a parameter of the type `local-var` (ADR 0309).
                if matches!(b, Binding::Val { .. })
                    && matches!(self.plans.get(&typeck::key(node)), Some(Plan::Deref))
                {
                    callee = prim(PrimOp::RefGet, vec![callee]);
                }
                TypedExpr::scalar(call_clo(callee, arg_exprs(args)))
            }
            Resolved::Func { sym } => {
                self.check_extern(node, &sym)?;
                let sym = self.maybe_tester_sym(&sym);
                TypedExpr::scalar(app(sym, arg_exprs(args)))
            }
            Resolved::Ctor { sym, tag, .. } => {
                TypedExpr::scalar(make_con(tag, sym, arg_exprs(args)))
            }
            // `throw-exn` of `std/core/exn` raises a mimoid exception, which the `final ctl
            // throw-exn` handlers catch (ADR 0058).
            Resolved::EffectOp(label) => self.perform_operation(node, &label, args)?,
            Resolved::Builtin(name) => self
                .lower_builtin_call(&name, args)
                .ok_or_else(|| unresolved_name(node))?,
        })
    }

    /// A call of the effect operation `label`.
    fn perform_operation(
        &mut self,
        node: &CstNode,
        label: &str,
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let mut args = args.into_iter().map(|a| a.expr);
        if label == exn_label() {
            return match args.next() {
                Some(exn) => Ok(TypedExpr::scalar(throw_expr(app(
                    mask::EXN_THROW_SENTINEL,
                    vec![exn],
                )))),
                None => self.stop_expression(node),
            };
        }
        let args = args.collect();
        Ok(TypedExpr::scalar(self.operate(label.to_owned(), args)))
    }

    /// Koka resolves its compilation constants at the use site (ADR 0381).
    fn caller_compilation_constant(&self, sym: &str, node: &CstNode) -> Option<TypedExpr> {
        static SYMBOLS: OnceLock<[String; 3]> = OnceLock::new();
        let [module_constant, file_constant, line_constant] = SYMBOLS.get_or_init(|| {
            let debug = ModulePath::from_dotted("std/core/debug");
            [
                qualified_symbol(&debug, "file/kk-module"),
                qualified_symbol(&debug, "file/kk-file"),
                qualified_symbol(&debug, "file/kk-line"),
            ]
        });
        if sym == module_constant {
            Some(TypedExpr::text(str_lit(self.source_module_name.as_ref())))
        } else if sym == file_constant {
            Some(TypedExpr::text(str_lit(format!(
                "{}.kk",
                self.source_module_name
            ))))
        } else if sym == line_constant {
            Some(TypedExpr::scalar(exact::lit(
                i128::try_from(node.span.start.line).unwrap_or(0),
            )))
        } else {
            None
        }
    }

    /// The value the type checker selected for an implicit parameter or a function name used
    /// as a value (ADR 0061): a local binding, or a closure of a top-level function whose own
    /// implicit arguments are captured by a generated wrapper.
    fn lower_implicit(
        &mut self,
        node: &CstNode,
        v: &ImplicitVal,
        env: &BTreeMap<String, Binding>,
    ) -> Result<FrontendExpr, String> {
        match v {
            ImplicitVal::Unit => Ok(unit()), // checked: the argument is `()`
            ImplicitVal::Local(name) => match env.get(name) {
                Some(Binding::Val { var: v, .. }) => Ok(var(v)),
                Some(Binding::MutCell { cell, .. }) => Ok(prim(PrimOp::RefGet, vec![var(cell)])),
                Some(Binding::LocalFn(f)) => Ok(self.local_fn_value(f)),
                None => Err(unresolved_name(node)),
            },
            ImplicitVal::LocalFn { name, arity, args } => {
                let Some(Binding::LocalFn(f)) = env.get(name) else {
                    return Err(unresolved_name(node));
                };
                let f = f.clone();
                self.wrap_function(node, &f, *arity, args, env)
            }
            ImplicitVal::Global {
                sym,
                arity,
                args,
                value,
            } => {
                if *value
                    && args.is_empty()
                    && let Some(constant) = self.caller_compilation_constant(sym, node)
                {
                    return Ok(constant.expr);
                }
                self.check_extern(node, sym)?;
                let sym_owned = self.maybe_tester_sym(sym);
                let sym = &sym_owned;
                if *value {
                    let mut eval_args = Vec::with_capacity(args.len());
                    for a in args {
                        match a {
                            Arg::Given(_) => return Err(unsupported_expression(node)),
                            Arg::Implicit(iv) => {
                                eval_args.push(self.lower_implicit(node, iv, env)?)
                            }
                            Arg::Default(p) => {
                                eval_args.push(app(default_symbol(sym, *p), eval_args.clone()))
                            }
                        }
                    }
                    if self.is_effect_op_sym(sym) {
                        return Ok(self.operate(sym.clone(), eval_args));
                    }
                    return Ok(app(sym, eval_args));
                }
                let direct = args.len() == *arity
                    && args.iter().enumerate().all(|(i, a)| *a == Arg::Given(i));
                if direct && *arity > 0 && !self.is_effect_op_sym(sym) {
                    return Ok(mimoid_lang_common::ir::closure(sym, Vec::new()));
                }
                let f = LocalFn {
                    sym: sym.clone(),
                    caps: Vec::new(),
                    arity: args.len(),
                    defaults: Rc::default(),
                };
                self.wrap_function(node, &f, *arity, args, env)
            }
        }
    }

    /// A closure of `arity` parameters that calls `f` with `args`; the implicit arguments are
    /// captured.
    fn wrap_function(
        &mut self,
        node: &CstNode,
        f: &LocalFn,
        arity: usize,
        args: &[Arg],
        env: &BTreeMap<String, Binding>,
    ) -> Result<FrontendExpr, String> {
        let params: Vec<String> = (0..arity)
            .map(|i| self.fresh.fresh(&format!("_ip{i}")))
            .collect();
        // The captures of `f` and of its default values keep their names.
        let mut caps = f.caps.clone();
        for c in f.defaults.values().flatten() {
            if !caps.contains(c) {
                caps.push(c.clone());
            }
        }
        let mut cap_vals: Vec<FrontendExpr> = caps.iter().map(var).collect();
        let mut call_args: Vec<FrontendExpr> = Vec::with_capacity(args.len());
        for (p, a) in args.iter().enumerate() {
            match a {
                Arg::Given(i) => call_args.push(var(&params[*i])),
                Arg::Implicit(iv) => {
                    let c = self.fresh.fresh("_ic");
                    cap_vals.push(self.lower_implicit(node, iv, env)?);
                    call_args.push(var(&c));
                    caps.push(c);
                }
                Arg::Default(_) => {
                    let mut prev: Vec<FrontendExpr> =
                        f.defaults.get(&p).into_iter().flatten().map(var).collect();
                    prev.extend(call_args.iter().cloned());
                    call_args.push(app(default_symbol(&f.sym, p), prev));
                }
            }
        }
        let wrapper = self.fresh.fresh("_imp");
        let mut full = caps;
        // A function of no parameters takes a unit argument (see `call_clo`).
        if params.is_empty() {
            full.push(self.fresh.fresh("_unit"));
        }
        full.extend(params);
        let mut all: Vec<FrontendExpr> = f.caps.iter().map(var).collect();
        all.extend(call_args);
        let call = if self.is_effect_op_sym(&f.sym) {
            self.operate(f.sym.clone(), all)
        } else {
            app(&f.sym, all)
        };
        self.funcs.push(simple_fn(&wrapper, false, full, call));
        Ok(mimoid_lang_common::ir::closure(wrapper, cap_vals))
    }

    /// A local function used as a value: a closure of its captures.
    fn local_fn_value(&mut self, f: &LocalFn) -> FrontendExpr {
        let caps = |f: &LocalFn| f.caps.iter().map(var).collect();
        if f.arity > 0 {
            return mimoid_lang_common::ir::closure(&f.sym, caps(f));
        }
        let wrapper = self.fresh.fresh("_imp");
        let mut full = f.caps.clone();
        full.push(self.fresh.fresh("_unit"));
        self.funcs
            .push(simple_fn(&wrapper, false, full, app(&f.sym, caps(f))));
        mimoid_lang_common::ir::closure(wrapper, caps(f))
    }

    /// The functions the lowering matches by name; `None` when the arity does not match.
    fn lower_builtin_call(&mut self, raw: &str, args: Vec<TypedExpr>) -> Option<TypedExpr> {
        match raw {
            "resume" | "resume-shallow" if !args.is_empty() => Some(TypedExpr::scalar(
                resume_expr(args.into_iter().next().unwrap().expr),
            )),
            _ => None,
        }
    }

    fn extract_applier_args(
        &mut self,
        ap: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<TypedExpr>, String> {
        let mut out = Vec::new();
        for arg in ap.child_rules("Argument") {
            let e = arg
                .child_rule("Expr")
                .or_else(|| arg.child_rule("AExpr").and_then(|ae| ae.child_rule("Expr")));
            let Some(e) = e else { continue };
            // A block argument `{ ... }` is a function of no parameters (ADR 0058).
            let value = match e.child_rule("Block") {
                Some(blk) => self.lower_trailing(&[blk], env, scope)?.remove(0),
                None if typeck::is_bare_wildcard(e) => self.lower_expr_inner(e, env, scope)?,
                None => self.lower_expr(e, env, scope)?,
            };
            let named = arg.child_rule("Expr").is_some();
            out.push(TypedExpr { named, ..value });
        }
        Ok(out)
    }

    /// Resolve the single effect named by `mask<E>` to its canonical effect declaration symbol.
    fn resolve_effect_for_mask(&self, mask: &CstNode) -> Result<String, String> {
        let effects = mask.child_rules("PType");
        let [effect_node] = effects.as_slice() else {
            return Err(unsupported_expression(mask));
        };
        if mask.has_token("behind") {
            return Err(unsupported_expression(mask));
        }
        let text = effect_node.collect_text();
        let raw = text.trim().split('<').next().unwrap_or_default().trim();
        if raw.is_empty() {
            return Err(unsupported_expression(mask));
        }
        if raw == "std/core/exn/exn" {
            return Ok(mask::EXN_EFFECT_ID.to_owned());
        }
        if let Some((prefix, base)) = split_qualified(raw) {
            let key = mask::effect_decl_key(base);
            let target_mod = ModulePath::from_dotted(prefix);
            if let Some(n) = self.scope.env.lookup_public(&target_mod, &key) {
                return Ok(n.symbol.clone());
            }
            return Err(unsupported_expression(mask));
        }
        let key = mask::effect_decl_key(raw);
        if let Some(sym) = self.effect_ops.get(&key) {
            return Ok(sym.clone());
        }
        let mut found: Vec<String> = Vec::new();
        for imp in &self.scope.imports {
            if let Some(n) = self.scope.env.lookup_public(&imp.module, &key)
                && !found.contains(&n.symbol)
            {
                found.push(n.symbol.clone());
            }
        }
        match found.as_slice() {
            [only] => Ok(only.clone()),
            [] if raw == "exn" => Ok(mask::EXN_EFFECT_ID.to_owned()),
            [] => Err(unsupported_expression(mask)),
            _ => Err(format!(
                "{}:{}: ambiguous effect `{raw}` in `mask`",
                mask.span.start.line, mask.span.start.column
            )),
        }
    }

    /// `mask<effects>(action)`, `mask<effects>{ block }`, or the function `mask<effects>`.
    /// Built-in unhandled effects stay a no-op; single `exn` (ADR 0451) and single ordinary
    /// user-defined effects (ADR 0414) dynamically mask their innermost active registration.
    fn lower_mask(
        &mut self,
        mask: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let masked_eff = if masks_only_unhandled_effects(mask) {
            None
        } else {
            Some(self.resolve_effect_for_mask(mask)?)
        };
        let action = if let Some(blk) = mask.child_rule("Block") {
            self.lower_trailing(&[blk], env, scope)?.remove(0).expr
        } else if let Some(e) = mask.child_rule("Expr") {
            self.lower_expr(e, env, scope)?.expr
        } else {
            let v = self.fresh.fresh("_action");
            let call = match masked_eff {
                Some(ref eff_id) => mask::mask_block(&mut self.fresh, eff_id, var(&v)),
                None => call_clo(var(&v), Vec::new()),
            };
            return Ok(TypedExpr::scalar(self.lift_closure(vec![v], call, scope)));
        };
        Ok(TypedExpr::scalar(match masked_eff {
            Some(ref eff_id) => mask::mask_block(&mut self.fresh, eff_id, action),
            None => call_clo(action, Vec::new()),
        }))
    }

    fn lower_atom(
        &mut self,
        atom: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(lit) = atom_literal(atom) {
            return lower_koka_literal(lit);
        }
        if let Some(te) = atom.child_rule("TupleExpr") {
            let aes = te.child_rules("AExpr");
            if aes.is_empty() {
                return Ok(TypedExpr::scalar(unit())); // checked: `()`
            }
            if aes.len() == 1 {
                return self.lower_expr(aes[0].child_rule("Expr").unwrap(), env, scope);
            }
            let mut fields = Vec::with_capacity(aes.len());
            for ae in aes {
                fields.push(
                    self.lower_expr(ae.child_rule("Expr").unwrap(), env, scope)?
                        .expr,
                );
            }
            let (tag, cname) = match fields.len() {
                2 => (TAG_TUPLE2, "_Tuple2".to_owned()),
                3 => (TAG_TUPLE3, "_Tuple3".to_owned()),
                4 => (TAG_TUPLE4, "_Tuple4".to_owned()),
                5 => (TAG_TUPLE5, "_Tuple5".to_owned()),
                k => {
                    let nm = format!("_Tuple{k}");
                    let t = self.ctors.get_or_register(&nm, k);
                    (t, nm)
                }
            };
            return Ok(TypedExpr::scalar(make_con(tag, cname, fields)));
        }
        if let Some(le) = atom.child_rule("ListExpr") {
            let mut cur = make_con(TAG_NIL, "Nil", Vec::new());
            for ae in le.child_rules("AExpr").into_iter().rev() {
                let e = ae.child_rule("Expr").unwrap();
                let v = self.lower_expr(e, env, scope)?.expr;
                cur = make_con(TAG_CONS, "Cons", vec![v, cur]);
            }
            return Ok(TypedExpr::scalar(cur));
        }
        if let Some(mask) = atom.child_rule("InjectExpr") {
            return self.lower_mask(mask, env, scope);
        }
        if let Some(ic) = atom.child_rule("IdCon") {
            let raw = ic.collect_text().trim().to_owned();
            if raw == "True" || raw == "true" {
                return Ok(TypedExpr::scalar(bool_lit(true)));
            }
            if raw == "False" || raw == "false" {
                return Ok(TypedExpr::scalar(bool_lit(false)));
            }
            match self.plans.get(&typeck::key(ic)) {
                Some(Plan::Value(v)) => {
                    let v = v.clone();
                    return Ok(TypedExpr::scalar(self.lower_implicit(ic, &v, env)?));
                }
                Some(Plan::Call { .. }) => return self.lower_koka_call(ic, &raw, Vec::new(), env),
                Some(Plan::Deref) => {
                    if let Resolved::Local(b) = self.resolve(ic, &raw, env)? {
                        let te = self.eval_binding(&b);
                        return Ok(match b {
                            Binding::Val { .. } => {
                                TypedExpr::scalar(prim(PrimOp::RefGet, vec![te.expr]))
                            }
                            _ => te,
                        });
                    }
                }
                Some(
                    Plan::RawOp(_)
                    | Plan::Apply { .. }
                    | Plan::CallValue(_)
                    | Plan::Fields(_)
                    | Plan::PatCtor { .. }
                    | Plan::ResumeContext(_),
                )
                | None => {}
            }
            let resolved = match self.resolve(ic, &raw, env) {
                Ok(r) => r,
                Err(e) => {
                    if self.scope.module.0.first().is_some_and(|s| s == "std")
                        && self.scope.imports.iter().any(|i| i.skipped)
                    {
                        return Ok(TypedExpr::scalar(unsupported(
                            &mut self.fresh,
                            &format!("unresolved `{raw}`"),
                        )));
                    }
                    return Err(e);
                }
            };
            return match resolved {
                Resolved::Local(b) => Ok(self.eval_binding(&b)),
                // A constructor with fields is a function here: its calls do not come to an atom.
                Resolved::Ctor { sym, tag, arity } => {
                    let fields: Vec<_> = (0..arity).map(|_| self.fresh.fresh("_field")).collect();
                    let value = make_con(tag, sym, fields.iter().map(var).collect());
                    Ok(TypedExpr::scalar(if fields.is_empty() {
                        value
                    } else {
                        self.lift_closure(fields, value, scope)
                    }))
                }
                Resolved::EffectOp(label) => Ok(TypedExpr::scalar(self.operate(label, Vec::new()))),
                Resolved::Func { sym } => {
                    if let Some(constant) = self.caller_compilation_constant(&sym, ic) {
                        return Ok(constant);
                    }
                    self.check_extern(ic, &sym)?;
                    let sym = self.maybe_tester_sym(&sym);
                    Ok(TypedExpr::scalar(app(sym, Vec::new())))
                }
                // A builtin function is matched only where it is called.
                Resolved::Builtin(_) => Err(unresolved_name(ic)),
            };
        }
        let at = atom.span.start;
        if atom.children.iter().any(is_context_hole) {
            return match &self.hole {
                Some(hole) => Ok(TypedExpr::scalar(var(hole))),
                None => {
                    self.stop_or_error(format!("{}:{}: `hole` outside `ctx`", at.line, at.column))
                }
            };
        }
        if let Some(e) = atom.child_rule("NtlExpr") {
            let hole = self.fresh.fresh("_hole");
            let mut inner = scope.clone();
            inner.insert(hole.clone());
            let outer = self.hole.replace(hole.clone());
            let value = self.lower_ntl_expr(e, env, &inner);
            self.hole = outer;
            let value = value?.expr;
            return match self.context(hole, value, scope) {
                Some(context) => Ok(TypedExpr::scalar(context)),
                None => self.stop_or_error(ill_formed_context(at)),
            };
        }
        if typeck::is_wildcard_atom(atom)
            && let Some(name) = self.wildcards.get(&typeck::key(atom))
        {
            return Ok(TypedExpr::scalar(var(name)));
        }
        // `_`.
        self.stop_expression(atom)
    }

    /// The function that puts its argument in the place of `hole` in `value` (ADR 0327). What
    /// is beside the path to the hole is computed before the function is made.
    fn context(
        &mut self,
        hole: String,
        mut value: FrontendExpr,
        scope: &BTreeSet<String>,
    ) -> Option<FrontendExpr> {
        let mut path = HolePath {
            hole: &hole,
            fresh: &mut self.fresh,
            lets: Vec::new(),
            holes: 0,
        };
        path.follow(&mut value)?;
        let (lets, holes) = (path.lets, path.holes);
        if holes != 1 {
            return None;
        }
        let mut scope = scope.clone();
        scope.extend(lets.iter().map(|(name, _)| name.clone()));
        let context = self.lift_closure(vec![hole], value, &scope);
        Some(Self::wrap_lets(lets, context))
    }

    fn eval_binding(&mut self, b: &Binding) -> TypedExpr {
        match b {
            Binding::Val { var: v, is_array } => TypedExpr {
                expr: var(v),
                is_array: *is_array,
                is_str: false,
                named: false,
            },
            Binding::MutCell { cell, is_array } => TypedExpr {
                expr: prim(PrimOp::RefGet, vec![var(cell)]),
                is_array: *is_array,
                is_str: false,
                named: false,
            },
            Binding::LocalFn(f) => TypedExpr::scalar(self.local_fn_value(f)),
        }
    }

    /// A closure that lowers `node` (an `Expr`, `BlockExpr` or `Block`) in a match arm, with
    /// the pattern variables bound.
    fn arm_fn(
        &self,
        node: CstNode,
        env: &BTreeMap<String, Binding>,
        arm_funcs: &Rc<RefCell<Vec<FrontendFunc>>>,
        err_slot: &ErrSlot,
    ) -> ArmFn {
        let af = arm_funcs.clone();
        let err_c = err_slot.clone();
        let oe = env.clone();
        let sub_state = self.sub_ctx();
        Box::new(move |p_env, p_scope, fr| {
            let mut sub = sub_state.into_ctx(fr.clone());
            let mut env2 = oe;
            for (k, v) in p_env {
                env2.insert(
                    k.clone(),
                    Binding::Val {
                        var: v.clone(),
                        is_array: false,
                    },
                );
            }
            let res = match node.kind.as_str() {
                "BlockExpr" => sub.lower_block_expr(&node, &env2, p_scope),
                "Block" => sub.lower_block(&node, &env2, p_scope),
                _ => sub.lower_expr(&node, &env2, p_scope),
            };
            let e = keep_first_error(&err_c, res.map(|t| t.expr));
            *fr = sub.fresh;
            af.borrow_mut().extend(sub.funcs);
            e
        })
    }

    fn big_guard_fn(checks: Vec<(String, FrontendExpr)>, extra: Option<ArmFn>) -> ArmFn {
        Box::new(move |p_env, p_scope, fr| {
            let mut cond = match extra {
                Some(f) => f(p_env, p_scope, fr),
                None => bool_lit(true),
            };
            for (tmp, lit_expr) in checks.into_iter().rev() {
                let bound = p_env.get(&tmp).cloned().unwrap_or(tmp);
                let eq = exact::cmp(fr, PrimOp::Eq, var(&bound), lit_expr);
                cond = if_else(eq, cond, bool_lit(false));
            }
            cond
        })
    }

    fn lower_match_rules(
        &mut self,
        node: &CstNode,
        sv: &str,
        rules: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let arm_funcs = Rc::new(RefCell::new(Vec::new()));
        let err_slot: ErrSlot = Rc::new(RefCell::new(None));
        let mut arms: Vec<PatArm<'static>> = Vec::new();
        for mr in rules {
            let mut big_guards = Vec::new();
            let pat =
                self.lower_pattern_with(mr.child_rule("Pattern").unwrap(), &mut big_guards)?;
            let guards = mr.child_rule("Guards").unwrap();
            let bars = guards.child_rules("GuardBar");
            if bars.is_empty() {
                let body = guards
                    .child_rule("BlockExpr")
                    .or_else(|| guards.child_rule("Block"));
                let f = match body {
                    Some(b) => self.arm_fn(b.clone(), env, &arm_funcs, &err_slot),
                    None => {
                        let stop = self.stop_expression(guards)?.expr;
                        Box::new(
                            move |_: &BTreeMap<String, String>,
                                  _: &BTreeSet<String>,
                                  _: &mut Fresh| stop,
                        )
                    }
                };
                let g = (!big_guards.is_empty()).then(|| Self::big_guard_fn(big_guards, None));
                arms.push((pat, g, f));
                continue;
            }
            // `P | g1 -> e1 | g2 -> e2`: one arm per guard (ADR 0058).
            for gb in bars {
                let (Some(g), Some(b)) = (gb.child_rule("Expr"), gb.child_rule("BlockExpr")) else {
                    return Ok(self.stop_expression(gb)?.expr);
                };
                let guard = self.arm_fn(g.clone(), env, &arm_funcs, &err_slot);
                let guard = if big_guards.is_empty() {
                    guard
                } else {
                    Self::big_guard_fn(big_guards.clone(), Some(guard))
                };
                let body = self.arm_fn(b.clone(), env, &arm_funcs, &err_slot);
                arms.push((pat.clone(), Some(guard), body));
            }
        }
        let empty = BTreeMap::new();
        let fail = self.unmatched(node)?;
        let res = compile_pat_arms_or(sv, arms, fail, &empty, scope, &mut self.fresh);
        self.funcs.extend(arm_funcs.borrow_mut().drain(..));
        take_error(&err_slot)?;
        Ok(res)
    }

    fn lower_pattern(&mut self, pn: &CstNode) -> Result<Pat, String> {
        self.lower_pattern_with(pn, &mut Vec::new())
    }

    fn lower_pattern_with(
        &mut self,
        pn: &CstNode,
        big_guards: &mut Vec<(String, FrontendExpr)>,
    ) -> Result<Pat, String> {
        // The type annotation of a pattern does not change what it matches.
        self.lower_pat_atom_with(pn.child_rule("PatAtom").unwrap(), big_guards)
    }

    fn lower_pat_atom(&mut self, pa: &CstNode) -> Result<Pat, String> {
        self.lower_pat_atom_with(pa, &mut Vec::new())
    }

    fn lower_pat_atom_with(
        &mut self,
        pa: &CstNode,
        big_guards: &mut Vec<(String, FrontendExpr)>,
    ) -> Result<Pat, String> {
        if let Some(tok) = pa
            .children
            .iter()
            .find(|c| c.is_token && c.kind == "ConTok")
        {
            let cname = tok.text.clone();
            let nps = pa.child_rules("NamedPattern");
            let no_args = nps.is_empty();
            let mut chosen_pat_sym = None;
            let mut arg_pats = Vec::with_capacity(nps.len());
            match self.plans.get(&typeck::key(pa)).cloned() {
                Some(Plan::Fields(slots)) => {
                    for slot in slots {
                        arg_pats.push(match slot.and_then(|i| nps[i].child_rule("Pattern")) {
                            Some(p) => self.lower_pattern_with(p, big_guards)?,
                            None => Pat::Wild, // checked: a field that the pattern does not name
                        });
                    }
                }
                Some(Plan::PatCtor { sym, slots }) => {
                    chosen_pat_sym = Some(sym);
                    if let Some(slots) = slots {
                        for slot in slots {
                            arg_pats.push(match slot.and_then(|i| nps[i].child_rule("Pattern")) {
                                Some(p) => self.lower_pattern_with(p, big_guards)?,
                                None => Pat::Wild, // checked: a field that the pattern does not name
                            });
                        }
                    } else {
                        for np in &nps {
                            arg_pats.push(self.lower_named_pattern(np, big_guards)?);
                        }
                    }
                }
                _ => {
                    for np in &nps {
                        arg_pats.push(self.lower_named_pattern(np, big_guards)?);
                    }
                }
            }
            if (cname == "True" || cname == "False") && no_args {
                return Ok(Pat::Bool(cname == "True"));
            }
            if cname == "Nil" {
                return Ok(Pat::Con {
                    ctor: "Nil".to_owned(),
                    tag: TAG_NIL,
                    args: Vec::new(),
                });
            }
            if cname == "Cons" {
                return Ok(Pat::Con {
                    ctor: "Cons".to_owned(),
                    tag: TAG_CONS,
                    args: arg_pats,
                });
            }
            let resolved = if let Some(sym) = chosen_pat_sym
                && let Some((ctor_sym, tag)) = self.find_ctor_by_sym(&cname, &sym)
            {
                Resolved::Ctor {
                    sym: ctor_sym,
                    tag,
                    arity: arg_pats.len(),
                }
            } else {
                match self.resolve(tok, &cname, &BTreeMap::new()) {
                    Ok(r) => r,
                    Err(e) => {
                        if self.scope.module.0.first().is_some_and(|s| s == "std")
                            && self.scope.imports.iter().any(|i| i.skipped)
                        {
                            return Ok(Pat::Unsupported(format!("unresolved `{cname}`")));
                        }
                        return Err(e);
                    }
                }
            };
            let Resolved::Ctor { sym, tag, .. } = resolved else {
                return Err(unresolved_name(tok));
            };
            return Ok(Pat::Con {
                ctor: sym,
                tag,
                args: arg_pats,
            });
        }
        if let Some(lit) = pa.child_rule("Literal") {
            let te = lower_koka_literal(lit)?;
            return Ok(match &te.expr {
                FrontendExpr::IntLit(n) => Pat::Int(*n),
                FrontendExpr::BigIntLit { neg, words } => Pat::BigInt {
                    neg: *neg,
                    words: words.clone(),
                },
                FrontendExpr::BoolLit(b) => Pat::Bool(*b),
                FrontendExpr::StrLit(s) => Pat::Str(s.clone()),
                FrontendExpr::FloatLit(x) => Pat::Float(*x),
                _ => return self.stop_pattern(lit),
            });
        }
        if let Some(qi) = pa.child_rule("QIdentifier") {
            let v = qi.collect_text().trim().to_owned();
            if let Some(inner_p) = pa.child_rule("Pattern") {
                return Ok(Pat::As(
                    v,
                    Box::new(self.lower_pattern_with(inner_p, big_guards)?),
                ));
            }
            return Ok(Pat::Var(v));
        }
        if pa.has_token("(") || pa.has_token("()") {
            let nps = pa.child_rules("NamedPattern");
            if nps.is_empty() {
                return Ok(Pat::Wild); // checked: `()` is the only value of its type
            }
            if nps.len() == 1 {
                return self.lower_named_pattern(nps[0], big_guards);
            }
            let mut args = Vec::with_capacity(nps.len());
            for np in &nps {
                args.push(self.lower_named_pattern(np, big_guards)?);
            }
            let (tag, cname) = match args.len() {
                2 => (TAG_TUPLE2, "_Tuple2".to_owned()),
                3 => (TAG_TUPLE3, "_Tuple3".to_owned()),
                4 => (TAG_TUPLE4, "_Tuple4".to_owned()),
                5 => (TAG_TUPLE5, "_Tuple5".to_owned()),
                k => {
                    let nm = format!("_Tuple{k}");
                    let t = self.ctors.get_or_register(&nm, k);
                    (t, nm)
                }
            };
            return Ok(Pat::Con {
                ctor: cname,
                tag,
                args,
            });
        }
        if pa.children.iter().any(|c| c.kind == "WildcardTok") {
            return Ok(Pat::Wild); // checked: `_`
        }
        if is_list_pattern(pa) {
            let mut list = Pat::Con {
                ctor: "Nil".to_owned(),
                tag: TAG_NIL,
                args: Vec::new(),
            };
            for p in pa.child_rules("Pattern").into_iter().rev() {
                list = Pat::Con {
                    ctor: "Cons".to_owned(),
                    tag: TAG_CONS,
                    args: vec![self.lower_pattern_with(p, big_guards)?, list],
                };
            }
            return Ok(list);
        }
        self.stop_pattern(pa)
    }

    /// An argument of a constructor or tuple pattern. The name in `x = p` would select a field.
    fn lower_named_pattern(
        &mut self,
        np: &CstNode,
        big_guards: &mut Vec<(String, FrontendExpr)>,
    ) -> Result<Pat, String> {
        match np.child_rule("Pattern") {
            Some(pn) if np.child_rule("Identifier").is_none() => {
                self.lower_pattern_with(pn, big_guards)
            }
            _ => self.stop_pattern(np),
        }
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
        // A function of no parameters takes a unit argument (see `call_clo`).
        if params.is_empty() {
            full_params.push(self.fresh.fresh("_unit"));
        }
        full_params.extend(params);
        self.funcs
            .push(simple_fn(&lam_name, false, full_params, body));
        mimoid_lang_common::ir::closure(lam_name, caps.into_iter().map(var).collect())
    }
}

/// The result of a call whose type the checker inferred (ADR 0061).
fn typed_by(expr: FrontendExpr, ret: &Ty) -> TypedExpr {
    let (head, args) = ret.spine();
    let con = |t: &Ty, c: &str| matches!(t, Ty::Con(x) if x == c);
    TypedExpr {
        expr,
        is_array: con(head, "vector") && args.len() == 1,
        is_str: con(ret, "string"),
        named: false,
    }
}

/// The error for an operator whose operation the type checker did not determine (ADR 0225).
fn no_operation(node: &CstNode, op: &str) -> String {
    format!(
        "{}:{}: no operation for operator {op}",
        node.span.start.line, node.span.start.column
    )
}

/// The operation of mimoid for `op` on two operands of the builtin type `ty`, or `None` if
/// there is none (ADR 0309).
fn combine_koka_op(ty: &str, op: &str, l: TypedExpr, r: TypedExpr) -> Option<TypedExpr> {
    // A `bool` is no integer, so a comparison of two of them has no integer kind.
    let kind = if ty == "bool" {
        IntKind::Unresolved
    } else {
        IntKind::Wrap64
    };
    let raw = |op: PrimOp, l: TypedExpr, r: TypedExpr| {
        let args = vec![l.expr, r.expr];
        Some(TypedExpr::scalar(prim_of_kind(op, kind, args)))
    };
    match (ty, op) {
        ("bool", "&&") => Some(TypedExpr::scalar(if_else(l.expr, r.expr, bool_lit(false)))),
        ("bool", "||") => Some(TypedExpr::scalar(if_else(l.expr, bool_lit(true), r.expr))),
        ("string", "++") => Some(TypedExpr::text(prim(PrimOp::Append, vec![l.expr, r.expr]))),
        // An exact integer (ADR 0065).
        ("int", _) => {
            let name = match op {
                "+" => "int-add",
                "-" => "int-sub",
                "*" => "(*)",
                "/" => "(/)",
                "%" => "(%)",
                "==" => "(==)",
                "!=" => "(!=)",
                "<" => "(<)",
                "<=" => "(<=)",
                ">" => "(>)",
                ">=" => "(>=)",
                _ => return None,
            };
            Some(int_op(name, l.expr, r.expr))
        }
        ("float64", _) => {
            let op = match op {
                "+" => PrimOp::FAdd,
                "-" => PrimOp::FSub,
                "*" => PrimOp::FMul,
                "/" => PrimOp::FDiv,
                "==" => PrimOp::FEq,
                "!=" => PrimOp::FNe,
                "<" => PrimOp::FLt,
                "<=" => PrimOp::FLe,
                ">" => PrimOp::FGt,
                ">=" => PrimOp::FGe,
                _ => return None,
            };
            raw(op, l, r)
        }
        ("char" | "ssize_t", "+") => raw(PrimOp::Add, l, r),
        ("char" | "ssize_t", "-") => raw(PrimOp::Sub, l, r),
        ("ssize_t", "*") => raw(PrimOp::Mul, l, r),
        ("bool" | "char" | "ssize_t", _) => {
            let op = match op {
                "==" => PrimOp::Eq,
                "!=" => PrimOp::Ne,
                "<" => PrimOp::Lt,
                "<=" => PrimOp::Le,
                ">" => PrimOp::Gt,
                ">=" => PrimOp::Ge,
                _ => return None,
            };
            raw(op, l, r)
        }
        _ => None,
    }
}

/// A hexadecimal floating point literal without `_`, as Koka 3.2.9 rounds it: an integer of
/// digits below `2^63` goes to the nearest number, a larger one loses the bits below the first
/// 53, and scaling to a subnormal number rounds again (ADR 0227).
#[doc(hidden)]
pub fn parse_hex_float(s: &str) -> Option<f64> {
    let (neg, rest) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let rest = rest
        .strip_prefix("0x")
        .or_else(|| rest.strip_prefix("0X"))?;
    let hex = read_hex_float(rest)?;
    let zeros = hex.digits.iter().take_while(|d| **d == 0).count();
    let digits = &hex.digits[zeros..];
    // 16 digits without leading zeros have at least 61 bits, more than the 53 that are kept.
    let (kept, dropped) = digits.split_at(digits.len().min(16));
    let m = kept.iter().fold(0_u64, |m, d| (m << 4) | u64::from(*d));
    let m = if dropped.is_empty() && m < 1 << 63 {
        m
    } else {
        let low = 64 - 53 - m.leading_zeros();
        m >> low << low
    };
    let v = ldexp(m as f64, hex.e + 4 * dropped.len() as i64);
    Some(if neg { -v } else { v })
}

/// The literal that an atom is. A raw string is directly under the atom.
pub(crate) fn atom_literal(atom: &CstNode) -> Option<&CstNode> {
    atom.child_rule("Literal")
        .or_else(|| atom.children.iter().find(|c| c.kind == "RawStringLit"))
}

fn lower_koka_literal(lit: &CstNode) -> Result<TypedExpr, String> {
    if let Some(tok) = find_token_kind(lit, "FloatLit") {
        let clean: String = tok.text.chars().filter(|c| *c != '_').collect();
        let v: f64 = if clean.starts_with("0x")
            || clean.starts_with("0X")
            || clean.starts_with("-0x")
            || clean.starts_with("-0X")
            || clean.starts_with("+0x")
            || clean.starts_with("+0X")
        {
            parse_hex_float(&clean).ok_or_else(|| format!("bad Koka hex float '{}'", tok.text))?
        } else {
            clean
                .parse()
                .map_err(|e| format!("bad Koka float '{}': {e}", tok.text))?
        };
        return Ok(TypedExpr::scalar(float_lit(v)));
    }
    if let Some(tok) = find_token_kind(lit, "IntLit") {
        let clean: String = tok.text.chars().filter(|c| *c != '_').collect();
        let (neg, mag_str) = if let Some(rest) = clean.strip_prefix('-') {
            (true, rest)
        } else if let Some(rest) = clean.strip_prefix('+') {
            (false, rest)
        } else {
            (false, clean.as_str())
        };
        let (digits, radix) = match mag_str
            .strip_prefix("0x")
            .or_else(|| mag_str.strip_prefix("0X"))
        {
            Some(h) => (h, 16),
            None => (mag_str, 10),
        };
        // A Koka `int` is an exact integer (ADR 0065).
        if let Ok(u) = u64::from_str_radix(digits, radix) {
            let v = if neg { -(i128::from(u)) } else { i128::from(u) };
            return Ok(TypedExpr::scalar(exact::lit(v)));
        }
        let words = big_words(digits, radix).ok_or_else(|| format!("bad int '{clean}'"))?;
        return Ok(TypedExpr::scalar(exact::lit_words(neg, words)));
    }
    if let Some(tok) = find_token_kind(lit, "CharLit") {
        let inner = tok
            .text
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .unwrap_or("");
        let code = escape::koka(inner).and_then(|codes| escape::single(&codes));
        return Ok(TypedExpr::scalar(int(
            code.map_err(|e| escape::at(tok, &e))?
        )));
    }
    if let Some(tok) = find_token_kind(lit, "RawStringLit") {
        let text = tok.text.trim_start_matches('r').trim_matches('#');
        let inner = text.strip_prefix('"').and_then(|s| s.strip_suffix('"'));
        let inner = inner.ok_or_else(|| escape::at(tok, "invalid raw string"))?;
        return Ok(TypedExpr::text(str_lit(inner)));
    }
    if let Some(tok) = find_token_kind(lit, "StringLit") {
        let inner = tok
            .text
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(&tok.text);
        let text = escape::koka(inner).map(|codes| escape::lossy_text(&codes));
        return Ok(TypedExpr::text(str_lit(
            text.map_err(|e| escape::at(tok, &e))?,
        )));
    }
    Err(unsupported_expression(lit))
}

pub(crate) fn collect_stmt_seqs<'a>(node: &'a CstNode, out: &mut Vec<&'a CstNode>) {
    for ch in &node.children {
        if ch.kind == "StatementSeq" {
            out.push(ch);
            collect_stmt_seqs(ch, out);
        }
    }
}

/// The parameters of a definition: name, whether declared a `vector`, and whether implicit (`?name`, bound as `name` and `?name`, ADR 0061).
fn extract_koka_param(p: &CstNode) -> (String, bool, bool) {
    if p.kind == "ConBinder" || p.kind == "DeclParam" {
        let name = field_name(p).unwrap_or_else(|| "_".to_owned());
        let ty = p
            .child_rule("ParamType")
            .and_then(|pt| pt.child_rule("ParameterType"))
            .map(|t| t.collect_text())
            .unwrap_or_default();
        let implicit = name.starts_with('?');
        let clean = name.trim_start_matches('?').to_owned();
        return (clean, ty.contains("vector"), implicit);
    }
    let (name, implicit, annot) = if let Some(pn) = p.child_rule("ParNormal") {
        let name = pn
            .child_rule("PatAtom")
            .map(|pa| pa.collect_text().trim().to_owned())
            .unwrap_or_else(|| "_".to_owned());
        (name, false, pn.child_rule("TypeAnnotPar"))
    } else if let Some(pi) = p.child_rule("ParImplicit") {
        let name = pi
            .child_rule("ImplicitName")
            .map(|n| n.collect_text().trim().trim_start_matches('?').to_owned())
            .unwrap_or_else(|| "_".to_owned());
        (name, true, pi.child_rule("TypeAnnotPar"))
    } else {
        ("_".to_owned(), false, None)
    };
    let ty = annot.map(|t| t.collect_text()).unwrap_or_default();
    (name, ty.contains("vector"), implicit)
}

fn extract_koka_params(params: &CstNode) -> Vec<(String, bool, bool)> {
    params
        .child_rules("Parameter")
        .into_iter()
        .filter(|p| p.child_rule("ParNormal").is_some() || p.child_rule("ParImplicit").is_some())
        .map(extract_koka_param)
        .collect()
}

struct BuiltCallArgs {
    lets: Vec<(String, FrontendExpr)>,
    out: Vec<FrontendExpr>,
}

struct PreparedParams {
    pvars: Vec<String>,
    /// The parameters that are patterns: the variable, the pattern, and what runs when it does
    /// not match.
    matches: Vec<(String, Pat, FrontendExpr)>,
}

/// Bind a parameter by its name, and an implicit one also as `?name`.
fn bind_param(env: &mut BTreeMap<String, Binding>, name: String, implicit: bool, b: Binding) {
    if implicit {
        env.insert(format!("?{name}"), b.clone());
    }
    env.insert(name, b);
}

pub(crate) fn included_modules(env: &NameEnv, imports: &[Import]) -> Vec<ModulePath> {
    let mut seen = BTreeSet::new();
    let mut stack: Vec<ModulePath> = imports
        .iter()
        .filter(|i| !i.skipped)
        .map(|i| i.module.clone())
        .collect();
    let mut out = Vec::new();
    while let Some(m) = stack.pop() {
        if !seen.insert(m.clone()) {
            continue;
        }
        if let Some(entry) = env.modules.get(&m) {
            for inc in &entry.includes {
                if !seen.contains(inc) {
                    out.push(inc.clone());
                    stack.push(inc.clone());
                }
            }
        }
    }
    out
}

pub(crate) fn find_token_kind<'a>(n: &'a CstNode, kind: &str) -> Option<&'a CstNode> {
    if n.is_token && n.kind == kind {
        return Some(n);
    }
    for ch in &n.children {
        if let Some(hit) = find_token_kind(ch, kind) {
            return Some(hit);
        }
    }
    None
}

/// A suffix of an application and the trailing lambdas after it (`f(x) { ... }`).
pub(crate) struct Step<'a> {
    pub(crate) node: &'a CstNode,
    pub(crate) trailing: Vec<&'a CstNode>,
}

/// Whether a `mask` (not `mask behind`) names only effects of `std/core/types` that have no handler.
/// The handler of a `with`: `with ctl op() e`, `with handler …` or `with override …`. A handler
/// that a name is bound to (`with h = named handler …`) is not one: its operations go through
/// the name.
pub(crate) fn with_handler(ws: &CstNode) -> Option<&CstNode> {
    if ws.child_rule("WithBinder").is_some() {
        return None;
    }
    // `override`, the effect in `<…>` and `scoped` only restrict the types.
    let h = ws
        .child_rule("WithHandler")
        .or_else(|| ws.child_rule("BasicExpr")?.child_rule("HandlerExpr"))?;
    (h.child_rule("NtlExpr").is_none()
        && !h.has_token("named")
        && (h.find_first("HandlerOp").is_some() || h.find_first("HandlerOpX").is_some()))
    .then_some(h)
}

/// Whether a handler clause is `return x e`: the others name an operation. The token of
/// `return(x)` is `return(`.
pub(crate) fn is_return_clause(hop: &CstNode) -> bool {
    hop.child_rule("QIdentifier").is_none()
}

/// Whether `with e` runs the rest of the block and does nothing else: `mask` of effects that
/// nothing handles, and `pretend-no-div`, which only changes the type.
pub(crate) fn runs_the_rest(ws: &CstNode) -> bool {
    let Some(be) = ws.child_rule("BasicExpr") else {
        return false;
    };
    if ws.child_rule("WithBinder").is_some() {
        return false;
    }
    let text = be.collect_text();
    if text.trim() == "pretend-no-div" {
        return true;
    }
    be.find_first("InjectExpr").is_some_and(|mask| {
        mask.collect_text().trim() == text.trim()
            && mask.child_rule("Block").is_none()
            && mask.child_rule("Expr").is_none()
            && masks_only_unhandled_effects(mask)
    })
}

pub(crate) fn ill_formed_context(at: Pos) -> String {
    format!(
        "{}:{}: `ctx` needs exactly one `hole`, under constructors only",
        at.line, at.column
    )
}

/// Whether `pa` is `[p, …]`. The brackets of `[]` are one token.
pub(crate) fn is_list_pattern(pa: &CstNode) -> bool {
    pa.children
        .iter()
        .any(|c| c.is_token && c.text.starts_with('['))
}

/// The declaration that the statement `st` is. `val p = e in e` starts with one too.
pub(crate) fn declaration(st: &CstNode) -> Option<&CstNode> {
    if st.kind == "ValExpr" {
        return Some(st);
    }
    st.child_rule("DeclStatement")
}

/// What follows `with`: the statements after it in the block, or the body of `with … in`.
#[derive(Clone, Copy)]
pub(crate) enum RestBody<'a> {
    Stmts(&'a [&'a CstNode]),
    Block(&'a CstNode),
}

/// What follows `with e`: a function that is the last argument of `e` (ADR 0327).
#[derive(Clone, Copy)]
pub(crate) struct Rest<'a> {
    pub(crate) with: &'a CstNode,
    pub(crate) body: RestBody<'a>,
}

/// The `x : t` of `with x : t <- e`.
pub(crate) struct WithBinder<'a> {
    /// Nothing for `_`.
    pub(crate) name: Option<String>,
    pub(crate) annot: Option<&'a CstNode>,
}

pub(crate) fn with_binder(ws: &CstNode) -> Result<Option<WithBinder<'_>>, String> {
    let Some(binder) = ws.child_rule("WithBinder") else {
        return Ok(None);
    };
    let pattern = binder.child_rule("PatAtom");
    let name = pattern.map(|p| p.collect_text().trim().to_owned());
    let plain = pattern.is_some_and(|p| {
        p.child_rule("QIdentifier").is_some() && p.child_rule("Pattern").is_none()
    });
    if !plain && name.as_deref() != Some("_") {
        let at = pattern.unwrap_or(binder).span.start;
        return Err(format!(
            "{}:{}: unsupported pattern in `with`",
            at.line, at.column
        ));
    }
    Ok(Some(WithBinder {
        name: name.filter(|_| plain),
        annot: binder.child_rule("TypeAnnotPar"),
    }))
}

/// The application that `e` of `with e` is, in any number of parentheses.
pub(crate) fn with_callee(e: &CstNode) -> Option<&CstNode> {
    let op = e.child_rule("OpExpr")?;
    let prefix = op.child_rule("PrefixExpr")?;
    if op.child_rule("OperatorVar").is_some() || prefix.child_rule("PrefixOp").is_some() {
        return None;
    }
    let app = prefix.child_rule("AppExpr")?;
    let inner = || {
        let mut rules = app.children.iter().filter(|c| !c.is_token);
        let (Some(atom), None) = (rules.next(), rules.next()) else {
            return None;
        };
        let [ae] = atom.child_rule("TupleExpr")?.child_rules("AExpr")[..] else {
            return None;
        };
        if ae.child_rule("PTypeScheme").is_some() {
            return None;
        }
        with_callee(ae.child_rule("Expr")?.child_rule("BasicExpr")?)
    };
    Some(inner().unwrap_or(app))
}

/// The way from the value of a `ctx` through its constructors to the hole.
struct HolePath<'a> {
    hole: &'a str,
    fresh: &'a mut Fresh,
    /// What is beside the way, in the order of its computation.
    lets: Vec<(String, FrontendExpr)>,
    holes: usize,
}

impl HolePath<'_> {
    /// Whether the hole is in `e`.
    fn is_on(&self, e: &FrontendExpr) -> bool {
        let mut free = BTreeSet::new();
        collect_free_vars(e, &BTreeSet::new(), &mut free);
        free.contains(self.hole)
    }

    /// Leaves only variables beside the way in `e`. Nothing when the way goes through anything
    /// but constructors.
    fn follow(&mut self, e: &mut FrontendExpr) -> Option<()> {
        match e {
            FrontendExpr::Var(v) if v == self.hole => self.holes += 1,
            // Arguments in another order than that of the fields. Koka 3.2.9 rejects a hole there.
            FrontendExpr::Let {
                name, value, body, ..
            } if !self.is_on(value) => {
                self.lets.push((name.clone(), handler::take(value)));
                self.follow(body)?;
                *e = handler::take(body);
            }
            FrontendExpr::MakeCon { fields, .. } => {
                for field in fields {
                    if self.is_on(field) {
                        self.follow(field)?;
                    } else {
                        let v = self.fresh.fresh("_beside");
                        let beside = std::mem::replace(field, var(&v));
                        self.lets.push((v, beside));
                    }
                }
            }
            _ => return None,
        }
        Some(())
    }
}

/// The rule that `node` consists of, or `node` itself.
fn sole_rule(node: &CstNode) -> &CstNode {
    let mut rules = node.children.iter().filter(|c| !c.is_token);
    match (rules.next(), rules.next()) {
        (Some(c), None) => c,
        _ => node,
    }
}

fn masks_only_unhandled_effects(mask: &CstNode) -> bool {
    let effects = mask.child_rules("PType");
    !effects.is_empty()
        && !mask.has_token("behind")
        && effects.iter().all(|e| {
            let text = e.collect_text();
            let name = text.trim().split('<').next().unwrap_or_default();
            matches!(
                name,
                "div"
                    | "ndet"
                    | "console"
                    | "alloc"
                    | "read"
                    | "write"
                    | "st"
                    | "local"
                    | "total"
                    | "ui"
                    | "net"
                    | "fsys"
                    | "blocking"
                    | "nmd"
            )
        })
}

/// A dot followed directly by an argument list (ADR 0398).
pub(crate) fn is_dotted_applier(suffix: &CstNode) -> bool {
    suffix.child_rule("IdCon").is_none()
        && !suffix.has_token("_")
        && suffix.child_rule("Applier").is_some()
}

/// Group the suffixes of an application: the trailing lambdas (`Block` and `Lambda`) right
/// after the atom, and each other suffix with the trailing lambdas after it. A trailing
/// lambda is one more argument of the call before it (ADR 0058).
pub(crate) fn group_suffixes<'a>(suffixes: &[&'a CstNode]) -> (Vec<&'a CstNode>, Vec<Step<'a>>) {
    let mut lead = Vec::new();
    let mut steps: Vec<Step<'a>> = Vec::new();
    for s in suffixes {
        if matches!(s.kind.as_str(), "Block" | "Lambda") {
            match steps.last_mut() {
                Some(st) => st.trailing.push(s),
                None => lead.push(*s),
            }
        } else {
            steps.push(Step {
                node: s,
                trailing: Vec::new(),
            });
        }
    }
    (lead, steps)
}

/// An operator of an infix chain with its position, for `fold_infix`.
pub(crate) fn op_key(op: &str, i: usize) -> String {
    format!("{op}\u{1}{i}")
}

pub(crate) fn op_of_key(key: &str) -> (&str, usize) {
    match key.split_once('\u{1}') {
        Some((op, i)) => (op, i.parse().unwrap_or(0)),
        None => (key, 0),
    }
}

pub(crate) fn op_prec(op: &str) -> (u8, bool) {
    match op {
        "||" => (1, false),
        "&&" => (2, false),
        "==" | "!=" | "<" | "<=" | ">" | ">=" => (4, false),
        "+" | "-" | "++" => (6, false),
        "*" | "/" | "%" => (7, false),
        _ => (5, false),
    }
}

/// A constructor of a `type` or `struct` declaration.
#[derive(Clone)]
pub(crate) struct CtorDecl<'a> {
    pub(crate) name: String,
    /// The `ConBinder` of each field.
    pub(crate) fields: Vec<&'a CstNode>,
    pub(crate) public: bool,
    pub(crate) type_name: String,
    pub(crate) type_params: Vec<String>,
    pub(crate) type_pub: bool,
    /// The only constructor of its type.
    pub(crate) single: bool,
    /// Another name of the constructor: a `struct a-b` is constructed by `A-b` and `AB`.
    pub(crate) alias: Option<String>,
}

/// The constructors of the `type` and `struct` declarations of a file. A `struct t` has one
/// constructor, `T` (ADR 0058).
pub(crate) fn ctor_decls(root: &CstNode) -> Vec<CtorDecl<'_>> {
    let binders = |n: &CstNode| -> Vec<String> {
        n.find_all("TBinder")
            .into_iter()
            .filter_map(|b| b.child_rule("Identifier"))
            .map(|i| i.collect_text().trim().to_owned())
            .collect()
    };
    fn fields(n: &CstNode) -> Vec<&CstNode> {
        n.child_rule("ConPars")
            .map(|cp| cp.find_all("ConBinder"))
            .unwrap_or_default()
    }
    let mut out = Vec::new();
    for td in top_decls(root) {
        let Some(tyd) = td.child_rule("TypeDecl") else {
            continue;
        };
        if let Some(dt) = tyd.child_rule("DataTypeDecl") {
            let type_name = dt
                .child_rule("TypeName")
                .map(|n| n.collect_text().trim().to_owned())
                .unwrap_or_default();
            let type_params = dt
                .child_rule("TypeKindParams")
                .map(binders)
                .unwrap_or_default();
            let type_pub = is_pub_in(dt, default_pub(root));
            let cons = dt.find_all("Constructor");
            let single = cons.len() == 1;
            for con in cons {
                let Some(tok) = find_token_kind(con, "ConTok") else {
                    continue;
                };
                out.push(CtorDecl {
                    name: tok.text.clone(),
                    fields: fields(con),
                    public: type_pub
                        && con
                            .child_rule("Visibility")
                            .is_none_or(|v| v.collect_text().trim() != "private"),
                    type_name: type_name.clone(),
                    type_params: type_params.clone(),
                    type_pub,
                    single,
                    alias: None,
                });
            }
        } else if let Some(sd) = tyd.child_rule("StructDecl") {
            let Some(tid) = sd.child_rule("TypeId") else {
                continue;
            };
            let type_name = tid.collect_text().trim().to_owned();
            // `yield-context` is constructed by `YieldContext` (`std/core/hnd`) and by
            // `Yield-context`.
            let mut first = type_name.chars();
            let dashed: String = first
                .next()
                .map(|c| c.to_uppercase().chain(first).collect())
                .unwrap_or_default();
            let name: String = type_name
                .split('-')
                .map(|part| {
                    let mut cs = part.chars();
                    cs.next()
                        .map(|c| c.to_uppercase().chain(cs).collect::<String>())
                        .unwrap_or_default()
                })
                .collect();
            let type_pub = is_pub_in(sd, default_pub(root));
            let alias = (dashed != name).then_some(dashed);
            out.push(CtorDecl {
                name,
                fields: fields(sd),
                public: type_pub,
                type_name,
                // Not the binders of a field `f : forall<a> a`.
                type_params: sd.child_rule("TBinders").map(binders).unwrap_or_default(),
                type_pub,
                single: true,
                alias,
            });
        }
    }
    out
}

/// The name of a field: the `ParamId` of its `ConBinder`.
pub(crate) fn field_name(cb: &CstNode) -> Option<String> {
    cb.child_rule("ParamType")
        .and_then(|p| p.child_rule("ParamId"))
        .map(|n| n.collect_text().trim().to_owned())
        .filter(|n| !n.is_empty())
}

/// The locally qualified name of the accessor of `field` of type `ty` (`tuple2/fst`).
pub(crate) fn accessor_name(ty: &str, field: &str) -> String {
    format!("{ty}/{field}")
}

/// The fixed symbol and tag of a constructor of `std/core/types` that the lowering builds
/// itself (lists, `maybe`, tuples), so that the library and the literals agree (ADR 0058).
fn core_fixed_ctor(module: &ModulePath, name: &str) -> Option<(&'static str, u32)> {
    if module.0 != ["std", "core", "types"] {
        return None;
    }
    Some(match name {
        "Nil" => ("Nil", TAG_NIL),
        "Cons" => ("Cons", TAG_CONS),
        "Nothing" => ("Nothing", TAG_NONE),
        "Just" => ("Just", TAG_SOME),
        "Tuple2" => ("_Tuple2", TAG_TUPLE2),
        "Tuple3" => ("_Tuple3", TAG_TUPLE3),
        "Tuple4" => ("_Tuple4", TAG_TUPLE4),
        "Tuple5" => ("_Tuple5", TAG_TUPLE5),
        _ => return None,
    })
}

/// The symbol and tag of constructor `name` of `module`.
pub(crate) fn ctor_symbol(module: &ModulePath, name: &str) -> (String, u32) {
    match core_fixed_ctor(module, name) {
        Some((sym, tag)) => (sym.to_owned(), tag),
        None => {
            let sym = qualified_symbol(module, name);
            let tag = ctor_hash(&sym);
            (sym, tag)
        }
    }
}

/// Returns true for a pure single-argument identity extern (`extern f(x : a) : b { inline "#1" }`).
fn is_identity_inline_extern(ed: &CstNode) -> bool {
    if extern_arity(ed) != 1 {
        return false;
    }
    let Some(body) = ed
        .child_rule("ExternBody")
        .and_then(|b| b.child_rule("ExternBodyI"))
    else {
        return false;
    };
    let entries = body.child_rules("ExternEntry");
    if entries.is_empty() {
        return false;
    }
    let mut saw_identity = false;
    for entry in entries {
        let target = entry
            .child_rule("TargetGuard")
            .map(|t| t.collect_text().trim().to_owned())
            .unwrap_or_default();
        if !target.is_empty() && target != "c" && target != "js" {
            continue;
        }
        let has_inline_kw = entry
            .children
            .iter()
            .any(|c| c.is_token && c.text == "inline");
        let is_arg1 = entry
            .child_rule("StringToken")
            .is_some_and(|s| s.collect_text().trim() == "\"#1\"");
        if !has_inline_kw || !is_arg1 {
            return false;
        }
        saw_identity = true;
    }
    saw_identity
}

/// The arity of an `extern`: its declared parameters, or the parameters of its function type.
fn extern_arity(ed: &CstNode) -> usize {
    let Some(et) = ed.child_rule("ExternType") else {
        return 0;
    };
    if let Some(dp) = et.child_rule("DeclParams") {
        return dp.child_rules("DeclParam").len();
    }
    et.child_rule("PType")
        .and_then(|p| p.find_first("TArrow"))
        .and_then(|ta| ta.child_rule("TAtom"))
        .map_or(0, |atom| atom.child_rules("ParamTypeX").len())
}

/// The suffix of the symbol of the getter of a top-level `val`'s value (ADR 0058).
const VAL_INIT: &str = "__init";
/// The suffix of the operation label a top-level `val` is read with.
const VAL_LABEL: &str = "__val";

/// The symbol of the function that computes the default value of parameter `p` of `sym`.
pub(crate) fn default_symbol(sym: &str, p: usize) -> String {
    format!("{sym}__default{p}")
}

/// The symbols of the top-level definitions of a module, in declaration order: a name defined
/// twice (the two `int32` externs of `std/num/int32`) gets `@1`, `@2`, ... (ADR 0058).
#[derive(Default)]
pub(crate) struct SymGen(BTreeMap<String, usize>);

impl SymGen {
    /// Whether `raw` already has a top-level definition recorded in this module.
    pub(crate) fn contains(&self, raw: &str) -> bool {
        self.0.contains_key(raw)
    }

    /// The key (`name` or `name@k`) and the symbol of the next definition of `raw`.
    pub(crate) fn sym(&mut self, module: &ModulePath, raw: &str) -> (String, String) {
        let n = self.0.entry(raw.to_owned()).or_insert(0);
        let key = if *n == 0 {
            raw.to_owned()
        } else {
            format!("{raw}@{n}")
        };
        *n += 1;
        let sym = qualified_symbol(module, &key);
        (key, sym)
    }
}

/// What a top-level definition is.
pub(crate) enum DefKind<'a> {
    /// A `FunDecl`.
    Fun(&'a CstNode),
    /// A `ValDecl`.
    Val(&'a CstNode),
    /// An `ExternDecl`.
    Extern(&'a CstNode),
    /// The accessor of a field across one or more constructors of a type.
    Accessor { arms: Vec<(String, usize)> },
    /// Auto-generated predicate `is-<ctor>` of constructor `ctor` (ADR 0078).
    Tester { ctor: String },
    /// The function `<type>/@copy` of the only constructor `ctor` of a type, which `s(k = 3)`
    /// calls: the value, then every field, which defaults to the field of the value (Koka
    /// `synCopyCon`, ADR 0316).
    Copy { ctor: String, fields: usize },
}

/// A top-level function, `val`, `extern` or field accessor of a file.
pub(crate) struct TopDef<'a> {
    pub(crate) raw: String,
    pub(crate) key: String,
    pub(crate) sym: String,
    pub(crate) kind: DefKind<'a>,
}

/// A field shared with the same name and type across every constructor of a multi-constructor type.
pub(crate) struct SharedField<'a> {
    pub(crate) type_name: String,
    pub(crate) name: String,
    pub(crate) owner_ctor: CtorDecl<'a>,
    pub(crate) field_node: &'a CstNode,
    pub(crate) arms: Vec<(String, usize)>,
    pub(crate) public: bool,
}

pub(crate) fn shared_fields<'a>(root: &'a CstNode) -> Vec<SharedField<'a>> {
    let mut by_type: BTreeMap<String, Vec<CtorDecl<'a>>> = BTreeMap::new();
    let mut order = Vec::new();
    for c in ctor_decls(root).into_iter().filter(|c| !c.single) {
        if !by_type.contains_key(&c.type_name) {
            order.push(c.type_name.clone());
        }
        by_type.entry(c.type_name.clone()).or_default().push(c);
    }
    let mut out = Vec::new();
    for type_name in order {
        let ctors = &by_type[&type_name];
        if ctors.len() < 2 {
            continue;
        }
        let first = &ctors[0];
        for (i0, f0) in first.fields.iter().enumerate() {
            let Some(fname) = field_name(f0) else {
                continue;
            };
            let f0_ty = f0
                .child_rule("ParamType")
                .map(CstNode::collect_text)
                .unwrap_or_default();
            let mut arms = vec![(first.name.clone(), i0)];
            let mut public = first.type_pub || is_pub(f0);
            let mut ok = true;
            for c in &ctors[1..] {
                let Some((idx, fc)) = c
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, f)| field_name(f).as_deref() == Some(fname.as_str()))
                else {
                    ok = false;
                    break;
                };
                let fc_ty = fc
                    .child_rule("ParamType")
                    .map(CstNode::collect_text)
                    .unwrap_or_default();
                if fc_ty.trim() != f0_ty.trim() {
                    ok = false;
                    break;
                }
                public |= is_pub(fc);
                arms.push((c.name.clone(), idx));
            }
            if ok {
                out.push(SharedField {
                    type_name: type_name.clone(),
                    name: fname,
                    owner_ctor: first.clone(),
                    field_node: f0,
                    arms,
                    public,
                });
            }
        }
    }
    out
}

/// The top-level definitions of a file: functions, `val`s and `extern`s in declaration order,
/// then the field accessors.
pub(crate) fn top_defs<'a>(root: &'a CstNode, module: &ModulePath) -> Vec<TopDef<'a>> {
    let mut syms = SymGen::default();
    let mut out = Vec::new();
    let mut push = |raw: String, kind: DefKind<'a>| {
        let (key, sym) = syms.sym(module, &raw);
        out.push(TopDef {
            raw,
            key,
            sym,
            kind,
        });
    };
    for td in top_decls(root) {
        if let Some(pd) = td.child_rule("PureDecl") {
            if let Some(fd) = pd.child_rule("FunDecl")
                && let Some(qi) = fd.child_rule("QIdentifier")
            {
                push(qi.collect_text().trim().to_owned(), DefKind::Fun(fd));
            } else if let Some(vd) = pd.child_rule("ValDecl")
                && let Some(b) = vd.child_rule("Binder")
                && let Some(qi) = b.child_rule("QIdentifier")
            {
                push(qi.collect_text().trim().to_owned(), DefKind::Val(vd));
            }
        } else if let Some(ed) = td.child_rule("ExternDecl")
            && let Some(qi) = ed.child_rule("QIdentifier")
        {
            push(qi.collect_text().trim().to_owned(), DefKind::Extern(ed));
        }
    }
    for c in ctor_decls(root).iter().filter(|c| c.single) {
        for (i, f) in c.fields.iter().enumerate() {
            if let Some(name) = field_name(f) {
                push(
                    accessor_name(&c.type_name, &name),
                    DefKind::Accessor {
                        arms: vec![(c.name.clone(), i)],
                    },
                );
            }
        }
        if !c.fields.is_empty() {
            push(
                accessor_name(&c.type_name, COPY_NAME),
                DefKind::Copy {
                    ctor: c.name.clone(),
                    fields: c.fields.len(),
                },
            );
        }
    }
    for sf in shared_fields(root) {
        push(
            accessor_name(&sf.type_name, &sf.name),
            DefKind::Accessor { arms: sf.arms },
        );
    }
    drop(push);
    for c in ctor_decls(root).iter().filter(|c| !c.single) {
        let tname = tester_name(&c.name);
        if !syms.contains(&tname) {
            let (key, sym) = syms.sym(module, &tname);
            out.push(TopDef {
                raw: tname,
                key,
                sym,
                kind: DefKind::Tester {
                    ctor: c.name.clone(),
                },
            });
        }
    }
    out
}

/// The name of the copy function of a type, without the type (ADR 0316).
pub(crate) const COPY_NAME: &str = "@copy";

/// Auto-generated predicate name `is-<to_var_name(ctor)>` (Koka `synTester`, ADR 0078).
fn tester_name(ctor_name: &str) -> String {
    let mut out = String::from("is-");
    let mut chars = ctor_name.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_uppercase() {
            out.push(c.to_ascii_lowercase());
            chars.next();
        } else {
            break;
        }
    }
    out.extend(chars);
    out
}

/// The little-endian 64-bit words of a non-negative integer literal.
fn big_words(digits: &str, radix: u32) -> Option<Vec<u64>> {
    let mut words: Vec<u64> = vec![0];
    for c in digits.chars() {
        let d = u128::from(c.to_digit(radix)?);
        let mut carry = d;
        for w in &mut words {
            let v = u128::from(*w) * u128::from(radix) + carry;
            *w = v as u64;
            carry = v >> 64;
        }
        if carry > 0 {
            words.push(carry as u64);
        }
    }
    Some(words)
}

/// The label of `throw-exn` of `std/core/exn`, which the lowering raises as an exception.
fn exn_label() -> String {
    qualified_symbol(&ModulePath::from_dotted("std/core/exn"), "throw-exn")
}

// ---- the library (ADR 0058) ---------------------------------------------------------

/// The lowering state of one library module: its context and its definitions by symbol.
struct LibState {
    module: &'static LibModule,
    ctx: LowerCtx,
}

/// Every function name an expression calls or makes a closure of.
fn collect_refs(e: &FrontendExpr, out: &mut Vec<String>) {
    use FrontendExpr as E;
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
            collect_refs(value, out);
            collect_refs(body, out);
        }
        E::LetRec { bindings, body } => {
            for b in bindings {
                collect_refs(&b.value, out);
            }
            collect_refs(body, out);
        }
        E::Force(x) | E::Resume(x) | E::Throw(x) | E::Assume { body: x, .. } => {
            collect_refs(x, out);
        }
        E::Join { body, cont, .. } => {
            collect_refs(body, out);
            collect_refs(cont, out);
        }
        E::Jump { args, .. }
        | E::Prim { args, .. }
        | E::MakeCon { fields: args, .. }
        | E::BuiltinCall { args, .. }
        | E::HostCall { args, .. }
        | E::Perform { args, .. } => args.iter().for_each(|a| collect_refs(a, out)),
        E::App { func, args, .. } => {
            out.push(func.clone());
            args.iter().for_each(|a| collect_refs(a, out));
        }
        E::Closure { func, captures } => {
            out.push(func.clone());
            captures.iter().for_each(|a| collect_refs(a, out));
        }
        E::CallClosure { closure, args, .. } => {
            collect_refs(closure, out);
            args.iter().for_each(|a| collect_refs(a, out));
        }
        E::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_refs(scrutinee, out);
            alts.iter().for_each(|a| collect_refs(&a.body, out));
            if let Some(d) = default {
                collect_refs(d, out);
            }
        }
        E::If {
            cond,
            then_br,
            else_br,
        } => {
            collect_refs(cond, out);
            collect_refs(then_br, out);
            collect_refs(else_br, out);
        }
        E::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_refs(body, out);
            handlers.iter().for_each(|h| collect_refs(&h.body, out));
            if let Some((_, r)) = ret {
                collect_refs(r, out);
            }
        }
        E::While { cond, body } => {
            collect_refs(cond, out);
            collect_refs(body, out);
        }
        E::TryCatch { body, handler, .. } => {
            collect_refs(body, out);
            collect_refs(handler, out);
        }
        E::RecordMake { fields } => {
            fields.iter().for_each(|(_, v)| collect_refs(v, out));
        }
        E::RecordGet { record, .. } => collect_refs(record, out),
        E::RecordSet { record, value, .. } => {
            collect_refs(record, out);
            collect_refs(value, out);
        }
    }
}

/// The top-level `val`s of a file, in declaration order: getter symbol.
fn val_syms(root: &CstNode, module: &ModulePath) -> Vec<String> {
    top_defs(root, module)
        .into_iter()
        .filter(|d| matches!(d.kind, DefKind::Val(_)))
        .map(|d| d.sym)
        .collect()
}

/// The inputs in dependency order: a module after the input modules it imports, otherwise in
/// input order.
fn input_order(csts: &[CstNode], paths: &[ModulePath]) -> Vec<usize> {
    fn visit(
        i: usize,
        csts: &[CstNode],
        paths: &[ModulePath],
        seen: &mut BTreeSet<usize>,
        out: &mut Vec<usize>,
    ) {
        if !seen.insert(i) {
            return;
        }
        for imp in import_paths(&csts[i]) {
            if let Some(j) = paths.iter().position(|p| *p == imp) {
                visit(j, csts, paths, seen, out);
            }
        }
        out.push(i);
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for i in 0..csts.len() {
        visit(i, csts, paths, &mut seen, &mut out);
    }
    out
}

/// Add the library code the lowered inputs reach (ADR 0058): each definition of a library
/// module that a lowered function calls, transitively, is lowered in the context of its
/// module. Then `mimoid_entry` evaluates, before `main`, every top-level `val` of the inputs
/// and each `val` of the library the program reads, in module dependency order and
/// declaration order (`I5`); a `val` is read through a tail-resumptive handler of its own
/// operation, installed around the initializers and `main`. A program without `main` has no
/// start: a `val` is computed where it is read, which the lowering allows only for a pure
/// right-hand side (`val_is_pure`).
pub fn compile_library(
    sources: &[SourceText],
    csts: &[CstNode],
    env: &NameEnv,
    mut mods: Vec<FrontendCoreModule>,
) -> Result<Vec<FrontendCoreModule>, String> {
    let owned_csts: Vec<CstNode>;
    let csts = if csts.is_empty() {
        owned_csts = sources
            .iter()
            .map(|s| parse(&s.text))
            .collect::<Result<Vec<_>, _>>()?;
        &owned_csts
    } else {
        csts
    };
    let mut roots = vec![ModulePath::from_dotted(stdlib::CORE)];
    for c in csts {
        roots.extend(import_paths(c));
    }
    let (full_env, lib) = stdlib::with_library(env, &roots)?;
    let full_env = Rc::new(full_env);
    let impure = Rc::new(impure_vals(&full_env));
    let has_main = program_has_main(&full_env);

    // Every library definition by symbol: (module, index in `top_defs`).
    let defs: Vec<Vec<TopDef<'static>>> = lib.iter().map(|m| top_defs(&m.cst, &m.path)).collect();
    let mut index: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for (mi, ds) in defs.iter().enumerate() {
        for (di, d) in ds.iter().enumerate() {
            index.insert(d.sym.clone(), (mi, di));
            match d.kind {
                DefKind::Val(_) => {
                    index.insert(format!("{}{VAL_INIT}", d.sym), (mi, di));
                }
                DefKind::Fun(fd) => {
                    let n = fd
                        .child_rule("FunDef")
                        .and_then(|f| f.child_rule("Parameters"))
                        .map_or(0, |p| p.child_rules("Parameter").len());
                    for p in 0..n {
                        index.insert(default_symbol(&d.sym, p), (mi, di));
                    }
                }
                DefKind::Extern(ed) => {
                    let n = ed
                        .child_rule("ExternType")
                        .and_then(|et| et.child_rule("DeclParams"))
                        .map_or(0, |dp| dp.child_rules("DeclParam").len());
                    for p in 0..n {
                        index.insert(default_symbol(&d.sym, p), (mi, di));
                    }
                }
                DefKind::Copy { fields, .. } => {
                    for p in 1..=fields {
                        index.insert(default_symbol(&d.sym, p), (mi, di));
                    }
                }
                _ => {}
            }
        }
    }

    // Every library constructor default by symbol: (module, ctor index, param index).
    let mut ctor_index: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    let lib_ctors: Vec<Vec<CtorDecl<'static>>> = lib.iter().map(|m| ctor_decls(&m.cst)).collect();
    for (mi, cs) in lib_ctors.iter().enumerate() {
        for (ci, c) in cs.iter().enumerate() {
            let (csym, _) = ctor_symbol(&lib[mi].path, &c.name);
            for (p, f) in c.fields.iter().enumerate() {
                if f.find_first("DefaultExpr").is_some() {
                    ctor_index.insert(default_symbol(&csym, p), (mi, ci, p));
                }
            }
        }
    }

    let mut states: BTreeMap<usize, LibState> = BTreeMap::new();
    let mut read_vals: BTreeSet<String> = BTreeSet::new();
    let mut queue: Vec<String> = Vec::new();
    for m in &mods {
        for f in &m.funcs {
            collect_refs(&f.body, &mut queue);
        }
    }
    let mut done: BTreeSet<String> = BTreeSet::new();
    let ensure_state = |mi: usize, states: &mut BTreeMap<usize, LibState>| -> Result<(), String> {
        if states.contains_key(&mi) {
            return Ok(());
        }
        let m = lib[mi];
        let imports = read_imports(&m.cst, &full_env, &m.path)?;
        let scope = Rc::new(Scope {
            module: m.path.clone(),
            env: full_env.clone(),
            imports,
            impure: impure.clone(),
            has_main,
            embedded: true,
        });
        let checked = typeck::check(&m.cst, &scope, true)?;
        let fresh = Fresh::with_prefix(generated_symbol(&m.path, stdlib::input_index(m.index), ""));
        let mut ctx = LowerCtx::new(scope, fresh, Rc::new(checked.plans), &m.cst);
        ctx.register_program(&m.cst);
        states.insert(mi, LibState { module: m, ctx });
        Ok(())
    };
    while let Some(sym) = queue.pop() {
        if !done.insert(sym.clone()) {
            continue;
        }
        if let Some(&(mi, ci, p)) = ctor_index.get(&sym) {
            ensure_state(mi, &mut states)?;
            let st = states.get_mut(&mi).unwrap();
            let c = &lib_ctors[mi][ci];
            let (csym, _) = ctor_symbol(&lib[mi].path, &c.name);
            let before = st.ctx.funcs.len();
            st.ctx
                .lower_fun_default(&c.fields, p, &csym, &BTreeMap::new(), &BTreeSet::new())
                .map_err(|e| format!("{}.kk: {e}", st.module.path.0.join("/")))?;
            for f in &st.ctx.funcs[before..] {
                collect_refs(&f.body, &mut queue);
            }
            continue;
        }
        let Some(&(mi, di)) = index.get(&sym) else {
            continue;
        };
        ensure_state(mi, &mut states)?;
        let st = states.get_mut(&mi).unwrap();
        let d = &defs[mi][di];
        if has_main && matches!(d.kind, DefKind::Val(_)) && sym == d.sym {
            read_vals.insert(sym.clone());
            queue.push(format!("{sym}{VAL_INIT}"));
        }
        let before = st.ctx.funcs.len();
        st.ctx
            .lower_def(d, &sym)
            .map_err(|e| format!("{}.kk: {e}", st.module.path.0.join("/")))?;
        for f in &st.ctx.funcs[before..] {
            collect_refs(&f.body, &mut queue);
        }
    }

    // The `val`s of the inputs in the order they are evaluated.
    let mut vals: Vec<String> = Vec::new();
    for (mi, m) in lib.iter().enumerate() {
        if states.contains_key(&mi) {
            vals.extend(
                val_syms(&m.cst, &m.path)
                    .into_iter()
                    .filter(|v| read_vals.contains(v)),
            );
        }
    }
    let paths: Vec<ModulePath> = sources
        .iter()
        .zip(csts)
        .map(|(s, c)| module_path(&s.path, c))
        .collect();
    for i in input_order(csts, &paths) {
        vals.extend(val_syms(&csts[i], &paths[i]));
    }
    let has_entry = mods
        .first()
        .is_some_and(|m| m.funcs.iter().any(|f| f.name == "mimoid_entry"));
    if !vals.is_empty() && !has_entry {
        // A program without an entry (a library) has no start: a `val` is computed where it
        // is read.
        let getters: BTreeSet<&String> = vals.iter().collect();
        for f in mods.iter_mut().flat_map(|m| m.funcs.iter_mut()) {
            if getters.contains(&f.name) {
                f.body = app(format!("{}{VAL_INIT}", f.name), Vec::new());
            }
        }
    }
    let masked_effects = mask::collect_masked_effects(
        (mods.iter().flat_map(|m| &m.funcs)).chain(states.values().flat_map(|st| &st.ctx.funcs)),
    );
    let exn_masked = masked_effects.contains(mask::EXN_EFFECT_ID);
    let user_masked: BTreeSet<String> = masked_effects
        .iter()
        .filter(|id| id.as_str() != mask::EXN_EFFECT_ID)
        .cloned()
        .collect();
    if exn_masked {
        let mut mask_fresh = Fresh::with_prefix("_mask");
        for f in mods
            .iter_mut()
            .flat_map(|m| m.funcs.iter_mut())
            .chain(states.values_mut().flat_map(|st| st.ctx.funcs.iter_mut()))
        {
            mask::apply_exn_mask(&mut f.body, &mut mask_fresh);
        }
        if let Some(entry) = mods
            .first_mut()
            .and_then(|m| m.funcs.iter_mut().find(|f| f.name == "mimoid_entry"))
        {
            mask::unwrap_masked_exn_in_entry(entry);
        }
    } else {
        for f in mods
            .iter_mut()
            .flat_map(|m| m.funcs.iter_mut())
            .chain(states.values_mut().flat_map(|st| st.ctx.funcs.iter_mut()))
        {
            mask::strip_exn_mask_sentinels(&mut f.body);
        }
    }
    if !user_masked.is_empty() {
        let mut op_to_eff = BTreeMap::new();
        for (i, c) in csts.iter().enumerate() {
            mask::collect_effect_ops(c, &paths[i], &mut op_to_eff);
        }
        for m in lib {
            mask::collect_effect_ops(&m.cst, &m.path, &mut op_to_eff);
        }
        let mut mask_fresh = Fresh::with_prefix("_effmask");
        let mut shallow_patches = Vec::new();
        for f in mods
            .iter_mut()
            .flat_map(|m| m.funcs.iter_mut())
            .chain(states.values_mut().flat_map(|st| st.ctx.funcs.iter_mut()))
        {
            mask::apply_effect_mask(
                &mut f.body,
                &op_to_eff,
                &user_masked,
                &mut mask_fresh,
                &mut shallow_patches,
            );
        }
        if !shallow_patches.is_empty() {
            let mut by_func: BTreeMap<String, String> = BTreeMap::new();
            for (func, eff_id) in shallow_patches {
                by_func.insert(func, eff_id);
            }
            for f in mods
                .iter_mut()
                .flat_map(|m| m.funcs.iter_mut())
                .chain(states.values_mut().flat_map(|st| st.ctx.funcs.iter_mut()))
            {
                if let Some(eff_id) = by_func.get(&f.name) {
                    mask::patch_shallow_resumes(f, eff_id, &mut mask_fresh);
                }
            }
        }
    }
    if !masked_effects.is_empty()
        && let Some(main_mod) = mods.first_mut()
    {
        mask::register_ctors(main_mod, exn_masked);
        main_mod.funcs.extend(mask::helper_funcs());
    }
    let markers = !masked_effects.is_empty()
        || handler::uses_markers(
            (mods.iter().flat_map(|m| &m.funcs))
                .chain(states.values().flat_map(|st| &st.ctx.funcs)),
        );
    if (markers || !vals.is_empty())
        && has_entry
        && let Some(entry) = mods
            .first_mut()
            .and_then(|m| m.funcs.iter_mut().find(|f| f.name == "mimoid_entry"))
    {
        // Each value lives in a cell. The handlers that read the cells are installed first, so
        // that an initializer can read the values before it; then the initializers fill the
        // cells in order, and `main` runs.
        let cells: Vec<String> = (0..vals.len()).map(|k| format!("_val{k}")).collect();
        let main_body = std::mem::replace(&mut entry.body, unit()); // checked: set below
        let mut body = main_body;
        for (k, v) in vals.iter().enumerate().rev() {
            body = let_in(
                format!("_valinit{k}"),
                prim(
                    PrimOp::RefSet,
                    vec![var(&cells[k]), app(format!("{v}{VAL_INIT}"), Vec::new())],
                ),
                body,
            );
        }
        for (k, v) in vals.iter().enumerate().rev() {
            body = handle_expr(
                body,
                vec![FrontendHandler {
                    op: format!("{v}{VAL_LABEL}"),
                    effect_match: None,
                    params: Vec::new(),
                    kind: HandlerKind::TailResumptive,
                    body: resume_expr(prim(PrimOp::RefGet, vec![var(&cells[k])])),
                }],
                None,
            );
        }
        for c in cells.iter().rev() {
            body = let_in(c, prim(PrimOp::RefNew, vec![unit()]), body); // checked: the initializer sets it
        }
        if !masked_effects.is_empty() {
            body = mask::wrap_entry_masks(body, &masked_effects);
        }
        if markers {
            body = handler::with_markers(body);
        }
        entry.body = body;
        // The values are read under the handlers of the entry only: no function but the
        // entry is exported, so that none is compiled outside the entry.
        let mut out = finish_library(mods, states)?;
        for f in out.iter_mut().flat_map(|m| m.funcs.iter_mut()) {
            if f.name != "mimoid_entry" {
                f.is_pub = false;
            }
        }
        retain_reachable(&mut out);
        return Ok(out);
    }
    finish_library(mods, states)
}

/// The prefix operators, and the `^`, of the standard library for which the type checker
/// selected no operation (ADR 0225), and the number of these operators. For the tests.
#[doc(hidden)]
pub fn library_operators_without_plan() -> Result<(Vec<String>, usize), String> {
    let roots: Vec<ModulePath> = stdlib::EMBEDDED
        .iter()
        .map(|(p, _)| ModulePath::from_dotted(p))
        .collect();
    let (env, lib) = stdlib::with_library(&NameEnv::default(), &roots)?;
    let env = Rc::new(env);
    let mut missing = Vec::new();
    let mut total = 0;
    for m in &lib {
        let scope = Scope {
            module: m.path.clone(),
            env: env.clone(),
            imports: read_imports(&m.cst, &env, &m.path)?,
            impure: Default::default(),
            has_main: false,
            embedded: false,
        };
        let plans = typeck::check(&m.cst, &scope, true)?.plans;
        let ops = m.cst.find_all("PrefixOp").into_iter().chain(
            m.cst
                .find_all("OperatorVar")
                .into_iter()
                .filter(|o| o.collect_text().trim() == "^"),
        );
        for op in ops {
            total += 1;
            if !plans.contains_key(&typeck::key(op)) {
                missing.push(format!(
                    "{}: {}",
                    m.path.dotted(),
                    no_operation(op, op.collect_text().trim())
                ));
            }
        }
    }
    Ok((missing, total))
}

/// Remove the functions that `mimoid_entry` does not reach. The handlers of the values are only
/// around the entry, so a function that reads a value and is never called has no handler.
fn retain_reachable(mods: &mut [FrontendCoreModule]) {
    let bodies: BTreeMap<&str, &FrontendExpr> = mods
        .iter()
        .flat_map(|m| &m.funcs)
        .map(|f| (f.name.as_str(), &f.body))
        .collect();
    let mut reached = BTreeSet::new();
    let mut queue = vec!["mimoid_entry".to_owned()];
    while let Some(name) = queue.pop() {
        if let Some(body) = bodies.get(name.as_str())
            && reached.insert(name)
        {
            collect_refs(body, &mut queue);
        }
    }
    for m in mods {
        m.funcs.retain(|f| reached.contains(&f.name));
    }
}

fn finish_library(
    mut mods: Vec<FrontendCoreModule>,
    states: BTreeMap<usize, LibState>,
) -> Result<Vec<FrontendCoreModule>, String> {
    mods.extend(states.into_values().map(|state| finish_module(state.ctx)));
    Ok(mods)
}

fn finish_module(ctx: LowerCtx) -> FrontendCoreModule {
    let mut module = make_module("koka", ctx.ctors, ctx.funcs);
    if ctx.reads_environment {
        let params = [
            FrontendValType::HeapPtr,
            FrontendValType::HeapPtr,
            FrontendValType::Scalar,
        ];
        module
            .host_effects
            .push(rt_host_effect("rt_env_into", &params));
    }
    if ctx.ensures_directory {
        let params = [FrontendValType::HeapPtr, FrontendValType::Scalar];
        module
            .host_effects
            .push(rt_host_effect("rt_koka_ensure_dir", &params));
    }
    module
}

/// Call a closure. A closure of no parameters takes one unit argument, because mimoid makes
/// closures only of functions with parameters (ADR 0058).
pub(crate) fn call_clo(clo: FrontendExpr, mut args: Vec<FrontendExpr>) -> FrontendExpr {
    if args.is_empty() {
        args.push(unit()); // checked: the call has no argument
    }
    mimoid_lang_common::ir::call_closure(clo, args)
}

/// `/` and `%` of `int` are the Euclidean `(/)` and `(%)` of `std/core/int`
/// (`kk_integer_div`, `kk_integer_mod`), which the extern table lowers (ADR 0058).
fn int_op(op: &str, l: FrontendExpr, r: FrontendExpr) -> TypedExpr {
    let sym = qualified_symbol(&ModulePath::from_dotted("std/core/int"), op);
    TypedExpr::scalar(app(sym, vec![l, r]))
}

/// Whether the right-hand side of a top-level `val` is pure, conservatively: it has no
/// function (`fn`), handler, `with` or `var`, and each name in it is a constructor, `True`,
/// `False`, or a definition of the same module that is a function or `extern` whose declared
/// result has no effect (or `total`), or a `val` that is pure by this rule. Any other name
/// (a local, an import, an unannotated function: `unsafe-total`, `ref`, `delay`) counts as an
/// effect (ADR 0058 `I5`).
pub(crate) fn val_is_pure(vd: &CstNode, defs: &[TopDef<'_>], seen: &mut BTreeSet<String>) -> bool {
    let Some(ble) = vd.child_rule("BlockExpr") else {
        return true;
    };
    if [
        "Lambda",
        "WithStat",
        "HandlerExpr",
        "VarDecl",
        "LocalFunDecl",
    ]
    .iter()
    .any(|k| ble.find_first(k).is_some())
    {
        return false;
    }
    ble.find_all("IdCon").into_iter().all(|ic| {
        let name = ic.collect_text().trim().to_owned();
        let base = name.rsplit('/').next().unwrap_or(&name).to_owned();
        if base.chars().next().is_some_and(char::is_uppercase) {
            return true;
        }
        let matching: Vec<&TopDef<'_>> = defs
            .iter()
            .filter(|d| d.raw == name || d.raw.rsplit('/').next() == Some(base.as_str()))
            .collect();
        !matching.is_empty()
            && matching.iter().all(|d| match d.kind {
                DefKind::Fun(fd) => total_result(
                    fd.child_rule("FunDef")
                        .and_then(|f| f.child_rule("AnnotRes"))
                        .and_then(|a| a.child_rule("TResult")),
                ),
                DefKind::Extern(ed) => total_result(ed.child_rule("ExternType").and_then(|et| {
                    et.child_rule("TResult").or_else(|| {
                        et.child_rule("PType")
                            .and_then(|p| p.find_first("TArrow"))
                            .and_then(|ta| ta.child_rule("TResult"))
                    })
                })),
                DefKind::Val(v) => !seen.insert(d.sym.clone()) || val_is_pure(v, defs, seen),
                DefKind::Accessor { .. } | DefKind::Tester { .. } | DefKind::Copy { .. } => true,
            })
    })
}

/// A declared result type without an effect, or with the effect `total`.
fn total_result(tr: Option<&CstNode>) -> bool {
    let Some(tr) = tr else { return false };
    let atoms = tr.child_rules("TAtom");
    match atoms.as_slice() {
        [_] => true,
        [eff, _] => eff.collect_text().trim() == "total",
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mimoid_lang_common::peghs::{Pos, Span};

    /// Lower the definitions of `source` as a module of the embedded library.
    fn lower_embedded(source: &str) -> String {
        let cst = parse(source).expect("parse");
        let scope = Rc::new(Scope {
            module: ModulePath::from_dotted("std/test"),
            env: Default::default(),
            imports: Vec::new(),
            impure: Rc::new(BTreeMap::new()),
            has_main: true,
            embedded: true,
        });
        let mut ctx = LowerCtx::new(
            scope,
            Fresh::with_prefix("test"),
            Rc::new(BTreeMap::new()),
            &cst,
        );
        ctx.lower_program(&cst, false, &[]).expect("lower");
        format!("{:?}", ctx.funcs)
    }

    #[test]
    fn adr0307_i2_i3_a_library_form_without_a_lowering_becomes_a_stop() {
        for (source, message) in [
            ("fun f()\n  _\n", "2:3: unsupported expression `Atom`"),
            (
                "fun f(x)\n  match x\n    (fst = a, _) -> 1\n    _ -> 2\n",
                "3:6: unsupported pattern `NamedPattern`",
            ),
            (
                "fun f((fst = a, _))\n  1\n",
                "1:8: unsupported pattern `NamedPattern`",
            ),
        ] {
            let funcs = lower_embedded(source);
            assert!(
                funcs.contains(&format!("std/test.kk:{message}"))
                    && funcs.contains("__unsupported"),
                "{funcs}"
            );
        }
    }

    #[test]
    fn combine_op_rejects_an_operator_without_plan() {
        let scope = Rc::new(Scope {
            module: ModulePath::from_dotted("main"),
            env: Default::default(),
            imports: Vec::new(),
            impure: Rc::new(BTreeMap::new()),
            has_main: false,
            embedded: false,
        });
        let node = CstNode {
            kind: "OpExpr".to_owned(),
            label: None,
            span: Span {
                start: Pos {
                    line: 3,
                    column: 7,
                    offset: 0,
                },
                end: Pos {
                    line: 3,
                    column: 9,
                    offset: 2,
                },
            },
            is_token: false,
            text: String::new(),
            children: Vec::new(),
        };
        let mut ctx = LowerCtx::new(
            scope,
            Fresh::with_prefix("test"),
            Rc::new(BTreeMap::new()),
            &node,
        );
        let l = TypedExpr::scalar(int(1));
        let r = TypedExpr::scalar(int(2));
        let mut err = None;
        let _ = ctx.combine_op(&node, "==", l, r, &BTreeMap::new(), &mut err);
        let msg = err.expect("an operator without a plan must be an error");
        assert!(
            msg.contains("3:7: no operation for operator =="),
            "unexpected error: {msg}"
        );
    }
}
