//! CST -> `FrontendCoreModule` lowering for F# via `libpeghs` (`FSharp.hpeg`).

use crate::number::{Number, Value};
use crate::typeck::{LIST, SEQ, UNIT, argument_of, core_of, is_plain};
use mimoid::frontend_ir::{FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, PrimOp};
use mimoid_lang_common::ast_kit::{
    Pat, PatArm, collect_free_vars, compile_pat_arms, resolve_group_captures,
};
use mimoid_lang_common::cli::ModuleFrontend;
use mimoid_lang_common::escape;
use mimoid_lang_common::infer::place_of;
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, case_expr, clean_sym, float_lit, if_else, int, let_in,
    make_con, make_mimoid_entry, make_module, prim, rt_println, simple_fn, str_lit, throw_expr,
    try_catch, unit, var, while_loop,
};
use mimoid_lang_common::names::{
    ExportedName, LiteralValue, ModuleEntry, ModuleInterface, ModulePath, NameEnv, NameKind,
    TypeMemberExport, generated_symbol, qualified_symbol,
};
use mimoid_lang_common::peghs::{CstNode, PeghsGrammar, unknown_module, unsupported_declaration};
use mimoid_lang_common::types::Ty;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;

mod choose;
mod format;
mod operators;
mod single;

use choose::TypeFunctions;
pub(crate) use operators::{operator_name, prefix_name};

const FSHARP_GRAMMAR: &str = include_str!("../grammar/FSharp.hpeg");
const FSHARP_TRIVIA: &[&str] = &["Ws", "LineComment", "BlockComment", "Directive"];

const TAG_NIL: u32 = 100;
const TAG_CONS: u32 = 101;
const TAG_NONE: u32 = 102;
const TAG_SOME: u32 = 103;
const TAG_TUPLE2: u32 = 104;
const TAG_TUPLE3: u32 = 105;
const TAG_TUPLE4: u32 = 106;
const TAG_OK: u32 = 107;
const TAG_ERROR: u32 = 108;
const TAG_VALUE_NONE: u32 = 109;
const TAG_VALUE_SOME: u32 = 110;

const FSHARP_CORE_SRC: &str = include_str!("../lib/FSharpCore.fs");

/// The number of characters of an expression that an error shows.
const MAX_SHOWN: usize = 60;

/// Root namespaces of the .NET and F# standard libraries. An `open` of one of them, or of a
/// namespace or module under them, is skipped instead of reported as an unknown module until
/// a later ADR adds the standard library (ADR 0052).
pub const STDLIB_ROOTS: &[&str] = &["System", "Microsoft", "FSharp"];

/// FSharp.Core modules that are not yet provided from embedded source and are skipped when
/// opened (ADR 0052, ADR 0079). Modules implemented in `FSharpCore.fs` are resolved through
/// `NameEnv`.
pub const STDLIB_MODULES: &[&str] = &[
    "Array2D",
    "Array3D",
    "Array4D",
    "Checked",
    "Event",
    "ExtraTopLevelOperators",
    "LanguagePrimitives",
    "Lazy",
    "Observable",
];

fn is_stdlib_module(path: &[String]) -> bool {
    match path {
        [] => false,
        [one] => STDLIB_ROOTS.contains(&one.as_str()) || STDLIB_MODULES.contains(&one.as_str()),
        [first, ..] => STDLIB_ROOTS.contains(&first.as_str()),
    }
}

fn grammar() -> Result<&'static PeghsGrammar, String> {
    static GRAMMAR: OnceLock<PeghsGrammar> = OnceLock::new();
    if let Some(g) = GRAMMAR.get() {
        return Ok(g);
    }
    let loaded = PeghsGrammar::load(FSHARP_GRAMMAR, None)?;
    let _ = GRAMMAR.set(loaded);
    GRAMMAR
        .get()
        .ok_or_else(|| "failed to cache FSharp grammar".to_owned())
}

pub fn dump_cst(source: &str) -> Result<String, String> {
    let out = grammar()?.parse_cst(source, FSHARP_TRIVIA)?;
    Ok(out.cst.debug_tree(8))
}

/// The F# frontend for the two-phase CLI driver (ADR 0052, ADR 0079).
pub const FRONTEND: ModuleFrontend = ModuleFrontend {
    parse: |src| parse(&src.text),
    collect_interface: |src, cst, idx| collect_interface(&src.path, cst, idx),
    compile_source: |src, cst, idx, is_entry, env| {
        compile_source(&src.path, cst, idx, is_entry, env)
    },
    dump_cst,
    compile_library: Some(compile_fsharp_library),
    infer: Some(crate::typeck::infer),
};

pub(crate) const FSCORE_PATH: &str = "FSharpCore.fs";

/// The modules of the embedded library.
pub(crate) const CORE_CHUNKS: [&str; 14] = [
    "Operators",
    "Option",
    "ValueOption",
    "Result",
    "__CoreList",
    "List",
    "Array",
    "Seq",
    "String",
    "Map",
    "Set",
    "Printf",
    "Async",
    "Builders",
];

fn fsharp_core_chunk_sources() -> &'static Vec<(String, String)> {
    static SPLIT: OnceLock<Vec<(String, String)>> = OnceLock::new();
    SPLIT.get_or_init(|| {
        let mut chunks: Vec<(String, String)> = Vec::new();
        let mut cur_name: Option<String> = None;
        let mut cur_lines: Vec<&str> = Vec::new();
        let mut pending_attr: Option<&str> = None;
        for line in FSHARP_CORE_SRC.lines() {
            if line == "namespace global" && cur_name.is_none() {
                continue;
            }
            if line == "[<AutoOpen>]" {
                pending_attr = Some(line);
                continue;
            }
            if let Some(rest) = line.strip_prefix("module ")
                && let Some(mname) = rest.split([' ', '=']).next()
                && !mname.is_empty()
            {
                if let Some(prev) = cur_name.take() {
                    chunks.push((
                        prev,
                        format!("namespace global\n{}\n", cur_lines.join("\n")),
                    ));
                    cur_lines.clear();
                }
                cur_name = Some(mname.to_owned());
                if let Some(attr) = pending_attr.take() {
                    cur_lines.push(attr);
                }
                cur_lines.push(line);
                continue;
            }
            if let Some(attr) = pending_attr.take() {
                cur_lines.push(attr);
            }
            if cur_name.is_some() {
                cur_lines.push(line);
            }
        }
        if let Some(prev) = cur_name.take() {
            chunks.push((
                prev,
                format!("namespace global\n{}\n", cur_lines.join("\n")),
            ));
        }
        chunks
    })
}

type ParsedCoreChunk = Result<(CstNode, ModuleInterface), String>;

pub(crate) fn fsharp_core_chunk(
    name: &str,
) -> Result<Option<&'static (CstNode, ModuleInterface)>, String> {
    static CACHE: OnceLock<BTreeMap<String, OnceLock<ParsedCoreChunk>>> = OnceLock::new();
    let map = CACHE.get_or_init(|| {
        fsharp_core_chunk_sources()
            .iter()
            .map(|(n, _)| (n.clone(), OnceLock::new()))
            .collect()
    });
    let Some(cell) = map.get(name) else {
        return Ok(None);
    };
    let res = cell.get_or_init(|| {
        let src = fsharp_core_chunk_sources()
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, s)| s.as_str())
            .unwrap_or("");
        let cst = parse(src)?;
        let iface = collect_interface(Path::new(FSCORE_PATH), &cst, usize::MAX)?;
        Ok((cst, iface))
    });
    match res {
        Ok(pair) => Ok(Some(pair)),
        Err(e) => Err(e.clone()),
    }
}

pub(crate) fn contains_ident(haystack: &str, word: &str) -> bool {
    let mut start = 0;
    let hb = haystack.as_bytes();
    while let Some(pos) = haystack[start..].find(word) {
        let idx = start + pos;
        let end = idx + word.len();
        let before_ok = idx == 0 || !(hb[idx - 1].is_ascii_alphanumeric() || hb[idx - 1] == b'_');
        let after_ok = end == hb.len()
            || !(hb[end].is_ascii_alphanumeric() || hb[end] == b'_' || hb[end] == b'\'');
        if before_ok && after_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

pub(crate) fn needed_fsharp_core_chunks_for_cst(cst: &CstNode) -> BTreeSet<&'static str> {
    let tokens = cst.collect_tokens();
    let mut out = BTreeSet::new();
    out.insert("Operators");
    let candidates = [
        ("Option", &["Option"][..]),
        ("ValueOption", &["ValueOption"]),
        ("Result", &["Result"]),
        ("List", &["List"]),
        ("Array", &["Array"]),
        ("Seq", &["Seq"]),
        ("String", &["String"]),
        ("Map", &["Map"]),
        ("Set", &["Set"]),
        ("Printf", &["Printf", "sprintf"]),
        ("Async", &["Async"]),
        ("Builders", &["seq", "async", "SeqBuilder", "AsyncBuilder"]),
    ];
    for (chunk, needles) in candidates {
        if tokens
            .iter()
            .any(|(_, t)| needles.iter().any(|w| contains_ident(t, w)))
        {
            out.insert(chunk);
        }
    }
    if out.contains("Builders") {
        out.insert("Async");
        out.insert("__CoreList");
    }
    if tokens.iter().any(|(_, t)| t.contains('@')) {
        out.insert("List");
    }
    // A loop over a collection calls functions of the library that the source does not name.
    if tokens.iter().any(|(_, t)| *t == "for") {
        out.extend(["List", "Array", "String"]);
    }
    // `xs.Length`
    if tokens.iter().any(|(_, t)| *t == "Length") {
        out.insert("__CoreList");
    }
    if ["List", "Array", "Seq", "String", "Map", "Set"]
        .iter()
        .any(|c| out.contains(c))
    {
        out.insert("__CoreList");
    }
    out
}

pub(crate) fn with_fsharp_core_env_for_chunks<'a>(
    user_env: &NameEnv,
    chunks: impl IntoIterator<Item = &'a str>,
) -> Result<NameEnv, String> {
    let mut full = user_env.clone();
    for chunk in chunks {
        if let Some((_, iface)) = fsharp_core_chunk(chunk)? {
            for entry in &iface.modules {
                if entry.path.0.is_empty() && full.has_module(&entry.path) {
                    continue;
                }
                if !full.has_module(&entry.path) {
                    full.modules.insert(entry.path.clone(), entry.clone());
                }
            }
        }
    }
    Ok(full)
}

fn collect_expr_refs(e: &FrontendExpr, out: &mut Vec<String>) {
    let mut stack = vec![e];
    while let Some(cur) = stack.pop() {
        match cur {
            FrontendExpr::Var(_)
            | FrontendExpr::IntLit(_)
            | FrontendExpr::BoolLit(_)
            | FrontendExpr::StrLit(_)
            | FrontendExpr::HostOpaqueLit { .. }
            | FrontendExpr::BigIntLit { .. }
            | FrontendExpr::FloatLit(_)
            | FrontendExpr::UnitLit
            | FrontendExpr::Erased => {}
            FrontendExpr::Let { value, body, .. } | FrontendExpr::LetThunk { value, body, .. } => {
                stack.push(value);
                stack.push(body);
            }
            FrontendExpr::LetRec { bindings, body } => {
                for b in bindings {
                    stack.push(&b.value);
                }
                stack.push(body);
            }
            FrontendExpr::Force(inner)
            | FrontendExpr::Resume(inner)
            | FrontendExpr::Throw(inner)
            | FrontendExpr::Assume { body: inner, .. } => stack.push(inner),
            FrontendExpr::Join { body, cont, .. } => {
                stack.push(body);
                stack.push(cont);
            }
            FrontendExpr::Jump { args, .. }
            | FrontendExpr::Prim { args, .. }
            | FrontendExpr::MakeCon { fields: args, .. }
            | FrontendExpr::BuiltinCall { args, .. }
            | FrontendExpr::HostCall { args, .. }
            | FrontendExpr::Perform { args, .. } => stack.extend(args.iter()),
            FrontendExpr::App { func, args, .. }
            | FrontendExpr::Closure {
                func,
                captures: args,
            } => {
                out.push(func.clone());
                stack.extend(args.iter());
            }
            FrontendExpr::CallClosure { closure, args, .. } => {
                stack.push(closure);
                stack.extend(args.iter());
            }
            FrontendExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                stack.push(scrutinee);
                for a in alts {
                    stack.push(&a.body);
                }
                if let Some(d) = default {
                    stack.push(d);
                }
            }
            FrontendExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push(cond);
                stack.push(then_br);
                stack.push(else_br);
            }
            FrontendExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                stack.push(body);
                for h in handlers {
                    stack.push(&h.body);
                }
                if let Some((_, r)) = ret {
                    stack.push(r);
                }
            }
            FrontendExpr::While { cond, body } => {
                stack.push(cond);
                stack.push(body);
            }
            FrontendExpr::TryCatch { body, handler, .. } => {
                stack.push(body);
                stack.push(handler);
            }
            FrontendExpr::RecordMake { fields } => {
                for (_, v) in fields {
                    stack.push(v);
                }
            }
            FrontendExpr::RecordGet { record, .. } => stack.push(record),
            FrontendExpr::RecordSet { record, value, .. } => {
                stack.push(record);
                stack.push(value);
            }
        }
    }
}

/// Compile missing `FSharp.Core` modules from embedded source and append reachable functions
/// (ADR 0079).
pub fn compile_fsharp_library(
    _sources: &[mimoid_lang_common::cli::SourceText],
    _csts: &[CstNode],
    user_env: &NameEnv,
    mut mods: Vec<FrontendCoreModule>,
) -> Result<Vec<FrontendCoreModule>, String> {
    // Wire top-level `do` initializers in input order at the start of `mimoid_entry` (ADR 0080).
    let init_syms: Vec<String> = mods
        .iter()
        .flat_map(|m| m.funcs.iter())
        .filter(|f| f.name.starts_with("__mimoid_init_"))
        .map(|f| f.name.clone())
        .collect();
    if !init_syms.is_empty() {
        for m in &mut mods {
            if let Some(entry_fn) = m.funcs.iter_mut().find(|f| f.name == "mimoid_entry") {
                let mut wrapped = std::mem::replace(&mut entry_fn.body, unit());
                for (i, isym) in init_syms.iter().enumerate().rev() {
                    wrapped = let_in(format!("_do_init_{i}"), app(isym, Vec::new()), wrapped);
                }
                entry_fn.body = wrapped;
                break;
            }
        }
    }

    let mut existing_funcs: BTreeSet<String> = BTreeSet::new();
    let mut queue = Vec::new();
    for m in &mods {
        for f in &m.funcs {
            existing_funcs.insert(f.name.clone());
            collect_expr_refs(&f.body, &mut queue);
        }
    }
    let mut needed_chunks: BTreeSet<&'static str> = BTreeSet::new();
    for sym in &queue {
        let prefix = sym.split("__").next().unwrap_or("");
        for chunk in CORE_CHUNKS {
            if prefix == chunk {
                needed_chunks.insert(chunk);
            }
        }
    }
    if needed_chunks.contains("Builders") {
        needed_chunks.insert("Async");
        needed_chunks.insert("__CoreList");
    }
    if ["List", "Array", "Seq", "String", "Map", "Set"]
        .iter()
        .any(|c| needed_chunks.contains(c))
    {
        needed_chunks.insert("__CoreList");
    }
    if needed_chunks.is_empty() {
        return Ok(mods);
    }
    needed_chunks.insert("Operators");

    let full_env = Rc::new(with_fsharp_core_env_for_chunks(
        user_env,
        needed_chunks.iter().copied(),
    )?);
    let mut ctx = LowerCtx::new(ModulePath::default(), usize::MAX, full_env);
    ctx.is_stdlib_unit = true;
    for chunk in &needed_chunks {
        let Some((cst, _)) = fsharp_core_chunk(chunk)? else {
            continue;
        };
        let scopes = file_scopes(Path::new(FSCORE_PATH), cst);
        for scope in &scopes {
            if scope.path.0.is_empty() {
                for d in &scope.decls {
                    if let Some((name, inner, _)) = nested_module(d) {
                        let sub_path = scope.path.child(&name);
                        if !user_env.has_module(&sub_path) {
                            ctx.lower_module(sub_path, &inner, false)?;
                        }
                    }
                }
            } else if !user_env.has_module(&scope.path) {
                ctx.lower_module(scope.path.clone(), &scope.decls, false)?;
            }
        }
    }
    let all_funcs = ctx.funcs.take();
    let func_map: BTreeMap<String, FrontendFunc> =
        all_funcs.into_iter().map(|f| (f.name.clone(), f)).collect();
    let mut needed: BTreeSet<String> = BTreeSet::new();
    while let Some(sym) = queue.pop() {
        if existing_funcs.contains(&sym) || !needed.insert(sym.clone()) {
            continue;
        }
        if let Some(f) = func_map.get(&sym) {
            collect_expr_refs(&f.body, &mut queue);
        }
    }
    if needed.is_empty() {
        return Ok(mods);
    }
    let funcs: Vec<FrontendFunc> = needed
        .into_iter()
        .filter_map(|sym| func_map.get(&sym).cloned())
        .collect();
    let ctors = ctx.ctors.borrow().clone();
    mods.push(make_module("fsharp", ctors, funcs));
    Ok(mods)
}

pub fn parse(source: &str) -> Result<CstNode, String> {
    Ok(grammar()?.parse_cst(source, FSHARP_TRIVIA)?.cst)
}

/// The modules and names one file defines (ADR 0052): each `namespace` and the `module A.B`
/// header or, without either, the module of the capitalized file stem; then each nested
/// `module M =` as its own entry with its full path (ADR 0056). `private` functions and the
/// union cases of a `private` type are not public; `internal` ones are. A union case is
/// listed under its own name and under `Type.Case`. `[<AutoOpen>]` sets the entry's
/// `auto_open`.
pub fn collect_interface(
    path: &Path,
    cst: &CstNode,
    input_index: usize,
) -> Result<ModuleInterface, String> {
    let is_sig = path.extension().and_then(|e| e.to_str()) == Some("fsi");
    let mut modules = Vec::new();
    for scope in file_scopes(path, cst) {
        collect_module(
            &scope.path,
            &scope.decls,
            scope.auto_open,
            is_sig,
            input_index,
            &mut modules,
        );
    }
    Ok(ModuleInterface {
        input_index,
        modules,
    })
}

/// Push the entry of the module `module` with `decls`, then those of its nested modules.
fn collect_module(
    module: &ModulePath,
    decls: &[&CstNode],
    auto_open: bool,
    is_sig: bool,
    input_index: usize,
    out: &mut Vec<ModuleEntry>,
) {
    if is_sig {
        let sig_names = collect_fsi_public_names(decls);
        out.push(ModuleEntry {
            auto_open,
            signature_public: Some(sig_names),
            ..ModuleEntry::new(module.clone(), Vec::new())
        });
        for (name, inner, inner_auto_open) in decls.iter().filter_map(|d| nested_module(d)) {
            collect_module(
                &module.child(&name),
                &inner,
                inner_auto_open,
                true,
                input_index,
                out,
            );
        }
        return;
    }
    let mut ctx = LowerCtx::new(module.clone(), input_index, Rc::new(NameEnv::default()));
    ctx.register_decls(decls);
    let functions = ctx.module_fns.iter().map(|name| {
        let symbol = ctx.top_sym(name);
        let arity = ctx.fn_arities.get(&symbol).copied().unwrap_or(0);
        ExportedName {
            name: name.clone(),
            kind: if arity == 0 {
                NameKind::Value
            } else {
                NameKind::Function { arity }
            },
            symbol,
            public: !ctx.private_names.contains(name),
        }
    });
    let ctors = ctx
        .known_ctors
        .iter()
        .map(|(name, (symbol, tag, arity))| ExportedName {
            name: name.clone(),
            symbol: symbol.clone(),
            kind: NameKind::Constructor {
                tag: *tag,
                arity: *arity,
            },
            public: !ctx.private_names.contains(name),
        });
    let fields = ctx.records.iter().enumerate().flat_map(|(decl, record)| {
        let names = record.fields.iter().enumerate();
        names.map(move |(index, name)| ExportedName {
            name: name.clone(),
            symbol: record.ctor.clone(),
            kind: NameKind::Field {
                tag: record.tag,
                arity: record.fields.len(),
                index,
                // The lowering of F# does not ask whether a field is mutable.
                mutable: false,
                decl,
            },
            public: !record.private,
        })
    });
    let names = functions.chain(ctors).chain(fields).collect();
    let type_infos: BTreeMap<String, TypeMemberExport> = ctx
        .type_infos
        .iter()
        .map(|(k, v)| (k.clone(), v.to_export()))
        .collect();
    out.push(ModuleEntry {
        auto_open,
        literals: ctx.literals.clone(),
        type_infos,
        ret_types: ctx.fn_ret_type.clone(),
        ..ModuleEntry::new(module.clone(), names)
    });
    for (name, inner, inner_auto_open) in decls.iter().filter_map(|d| nested_module(d)) {
        collect_module(
            &module.child(&name),
            &inner,
            inner_auto_open,
            false,
            input_index,
            out,
        );
    }
}

pub fn compile_source(
    path: &Path,
    cst: &CstNode,
    input_index: usize,
    is_entry: bool,
    env: &NameEnv,
) -> Result<FrontendCoreModule, String> {
    let is_sig = path.extension().and_then(|e| e.to_str()) == Some("fsi");
    if is_sig {
        return Ok(make_module("fsharp", CtorRegistry::new(), Vec::new()));
    }
    let chunks = needed_fsharp_core_chunks_for_cst(cst);
    let full_env = with_fsharp_core_env_for_chunks(env, chunks)?;
    let scopes = file_scopes(path, cst);
    let module = scopes
        .first()
        .map_or_else(|| module_path_from_path(path), |s| s.path.clone());
    let mut ctx = LowerCtx::new(module, input_index, Rc::new(full_env));
    ctx.lower_file(cst, &scopes, is_entry)?;
    if !ctx.init_exprs.is_empty() {
        let init_sym = format!("__mimoid_init_{input_index}");
        let exprs = std::mem::take(&mut ctx.init_exprs);
        let mut seq_e = unit();
        for (idx, e) in exprs.into_iter().enumerate().rev() {
            seq_e = let_in(format!("_top_do_{idx}"), e, seq_e);
        }
        ctx.funcs
            .borrow_mut()
            .push(simple_fn(init_sym, true, Vec::new(), seq_e));
    }
    let ctors = ctx.ctors.borrow().clone();
    let mut funcs = ctx.funcs.take();
    funcs.append(&mut ctx.type_functions.borrow_mut().funcs);
    Ok(make_module("fsharp", ctors, funcs))
}

/// A top-level namespace or module of a file and its declarations (ADR 0056).
pub(crate) struct FileScope<'a> {
    pub(crate) path: ModulePath,
    pub(crate) decls: Vec<&'a CstNode>,
    auto_open: bool,
}

/// The namespaces of a file (`namespace global` is the root path), its `module A.B` header,
/// or, for a file with neither, the implicit module of the capitalized file stem (ADR 0056).
pub(crate) fn file_scopes<'a>(path: &Path, root: &'a CstNode) -> Vec<FileScope<'a>> {
    let Some(fb) = root.child_rule("FileBody") else {
        return Vec::new();
    };
    fb.children
        .iter()
        .filter(|c| !c.is_token)
        .filter_map(|c| match c.kind.as_str() {
            "Namespace" => Some(FileScope {
                path: c
                    .child_rule("LongIdent")
                    .map(long_ident_path)
                    .unwrap_or_default(),
                decls: decls_of(c),
                auto_open: false,
            }),
            "NamedModule" => Some(FileScope {
                path: c
                    .child_rule("LongIdent")
                    .map_or_else(|| module_path_from_path(path), long_ident_path),
                decls: decls_of(c),
                auto_open: has_attribute(c, "AutoOpen"),
            }),
            "ModuleDeclsAt" => Some(FileScope {
                path: module_path_from_path(path),
                decls: c.child_rules("ModuleDecl"),
                auto_open: false,
            }),
            _ => None,
        })
        .collect()
}

/// The implicit module of a file without a header: its stem with the first letter
/// capitalized (ADR 0056).
pub(crate) fn module_path_from_path(path: &Path) -> ModulePath {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Main");
    let mut chars = stem.chars();
    let name = match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => "Main".to_owned(),
    };
    ModulePath(vec![name])
}

/// `A.B` as a module path (ADR 0052).
fn long_ident_path(li: &CstNode) -> ModulePath {
    ModulePath::from_dotted(&li.collect_text().replace(char::is_whitespace, ""))
}

/// The declarations of a `namespace` or `module A.B` (its `ModuleDeclsAt` child).
fn decls_of(node: &CstNode) -> Vec<&CstNode> {
    node.child_rule("ModuleDeclsAt")
        .map(|d| d.child_rules("ModuleDecl"))
        .unwrap_or_default()
}

/// Whether the `Attributes` child of `node` has `[<name>]` (or `[<...name>]`,
/// `[<nameAttribute>]`).
fn has_attribute(node: &CstNode, name: &str) -> bool {
    node.child_rule("Attributes").is_some_and(|attrs| {
        attrs.find_all("Attribute").iter().any(|a| {
            a.child_rule("LongIdentNoSp").is_some_and(|li| {
                let text = li.collect_text();
                let last = text.trim().rsplit('.').next().unwrap_or_default();
                last == name || last.strip_suffix("Attribute") == Some(name)
            })
        })
    })
}

/// A nested `module M = <declarations>` (ADR 0056): its name, its declarations and whether it
/// is `[<AutoOpen>]`. A module abbreviation `module M = A.B` is not one; the grammar reads
/// its right-hand side as a `LongIdent` or as a body of one dotted-name expression.
pub(crate) fn nested_module(d: &CstNode) -> Option<(String, Vec<&CstNode>, bool)> {
    let mda = d
        .child_rule("ModuleDeclCore")?
        .child_rule("ModuleDefn")?
        .child_rule("ModuleDefnAt")?;
    let name = mda.child_rule("IdentTok")?.collect_text().trim().to_owned();
    let body = mda.child_rule("ModuleBody")?;
    let decls = decls_of(body);
    let abbreviation = body.child_rule("LongIdent").is_some()
        || matches!(decls.as_slice(), [only] if only
            .child_rule("ModuleDeclCore")
            .and_then(|c| c.child_rule("SeqItem"))
            .is_some_and(|si| is_dotted_name(si.collect_text().trim())));
    (!abbreviation).then(|| (name, decls, has_attribute(d, "AutoOpen")))
}

/// `A.B.C`: identifiers joined by dots.
fn is_dotted_name(text: &str) -> bool {
    !text.is_empty()
        && text.split('.').all(|part| {
            let mut chars = part.chars();
            chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
                && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '\'')
        })
}

/// `private` among the `Access` children of `node`.
fn is_private(node: &CstNode) -> bool {
    node.child_rules("Access")
        .iter()
        .any(|a| a.collect_text().trim() == "private")
}

/// `<line>:<column>: unresolved name `<name>``, at `node` (ADR 0052). Like
/// `peghs::unresolved_name`, but with the name given, for references whose node holds more
/// than the name (a call head followed by its parenthesized argument).
fn unresolved_at(node: &CstNode, name: &str) -> String {
    error_at(node, &format!("unresolved name `{name}`"))
}

/// The text of `node` with one space where the source has spaces, newlines or comments.
fn source_text(node: &CstNode) -> String {
    fn leaves(node: &CstNode) -> Vec<&CstNode> {
        if node.is_token {
            return vec![node];
        }
        node.children.iter().flat_map(leaves).collect()
    }
    let (text, _) = leaves(node)
        .into_iter()
        .fold((String::new(), None), |(text, end), leaf| {
            let is_apart = end.is_some_and(|end| end < leaf.span.start.offset);
            let space = if is_apart { " " } else { "" };
            (text + space + &leaf.text, Some(leaf.span.end.offset))
        });
    text
}

/// The error for an expression that has no lowering. The text of a long expression is cut.
fn unsupported_expression(node: &CstNode) -> String {
    let text = source_text(node);
    let mut chars = text.trim().chars();
    let shown: String = chars.by_ref().take(MAX_SHOWN).collect();
    let more = if chars.next().is_some() { "..." } else { "" };
    error_at(node, &format!("unsupported expression `{shown}{more}`"))
}

fn unsupported_pattern(node: &CstNode) -> String {
    let text = node.collect_text();
    error_at(node, &format!("unsupported pattern `{}`", text.trim()))
}

fn unsupported_type_test(target: &CstNode) -> String {
    let why = format!(
        "unsupported type test `:? {}`: the type of the value is not known at compile time",
        target.collect_text().trim()
    );
    error_at(target, &why)
}

/// The exception of a `match` or a binding whose patterns do not take the value. An exception is
/// its message.
fn incomplete_match() -> FrontendExpr {
    throw_expr(str_lit("The match cases were incomplete"))
}

fn error_at(node: &CstNode, why: &str) -> String {
    format!("{}:{}: {why}", node.span.start.line, node.span.start.column)
}

#[derive(Debug, Clone)]
enum Binding {
    Val {
        var: String,
        is_float: bool,
        is_array: bool,
        is_string: bool,
        type_name: Option<String>,
    },
    MutCell {
        cell: String,
        is_float: bool,
        is_array: bool,
        is_string: bool,
        type_name: Option<String>,
    },
    LocalFn {
        sym: String,
        caps: Vec<String>,
        ret_float: bool,
        arity: usize,
    },
}

impl Binding {
    fn val(var: String, is_float: bool, is_array: bool, is_string: bool) -> Self {
        Self::Val {
            var,
            is_float,
            is_array,
            is_string,
            type_name: None,
        }
    }

    fn val_typed(
        var: String,
        is_float: bool,
        is_array: bool,
        is_string: bool,
        type_name: Option<String>,
    ) -> Self {
        Self::Val {
            var,
            is_float,
            is_array,
            is_string,
            type_name,
        }
    }
}

#[derive(Debug, Clone)]
struct TypedExpr {
    expr: FrontendExpr,
    is_float: bool,
    is_array: bool,
    is_string: bool,
    type_name: Option<String>,
    /// The type that the inference found, when every part of it is known (ADR 0303).
    ty: Option<Ty>,
}

impl TypedExpr {
    fn scalar(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: false,
            is_string: false,
            type_name: None,
            ty: None,
        }
    }

    fn float(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: true,
            is_array: false,
            is_string: false,
            type_name: None,
            ty: None,
        }
    }

    fn array(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: true,
            is_string: false,
            type_name: None,
            ty: None,
        }
    }

    fn string(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: false,
            is_string: true,
            type_name: None,
            ty: None,
        }
    }

    fn with_type_name(mut self, type_name: Option<String>) -> Self {
        self.type_name = type_name;
        self
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RecordDef {
    pub(crate) name: String,
    pub(crate) ctor: String,
    pub(crate) tag: u32,
    pub(crate) fields: Vec<String>,
    /// The type or its representation is `private`.
    private: bool,
}

#[derive(Debug, Clone, Default)]
struct TypeMemberInfo {
    type_name: String,
    ctor_sym: Option<String>,
    ctor_tag: Option<u32>,
    ctor_fields: Vec<(String, bool)>,
    ctor_arity: usize,
    methods: BTreeMap<String, (String, usize, bool, bool)>,
    vtable_sym: Option<String>,
    vtable_tag: Option<u32>,
    vtable_slots: Vec<String>,
    is_interface: bool,
}

impl TypeMemberInfo {
    fn to_export(&self) -> TypeMemberExport {
        TypeMemberExport {
            type_name: self.type_name.clone(),
            ctor_sym: self.ctor_sym.clone(),
            ctor_tag: self.ctor_tag,
            ctor_arity: self.ctor_arity,
            methods: self.methods.clone(),
            vtable_sym: self.vtable_sym.clone(),
            vtable_tag: self.vtable_tag,
            vtable_slots: self.vtable_slots.clone(),
        }
    }

    fn from_export(e: &TypeMemberExport) -> Self {
        Self {
            type_name: e.type_name.clone(),
            ctor_sym: e.ctor_sym.clone(),
            ctor_tag: e.ctor_tag,
            ctor_fields: Vec::new(),
            ctor_arity: e.ctor_arity,
            methods: e.methods.clone(),
            vtable_sym: e.vtable_sym.clone(),
            vtable_tag: e.vtable_tag,
            vtable_slots: e.vtable_slots.clone(),
            is_interface: e.vtable_sym.is_some() && e.ctor_sym.is_none(),
        }
    }
}

/// What a name outside the local scope resolves to (ADR 0052).
#[derive(Debug, Clone)]
pub(crate) enum Resolved {
    Ctor {
        sym: String,
        tag: u32,
        arity: usize,
    },
    Func {
        sym: String,
        arity: usize,
        ret_float: bool,
    },
}

impl Resolved {
    pub(crate) fn symbol(&self) -> &str {
        match self {
            Resolved::Ctor { sym, .. } | Resolved::Func { sym, .. } => sym,
        }
    }
}

/// A case of an active pattern of this module (ADR 0063).
#[derive(Debug, Clone)]
pub(crate) struct ActiveCase {
    /// The symbol of the function that the `let (|A|B|) x = ...` defines.
    pub(crate) fn_sym: String,
    /// The parameters of the function; the last is the value that is matched.
    pub(crate) params: usize,
    /// The constructor of the case, or `None` for a partial pattern `(|A|_|)`, whose
    /// function returns `Some` or `None`.
    pub(crate) ctor: Option<(String, u32, usize)>,
}

/// The clauses of a match that are compiled together (ADR 0063): ordinary patterns over the
/// matched value, or the cases of one active pattern over the value its function returns.
struct ClauseGroup<'a> {
    /// The function and its arguments before the matched value.
    active: Option<(String, Vec<FrontendExpr>)>,
    clauses: Vec<(Pat, &'a CstNode)>,
}

type PreparedParams = (Vec<String>, Vec<(String, Pat)>);

/// The names of the module around a nested one.
pub(crate) struct SavedNames {
    path: ModulePath,
    fns: BTreeSet<String>,
    ctors: BTreeMap<String, (String, u32, usize)>,
    private: BTreeSet<String>,
    active: BTreeMap<String, ActiveCase>,
    records: Vec<RecordDef>,
    accessors: BTreeMap<String, Vec<(String, u32, usize, usize)>>,
    literals: BTreeMap<String, LiteralValue>,
    type_infos: BTreeMap<String, TypeMemberInfo>,
    opens: usize,
}

#[derive(Clone)]
pub(crate) struct LowerCtx {
    /// Shared with match-arm sub-contexts so that the constructors they register are kept.
    ctors: Rc<RefCell<CtorRegistry>>,
    funcs: Rc<RefCell<Vec<FrontendFunc>>>,
    /// The names of the runtime functions in `funcs` (ADR 0303).
    runtime: Rc<RefCell<BTreeSet<String>>>,
    /// The functions that compare the values of one type (ADR 0303). They are not in `funcs`,
    /// since a local function that is lowered again drops the functions of its first pass.
    type_functions: Rc<RefCell<TypeFunctions>>,
    fresh: Fresh,
    /// Constructors of this module: source name (`C` and `Type.C`) -> `(symbol, tag, arity)`
    pub(crate) known_ctors: BTreeMap<String, (String, u32, usize)>,
    /// Record definitions indexed by record name + field accessors
    pub(crate) records: Vec<RecordDef>,
    field_accessors: BTreeMap<String, Vec<(String, u32, usize, usize)>>,
    /// Return float metadata for known module functions
    fn_ret_float: BTreeMap<String, bool>,
    /// Parameter count for known functions (excluding lifted closure captures)
    fn_arities: BTreeMap<String, usize>,
    /// Active pattern cases of this module, by case name (ADR 0063).
    pub(crate) active_cases: BTreeMap<String, ActiveCase>,
    /// Literal constant values (`enum` cases and `[<Literal>]`) of this module (ADR 0080).
    literals: BTreeMap<String, LiteralValue>,
    /// Type constructors, methods, properties, and interface vtables of this module (ADR 0080).
    type_infos: BTreeMap<String, TypeMemberInfo>,
    /// Return type names of functions/values (`fn_sym -> type_name`) (ADR 0080).
    fn_ret_type: BTreeMap<String, String>,
    /// Top-level `do <expr>` initializer expressions in source order (ADR 0080).
    init_exprs: Vec<FrontendExpr>,
    pub(crate) module_path: ModulePath,
    input_index: usize,
    /// Top-level functions and values of this module.
    module_fns: BTreeSet<String>,
    /// Where the scope of each operator of this file starts, by symbol: at its definition, or
    /// after it without `rec`.
    operator_starts: BTreeMap<String, usize>,
    /// Names of this module that are not visible from other modules (`private`).
    private_names: BTreeSet<String>,
    entry_target: Option<String>,
    /// Names of all inputs (ADR 0052).
    env: Rc<NameEnv>,
    /// Modules and namespaces brought in by `open`, in order; a later one shadows an earlier
    /// one.
    pub(crate) opens: Vec<ModulePath>,
    /// True when compiling the embedded `FSharpCore.fs` library (enables `__mimoid_*` primitives).
    is_stdlib_unit: bool,
    /// The first error raised while lowering a match arm or guard, whose callbacks cannot
    /// return one.
    error: Rc<RefCell<Option<String>>>,
}

impl LowerCtx {
    pub(crate) fn new(module_path: ModulePath, input_index: usize, env: Rc<NameEnv>) -> Self {
        let mut ctors = CtorRegistry::new();
        ctors.register_fixed("Nil", TAG_NIL, 0);
        ctors.register_fixed("_Cons", TAG_CONS, 2);
        ctors.register_fixed("None", TAG_NONE, 0);
        ctors.register_fixed("Some", TAG_SOME, 1);
        ctors.register_fixed("_Tuple2", TAG_TUPLE2, 2);
        ctors.register_fixed("_Tuple3", TAG_TUPLE3, 3);
        ctors.register_fixed("_Tuple4", TAG_TUPLE4, 4);
        ctors.register_fixed("Ok", TAG_OK, 1);
        ctors.register_fixed("Error", TAG_ERROR, 1);
        ctors.register_fixed("ValueNone", TAG_VALUE_NONE, 0);
        ctors.register_fixed("ValueSome", TAG_VALUE_SOME, 1);

        Self {
            ctors: Rc::new(RefCell::new(ctors)),
            funcs: Rc::new(RefCell::new(Vec::new())),
            runtime: Rc::default(),
            type_functions: Rc::default(),
            fresh: Fresh::with_prefix(generated_symbol(&module_path, input_index, "")),
            known_ctors: BTreeMap::new(),
            records: Vec::new(),
            field_accessors: BTreeMap::new(),
            fn_ret_float: BTreeMap::new(),
            fn_arities: BTreeMap::new(),
            active_cases: BTreeMap::new(),
            literals: BTreeMap::new(),
            type_infos: BTreeMap::new(),
            fn_ret_type: BTreeMap::new(),
            init_exprs: Vec::new(),
            module_path,
            input_index,
            module_fns: BTreeSet::new(),
            operator_starts: BTreeMap::new(),
            private_names: BTreeSet::new(),
            entry_target: None,
            env,
            opens: Vec::new(),
            is_stdlib_unit: false,
            error: Rc::new(RefCell::new(None)),
        }
    }

    /// The symbol of a top-level definition of this module, or of the member `m` of a type
    /// `T`, whose name is `T.m` (ADR 0052).
    pub(crate) fn top_sym(&self, name: &str) -> String {
        match name.split_once('.') {
            Some((ty, member)) if name.starts_with(|c: char| c == '_' || c.is_alphabetic()) => {
                qualified_symbol(&self.module_path.child(ty), member)
            }
            _ => qualified_symbol(&self.module_path, name),
        }
    }

    /// The symbol of a name the lowering generates (ADR 0052).
    fn gen_sym(&self, name: &str) -> String {
        generated_symbol(&self.module_path, self.input_index, name)
    }

    /// Keep the first error raised inside a match-arm callback.
    fn record_error(&self, err: String) {
        let mut slot = self.error.borrow_mut();
        if slot.is_none() {
            *slot = Some(err);
        }
    }

    fn take_error(&self) -> Result<(), String> {
        match self.error.borrow_mut().take() {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    fn lower_file(
        &mut self,
        root: &CstNode,
        scopes: &[FileScope],
        is_entry: bool,
    ) -> Result<(), String> {
        let Some(fb) = root.child_rule("FileBody") else {
            return Ok(());
        };
        // ADR 0051, ADR 0056: a file is namespaces, a `module X` header or the declarations of
        // its implicit module; `#` directives are no-code.
        if let Some(other) = fb.children.iter().find(|c| {
            !c.is_token
                && !matches!(
                    c.kind.as_str(),
                    "Namespace" | "NamedModule" | "ModuleDeclsAt" | "HashDirective"
                )
        }) {
            return Err(unsupported_declaration(other));
        }
        for scope in scopes {
            self.lower_module(scope.path.clone(), &scope.decls, is_entry)?;
        }
        if is_entry
            && let Some(ref target) = self.entry_target
            && !self.funcs.borrow().iter().any(|f| f.name == "mimoid_entry")
        {
            self.funcs.borrow_mut().push(make_mimoid_entry(target));
        }
        Ok(())
    }

    /// Lower the namespace or module `path` with `decls` (ADR 0056).
    fn lower_module(
        &mut self,
        path: ModulePath,
        decls: &[&CstNode],
        is_entry: bool,
    ) -> Result<(), String> {
        let saved = self.enter_module(path, decls);
        let res = self.lower_decls(decls, is_entry);
        self.leave_module(saved);
        res
    }

    /// Make the namespace or module `path` with `decls` the current one (ADR 0056). Its names,
    /// union cases and `open`s end with [`LowerCtx::leave_module`]; those of the enclosing
    /// modules stay visible through the name environment.
    pub(crate) fn enter_module(&mut self, path: ModulePath, decls: &[&CstNode]) -> SavedNames {
        let saved = SavedNames {
            path: std::mem::replace(&mut self.module_path, path),
            fns: std::mem::take(&mut self.module_fns),
            ctors: std::mem::take(&mut self.known_ctors),
            private: std::mem::take(&mut self.private_names),
            active: self.active_cases.clone(),
            records: self.records.clone(),
            accessors: self.field_accessors.clone(),
            literals: self.literals.clone(),
            type_infos: self.type_infos.clone(),
            opens: self.opens.len(),
        };
        // Pass 1: register types & function symbols so forward/mutual references resolve cleanly.
        self.register_decls(decls);
        saved
    }

    pub(crate) fn leave_module(&mut self, saved: SavedNames) {
        self.module_path = saved.path;
        self.module_fns = saved.fns;
        self.known_ctors = saved.ctors;
        self.private_names = saved.private;
        self.active_cases = saved.active;
        self.records = saved.records;
        self.field_accessors = saved.accessors;
        self.literals = saved.literals;
        self.type_infos = saved.type_infos;
        self.opens.truncate(saved.opens);
    }

    /// Pass 2: lower bindings, type constructors/members, and top-level `do` (ADR 0051, ADR 0080).
    fn lower_decls(&mut self, decls: &[&CstNode], is_entry: bool) -> Result<(), String> {
        for d in decls {
            let Some(item) = d
                .child_rule("ModuleDeclCore")
                .and_then(|core| core.children.iter().find(|c| !c.is_token))
            else {
                continue;
            };
            match item.kind.as_str() {
                "OpenDecl" => self.open_module(item)?,
                "HashDirective" | "ValSig" => {}
                "TypeDefns" => {
                    for td in item.find_all("TypeDefn") {
                        self.lower_type_defn(td)?;
                    }
                }
                "ModuleDefn" => match nested_module(d) {
                    Some((name, inner, _)) => {
                        let path = self.module_path.child(&name);
                        self.lower_module(path, &inner, is_entry)?;
                    }
                    None => return Err(unsupported_declaration(item)),
                },
                "LetDecl" => {
                    let la = item
                        .child_rule("LetAt")
                        .ok_or_else(|| unsupported_declaration(item))?;
                    let has_entry_attr = d
                        .child_rule("Attributes")
                        .is_some_and(|a| a.collect_text().contains("EntryPoint"));
                    for b in la.child_rules("Binding") {
                        self.lower_top_binding(b, is_entry, has_entry_attr)?;
                    }
                }
                "SeqItem" => {
                    if item.child_rule("TypedExpr").is_none()
                        && item.child_rule("LetAt").is_none()
                        && item.has_token("do")
                        && let Some(ba) = item.child_rule("BlockAt")
                    {
                        let e = self
                            .lower_block_at(ba, &BTreeMap::new(), &BTreeSet::new())?
                            .expr;
                        self.init_exprs.push(e);
                    } else {
                        return Err(unsupported_declaration(item));
                    }
                }
                _ => return Err(unsupported_declaration(item)),
            }
        }
        Ok(())
    }

    /// Pass 1: register the types, union cases, records, literals and top-level `let` names of a
    /// module's declarations.
    fn register_decls(&mut self, decls: &[&CstNode]) {
        for d in decls {
            let decl_literal = has_attribute(d, "Literal");
            if let Some(core) = d.child_rule("ModuleDeclCore") {
                if let Some(tds) = core.child_rule("TypeDefns") {
                    for td in tds.find_all("TypeDefn") {
                        self.register_type_defn(td);
                    }
                } else if let Some(ld) = core.child_rule("LetDecl")
                    && let Some(la) = ld.child_rule("LetAt")
                {
                    for b in la.child_rules("Binding") {
                        if let Some((fname, params, ret_f, _)) = parse_binding_head(b) {
                            if (decl_literal || has_attribute(b, "Literal"))
                                && params.is_empty()
                                && let Some(blk) = b.child_rule("Block")
                            {
                                let lit = eval_literal_block(blk).unwrap_or(LiteralValue::Unknown);
                                self.literals.insert(fname.clone(), lit);
                            }
                            if is_private(b) {
                                self.private_names.insert(fname.clone());
                            }
                            self.module_fns.insert(fname.clone());
                            let sym = self.top_sym(&fname);
                            if fname.starts_with('(') {
                                let (start, end) = place_of(b);
                                let start = if la.has_token("rec") { start } else { end };
                                self.operator_starts.insert(sym.clone(), start);
                            }
                            self.fn_ret_float.insert(sym.clone(), ret_f);
                            self.fn_arities.insert(sym.clone(), params.len());
                            if let Some(rty) = infer_binding_ret_type(b) {
                                self.fn_ret_type.insert(sym.clone(), rty);
                            }
                            if binding_active_pattern(b).is_some() {
                                self.register_active_pattern(b, sym, params.len());
                            } else {
                                self.active_cases.remove(&fname);
                            }
                        }
                    }
                }
            }
        }
    }

    /// `let (|A|B|) x = ...` (ADR 0063): `A` and `B` are the constructors of a type of this
    /// definition, private to the module. A case takes one field when the body applies it
    /// to an argument. The cases of `let (|A|_|) x = ...` stand for `Some`.
    fn register_active_pattern(&mut self, b: &CstNode, fn_sym: String, params: usize) {
        let Some((cases, partial)) = binding_active_pattern(b) else {
            return;
        };
        for case in cases {
            let ctor = (!partial).then(|| {
                let sym = self.top_sym(&case);
                let arity = usize::from(
                    b.child_rule("Block")
                        .is_some_and(|blk| applies_name(blk, &case)),
                );
                let tag = self.ctors.borrow_mut().get_or_register(&sym, arity);
                self.known_ctors
                    .insert(case.clone(), (sym.clone(), tag, arity));
                self.private_names.insert(case.clone());
                (sym, tag, arity)
            });
            self.active_cases.insert(
                case,
                ActiveCase {
                    fn_sym: fn_sym.clone(),
                    params,
                    ctor,
                },
            );
        }
    }

    fn register_type_defn(&mut self, td: &CstNode) {
        let Some(tname_n) = td.child_rule("TypeName") else {
            return;
        };
        let tname = tname_n
            .child_rule("LongIdentNoSp")
            .map(|n| short_type_name(&n.collect_text()))
            .unwrap_or_default();
        if tname.is_empty() {
            return;
        }
        let type_private = is_private(td);
        let rhs = td.child_rule("TypeDefnRhs");
        let is_extension =
            rhs.is_some_and(|r| r.child_rule("TypeBodyAt").is_none() && r.has_token("with"));

        let mut is_enum_or_union_or_record = false;
        if let Some(rhs) = rhs
            && let Some(tba) = rhs.child_rule("TypeBodyAt")
            && let Some(tr) = tba.child_rule("TypeRepr")
        {
            let repr_private = type_private || is_private(tba);
            let mut ucs = tr.find_all("UnionCase");
            if ucs.is_empty() && tr.has_token("of") && tr.child_rule("UnionFields").is_some() {
                ucs.push(tr);
            }
            if ucs.is_empty() && tr.has_token("=") && tr.child_rule("SConst").is_some() {
                ucs.push(tr);
            }
            if !ucs.is_empty() {
                is_enum_or_union_or_record = true;
                let is_enum = ucs.iter().any(|uc| uc.child_rule("SConst").is_some());
                if is_enum {
                    for uc in ucs {
                        if let Some(cname_tok) = find_first_token_kind(uc, "IdentText")
                            && let Some(sc) = uc.child_rule("SConst")
                            && let Some(lit) = eval_sconst_literal(sc)
                        {
                            self.literals
                                .insert(format!("{tname}.{}", cname_tok.text), lit);
                        }
                    }
                } else {
                    for uc in ucs {
                        let Some(cname_tok) = find_first_token_kind(uc, "IdentText") else {
                            continue;
                        };
                        let cname = cname_tok.text.clone();
                        let arity = uc
                            .child_rule("UnionFields")
                            .map(|uf| uf.child_rules("UnionField").len())
                            .unwrap_or(0);
                        let sym = self.top_sym(&cname);
                        let tag = self.ctors.borrow_mut().get_or_register(&sym, arity);
                        let entry = (sym, tag, arity);
                        let names = [cname.clone(), format!("{tname}.{cname}")];
                        for name in names {
                            self.active_cases.remove(&name);
                            if repr_private || is_private(uc) {
                                self.private_names.insert(name.clone());
                            }
                            self.known_ctors.insert(name, entry.clone());
                        }
                    }
                }
            } else if let Some(rr) = tr.child_rule("RecordRepr")
                && let Some(rfa) = rr.child_rule("RecordFieldsAt")
            {
                is_enum_or_union_or_record = true;
                let mut fnames = Vec::new();
                for rf in rfa.child_rules("RecordField") {
                    if let Some(tok) = find_first_token_kind(rf, "IdentText") {
                        fnames.push(tok.text.clone());
                    }
                }
                let arity = fnames.len();
                let ctor = self.top_sym(&tname);
                let tag = self.ctors.borrow_mut().get_or_register(&ctor, arity);
                for (idx, fnm) in fnames.iter().enumerate() {
                    self.field_accessors.entry(fnm.clone()).or_default().push((
                        ctor.clone(),
                        tag,
                        arity,
                        idx,
                    ));
                }
                let fields_mut: Vec<(String, bool)> =
                    fnames.iter().map(|f| (f.clone(), false)).collect();
                self.records.push(RecordDef {
                    name: tname.clone(),
                    ctor: ctor.clone(),
                    tag,
                    fields: fnames,
                    private: repr_private,
                });
                let ti = self.type_infos.entry(tname.clone()).or_default();
                ti.type_name = tname.clone();
                ti.ctor_sym = Some(ctor);
                ti.ctor_tag = Some(tag);
                ti.ctor_fields = fields_mut;
            }
        }

        let member_defns = collect_type_member_defns(td);
        let has_abstract = member_defns.iter().any(|md| {
            md.child_rule("MemberCore")
                .is_some_and(|mc| mc.child_rule("AbstractSig").is_some())
        });
        let has_primary_ctor = td.child_rule("PrimaryCtor").is_some();
        let has_concrete_body = member_defns.iter().any(|md| {
            let Some(mc) = md.child_rule("MemberCore") else {
                return false;
            };
            mc.child_rule("MemberBinding").is_some()
                || mc.child_rule("AutoProperty").is_some()
                || mc.child_rule("LetAt").is_some()
                || mc.has_token("do")
        });

        let mut info = if is_extension {
            self.type_infos
                .get(&tname)
                .cloned()
                .or_else(|| self.lookup_type_info(&tname))
                .unwrap_or_else(|| TypeMemberInfo {
                    type_name: tname.clone(),
                    ..TypeMemberInfo::default()
                })
        } else {
            self.type_infos
                .get(&tname)
                .cloned()
                .unwrap_or_else(|| TypeMemberInfo {
                    type_name: tname.clone(),
                    ..TypeMemberInfo::default()
                })
        };

        if has_abstract && !has_primary_ctor && !has_concrete_body {
            info.is_interface = true;
            let vsym = self.top_sym(&format!("__VTable_{tname}"));
            let mut slots = Vec::new();
            for md in &member_defns {
                if let Some(mc) = md.child_rule("MemberCore")
                    && let Some(asig) = mc.child_rule("AbstractSig")
                    && let Some(io) = asig.child_rule("IdentOrOp")
                {
                    let mname = io.collect_text().trim().to_owned();
                    if !slots.contains(&mname) {
                        slots.push(mname);
                    }
                }
            }
            let vtag = self.ctors.borrow_mut().get_or_register(&vsym, slots.len());
            info.vtable_sym = Some(vsym);
            info.vtable_tag = Some(vtag);
            info.vtable_slots = slots;
        } else if !is_extension
            && !is_enum_or_union_or_record
            && (has_primary_ctor || has_concrete_body)
        {
            let ctor_params = td
                .child_rule("PrimaryCtor")
                .map(extract_primary_ctor_param_names)
                .unwrap_or_default();
            let ctor_arity = td
                .child_rule("PrimaryCtor")
                .map(primary_ctor_arity)
                .unwrap_or(0);
            let mut fields: Vec<(String, bool)> =
                ctor_params.into_iter().map(|p| (p, false)).collect();
            for md in &member_defns {
                if let Some(mc) = md.child_rule("MemberCore")
                    && !mc.has_token("static")
                    && let Some(la) = mc.child_rule("LetAt")
                {
                    for b in la.child_rules("Binding") {
                        if !is_fn_binding(b)
                            && let Some((fname, _, _, _)) = parse_binding_head(b)
                        {
                            fields.push((fname, b.has_token("mutable")));
                        }
                    }
                }
            }
            let ctor_sym = self.top_sym(&tname);
            let ctor_tag = self
                .ctors
                .borrow_mut()
                .get_or_register(&ctor_sym, fields.len());
            info.ctor_sym = Some(ctor_sym.clone());
            info.ctor_tag = Some(ctor_tag);
            info.ctor_fields = fields;
            info.ctor_arity = ctor_arity;
            self.module_fns.insert(tname.clone());
            self.fn_arities.insert(ctor_sym.clone(), ctor_arity);
            self.fn_ret_type.insert(ctor_sym, tname.clone());
        }

        for md in &member_defns {
            let Some(mc) = md.child_rule("MemberCore") else {
                continue;
            };
            if let Some(ap) = mc.child_rule("AutoProperty")
                && let Some(tok) = find_first_token_kind(ap, "IdentText")
            {
                let mname = tok.text.clone();
                let is_static = mc.has_token("static");
                let fn_sym = self.top_sym(&format!("{tname}.{mname}"));
                let total_arity = usize::from(!is_static);
                self.fn_arities.insert(fn_sym.clone(), total_arity);
                info.methods
                    .insert(mname.clone(), (fn_sym.clone(), 0, true, is_static));
                if is_static {
                    let qual_fn = format!("{tname}.{mname}");
                    self.module_fns.insert(qual_fn);
                }
                if let Some(blk) = ap.child_rule("Block")
                    && let Some(rty) = infer_block_ret_type(blk)
                {
                    self.fn_ret_type.insert(fn_sym, rty);
                }
                continue;
            }
            if let Some(mb) = mc.child_rule("MemberBinding")
                && let Some(parsed) = parse_member_binding_head(mb, mc.has_token("static"))
            {
                let is_static = mc.has_token("static");
                let fn_sym = self.top_sym(&format!("{tname}.{}", parsed.mname));
                let total_arity = parsed.extra_arity + usize::from(!is_static);
                self.fn_arities.insert(fn_sym.clone(), total_arity);
                info.methods.insert(
                    parsed.mname.clone(),
                    (
                        fn_sym.clone(),
                        parsed.extra_arity,
                        parsed.is_prop,
                        is_static,
                    ),
                );
                if is_static {
                    let qual_fn = format!("{tname}.{}", parsed.mname);
                    self.module_fns.insert(qual_fn);
                }
                if let Some(rty) = parsed
                    .ret_type_name
                    .or_else(|| mb.child_rule("Block").and_then(infer_block_ret_type))
                {
                    self.fn_ret_type.insert(fn_sym, rty);
                }
            }
        }

        self.type_infos.insert(tname, info);
    }

    pub(crate) fn lookup_literal(&self, path: &[String]) -> Option<LiteralValue> {
        let joined = path.join(".");
        if let Some(v) = self.literals.get(&joined) {
            return Some(v.clone());
        }
        if path.len() <= 2 {
            for m in self
                .module_path
                .ancestors()
                .chain(std::iter::once(ModulePath::default()))
            {
                if let Some(v) = self.env.lookup_literal(&m, &joined) {
                    return Some(v.clone());
                }
                for a in self.auto_opened(&m) {
                    if let Some(v) = self.env.lookup_literal(&a, &joined) {
                        return Some(v.clone());
                    }
                }
            }
            for m in self.opens.iter().rev() {
                if let Some(v) = self.env.lookup_literal(m, &joined) {
                    return Some(v.clone());
                }
            }
        }
        for k in (1..path.len()).rev() {
            let (qual, rest) = path.split_at(k);
            if let Some(m) = self.resolve_module_ref(qual, false) {
                let key = rest.join(".");
                if let Some(v) = self.env.lookup_literal(&m, &key) {
                    return Some(v.clone());
                }
            }
        }
        None
    }

    fn lookup_type_info(&self, name: &str) -> Option<TypeMemberInfo> {
        if let Some(ti) = self.type_infos.get(name) {
            return Some(ti.clone());
        }
        let parts: Vec<String> = name.split('.').map(|s| s.trim().to_owned()).collect();
        if let [short] = parts.as_slice() {
            for m in self
                .module_path
                .ancestors()
                .chain(std::iter::once(ModulePath::default()))
            {
                if let Some(e) = self.env.lookup_type_info(&m, short) {
                    return Some(TypeMemberInfo::from_export(e));
                }
                for a in self.auto_opened(&m) {
                    if let Some(e) = self.env.lookup_type_info(&a, short) {
                        return Some(TypeMemberInfo::from_export(e));
                    }
                }
            }
            for m in self.opens.iter().rev() {
                if let Some(e) = self.env.lookup_type_info(m, short) {
                    return Some(TypeMemberInfo::from_export(e));
                }
            }
        } else if let Some((tname, qual)) = parts.split_last()
            && let Some(m) = self.resolve_module_ref(qual, false)
            && let Some(e) = self.env.lookup_type_info(&m, tname)
        {
            return Some(TypeMemberInfo::from_export(e));
        }
        None
    }

    fn lookup_ret_type(&self, sym: &str) -> Option<String> {
        self.fn_ret_type
            .get(sym)
            .cloned()
            .or_else(|| self.env.lookup_ret_type(sym).map(str::to_owned))
    }

    fn lower_type_defn(&mut self, td: &CstNode) -> Result<(), String> {
        let Some(tname_n) = td.child_rule("TypeName") else {
            return Err(unsupported_declaration(td));
        };
        let tname = tname_n
            .child_rule("LongIdentNoSp")
            .map(|n| short_type_name(&n.collect_text()))
            .unwrap_or_default();
        if tname.is_empty() {
            return Err(unsupported_declaration(td));
        }
        for constant in td.find_all("SConst") {
            lower_sconst(constant)?;
        }
        let Some(info) = self.type_infos.get(&tname).cloned() else {
            return Err(unsupported_declaration(td));
        };
        self.check_type_defn(td, &info)?;
        let rhs = td.child_rule("TypeDefnRhs");
        let is_extension =
            rhs.is_some_and(|r| r.child_rule("TypeBodyAt").is_none() && r.has_token("with"));
        let is_record = self.records.iter().any(|r| r.name == tname);
        let member_defns = collect_type_member_defns(td);

        // Emit constructor function for classes/structs (not records or `type T with ...`).
        if !is_extension
            && !is_record
            && let (Some(ctor_sym), Some(ctor_tag)) = (&info.ctor_sym, info.ctor_tag)
        {
            let mut c_env = BTreeMap::new();
            let mut c_scope = BTreeSet::new();
            let mut pvars = Vec::new();
            let mut complex_pats = Vec::new();

            if let Some(pc) = td.child_rule("PrimaryCtor")
                && let Some(p) = pc.child_rule("Pattern")
            {
                let tr = p.collect_text();
                if tr.trim() == "()" {
                    let pv = self.fresh.fresh("__unit");
                    c_scope.insert(pv.clone());
                    pvars.push(pv);
                } else {
                    let pat = self.lower_pattern(p)?;
                    match pat {
                        Pat::Var(raw) => {
                            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                            c_env.insert(raw, Binding::val(pv.clone(), false, false, false));
                            c_scope.insert(pv.clone());
                            pvars.push(pv);
                        }
                        Pat::Wild => {
                            let pv = self.fresh.fresh("_");
                            c_scope.insert(pv.clone());
                            pvars.push(pv);
                        }
                        other => {
                            let pv = self.fresh.fresh("_ctorp");
                            c_scope.insert(pv.clone());
                            pvars.push(pv.clone());
                            complex_pats.push((pv, other));
                        }
                    }
                }
            }

            let mut ctor_items: Vec<(bool, &CstNode)> = Vec::new();
            for md in &member_defns {
                if let Some(mc) = md.child_rule("MemberCore")
                    && !mc.has_token("static")
                {
                    if let Some(la) = mc.child_rule("LetAt") {
                        ctor_items.push((true, la));
                    } else if mc.has_token("do")
                        && let Some(ba) = mc.child_rule("BlockAt")
                    {
                        ctor_items.push((false, ba));
                    }
                }
            }

            let ctor_fields = info.ctor_fields.clone();
            let ctor_sym_c = ctor_sym.clone();
            let build_body = move |_ctx: &mut Self,
                                   env_final: &BTreeMap<String, Binding>,
                                   _scope_final: &BTreeSet<String>|
                  -> Result<TypedExpr, String> {
                let mut fexprs = Vec::with_capacity(ctor_fields.len());
                for (fname, is_mut) in &ctor_fields {
                    let expr = match env_final.get(fname) {
                        Some(Binding::MutCell { cell, .. }) if *is_mut => var(cell),
                        Some(Binding::Val { var: v, .. }) => var(v),
                        Some(Binding::MutCell { cell, .. }) => var(cell),
                        _ => return Err(format!("unsupported field `{fname}` of a class")),
                    };
                    fexprs.push(expr);
                }
                Ok(TypedExpr::scalar(make_con(ctor_tag, ctor_sym_c, fexprs))
                    .with_type_name(Some(tname.clone())))
            };

            let ctor_body = if complex_pats.is_empty() {
                self.lower_ctor_stmts(&ctor_items, &c_env, &c_scope, Box::new(build_body))?
                    .expr
            } else {
                let (sv, pat) = complex_pats.remove(0);
                let base = LowerCtx {
                    entry_target: None,
                    ..self.clone()
                };
                let items_owned: Vec<(bool, CstNode)> = ctor_items
                    .iter()
                    .map(|(is_let, n)| (*is_let, (*n).clone()))
                    .collect();
                let c_env_c = c_env.clone();
                let mut s2 = c_scope.clone();
                s2.insert(sv.clone());
                let arm: PatArm<'_> = (
                    pat,
                    None,
                    Box::new(move |p_env, p_scope, fr| {
                        let mut sub = LowerCtx {
                            fresh: fr.clone(),
                            ..base
                        };
                        let mut env2 = c_env_c.clone();
                        for (k, v) in p_env {
                            env2.insert(k.clone(), Binding::val(v.clone(), false, false, false));
                        }
                        let mut scope2 = s2.clone();
                        scope2.extend(p_scope.iter().cloned());
                        let refs: Vec<(bool, &CstNode)> =
                            items_owned.iter().map(|(is_l, n)| (*is_l, n)).collect();
                        let res = sub.lower_ctor_stmts(&refs, &env2, &scope2, Box::new(build_body));
                        *fr = sub.fresh.clone();
                        match res {
                            Ok(t) => t.expr,
                            Err(e) => {
                                sub.record_error(e);
                                unit()
                            }
                        }
                    }),
                );
                self.match_value(&sv, vec![arm], incomplete_match(), &c_scope)?
            };
            self.funcs
                .borrow_mut()
                .push(simple_fn(ctor_sym, true, pvars, ctor_body));
        }

        // Emit each member function and auto-property.
        let mut operators = BTreeSet::new();
        for md in &member_defns {
            let Some(mc) = md.child_rule("MemberCore") else {
                continue;
            };
            let is_static = mc.has_token("static");
            if let Some(ap) = mc.child_rule("AutoProperty")
                && let Some(tok) = find_first_token_kind(ap, "IdentText")
                && let Some((fn_sym, _, _, _)) = info.methods.get(&tok.text)
                && let Some(blk) = ap.child_rule("Block")
            {
                let m_env = BTreeMap::new();
                let mut m_scope = BTreeSet::new();
                let mut pvars = Vec::new();
                if !is_static {
                    let sp = self.fresh.fresh("_this");
                    m_scope.insert(sp.clone());
                    pvars.push(sp);
                }
                let body = self.lower_block(blk, &m_env, &m_scope)?.expr;
                self.funcs
                    .borrow_mut()
                    .push(simple_fn(fn_sym, true, pvars, body));
                continue;
            }
            if let Some(mb) = mc.child_rule("MemberBinding")
                && let Some(parsed) = parse_member_binding_head(mb, is_static)
                && let Some((fn_sym, _, _, _)) = info.methods.get(&parsed.mname)
            {
                if parsed.mname.starts_with('(') && !operators.insert(parsed.mname.clone()) {
                    let why = format!("unsupported overloaded operator `{}`", parsed.mname);
                    return Err(error_at(mb, &why));
                }
                let body_blk = mb.child_rule("Block").or_else(|| {
                    mb.child_rules("Accessor")
                        .into_iter()
                        .find(|a| {
                            a.child_rule("HeadPattern")
                                .is_some_and(|hp| hp.collect_text().trim().starts_with("get"))
                        })
                        .and_then(|a| a.child_rule("Block"))
                });
                let Some(blk) = body_blk else {
                    continue;
                };
                let mut m_env = BTreeMap::new();
                let mut m_scope = BTreeSet::new();
                let mut pvars = Vec::new();
                let mut self_var = None;
                if !is_static {
                    let sname = parsed.self_name.unwrap_or_else(|| "this".to_owned());
                    let sp = self.fresh.fresh(&format!("_{}", clean_sym(&sname)));
                    if sname != "_" {
                        m_env.insert(
                            sname,
                            Binding::val_typed(
                                sp.clone(),
                                false,
                                false,
                                false,
                                Some(info.type_name.clone()),
                            ),
                        );
                    }
                    m_scope.insert(sp.clone());
                    pvars.push(sp.clone());
                    self_var = Some(sp);
                }

                // Unpack class/struct instance fields from `this` so `let mutable` fields and
                // primary constructor params are in scope inside methods and `type T with ...`.
                let mut field_binds = Vec::new();
                let unpack_fields = !is_static
                    && !is_record
                    && info.ctor_sym.is_some()
                    && !info.ctor_fields.is_empty();
                if unpack_fields {
                    for (fname, is_mut) in &info.ctor_fields {
                        let fv = self.fresh.fresh(&format!("_{}", clean_sym(fname)));
                        if *is_mut {
                            m_env.insert(
                                fname.clone(),
                                Binding::MutCell {
                                    cell: fv.clone(),
                                    is_float: false,
                                    is_array: false,
                                    is_string: false,
                                    type_name: None,
                                },
                            );
                        } else {
                            m_env.insert(
                                fname.clone(),
                                Binding::val(fv.clone(), false, false, false),
                            );
                        }
                        m_scope.insert(fv.clone());
                        field_binds.push(fv);
                    }
                }

                let param_aps = parsed.param_aps;
                let mut complex_pats = Vec::new();
                for ap in param_aps {
                    let tr = ap.collect_text();
                    let tr = tr.trim();
                    if tr == "()" {
                        let pv = self.fresh.fresh("__unit");
                        m_scope.insert(pv.clone());
                        pvars.push(pv);
                    } else if tr == "_" {
                        let pv = self.fresh.fresh("_");
                        m_scope.insert(pv.clone());
                        pvars.push(pv);
                    } else if let Some((pname, is_flt, is_arr, is_str, ty_nm)) =
                        single_typed_param_pattern(ap)
                    {
                        let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
                        m_env.insert(
                            pname,
                            Binding::val_typed(pv.clone(), is_flt, is_arr, is_str, ty_nm),
                        );
                        m_scope.insert(pv.clone());
                        pvars.push(pv);
                    } else {
                        match self.lower_atomic_pattern(ap)? {
                            Pat::Var(raw) => {
                                let pv = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                                m_env.insert(raw, Binding::val(pv.clone(), false, false, false));
                                m_scope.insert(pv.clone());
                                pvars.push(pv);
                            }
                            Pat::Wild => {
                                let pv = self.fresh.fresh("_");
                                m_scope.insert(pv.clone());
                                pvars.push(pv);
                            }
                            other => {
                                let pv = self.fresh.fresh("_mp");
                                m_scope.insert(pv.clone());
                                pvars.push(pv.clone());
                                complex_pats.push((pv, other));
                            }
                        }
                    }
                }

                let inner_body = if complex_pats.is_empty() {
                    self.lower_block(blk, &m_env, &m_scope)?.expr
                } else if let Some(ba) = blk.child_rule("BlockAt") {
                    self.lower_lambda_with_pats(
                        &complex_pats,
                        ba,
                        incomplete_match(),
                        &m_env,
                        &m_scope,
                    )?
                } else {
                    return Err(unsupported_expression(blk));
                };

                let wrapped = if unpack_fields
                    && let (Some(sp), Some(csym), Some(ctag)) =
                        (&self_var, &info.ctor_sym, info.ctor_tag)
                {
                    self.ctors
                        .borrow_mut()
                        .register_fixed(csym.clone(), ctag, field_binds.len());
                    case_expr(
                        var(sp),
                        vec![FrontendAlt {
                            tag: ctag,
                            ctor_name: csym.clone(),
                            bindings: field_binds,
                            body: inner_body,
                        }],
                        None,
                    )
                } else {
                    inner_body
                };
                self.funcs
                    .borrow_mut()
                    .push(simple_fn(fn_sym, true, pvars, wrapped));
            }
        }
        Ok(())
    }

    /// An error for the first part of the type definition `td` that has no lowering. `info` is
    /// what the names of the module say about the type.
    fn check_type_defn(&self, td: &CstNode, info: &TypeMemberInfo) -> Result<(), String> {
        let fields = td.find_all("RecordField");
        if let Some(spread) = fields.into_iter().find(|f| f.has_token("...")) {
            return Err(error_at(spread, "unsupported field `...` of a record"));
        }
        let cases = td.find_all("UnionCase");
        if let Some(case) = cases.into_iter().find(|c| c.child_rule("Type").is_some()) {
            return Err(error_at(
                case,
                "unsupported union case with the type of a function",
            ));
        }
        if let Some(params) = td.child_rule("PrimaryCtor").and_then(unnamed_ctor_param) {
            return Err(unsupported_pattern(params));
        }
        let cores: Vec<&CstNode> = collect_type_member_defns(td)
            .into_iter()
            .filter_map(|md| md.child_rule("MemberCore"))
            .collect();
        let mut names = BTreeSet::new();
        for mc in &cores {
            if let Some(what) = unsupported_member(mc, info.is_interface) {
                return Err(error_at(
                    mc,
                    &format!("unsupported member of a type: {what}"),
                ));
            }
            // The operators have an error of their own.
            let name = member_name(mc).filter(|n| !n.starts_with('('));
            if let Some(name) = name
                && !names.insert(name.clone())
            {
                let why = format!("unsupported overloaded member `{name}`");
                return Err(error_at(mc, &why));
            }
        }
        let bindings = cores.iter().filter_map(|mc| mc.child_rule("LetAt"));
        for b in bindings.flat_map(|la| la.child_rules("Binding")) {
            let name = parse_binding_head(b).map(|(name, ..)| name);
            let Some(name) = name.filter(|name| has_plain_head(b, name)) else {
                return Err(unsupported_declaration(b));
            };
            // The members do not see the functions of the class. The name would be that of the
            // module.
            let is_used = || {
                let members = cores.iter().filter_map(|mc| mc.child_rule("MemberBinding"));
                members
                    .flat_map(CstNode::collect_tokens)
                    .any(|(_, text)| text == name)
            };
            if is_fn_binding(b)
                && self.resolve_name(std::slice::from_ref(&name)).is_some()
                && is_used()
            {
                let why = format!("unsupported function `{name}` of a class in its members");
                return Err(error_at(b, &why));
            }
        }
        Ok(())
    }

    #[allow(clippy::type_complexity)]
    fn lower_ctor_stmts<'a>(
        &mut self,
        items: &[(bool, &CstNode)],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        tail_fn: Box<
            dyn FnOnce(
                    &mut Self,
                    &BTreeMap<String, Binding>,
                    &BTreeSet<String>,
                ) -> Result<TypedExpr, String>
                + 'a,
        >,
    ) -> Result<TypedExpr, String> {
        let Some(((is_let, node), rest)) = items.split_first() else {
            return tail_fn(self, env, scope);
        };
        let rest_owned: Vec<(bool, CstNode)> =
            rest.iter().map(|(l, n)| (*l, (*n).clone())).collect();
        if *is_let {
            self.lower_let_at(
                node,
                env,
                scope,
                Box::new(move |ctx, e, s| {
                    let refs: Vec<(bool, &CstNode)> =
                        rest_owned.iter().map(|(l, n)| (*l, n)).collect();
                    ctx.lower_ctor_stmts(&refs, e, s, tail_fn)
                }),
            )
        } else {
            let head = self.lower_block_at(node, env, scope)?;
            let tmp = self.fresh.fresh("_cdo");
            let mut tail = self.lower_ctor_stmts(rest, env, scope, tail_fn)?;
            tail.expr = let_in(tmp, head.expr, tail.expr);
            Ok(tail)
        }
    }

    /// `open A.B`: push the module or namespace and then its `[<AutoOpen>]` modules (ADR
    /// 0056), skip a standard-library one, or report an unknown module (ADR 0052). `open type
    /// T`, which brings the static members of a type, is an error.
    pub(crate) fn open_module(&mut self, decl: &CstNode) -> Result<(), String> {
        let Some(li) = decl.child_rule("LongIdent") else {
            return Err(unsupported_declaration(decl));
        };
        let path = long_ident_path(li);
        match self.resolve_module_ref(&path.0, true) {
            Some(p) => {
                let auto = self.auto_opened(&p);
                self.opens.push(p);
                self.opens.extend(auto);
            }
            None if is_stdlib_module(&path.0) => {}
            None => return Err(unknown_module(decl, &path.dotted())),
        }
        Ok(())
    }

    /// The namespace of this module: its path without the last component.
    fn namespace(&self) -> ModulePath {
        let n = self.module_path.0.len().saturating_sub(1);
        ModulePath(self.module_path.0[..n].to_vec())
    }

    /// The `[<AutoOpen>]` modules inside `path`, each followed by its own, in path order (ADR
    /// 0056 `I6`).
    pub(crate) fn auto_opened(&self, path: &ModulePath) -> Vec<ModulePath> {
        self.env
            .auto_open_children(path)
            .into_iter()
            .flat_map(|c| std::iter::once(c.clone()).chain(self.auto_opened(c)))
            .collect()
    }

    /// Resolve a module qualifier `M` (of `M.x`, or of `open M` when `namespaces` is set, which
    /// also accepts a namespace that holds modules among the inputs): a nested module searched
    /// from this module outward (ADR 0056), the full path, then a path relative to an opened
    /// module or namespace, latest `open` first, then a path relative to the namespace of this
    /// module (ADR 0052).
    pub(crate) fn resolve_module_ref(
        &self,
        qual: &[String],
        namespaces: bool,
    ) -> Option<ModulePath> {
        if qual.is_empty() {
            return None;
        }
        if let Some(p) = self.env.find_nested_module(&self.module_path, qual) {
            return Some(p);
        }
        let known = |p: &ModulePath| {
            self.env.has_module(p)
                || *p == self.module_path
                || (namespaces
                    && self
                        .env
                        .modules
                        .keys()
                        .any(|k| k.0.len() > p.0.len() && k.0.starts_with(&p.0)))
        };
        let relative = |base: &ModulePath| {
            let mut p = base.clone();
            p.0.extend(qual.iter().cloned());
            p
        };
        let stripped = match qual {
            [a, b, c, rest @ ..]
                if a == "Microsoft" && b == "FSharp" && (c == "Core" || c == "Collections") =>
            {
                Some(ModulePath(rest.to_vec()))
            }
            [a, b, rest @ ..] if a == "FSharp" && (b == "Core" || b == "Collections") => {
                Some(ModulePath(rest.to_vec()))
            }
            _ => None,
        };
        std::iter::once(ModulePath(qual.to_vec()))
            .chain(stripped)
            .chain(self.opens.iter().rev().map(relative))
            .chain(std::iter::once(relative(&self.namespace())))
            .find(known)
    }

    /// Look `name` up in `module`: every name of this module, the public names of another.
    fn lookup_in(&self, module: &ModulePath, name: &str) -> Option<Resolved> {
        if *module == self.module_path {
            return self.lookup_own(name);
        }
        self.resolved_of(self.env.lookup_public(module, name)?)
    }

    /// The resolution of a name from the environment. A function of this file keeps the
    /// float return recorded when it was registered.
    fn resolved_of(&self, n: &ExportedName) -> Option<Resolved> {
        let ret_float = self.fn_ret_float.get(&n.symbol).copied().unwrap_or(false);
        Some(match n.kind {
            NameKind::Constructor { tag, arity } => Resolved::Ctor {
                sym: n.symbol.clone(),
                tag,
                arity,
            },
            NameKind::Function { arity } => Resolved::Func {
                sym: n.symbol.clone(),
                arity,
                ret_float,
            },
            NameKind::Value => Resolved::Func {
                sym: n.symbol.clone(),
                arity: 0,
                ret_float,
            },
            NameKind::Module | NameKind::Field { .. } => return None,
        })
    }

    /// A union case, function or value of this module, private ones included.
    pub(crate) fn lookup_own(&self, name: &str) -> Option<Resolved> {
        if let Some((sym, tag, arity)) = self.known_ctors.get(name) {
            return Some(Resolved::Ctor {
                sym: sym.clone(),
                tag: *tag,
                arity: *arity,
            });
        }
        if self.module_fns.contains(name) {
            let sym = self.top_sym(name);
            return Some(Resolved::Func {
                arity: self.fn_arities.get(&sym).copied().unwrap_or(0),
                ret_float: self.fn_ret_float.get(&sym).copied().unwrap_or(false),
                sym,
            });
        }
        None
    }

    /// An unqualified name from the enclosing modules (ADR 0056 `I2`, `I6`): each module from
    /// this one outward to the root, private names included, then the `[<AutoOpen>]` modules
    /// inside it.
    fn lookup_enclosing(&self, name: &str) -> Option<Resolved> {
        self.module_path
            .ancestors()
            .chain(std::iter::once(ModulePath::default()))
            .find_map(|m| {
                self.env
                    .lookup(&m, name)
                    .and_then(|n| self.resolved_of(n))
                    .or_else(|| {
                        self.auto_opened(&m)
                            .iter()
                            .find_map(|a| self.lookup_in(a, name))
                    })
            })
    }

    /// Resolve a reference that is not a local variable (ADR 0052). An unqualified name is
    /// looked up in this module, then in the enclosing modules outward (ADR 0056), then in
    /// the opened modules, latest first. A qualified name
    /// `M.x` (or `M.Type.Case`) goes through the module `M`; the longest module qualifier is
    /// tried first, and `Type.Case` without a module is looked up like an unqualified name.
    /// Builtins are not resolved here. Foreign constructors are registered in this module.
    pub(crate) fn resolve_name(&self, path: &[String]) -> Option<Resolved> {
        let found = (0..path.len()).rev().find_map(|k| {
            let (qual, rest) = path.split_at(k);
            let name = rest.join(".");
            if qual.is_empty() {
                self.lookup_own(&name)
                    .or_else(|| self.lookup_enclosing(&name))
                    .or_else(|| {
                        self.opens
                            .iter()
                            .rev()
                            .find_map(|m| self.lookup_in(m, &name))
                    })
            } else {
                self.lookup_in(&self.resolve_module_ref(qual, false)?, &name)
            }
        })?;
        if let Resolved::Ctor { sym, tag, arity } = &found {
            self.ctors
                .borrow_mut()
                .register_fixed(sym.clone(), *tag, *arity);
        }
        Some(found)
    }

    /// Resolve a constructor in a pattern or expression, then builtin fixed-tag constructors.
    pub(crate) fn resolve_ctor(&self, path: &[String]) -> Option<(String, u32, usize)> {
        match self.resolve_name(path) {
            Some(Resolved::Ctor { sym, tag, arity }) => Some((sym, tag, arity)),
            Some(Resolved::Func { .. }) => None,
            None => builtin_ctor(path),
        }
    }

    /// The value of a resolved name used without arguments: a constructor without fields, a
    /// closure over a function or constructor with parameters, or a call of a value.
    fn resolved_value(&mut self, r: Resolved) -> TypedExpr {
        match r {
            Resolved::Ctor { sym, tag, arity: 0 } => {
                TypedExpr::scalar(make_con(tag, sym, Vec::new()))
            }
            Resolved::Ctor { sym, tag, arity } => {
                let params: Vec<String> = (0..arity).map(|_| self.fresh.fresh("_cf")).collect();
                let body = make_con(tag, sym, params.iter().map(var).collect());
                TypedExpr::scalar(self.lift_closure(params, body, &BTreeSet::new()))
            }
            Resolved::Func {
                sym,
                arity: 0,
                ret_float,
            } => TypedExpr {
                is_array: is_fsharp_core_array_ret(&sym),
                is_string: is_fsharp_core_string_ret(&sym),
                type_name: self.lookup_ret_type(&sym),
                ty: None,
                expr: app(sym, Vec::new()),
                is_float: ret_float,
            },
            Resolved::Func { sym, .. } => {
                TypedExpr::scalar(mimoid_lang_common::ir::closure(sym, Vec::new()))
            }
        }
    }

    fn prepare_fn_params(
        &mut self,
        b: &CstNode,
        env: &mut BTreeMap<String, Binding>,
        scope: &mut BTreeSet<String>,
    ) -> Result<PreparedParams, String> {
        let mut pvars = Vec::new();
        let mut complex_pats = Vec::new();
        let Some(p_app) = b
            .child_rule("HeadPattern")
            .and_then(|hp| hp.find_first("PatternApp"))
        else {
            return Ok((pvars, complex_pats));
        };
        if p_app.child_rule("PatternHead").is_none() {
            return Ok((pvars, complex_pats));
        }
        for ap in p_app.child_rules("AtomicPattern") {
            let txt = ap.collect_text();
            let tr = txt.trim();
            if tr == "()" {
                let pv = self.fresh.fresh("__unit");
                scope.insert(pv.clone());
                pvars.push(pv);
                continue;
            }
            if tr == "_" {
                let pv = self.fresh.fresh("_");
                scope.insert(pv.clone());
                pvars.push(pv);
                continue;
            }
            if let Some((pname, is_flt, is_arr, is_str, ty_nm)) = single_typed_param_pattern(ap) {
                let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
                env.insert(
                    pname,
                    Binding::val_typed(pv.clone(), is_flt, is_arr, is_str, ty_nm),
                );
                scope.insert(pv.clone());
                pvars.push(pv);
                continue;
            }
            match self.lower_atomic_pattern(ap)? {
                Pat::Var(raw) => {
                    let pv = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                    env.insert(raw, Binding::val(pv.clone(), false, false, false));
                    scope.insert(pv.clone());
                    pvars.push(pv);
                }
                Pat::Wild => {
                    let pv = self.fresh.fresh("_");
                    scope.insert(pv.clone());
                    pvars.push(pv);
                }
                other => {
                    let pv = self.fresh.fresh("_bp");
                    scope.insert(pv.clone());
                    pvars.push(pv.clone());
                    complex_pats.push((pv, other));
                }
            }
        }
        Ok((pvars, complex_pats))
    }

    fn lower_fn_block(
        &mut self,
        b: &CstNode,
        complex_pats: &[(String, Pat)],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let Some(blk) = b.child_rule("Block") else {
            return Err(unsupported_declaration(b));
        };
        if complex_pats.is_empty() {
            return Ok(self.lower_block(blk, env, scope)?.expr);
        }
        let Some(ba) = blk.child_rule("BlockAt") else {
            return Err(unsupported_expression(blk));
        };
        self.lower_lambda_with_pats(complex_pats, ba, incomplete_match(), env, scope)
    }

    fn lower_top_binding(
        &mut self,
        b: &CstNode,
        is_entry: bool,
        has_entry_attr: bool,
    ) -> Result<(), String> {
        let Some((fname, params, ret_f, is_attr_entry)) = parse_binding_head(b) else {
            return Err(unsupported_declaration(b));
        };
        self.check_binding_head(b, &fname)?;
        let is_entry_pt = is_entry && (has_entry_attr || is_attr_entry || fname == "main");
        let sym = self.top_sym(&fname);
        self.fn_ret_float.insert(sym.clone(), ret_f);
        self.fn_arities.insert(sym.clone(), params.len());

        let mut env = BTreeMap::new();
        let mut scope = BTreeSet::new();
        let (pvars, complex_pats) = self.prepare_fn_params(b, &mut env, &mut scope)?;
        let body = self.lower_fn_block(b, &complex_pats, &env, &scope)?;
        if is_entry_pt {
            if pvars.is_empty() {
                self.entry_target = Some(sym.clone());
            } else {
                let wrap = self.gen_sym(&format!("{}_entry0", clean_sym(&fname)));
                self.entry_target = Some(wrap.clone());
                self.funcs.borrow_mut().push(simple_fn(
                    wrap,
                    true,
                    Vec::new(),
                    app(&sym, vec![int(0); pvars.len()]),
                ));
            }
        }
        self.funcs
            .borrow_mut()
            .push(simple_fn(sym, true, pvars, body));
        Ok(())
    }

    /// An error when the head of the binding `b` is a pattern that binds more than the name
    /// `name` and its parameters.
    fn check_binding_head(&self, b: &CstNode, name: &str) -> Result<(), String> {
        let is_case = is_fn_binding(b) && self.resolve_ctor(&[name.to_owned()]).is_some();
        if is_case || !has_plain_head(b, name) {
            return Err(unsupported_declaration(b));
        }
        Ok(())
    }

    fn lower_block(
        &mut self,
        blk: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let ba = blk
            .child_rule("BlockAt")
            .ok_or_else(|| unsupported_expression(blk))?;
        self.lower_block_at(ba, env, scope)
    }

    fn lower_block_at_untyped(
        &mut self,
        ba: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = ba.child_rules("SeqItem");
        self.lower_seq_items(&items, env, scope)
    }

    fn lower_seq_items(
        &mut self,
        items: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if items.is_empty() {
            return Ok(TypedExpr::scalar(unit()));
        }
        let item = items[0];
        let rest = &items[1..];

        if let Some(la) = item.child_rule("LetAt") {
            let in_block = item.child_rule("BlockAt");
            return self.lower_let_at(
                la,
                env,
                scope,
                Box::new(move |ctx, e, s| match in_block {
                    Some(ib) => ctx.lower_block_at(ib, e, s),
                    None => ctx.lower_seq_items(rest, e, s),
                }),
            );
        }

        let head = if is_plain(item)
            && let Some(te) = item.child_rule("TypedExpr")
        {
            self.lower_typed_expr(te, env, scope)?
        } else if item.has_token("do")
            && let Some(ba) = item.child_rule("BlockAt")
        {
            self.lower_block_at(ba, env, scope)?
        } else {
            // `yield`, `return`, `do!` and the like outside a computation expression
            return Err(unsupported_expression(item));
        };
        if rest.is_empty() {
            return Ok(head);
        }
        let tmp = self.fresh.fresh("_seq");
        let tail = self.lower_seq_items(rest, env, scope)?;
        let expr = let_in(tmp, head.expr, tail.expr);
        Ok(TypedExpr { expr, ..tail })
    }

    #[allow(clippy::type_complexity)]
    fn lower_let_at<'a>(
        &mut self,
        la: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        tail_fn: Box<
            dyn FnOnce(
                    &mut Self,
                    &BTreeMap<String, Binding>,
                    &BTreeSet<String>,
                ) -> Result<TypedExpr, String>
                + 'a,
        >,
    ) -> Result<TypedExpr, String> {
        let mut env_after = env.clone();
        let scope_after = scope.clone();

        // `let!` and `and!` belong to a computation expression. `use` disposes of its value at
        // the end of the block, which has no lowering.
        let keywords = [la.child_rules("LetKw"), la.child_rules("AndKw")].concat();
        if keywords
            .iter()
            .map(|k| k.collect_text())
            .any(|k| k.contains('!') || k.trim() == "use")
        {
            return Err(unsupported_expression(la));
        }

        let bindings = la.child_rules("Binding");
        let mut fn_entries = Vec::new();
        let mut val_entries = Vec::new();
        for b in bindings {
            if is_fn_binding(b) {
                let (fname, params, ret_f, _) =
                    parse_binding_head(b).ok_or_else(|| unsupported_declaration(b))?;
                self.check_binding_head(b, &fname)?;
                fn_entries.push((b, fname, params, ret_f));
            } else {
                val_entries.push(b);
            }
        }
        // A value is computed where the names of its group are not in scope yet.
        if la.has_token("rec")
            && let Some(value) = val_entries.first()
        {
            return Err(unsupported_declaration(value));
        }

        if !fn_entries.is_empty() {
            // The functions of the group may call one another, so the captures of one include
            // those of every function it reaches. The first pass passes a marker variable for the
            // captures of each function; the second passes the captures. A function that is alone
            // reaches only itself and needs no marker.
            let alone = fn_entries.len() == 1;
            let mut group = Vec::with_capacity(fn_entries.len());
            for (b, fname, params, ret_f) in &fn_entries {
                let sym = self.fresh.fresh(&clean_sym(fname));
                let marker = (!alone).then(|| format!("{sym}__caps"));
                env_after.insert(
                    fname.clone(),
                    Binding::LocalFn {
                        sym: sym.clone(),
                        caps: marker.iter().cloned().collect(),
                        ret_float: *ret_f,
                        arity: params.len(),
                    },
                );
                group.push((*b, fname.clone(), *ret_f, sym, marker));
            }
            let markers: Vec<String> = group.iter().filter_map(|g| g.4.clone()).collect();
            let mut first_pass = Vec::with_capacity(group.len());
            let mut free = Vec::with_capacity(group.len());
            for (b, fname, ..) in &group {
                let mut inner_env = env_after.clone();
                // Without `rec`, the body of `let (+) a b = ...` calls the `+` before it.
                if fname.starts_with('(') && !la.has_token("rec") {
                    match env.get(fname) {
                        Some(before) => inner_env.insert(fname.clone(), before.clone()),
                        None => inner_env.remove(fname),
                    };
                }
                let mut inner_scope = scope_after.clone();
                inner_scope.extend(markers.iter().cloned());
                let (pvars, complex_pats) =
                    self.prepare_fn_params(b, &mut inner_env, &mut inner_scope)?;
                let first_inner = self.funcs.borrow().len();
                let body = self.lower_fn_block(b, &complex_pats, &inner_env, &inner_scope)?;
                let inner_funcs = self.funcs.borrow_mut().split_off(first_inner);
                let bound: BTreeSet<String> = pvars.iter().cloned().collect();
                let mut fvs = BTreeSet::new();
                collect_free_vars(&body, &bound, &mut fvs);
                fvs.retain(|v| scope_after.contains(v) || markers.contains(v));
                free.push(fvs);
                first_pass.push((
                    pvars,
                    complex_pats,
                    inner_env,
                    inner_scope,
                    body,
                    inner_funcs,
                ));
            }
            let group_caps = resolve_group_captures(&markers, &free);
            for (k, (_, fname, ret_f, sym, _)) in group.iter().enumerate() {
                let binding = Binding::LocalFn {
                    sym: sym.clone(),
                    caps: group_caps[k].clone(),
                    ret_float: *ret_f,
                    arity: first_pass[k].0.len(),
                };
                for env in first_pass
                    .iter_mut()
                    .map(|first| &mut first.2)
                    .chain([&mut env_after])
                {
                    // A parameter may hide the name of a function of the group.
                    if matches!(env.get(fname), Some(Binding::LocalFn { sym: s, .. }) if s == sym) {
                        env.insert(fname.clone(), binding.clone());
                    }
                }
            }
            for (k, first) in first_pass.into_iter().enumerate() {
                let (pvars, complex_pats, inner_env, inner_scope, first_body, inner_funcs) = first;
                let (b, _, ret_f, sym, _) = &group[k];
                let relower =
                    !group_caps[k].is_empty() || free[k].iter().any(|v| markers.contains(v));
                if alone || !relower {
                    self.funcs.borrow_mut().extend(inner_funcs);
                }
                let body = if relower {
                    self.lower_fn_block(b, &complex_pats, &inner_env, &inner_scope)?
                } else {
                    first_body
                };
                let arity = pvars.len();
                let mut full_params = group_caps[k].clone();
                full_params.extend(pvars);
                self.fn_ret_float.insert(sym.clone(), *ret_f);
                self.fn_arities.insert(sym.clone(), arity);
                self.funcs
                    .borrow_mut()
                    .push(simple_fn(sym.clone(), false, full_params, body));
            }
        }

        self.lower_let_vals(&val_entries, env, scope, env_after, scope_after, tail_fn)
    }

    #[allow(clippy::type_complexity)]
    fn lower_let_vals<'a>(
        &mut self,
        val_entries: &[&CstNode],
        eval_env: &BTreeMap<String, Binding>,
        eval_scope: &BTreeSet<String>,
        mut env_after: BTreeMap<String, Binding>,
        mut scope_after: BTreeSet<String>,
        tail_fn: Box<
            dyn FnOnce(
                    &mut Self,
                    &BTreeMap<String, Binding>,
                    &BTreeSet<String>,
                ) -> Result<TypedExpr, String>
                + 'a,
        >,
    ) -> Result<TypedExpr, String> {
        let Some((&b, rest_vals)) = val_entries.split_first() else {
            return tail_fn(self, &env_after, &scope_after);
        };
        let is_mut = b.has_token("mutable");
        let blk = b
            .child_rule("Block")
            .ok_or_else(|| unsupported_declaration(b))?;
        let rhs = self.lower_block(blk, eval_env, eval_scope)?;
        let pat_n = b
            .child_rule("HeadPattern")
            .and_then(|hp| hp.child_rule("Pattern"))
            .ok_or_else(|| unsupported_declaration(b))?;
        let pat = self.lower_pattern(pat_n)?;
        match pat {
            Pat::Var(raw) => {
                let vn = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                scope_after.insert(vn.clone());
                let val_e = if is_mut {
                    env_after.insert(
                        raw,
                        Binding::MutCell {
                            cell: vn.clone(),
                            is_float: rhs.is_float,
                            is_array: rhs.is_array,
                            is_string: rhs.is_string,
                            type_name: rhs.type_name.clone(),
                        },
                    );
                    prim(PrimOp::RefNew, vec![rhs.expr])
                } else {
                    env_after.insert(
                        raw,
                        Binding::val_typed(
                            vn.clone(),
                            rhs.is_float,
                            rhs.is_array,
                            rhs.is_string,
                            rhs.type_name.clone(),
                        ),
                    );
                    rhs.expr
                };
                let tail = self.lower_let_vals(
                    rest_vals,
                    eval_env,
                    eval_scope,
                    env_after,
                    scope_after,
                    tail_fn,
                )?;
                let mut res = tail;
                res.expr = let_in(vn, val_e, res.expr);
                Ok(res)
            }
            Pat::Wild => {
                let vn = self.fresh.fresh("_w");
                let mut tail = self.lower_let_vals(
                    rest_vals,
                    eval_env,
                    eval_scope,
                    env_after,
                    scope_after,
                    tail_fn,
                )?;
                tail.expr = let_in(vn, rhs.expr, tail.expr);
                Ok(tail)
            }
            other_pat => {
                if is_mut {
                    return Err(unsupported_declaration(b));
                }
                let sv = self.fresh.fresh("_let");
                let mut s2 = scope_after.clone();
                s2.insert(sv.clone());
                let base = LowerCtx {
                    entry_target: None,
                    ..self.clone()
                };
                let rest_owned: Vec<CstNode> = rest_vals.iter().map(|&n| n.clone()).collect();
                let eval_env_c = eval_env.clone();
                let eval_scope_c = eval_scope.clone();
                let tail_meta = Rc::new(Cell::new((false, false, false)));
                let tail_meta_cb = Rc::clone(&tail_meta);
                let arm: PatArm<'_> = (
                    other_pat,
                    None,
                    Box::new(move |p_env, p_scope, fr| {
                        let mut sub = LowerCtx {
                            fresh: fr.clone(),
                            ..base
                        };
                        for (k, v) in p_env {
                            env_after
                                .insert(k.clone(), Binding::val(v.clone(), false, false, false));
                        }
                        scope_after.extend(p_scope.iter().cloned());
                        let rest_refs: Vec<&CstNode> = rest_owned.iter().collect();
                        let r = sub.lower_let_vals(
                            &rest_refs,
                            &eval_env_c,
                            &eval_scope_c,
                            env_after,
                            scope_after,
                            tail_fn,
                        );
                        *fr = sub.fresh.clone();
                        match r {
                            Ok(t) => {
                                tail_meta_cb.set((t.is_float, t.is_array, t.is_string));
                                t.expr
                            }
                            Err(e) => {
                                sub.record_error(e);
                                unit()
                            }
                        }
                    }),
                );
                let compiled = self.match_value(&sv, vec![arm], incomplete_match(), &s2)?;
                let (is_float, is_array, is_string) = tail_meta.get();
                Ok(TypedExpr {
                    expr: let_in(sv, rhs.expr, compiled),
                    is_float,
                    is_array,
                    is_string,
                    type_name: None,
                    ty: None,
                })
            }
        }
    }

    fn lower_typed_expr_untyped(
        &mut self,
        te: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(ae) = te.child_rule("AssignExpr") {
            return self.lower_assign_expr(ae, env, scope);
        }
        Err(unsupported_expression(te))
    }

    fn lower_assign_expr(
        &mut self,
        ae: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let lhs_te = ae
            .child_rule("TupleExpr")
            .ok_or("AssignExpr missing TupleExpr")?;
        if let Some(rhs_ae) = ae.child_rule("AssignExpr") {
            let rhs = self.lower_assign_expr(rhs_ae, env, scope)?;
            // `r := x` sets the cell that `r` holds, and not `r`.
            let assigned = if ae.has_token(":=") {
                None
            } else {
                self.lower_assign_target(lhs_te, rhs, env, scope)?
            };
            return assigned.ok_or_else(|| unsupported_expression(ae));
        }
        self.lower_tuple_expr(lhs_te, env, scope)
    }

    /// `x <- v` for a local variable and `a.[i] <- v` for an array, or `None` for another target.
    fn lower_assign_target(
        &mut self,
        lhs_te: &CstNode,
        rhs: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Option<TypedExpr>, String> {
        let target = core_of(lhs_te);
        if target.kind == "AtomCore"
            && let Some(name) = atomic_base_ident(target)
            && let Some(Binding::MutCell { cell, .. }) = env.get(&name)
        {
            let args = vec![var(cell), rhs.expr];
            return Ok(Some(TypedExpr::scalar(prim(PrimOp::RefSet, args))));
        }
        if target.kind == "Atomic"
            && let Some(ac) = target.child_rule("AtomCore")
            && let Some(index) = only_child_rule(target, "PostFix").and_then(single_index)
        {
            let array = self.lower_atom_core(ac, env, scope)?;
            if !array.is_array {
                return Ok(None);
            }
            let index = self.lower_range_expr(index, env, scope)?;
            let args = vec![array.expr, index.expr, rhs.expr];
            return Ok(Some(TypedExpr::scalar(prim(PrimOp::ArraySet, args))));
        }
        Ok(None)
    }

    fn lower_tuple_expr_untyped(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = node.child_rules("RangeExpr");
        if items.len() == 1 {
            return self.lower_range_expr(items[0], env, scope);
        }
        let mut exprs = Vec::with_capacity(items.len());
        for it in items {
            exprs.push(self.lower_range_expr(it, env, scope)?.expr);
        }
        let n = exprs.len();
        let (tag, cname) = match n {
            2 => (TAG_TUPLE2, "_Tuple2".to_owned()),
            3 => (TAG_TUPLE3, "_Tuple3".to_owned()),
            4 => (TAG_TUPLE4, "_Tuple4".to_owned()),
            k => {
                let nm = format!("_Tuple{k}");
                let t = self.ctors.borrow_mut().get_or_register(&nm, k);
                (t, nm)
            }
        };
        Ok(TypedExpr::scalar(make_con(tag, cname, exprs)))
    }

    fn lower_range_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        match only_child_rule(node, "OrExpr") {
            Some(e) if !node.has_token("..") => self.lower_or_expr(e, env, scope),
            _ => Err(unsupported_expression(node)),
        }
    }

    fn lower_or_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        for op_n in node.child_rules("OrOp") {
            self.check_not_redefined(op_n, env)?;
        }
        let items = node.child_rules("AndExpr");
        let mut cur = self.lower_and_expr(items[0], env, scope)?;
        for rhs in items.into_iter().skip(1) {
            let r = self.lower_and_expr(rhs, env, scope)?;
            cur = TypedExpr::scalar(if_else(cur.expr, bool_lit(true), r.expr));
        }
        Ok(cur)
    }

    fn lower_and_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        for op_n in node.child_rules("AndOp") {
            self.check_not_redefined(op_n, env)?;
        }
        let items = node.child_rules("CompareExpr");
        let mut cur = self.lower_compare_expr(items[0], env, scope)?;
        for rhs in items.into_iter().skip(1) {
            let r = self.lower_compare_expr(rhs, env, scope)?;
            cur = TypedExpr::scalar(if_else(cur.expr, r.expr, bool_lit(false)));
        }
        Ok(cur)
    }

    fn lower_compare_expr_untyped(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        // The operators of this level, `|>`, `<|`, `>>` and `<<` included, have one precedence and
        // associate to the left (F# specification, 4.4.2).
        // A cast applies to everything before it.
        let start = place_of(node).0;
        let mut cur: Option<TypedExpr> = None;
        let mut op = None;
        let mut is_checked = false;
        for part in &node.children {
            if part.is_token {
                is_checked = part.text == ":?>" || (is_checked && part.text != ":>");
                continue;
            }
            cur = match (part.kind.as_str(), cur, op) {
                ("CompareOp", l, _) => {
                    op = Some(part);
                    l
                }
                ("HatExpr", Some(l), Some(op_n)) => {
                    let r = self.lower_hat_expr(part, env, scope)?;
                    let e = self.binary_operator(op_n, l, r, env, scope)?;
                    Some(self.typed((start, place_of(part).1), e))
                }
                ("HatExpr", _, _) => Some(self.lower_hat_expr(part, env, scope)?),
                ("AppType", Some(x), _) if is_checked => Some(self.checked_cast(x, part)?),
                (_, x, _) => x,
            };
        }
        cur.ok_or_else(|| "CompareExpr missing HatExpr".to_owned())
    }

    /// `x :?> T`. A value does not have its type at run time, so the cast is only done when `T`
    /// is the type that the inference gives `x`.
    fn checked_cast(&self, x: TypedExpr, target: &CstNode) -> Result<TypedExpr, String> {
        if x.ty.is_some() && self.type_at(target) == x.ty {
            return Ok(x);
        }
        let why = format!(
            "unsupported cast `:?> {}`: the type of the value is not known to be the same at compile time",
            target.collect_text().trim()
        );
        Err(error_at(target, &why))
    }

    /// `l op r` for a pipe, a composition or a comparison. The callers pass no other operator.
    fn combine_fs_compare(&mut self, l: TypedExpr, op: &str, r: TypedExpr) -> TypedExpr {
        match op {
            "|>" => TypedExpr::scalar(mimoid_lang_common::ir::call_closure(r.expr, vec![l.expr])),
            "<|" => TypedExpr::scalar(mimoid_lang_common::ir::call_closure(l.expr, vec![r.expr])),
            ">>" | "<<" => {
                let cv = self.fresh.fresh("_comp");
                let (f1, f2) = if op == ">>" {
                    (l.expr, r.expr)
                } else {
                    (r.expr, l.expr)
                };
                let body = mimoid_lang_common::ir::call_closure(
                    f2,
                    vec![mimoid_lang_common::ir::call_closure(f1, vec![var(&cv)])],
                );
                let mut fvs = BTreeSet::new();
                collect_free_vars(&body, &BTreeSet::from([cv.clone()]), &mut fvs);
                TypedExpr::scalar(self.lift_closure(vec![cv], body, &fvs))
            }
            _ => {
                let zero_cmp = matches!(l.expr, FrontendExpr::IntLit(0))
                    || matches!(r.expr, FrontendExpr::IntLit(0));
                if (l.is_string || r.is_string) && !zero_cmp && matches!(op, "=" | "<>" | "!=") {
                    let eq_e = prim(PrimOp::StrEq, vec![l.expr, r.expr]);
                    return TypedExpr::scalar(if op == "=" {
                        eq_e
                    } else {
                        if_else(eq_e, bool_lit(false), bool_lit(true))
                    });
                }
                if !zero_cmp && let Some(e) = self.compare_values(op, &l, &r) {
                    return TypedExpr::scalar(e);
                }
                let is_f = l.is_float || r.is_float;
                let le = promote_if_needed(l.expr, l.is_float, is_f);
                let re = promote_if_needed(r.expr, r.is_float, is_f);
                let prim_op = match (op, is_f) {
                    ("=", true) => PrimOp::FEq,
                    ("<>", true) | ("!=", true) => PrimOp::FNe,
                    ("<", true) => PrimOp::FLt,
                    ("<=", true) => PrimOp::FLe,
                    (">", true) => PrimOp::FGt,
                    (">=", true) => PrimOp::FGe,
                    ("<>", false) | ("!=", false) => PrimOp::Ne,
                    ("<", false) => PrimOp::Lt,
                    ("<=", false) => PrimOp::Le,
                    (">", false) => PrimOp::Gt,
                    (">=", false) => PrimOp::Ge,
                    // `=`
                    _ => PrimOp::Eq,
                };
                TypedExpr::scalar(prim(prim_op, vec![le, re]))
            }
        }
    }

    fn lower_hat_expr_untyped(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let cons = node
            .child_rule("ConsExpr")
            .ok_or("HatExpr missing ConsExpr")?;
        let lhs = self.lower_cons_expr(cons, env, scope)?;
        if let Some(op_n) = node.child_rule("HatOp")
            && let Some(rhs_n) = node.child_rule("HatExpr")
        {
            let rhs = self.lower_hat_expr(rhs_n, env, scope)?;
            let op = op_n.collect_text();
            let op = op.trim();
            let name = "(@)";
            if op == "@" && !env.contains_key(name) && !self.defines_operator(name, op_n) {
                if let Some(r) = self.resolve_name(&["List".to_owned(), "append".to_owned()]) {
                    return Ok(self.apply_resolved(r, vec![lhs, rhs]));
                }
                return Ok(self.inline_list_append(lhs, rhs));
            }
            return self.binary_operator(op_n, lhs, rhs, env, scope);
        }
        Ok(lhs)
    }

    fn inline_list_append(&mut self, lhs: TypedExpr, rhs: TypedExpr) -> TypedExpr {
        let sym = self.gen_sym("_append");
        if !self.funcs.borrow().iter().any(|f| f.name == sym) {
            let p_a = self.fresh.fresh("_xs");
            let p_b = self.fresh.fresh("_ys");
            let h = self.fresh.fresh("_h");
            let t = self.fresh.fresh("_t");
            let body = case_expr(
                var(&p_a),
                vec![
                    FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: var(&p_b),
                    },
                    FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "_Cons".to_owned(),
                        bindings: vec![h.clone(), t.clone()],
                        body: make_con(
                            TAG_CONS,
                            "_Cons",
                            vec![var(h), app(&sym, vec![var(t), var(&p_b)])],
                        ),
                    },
                ],
                None,
            );
            self.funcs
                .borrow_mut()
                .push(simple_fn(&sym, false, vec![p_a, p_b], body));
        }
        TypedExpr::scalar(app(sym, vec![lhs.expr, rhs.expr]))
    }

    fn lower_cons_expr_untyped(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let head = self.lower_type_test_expr(
            node.child_rule("TypeTestExpr")
                .ok_or("ConsExpr missing TypeTestExpr")?,
            env,
            scope,
        )?;
        if let Some(tail) = node.child_rule("ConsExpr") {
            let t = self.lower_cons_expr(tail, env, scope)?;
            return Ok(TypedExpr::scalar(make_con(
                TAG_CONS,
                "_Cons",
                vec![head.expr, t.expr],
            )));
        }
        Ok(head)
    }

    fn lower_type_test_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let ae = node
            .child_rule("AddExpr")
            .ok_or("TypeTestExpr missing AddExpr")?;
        let mut value = self.lower_add_expr(ae, env, scope)?;
        for target in node.child_rules("AppType") {
            value = self.type_test(value, target)?;
        }
        Ok(value)
    }

    /// `x :? T`. A value does not have its type at run time, so the test has a result only when
    /// `T`, a class whose values are not `null`, is the type that the inference gives `x`.
    fn type_test(&mut self, x: TypedExpr, target: &CstNode) -> Result<TypedExpr, String> {
        let known = x.ty.is_some() && self.type_at(target) == x.ty;
        if !known {
            return Err(unsupported_type_test(target));
        }
        let value = self.fresh.fresh("_tested");
        Ok(TypedExpr::scalar(let_in(value, x.expr, bool_lit(true))))
    }

    fn lower_add_expr_untyped(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = node.child_rules("MulExpr");
        let ops = node.child_rules("AddOp");
        let start = place_of(items[0]).0;
        let mut cur = self.lower_mul_expr(items[0], env, scope)?;
        for (op_n, rhs_n) in ops.into_iter().zip(items.into_iter().skip(1)) {
            let r = self.lower_mul_expr(rhs_n, env, scope)?;
            let e = self.binary_operator(op_n, cur, r, env, scope)?;
            cur = self.typed((start, place_of(rhs_n).1), e);
        }
        Ok(cur)
    }

    fn lower_mul_expr_untyped(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = node.child_rules("PowExpr");
        let ops = node.child_rules("MulOp");
        let start = place_of(items[0]).0;
        let mut cur = self.lower_pow_expr(items[0], env, scope)?;
        for (op_n, rhs_n) in ops.into_iter().zip(items.into_iter().skip(1)) {
            let r = self.lower_pow_expr(rhs_n, env, scope)?;
            let e = self.binary_operator(op_n, cur, r, env, scope)?;
            cur = self.typed((start, place_of(rhs_n).1), e);
        }
        Ok(cur)
    }

    fn lower_pow_expr_untyped(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let pe = node
            .child_rule("PrefixExpr")
            .ok_or("PowExpr missing PrefixExpr")?;
        let base = self.lower_prefix_expr(pe, env, scope)?;
        let (Some(op_n), Some(exponent)) = (node.child_rule("PowOp"), node.child_rule("PowExpr"))
        else {
            return Ok(base);
        };
        let exponent = self.lower_pow_expr(exponent, env, scope)?;
        self.binary_operator(op_n, base, exponent, env, scope)
    }

    fn lower_prefix_expr_untyped(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(op_n) = node.child_rule("PrefixOp")
            && let Some(inner) = node.child_rule("PrefixExpr")
        {
            if let Some(constant) = Self::negative_constant(op_n, inner) {
                return constant;
            }
            let operand = self.lower_prefix_expr(inner, env, scope)?;
            return self.prefix_operator(op_n, operand, env, scope);
        }
        if let Some(ke) = node.child_rule("KeywordExpr") {
            return self.lower_keyword_expr(ke, env, scope);
        }
        if let Some(ae) = node.child_rule("AppExpr") {
            return self.lower_app_expr(ae, env, scope);
        }
        Err(unsupported_expression(node))
    }

    fn lower_keyword_expr_untyped(
        &mut self,
        ke: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(ie) = ke.child_rule("IfExpr") {
            let bas = ie.child_rules("BlockAt");
            let cond = self.lower_block_at(bas[0], env, scope)?.expr;
            let then_t = self.lower_block_at(bas[1], env, scope)?;
            let elifs = ie.child_rules("ElifBranch");
            let mut else_t = if let Some(eb) = ie.child_rule("ElseBranch")
                && let Some(eba) = eb.child_rule("BlockAt")
            {
                self.lower_block_at(eba, env, scope)?
            } else {
                TypedExpr::scalar(unit())
            };
            for el in elifs.into_iter().rev() {
                let ebas = el.child_rules("BlockAt");
                let ec = self.lower_block_at(ebas[0], env, scope)?.expr;
                let et = self.lower_block_at(ebas[1], env, scope)?;
                else_t = TypedExpr {
                    expr: if_else(ec, et.expr, else_t.expr),
                    is_float: et.is_float || else_t.is_float,
                    is_array: et.is_array || else_t.is_array,
                    is_string: et.is_string || else_t.is_string,
                    type_name: et.type_name.or(else_t.type_name),
                    ty: None,
                };
            }
            return Ok(TypedExpr {
                expr: if_else(cond, then_t.expr, else_t.expr),
                is_float: then_t.is_float || else_t.is_float,
                is_array: then_t.is_array || else_t.is_array,
                is_string: then_t.is_string || else_t.is_string,
                type_name: then_t.type_name.or(else_t.type_name),
                ty: None,
            });
        }

        if let Some(me) = ke.child_rule("MatchExpr") {
            if me.has_token("match!") {
                return Err(unsupported_expression(ke));
            }
            let scrut = self
                .lower_block_at(me.child_rule("BlockAt").unwrap(), env, scope)?
                .expr;
            let sv = self.fresh.fresh("_m");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let cs = me.child_rule("Clauses").unwrap();
            let body = self.lower_clauses(&sv, cs, incomplete_match(), env, &s2)?;
            return Ok(TypedExpr::scalar(let_in(sv, scrut, body)));
        }

        if let Some(te) = ke.child_rule("TryExpr") {
            let bas = te.child_rules("BlockAt");
            let mut try_t = self.lower_block_at(bas[0], env, scope)?;
            if let Some(cs) = te.child_rule("Clauses") {
                let ex_v = self.fresh.fresh("_ex");
                let mut s2 = scope.clone();
                s2.insert(ex_v.clone());
                // An exception that no clause takes goes on.
                let again = throw_expr(var(&ex_v));
                let handler_e = self.lower_clauses(&ex_v, cs, again, env, &s2)?;
                try_t.expr = try_catch(try_t.expr, ex_v, handler_e);
                return Ok(try_t);
            }
            return Err(unsupported_expression(ke));
        }

        if ke.has_token("while") {
            let bas = ke.child_rules("BlockAt");
            let cond = self.lower_block_at(bas[0], env, scope)?.expr;
            let body = self.lower_block_at(bas[1], env, scope)?.expr;
            return Ok(TypedExpr::scalar(while_loop(cond, body)));
        }

        if let Some(fe) = ke.child_rule("ForExpr") {
            let tes = fe.child_rules("TypedExpr");
            let fb = fe.child_rule("ForBody").unwrap();
            let body_ba = fb.child_rule("BlockAt").unwrap();
            if tes.len() < 2 {
                let pat = fe
                    .child_rule("Pattern")
                    .map(|p| self.lower_pattern(p))
                    .transpose()?
                    .unwrap_or(Pat::Wild);
                let over = fe
                    .child_rule("BlockAt")
                    .ok_or_else(|| unsupported_expression(fe))?;
                let seq_t = self.lower_block_at(over, env, scope)?;
                let (pv, body_e) = match pat {
                    Pat::Var(raw) => {
                        let pv = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                        let mut env2 = env.clone();
                        env2.insert(raw, Binding::val(pv.clone(), false, false, false));
                        let mut scope2 = scope.clone();
                        scope2.insert(pv.clone());
                        (pv, self.lower_block_at(body_ba, &env2, &scope2)?.expr)
                    }
                    Pat::Wild => {
                        let pv = self.fresh.fresh("_it");
                        (pv, self.lower_block_at(body_ba, env, scope)?.expr)
                    }
                    other_pat => {
                        let pv = self.fresh.fresh("_it");
                        // The loop skips the items that do not match.
                        let body_e = self.lower_lambda_with_pats(
                            &[(pv.clone(), other_pat)],
                            body_ba,
                            unit(),
                            env,
                            scope,
                        )?;
                        (pv, body_e)
                    }
                };
                let clo = self.lift_closure(vec![pv], body_e, scope);
                let (module, seq_t) = if seq_t.is_array {
                    ("Array", seq_t)
                } else {
                    ("__CoreList", self.list_of(over, seq_t)?)
                };
                return self.call_library(
                    over,
                    [module, "iter"],
                    vec![TypedExpr::scalar(clo), seq_t],
                );
            }
            let pattern = fe
                .child_rule("Pattern")
                .ok_or_else(|| unsupported_expression(fe))?;
            let var_name = match self.lower_pattern(pattern)? {
                Pat::Var(name) => name,
                Pat::Wild => "_".to_owned(),
                _ => return Err(unsupported_pattern(pattern)),
            };
            let lo = self.lower_typed_expr(tes[0], env, scope)?.expr;
            let hi = self.lower_typed_expr(tes[1], env, scope)?.expr;
            let down = fe.has_token("downto");

            let cell_v = self.fresh.fresh(&format!("_{}_cell", clean_sym(&var_name)));
            let hi_v = self.fresh.fresh("_hi");
            let iter_v = self.fresh.fresh(&format!("_{}", clean_sym(&var_name)));
            let mut env2 = env.clone();
            env2.insert(var_name, Binding::val(iter_v.clone(), false, false, false));
            let mut scope2 = scope.clone();
            scope2.insert(cell_v.clone());
            scope2.insert(hi_v.clone());
            scope2.insert(iter_v.clone());

            let body_e = self.lower_block_at(body_ba, &env2, &scope2)?.expr;
            let step_expr = prim(
                if down { PrimOp::Sub } else { PrimOp::Add },
                vec![var(&iter_v), int(1)],
            );
            let loop_body = let_in(
                &iter_v,
                prim(PrimOp::RefGet, vec![var(&cell_v)]),
                let_in(
                    self.fresh.fresh("_fb"),
                    body_e,
                    prim(PrimOp::RefSet, vec![var(&cell_v), step_expr]),
                ),
            );
            let cond = prim(
                if down { PrimOp::Ge } else { PrimOp::Le },
                vec![prim(PrimOp::RefGet, vec![var(&cell_v)]), var(&hi_v)],
            );
            return Ok(TypedExpr::scalar(let_in(
                &cell_v,
                prim(PrimOp::RefNew, vec![lo]),
                let_in(&hi_v, hi, while_loop(cond, loop_body)),
            )));
        }

        if let Some(ba) = ke.child_rule("BlockAt")
            && let Some(la) = ke.child_rule("LetAt")
        {
            return self.lower_let_at(
                la,
                env,
                scope,
                Box::new(move |ctx, e, s| ctx.lower_block_at(ba, e, s)),
            );
        }

        if ke.has_token("fun")
            && let Some(ba) = ke.child_rule("BlockAt")
        {
            let mut env2 = env.clone();
            let mut scope2 = scope.clone();
            let mut pvars = Vec::new();
            let mut complex_pats: Vec<(String, Pat)> = Vec::new();
            for ap in ke.child_rules("AtomicPattern") {
                let p = self.lower_atomic_pattern(ap)?;
                match p {
                    Pat::Var(raw) => {
                        let pv = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                        env2.insert(raw, Binding::val(pv.clone(), false, false, false));
                        scope2.insert(pv.clone());
                        pvars.push(pv);
                    }
                    Pat::Wild => {
                        let pv = self.fresh.fresh("_w");
                        scope2.insert(pv.clone());
                        pvars.push(pv);
                    }
                    other => {
                        let pv = self.fresh.fresh("_fp");
                        scope2.insert(pv.clone());
                        pvars.push(pv.clone());
                        complex_pats.push((pv, other));
                    }
                }
            }
            let body_e = if complex_pats.is_empty() {
                self.lower_block_at(ba, &env2, &scope2)?.expr
            } else {
                self.lower_lambda_with_pats(&complex_pats, ba, incomplete_match(), &env2, &scope2)?
            };
            return Ok(TypedExpr::scalar(self.lift_closure(pvars, body_e, scope)));
        }

        // `function` and `fixed`
        Err(unsupported_expression(ke))
    }

    /// Call the function `path` of the embedded library for the expression at `node`.
    fn call_library(
        &mut self,
        node: &CstNode,
        path: [&str; 2],
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let path = path.map(str::to_owned);
        let f = self
            .resolve_name(&path)
            .ok_or_else(|| unresolved_at(node, &path.join(".")))?;
        Ok(self.apply_resolved(f, args))
    }

    /// The items of the collection `e` at `node` as a list, which a sequence, a set and a map
    /// already are.
    fn list_of(&mut self, node: &CstNode, e: TypedExpr) -> Result<TypedExpr, String> {
        if e.is_array {
            return self.call_library(node, ["__CoreList", "ofArray"], vec![e]);
        }
        if e.is_string {
            return self.call_library(node, ["String", "toSeq"], vec![e]);
        }
        match self.type_head(node).as_deref() {
            Some(LIST | SEQ | "Set" | "Map") => Ok(e),
            Some(other) => {
                let why = format!("unsupported collection of the type `{other}`");
                Err(error_at(node, &why))
            }
            None => Err(error_at(
                node,
                "cannot determine the type of the collection",
            )),
        }
    }

    /// The body `ba` with the variables of `pats`, or `unmatched` when a value does not match its
    /// pattern.
    fn lower_lambda_with_pats(
        &mut self,
        pats: &[(String, Pat)],
        ba: &CstNode,
        unmatched: FrontendExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let Some(((sv, pat), rest)) = pats.split_first() else {
            return Ok(self.lower_block_at(ba, env, scope)?.expr);
        };
        let mut s2 = scope.clone();
        s2.insert(sv.clone());
        let base = LowerCtx {
            entry_target: None,
            ..self.clone()
        };
        let env_c = env.clone();
        let rest_owned: Vec<(String, Pat)> = rest.to_vec();
        let ba_owned = ba.clone();
        let unmatched_rest = unmatched.clone();
        let arm: PatArm<'_> = (
            pat.clone(),
            None,
            Box::new(move |p_env, p_scope, fr| {
                let mut sub = LowerCtx {
                    fresh: fr.clone(),
                    ..base
                };
                let mut env2 = env_c.clone();
                for (k, v) in p_env {
                    env2.insert(k.clone(), Binding::val(v.clone(), false, false, false));
                }
                let mut scope2 = s2.clone();
                scope2.extend(p_scope.iter().cloned());
                let res = sub.lower_lambda_with_pats(
                    &rest_owned,
                    &ba_owned,
                    unmatched_rest,
                    &env2,
                    &scope2,
                );
                *fr = sub.fresh.clone();
                match res {
                    Ok(e) => e,
                    Err(e) => {
                        sub.record_error(e);
                        unit()
                    }
                }
            }),
        );
        self.match_value(sv, vec![arm], unmatched, scope)
    }

    /// Match the value in `sv` against `arms`. `unmatched` is the result when no arm matches.
    fn match_value(
        &mut self,
        sv: &str,
        mut arms: Vec<PatArm<'_>>,
        unmatched: FrontendExpr,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        arms.push((Pat::Wild, None, Box::new(move |_, _, _| unmatched)));
        let compiled = compile_pat_arms(sv, arms, &BTreeMap::new(), scope, &mut self.fresh);
        self.take_error()?;
        Ok(compiled)
    }

    fn lower_app_expr_untyped(
        &mut self,
        ae: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let ah = ae.child_rule("AppHead").ok_or("AppExpr missing AppHead")?;
        let arg_nodes = ae.child_rules("ArgExpr");

        if arg_nodes.is_empty() {
            return self.lower_app_head(ah, env, scope);
        }

        if arg_nodes.len() == 1
            && let Some(at) = arg_nodes[0].child_rule("Atomic")
            && at.child_rules("PostFix").is_empty()
            && let Some(ac) = at.child_rule("AtomCore")
            && let Some(bb) = ac.child_rule("BraceBody")
            && bb.child_rule("ObjectExpr").is_none()
            && bb.child_rule("RecordExprFieldsAt").is_none()
        {
            let builder_te = self.lower_app_head(ah, env, scope)?;
            return self.lower_computation_expr(builder_te, bb, env, scope);
        }

        let mut args = Vec::with_capacity(arg_nodes.len());
        for an in arg_nodes {
            args.push(self.lower_arg_expr(an, env, scope)?);
        }

        if let Some(at) = ah.child_rule("Atomic") {
            let head_path = atomic_simple_path(at);
            if let Some(path) = head_path {
                return self.lower_fsharp_call(at, &path, args, env, scope);
            }
        }

        let callee = self.lower_app_head(ah, env, scope)?;
        Ok(TypedExpr::scalar(mimoid_lang_common::ir::call_closure(
            callee.expr,
            args.into_iter().map(|a| a.expr).collect(),
        )))
    }

    fn lower_computation_expr(
        &mut self,
        builder_te: TypedExpr,
        bb: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let b_type = builder_te.type_name.clone();
        let b_var = self.fresh.fresh("_ce_b");
        let mut env2 = env.clone();
        env2.insert(
            b_var.clone(),
            Binding::val_typed(b_var.clone(), false, false, false, b_type.clone()),
        );
        let mut scope2 = scope.clone();
        scope2.insert(b_var.clone());

        let items = bb
            .child_rule("BlockAt")
            .map(|ba| ba.child_rules("SeqItem"))
            .unwrap_or_default();
        let mut body = self.lower_ce_items(&b_var, b_type.as_deref(), &items, &env2, &scope2)?;
        if self.has_builder_member(b_type.as_deref(), "Delay") {
            let u = self.fresh.fresh("__unit");
            let clo = self.lift_closure(vec![u], body, &scope2);
            body = self.call_ce_member(&b_var, b_type.as_deref(), "Delay", vec![clo]);
        }
        if self.has_builder_member(b_type.as_deref(), "Run") {
            body = self.call_ce_member(&b_var, b_type.as_deref(), "Run", vec![body]);
        }
        Ok(TypedExpr::scalar(let_in(b_var, builder_te.expr, body)))
    }

    fn has_builder_member(&self, b_type: Option<&str>, member: &str) -> bool {
        let Some(bt) = b_type else {
            return false;
        };
        let Some(ti) = self.lookup_type_info(bt) else {
            return false;
        };
        ti.methods
            .get(member)
            .is_some_and(|(_, _, _, is_static)| !*is_static)
    }

    fn call_ce_member(
        &mut self,
        b_var: &str,
        b_type: Option<&str>,
        member: &str,
        args: Vec<FrontendExpr>,
    ) -> FrontendExpr {
        if let Some(bt) = b_type
            && let Some(ti) = self.lookup_type_info(bt)
            && let Some((fn_sym, extra_arity, is_prop, is_static)) = ti.methods.get(member)
            && !*is_static
        {
            if *is_prop {
                return app(fn_sym, vec![var(b_var)]);
            }
            let packed = if *extra_arity == 1 && args.len() > 1 {
                let (tag, cname) = tuple_ctor_for_len(args.len(), &mut self.ctors.borrow_mut());
                vec![make_con(tag, cname, args)]
            } else if *extra_arity == 1 && args.is_empty() {
                vec![unit()]
            } else {
                args
            };
            let mut call_args = vec![var(b_var)];
            call_args.extend(packed);
            return app(fn_sym, call_args);
        }
        unit()
    }

    fn ce_wrap_rest(
        &mut self,
        b_var: &str,
        b_type: Option<&str>,
        first: FrontendExpr,
        rest: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        if rest.is_empty() {
            return Ok(first);
        }
        let rest_e = self.lower_ce_items(b_var, b_type, rest, env, scope)?;
        let rhs = if self.has_builder_member(b_type, "Delay") {
            let u = self.fresh.fresh("__unit");
            let clo = self.lift_closure(vec![u], rest_e, scope);
            self.call_ce_member(b_var, b_type, "Delay", vec![clo])
        } else {
            rest_e
        };
        if self.has_builder_member(b_type, "Combine") {
            Ok(self.call_ce_member(b_var, b_type, "Combine", vec![first, rhs]))
        } else {
            let tmp = self.fresh.fresh("_cseq");
            Ok(let_in(tmp, first, rhs))
        }
    }

    fn lower_ce_items(
        &mut self,
        b_var: &str,
        b_type: Option<&str>,
        items: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        if items.is_empty() {
            if self.has_builder_member(b_type, "Zero") {
                return Ok(self.call_ce_member(b_var, b_type, "Zero", Vec::new()));
            }
            return Ok(unit());
        }
        let item = items[0];
        let rest = &items[1..];

        if let Some(la) = item.child_rule("LetAt") {
            let is_bang = la.child_rule("LetKw").is_some_and(|kw| {
                let t = kw.collect_text();
                t.contains("let!") || t.contains("use!")
            });
            if is_bang {
                let bindings = la.child_rules("Binding");
                return self.lower_ce_bang_bindings(
                    b_var,
                    b_type,
                    &bindings,
                    rest,
                    item.child_rule("BlockAt"),
                    env,
                    scope,
                );
            }
            let in_block = item.child_rule("BlockAt");
            let b_var_o = b_var.to_owned();
            let b_type_o = b_type.map(str::to_owned);
            let rest_owned: Vec<CstNode> = rest.iter().map(|&n| n.clone()).collect();
            let in_owned = in_block.cloned();
            return Ok(self
                .lower_let_at(
                    la,
                    env,
                    scope,
                    Box::new(move |ctx, e, s| match in_owned {
                        Some(ref ib) => {
                            let inner_items = ib.child_rules("SeqItem");
                            Ok(TypedExpr::scalar(ctx.lower_ce_items(
                                &b_var_o,
                                b_type_o.as_deref(),
                                &inner_items,
                                e,
                                s,
                            )?))
                        }
                        None => {
                            let refs: Vec<&CstNode> = rest_owned.iter().collect();
                            Ok(TypedExpr::scalar(ctx.lower_ce_items(
                                &b_var_o,
                                b_type_o.as_deref(),
                                &refs,
                                e,
                                s,
                            )?))
                        }
                    }),
                )?
                .expr);
        }

        if item.child_rule("TypedExpr").is_none() && item.child_rule("LetAt").is_none() {
            if item.has_token("do!")
                && let Some(ba) = item.child_rule("BlockAt")
            {
                let rhs = self.lower_block_at(ba, env, scope)?.expr;
                let u = self.fresh.fresh("__unit");
                let cont = self.lower_ce_items(b_var, b_type, rest, env, scope)?;
                let clo = self.lift_closure(vec![u], cont, scope);
                return Ok(self.call_ce_member(b_var, b_type, "Bind", vec![rhs, clo]));
            }
            if item.has_token("do")
                && let Some(ba) = item.child_rule("BlockAt")
            {
                let head = self.lower_block_at(ba, env, scope)?.expr;
                let tail = self.lower_ce_items(b_var, b_type, rest, env, scope)?;
                let tmp = self.fresh.fresh("_cedo");
                return Ok(let_in(tmp, head, tail));
            }
            if item.has_token("return") {
                let first = self.call_ce_member(b_var, b_type, "Return", vec![unit()]);
                return self.ce_wrap_rest(b_var, b_type, first, rest, env, scope);
            }
        }

        if let Some(yk) = item.child_rule("YieldKw")
            && let Some(te) = item.child_rule("TypedExpr")
        {
            let val = self.lower_typed_expr(te, env, scope)?.expr;
            let kw = yk.collect_text();
            let member = match kw.trim() {
                "return" => "Return",
                "return!" => "ReturnFrom",
                "yield" => "Yield",
                "yield!" => "YieldFrom",
                _ => "Return",
            };
            let first = self.call_ce_member(b_var, b_type, member, vec![val]);
            return self.ce_wrap_rest(b_var, b_type, first, rest, env, scope);
        }

        if let Some(te) = item.child_rule("TypedExpr") {
            if let Some(ie) = te.find_first("IfExpr")
                && ie.span == te.span
            {
                let bas = ie.child_rules("BlockAt");
                let cond = self.lower_block_at(bas[0], env, scope)?.expr;
                let then_items = bas[1].child_rules("SeqItem");
                let then_e = self.lower_ce_items(b_var, b_type, &then_items, env, scope)?;
                let mut else_e = if let Some(eb) = ie.child_rule("ElseBranch")
                    && let Some(eba) = eb.child_rule("BlockAt")
                {
                    let eitems = eba.child_rules("SeqItem");
                    self.lower_ce_items(b_var, b_type, &eitems, env, scope)?
                } else if self.has_builder_member(b_type, "Zero") {
                    self.call_ce_member(b_var, b_type, "Zero", Vec::new())
                } else {
                    unit()
                };
                for el in ie.child_rules("ElifBranch").into_iter().rev() {
                    let ebas = el.child_rules("BlockAt");
                    let ec = self.lower_block_at(ebas[0], env, scope)?.expr;
                    let et_items = ebas[1].child_rules("SeqItem");
                    let et = self.lower_ce_items(b_var, b_type, &et_items, env, scope)?;
                    else_e = if_else(ec, et, else_e);
                }
                let first = if_else(cond, then_e, else_e);
                return self.ce_wrap_rest(b_var, b_type, first, rest, env, scope);
            }
            if let Some(fe) = te.find_first("ForExpr")
                && fe.span == te.span
                && fe.child_rules("TypedExpr").is_empty()
                && let Some(seq_ba) = fe.child_rule("BlockAt")
                && let Some(fb) = fe.child_rule("ForBody")
                && let Some(body_ba) = fb.child_rule("BlockAt")
            {
                let seq_e = self.lower_block_at(seq_ba, env, scope)?.expr;
                let pat = fe
                    .child_rule("Pattern")
                    .map(|p| self.lower_pattern(p))
                    .transpose()?
                    .unwrap_or(Pat::Wild);
                let body_items = body_ba.child_rules("SeqItem");
                let (pv, body_e) = match pat {
                    Pat::Var(raw) => {
                        let pv = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                        let mut env2 = env.clone();
                        env2.insert(raw, Binding::val(pv.clone(), false, false, false));
                        let mut scope2 = scope.clone();
                        scope2.insert(pv.clone());
                        (
                            pv,
                            self.lower_ce_items(b_var, b_type, &body_items, &env2, &scope2)?,
                        )
                    }
                    Pat::Wild => {
                        let pv = self.fresh.fresh("_ceit");
                        let mut scope2 = scope.clone();
                        scope2.insert(pv.clone());
                        (
                            pv,
                            self.lower_ce_items(b_var, b_type, &body_items, env, &scope2)?,
                        )
                    }
                    _ => {
                        let node = fe.child_rule("Pattern").unwrap_or(fe);
                        return Err(unsupported_pattern(node));
                    }
                };
                let clo = self.lift_closure(vec![pv], body_e, scope);
                let first = self.call_ce_member(b_var, b_type, "For", vec![seq_e, clo]);
                return self.ce_wrap_rest(b_var, b_type, first, rest, env, scope);
            }

            let head = self.lower_typed_expr(te, env, scope)?.expr;
            if rest.is_empty() {
                return Ok(head);
            }
            let tmp = self.fresh.fresh("_ceseq");
            let tail = self.lower_ce_items(b_var, b_type, rest, env, scope)?;
            return Ok(let_in(tmp, head, tail));
        }

        self.lower_ce_items(b_var, b_type, rest, env, scope)
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_ce_bang_bindings(
        &mut self,
        b_var: &str,
        b_type: Option<&str>,
        bindings: &[&CstNode],
        rest: &[&CstNode],
        in_block: Option<&CstNode>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let Some((&b, rest_bs)) = bindings.split_first() else {
            return match in_block {
                Some(ib) => {
                    let inner = ib.child_rules("SeqItem");
                    self.lower_ce_items(b_var, b_type, &inner, env, scope)
                }
                None => self.lower_ce_items(b_var, b_type, rest, env, scope),
            };
        };
        let rhs = if let Some(blk) = b.child_rule("Block") {
            self.lower_block(blk, env, scope)?.expr
        } else {
            unit()
        };
        let pat = b
            .child_rule("HeadPattern")
            .and_then(|hp| hp.child_rule("Pattern"))
            .map(|p| self.lower_pattern(p))
            .transpose()?
            .unwrap_or(Pat::Wild);

        let clo = match pat {
            Pat::Var(raw) => {
                let pv = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                let mut env2 = env.clone();
                env2.insert(raw, Binding::val(pv.clone(), false, false, false));
                let mut scope2 = scope.clone();
                scope2.insert(pv.clone());
                let cont = self.lower_ce_bang_bindings(
                    b_var, b_type, rest_bs, rest, in_block, &env2, &scope2,
                )?;
                self.lift_closure(vec![pv], cont, scope)
            }
            Pat::Wild => {
                let pv = self.fresh.fresh("_");
                let mut scope2 = scope.clone();
                scope2.insert(pv.clone());
                let cont = self
                    .lower_ce_bang_bindings(b_var, b_type, rest_bs, rest, in_block, env, &scope2)?;
                self.lift_closure(vec![pv], cont, scope)
            }
            other => {
                let pv = self.fresh.fresh("_cep");
                let mut scope2 = scope.clone();
                scope2.insert(pv.clone());
                let base = LowerCtx {
                    entry_target: None,
                    ..self.clone()
                };
                let b_var_o = b_var.to_owned();
                let b_type_o = b_type.map(str::to_owned);
                let rest_bs_o: Vec<CstNode> = rest_bs.iter().map(|&n| n.clone()).collect();
                let rest_o: Vec<CstNode> = rest.iter().map(|&n| n.clone()).collect();
                let in_o = in_block.cloned();
                let env_o = env.clone();
                let s2_o = scope2.clone();
                let arm: PatArm<'_> = (
                    other,
                    None,
                    Box::new(move |p_env, p_scope, fr| {
                        let mut sub = LowerCtx {
                            fresh: fr.clone(),
                            ..base
                        };
                        let mut env2 = env_o.clone();
                        for (k, v) in p_env {
                            env2.insert(k.clone(), Binding::val(v.clone(), false, false, false));
                        }
                        let mut scope3 = s2_o.clone();
                        scope3.extend(p_scope.iter().cloned());
                        let rbs: Vec<&CstNode> = rest_bs_o.iter().collect();
                        let rs: Vec<&CstNode> = rest_o.iter().collect();
                        let res = sub.lower_ce_bang_bindings(
                            &b_var_o,
                            b_type_o.as_deref(),
                            &rbs,
                            &rs,
                            in_o.as_ref(),
                            &env2,
                            &scope3,
                        );
                        *fr = sub.fresh.clone();
                        match res {
                            Ok(e) => e,
                            Err(e) => {
                                sub.record_error(e);
                                unit()
                            }
                        }
                    }),
                );
                let body = self.match_value(&pv, vec![arm], incomplete_match(), &scope2)?;
                self.lift_closure(vec![pv], body, scope)
            }
        };
        Ok(self.call_ce_member(b_var, b_type, "Bind", vec![rhs, clo]))
    }

    /// A call `path args`: a local function or closure, then a name resolved against the
    /// modules (ADR 0052), then a builtin; anything else is an `unresolved name` error at
    /// `node`.
    fn lower_fsharp_call(
        &mut self,
        node: &CstNode,
        path: &[String],
        args: Vec<TypedExpr>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let [raw] = path {
            if let Some(Binding::LocalFn {
                sym,
                caps,
                ret_float,
                arity,
            }) = env.get(raw)
            {
                let sym = sym.clone();
                let caps = caps.clone();
                let ret_float = *ret_float;
                let arity = *arity;
                if args.len() < arity {
                    let rem = arity - args.len();
                    return Ok(self.partial_apply(&sym, &caps, args, rem));
                }
                let mut call_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
                call_args.extend(args.into_iter().map(|a| a.expr));
                return Ok(TypedExpr {
                    expr: app(sym, call_args),
                    is_float: ret_float,
                    is_array: false,
                    is_string: false,
                    type_name: None,
                    ty: None,
                });
            }
            if let Some(b @ (Binding::Val { .. } | Binding::MutCell { .. })) = env.get(raw) {
                let callee = self.eval_binding(b);
                return Ok(TypedExpr::scalar(mimoid_lang_common::ir::call_closure(
                    callee.expr,
                    args.into_iter().map(|a| a.expr).collect(),
                )));
            }
            if !self.is_stdlib_unit
                && self.lookup_own(raw).is_none()
                && is_builtin_call(path, args.len())
            {
                return self
                    .lower_builtin_call(path, args)
                    .map_err(|why| error_at(node, &why));
            }
        }
        if path.len() >= 2
            && let Some(b) = env.get(&path[0])
        {
            let mut recv = self.eval_binding(b);
            for member in &path[1..] {
                recv = self.resolve_dot_member(node, recv, member, scope)?;
            }
            return Ok(TypedExpr::scalar(mimoid_lang_common::ir::call_closure(
                recv.expr,
                args.into_iter().map(|a| a.expr).collect(),
            )));
        }
        if !self.is_stdlib_unit
            && matches!(path, [m, f] if m == "Printf" && (f == "sprintf" || f == "printfn"))
        {
            let short = if path[1] == "printfn" {
                "printfn"
            } else {
                "sprintf"
            };
            return self
                .lower_builtin_call(&[short.to_owned()], args)
                .map_err(|why| error_at(node, &why));
        }
        if let [name] = path
            && let [l, r] = args.as_slice()
            && self.lookup_own(name).is_none()
            && let Some(e) = self.choose_order(name, l, r)
        {
            return Ok(e);
        }
        if let Some(r) = self.resolve_name(path) {
            if !self.is_stdlib_unit
                && let Resolved::Func { ref sym, .. } = r
                && args.first().is_some_and(|a| a.is_string)
                && let Some(str_fn) = map_set_str_variant(sym)
                && let Some(r_str) = self.resolve_name(&str_fn)
            {
                return Ok(self.apply_resolved(r_str, args));
            }
            return Ok(self.apply_resolved(r, args));
        }
        if let Some((sym, tag, arity)) = builtin_ctor(path) {
            return Ok(self.apply_resolved(Resolved::Ctor { sym, tag, arity }, args));
        }
        if self.is_stdlib_unit
            && let [prim_name] = path
            && let Some(te) = self.lower_mimoid_primitive(prim_name, &args)
        {
            return Ok(te);
        }
        if is_builtin_call(path, args.len()) {
            return self
                .lower_builtin_call(path, args)
                .map_err(|why| error_at(node, &why));
        }
        Err(unresolved_at(node, &path.join(".")))
    }

    /// Apply a resolved constructor or function to `args`.
    fn apply_resolved(&mut self, r: Resolved, args: Vec<TypedExpr>) -> TypedExpr {
        match r {
            Resolved::Ctor { sym, tag, arity } => {
                let mut fields: Vec<FrontendExpr> = args.into_iter().map(|a| a.expr).collect();
                if fields.len() == 1
                    && arity > 1
                    && let FrontendExpr::MakeCon {
                        fields: tuple_fields,
                        ..
                    } = &fields[0]
                    && tuple_fields.len() == arity
                {
                    fields = tuple_fields.clone();
                }
                TypedExpr::scalar(make_con(tag, sym, fields))
            }
            Resolved::Func {
                sym,
                arity,
                ret_float,
            } => {
                if args.len() < arity {
                    let rem = arity - args.len();
                    return self.partial_apply(&sym, &[], args, rem);
                }
                TypedExpr {
                    is_array: is_fsharp_core_array_ret(&sym),
                    is_string: is_fsharp_core_string_ret(&sym),
                    type_name: self.lookup_ret_type(&sym),
                    ty: None,
                    expr: app(sym, args.into_iter().map(|a| a.expr).collect()),
                    is_float: ret_float,
                }
            }
        }
    }

    /// The builtin functions and constructors that `is_builtin_call` accepts.
    /// `Array.zeroCreate n`: a negative count raises `ArgumentException`, whose value is the
    /// message, like that of `invalidArg` (ADR 0258).
    fn lower_zero_create(&mut self, count: FrontendExpr) -> FrontendExpr {
        if matches!(count, FrontendExpr::IntLit(n) if n >= 0) {
            return prim(PrimOp::ArrayNew, vec![count, int(0)]);
        }
        let n = self.fresh.fresh("_count");
        let append = |x, y| prim(PrimOp::Append, vec![x, y]);
        let shown = prim(PrimOp::IntToStr, vec![var(&n)]);
        let head = append(str_lit("The input must be non-negative.\ncount = "), shown);
        let message = append(head, str_lit(" (Parameter 'count')"));
        let body = if_else(
            prim(PrimOp::Lt, vec![var(&n), int(0)]),
            throw_expr(message),
            prim(PrimOp::ArrayNew, vec![var(&n), int(0)]),
        );
        let_in(n, count, body)
    }

    fn lower_builtin_call(
        &mut self,
        path: &[String],
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let joined = path.join(".");
        if joined == "printfn" {
            let msg = self.format_args(&args)?;
            return Ok(TypedExpr::scalar(rt_println(msg, &mut self.fresh)));
        }
        if joined == "sprintf" {
            return Ok(TypedExpr::string(self.format_args(&args)?));
        }
        if joined == "string" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            return Ok(TypedExpr::string(self.string_of(a)?));
        }
        if joined == "Array.zeroCreate" {
            let n = args
                .into_iter()
                .next()
                .map(|a| a.expr)
                .unwrap_or_else(|| int(0));
            return Ok(TypedExpr::array(self.lower_zero_create(n)));
        }
        if joined == "Array.length" && args.len() == 1 {
            return Ok(TypedExpr::scalar(prim(
                PrimOp::ArrayLen,
                vec![args.into_iter().next().unwrap().expr],
            )));
        }
        if joined == "int" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            return Ok(TypedExpr::scalar(if a.is_float {
                prim(PrimOp::FloatToInt, vec![a.expr])
            } else if a.is_string {
                self.parse_int(a.expr)
            } else {
                a.expr
            }));
        }
        if joined == "float" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            return Ok(TypedExpr::float(if a.is_float {
                a.expr
            } else {
                prim(PrimOp::IntToFloat, vec![a.expr])
            }));
        }
        if (joined == "float32" || joined == "single") && args.len() == 1 {
            return self.single_of(args.into_iter().next().unwrap());
        }
        if joined == "abs" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            if a.is_float {
                return Ok(TypedExpr::float(prim(PrimOp::FAbs, vec![a.expr])));
            }
            let av = self.fresh.fresh("_abs");
            return Ok(TypedExpr::scalar(let_in(
                &av,
                a.expr,
                if_else(
                    prim(PrimOp::Lt, vec![var(&av), int(0)]),
                    prim(PrimOp::Neg, vec![var(&av)]),
                    var(&av),
                ),
            )));
        }
        if joined == "round" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            if !a.is_float
                && let Some(ty) = &a.ty
            {
                return Err(operators::unsupported("round", ty));
            }
            let x = a.expr;
            return Ok(self.round(x));
        }
        if joined == "fst" && args.len() == 1 {
            return Ok(self.extract_tuple_elem(args.into_iter().next().unwrap().expr, 0));
        }
        if joined == "snd" && args.len() == 1 {
            return Ok(self.extract_tuple_elem(args.into_iter().next().unwrap().expr, 1));
        }
        if joined == "failwith" || joined == "raise" {
            let a = args
                .into_iter()
                .next()
                .map(|x| x.expr)
                .unwrap_or_else(|| int(1));
            return Ok(TypedExpr::scalar(throw_expr(a)));
        }
        if joined == "Some" && args.len() == 1 {
            return Ok(TypedExpr::scalar(make_con(
                TAG_SOME,
                "Some",
                args.into_iter().map(|a| a.expr).collect(),
            )));
        }
        Err(format!("unsupported call of `{joined}`"))
    }

    fn extract_tuple_elem(&mut self, tup: FrontendExpr, idx: usize) -> TypedExpr {
        let mut alts = Vec::new();
        for (arity, tag, cname) in [
            (2, TAG_TUPLE2, "_Tuple2"),
            (3, TAG_TUPLE3, "_Tuple3"),
            (4, TAG_TUPLE4, "_Tuple4"),
        ] {
            if idx < arity {
                let binds: Vec<String> = (0..arity).map(|_| self.fresh.fresh("_tp")).collect();
                let body = var(&binds[idx]);
                alts.push(FrontendAlt {
                    tag,
                    ctor_name: cname.to_owned(),
                    bindings: binds,
                    body,
                });
            }
        }
        TypedExpr::scalar(case_expr(tup, alts, None))
    }

    fn lower_arg_expr_untyped(
        &mut self,
        an: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let atomic = an.child_rule("Atomic").ok_or("ArgExpr missing Atomic")?;
        let Some(op_n) = an.child_rule("AdjacentPrefixOp") else {
            return self.lower_atomic(atomic, env, scope);
        };
        if let Some(constant) = Self::negative_constant(op_n, atomic) {
            return constant;
        }
        let operand = self.lower_atomic(atomic, env, scope)?;
        self.prefix_operator(op_n, operand, env, scope)
    }

    fn lower_app_head(
        &mut self,
        ah: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(at) = ah.child_rule("Atomic") {
            return self.lower_atomic(at, env, scope);
        }
        if ah.has_token("downcast") {
            return Err(error_at(ah, "unsupported cast `downcast`"));
        }
        if ah.has_token("upcast")
            && let Some(e) = ah.child_rule("AppExpr")
        {
            return self.lower_app_expr(e, env, scope);
        }
        // `new`, `lazy` and `assert`
        Err(unsupported_expression(ah))
    }

    fn lower_atomic(
        &mut self,
        at: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let ac = at.child_rule("AtomCore").ok_or("Atomic missing AtomCore")?;
        let pfs = at.child_rules("PostFix");
        if pfs.is_empty() {
            return self.lower_atom_core(ac, env, scope);
        }

        // The place of the expression that ends with a postfix.
        let place_to = |pf: &CstNode| (place_of(at).0, place_of(pf).1);

        // A static qualified path like `FsLib.runContainersState`, `Util.Color.R` or
        // `RBTree.Node(...)`: the base identifier is not a local and the leading postfixes are
        // `.Name` (or type arguments). Resolved against the modules (ADR 0052).
        if let Some(base_tok) = atomic_base_ident(ac)
            && env.get(&base_tok).is_none()
        {
            let n_static = pfs
                .iter()
                .take_while(|pf| pf.has_token(".") || pf.child_rule("TypeArgsAdj").is_some())
                .count();
            let mut parts = vec![base_tok];
            parts.extend(
                pfs[..n_static]
                    .iter()
                    .filter_map(|pf| pf.child_rule("DotTarget"))
                    .map(dot_target_name),
            );
            let rest = &pfs[n_static..];
            // `Node(B, l, k, v, r)` / `Util.T(1, 2)`: a call whose argument is parenthesized.
            if let Some(paren) = rest.first()
                && paren.has_token("(")
            {
                let arg_t = if let Some(pb) = paren.child_rule("ParenBody")
                    && let Some(ba) = pb.child_rule("BlockAt")
                {
                    vec![self.lower_block_at(ba, env, scope)?]
                } else if let Some(Resolved::Func { arity: 1, .. }) = self.resolve_name(&parts) {
                    vec![TypedExpr::scalar(unit())]
                } else {
                    Vec::new()
                };
                let res = self.lower_fsharp_call(ac, &parts, arg_t, env, scope)?;
                let mut res = self.typed(place_to(paren), res);
                for pf in &rest[1..] {
                    let e = self.apply_postfix(res, pf, env, scope)?;
                    res = self.typed(place_to(pf), e);
                }
                return Ok(res);
            }
            if rest.is_empty() && parts.len() >= 2 {
                let place = place_of(at);
                if let Some(e) = self.lookup_literal(&parts).and_then(literal_to_typed_expr) {
                    return Ok(self.typed(place, e));
                }
                if let Some(r) = self.resolve_name(&parts) {
                    let e = self.resolved_value(r);
                    return Ok(self.typed(place, e));
                }
                if let Some((sym, tag, arity)) = builtin_ctor(&parts) {
                    let e = self.resolved_value(Resolved::Ctor { sym, tag, arity });
                    return Ok(self.typed(place, e));
                }
                // `xs.Length` on a module-level value: lowered as a postfix below.
                if self.resolve_name(&parts[..1]).is_none() && builtin_ctor(&parts[..1]).is_none() {
                    return Err(unresolved_at(ac, &parts.join(".")));
                }
            }
        }

        let mut cur = self.lower_atom_core(ac, env, scope)?;
        for pf in pfs {
            let e = self.apply_postfix(cur, pf, env, scope)?;
            cur = self.typed(place_to(pf), e);
        }
        Ok(cur)
    }

    fn apply_postfix(
        &mut self,
        recv: TypedExpr,
        pf: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if pf.child_rule("TypeArgsAdj").is_some() {
            return Ok(recv);
        }
        if pf.child_rule("IndexArgs").is_some() {
            let index = single_index(pf).ok_or_else(|| unsupported_expression(pf))?;
            let op = if recv.is_array {
                PrimOp::ArrayGet
            } else if recv.is_string {
                PrimOp::StrByteAt
            } else {
                let why = "unsupported index of a value that is not an array or a string";
                return Err(error_at(pf, why));
            };
            let index = self.lower_range_expr(index, env, scope)?;
            return Ok(TypedExpr::scalar(prim(op, vec![recv.expr, index.expr])));
        }
        if let Some(dt) = pf.child_rule("DotTarget") {
            let prop = dot_target_name(dt);
            return self.resolve_dot_member(dt, recv, &prop, scope);
        }
        if pf.has_token("(") {
            let arg = if let Some(pb) = pf.child_rule("ParenBody")
                && let Some(ba) = pb.child_rule("BlockAt")
            {
                vec![self.lower_block_at(ba, env, scope)?.expr]
            } else {
                vec![unit()]
            };
            return Ok(TypedExpr::scalar(mimoid_lang_common::ir::call_closure(
                recv.expr, arg,
            )));
        }
        Err(unresolved_at(pf, pf.collect_text().trim()))
    }

    /// The constructor, the tag, the number of fields and the index of the field for each record
    /// type with a field `name`: those of this file, then the public ones of the other modules.
    fn records_with_field(&self, name: &str) -> Vec<(String, u32, usize, usize)> {
        let mut found = self.field_accessors.get(name).cloned().unwrap_or_default();
        for (_, n) in self.env.fields_named(name) {
            if let NameKind::Field {
                tag, arity, index, ..
            } = n.kind
                && found.iter().all(|(ctor, ..)| *ctor != n.symbol)
            {
                let ctor = n.symbol.clone();
                self.ctors
                    .borrow_mut()
                    .register_fixed(ctor.clone(), tag, arity);
                found.push((ctor, tag, arity, index));
            }
        }
        found
    }

    /// The record type with exactly `fields` that an expression `{ Name = ... }` makes when this
    /// file does not define it, and its module: that of the enclosing modules, then of the opened modules, latest
    /// first. `qual` is the module, the type or both that qualify a field.
    pub(crate) fn foreign_record(
        &self,
        qual: &[String],
        fields: &BTreeSet<&String>,
    ) -> Option<(ModulePath, RecordDef)> {
        let in_scope = |type_name: Option<&String>| {
            let enclosing = self
                .module_path
                .ancestors()
                .chain(std::iter::once(ModulePath::default()));
            enclosing
                .flat_map(|m| {
                    let opened = self.auto_opened(&m);
                    std::iter::once((m, true)).chain(opened.into_iter().map(|a| (a, false)))
                })
                .chain(self.opens.iter().rev().map(|m| (m.clone(), false)))
                .find_map(|(m, enclosing)| self.record_of(&m, enclosing, type_name, fields))
        };
        let in_module = |path: &[String], type_name: Option<&String>| {
            self.record_of(
                &self.resolve_module_ref(path, false)?,
                false,
                type_name,
                fields,
            )
        };
        let (module, record) = match qual {
            [] => in_scope(None),
            [name] => in_module(qual, None).or_else(|| in_scope(Some(name))),
            [module @ .., name] => in_module(qual, None).or_else(|| in_module(module, Some(name))),
        }?;
        self.ctors.borrow_mut().register_fixed(
            record.ctor.clone(),
            record.tag,
            record.fields.len(),
        );
        Some((module, record))
    }

    /// The last record type of `module` with exactly `fields`, and with the name `type_name` when
    /// it is given. The private types count only when `private` is set.
    fn record_of(
        &self,
        module: &ModulePath,
        private: bool,
        type_name: Option<&String>,
        fields: &BTreeSet<&String>,
    ) -> Option<(ModulePath, RecordDef)> {
        let entry = self.env.modules.get(module)?;
        // The records by their constructors: the declaration, the tag and the fields by index
        let mut records: BTreeMap<&str, (usize, u32, BTreeMap<usize, String>)> = BTreeMap::new();
        for n in &entry.names {
            if let NameKind::Field {
                tag,
                arity,
                index,
                decl,
                ..
            } = n.kind
                && arity == fields.len()
                && (private || n.public)
                && fields.contains(&n.name)
            {
                let (_, _, names) = records
                    .entry(&n.symbol)
                    .or_insert_with(|| (decl, tag, BTreeMap::new()));
                names.insert(index, n.name.clone());
            }
        }
        let name_of = |ctor: &str| {
            let mut types = entry.type_infos.iter();
            types
                .find(|(_, t)| t.ctor_sym.as_deref() == Some(ctor))
                .map(|(name, _)| name)
        };
        let (ctor, name, (_, tag, names)) = records
            .into_iter()
            .filter(|(_, (_, _, names))| names.len() == fields.len())
            .filter_map(|(ctor, record)| Some((ctor, name_of(ctor)?, record)))
            .filter(|(_, name, _)| type_name.is_none_or(|t| t == *name))
            .max_by_key(|(_, _, (decl, ..))| *decl)?;
        let record = RecordDef {
            name: name.clone(),
            ctor: ctor.to_owned(),
            tag,
            fields: names.into_values().collect(),
            private: false,
        };
        Some((module.clone(), record))
    }

    fn resolve_dot_member(
        &mut self,
        node: &CstNode,
        recv: TypedExpr,
        prop: &str,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(ref tname) = recv.type_name
            && let Some(ti) = self.lookup_type_info(tname)
        {
            if let Some(slot_idx) = ti.vtable_slots.iter().position(|s| s == prop)
                && let (Some(vsym), Some(vtag)) = (&ti.vtable_sym, ti.vtable_tag)
            {
                self.ctors
                    .borrow_mut()
                    .register_fixed(vsym.clone(), vtag, ti.vtable_slots.len());
                let binds: Vec<String> = (0..ti.vtable_slots.len())
                    .map(|_| self.fresh.fresh("_vt"))
                    .collect();
                let slot_v = binds[slot_idx].clone();
                return Ok(TypedExpr::scalar(case_expr(
                    recv.expr,
                    vec![FrontendAlt {
                        tag: vtag,
                        ctor_name: vsym.clone(),
                        bindings: binds,
                        body: var(slot_v),
                    }],
                    None,
                )));
            }
            if let Some((fn_sym, extra_arity, is_prop, is_static)) = ti.methods.get(prop)
                && !*is_static
            {
                let ret_ty = self.lookup_ret_type(fn_sym);
                if *is_prop {
                    return Ok(
                        TypedExpr::scalar(app(fn_sym, vec![recv.expr])).with_type_name(ret_ty)
                    );
                }
                let rv = self.fresh.fresh("_this_v");
                let mut pvars = Vec::with_capacity((*extra_arity).max(1));
                for _ in 0..(*extra_arity).max(1) {
                    pvars.push(self.fresh.fresh("_mp"));
                }
                let mut call_args = vec![var(&rv)];
                call_args.extend(pvars.iter().map(var));
                let mut cap_scope = scope.clone();
                cap_scope.insert(rv.clone());
                let clo = self.lift_closure(pvars, app(fn_sym, call_args), &cap_scope);
                return Ok(TypedExpr::scalar(let_in(rv, recv.expr, clo)));
            }
        }
        if prop == "Length" {
            let is_list = |ty: &Ty| argument_of(ty, LIST).is_some();
            let op = if recv.is_array {
                Some(PrimOp::ArrayLen)
            } else if recv.is_string {
                Some(PrimOp::StrLen)
            } else {
                None
            };
            if let Some(op) = op {
                return Ok(TypedExpr::scalar(prim(op, vec![recv.expr])));
            }
            if recv.ty.as_ref().is_some_and(is_list) {
                return self.call_library(node, ["__CoreList", "length"], vec![recv]);
            }
            if recv.ty.is_none() && recv.type_name.is_none() {
                return Err(error_at(node, "cannot determine the type for `Length`"));
            }
        }
        let cands = self.records_with_field(prop);
        if !cands.is_empty() {
            let mut alts = Vec::with_capacity(cands.len());
            for (cname, tag, arity, idx) in &cands {
                let binds: Vec<String> = (0..*arity).map(|_| self.fresh.fresh("_rf")).collect();
                let body = var(&binds[*idx]);
                alts.push(FrontendAlt {
                    tag: *tag,
                    ctor_name: cname.clone(),
                    bindings: binds,
                    body,
                });
            }
            return Ok(TypedExpr::scalar(case_expr(recv.expr, alts, None)));
        }
        Err(unresolved_at(node, prop))
    }

    fn lower_atom_core_untyped(
        &mut self,
        ac: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(op) = ac.child_rule("OpName") {
            return self.operator_value(ac, op.collect_text().trim(), env);
        }
        if ac.has_token("(*)") {
            return self.operator_value(ac, "*", env);
        }
        if (ac.has_token("[|") || ac.has_token("["))
            && let Some(ba) = ac.child_rule("BlockAt")
            && !self.has_only_elements(ba)
        {
            return Err(unsupported_expression(ac));
        }
        if ac.has_token("[|") {
            let mut elems = Vec::new();
            if let Some(ba) = ac.child_rule("BlockAt") {
                for item in ba.child_rules("SeqItem") {
                    elems.push(self.lower_seq_items(&[item], env, scope)?.expr);
                }
            }
            let n = elems.len();
            if n == 0 {
                return Ok(TypedExpr::array(prim(
                    PrimOp::ArrayNew,
                    vec![int(0), int(0)],
                )));
            }
            let arr_v = self.fresh.fresh("_arr");
            let mut body = var(&arr_v);
            for (idx, elem) in elems.into_iter().enumerate().rev() {
                let sv = self.fresh.fresh("_aset");
                let set_e = prim(PrimOp::ArraySet, vec![var(&arr_v), int(idx as i64), elem]);
                body = let_in(sv, set_e, body);
            }
            return Ok(TypedExpr::array(let_in(
                arr_v,
                prim(PrimOp::ArrayNew, vec![int(n as i64), int(0)]),
                body,
            )));
        }
        if ac.has_token("[") || ac.collect_text().trim() == "[]" {
            let mut elems = Vec::new();
            if let Some(ba) = ac.child_rule("BlockAt") {
                for item in ba.child_rules("SeqItem") {
                    elems.push(self.lower_seq_items(&[item], env, scope)?.expr);
                }
            }
            let mut list_e = make_con(TAG_NIL, "Nil", Vec::new());
            for elem in elems.into_iter().rev() {
                list_e = make_con(TAG_CONS, "_Cons", vec![elem, list_e]);
            }
            return Ok(TypedExpr::scalar(list_e));
        }
        let inside = match ac.child_rule("ParenBody") {
            Some(pb) => pb.child_rule("BlockAt"),
            None if ac.has_token("begin") => ac.child_rule("BlockAt"),
            None => None,
        };
        if let Some(ba) = inside {
            return self.lower_block_at(ba, env, scope);
        }
        if matches!(ac.collect_text().trim(), "()" | "beginend") {
            return Ok(TypedExpr::scalar(unit()));
        }
        if let Some(bb) = ac.child_rule("BraceBody") {
            if let Some(oe) = bb.child_rule("ObjectExpr") {
                return self.lower_object_expr(oe, env, scope);
            }
            if bb.has_token("with") || bb.has_token("inherit") {
                return Err(unsupported_expression(ac));
            }
            if let Some(rfs) = bb.child_rule("RecordExprFieldsAt") {
                let mut field_vals = BTreeMap::new();
                // `M`, `T` or `M.T` of a field that is written `M.T.Name`
                let mut qual: Vec<String> = Vec::new();
                for rf in rfs.child_rules("RecordExprField") {
                    if let Some(li) = rf.child_rule("LongIdent")
                        && let Some(va) = rf.child_rule("ValueAt")
                    {
                        let mut path = li.collect_text();
                        path.retain(|c| !c.is_whitespace());
                        if let Some((qualifier, name)) = path.rsplit_once('.') {
                            qual = qualifier.split('.').map(ToOwned::to_owned).collect();
                            path = name.to_owned();
                        }
                        let items = va.child_rules("SeqItem");
                        let val = self.lower_seq_items(&items, env, scope)?;
                        field_vals.insert(path, val.expr);
                    } else {
                        return Err(unsupported_expression(rf));
                    }
                }
                let own = self.records.iter().find(|r| {
                    r.fields.len() == field_vals.len()
                        && r.fields.iter().all(|f| field_vals.contains_key(f))
                        && qual.last().is_none_or(|q| *q == r.name)
                });
                let record = own.cloned().or_else(|| {
                    let fields = field_vals.keys().collect();
                    self.foreign_record(&qual, &fields).map(|(_, r)| r)
                });
                if let Some(rec) = record {
                    let args: Vec<FrontendExpr> = rec
                        .fields
                        .iter()
                        .map(|f| field_vals.remove(f).unwrap_or_else(unit))
                        .collect();
                    return Ok(TypedExpr::scalar(make_con(rec.tag, rec.ctor, args))
                        .with_type_name(Some(rec.name)));
                }
            }
            return Err(unsupported_expression(ac));
        }
        if let Some(c) = ac.child_rule("Const") {
            return lower_const(c);
        }
        if let Some(ka) = ac.child_rule("KeywordAtom") {
            let txt = ka.collect_text();
            return Ok(match txt.trim() {
                "true" => TypedExpr::scalar(bool_lit(true)),
                "false" => TypedExpr::scalar(bool_lit(false)),
                "null" => TypedExpr::scalar(int(0)),
                // `base`, `global` and `_`
                _ => return Err(unsupported_expression(ac)),
            });
        }
        if let Some(id) = &atomic_base_ident(ac) {
            if let Some(b) = env.get(id) {
                return Ok(self.eval_binding(b));
            }
            if let Some(e) = self
                .lookup_literal(std::slice::from_ref(id))
                .and_then(literal_to_typed_expr)
            {
                return Ok(e);
            }
            if self.lookup_own(id).is_none()
                && let Some(ty) = self.type_at(ac)
                && let Some(f) = self
                    .function_value(id, &ty)
                    .map_err(|why| error_at(ac, &why))?
            {
                return Ok(f);
            }
            // ADR 0052, ADR 0079: this module, opened modules, then builtin constructors.
            if let Some(r) = self.resolve_name(std::slice::from_ref(id)) {
                return Ok(self.resolved_value(r));
            }
            if let Some((sym, tag, arity)) = builtin_ctor(std::slice::from_ref(id)) {
                return Ok(self.resolved_value(Resolved::Ctor { sym, tag, arity }));
            }
            return Err(unresolved_at(ac, id));
        }
        // Quotations, anonymous records, active pattern names and the like
        Err(unsupported_expression(ac))
    }

    /// Whether each item of the list or array between `[` and `]` is one element of it. Items
    /// like `for`, `if` and `a .. b` have any number of elements, and an item of the type `unit`
    /// next to others has none.
    fn has_only_elements(&self, items: &CstNode) -> bool {
        items.child_rules("SeqItem").into_iter().all(|item| {
            let core = core_of(item);
            let is_block = core.kind == "KeywordExpr"
                && !["fun", "function"].iter().any(|word| core.has_token(word));
            is_plain(item)
                && !is_block
                && !(core.kind == "RangeExpr" && core.has_token(".."))
                && self.type_at(item) != Some(Ty::con(UNIT))
        })
    }

    fn lower_object_expr(
        &mut self,
        oe: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let tname = oe
            .child_rule("AppType")
            .map(|at| short_type_name(&at.collect_text()))
            .unwrap_or_default();
        // Only an interface of the inputs has a table of its members, and the table has the
        // members of one interface.
        let Some(TypeMemberInfo {
            vtable_sym: Some(sym),
            vtable_tag: Some(tag),
            vtable_slots: slots,
            ..
        }) = self.lookup_type_info(&tname)
        else {
            return Err(unsupported_expression(oe));
        };
        if oe.child_rule("Atomic").is_some() || oe.child_rule("InterfaceImpl").is_some() {
            return Err(unsupported_expression(oe));
        }
        let mut impl_clos: BTreeMap<String, FrontendExpr> = BTreeMap::new();
        let all_mds: Vec<&CstNode> = oe
            .child_rule("MembersAt")
            .map(|ma| ma.child_rules("MemberDefn"))
            .unwrap_or_default();
        for md in all_mds {
            let mb = md
                .child_rule("MemberCore")
                .and_then(|mc| mc.child_rule("MemberBinding"));
            // A call of a member takes a function from the table, so a property has no lowering.
            let member = mb.and_then(|mb| {
                let parsed = parse_member_binding_head(mb, false)?;
                let is_method = !parsed.is_prop && slots.contains(&parsed.mname);
                is_method.then_some((parsed, mb.child_rule("Block")?))
            });
            let Some((parsed, blk)) = member else {
                return Err(unsupported_expression(md));
            };
            let mut env2 = env.clone();
            let mut scope2 = scope.clone();
            let mut pvars = Vec::new();
            let mut complex_pats = Vec::new();
            if parsed.is_prop {
                let pv = self.fresh.fresh("__unit");
                scope2.insert(pv.clone());
                pvars.push(pv);
            } else {
                for ap in parsed.param_aps {
                    let tr = ap.collect_text();
                    let tr = tr.trim();
                    if tr == "()" {
                        let pv = self.fresh.fresh("__unit");
                        scope2.insert(pv.clone());
                        pvars.push(pv);
                    } else if tr == "_" {
                        let pv = self.fresh.fresh("_");
                        scope2.insert(pv.clone());
                        pvars.push(pv);
                    } else if let Some((pname, is_flt, is_arr, is_str, ty_nm)) =
                        single_typed_param_pattern(ap)
                    {
                        let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
                        env2.insert(
                            pname,
                            Binding::val_typed(pv.clone(), is_flt, is_arr, is_str, ty_nm),
                        );
                        scope2.insert(pv.clone());
                        pvars.push(pv);
                    } else {
                        match self.lower_atomic_pattern(ap)? {
                            Pat::Var(raw) => {
                                let pv = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                                env2.insert(raw, Binding::val(pv.clone(), false, false, false));
                                scope2.insert(pv.clone());
                                pvars.push(pv);
                            }
                            Pat::Wild => {
                                let pv = self.fresh.fresh("_");
                                scope2.insert(pv.clone());
                                pvars.push(pv);
                            }
                            other => {
                                let pv = self.fresh.fresh("_op");
                                scope2.insert(pv.clone());
                                pvars.push(pv.clone());
                                complex_pats.push((pv, other));
                            }
                        }
                    }
                }
            }
            let body_e = if complex_pats.is_empty() {
                self.lower_block(blk, &env2, &scope2)?.expr
            } else if let Some(ba) = blk.child_rule("BlockAt") {
                self.lower_lambda_with_pats(&complex_pats, ba, incomplete_match(), &env2, &scope2)?
            } else {
                return Err(unsupported_expression(blk));
            };
            impl_clos.insert(parsed.mname, self.lift_closure(pvars, body_e, scope));
        }

        let args: Option<Vec<FrontendExpr>> = slots.iter().map(|s| impl_clos.remove(s)).collect();
        // An abstract member without an implementation
        let args = args.ok_or_else(|| unsupported_expression(oe))?;
        self.ctors
            .borrow_mut()
            .register_fixed(sym.clone(), tag, slots.len());
        Ok(TypedExpr::scalar(make_con(tag, sym, args)).with_type_name(Some(tname)))
    }

    fn partial_apply(
        &mut self,
        sym: &str,
        caps: &[String],
        args: Vec<TypedExpr>,
        remaining: usize,
    ) -> TypedExpr {
        if args.is_empty() {
            return TypedExpr::scalar(mimoid_lang_common::ir::closure(
                sym,
                caps.iter().map(var).collect(),
            ));
        }
        let mut arg_vars = Vec::with_capacity(args.len());
        let mut arg_exprs = Vec::with_capacity(args.len());
        for a in args {
            arg_vars.push(self.fresh.fresh("_pa"));
            arg_exprs.push(a.expr);
        }
        let mut extra_params = Vec::with_capacity(remaining);
        for _ in 0..remaining {
            extra_params.push(self.fresh.fresh("_px"));
        }
        let mut call_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
        call_args.extend(arg_vars.iter().map(var));
        call_args.extend(extra_params.iter().map(var));

        let mut env_vars: Vec<String> = caps.to_vec();
        env_vars.extend(arg_vars.iter().cloned());
        let mut full_params = env_vars.clone();
        full_params.extend(extra_params);
        let lam_name = self.fresh.fresh("_pa_fn");
        self.funcs.borrow_mut().push(simple_fn(
            &lam_name,
            false,
            full_params,
            app(sym, call_args),
        ));
        let clo =
            mimoid_lang_common::ir::closure(lam_name, env_vars.into_iter().map(var).collect());
        TypedExpr::scalar(
            arg_vars
                .into_iter()
                .zip(arg_exprs)
                .rev()
                .fold(clo, |acc, (v, e)| let_in(v, e, acc)),
        )
    }

    fn eval_binding(&self, b: &Binding) -> TypedExpr {
        match b {
            Binding::Val {
                var: v,
                is_float,
                is_array,
                is_string,
                type_name,
            } => TypedExpr {
                expr: var(v),
                is_float: *is_float,
                is_array: *is_array,
                is_string: *is_string,
                type_name: type_name.clone(),
                ty: None,
            },
            Binding::MutCell {
                cell,
                is_float,
                is_array,
                is_string,
                type_name,
            } => TypedExpr {
                expr: prim(PrimOp::RefGet, vec![var(cell)]),
                is_float: *is_float,
                is_array: *is_array,
                is_string: *is_string,
                type_name: type_name.clone(),
                ty: None,
            },
            Binding::LocalFn {
                sym,
                caps,
                ret_float,
                arity,
            } => {
                if *arity > 0 {
                    TypedExpr::scalar(mimoid_lang_common::ir::closure(
                        sym,
                        caps.iter().map(var).collect(),
                    ))
                } else {
                    TypedExpr {
                        expr: app(sym, caps.iter().map(var).collect()),
                        is_float: *ret_float,
                        is_array: false,
                        is_string: false,
                        type_name: None,
                        ty: None,
                    }
                }
            }
        }
    }

    /// The clauses of a `match` or `try ... with` over the value in `sv`. The clauses of an
    /// active pattern match the value that its function returns for `sv`; a clause that
    /// fails falls to the clauses after it (ADR 0063). `unmatched` is the result when every
    /// clause fails.
    fn lower_clauses(
        &mut self,
        sv: &str,
        cs: &CstNode,
        unmatched: FrontendExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let ca = cs.child_rule("ClausesAt").unwrap();
        let mut groups: Vec<ClauseGroup> = Vec::new();
        for cl in ca.child_rules("Clause") {
            let (active, pat) = match self.clause_active_case(cl) {
                Some((case, aps)) => {
                    let (fn_sym, args, pat) = self.lower_active_clause(&case, &aps, cl, env)?;
                    (Some((fn_sym, args)), pat)
                }
                None => (None, self.lower_pattern(cl.child_rule("Pattern").unwrap())?),
            };
            // The clauses of one active pattern without arguments share one call.
            match groups.last_mut() {
                Some(g)
                    if match (&g.active, &active) {
                        (None, None) => true,
                        (Some((f, a)), Some((h, b))) => f == h && a.is_empty() && b.is_empty(),
                        _ => false,
                    } =>
                {
                    g.clauses.push((pat, cl));
                }
                _ => groups.push(ClauseGroup {
                    active,
                    clauses: vec![(pat, cl)],
                }),
            }
        }
        let mut rest = unmatched;
        for g in groups.into_iter().rev() {
            let target = match g.active {
                Some(_) => self.fresh.fresh("_ap"),
                None => sv.to_owned(),
            };
            let mut s2 = scope.clone();
            s2.insert(target.clone());
            let arms: Vec<PatArm<'static>> = g
                .clauses
                .into_iter()
                .map(|(pat, cl)| self.clause_arm(pat, cl, env))
                .collect();
            let out = self.match_value(&target, arms, rest, &s2)?;
            rest = match g.active {
                Some((fn_sym, mut args)) => {
                    args.push(var(sv));
                    let_in(target, app(fn_sym, args), out)
                }
                None => out,
            };
        }
        Ok(rest)
    }

    /// The arm of one clause with the pattern `pat`.
    fn clause_arm(
        &self,
        pat: Pat,
        cl: &CstNode,
        env: &BTreeMap<String, Binding>,
    ) -> PatArm<'static> {
        let ba_cloned = cl.child_rule("BlockAt").cloned();
        let guard_te = cl.child_rule("TypedExpr").cloned();
        let oe = env.clone();
        // Arm and guard bodies are lowered in callbacks that cannot return an error; an
        // error is kept in the shared slot and returned after the match (ADR 0052 `I3`).
        let base = LowerCtx {
            entry_target: None,
            ..self.clone()
        };
        let with_pattern_vars = |oe: BTreeMap<String, Binding>,
                                 p_env: &BTreeMap<String, String>| {
            let mut env2 = oe;
            for (k, v) in p_env {
                env2.insert(k.clone(), Binding::val(v.clone(), false, false, false));
            }
            env2
        };

        let guard_cb = guard_te.map(|gte| {
            let base2 = base.clone();
            let oe2 = oe.clone();
            Box::new(
                move |p_env: &BTreeMap<String, String>,
                      p_scope: &BTreeSet<String>,
                      fr: &mut Fresh| {
                    let mut sub = LowerCtx {
                        fresh: fr.clone(),
                        ..base2
                    };
                    let env2 = with_pattern_vars(oe2, p_env);
                    let r = sub.lower_typed_expr(&gte, &env2, p_scope);
                    *fr = sub.fresh.clone();
                    r.map(|t| t.expr).unwrap_or_else(|e| {
                        sub.record_error(e);
                        bool_lit(false)
                    })
                },
            )
                as Box<
                    dyn FnOnce(
                        &BTreeMap<String, String>,
                        &BTreeSet<String>,
                        &mut Fresh,
                    ) -> FrontendExpr,
                >
        });

        (
            pat,
            guard_cb,
            Box::new(move |p_env, p_scope, fr| {
                let mut sub = LowerCtx {
                    fresh: fr.clone(),
                    ..base
                };
                let env2 = with_pattern_vars(oe, p_env);
                let e = ba_cloned
                    .as_ref()
                    .map(|ba| {
                        sub.lower_block_at(ba, &env2, p_scope)
                            .map(|t| t.expr)
                            .unwrap_or_else(|e| {
                                sub.record_error(e);
                                unit()
                            })
                    })
                    .unwrap_or_else(unit);
                *fr = sub.fresh.clone();
                e
            }),
        )
    }

    /// The case and the argument patterns of a clause whose whole pattern is a case of an
    /// active pattern of this module, such as `A`, `A x` or `Div 3 x` (ADR 0063).
    fn clause_active_case<'a>(&self, cl: &'a CstNode) -> Option<(String, Vec<&'a CstNode>)> {
        let pn = cl.child_rule("Pattern")?;
        if pn.child_rule("Pattern").is_some() {
            return None;
        }
        let pc = [
            "PatternOr",
            "PatternAnd",
            "PatternTuple",
            "PatternTyped",
            "PatternCons",
        ]
        .iter()
        .try_fold(pn, |n, k| only_child_rule(n, k))?;
        if pc.child_rule("PatternCons").is_some() {
            return None;
        }
        let pa = pc.child_rule("PatternApp")?;
        let (name, aps) = match pa.child_rule("PatternHead") {
            Some(ph) => (
                ph.collect_text().trim().to_owned(),
                pa.child_rules("AtomicPattern"),
            ),
            None => (
                pa.child_rule("AtomicPattern")?
                    .child_rule("LongIdent")?
                    .collect_text()
                    .trim()
                    .to_owned(),
                Vec::new(),
            ),
        };
        self.active_cases.contains_key(&name).then_some((name, aps))
    }

    /// The function, the arguments before the matched value, and the pattern of a clause
    /// of the active pattern case `case` with the argument patterns `aps` (ADR 0063).
    fn lower_active_clause(
        &mut self,
        case: &str,
        aps: &[&CstNode],
        cl: &CstNode,
        env: &BTreeMap<String, Binding>,
    ) -> Result<(String, Vec<FrontendExpr>, Pat), String> {
        let ac = self.active_cases[case].clone();
        let n_args = ac.params.saturating_sub(1);
        if aps.len() < n_args {
            return Err(unsupported_active_pattern(cl, case));
        }
        let (arg_pats, result_pats) = aps.split_at(n_args);
        let args = arg_pats
            .iter()
            .map(|ap| self.active_pattern_argument(ap, env))
            .collect::<Result<Vec<_>, _>>()?;
        let mut pats = result_pats
            .iter()
            .map(|ap| self.lower_atomic_pattern(ap))
            .collect::<Result<Vec<_>, _>>()?;
        let pat = match ac.ctor {
            Some((ctor, tag, arity)) => {
                if pats.len() == 1
                    && arity > 1
                    && let Pat::Con { args: tup, .. } = &pats[0]
                    && tup.len() == arity
                {
                    pats = tup.clone();
                }
                Pat::Con {
                    ctor,
                    tag,
                    args: pats,
                }
            }
            None if pats.len() <= 1 => Pat::Con {
                ctor: "Some".to_owned(),
                tag: TAG_SOME,
                args: vec![pats.pop().unwrap_or(Pat::Wild)],
            },
            None => return Err(unsupported_active_pattern(cl, case)),
        };
        Ok((ac.fn_sym, args, pat))
    }

    /// An argument of an active pattern given in a clause, such as the `3` of `Div 3 x`:
    /// a constant or a name, passed as a value (ADR 0063).
    fn active_pattern_argument(
        &mut self,
        ap: &CstNode,
        env: &BTreeMap<String, Binding>,
    ) -> Result<FrontendExpr, String> {
        if let Some(sc) = ap.child_rule("SConst") {
            return Ok(lower_sconst(sc)?.expr);
        }
        let Some(li) = ap.child_rule("LongIdent") else {
            return Err(unsupported_active_pattern(ap, ap.collect_text().trim()));
        };
        let txt = li.collect_text().trim().to_owned();
        let path: Vec<String> = txt.split('.').map(|p| p.trim().to_owned()).collect();
        if let [raw] = path.as_slice()
            && let Some(b) = env.get(raw)
        {
            return Ok(self.eval_binding(b).expr);
        }
        let r = self
            .resolve_name(&path)
            .ok_or_else(|| unresolved_at(li, &txt))?;
        Ok(self.resolved_value(r).expr)
    }

    fn lower_pattern(&mut self, pn: &CstNode) -> Result<Pat, String> {
        let p = self.lower_pattern_or(pn.child_rule("PatternOr").unwrap())?;
        if let Some(sub_p) = pn.child_rule("Pattern") {
            return Ok(match self.lower_pattern(sub_p)? {
                Pat::Var(name) => Pat::As(name, Box::new(p)),
                Pat::Wild => p,
                sub => Pat::And(Box::new(p), Box::new(sub)),
            });
        }
        Ok(p)
    }

    fn lower_pattern_or(&mut self, po: &CstNode) -> Result<Pat, String> {
        let ands = po.child_rules("PatternAnd");
        let mut iter = ands.into_iter().map(|a| self.lower_pattern_and(a));
        let first = iter.next().ok_or_else(|| unsupported_pattern(po))??;
        iter.try_fold(first, |acc, n| Ok(Pat::Or(Box::new(acc), Box::new(n?))))
    }

    fn lower_pattern_and(&mut self, pa: &CstNode) -> Result<Pat, String> {
        let tups = pa.child_rules("PatternTuple");
        let mut iter = tups.into_iter().map(|t| self.lower_pattern_tuple(t));
        let first = iter.next().ok_or_else(|| unsupported_pattern(pa))??;
        iter.try_fold(first, |acc, n| Ok(Pat::And(Box::new(acc), Box::new(n?))))
    }

    fn lower_pattern_tuple(&mut self, pt: &CstNode) -> Result<Pat, String> {
        let items = pt.child_rules("PatternTyped");
        if items.len() == 1 {
            return self.lower_pattern_typed(items[0]);
        }
        let mut args = Vec::with_capacity(items.len());
        for it in items {
            args.push(self.lower_pattern_typed(it)?);
        }
        let (tag, cname) = match args.len() {
            2 => (TAG_TUPLE2, "_Tuple2".to_owned()),
            3 => (TAG_TUPLE3, "_Tuple3".to_owned()),
            4 => (TAG_TUPLE4, "_Tuple4".to_owned()),
            k => {
                let nm = format!("_Tuple{k}");
                let t = self.ctors.borrow_mut().get_or_register(&nm, k);
                (t, nm)
            }
        };
        Ok(Pat::Con {
            ctor: cname,
            tag,
            args,
        })
    }

    fn lower_pattern_typed(&mut self, pt: &CstNode) -> Result<Pat, String> {
        self.lower_pattern_cons(pt.child_rule("PatternCons").unwrap())
    }

    fn lower_pattern_cons(&mut self, pc: &CstNode) -> Result<Pat, String> {
        let pa = self.lower_pattern_app(pc.child_rule("PatternApp").unwrap())?;
        if let Some(tail) = pc.child_rule("PatternCons") {
            let t = self.lower_pattern_cons(tail)?;
            return Ok(Pat::Con {
                ctor: "_Cons".to_owned(),
                tag: TAG_CONS,
                args: vec![pa, t],
            });
        }
        Ok(pa)
    }

    fn lower_pattern_app(&mut self, pa: &CstNode) -> Result<Pat, String> {
        if let Some(ph) = pa.child_rule("PatternHead") {
            let raw = ph.collect_text().trim().to_owned();
            let aps = pa.child_rules("AtomicPattern");
            let mut arg_pats = Vec::with_capacity(aps.len());
            for a in aps {
                arg_pats.push(self.lower_atomic_pattern(a)?);
            }
            // ADR 0052: this module, opened modules, a module qualifier, then the builtin
            // `Some`; an unknown constructor is an error, not a guessed symbol.
            let path: Vec<String> = raw.split('.').map(|p| p.trim().to_owned()).collect();
            if self.active_cases.contains_key(&raw) {
                return Err(unsupported_active_pattern(ph, &raw));
            }
            let (cname, tag, arity) = self
                .resolve_ctor(&path)
                .ok_or_else(|| unresolved_at(ph, &path.join(".")))?;
            if arg_pats.len() == 1
                && arity > 1
                && let Pat::Con { args: tup_args, .. } = &arg_pats[0]
                && tup_args.len() == arity
            {
                arg_pats = tup_args.clone();
            }
            return Ok(Pat::Con {
                ctor: cname,
                tag,
                args: arg_pats,
            });
        }
        // `C<int> x` has a name with type arguments, which is not read.
        match pa.child_rule("AtomicPattern") {
            Some(ap) if pa.child_rule("LongIdentNoSp").is_none() => self.lower_atomic_pattern(ap),
            _ => Err(unsupported_pattern(pa)),
        }
    }

    /// The pattern `:? T`, at `ap`. A value does not have its type at run time, so the pattern
    /// has a result only when every value of the type that the inference gives passes the test.
    fn type_test_pattern(&self, ap: &CstNode, target: &CstNode) -> Result<Pat, String> {
        let value = self.type_at(ap);
        if value.is_some() && self.type_at(target) == value {
            Ok(Pat::Wild)
        } else {
            Err(unsupported_type_test(target))
        }
    }

    fn lower_atomic_pattern(&mut self, ap: &CstNode) -> Result<Pat, String> {
        if let Some(name) = operator_name(ap) {
            return Ok(Pat::Var(name));
        }
        if ap.has_token("[|") {
            let items = ap
                .child_rule("PatternList")
                .map(|l| l.child_rules("Pattern"))
                .unwrap_or_default();
            let items = items.into_iter().map(|p| self.lower_pattern(p));
            return Ok(Pat::Array(items.collect::<Result<_, _>>()?));
        }
        if let Some(target) = ap.child_rule("AppType") {
            return self.type_test_pattern(ap, target);
        }
        if let Some(inner) = ap.child_rule("AtomicPattern") {
            return self.lower_atomic_pattern(inner);
        }
        if ap.has_token("[") || ap.collect_text().trim() == "[]" {
            let mut elem_pats = Vec::new();
            if let Some(pl) = ap.child_rule("PatternList") {
                for p in pl.child_rules("Pattern") {
                    elem_pats.push(self.lower_pattern(p)?);
                }
            }
            let mut pat = Pat::Con {
                ctor: "Nil".to_owned(),
                tag: TAG_NIL,
                args: Vec::new(),
            };
            for ep in elem_pats.into_iter().rev() {
                pat = Pat::Con {
                    ctor: "_Cons".to_owned(),
                    tag: TAG_CONS,
                    args: vec![ep, pat],
                };
            }
            return Ok(pat);
        }
        if let Some(p) = ap.child_rule("Pattern") {
            return self.lower_pattern(p);
        }
        if let [sc, rest @ ..] = ap.child_rules("SConst").as_slice() {
            // The text of a byte array is not a string.
            let is_bytes =
                find_first_token_kind(sc, "StringLit").is_some_and(|text| text.text.ends_with('B'));
            if !rest.is_empty() || is_bytes {
                return Err(unsupported_pattern(ap));
            }
            return expr_to_literal(&lower_sconst(sc)?.expr)
                .and_then(literal_pattern)
                .ok_or_else(|| unsupported_pattern(ap));
        }
        if let Some(li) = ap.child_rule("LongIdent") {
            let txt = li.collect_text().trim().to_owned();
            let path: Vec<String> = txt.split('.').map(|p| p.trim().to_owned()).collect();
            if self.active_cases.contains_key(&txt) {
                return Err(unsupported_active_pattern(li, &txt));
            }
            if let Some(lit) = self.lookup_literal(&path) {
                return literal_pattern(lit).ok_or_else(|| unsupported_pattern(ap));
            }
            if let Some((cname, tag, _)) = self.resolve_ctor(&path) {
                return Ok(Pat::Con {
                    ctor: cname,
                    tag,
                    args: Vec::new(),
                });
            }
            // A qualified name must be a constructor (ADR 0052); a plain one binds a variable.
            if path.len() > 1 {
                return Err(unresolved_at(li, &path.join(".")));
            }
            return Ok(Pat::Var(txt));
        }
        match ap
            .collect_text()
            .split_whitespace()
            .collect::<String>()
            .as_str()
        {
            "_" | "()" => Ok(Pat::Wild),
            "null" => Ok(Pat::Int(0)),
            // The patterns of records and of named fields, and `?x`
            _ => Err(unsupported_pattern(ap)),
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
        full_params.extend(params);
        self.funcs
            .borrow_mut()
            .push(simple_fn(&lam_name, false, full_params, body));
        mimoid_lang_common::ir::closure(lam_name, caps.into_iter().map(var).collect())
    }
}

/// Lowering functions that give the result the type that the inference found for the node
/// (ADR 0303).
macro_rules! typed_lowering {
    ($($name:ident => $untyped:ident),* $(,)?) => {
        impl LowerCtx {
            $(fn $name(
                &mut self,
                node: &CstNode,
                env: &BTreeMap<String, Binding>,
                scope: &BTreeSet<String>,
            ) -> Result<TypedExpr, String> {
                let e = self.$untyped(node, env, scope)?;
                Ok(self.typed(place_of(node), e))
            })*
        }
    };
}

typed_lowering! {
    lower_block_at => lower_block_at_untyped,
    lower_typed_expr => lower_typed_expr_untyped,
    lower_tuple_expr => lower_tuple_expr_untyped,
    lower_compare_expr => lower_compare_expr_untyped,
    lower_hat_expr => lower_hat_expr_untyped,
    lower_cons_expr => lower_cons_expr_untyped,
    lower_add_expr => lower_add_expr_untyped,
    lower_mul_expr => lower_mul_expr_untyped,
    lower_pow_expr => lower_pow_expr_untyped,
    lower_prefix_expr => lower_prefix_expr_untyped,
    lower_keyword_expr => lower_keyword_expr_untyped,
    lower_app_expr => lower_app_expr_untyped,
    lower_arg_expr => lower_arg_expr_untyped,
    lower_atom_core => lower_atom_core_untyped,
}

/// Builtin fixed-tag constructors shared across all modules (ADR 0052, ADR 0079).
fn builtin_ctor(path: &[String]) -> Option<(String, u32, usize)> {
    let tail2 = match path {
        [n] => ("", n.as_str()),
        [m, n] => (m.as_str(), n.as_str()),
        [a, b, m, n] if a == "FSharp" && b == "Core" => (m.as_str(), n.as_str()),
        [a, b, c, m, n] if a == "Microsoft" && b == "FSharp" && c == "Core" => {
            (m.as_str(), n.as_str())
        }
        _ => return None,
    };
    match tail2 {
        ("", "None") | ("Option", "None") => Some(("None".to_owned(), TAG_NONE, 0)),
        ("", "Some") | ("Option", "Some") => Some(("Some".to_owned(), TAG_SOME, 1)),
        ("", "Ok") | ("Result", "Ok") => Some(("Ok".to_owned(), TAG_OK, 1)),
        ("", "Error") | ("Result", "Error") => Some(("Error".to_owned(), TAG_ERROR, 1)),
        ("", "ValueNone") | ("ValueOption", "ValueNone") => {
            Some(("ValueNone".to_owned(), TAG_VALUE_NONE, 0))
        }
        ("", "ValueSome") | ("ValueOption", "ValueSome") => {
            Some(("ValueSome".to_owned(), TAG_VALUE_SOME, 1))
        }
        _ => None,
    }
}

fn is_fsharp_core_array_ret(sym: &str) -> bool {
    matches!(
        sym,
        "Array__empty"
            | "Array__zeroCreate"
            | "Array__create"
            | "Array__init"
            | "Array__copy"
            | "Array__map"
            | "Array__mapi"
            | "Array__map2"
            | "Array__filter"
            | "Array__choose"
            | "Array__collect"
            | "Array__append"
            | "Array__concat"
            | "Array__rev"
            | "Array__ofList"
            | "Array__ofSeq"
            | "Array__sub"
            | "Array__take"
            | "Array__skip"
            | "Array__truncate"
            | "Array__indexed"
            | "Array__distinct"
            | "Array__sort"
            | "Array__sortBy"
            | "Array__sortWith"
            | "Array__singleton"
            | "List__toArray"
            | "Seq__toArray"
            | "Option__toArray"
            | "ValueOption__toArray"
            | "Map__toArray"
            | "Set__toArray"
            | "String__split"
    )
}

fn is_fsharp_core_string_ret(sym: &str) -> bool {
    matches!(
        sym,
        "String__concat"
            | "String__init"
            | "String__replicate"
            | "String__map"
            | "String__filter"
            | "String__collect"
            | "String__sub"
            | "String__substring"
            | "String__toUpper"
            | "String__toLower"
            | "String__trimStart"
            | "String__trimEnd"
            | "String__trim"
            | "String__replace"
            | "String__ofSeq"
            | "Operators__string"
    )
}

fn map_set_str_variant(sym: &str) -> Option<Vec<String>> {
    let (m, f) = match sym {
        "Map__tryFind" => ("Map", "__tryFindStr"),
        "Map__find" => ("Map", "__findStr"),
        "Map__containsKey" => ("Map", "__containsKeyStr"),
        "Map__remove" => ("Map", "__removeStr"),
        "Map__add" => ("Map", "__addStr"),
        "Set__contains" => ("Set", "__containsStr"),
        "Set__add" => ("Set", "__addStr"),
        "Set__remove" => ("Set", "__removeStr"),
        _ => return None,
    };
    Some(vec![m.to_owned(), f.to_owned()])
}

impl LowerCtx {
    fn lower_mimoid_primitive(&self, name: &str, args: &[TypedExpr]) -> Option<TypedExpr> {
        let a = |i: usize| args.get(i).map(|t| t.expr.clone()).unwrap_or_else(unit);
        Some(match (name, args.len()) {
            ("__mimoid_array_new", 2) => TypedExpr::array(prim(PrimOp::ArrayNew, vec![a(0), a(1)])),
            ("__mimoid_array_get", 2) => {
                TypedExpr::scalar(prim(PrimOp::ArrayGet, vec![a(0), a(1)]))
            }
            ("__mimoid_array_set", 3) => {
                TypedExpr::scalar(prim(PrimOp::ArraySet, vec![a(0), a(1), a(2)]))
            }
            ("__mimoid_array_len", 1) => TypedExpr::scalar(prim(PrimOp::ArrayLen, vec![a(0)])),
            ("__mimoid_str_len", 1) => TypedExpr::scalar(prim(PrimOp::StrLen, vec![a(0)])),
            ("__mimoid_str_at", 2) => TypedExpr::scalar(prim(PrimOp::StrByteAt, vec![a(0), a(1)])),
            ("__mimoid_str_concat", 2) => TypedExpr::string(prim(PrimOp::Append, vec![a(0), a(1)])),
            ("__mimoid_str_sub", 3) => {
                TypedExpr::string(prim(PrimOp::StrSlice, vec![a(0), a(1), a(2)]))
            }
            ("__mimoid_str_eq", 2) => TypedExpr::scalar(prim(PrimOp::StrEq, vec![a(0), a(1)])),
            ("__mimoid_int_to_str", 1) => TypedExpr::string(prim(PrimOp::IntToStr, vec![a(0)])),
            ("__mimoid_char_to_int", 1) => TypedExpr::scalar(a(0)),
            ("__mimoid_int_to_char", 1) => TypedExpr::scalar(a(0)),
            ("__mimoid_char_to_str", 1) => TypedExpr::string(prim(PrimOp::CharToStr, vec![a(0)])),
            ("__mimoid_ref_new", 1) => TypedExpr::scalar(prim(PrimOp::RefNew, vec![a(0)])),
            ("__mimoid_ref_get", 1) => TypedExpr::scalar(prim(PrimOp::RefGet, vec![a(0)])),
            ("__mimoid_ref_set", 2) => TypedExpr::scalar(prim(PrimOp::RefSet, vec![a(0), a(1)])),
            ("__mimoid_throw", 1) => TypedExpr::scalar(throw_expr(a(0))),
            _ => return None,
        })
    }
}

/// The builtins that a call `path` with `argc` arguments lowers to (looked up after the
/// names of the modules, ADR 0052).
fn is_builtin_call(path: &[String], argc: usize) -> bool {
    match path.join(".").as_str() {
        "printfn" | "sprintf" | "Array.zeroCreate" | "failwith" | "raise" => true,
        "Array.length" | "int" | "float" | "float32" | "single" | "abs" | "round" | "fst"
        | "snd" | "Some" | "string" => argc == 1,
        _ => false,
    }
}

fn promote_if_needed(e: FrontendExpr, is_flt: bool, want_flt: bool) -> FrontendExpr {
    if want_flt && !is_flt {
        prim(PrimOp::IntToFloat, vec![e])
    } else {
        e
    }
}

fn lower_const(c: &CstNode) -> Result<TypedExpr, String> {
    if let Some(tok) = find_first_token_kind(c, "CharLit") {
        let s = tok.text.strip_suffix('B').unwrap_or(&tok.text);
        let inner = s
            .strip_prefix('\'')
            .and_then(|x| x.strip_suffix('\''))
            .unwrap_or("");
        let code = escape::fsharp(inner, true).and_then(|codes| escape::single(&codes));
        return Ok(TypedExpr::scalar(int(
            code.map_err(|e| escape::at(tok, &e))?
        )));
    }
    if let Some(tok) = find_first_token_kind(c, "StringLit") {
        let s = tok.text.strip_suffix('B').unwrap_or(&tok.text);
        let decoded = if let Some(inner) = s
            .strip_prefix("\"\"\"")
            .and_then(|x| x.strip_suffix("\"\"\""))
        {
            inner.to_owned()
        } else if let Some(inner) = s.strip_prefix("@\"").and_then(|x| x.strip_suffix('"')) {
            inner.replace("\"\"", "\"")
        } else if let Some(inner) = s.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
            escape::fsharp(inner, false)
                .map(|codes| escape::lossy_text(&codes))
                .map_err(|e| escape::at(tok, &e))?
        } else {
            s.to_owned()
        };
        return Ok(TypedExpr::string(str_lit(decoded)));
    }
    lower_const_text(&c.collect_text()).map_err(|why| error_at(c, &why))
}

/// The constant that `raw` is: a number with its sign, `true`, `false` or `null`. The error does
/// not say where the constant is.
fn lower_const_text(raw: &str) -> Result<TypedExpr, String> {
    let t = raw.trim();
    match t {
        "true" => return Ok(TypedExpr::scalar(bool_lit(true))),
        "false" => return Ok(TypedExpr::scalar(bool_lit(false))),
        "null" => return Ok(TypedExpr::scalar(int(0))),
        _ => {}
    }
    Number::parse(t)
        .ok_or_else(|| format!("unsupported constant `{t}`"))?
        .value()
        .map(number)
}

fn number(value: Value) -> TypedExpr {
    match value {
        Value::Integer(n) => TypedExpr::scalar(int(n)),
        Value::Real(x) => TypedExpr::float(float_lit(x)),
    }
}

/// A constant of a pattern or of an enumeration, whose number may have a sign.
fn lower_sconst(sc: &CstNode) -> Result<TypedExpr, String> {
    match sc.child_rule("Const") {
        Some(c) if c.span.start == sc.span.start => lower_const(c),
        _ => lower_const_text(&sc.collect_text()).map_err(|why| error_at(sc, &why)),
    }
}

pub(crate) fn find_first_token_kind<'a>(n: &'a CstNode, kind: &str) -> Option<&'a CstNode> {
    if n.is_token && n.kind == kind {
        return Some(n);
    }
    for c in &n.children {
        if let Some(hit) = find_first_token_kind(c, kind) {
            return Some(hit);
        }
    }
    None
}

pub(crate) fn is_fn_binding(b: &CstNode) -> bool {
    b.child_rule("HeadPattern")
        .and_then(|hp| hp.find_first("PatternApp"))
        .and_then(|pa| pa.child_rule("PatternHead"))
        .is_some()
}

/// Whether the pattern at the head of `b` is only the name `name`, with its parameters and the
/// type of the result if it has them.
fn has_plain_head(b: &CstNode, name: &str) -> bool {
    let Some(head) = b.child_rule("HeadPattern") else {
        return false;
    };
    let Some(app) = head.find_first("PatternApp") else {
        return false;
    };
    let (text, bound) = (head.collect_text(), app.collect_text());
    let is_annotated = text.trim().strip_prefix(bound.trim()).is_some_and(|rest| {
        let rest = rest.trim_start();
        rest.is_empty() || (rest.starts_with(':') && !rest.starts_with("::"))
    });
    let is_operator = || {
        let atom = app.child_rule("AtomicPattern");
        atom.and_then(operator_name).is_some()
    };
    is_annotated && (is_fn_binding(b) || bound.trim() == name || is_operator())
}

/// The index of `a.[i]`. Several indexes, a slice and an index from the end are not one index.
fn single_index(postfix: &CstNode) -> Option<&CstNode> {
    let elem = only_child_rule(postfix.child_rule("IndexArgs")?, "IndexElem")?;
    let index = elem.child_rule("RangeExpr")?;
    let is_plain = ["^", "..", "*"].iter().all(|t| !elem.has_token(t)) && !index.has_token("..");
    is_plain.then_some(index)
}

/// The constant `lit`, or `None` when its value is computed as that of any other definition.
fn literal_to_typed_expr(lit: LiteralValue) -> Option<TypedExpr> {
    Some(match lit {
        LiteralValue::Int(n) => TypedExpr::scalar(int(n)),
        LiteralValue::Bool(b) => TypedExpr::scalar(bool_lit(b)),
        LiteralValue::Str(s) => TypedExpr::string(str_lit(s)),
        LiteralValue::Real(bits) => TypedExpr::float(float_lit(f64::from_bits(bits))),
        LiteralValue::Unknown => return None,
    })
}

/// The pattern of the values that are equal to `lit`.
fn literal_pattern(lit: LiteralValue) -> Option<Pat> {
    Some(match lit {
        LiteralValue::Int(n) => Pat::Int(n),
        LiteralValue::Bool(b) => Pat::Bool(b),
        LiteralValue::Str(s) => Pat::Str(s),
        LiteralValue::Real(bits) => Pat::Float(f64::from_bits(bits)),
        LiteralValue::Unknown => return None,
    })
}

fn tuple_ctor_for_len(n: usize, ctors: &mut CtorRegistry) -> (u32, String) {
    match n {
        2 => (TAG_TUPLE2, "_Tuple2".to_owned()),
        3 => (TAG_TUPLE3, "_Tuple3".to_owned()),
        4 => (TAG_TUPLE4, "_Tuple4".to_owned()),
        k => {
            let nm = format!("_Tuple{k}");
            let t = ctors.get_or_register(&nm, k);
            (t, nm)
        }
    }
}

pub(crate) fn short_type_name(raw: &str) -> String {
    let before_args = raw.split('<').next().unwrap_or(raw).trim();
    before_args
        .split('.')
        .next_back()
        .unwrap_or(before_args)
        .trim()
        .to_owned()
}

fn expr_to_literal(expr: &FrontendExpr) -> Option<LiteralValue> {
    match expr {
        FrontendExpr::IntLit(n) => Some(LiteralValue::Int(*n)),
        FrontendExpr::BoolLit(b) => Some(LiteralValue::Bool(*b)),
        FrontendExpr::StrLit(s) => Some(LiteralValue::Str(s.clone())),
        FrontendExpr::FloatLit(x) => Some(LiteralValue::Real(x.to_bits())),
        _ => None,
    }
}

fn eval_sconst_literal(sc: &CstNode) -> Option<LiteralValue> {
    expr_to_literal(&lower_sconst(sc).ok()?.expr)
}

fn eval_literal_block(blk: &CstNode) -> Option<LiteralValue> {
    let ba = blk.child_rule("BlockAt")?;
    let items = ba.child_rules("SeqItem");
    let [only] = items.as_slice() else {
        return None;
    };
    let te = only.child_rule("TypedExpr")?;
    if let Some(c) = te.find_first("Const")
        && c.span.start == te.span.start
        && c.span.end == te.span.end
    {
        return expr_to_literal(&lower_const(c).ok()?.expr);
    }
    expr_to_literal(&lower_const_text(&te.collect_text()).ok()?.expr)
}

pub(crate) fn collect_type_member_defns(td: &CstNode) -> Vec<&CstNode> {
    let mut out = Vec::new();
    let Some(rhs) = td.child_rule("TypeDefnRhs") else {
        return out;
    };
    if let Some(ma) = rhs.child_rule("MembersAt") {
        out.extend(ma.child_rules("MemberDefn"));
    }
    if let Some(tba) = rhs.child_rule("TypeBodyAt") {
        if let Some(tr) = tba.child_rule("TypeRepr")
            && let Some(ma) = tr.child_rule("MembersAt")
        {
            out.extend(ma.child_rules("MemberDefn"));
        }
        if let Some(trw) = tba.child_rule("TypeReprWith")
            && let Some(ma) = trw.child_rule("MembersAt")
        {
            out.extend(ma.child_rules("MemberDefn"));
        }
        out.extend(tba.child_rules("MemberDefn"));
        if let Some(ma) = tba.child_rule("MembersAt") {
            out.extend(ma.child_rules("MemberDefn"));
        }
    }
    out
}

/// What the member `mc` of a type is when it has no lowering.
fn unsupported_member(mc: &CstNode, is_interface: bool) -> Option<&'static str> {
    let is_static = mc.has_token("static");
    let is_missing = |rule: &str| mc.child_rule(rule).is_none();
    if mc.has_token("interface") {
        return Some("the implementation of an interface");
    }
    if !is_missing("InheritClause") {
        return Some("a base class");
    }
    if !is_missing("CtorBody") {
        return Some("another constructor");
    }
    if let Some(property) = mc.child_rule("AutoProperty") {
        // The lowering computes the value at each use.
        let is_constant = property
            .child_rule("Block")
            .and_then(eval_literal_block)
            .is_some();
        let is_set = property
            .child_rule("AccessorSig")
            .is_some_and(|a| a.collect_tokens().iter().any(|(_, t)| *t == "set"));
        return (is_set || !is_constant).then_some("a property with its own storage");
    }
    if !is_missing("AbstractSig") {
        return (is_static || !is_interface).then_some("an abstract member of a class");
    }
    if let Some(member) = mc.child_rule("MemberBinding") {
        let Some(head) = parse_member_binding_head(member, is_static) else {
            return Some("a member without a name");
        };
        let is_get = |a: &CstNode| {
            a.child_rule("HeadPattern")
                .is_some_and(|p| p.collect_text().trim().starts_with("get"))
        };
        if !member.child_rules("Accessor").into_iter().all(is_get) {
            return Some("the `set` of a property");
        }
        // The operator `=` compares the structure of the values.
        return (mc.has_token("override") && head.mname == "Equals")
            .then_some("a definition of equality");
    }
    if !is_missing("LetAt") || !is_missing("BlockAt") {
        return is_static.then_some("a static `let` or `do`");
    }
    Some("a field or a signature")
}

/// The name of the member `mc` of a type.
fn member_name(mc: &CstNode) -> Option<String> {
    let of = |rule: &str, name: &str| {
        let n = mc.child_rule(rule)?;
        n.children.iter().find(|c| c.kind == name)
    };
    if let Some(member) = mc.child_rule("MemberBinding") {
        return parse_member_binding_head(member, mc.has_token("static")).map(|head| head.mname);
    }
    let name = of("AutoProperty", "IdentTok").or_else(|| of("AbstractSig", "IdentOrOp"))?;
    Some(name.collect_text().trim().to_owned())
}

/// The parameters of the primary constructor `pc` when one of them is not a name.
fn unnamed_ctor_param(pc: &CstNode) -> Option<&CstNode> {
    let params = pc.child_rule("Pattern")?;
    let tuple = params.find_first("PatternTuple")?;
    let is_wild = |p: &&CstNode| p.collect_text().trim() == "_";
    let count = tuple.child_rules("PatternTyped").len();
    let wild = tuple
        .child_rules("PatternTyped")
        .into_iter()
        .filter(is_wild)
        .count();
    let named = extract_primary_ctor_param_names(pc).len();
    (params.collect_text().trim() != "()" && named + wild != count).then_some(params)
}

pub(crate) struct ParsedMemberHead<'a> {
    pub(crate) self_name: Option<String>,
    pub(crate) mname: String,
    pub(crate) param_aps: Vec<&'a CstNode>,
    extra_arity: usize,
    is_prop: bool,
    ret_type_name: Option<String>,
}

pub(crate) fn parse_member_binding_head<'a>(
    mb: &'a CstNode,
    is_static: bool,
) -> Option<ParsedMemberHead<'a>> {
    let hp = mb.child_rule("HeadPattern")?;
    let p_typed = hp.find_first("PatternTyped")?;
    let ret_type_name = p_typed
        .child_rule("TypeWithConstraints")
        .and_then(|twc| extract_named_type(&twc.collect_text()));
    let p_app = hp.find_first("PatternApp")?;
    let (raw_head, param_aps) = if let Some(ph) = p_app.child_rule("PatternHead") {
        (
            operator_name(ph).unwrap_or_else(|| ph.collect_text().trim().to_owned()),
            p_app.child_rules("AtomicPattern"),
        )
    } else {
        let ap = p_app.child_rule("AtomicPattern")?;
        (ap.collect_text().trim().to_owned(), Vec::new())
    };
    let (self_name, mname) = if !is_static {
        if let Some((s, m)) = raw_head.split_once('.') {
            (Some(s.trim().to_owned()), m.trim().to_owned())
        } else {
            (None, raw_head)
        }
    } else {
        (None, raw_head)
    };
    let is_prop = param_aps.is_empty() && mb.child_rule("Accessor").is_none();
    let acc_aps: Vec<&CstNode> = if mb.child_rule("Block").is_none() {
        mb.child_rules("Accessor")
            .into_iter()
            .find(|a| {
                a.child_rule("HeadPattern")
                    .is_some_and(|ahp| ahp.collect_text().trim().starts_with("get"))
            })
            .and_then(|a| a.child_rule("HeadPattern"))
            .and_then(|ahp| ahp.find_first("PatternApp"))
            .map(|pa| pa.child_rules("AtomicPattern"))
            .unwrap_or_default()
    } else {
        param_aps
    };
    let is_prop = is_prop && acc_aps.is_empty();
    let extra_arity = acc_aps.len();
    Some(ParsedMemberHead {
        self_name,
        mname,
        param_aps: acc_aps,
        extra_arity,
        is_prop,
        ret_type_name,
    })
}

fn extract_primary_ctor_param_names(pc: &CstNode) -> Vec<String> {
    let Some(p) = pc.child_rule("Pattern") else {
        return Vec::new();
    };
    if p.collect_text().trim() == "()" {
        return Vec::new();
    }
    let Some(ptup) = p.find_first("PatternTuple") else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for pt in ptup.child_rules("PatternTyped") {
        if let Some(pc_inner) = pt.child_rule("PatternCons")
            && let Some(pa) = pc_inner.child_rule("PatternApp")
            && let Some(ap) = pa.child_rule("AtomicPattern")
            && let Some(tok) = find_first_token_kind(ap, "IdentText")
        {
            names.push(tok.text.clone());
        }
    }
    names
}

fn primary_ctor_arity(pc: &CstNode) -> usize {
    match pc.child_rule("Pattern") {
        None => 0,
        Some(_) => 1,
    }
}

fn extract_named_type(raw: &str) -> Option<String> {
    let tr = raw.trim();
    if tr.is_empty()
        || tr.contains("->")
        || tr.contains('*')
        || tr.contains("[]")
        || matches!(
            tr,
            "int"
                | "float"
                | "double"
                | "float32"
                | "single"
                | "bool"
                | "string"
                | "char"
                | "byte"
                | "int64"
                | "unit"
                | "obj"
                | "exn"
                | "array"
        )
        || tr.starts_with('\'')
    {
        return None;
    }
    Some(short_type_name(tr))
}

fn infer_binding_ret_type(b: &CstNode) -> Option<String> {
    if let Some(hp) = b.child_rule("HeadPattern")
        && let Some(pt) = hp.find_first("PatternTyped")
        && let Some(twc) = pt.child_rule("TypeWithConstraints")
        && let Some(nm) = extract_named_type(&twc.collect_text())
    {
        return Some(nm);
    }
    b.child_rule("Block").and_then(infer_block_ret_type)
}

fn infer_block_ret_type(blk: &CstNode) -> Option<String> {
    let ba = blk.child_rule("BlockAt")?;
    let items = ba.child_rules("SeqItem");
    let last = items.last()?;
    let te = last.child_rule("TypedExpr")?;
    let ae = te.find_first("AppExpr")?;
    let ah = ae.child_rule("AppHead")?;
    let at = ah.child_rule("Atomic")?;
    let ac = at.child_rule("AtomCore")?;
    let pfs = at.child_rules("PostFix");
    let has_leading_paren = pfs.first().is_some_and(|pf| pf.has_token("("));
    if let Some(base) = atomic_base_ident(ac)
        && (pfs.is_empty() || has_leading_paren)
        && base.chars().next().is_some_and(char::is_uppercase)
    {
        return Some(base);
    }
    None
}

fn collect_fsi_public_names(decls: &[&CstNode]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for d in decls {
        let Some(core) = d.child_rule("ModuleDeclCore") else {
            continue;
        };
        if let Some(vs) = core.child_rule("ValSig")
            && let Some(io) = vs.child_rule("IdentOrOp")
        {
            if let Some((cases, partial)) = active_pattern_cases(io) {
                out.insert(active_pattern_fn_name(&cases, partial));
            } else {
                let name = operator_name(io);
                out.insert(name.unwrap_or_else(|| io.collect_text().trim().to_owned()));
            }
        } else if let Some(tds) = core.child_rule("TypeDefns") {
            for td in tds.find_all("TypeDefn") {
                if let Some(tn) = td.child_rule("TypeName")
                    && let Some(li) = tn.child_rule("LongIdentNoSp")
                {
                    let tname = short_type_name(&li.collect_text());
                    out.insert(tname.clone());
                    for uc in td.find_all("UnionCase") {
                        if let Some(tok) = find_first_token_kind(uc, "IdentText") {
                            out.insert(tok.text.clone());
                            out.insert(format!("{tname}.{}", tok.text));
                        }
                    }
                    for rf in td.find_all("RecordField") {
                        if let Some(tok) = find_first_token_kind(rf, "IdentText") {
                            out.insert(tok.text.clone());
                        }
                    }
                }
            }
        } else if let Some(ed) = core.child_rule("ExceptionDefn")
            && let Some(tok) = find_first_token_kind(ed, "IdentText")
        {
            out.insert(tok.text.clone());
        } else if let Some(ext) = core.child_rule("ExternDecl")
            && let Some(tok) = ext
                .child_rule("IdentTok")
                .and_then(|n| find_first_token_kind(n, "IdentText"))
        {
            out.insert(tok.text.clone());
        } else if let Some((name, _, _)) = nested_module(d) {
            out.insert(name);
        }
    }
    out
}

fn single_typed_param_pattern(ap: &CstNode) -> Option<(String, bool, bool, bool, Option<String>)> {
    let p = ap.child_rule("Pattern")?;
    let ptup = p.find_first("PatternTuple")?;
    let ptyped = only_child_rule(ptup, "PatternTyped")?;
    let twc = ptyped.child_rule("TypeWithConstraints")?;
    let pc = ptyped.child_rule("PatternCons")?;
    if pc.child_rule("PatternCons").is_some() {
        return None;
    }
    let pa = pc.child_rule("PatternApp")?;
    if pa.child_rule("PatternHead").is_some() {
        return None;
    }
    let inner_ap = pa.child_rule("AtomicPattern")?;
    let li = inner_ap.child_rule("LongIdent")?;
    let pname = li.collect_text().trim().to_owned();
    if pname.contains('.') {
        return None;
    }
    let ty = twc.collect_text();
    let tr_ty = ty.trim();
    Some((
        pname,
        is_float_ty(tr_ty),
        tr_ty.contains("[]") || tr_ty.ends_with("array"),
        tr_ty == "string",
        extract_named_type(tr_ty),
    ))
}

#[allow(clippy::type_complexity)]
pub(crate) fn parse_binding_head(
    b: &CstNode,
) -> Option<(String, Vec<(String, bool, bool, bool)>, bool, bool)> {
    let has_entry = b
        .child_rule("Attributes")
        .is_some_and(|a| a.collect_text().contains("EntryPoint"));
    let hp = b.child_rule("HeadPattern")?;
    let p_typed = hp.find_first("PatternTyped")?;
    let ret_f = p_typed
        .child_rule("TypeWithConstraints")
        .is_some_and(|twc| is_float_ty(&twc.collect_text()));

    let p_app = hp.find_first("PatternApp")?;
    if let Some(ph) = p_app.child_rule("PatternHead") {
        let name = match active_pattern_cases(ph) {
            Some((cases, partial)) => active_pattern_fn_name(&cases, partial),
            None => operator_name(ph).unwrap_or_else(|| ph.collect_text().trim().to_owned()),
        };
        let mut params = Vec::new();
        for ap in p_app.child_rules("AtomicPattern") {
            let txt = ap.collect_text();
            let tr = txt.trim();
            if tr == "()" {
                params.push(("_unit".to_owned(), false, false, false));
            } else if tr == "_" {
                params.push(("_".to_owned(), false, false, false));
            } else if let Some((pname, is_f, is_a, is_s, _)) = single_typed_param_pattern(ap) {
                params.push((pname, is_f, is_a, is_s));
            } else if let Some(tok) = find_first_token_kind(ap, "IdentText") {
                params.push((tok.text.clone(), false, false, false));
            } else {
                params.push(("_".to_owned(), false, false, false));
            }
        }
        return Some((name, params, ret_f, has_entry));
    }

    // 0-arg top-level value binding like `let x = ...`
    if let Some(ap) = p_app.child_rule("AtomicPattern")
        && let Some(name) =
            operator_name(ap).or_else(|| Some(find_first_token_kind(ap, "IdentText")?.text.clone()))
    {
        return Some((name, Vec::new(), ret_f, has_entry));
    }
    None
}

/// The case names of an active pattern name `(|A|B|)` or `( |A|_| )` at the head of a
/// pattern, and whether it is partial (ADR 0063).
fn active_pattern_cases(ph: &CstNode) -> Option<(Vec<String>, bool)> {
    let apn = ph.child_rule("ActivePatternName")?;
    let text: String = apn
        .collect_text()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let inner = text.strip_prefix("(|")?.strip_suffix("|)")?;
    let mut cases: Vec<String> = inner.split('|').map(str::to_owned).collect();
    let partial = cases.last().is_some_and(|c| c == "_");
    if partial {
        cases.pop();
    }
    Some((cases, partial))
}

/// The name of the function of an active pattern, the same however the source spaces it.
fn active_pattern_fn_name(cases: &[String], partial: bool) -> String {
    let wild = if partial { "|_" } else { "" };
    format!("(|{}{wild}|)", cases.join("|"))
}

/// The active pattern that a `let` binding defines, if it defines one.
fn binding_active_pattern(b: &CstNode) -> Option<(Vec<String>, bool)> {
    let ph = b
        .child_rule("HeadPattern")?
        .find_first("PatternApp")?
        .child_rule("PatternHead")?;
    active_pattern_cases(ph)
}

/// Whether `node` applies the name `name` to an argument somewhere, as in `A x`.
fn applies_name(node: &CstNode, name: &str) -> bool {
    let applied = node.kind == "AppExpr"
        && !node.child_rules("ArgExpr").is_empty()
        && node
            .child_rule("AppHead")
            .and_then(|ah| ah.child_rule("Atomic"))
            .and_then(atomic_simple_path)
            .is_some_and(|p| p.len() == 1 && p[0] == name);
    applied || node.children.iter().any(|c| applies_name(c, name))
}

/// The only child rule of `n` named `kind`, or `None` when there are none or several.
pub(crate) fn only_child_rule<'a>(n: &'a CstNode, kind: &str) -> Option<&'a CstNode> {
    match n.child_rules(kind).as_slice() {
        [one] => Some(one),
        _ => None,
    }
}

/// Error message for an active pattern case that the lowering does not match (ADR 0063):
/// a case inside another pattern, or with arguments it does not take.
fn unsupported_active_pattern(node: &CstNode, case: &str) -> String {
    format!(
        "{}:{}: unsupported pattern `{case}`: an active pattern is matched only as the whole pattern of a clause",
        node.span.start.line, node.span.start.column
    )
}

fn is_float_ty(ty: &str) -> bool {
    let t = ty.trim();
    t == "float" || t == "double" || t == "float32" || t == "single"
}

/// The identifier of an `AtomCore` that is nothing but an identifier.
pub(crate) fn atomic_base_ident(ac: &CstNode) -> Option<String> {
    let tok = find_first_token_kind(ac, "IdentText")?;
    (ac.collect_text().trim() == tok.text).then(|| tok.text.clone())
}

pub(crate) fn atomic_simple_path(at: &CstNode) -> Option<Vec<String>> {
    let ac = at.child_rule("AtomCore")?;
    let base = atomic_base_ident(ac)?;
    let mut parts = vec![base];
    for pf in at.child_rules("PostFix") {
        if pf.child_rule("TypeArgsAdj").is_some() {
            continue;
        }
        let dt = pf.child_rule("DotTarget")?;
        parts.push(dot_target_name(dt));
    }
    Some(parts)
}

pub(crate) fn dot_target_name(dt: &CstNode) -> String {
    find_first_token_kind(dt, "IdentText")
        .map(|t| t.text.clone())
        .unwrap_or_else(|| dt.collect_text().trim().to_owned())
}
