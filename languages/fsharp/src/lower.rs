//! CST -> `FrontendCoreModule` lowering for F# via `libpeghs` (`FSharp.hpeg`).

use crate::library::library_trees;
use crate::number::{Number, Value};
use crate::typeck::{
    ARRAY, BIGINT, BOOL, CHAR, CULTURE_INFO, ENUMERATOR, EXN, FLOAT, FLOAT32, HASH_SET, INT,
    InlineTypeck, LAZY, LIST, NUMBER_STYLES, NumericBound, ParamSpec, REGEX, REGEX_MATCH,
    REGEX_OPTIONS, RESIZE_ARRAY, SEQ, STRING, STRING_BUILDER, STRING_COMPARISON,
    STRING_SPLIT_OPTIONS, TEXT_READER, UNICODE_CATEGORY, argument_of, builtin_enum_value,
    char_change_case, char_predicate, dictionary_args, double_predicate,
    is_char_get_unicode_category, is_dictionary, is_hash_set, is_invariant_culture,
    is_object_reference_equals, is_plain, is_regex, is_resize_array, is_string_builder,
    is_string_concat, is_string_equals, is_string_format, is_string_is_null_or_empty,
    is_string_join, is_string_reader, is_system_string_ctor, numeric_bound_value, try_parse_target,
    whole_type_test,
};
use mimoid::frontend_ir::{FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, PrimOp};
use mimoid_lang_common::ast_kit::{
    Pat, PatArm, collect_free_vars, compile_pat_arms_or, resolve_group_captures,
};
use mimoid_lang_common::cli::ModuleFrontend;
use mimoid_lang_common::escape;
use mimoid_lang_common::exact;
use mimoid_lang_common::infer::{RuntimeKind, TypeTable, is_determined, place_of};
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, case_expr, clean_sym, float_lit, if_else, int, let_in,
    make_con, make_module, prim, simple_fn, str_lit, throw_expr, try_catch, unit, var, while_loop,
};
use mimoid_lang_common::names::{
    ExportedName, LiteralValue, ModuleEntry, ModuleInterface, ModulePath, NameEnv, NameKind,
    TypeMemberExport, generated_symbol, qualified_symbol, symbol,
};
use mimoid_lang_common::peghs::{CstNode, PeghsGrammar, unknown_module, unsupported_declaration};
use mimoid_lang_common::types::Ty;
use mimoid_lang_common::utf16;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;

mod assign;
mod boxes;
mod choose;
mod classes;
mod collections;
mod computation;
mod culture;
mod exceptions;
mod format;
mod hash_set;
mod integer;
mod iterate;
mod lazy;
mod library;
mod objects;
mod operators;
mod regex;
mod scopes;
mod single;
mod string_format;
mod text;
mod type_names;
mod values;

use assign::{RecordLayout, record_layouts};
use choose::TypeFunctions;
use classes::{DISPOSE, Test};
pub(crate) use computation::has_only_elements;
use computation::{Body, Builder, has_comprehension, is_use};
use exceptions::{MATCH_FAILURE, raise};
pub(crate) use exceptions::{exception_name, exception_type};
use iterate::range_of;
pub(crate) use objects::class_path;
pub(crate) use operators::{operator_name, prefix_name};
use scopes::{FileNames, Meaning, Usage};
use type_names::pattern_case;
pub(crate) use type_names::{
    declared_key, plain_name, type_key, type_parameters, without_counts, written_key,
};
use values::TopValues;

pub(crate) const FSHARP_GRAMMAR: &str = include_str!("../grammar/FSharp.hpeg");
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
const TAG_EXCEPTION: u32 = 111;
const TAG_DECLARED: u32 = 112;
const TAG_DERIVED: u32 = 113;
const TAG_DISPOSABLE: u32 = 114;
const TAG_SEQ: u32 = 115;
const TAG_OBJECT: u32 = 116;
const TAG_CULTURE_INFO: u32 = 117;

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
pub(crate) const CORE_CHUNKS: [&str; 17] = [
    "__Errors",
    "Operators",
    "__Ref",
    "Option",
    "ValueOption",
    "Result",
    "__CoreList",
    "__Sequence",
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

/// The modules that call the functions of `__CoreList` and `__Sequence`.
const COLLECTION_CHUNKS: [&str; 9] = [
    "__Sequence",
    "List",
    "Array",
    "Seq",
    "String",
    "Map",
    "Set",
    "Async",
    "Builders",
];

pub(crate) fn fsharp_core_chunk_sources() -> &'static Vec<(String, String)> {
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
        let cst = library_trees().read_or_parse(name, src, &mut parse)?;
        let mut iface = collect_interface(Path::new(FSCORE_PATH), &cst, usize::MAX)?;
        // The table of names finds a name by its place in the order.
        for entry in &mut iface.modules {
            entry
                .names
                .sort_by(|a, b| (&a.name, &a.symbol).cmp(&(&b.name, &b.symbol)));
        }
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
    out.extend(["__Errors", "Operators"]);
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
    let is_reference = |t: &str| {
        ["ref", "contents", "Value"]
            .iter()
            .any(|w| contains_ident(t, w))
            || t == ":="
            || t.starts_with('!')
    };
    if tokens.iter().any(|(_, t)| is_reference(t)) {
        out.insert("__Ref");
    }
    if has_comprehension(cst) {
        out.extend(["Builders", "Array"]);
    }
    if out.contains("Builders") {
        out.insert("Async");
    }
    if tokens.iter().any(|(_, t)| t.contains('@')) {
        out.insert("List");
    }
    // A loop over a collection calls functions of the library that the source does not name.
    if tokens.iter().any(|(_, t)| *t == "for") {
        out.extend(["List", "Array", "String"]);
    }
    // `xs.Length` and `xs.[i]`
    if tokens.iter().any(|(_, t)| *t == "Length") || !cst.find_all("IndexArgs").is_empty() {
        out.insert("__CoreList");
    }
    if tokens.iter().any(|(_, t)| *t == "GetEnumerator") {
        out.insert("__Sequence");
    }
    if COLLECTION_CHUNKS.iter().any(|c| out.contains(c)) {
        out.extend(["__CoreList", "__Sequence"]);
    }
    out
}

/// Whether the file may make a lazy sequence: it names `seq`, or writes a range in braces. `Seq`
/// makes the others, and the library makes one only for these.
fn may_make_sequences(cst: &CstNode) -> bool {
    let tokens = cst.collect_tokens();
    let has = |text: &str| tokens.iter().any(|(_, t)| t.contains(text));
    let names_one = |t: &str| {
        ["seq", "Seq", "IEnumerable"]
            .iter()
            .any(|w| contains_ident(t, w))
    };
    tokens.iter().any(|(_, t)| names_one(t)) || has("..") && has("{")
}

/// The module without names in the environment of a program with `may_make_sequences`. No name of
/// a program has a space.
pub(crate) fn sequence_mark() -> ModulePath {
    ModulePath(vec!["lazy sequences".to_owned()])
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
            | FrontendExpr::MakeEffectWitness { .. } => {}
            FrontendExpr::Erased => {}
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

/// The character that .NET writes for a half of a surrogate pair without the other.
pub(crate) const LONE_SURROGATE: char = char::REPLACEMENT_CHARACTER;

const CROSS_INLINE_PREFIX: &str = "__mimoid_fs_cinl_";

fn encode_cross_inline_sym(sym: &str, arg_tys: &[Ty], expected_ret: Option<&Ty>) -> String {
    let mut parts: Vec<String> = arg_tys.iter().map(Ty::encode).collect();
    parts.push(expected_ret.map_or_else(String::new, Ty::encode));
    let payload = parts.join("\n");
    let mut hex = String::with_capacity(payload.len() * 2);
    for b in payload.as_bytes() {
        use std::fmt::Write;
        let _ = write!(hex, "{b:02x}");
    }
    format!("{CROSS_INLINE_PREFIX}{}_{sym}__{hex}", sym.len())
}

fn decode_cross_inline_sym(spec_sym: &str) -> Option<(String, Vec<Ty>, Option<Ty>)> {
    let rest = spec_sym.strip_prefix(CROSS_INLINE_PREFIX)?;
    let (len_str, after_len) = rest.split_once('_')?;
    let sym_len: usize = len_str.parse().ok()?;
    let sym = after_len.get(..sym_len)?.to_owned();
    let hex = after_len.get(sym_len..)?.strip_prefix("__")?;
    let (pairs, rem) = hex.as_bytes().as_chunks::<2>();
    if !rem.is_empty() {
        return None;
    }
    let mut bytes = Vec::with_capacity(pairs.len());
    for pair in pairs {
        let s = std::str::from_utf8(pair).ok()?;
        bytes.push(u8::from_str_radix(s, 16).ok()?);
    }
    let payload = String::from_utf8(bytes).ok()?;
    let mut parts: Vec<&str> = payload.split('\n').collect();
    let ret_str = parts.pop()?;
    let expected_ret = if ret_str.is_empty() {
        None
    } else {
        Some(Ty::decode(ret_str)?)
    };
    let arg_tys = parts
        .into_iter()
        .map(Ty::decode)
        .collect::<Option<Vec<Ty>>>()?;
    Some((sym, arg_tys, expected_ret))
}

/// Add what the program needs of `FSharp.Core`, and turn its strings into those of UTF-16 units
/// (ADR 0321).
pub fn compile_fsharp_library(
    sources: &[mimoid_lang_common::cli::SourceText],
    csts: &[CstNode],
    user_env: &NameEnv,
    mods: Vec<FrontendCoreModule>,
) -> Result<Vec<FrontendCoreModule>, String> {
    let mods = specialize_cross_file_inlines(sources, csts, user_env, mods)?;
    let mut mods = with_fsharp_core(user_env, mods)?;
    utf16::convert(&mut mods, "fsharp", LONE_SURROGATE);
    Ok(mods)
}

/// Materialize cross-file `let inline` specializations referenced across lowered modules (ADR 0470).
fn specialize_cross_file_inlines(
    sources: &[mimoid_lang_common::cli::SourceText],
    csts: &[CstNode],
    user_env: &NameEnv,
    mut mods: Vec<FrontendCoreModule>,
) -> Result<Vec<FrontendCoreModule>, String> {
    if sources.len() <= 1 || user_env.inference.needs.is_empty() {
        return Ok(mods);
    }
    let mut queue = Vec::new();
    for m in &mods {
        for f in &m.funcs {
            collect_expr_refs(&f.body, &mut queue);
        }
    }
    if !queue.iter().any(|s| s.starts_with(CROSS_INLINE_PREFIX)) {
        return Ok(mods);
    }

    let mut emitted: BTreeSet<String> = BTreeSet::new();
    let mut ctxs: BTreeMap<usize, LowerCtx> = BTreeMap::new();
    while let Some(spec_sym) = queue.pop() {
        if !spec_sym.starts_with(CROSS_INLINE_PREFIX) || !emitted.insert(spec_sym.clone()) {
            continue;
        }
        let Some((sym, arg_tys, expected_ret)) = decode_cross_inline_sym(&spec_sym) else {
            continue;
        };
        let Some(owner_idx) = user_env
            .inference
            .needs
            .get(&sym)
            .and_then(|v| v.first())
            .and_then(|s| s.parse::<usize>().ok())
        else {
            continue;
        };
        let Some(src) = sources.get(owner_idx) else {
            continue;
        };
        let ctx = match ctxs.entry(owner_idx) {
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => {
                let parsed;
                let cst = match csts.get(owner_idx) {
                    Some(c) => c,
                    None => {
                        parsed = parse(&src.text)?;
                        &parsed
                    }
                };
                let chunks = needed_fsharp_core_chunks_for_cst(cst);
                let full_env = with_fsharp_core_env_for_chunks(user_env, chunks.iter().copied())?;
                let scopes = file_scopes(&src.path, cst);
                let module = scopes
                    .first()
                    .map_or_else(|| module_path_from_path(&src.path), |s| s.path.clone());
                let mut ctx = LowerCtx::new(module, owner_idx, Rc::new(full_env.clone()));
                ctx.file = src.path.display().to_string();
                for c in &mods[owner_idx].ctors {
                    ctx.ctors
                        .borrow_mut()
                        .register_fixed(c.name.clone(), c.tag, c.arity);
                }
                ctx.gen_sym_prefix = "cinl_".to_owned();
                ctx.fresh =
                    Fresh::with_prefix(generated_symbol(&ctx.module_path, owner_idx, "cinl_"));
                let chunks_vec: Vec<&'static str> = chunks.iter().copied().collect();
                ctx.inline_typeck = Some(Rc::new(crate::typeck::inline_typeck_for(
                    sources,
                    user_env,
                    owner_idx,
                    cst,
                    &full_env,
                    &chunks_vec,
                )));
                ctx.declare_file(&scopes);
                ctx.collect_inline_defs_in_scopes(&scopes)?;
                e.insert(ctx)
            }
        };
        let prev_funcs = ctx.funcs.borrow().len();
        let prev_tfs = ctx.type_functions.borrow().funcs.len();
        ctx.materialize_cross_inline(&spec_sym, &sym, &arg_tys, expected_ret.as_ref())?;
        for f in &ctx.funcs.borrow()[prev_funcs..] {
            collect_expr_refs(&f.body, &mut queue);
        }
        for f in &ctx.type_functions.borrow().funcs[prev_tfs..] {
            collect_expr_refs(&f.body, &mut queue);
        }
    }

    for (owner_idx, ctx) in ctxs {
        mods[owner_idx].ctors = ctx.ctors.borrow().clone().into_frontend_ctors();
        mods[owner_idx].funcs.extend(ctx.funcs.take());
        mods[owner_idx]
            .funcs
            .append(&mut ctx.type_functions.borrow_mut().funcs);
    }
    Ok(mods)
}

/// Compile missing `FSharp.Core` modules from embedded source and append reachable functions
/// (ADR 0079).
fn with_fsharp_core(
    user_env: &NameEnv,
    mut mods: Vec<FrontendCoreModule>,
) -> Result<Vec<FrontendCoreModule>, String> {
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
        for chunk in CORE_CHUNKS {
            let module = format!("{}__", symbol([chunk]));
            if sym.starts_with(&module) {
                needed_chunks.insert(chunk);
            }
        }
    }
    if needed_chunks.contains("Builders") {
        needed_chunks.insert("Async");
    }
    if COLLECTION_CHUNKS.iter().any(|c| needed_chunks.contains(c)) {
        needed_chunks.extend(["__CoreList", "__Sequence"]);
    }
    if needed_chunks.is_empty() {
        return Ok(mods);
    }
    needed_chunks.extend(["__Errors", "Operators"]);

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
        // The offsets of the names are those of one part of the library.
        ctx.file_names = Rc::default();
        ctx.declare_file(&scopes);
        for scope in &scopes {
            if scope.path.0.is_empty() {
                for d in &scope.decls {
                    if let Some((name, inner, _)) = nested_module(d) {
                        let sub_path = scope.path.child(&name);
                        if !user_env.has_module(&sub_path) {
                            ctx.lower_module(sub_path, &inner, false, false)?;
                        }
                    }
                }
            } else if !user_env.has_module(&scope.path) {
                ctx.lower_module(scope.path.clone(), &scope.decls, false, false)?;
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
            scope.namespace_len,
            &scope.decls,
            scope.auto_open,
            is_sig,
            input_index,
            &mut modules,
        );
    }
    if path != Path::new(FSCORE_PATH) && may_make_sequences(cst) {
        modules.push(ModuleEntry::new(sequence_mark(), Vec::new()));
    }
    if path != Path::new(FSCORE_PATH) {
        let object = boxes::may_make_objects(cst).then(boxes::object_mark);
        let marks = iterate::number_marks(cst).into_iter().chain(object);
        modules.extend(marks.map(|mark| ModuleEntry::new(mark, Vec::new())));
    }
    Ok(ModuleInterface {
        input_index,
        modules,
    })
}

/// Push the entry of the module `module` with `decls`, then those of its nested modules.
fn collect_module(
    module: &ModulePath,
    namespace_len: usize,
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
                namespace_len,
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
    ctx.namespace_len = namespace_len;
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
                mutable: record.mutable[index],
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
            namespace_len,
            &inner,
            inner_auto_open,
            false,
            input_index,
            out,
        );
    }
}

fn is_dictionary_expr(e: &TypedExpr) -> bool {
    e.ty.as_ref().and_then(dictionary_args).is_some()
        || matches!(
            e.type_name.as_deref(),
            Some(crate::typeck::DICTIONARY | crate::typeck::IDICTIONARY)
        )
}

pub fn compile_source(
    path: &Path,
    cst: &CstNode,
    input_index: usize,
    is_entry: bool,
    env: &NameEnv,
) -> Result<FrontendCoreModule, String> {
    lower_source(path, cst, input_index, is_entry, env).map_err(|why| without_counts(&why))
}

fn lower_source(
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
    let full_env = with_fsharp_core_env_for_chunks(env, chunks.iter().copied())?;
    let scopes = file_scopes(path, cst);
    let module = scopes
        .first()
        .map_or_else(|| module_path_from_path(path), |s| s.path.clone());
    let mut ctx = LowerCtx::new(module, input_index, Rc::new(full_env.clone()));
    ctx.file = path.display().to_string();
    let table = ctx.env.inference.tables.get(input_index);
    if let Some(error) = table.and_then(|table| table.errors.first()) {
        return Err(error.clone());
    }
    let chunks_vec: Vec<&'static str> = chunks.iter().copied().collect();
    if cst
        .find_all("Binding")
        .iter()
        .any(|b| b.has_token("inline"))
    {
        ctx.inline_typeck = Some(Rc::new(InlineTypeck::new(
            path,
            cst,
            input_index,
            &full_env,
            &chunks_vec,
        )));
    }
    ctx.lower_file(cst, &scopes, is_entry)?;
    let ctors = ctx.ctors.borrow().clone();
    let mut funcs = ctx.funcs.take();
    funcs.append(&mut ctx.type_functions.borrow_mut().funcs);
    let mut module = make_module("fsharp", ctors, funcs);
    module.cafs = ctx.values.into_cafs();
    lazy::add_origin(&mut module);
    if module.funcs.iter().any(|f| f.name == "mimoid_entry") {
        module.host_effects.push(exceptions::write_effect());
    }
    Ok(module)
}

/// A top-level namespace or module of a file and its declarations (ADR 0056).
pub(crate) struct FileScope<'a> {
    pub(crate) path: ModulePath,
    pub(crate) decls: Vec<&'a CstNode>,
    auto_open: bool,
    pub(crate) is_rec: bool,
    pub(crate) namespace_len: usize,
}

/// The variable that holds the exception that a handler took. No name of a program has a space.
const CAUGHT: &str = "caught exception";

/// The namespaces of a file (`namespace global` is the root path), its `module A.B` header,
/// or, for a file with neither, the implicit module of the capitalized file stem (ADR 0056).
pub(crate) fn file_scopes<'a>(path: &Path, root: &'a CstNode) -> Vec<FileScope<'a>> {
    let Some(fb) = root.child_rule("FileBody") else {
        return Vec::new();
    };
    fb.children
        .iter()
        .filter(|c| !c.is_token)
        .filter_map(|c| {
            let scope = match c.kind.as_str() {
                "Namespace" => Some(FileScope {
                    path: c
                        .child_rule("LongIdent")
                        .map(long_ident_path)
                        .unwrap_or_default(),
                    decls: decls_of(c),
                    auto_open: false,
                    is_rec: c.has_token("rec"),
                    namespace_len: usize::MAX,
                }),
                "NamedModule" => Some(FileScope {
                    path: c
                        .child_rule("LongIdent")
                        .map_or_else(|| module_path_from_path(path), long_ident_path),
                    decls: decls_of(c),
                    auto_open: has_attribute(c, "AutoOpen"),
                    is_rec: c.has_token("rec"),
                    namespace_len: 0,
                }),
                "ModuleDeclsAt" => Some(FileScope {
                    path: module_path_from_path(path),
                    decls: c.child_rules("ModuleDecl"),
                    auto_open: false,
                    is_rec: false,
                    namespace_len: 0,
                }),
                _ => None,
            };
            scope.map(|scope: FileScope| {
                let names = scope.path.0.len();
                // The last name of a header `module A.B` is that of the module.
                let namespace_len = if scope.namespace_len == 0 {
                    names.saturating_sub(1)
                } else {
                    names
                };
                FileScope {
                    namespace_len,
                    ..scope
                }
            })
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

/// `call` applied to the arguments `rest` that its own parameters leave, when it returns a
/// function.
fn apply_result(call: TypedExpr, rest: Vec<TypedExpr>) -> TypedExpr {
    if rest.is_empty() {
        return call;
    }
    let rest = rest.into_iter().map(|a| a.expr).collect();
    TypedExpr::scalar(mimoid_lang_common::ir::call_closure(call.expr, rest))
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
    node.child_rule("Attributes")
        .is_some_and(|attrs| has_attribute_in(attrs, name))
}

/// Whether the node `attrs` of attributes has `name`.
fn has_attribute_in(attrs: &CstNode, name: &str) -> bool {
    attrs.find_all("Attribute").iter().any(|a| {
        a.child_rule("LongIdentNoSp").is_some_and(|li| {
            let text = li.collect_text();
            let last = text.trim().rsplit('.').next().unwrap_or_default();
            last == name || last.strip_suffix("Attribute") == Some(name)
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

/// A module abbreviation `module M = A.B`: its alias name and target module path.
pub(crate) fn module_abbrev(d: &CstNode) -> Option<(String, Vec<String>)> {
    let mda = d
        .child_rule("ModuleDeclCore")?
        .child_rule("ModuleDefn")?
        .child_rule("ModuleDefnAt")?;
    let name = mda.child_rule("IdentTok")?.collect_text().trim().to_owned();
    let body = mda.child_rule("ModuleBody")?;
    let decls = decls_of(body);
    let target = if let Some(li) = body.child_rule("LongIdent") {
        li.collect_text()
    } else if let [only] = decls.as_slice()
        && let Some(si) = only
            .child_rule("ModuleDeclCore")
            .and_then(|c| c.child_rule("SeqItem"))
        && is_dotted_name(si.collect_text().trim())
    {
        si.collect_text()
    } else {
        return None;
    };
    let path: Vec<String> = target
        .split('.')
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty())
        .collect();
    (!path.is_empty()).then_some((name, path))
}

/// Whether the nested module `d` has `rec`.
pub(crate) fn is_rec_module(d: &CstNode) -> bool {
    d.child_rule("ModuleDeclCore")
        .and_then(|core| core.child_rule("ModuleDefn"))
        .and_then(|m| m.child_rule("ModuleDefnAt"))
        .is_some_and(|m| m.has_token("rec"))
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

/// The text of `node` in an error. That of a long expression is cut.
fn shown_text(node: &CstNode) -> String {
    let text = source_text(node);
    let mut chars = text.trim().chars();
    let shown: String = chars.by_ref().take(MAX_SHOWN).collect();
    let more = if chars.next().is_some() { "..." } else { "" };
    shown + more
}

/// The error for an expression that has no lowering.
fn unsupported_expression(node: &CstNode) -> String {
    let why = format!("unsupported expression `{}`", shown_text(node));
    error_at(node, &why)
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

/// The exception of a `match` or a binding whose patterns do not take the value.
fn incomplete_match() -> FrontendExpr {
    let message = str_lit("The match cases were incomplete");
    raise(MATCH_FAILURE, message)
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
    InlineVal(TypedExpr),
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

/// The symbol, the tag and the number of fields of a case.
type Case = (String, u32, usize);

#[derive(Debug, Clone)]
pub(crate) struct RecordDef {
    pub(crate) name: String,
    pub(crate) ctor: String,
    pub(crate) tag: u32,
    pub(crate) fields: Vec<String>,
    /// Which of `fields` are `mutable`. Such a field holds a cell, except in a structure
    /// (ADR 0316).
    pub(crate) mutable: Vec<bool>,
    /// The type or its representation is `private`.
    private: bool,
    /// The place of the declaration in the file, or 0 for another file.
    pub(crate) start: usize,
}

#[derive(Debug, Clone, Default)]
struct TypeMemberInfo {
    type_name: String,
    ctor_sym: Option<String>,
    ctor_tag: Option<u32>,
    ctor_fields: Vec<(String, bool)>,
    ctor_arity: usize,
    /// The number of fields of a value. `ctor_fields` has only those of a type of this file.
    field_count: usize,
    is_struct: bool,
    methods: BTreeMap<String, (String, usize, bool, bool)>,
    vtable_sym: Option<String>,
    vtable_tag: Option<u32>,
    vtable_slots: Vec<String>,
    interface_parents: Vec<String>,
    is_interface: bool,
    base: Option<String>,
    /// The name that .NET gives a class. It is empty for the other types.
    runtime_name: String,
}

/// An item of a type definition that the constructor runs, in the order of the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CtorItem {
    Let,
    Do,
    /// `member val N = e`
    Property,
}

/// What the constructor does after its items.
type CtorTail<'a> = Box<
    dyn FnOnce(
            &mut LowerCtx,
            &BTreeMap<String, Binding>,
            &BTreeSet<String>,
        ) -> Result<TypedExpr, String>
        + 'a,
>;

impl TypeMemberInfo {
    fn is_class(&self) -> bool {
        !self.runtime_name.is_empty()
    }

    fn to_export(&self) -> TypeMemberExport {
        let mut methods = self.methods.clone();
        for (index, parent) in self.interface_parents.iter().enumerate() {
            methods.insert(
                format!("#interface:{index:08}"),
                (parent.clone(), 0, false, false),
            );
        }
        TypeMemberExport {
            type_name: self.type_name.clone(),
            ctor_sym: self.ctor_sym.clone(),
            ctor_tag: self.ctor_tag,
            ctor_arity: self.ctor_arity,
            field_count: self.field_count,
            is_struct: self.is_struct,
            methods,
            vtable_sym: self.vtable_sym.clone(),
            vtable_tag: self.vtable_tag,
            vtable_slots: self.vtable_slots.clone(),
            base: self.base.clone(),
            runtime_name: self.runtime_name.clone(),
        }
    }

    fn from_export(e: &TypeMemberExport) -> Self {
        let mut methods = e.methods.clone();
        let mut interface_parents = Vec::new();
        methods.retain(|name, entry| {
            if name.starts_with("#interface:") {
                interface_parents.push(entry.0.clone());
                false
            } else {
                true
            }
        });
        Self {
            type_name: e.type_name.clone(),
            ctor_sym: e.ctor_sym.clone(),
            ctor_tag: e.ctor_tag,
            ctor_fields: Vec::new(),
            ctor_arity: e.ctor_arity,
            field_count: e.field_count,
            is_struct: e.is_struct,
            methods,
            vtable_sym: e.vtable_sym.clone(),
            vtable_tag: e.vtable_tag,
            vtable_slots: e.vtable_slots.clone(),
            interface_parents,
            is_interface: e.vtable_sym.is_some() && e.ctor_sym.is_none(),
            base: e.base.clone(),
            runtime_name: e.runtime_name.clone(),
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

/// How an active pattern returns its matched payload (ADR 0063).
#[derive(Debug, Clone)]
pub(crate) enum ActiveKind {
    /// A case constructor of a multi-case complete active pattern `(|A|B|)`.
    Choice {
        ctor: String,
        tag: u32,
        arity: usize,
    },
    /// A partial active pattern `(|A|_|)` returning `Some` or `None`.
    Partial,
    /// A single-case complete active pattern `(|A|)` returning the payload directly.
    Single,
}

/// A case of an active pattern of this module (ADR 0063).
#[derive(Debug, Clone)]
pub(crate) struct ActiveCase {
    /// The symbol of the function that the `let (|A|B|) x = ...` defines.
    pub(crate) fn_sym: String,
    /// The parameters of the function; the last is the value that is matched.
    pub(crate) params: usize,
    /// How this case's result is wrapped.
    pub(crate) kind: ActiveKind,
}

/// The clauses of a match that are compiled together (ADR 0063): ordinary patterns over the
/// matched value, or the cases of one active pattern over the value its function returns.
struct ClauseGroup<'a> {
    /// The function and its arguments before the matched value.
    active: Option<(String, Vec<FrontendExpr>)>,
    clauses: Vec<(Pat, &'a CstNode)>,
}

#[derive(Clone)]
struct NestedActive {
    placeholder: String,
    fn_sym: String,
    caps: Vec<FrontendExpr>,
    args: Vec<FrontendExpr>,
    result_pat: Pat,
}

enum ClauseStep<'a> {
    Group(ClauseGroup<'a>),
    Nested {
        outer_pat: Pat,
        nested: Vec<NestedActive>,
        cl: &'a CstNode,
    },
}

struct PatExtract<'a, 'b> {
    env: &'a BTreeMap<String, Binding>,
    nested: &'b mut Vec<NestedActive>,
}

type PreparedParams = (Vec<String>, Vec<(String, Pat)>);

/// The names of the module around a nested one.
pub(crate) struct SavedNames {
    path: ModulePath,
    fns: BTreeSet<String>,
    ctors: BTreeMap<String, (String, u32, usize)>,
    private: BTreeSet<String>,
    is_rec: bool,
    records: Vec<RecordDef>,
    accessors: BTreeMap<String, Vec<(String, u32, usize, usize)>>,
    literals: BTreeMap<String, LiteralValue>,
    type_infos: BTreeMap<String, TypeMemberInfo>,
    opens: usize,
}

type InlineKey = (String, Vec<Ty>, Option<Ty>);
type InlineSpecMap = BTreeMap<InlineKey, (String, Ty)>;

#[derive(Clone)]
struct InlineDef {
    binding: CstNode,
    module_path: ModulePath,
    namespace_len: usize,
    opens: Vec<ModulePath>,
    arity: usize,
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
    /// The names that the modules of this file declare, and where their scopes start (ADR 0325).
    pub(crate) file_names: Rc<FileNames>,
    /// The end of the declaration that is read. The later ones are not in scope.
    pub(crate) here: usize,
    /// Record definitions indexed by record name + field accessors
    pub(crate) records: Vec<RecordDef>,
    field_accessors: BTreeMap<String, Vec<(String, u32, usize, usize)>>,
    /// Return float metadata for known module functions
    fn_ret_float: BTreeMap<String, bool>,
    /// Parameter count for known functions (excluding lifted closure captures)
    fn_arities: BTreeMap<String, usize>,
    /// Literal constant values (`enum` cases and `[<Literal>]`) of this module (ADR 0080).
    literals: BTreeMap<String, LiteralValue>,
    /// Type constructors, methods, properties, and interface vtables of this module (ADR 0080).
    type_infos: BTreeMap<String, TypeMemberInfo>,
    /// Return type names of functions/values (`fn_sym -> type_name`) (ADR 0080).
    fn_ret_type: BTreeMap<String, String>,
    /// The values of this file that are computed once, and its `do` (ADR 0316).
    values: TopValues,
    pub(crate) module_path: ModulePath,
    /// The number of the names of `module_path` that are namespaces.
    pub(crate) namespace_len: usize,
    input_index: usize,
    /// Top-level functions and values of this module.
    module_fns: BTreeSet<String>,
    /// Names of this module that are not visible from other modules (`private`).
    private_names: BTreeSet<String>,
    /// The records of all inputs with a `mutable` field, by the symbol of the constructor.
    layouts: Rc<BTreeMap<String, RecordLayout>>,
    entry_target: Option<String>,
    /// Names of all inputs (ADR 0052).
    env: Rc<NameEnv>,
    /// Modules and namespaces brought in by `open`, in order; a later one shadows an earlier
    /// one.
    pub(crate) opens: Vec<ModulePath>,
    /// True when compiling the embedded `FSharpCore.fs` library (enables `__mimoid_*` primitives).
    is_stdlib_unit: bool,
    /// The path of the input, for the messages of a program that stops.
    file: String,
    /// The first error raised while lowering a match arm or guard, whose callbacks cannot
    /// return one.
    error: Rc<RefCell<Option<String>>>,
    /// Top-level `let inline` functions with simple identifier params for call-site specialization.
    inline_fns: BTreeMap<String, (Vec<String>, CstNode)>,
    /// All top-level `let inline` bindings for `typeck`-guided monomorphization (ADR 0470).
    inline_defs: BTreeMap<String, InlineDef>,
    /// Memoized monomorphized inline functions: `(origin_sym, arg_tys) -> (spec_sym, ret_ty)`.
    inline_specs: Rc<RefCell<InlineSpecMap>>,
    /// Currently expanding inline specializations (cycle guard).
    inline_active: Rc<RefCell<BTreeSet<InlineKey>>>,
    /// Active specialized `TypeTable` while lowering a monomorphized `let inline` body.
    table_override: Option<Rc<TypeTable>>,
    /// Cached `typeck` context for specializing `let inline` functions in this file.
    inline_typeck: Option<Rc<InlineTypeck>>,
    inline_depth: usize,
    /// Type abbreviations mapping a local type alias name to its target path.
    type_abbrevs: BTreeMap<String, Vec<String>>,
    /// Prefix added to generated symbols (used during cross-file inline specialization).
    gen_sym_prefix: String,
    /// True while lowering method or primary-constructor parameter patterns (`?opt` allowed).
    in_method_params: bool,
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
        ctors.register_fixed("_Exception", TAG_EXCEPTION, 2);
        ctors.register_fixed("_Declared", TAG_DECLARED, 3);
        ctors.register_fixed("_Derived", TAG_DERIVED, 2);
        ctors.register_fixed("_Disposable", TAG_DISPOSABLE, 1);
        ctors.register_fixed("_Seq", TAG_SEQ, 2);
        ctors.register_fixed("_CultureInfo", TAG_CULTURE_INFO, 0);

        Self {
            ctors: Rc::new(RefCell::new(ctors)),
            funcs: Rc::new(RefCell::new(Vec::new())),
            runtime: Rc::default(),
            type_functions: Rc::default(),
            fresh: Fresh::with_prefix(generated_symbol(&module_path, input_index, "")),
            known_ctors: BTreeMap::new(),
            file_names: Rc::default(),
            here: usize::MAX,
            records: Vec::new(),
            field_accessors: BTreeMap::new(),
            fn_ret_float: BTreeMap::new(),
            fn_arities: BTreeMap::new(),
            literals: BTreeMap::new(),
            type_infos: BTreeMap::new(),
            fn_ret_type: BTreeMap::new(),
            values: TopValues::default(),
            module_path,
            namespace_len: 0,
            input_index,
            module_fns: BTreeSet::new(),
            private_names: BTreeSet::new(),
            layouts: Rc::new(record_layouts(&env)),
            entry_target: None,
            env,
            opens: Vec::new(),
            is_stdlib_unit: false,
            file: String::new(),
            error: Rc::new(RefCell::new(None)),
            inline_fns: BTreeMap::new(),
            inline_defs: BTreeMap::new(),
            inline_specs: Rc::default(),
            inline_active: Rc::default(),
            table_override: None,
            inline_typeck: None,
            inline_depth: 0,
            type_abbrevs: BTreeMap::new(),
            gen_sym_prefix: String::new(),
            in_method_params: false,
        }
    }

    /// The symbol of a top-level definition of this module, or of the member `m` of a type
    /// `T`, whose name is `T.m` (ADR 0052).
    pub(crate) fn top_sym(&self, name: &str) -> String {
        if let Some(value) = name.strip_suffix(values::SETTER) {
            return values::setter_symbol(&self.top_sym(value));
        }
        match name.split_once('.') {
            Some((ty, member)) if name.starts_with(|c: char| c == '_' || c.is_alphabetic()) => {
                qualified_symbol(&self.module_path.child(ty), member)
            }
            _ => qualified_symbol(&self.module_path, name),
        }
    }

    /// The symbol of a name the lowering generates (ADR 0052).
    fn gen_sym(&self, name: &str) -> String {
        generated_symbol(
            &self.module_path,
            self.input_index,
            &format!("{}{name}", self.gen_sym_prefix),
        )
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
        self.declare_file(scopes);
        for scope in scopes {
            self.namespace_len = scope.namespace_len;
            self.lower_module(scope.path.clone(), &scope.decls, scope.is_rec, is_entry)?;
        }
        let init = self.define_init(is_entry && self.entry_target.is_none());
        if is_entry {
            let target = self.entry_target.clone();
            let main = target.map_or_else(|| int(0), |target| app(target, Vec::new()));
            // The file with the entry point is computed when the program starts.
            let main = match init {
                Some(init) => let_in("_init", app(init, Vec::new()), main),
                None => main,
            };
            let entry = exceptions::entry("mimoid_entry", main);
            self.funcs.borrow_mut().push(entry);
        }
        Ok(())
    }

    /// Lower the namespace or module `path` with `decls` (ADR 0056).
    fn lower_module(
        &mut self,
        path: ModulePath,
        decls: &[&CstNode],
        is_rec: bool,
        is_entry: bool,
    ) -> Result<(), String> {
        let saved = self.enter_module(path, decls, is_rec);
        let res = self.lower_decls(decls, is_entry);
        self.leave_module(saved);
        res
    }

    /// Make the namespace or module `path` with `decls` the current one (ADR 0056). Its names,
    /// union cases and `open`s end with [`LowerCtx::leave_module`]; those of the enclosing
    /// modules stay visible through the name environment.
    pub(crate) fn enter_module(
        &mut self,
        path: ModulePath,
        decls: &[&CstNode],
        is_rec: bool,
    ) -> SavedNames {
        self.close_modules(&path);
        let saved = SavedNames {
            path: std::mem::replace(&mut self.module_path, path),
            fns: std::mem::take(&mut self.module_fns),
            ctors: std::mem::take(&mut self.known_ctors),
            private: std::mem::take(&mut self.private_names),
            is_rec: self.set_rec(is_rec),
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
        self.set_rec(saved.is_rec);
        self.records = saved.records;
        self.field_accessors = saved.accessors;
        self.literals = saved.literals;
        self.type_infos = saved.type_infos;
        self.opens.truncate(saved.opens);
    }

    /// Pass 2: lower bindings, type constructors/members, and top-level `do` (ADR 0051, ADR 0080).
    fn lower_decls(&mut self, decls: &[&CstNode], is_entry: bool) -> Result<(), String> {
        for d in decls {
            self.here = d.span.end.offset;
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
                        let is_rec = self.is_rec() || is_rec_module(d);
                        self.lower_module(path, &inner, is_rec, is_entry)?;
                    }
                    None => match module_abbrev(d) {
                        Some((alias, target)) => {
                            let resolved = self
                                .resolve_module_ref(&target, false)
                                .ok_or_else(|| unknown_module(item, &target.join(".")))?;
                            self.declare_module_abbrev(&alias, d.span.end.offset, resolved);
                        }
                        None => return Err(unsupported_declaration(item)),
                    },
                },
                "LetDecl" => {
                    let la = item
                        .child_rule("LetAt")
                        .ok_or_else(|| unsupported_declaration(item))?;
                    // The end of the program would dispose of the value.
                    if la.child_rules("LetKw").iter().any(|k| is_use(k)) {
                        return Err(unsupported_expression(la));
                    }
                    let has_entry_attr = has_attribute(d, "EntryPoint");
                    for b in la.child_rules("Binding") {
                        self.lower_top_binding(b, is_entry, has_entry_attr)?;
                    }
                }
                "ExceptionDefn" => self.lower_exception_defn(item)?,
                "SeqItem" => {
                    let (env, scope) = (BTreeMap::new(), BTreeSet::new());
                    let block = item.child_rule("BlockAt");
                    let effect = match (item.child_rule("LetAt"), block) {
                        (None, Some(block)) if item.has_token("do") => {
                            self.lower_block_at(block, &env, &scope)?
                        }
                        (Some(_), Some(_)) => self.lower_seq_items(&[item], &env, &scope)?,
                        _ if is_expression(item) => self.lower_seq_items(&[item], &env, &scope)?,
                        _ => return Err(unsupported_declaration(item)),
                    };
                    self.run_once(effect.expr);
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
                    let structures = structures(d, tds);
                    for (td, is_struct) in tds.find_all("TypeDefn").into_iter().zip(structures) {
                        self.register_type_defn(td, is_struct, tds.span.start.offset);
                    }
                } else if let Some(ed) = core.child_rule("ExceptionDefn") {
                    self.register_exception(ed);
                } else if let Some(ld) = core.child_rule("LetDecl")
                    && let Some(la) = ld.child_rule("LetAt")
                {
                    let is_recursive = la.has_token("rec");
                    for b in la.child_rules("Binding") {
                        let (start, end) = place_of(b);
                        let from = if is_recursive { start } else { end };
                        if is_pattern_binding(b) {
                            self.register_pattern(b, from);
                        } else if let Some((fname, params, ret_f, _)) = parse_binding_head(b) {
                            let mut literal = None;
                            if (decl_literal || has_attribute(b, "Literal"))
                                && params.is_empty()
                                && let Some(blk) = b.child_rule("Block")
                            {
                                let lit = eval_literal_block(blk).unwrap_or(LiteralValue::Unknown);
                                self.literals.insert(fname.clone(), lit.clone());
                                literal = Some(lit);
                            }
                            if is_private(b) {
                                self.private_names.insert(fname.clone());
                            }
                            self.module_fns.insert(fname.clone());
                            if params.is_empty() && b.has_token("mutable") {
                                self.register_value_setter(&fname);
                            }
                            let sym = self.top_sym(&fname);
                            self.declare(&fname, from, start, Meaning::Value(literal));
                            self.fn_ret_float.insert(sym.clone(), ret_f);
                            self.fn_arities.insert(sym.clone(), params.len());
                            if let Some(rty) = infer_binding_ret_type(b) {
                                self.fn_ret_type.insert(sym.clone(), rty);
                            }
                            if binding_active_pattern(b).is_some() {
                                self.register_active_pattern(b, from, sym, params.len());
                            }
                        }
                    }
                }
            }
        }
    }

    /// `let (|A|B|) x = ...` (ADR 0063): `A` and `B` are the constructors of a type of this
    /// definition, private to the module. A case takes one field when the body applies it
    /// to an argument. The cases of `let (|A|_|) x = ...` stand for `Some`, and a single-case
    /// total active pattern `let (|A|) x = ...` returns its payload directly.
    fn register_active_pattern(&mut self, b: &CstNode, from: usize, fn_sym: String, params: usize) {
        let Some((cases, partial)) = binding_active_pattern(b) else {
            return;
        };
        let (start, end) = place_of(b);
        let single = !partial && cases.len() == 1;
        for case in cases {
            let kind = if partial {
                ActiveKind::Partial
            } else if single {
                ActiveKind::Single
            } else {
                let sym = self.top_sym(&case);
                let arity = usize::from(
                    b.child_rule("Block")
                        .is_some_and(|blk| applies_name(blk, &case)),
                );
                let tag = self.ctors.borrow_mut().get_or_register(&sym, arity);
                self.known_ctors
                    .insert(case.clone(), (sym.clone(), tag, arity));
                self.private_names.insert(case.clone());
                ActiveKind::Choice {
                    ctor: sym,
                    tag,
                    arity,
                }
            };
            let active = ActiveCase {
                fn_sym: fn_sym.clone(),
                params,
                kind,
            };
            let meaning = Meaning::Active { case: active, end };
            self.declare(&case, from, start, meaning);
        }
    }

    fn register_type_defn(&mut self, td: &CstNode, is_struct: bool, start: usize) {
        let Some(tname_n) = td.child_rule("TypeName") else {
            return;
        };
        let Some(tname) = declared_key(tname_n) else {
            return;
        };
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
                            let name = format!("{tname}.{}", cname_tok.text);
                            let place = uc.span.start.offset;
                            self.declare(&name, start, place, Meaning::Constant(lit.clone()));
                            self.literals.insert(name, lit);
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
                        let sym = self.top_sym(&format!("{tname}.{cname}"));
                        let tag = self.ctors.borrow_mut().get_or_register(&sym, arity);
                        let entry = (sym, tag, arity);
                        let of_pattern = pattern_case(plain_name(&tname), &cname);
                        let names = [cname.clone(), format!("{tname}.{cname}"), of_pattern];
                        for name in names {
                            if repr_private || is_private(uc) {
                                self.private_names.insert(name.clone());
                            }
                            let place = uc.span.start.offset;
                            self.declare_case(name, start, place, entry.clone());
                        }
                    }
                }
            } else if let Some(ty_node) = tr.child_rule("Type")
                && !tr.has_token("delegate")
            {
                let target: Vec<String> = ty_node
                    .collect_text()
                    .split('.')
                    .map(|p| p.trim().to_owned())
                    .filter(|p| !p.is_empty())
                    .collect();
                if !target.is_empty()
                    && target
                        .iter()
                        .all(|s| s.chars().all(|c| c.is_alphanumeric() || c == '_'))
                {
                    self.type_abbrevs.insert(tname.clone(), target);
                }
            } else if let Some(rr) = tr.child_rule("RecordRepr")
                && let Some(rfa) = rr.child_rule("RecordFieldsAt")
            {
                is_enum_or_union_or_record = true;
                let mut fnames = Vec::new();
                let mut mutable = Vec::new();
                for rf in rfa.child_rules("RecordField") {
                    if let Some(tok) = find_first_token_kind(rf, "IdentText") {
                        fnames.push(tok.text.clone());
                        mutable.push(rf.has_token("mutable"));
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
                    mutable,
                    private: repr_private,
                    start,
                });
                let ti = self.type_infos.entry(tname.clone()).or_default();
                ti.type_name = tname.clone();
                ti.ctor_sym = Some(ctor);
                ti.ctor_tag = Some(tag);
                ti.ctor_fields = fields_mut;
                ti.field_count = arity;
                ti.is_struct = is_struct;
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

        let interface_parents = member_defns
            .iter()
            .filter_map(|md| {
                let inherit = md.child_rule("MemberCore")?.child_rule("InheritClause")?;
                if inherit.child_rule("Atomic").is_some() {
                    return None;
                }
                Some(inherit.child_rule("Type")?.collect_text())
            })
            .collect::<Vec<_>>();
        if (has_abstract || !interface_parents.is_empty())
            && !has_primary_ctor
            && !has_concrete_body
        {
            info.is_interface = true;
            info.interface_parents = interface_parents;
            let vsym = self.top_sym(&format!("__VTable_{tname}"));
            let mut slots = Vec::new();
            for md in &member_defns {
                if let Some(mc) = md.child_rule("MemberCore")
                    && let Some(asig) = mc.child_rule("AbstractSig")
                    && let Some(io) = asig.child_rule("IdentOrOp")
                {
                    let mname = io.collect_text().trim().to_owned();
                    let getter = asig
                        .child_rule("TypeWithConstraints")
                        .and_then(|t| t.child_rule("Type"))
                        .is_some_and(|t| !t.has_token("->"));
                    info.methods
                        .insert(mname.clone(), (String::new(), 0, getter, false));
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
                if let Some((name, has_set, _)) = md.child_rule("MemberCore").and_then(own_storage)
                {
                    fields.push((storage_name(&name), has_set));
                }
            }
            let ctor_sym = self.top_sym(&tname);
            let ctor_tag = self
                .ctors
                .borrow_mut()
                .get_or_register(&ctor_sym, fields.len());
            info.ctor_sym = Some(ctor_sym.clone());
            info.ctor_tag = Some(ctor_tag);
            info.field_count = fields.len();
            info.ctor_fields = fields;
            info.is_struct = is_struct;
            info.ctor_arity = ctor_arity;
            info.runtime_name = self.runtime_name(&tname);
            info.base = member_defns
                .iter()
                .find_map(|md| md.child_rule("MemberCore")?.child_rule("InheritClause"))
                .and_then(|clause| Some(clause.child_rule("Type")?.collect_text()));
            self.module_fns.insert(tname.clone());
            self.fn_arities.insert(ctor_sym.clone(), ctor_arity);
            if let Some(specs) = td
                .child_rule("PrimaryCtor")
                .and_then(extract_primary_ctor_param_specs)
                && !specs.is_empty()
            {
                self.fn_ret_type
                    .insert(param_specs_key(&ctor_sym), encode_param_specs(&specs));
            }
            self.fn_ret_type.insert(ctor_sym, tname.clone());
        }

        let mut overload_counts: BTreeMap<String, usize> = BTreeMap::new();
        for md in &member_defns {
            let Some(mc) = md.child_rule("MemberCore") else {
                continue;
            };
            if info.is_class() && disposal(mc).is_some() {
                let symbol = self.top_sym(&format!("{tname}.IDisposable.Dispose"));
                self.fn_arities.insert(symbol.clone(), 2);
                let entry = (symbol, 1, false, false);
                info.methods.insert(DISPOSE.to_owned(), entry);
                continue;
            }
            if info.is_class()
                && let Some((interface, members)) = interface_implementation(mc)
            {
                info.interface_parents.push(interface.clone());
                for binding in members {
                    let Some(parsed) = parse_member_binding_head(binding, false) else {
                        continue;
                    };
                    let key = format!("{interface}.{}", parsed.mname);
                    let symbol = self.top_sym(&format!("{tname}.{key}"));
                    info.methods
                        .insert(key, (symbol, parsed.extra_arity, parsed.is_prop, false));
                }
                continue;
            }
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
                if has_setter(ap) {
                    self.register_setter(&tname, &mname, 0, is_static, &mut info);
                }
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
                if let Some(set) = setter_of(mb) {
                    let indexes = set.params.len().saturating_sub(1);
                    self.register_setter(&tname, &parsed.mname, indexes, is_static, &mut info);
                    if getter_of(mb).is_none() {
                        continue;
                    }
                }
                let idx = *overload_counts
                    .entry(parsed.mname.clone())
                    .and_modify(|c| *c += 1)
                    .or_insert(0);
                let fn_sym = if idx == 0 {
                    self.top_sym(&format!("{tname}.{}", parsed.mname))
                } else {
                    self.top_sym(&format!("{tname}.{}${idx}", parsed.mname))
                };
                let total_arity = parsed.extra_arity + usize::from(!is_static);
                self.fn_arities.insert(fn_sym.clone(), total_arity);
                if let Some(specs) = extract_member_param_specs(&parsed.param_aps)
                    && !specs.is_empty()
                {
                    self.fn_ret_type
                        .insert(param_specs_key(&fn_sym), encode_param_specs(&specs));
                }
                if let Some(pt_str) = param_type_annotation(&parsed.param_aps) {
                    self.fn_ret_type.insert(param_type_key(&fn_sym), pt_str);
                }
                let entry = (
                    fn_sym.clone(),
                    parsed.extra_arity,
                    parsed.is_prop,
                    is_static,
                );
                info.methods
                    .insert(overload_method_key(&parsed.mname, idx), entry.clone());
                if idx == 0 {
                    info.methods.insert(parsed.mname.clone(), entry);
                }
                if is_static && idx == 0 {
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

    /// Whether the module defines the constant `name` with the attribute `Literal`.
    pub(crate) fn defines_literal(&self, name: &str) -> bool {
        self.literals.contains_key(name)
    }

    fn lookup_type_info(&self, name: &str) -> Option<TypeMemberInfo> {
        self.find_type_info(name)
            .or_else(|| {
                let path: Vec<String> = name.split('.').map(|s| s.trim().to_owned()).collect();
                self.find_type_info(&self.with_type_key(&path)?.join("."))
            })
            .or_else(|| match name {
                crate::typeck::IDICTIONARY => self.find_type_info("IDictionary`2"),
                crate::typeck::DICTIONARY => self.find_type_info("Dictionary`2"),
                _ => None,
            })
    }

    fn interface_layout(&self, mut info: TypeMemberInfo) -> Result<TypeMemberInfo, String> {
        fn visit(
            ctx: &LowerCtx,
            info: &TypeMemberInfo,
            visiting: &mut BTreeSet<String>,
            visited: &mut BTreeSet<String>,
            slots: &mut Vec<(String, bool)>,
        ) -> Result<(), String> {
            let symbol = info
                .vtable_sym
                .as_ref()
                .ok_or_else(|| format!("unsupported interface `{}`", info.type_name))?;
            if !visiting.insert(symbol.clone()) {
                return Err(format!(
                    "cyclic interface inheritance of `{}`",
                    info.type_name
                ));
            }
            if visited.insert(symbol.clone()) {
                for parent in &info.interface_parents {
                    let base = ctx
                        .lookup_type_info(&written_key(parent))
                        .filter(|i| i.is_interface)
                        .ok_or_else(|| format!("unsupported interface `{parent}`"))?;
                    visit(ctx, &base, visiting, visited, slots)?;
                }
                for name in &info.vtable_slots {
                    if slots.iter().any(|(n, _)| n == name) {
                        return Err(format!("ambiguous interface member `{name}`"));
                    }
                    let property = info.methods.get(name).is_some_and(|m| m.2);
                    slots.push((name.clone(), property));
                }
            }
            visiting.remove(symbol);
            Ok(())
        }
        let mut slots = Vec::new();
        visit(
            self,
            &info,
            &mut BTreeSet::new(),
            &mut BTreeSet::new(),
            &mut slots,
        )?;
        info.vtable_slots = slots.iter().map(|(name, _)| name.clone()).collect();
        info.methods.clear();
        for (name, property) in slots {
            info.methods
                .insert(name, (String::new(), 0, property, false));
        }
        Ok(info)
    }

    fn interface_inherits(&self, info: &TypeMemberInfo, target: &str) -> bool {
        let mut work = vec![info.clone()];
        let mut seen = BTreeSet::new();
        while let Some(current) = work.pop() {
            if current.vtable_sym.as_deref() == Some(target) {
                return true;
            }
            if !seen.insert(current.vtable_sym.or(current.ctor_sym)) {
                continue;
            }
            work.extend(
                current
                    .interface_parents
                    .iter()
                    .filter_map(|name| self.lookup_type_info(&written_key(name))),
            );
        }
        false
    }

    fn interface_cast(
        &mut self,
        value: TypedExpr,
        target: &CstNode,
        scope: &BTreeSet<String>,
    ) -> Result<Option<TypedExpr>, String> {
        let target_name = written_key(&target.collect_text());
        let Some(target_info) = self
            .lookup_type_info(&target_name)
            .filter(|i| i.is_interface)
        else {
            return Ok(None);
        };
        let Some(source) = value
            .type_name
            .as_deref()
            .and_then(|name| self.lookup_type_info(name))
        else {
            return Ok(None);
        };
        let target_info = self
            .interface_layout(target_info)
            .map_err(|why| error_at(target, &why))?;
        let target_symbol = target_info
            .vtable_sym
            .as_deref()
            .ok_or_else(|| unsupported_expression(target))?;
        if source.vtable_sym.as_deref() == Some(target_symbol) {
            return Ok(None);
        }
        if !self.interface_inherits(&source, target_symbol) {
            return Err(error_at(target, "unsupported interface cast"));
        }
        let tag = target_info
            .vtable_tag
            .ok_or_else(|| unsupported_expression(target))?;
        let slots = &target_info.vtable_slots;
        self.ctors
            .borrow_mut()
            .register_fixed(target_symbol, tag, slots.len());
        let body = if source.is_interface {
            let source = self
                .interface_layout(source)
                .map_err(|why| error_at(target, &why))?;
            let symbol = source
                .vtable_sym
                .as_deref()
                .ok_or_else(|| unsupported_expression(target))?;
            let source_tag = source
                .vtable_tag
                .ok_or_else(|| unsupported_expression(target))?;
            self.ctors
                .borrow_mut()
                .register_fixed(symbol, source_tag, source.vtable_slots.len());
            let fields: BTreeMap<&str, String> = source
                .vtable_slots
                .iter()
                .map(|name| (name.as_str(), self.fresh.fresh("_slot")))
                .collect();
            let picked = slots
                .iter()
                .map(|slot| fields.get(slot.as_str()).map(var))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| unsupported_expression(target))?;
            let bindings = source
                .vtable_slots
                .iter()
                .map(|name| fields[name.as_str()].clone())
                .collect();
            case_expr(
                value.expr,
                vec![FrontendAlt {
                    tag: source_tag,
                    ctor_name: symbol.to_owned(),
                    bindings,
                    body: make_con(tag, target_symbol, picked),
                }],
                None,
            )
        } else {
            let owner = source
                .interface_parents
                .iter()
                .find(|name| {
                    self.lookup_type_info(&written_key(name))
                        .is_some_and(|info| self.interface_inherits(&info, target_symbol))
                })
                .ok_or_else(|| unsupported_expression(target))?;
            let receiver = self.fresh.fresh("_interface_receiver");
            let mut captures = scope.clone();
            captures.insert(receiver.clone());
            let mut methods = Vec::new();
            for name in slots {
                let key = format!("{owner}.{name}");
                let (symbol, arity, getter, _) = source.methods.get(&key).ok_or_else(|| {
                    error_at(target, &format!("missing interface member `{name}`"))
                })?;
                let params: Vec<String> = (0..*arity).map(|_| self.fresh.fresh("_arg")).collect();
                let args = std::iter::once(var(&receiver))
                    .chain(params.iter().map(var))
                    .collect();
                let params = if *getter {
                    vec![self.fresh.fresh("_unit")]
                } else {
                    params
                };
                methods.push(self.lift_closure(params, app(symbol, args), &captures));
            }
            let_in(receiver, value.expr, make_con(tag, target_symbol, methods))
        };
        Ok(Some(
            TypedExpr::scalar(body).with_type_name(Some(target_name)),
        ))
    }

    /// Like [`LowerCtx::lookup_type_info`], for the key of a type.
    fn find_type_info(&self, name: &str) -> Option<TypeMemberInfo> {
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

    pub(super) fn active_table(&self) -> Option<&TypeTable> {
        self.table_override
            .as_deref()
            .or_else(|| self.env.inference.tables.get(self.input_index))
    }

    fn collect_inline_defs_in_scopes(&mut self, scopes: &[FileScope]) -> Result<(), String> {
        for scope in scopes {
            self.namespace_len = scope.namespace_len;
            self.collect_inline_defs_in_module(scope.path.clone(), &scope.decls, scope.is_rec)?;
        }
        Ok(())
    }

    fn collect_inline_defs_in_module(
        &mut self,
        path: ModulePath,
        decls: &[&CstNode],
        is_rec: bool,
    ) -> Result<(), String> {
        let saved = self.enter_module(path, decls, is_rec);
        let res = (|| -> Result<(), String> {
            for d in decls {
                self.here = d.span.end.offset;
                let Some(item) = d
                    .child_rule("ModuleDeclCore")
                    .and_then(|core| core.children.iter().find(|c| !c.is_token))
                else {
                    continue;
                };
                match item.kind.as_str() {
                    "OpenDecl" => self.open_module(item)?,
                    "ModuleDefn" => {
                        if let Some((name, inner, _)) = nested_module(d) {
                            let sub = self.module_path.child(&name);
                            let sub_rec = self.is_rec() || is_rec_module(d);
                            self.collect_inline_defs_in_module(sub, &inner, sub_rec)?;
                        } else if let Some((alias, target)) = module_abbrev(d)
                            && let Some(resolved) = self.resolve_module_ref(&target, false)
                        {
                            self.declare_module_abbrev(&alias, d.span.end.offset, resolved);
                        }
                    }
                    "LetDecl" => {
                        if let Some(la) = item.child_rule("LetAt") {
                            let has_entry_attr = has_attribute(d, "EntryPoint");
                            for b in la.child_rules("Binding") {
                                if let Some((fname, params, _, is_attr_entry)) =
                                    parse_binding_head(b)
                                    && !has_entry_attr
                                    && !is_attr_entry
                                {
                                    let sym = self.top_sym(&fname);
                                    self.record_inline_def(b, &sym, &params, false);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(())
        })();
        self.leave_module(saved);
        res
    }

    fn record_inline_def(
        &mut self,
        b: &CstNode,
        sym: &str,
        params: &[(String, bool, bool, bool)],
        allow_simple_inline: bool,
    ) {
        if !self.is_stdlib_unit
            && b.has_token("inline")
            && !params.is_empty()
            && binding_active_pattern(b).is_none()
            && b.child_rule("Block").is_some()
        {
            self.inline_defs.insert(
                sym.to_owned(),
                InlineDef {
                    binding: b.clone(),
                    module_path: self.module_path.clone(),
                    namespace_len: self.namespace_len,
                    opens: self.opens.clone(),
                    arity: params.len(),
                },
            );
            if allow_simple_inline
                && params.iter().all(|(n, ..)| n != "_" && n != "_unit")
                && let Some(blk) = b.child_rule("Block")
                && matches!(
                    crate::typeck::core_of(blk).kind.as_str(),
                    "AddExpr" | "MulExpr"
                )
            {
                let pnames: Vec<String> = params.iter().map(|(n, ..)| n.clone()).collect();
                self.inline_fns
                    .insert(sym.to_owned(), (pnames, blk.clone()));
            }
        }
    }

    fn lower_specialized_inline(
        &mut self,
        def: InlineDef,
        spec_sym: &str,
        arg_tys: &[Ty],
        expected_ret: Option<&Ty>,
    ) -> Result<Option<Ty>, String> {
        if def.arity != arg_tys.len() {
            return Ok(None);
        }
        let Some(typeck) = self.inline_typeck.clone() else {
            return Ok(None);
        };
        let Some((spec_table, ret_ty)) = typeck.specialize(
            &def.binding,
            arg_tys,
            expected_ret,
            &def.module_path,
            &def.opens,
        ) else {
            return Ok(None);
        };
        let saved_table = self.table_override.replace(Rc::new(spec_table));
        let saved_module = std::mem::replace(&mut self.module_path, def.module_path);
        let saved_ns = std::mem::replace(&mut self.namespace_len, def.namespace_len);
        let saved_opens = std::mem::replace(&mut self.opens, def.opens);
        let saved_here = std::mem::replace(&mut self.here, def.binding.span.end.offset);

        let lowered = (|| -> Result<(Vec<String>, FrontendExpr), String> {
            let mut env = BTreeMap::new();
            let mut scope = BTreeSet::new();
            let (pvars, complex_pats) =
                self.prepare_fn_params(&def.binding, &mut env, &mut scope)?;
            let body = self.lower_fn_block(&def.binding, &complex_pats, &env, &scope)?;
            Ok((pvars, body))
        })();

        self.table_override = saved_table;
        self.module_path = saved_module;
        self.namespace_len = saved_ns;
        self.opens = saved_opens;
        self.here = saved_here;

        let (pvars, body) = lowered?;
        self.funcs
            .borrow_mut()
            .push(simple_fn(spec_sym.to_owned(), false, pvars, body));
        Ok(Some(ret_ty))
    }

    fn materialize_cross_inline(
        &mut self,
        spec_sym: &str,
        sym: &str,
        arg_tys: &[Ty],
        expected_ret: Option<&Ty>,
    ) -> Result<(), String> {
        let key = (sym.to_owned(), arg_tys.to_vec(), expected_ret.cloned());
        if let Some(def) = self.inline_defs.get(sym).cloned()
            && !self.inline_active.borrow().contains(&key)
        {
            self.inline_specs.borrow_mut().insert(
                key.clone(),
                (
                    spec_sym.to_owned(),
                    expected_ret.cloned().unwrap_or(Ty::Undetermined),
                ),
            );
            self.inline_active.borrow_mut().insert(key.clone());
            self.inline_depth += 1;
            let res = self.lower_specialized_inline(def, spec_sym, arg_tys, expected_ret);
            self.inline_depth -= 1;
            self.inline_active.borrow_mut().remove(&key);
            if let Some(ret_ty) = res? {
                self.inline_specs
                    .borrow_mut()
                    .insert(key, (spec_sym.to_owned(), ret_ty));
                return Ok(());
            }
        }
        let params: Vec<String> = (0..arg_tys.len())
            .map(|i| self.fresh.fresh(&format!("_p{i}")))
            .collect();
        let body = app(sym, params.iter().map(var).collect());
        self.funcs
            .borrow_mut()
            .push(simple_fn(spec_sym.to_owned(), false, params, body));
        Ok(())
    }

    fn specialize_inline_fn(
        &mut self,
        sym: &str,
        arg_tys: &[Ty],
        expected_ret: Option<&Ty>,
    ) -> Result<Option<(String, Ty)>, String> {
        let key = (sym.to_owned(), arg_tys.to_vec(), expected_ret.cloned());
        if let Some(cached) = self.inline_specs.borrow().get(&key) {
            return Ok(Some(cached.clone()));
        }
        if self.inline_depth >= 8 || self.inline_active.borrow().contains(&key) {
            return Ok(None);
        }
        let Some(def) = self.inline_defs.get(sym).cloned() else {
            if !self.is_stdlib_unit
                && self.env.inference.needs.contains_key(sym)
                && arg_tys.iter().all(is_determined)
                && expected_ret.is_none_or(is_determined)
            {
                let spec_sym = encode_cross_inline_sym(sym, arg_tys, expected_ret);
                let ret_ty = expected_ret.cloned().unwrap_or(Ty::Undetermined);
                self.inline_specs
                    .borrow_mut()
                    .insert(key, (spec_sym.clone(), ret_ty.clone()));
                return Ok(Some((spec_sym, ret_ty)));
            }
            return Ok(None);
        };
        if def.arity != arg_tys.len() || self.inline_typeck.is_none() {
            return Ok(None);
        }
        let spec_id = self.inline_specs.borrow().len();
        let spec_sym = self.gen_sym(&format!("{}_inl_{spec_id}", clean_sym(sym)));
        self.inline_specs.borrow_mut().insert(
            key.clone(),
            (
                spec_sym.clone(),
                expected_ret.cloned().unwrap_or(Ty::Undetermined),
            ),
        );
        self.inline_active.borrow_mut().insert(key.clone());
        self.inline_depth += 1;
        let lowered = self.lower_specialized_inline(def, &spec_sym, arg_tys, expected_ret);
        self.inline_depth -= 1;
        self.inline_active.borrow_mut().remove(&key);

        match lowered {
            Ok(Some(ret_ty)) => {
                self.inline_specs
                    .borrow_mut()
                    .insert(key, (spec_sym.clone(), ret_ty.clone()));
                Ok(Some((spec_sym, ret_ty)))
            }
            Ok(None) => {
                self.inline_specs.borrow_mut().remove(&key);
                Ok(None)
            }
            Err(err) => {
                self.inline_specs.borrow_mut().remove(&key);
                Err(err)
            }
        }
    }

    fn specialize_inline_value(
        &mut self,
        sym: &str,
        arity: usize,
        ty: &Ty,
    ) -> Result<Option<TypedExpr>, String> {
        if !self.inline_defs.contains_key(sym)
            && (self.is_stdlib_unit || !self.env.inference.needs.contains_key(sym))
        {
            return Ok(None);
        }
        let mut arg_tys = Vec::with_capacity(arity);
        let mut rest = ty;
        for _ in 0..arity {
            let Ty::Pi { dom, cod, .. } = rest else {
                return Ok(None);
            };
            arg_tys.push((**dom).clone());
            rest = cod;
        }
        let expected_ret = is_determined(rest).then_some(rest);
        let Some((spec_sym, ret_ty)) = self.specialize_inline_fn(sym, &arg_tys, expected_ret)?
        else {
            return Ok(None);
        };
        let ret_float = ret_ty == Ty::con(FLOAT) || ret_ty == Ty::con(FLOAT32);
        Ok(Some(self.resolved_value(Resolved::Func {
            sym: spec_sym,
            arity,
            ret_float,
        })))
    }

    fn is_regex_path(&self, path: &[String]) -> bool {
        if is_regex(path) {
            return true;
        }
        let [alias] = path else {
            return false;
        };
        let Some(target) = self.type_abbrevs.get(alias) else {
            return false;
        };
        is_regex(target)
    }

    fn builtin_enum_member(&self, path: &[String]) -> Option<i64> {
        if let Some((_, value)) = builtin_enum_value(path) {
            return Some(value);
        }
        let [alias, member] = path else {
            return None;
        };
        let mut target = self.type_abbrevs.get(alias)?.clone();
        target.push(member.clone());
        builtin_enum_value(&target).map(|(_, value)| value)
    }

    fn lower_type_defn(&mut self, td: &CstNode) -> Result<(), String> {
        let Some(tname_n) = td.child_rule("TypeName") else {
            return Err(unsupported_declaration(td));
        };
        let Some(tname) = declared_key(tname_n) else {
            return Err(unsupported_declaration(td));
        };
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
                    let prev_in_params = std::mem::replace(&mut self.in_method_params, true);
                    let pat = self.lower_pattern(p);
                    self.in_method_params = prev_in_params;
                    let pat = pat?;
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

            let mut ctor_items: Vec<(CtorItem, &CstNode)> = Vec::new();
            for md in &member_defns {
                if let Some(mc) = md.child_rule("MemberCore")
                    && !mc.has_token("static")
                {
                    if let Some(la) = mc.child_rule("LetAt") {
                        ctor_items.push((CtorItem::Let, la));
                    } else if mc.has_token("do")
                        && let Some(ba) = mc.child_rule("BlockAt")
                    {
                        ctor_items.push((CtorItem::Do, ba));
                    } else if own_storage(mc).is_some()
                        && let Some(property) = mc.child_rule("AutoProperty")
                    {
                        ctor_items.push((CtorItem::Property, property));
                    }
                }
            }

            // The instance of the base comes before the fields of the class.
            let inherit = member_defns
                .iter()
                .find_map(|md| md.child_rule("MemberCore")?.child_rule("InheritClause"));
            let base_var = inherit.map(|_| self.fresh.fresh("_base"));
            let base = base_var.clone();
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
                let own = make_con(ctor_tag, ctor_sym_c, fexprs);
                let made = match base {
                    Some(base) => Self::derived(var(base), own),
                    None => own,
                };
                Ok(TypedExpr::scalar(made).with_type_name(Some(tname.clone())))
            };

            let ctor_body = if complex_pats.is_empty() {
                let scope = with_name(&c_scope, base_var.as_ref());
                let body =
                    self.lower_ctor_stmts(&ctor_items, &c_env, &scope, Box::new(build_body))?;
                self.after_base(inherit, base_var, &c_env, &c_scope, body.expr)?
            } else {
                let (sv, pat) = complex_pats.remove(0);
                let base = LowerCtx {
                    entry_target: None,
                    ..self.clone()
                };
                let items_owned: Vec<(CtorItem, CstNode)> = ctor_items
                    .iter()
                    .map(|(kind, n)| (*kind, (*n).clone()))
                    .collect();
                let c_env_c = c_env.clone();
                let mut s2 = c_scope.clone();
                s2.insert(sv.clone());
                let inherit = inherit.cloned();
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
                        let refs: Vec<(CtorItem, &CstNode)> =
                            items_owned.iter().map(|(is_l, n)| (*is_l, n)).collect();
                        let scope3 = with_name(&scope2, base_var.as_ref());
                        let res = sub
                            .lower_ctor_stmts(&refs, &env2, &scope3, Box::new(build_body))
                            .and_then(|t| {
                                let clause = inherit.as_ref();
                                sub.after_base(clause, base_var, &env2, &scope2, t.expr)
                            });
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
                self.match_value(&sv, vec![arm], incomplete_match(), &c_scope)?
            };
            self.funcs
                .borrow_mut()
                .push(simple_fn(ctor_sym, true, pvars, ctor_body));
        }

        // Emit each member function and auto-property.
        let mut operators = BTreeSet::new();
        let mut overload_counts: BTreeMap<String, usize> = BTreeMap::new();
        for md in &member_defns {
            let Some(mc) = md.child_rule("MemberCore") else {
                continue;
            };
            let is_static = mc.has_token("static");
            if info.is_class()
                && disposal(mc).is_none()
                && let Some((interface, members)) = interface_implementation(mc)
                && self
                    .lookup_type_info(&interface)
                    .is_some_and(|i| i.is_interface)
            {
                for binding in members {
                    let parsed = parse_member_binding_head(binding, false)
                        .ok_or_else(|| unsupported_declaration(binding))?;
                    let key = format!("{interface}.{}", parsed.mname);
                    let Some((symbol, ..)) = info.methods.get(&key) else {
                        return Err(unsupported_declaration(binding));
                    };
                    let block = binding
                        .child_rule("Block")
                        .ok_or_else(|| unsupported_declaration(binding))?;
                    self.lower_method(
                        &info,
                        symbol,
                        false,
                        parsed.self_name,
                        &parsed.param_aps,
                        block,
                    )?;
                }
                continue;
            }
            if let Some(ap) = mc.child_rule("AutoProperty")
                && let Some(tok) = find_first_token_kind(ap, "IdentText")
                && let Some((fn_sym, _, _, _)) = info.methods.get(&tok.text)
                && let Some(blk) = ap.child_rule("Block")
            {
                if !is_static {
                    self.define_stored_property(&info, &tok.text, has_setter(ap));
                    continue;
                }
                let body = self
                    .lower_block(blk, &BTreeMap::new(), &BTreeSet::new())?
                    .expr;
                let setter = info.methods.get(&setter_name(&tok.text));
                let setter = setter.filter(|_| has_setter(ap)).map(|(s, ..)| s.clone());
                if self.is_computed_once(blk, setter.is_some()) {
                    self.define_value(fn_sym, setter, body);
                    continue;
                }
                self.funcs
                    .borrow_mut()
                    .push(simple_fn(fn_sym, true, Vec::new(), body));
                continue;
            }
            let disposal = disposal_binding(mc).filter(|_| info.is_class());
            if let Some(mb) = mc.child_rule("MemberBinding").or(disposal)
                && let Some(parsed) = parse_member_binding_head(mb, is_static)
            {
                if parsed.mname.starts_with('(') && !operators.insert(parsed.mname.clone()) {
                    let why = format!("unsupported overloaded operator `{}`", parsed.mname);
                    return Err(error_at(mb, &why));
                }
                let property = mb.child_rule("Block").is_none();
                let (get, set) = (getter_of(mb), setter_of(mb));
                if property && get.is_none() && set.is_none() {
                    return Err(unsupported_declaration(mb));
                }
                if let Some(set) = &set {
                    let setter = info.methods.get(&setter_name(&parsed.mname));
                    let Some((set_sym, ..)) = setter else {
                        return Err(unsupported_declaration(mb));
                    };
                    let name = parsed.self_name.clone();
                    self.lower_method(&info, set_sym, is_static, name, &set.params, set.block)?;
                }
                let block = mb.child_rule("Block").or(get.map(|get| get.block));
                if disposal.is_some() {
                    let (Some(block), Some((dispose, ..))) = (block, info.methods.get(DISPOSE))
                    else {
                        return Err(unsupported_declaration(mb));
                    };
                    let name = parsed.self_name;
                    self.lower_method(&info, dispose, false, name, &parsed.param_aps, block)?;
                    continue;
                }
                let idx = *overload_counts
                    .entry(parsed.mname.clone())
                    .and_modify(|c| *c += 1)
                    .or_insert(0);
                let method_key = if idx == 0 {
                    parsed.mname.clone()
                } else {
                    overload_method_key(&parsed.mname, idx)
                };
                if let (Some(block), Some((fn_sym, ..))) = (block, info.methods.get(&method_key)) {
                    let name = parsed.self_name;
                    self.lower_method(&info, fn_sym, is_static, name, &parsed.param_aps, block)?;
                }
            }
        }
        Ok(())
    }

    fn register_exception_members(
        &mut self,
        exc_tname: &str,
        case_sym: &str,
        tag: u32,
        arity: usize,
        members: &CstNode,
    ) {
        let mut info = TypeMemberInfo {
            type_name: exc_tname.to_owned(),
            ctor_sym: Some(case_sym.to_owned()),
            ctor_tag: Some(tag),
            field_count: arity,
            runtime_name: self.runtime_name(exc_tname),
            ..TypeMemberInfo::default()
        };
        for i in 0..arity {
            let mname = format!("Data{i}");
            let getter_sym = self.top_sym(&format!("{exc_tname}.__get_{mname}"));
            self.fn_arities.insert(getter_sym.clone(), 1);
            info.methods.insert(mname, (getter_sym, 0, true, false));
        }
        for md in members.child_rules("MemberDefn") {
            let Some(mc) = md.child_rule("MemberCore") else {
                continue;
            };
            let is_static = mc.has_token("static");
            let Some(mb) = mc.child_rule("MemberBinding") else {
                continue;
            };
            let Some(parsed) = parse_member_binding_head(mb, is_static) else {
                continue;
            };
            let fn_sym = self.top_sym(&format!("{exc_tname}.{}", parsed.mname));
            let total_arity = parsed.extra_arity + usize::from(!is_static);
            self.fn_arities.insert(fn_sym.clone(), total_arity);
            if let Some(specs) = extract_member_param_specs(&parsed.param_aps)
                && !specs.is_empty()
            {
                self.fn_ret_type
                    .insert(param_specs_key(&fn_sym), encode_param_specs(&specs));
            }
            info.methods.insert(
                parsed.mname.clone(),
                (
                    fn_sym.clone(),
                    parsed.extra_arity,
                    parsed.is_prop,
                    is_static,
                ),
            );
            if let Some(rty) = parsed
                .ret_type_name
                .or_else(|| mb.child_rule("Block").and_then(infer_block_ret_type))
            {
                self.fn_ret_type.insert(fn_sym, rty);
            }
        }
        self.type_infos.insert(exc_tname.to_owned(), info);
    }

    fn lower_exception_members(
        &mut self,
        ed: &CstNode,
        exc_tname: &str,
        case_sym: &str,
        tag: u32,
        arity: usize,
        members: &CstNode,
    ) -> Result<Option<String>, String> {
        let info = self
            .type_infos
            .get(exc_tname)
            .cloned()
            .ok_or_else(|| unsupported_declaration(ed))?;
        let bindings: Vec<String> = (0..arity).map(|i| format!("_d{i}")).collect();
        for (i, binding) in bindings.iter().enumerate() {
            if let Some((getter_sym, ..)) = info.methods.get(&format!("Data{i}")) {
                let body = case_expr(
                    var("_this"),
                    vec![FrontendAlt {
                        tag,
                        ctor_name: case_sym.to_owned(),
                        bindings: bindings.clone(),
                        body: var(binding),
                    }],
                    None,
                );
                self.funcs.borrow_mut().push(simple_fn(
                    getter_sym.clone(),
                    true,
                    vec!["_this".to_owned()],
                    body,
                ));
            }
        }
        let mut message_override = None;
        for md in members.child_rules("MemberDefn") {
            let mc = md
                .child_rule("MemberCore")
                .ok_or_else(|| unsupported_declaration(ed))?;
            let is_static = mc.has_token("static");
            let mb = mc
                .child_rule("MemberBinding")
                .ok_or_else(|| unsupported_declaration(ed))?;
            let parsed = parse_member_binding_head(mb, is_static)
                .ok_or_else(|| unsupported_declaration(ed))?;
            let block = mb
                .child_rule("Block")
                .or_else(|| getter_of(mb).map(|g| g.block))
                .ok_or_else(|| unsupported_declaration(ed))?;
            let (fn_sym, ..) = info
                .methods
                .get(&parsed.mname)
                .ok_or_else(|| unsupported_declaration(ed))?;
            if parsed.mname == "Message" && !is_static && parsed.is_prop {
                message_override = Some(fn_sym.clone());
            }
            self.lower_method(
                &info,
                fn_sym,
                is_static,
                parsed.self_name,
                &parsed.param_aps,
                block,
            )?;
        }
        Ok(message_override)
    }

    /// The function `fn_sym` of the method `blk` of the type `info` with the parameters `params`,
    /// or that of an accessor of a property.
    fn lower_method(
        &mut self,
        info: &TypeMemberInfo,
        fn_sym: &str,
        is_static: bool,
        self_name: Option<String>,
        params: &[&CstNode],
        blk: &CstNode,
    ) -> Result<(), String> {
        let mut m_env = BTreeMap::new();
        let mut m_scope = BTreeSet::new();
        let mut pvars = Vec::new();
        let mut self_var = None;
        if !is_static {
            let sname = self_name.unwrap_or_else(|| "this".to_owned());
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
            && !self
                .records
                .iter()
                .any(|r| info.ctor_sym.as_ref() == Some(&r.ctor))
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
                    m_env.insert(fname.clone(), Binding::val(fv.clone(), false, false, false));
                }
                m_scope.insert(fv.clone());
                field_binds.push(fv);
            }
        }

        let mut complex_pats = Vec::new();
        for ap in params {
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
                let prev_in_params = std::mem::replace(&mut self.in_method_params, true);
                let pat = self.lower_atomic_pattern(ap);
                self.in_method_params = prev_in_params;
                match pat? {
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
                &Body::Block(ba.clone()),
                incomplete_match(),
                &m_env,
                &m_scope,
            )?
        } else {
            return Err(unsupported_expression(blk));
        };

        let wrapped = if unpack_fields
            && let (Some(sp), Some(csym), Some(ctag)) = (&self_var, &info.ctor_sym, info.ctor_tag)
        {
            self.ctors
                .borrow_mut()
                .register_fixed(csym.clone(), ctag, field_binds.len());
            let part = self.part_of_class(info, sp);
            case_expr(
                part,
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
        Ok(())
    }

    /// An error for the first part of the type definition `td` that has no lowering. `info` is
    /// what the names of the module say about the type.
    fn check_type_defn(&self, td: &CstNode, info: &TypeMemberInfo) -> Result<(), String> {
        if info.is_interface {
            let layout = self
                .interface_layout(info.clone())
                .map_err(|why| error_at(td, &why))?;
            if let (Some(symbol), Some(tag)) = (layout.vtable_sym, layout.vtable_tag) {
                self.ctors
                    .borrow_mut()
                    .register_fixed(symbol, tag, layout.vtable_slots.len());
            }
        }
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
        for mc in &cores {
            if info.is_interface && mc.child_rule("InheritClause").is_some() {
                continue;
            }
            if info.is_class()
                && let Some((interface, _)) = interface_implementation(mc)
                && let Some(interface_info) =
                    self.lookup_type_info(&interface).filter(|i| i.is_interface)
            {
                let layout = self
                    .interface_layout(interface_info)
                    .map_err(|why| error_at(mc, &why))?;
                for name in &layout.vtable_slots {
                    if !info.methods.contains_key(&format!("{interface}.{name}")) {
                        return Err(error_at(mc, &format!("missing interface member `{name}`")));
                    }
                }
                continue;
            }
            if let Some(clause) = mc.child_rule("InheritClause")
                && info.is_class()
            {
                let is_override = |mc: &&&CstNode| {
                    let keyword = mc.child_rule("MemberKw").map(CstNode::collect_text);
                    keyword.is_some_and(|k| matches!(k.trim(), "override" | "default"))
                };
                self.check_base(clause, cores.iter().find(is_override).copied())?;
                continue;
            }
            if info.is_class()
                && let Some(interface) = disposal(mc)
                && self.is_disposable(&interface.collect_text())
            {
                continue;
            }
            if let Some(what) = unsupported_member(mc, info.is_interface) {
                return Err(error_at(
                    mc,
                    &format!("unsupported member of a type: {what}"),
                ));
            }
            if let Some((name, ..)) = own_storage(mc)
                && !info
                    .ctor_fields
                    .iter()
                    .any(|(f, _)| *f == storage_name(&name))
            {
                let why = "unsupported member of a type: a property with its own storage";
                return Err(error_at(mc, why));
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
        items: &[(CtorItem, &CstNode)],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        tail_fn: CtorTail<'a>,
    ) -> Result<TypedExpr, String> {
        let Some(((kind, node), rest)) = items.split_first() else {
            return tail_fn(self, env, scope);
        };
        if *kind == CtorItem::Property {
            return self.lower_stored_property(node, rest, env, scope, tail_fn);
        }
        let rest_owned: Vec<(CtorItem, CstNode)> =
            rest.iter().map(|(l, n)| (*l, (*n).clone())).collect();
        if *kind == CtorItem::Let {
            self.lower_let_at(
                node,
                env,
                scope,
                Box::new(move |ctx, e, s| {
                    let refs: Vec<(CtorItem, &CstNode)> =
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

    /// The value of `member val N = e` at `property`, computed once, and then the items `rest`.
    fn lower_stored_property(
        &mut self,
        property: &CstNode,
        rest: &[(CtorItem, &CstNode)],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        tail_fn: CtorTail<'_>,
    ) -> Result<TypedExpr, String> {
        let (Some(name), Some(block)) = (
            find_first_token_kind(property, "IdentText"),
            property.child_rule("Block"),
        ) else {
            return Err(unsupported_declaration(property));
        };
        let value = self.lower_block(block, env, scope)?.expr;
        let stored = self
            .fresh
            .fresh(&format!("_{}", clean_sym(&storage_name(&name.text))));
        let (value, binding) = if has_setter(property) {
            let binding = Binding::MutCell {
                cell: stored.clone(),
                is_float: false,
                is_array: false,
                is_string: false,
                type_name: None,
            };
            (prim(PrimOp::RefNew, vec![value]), binding)
        } else {
            (value, Binding::val(stored.clone(), false, false, false))
        };
        let mut env = env.clone();
        env.insert(storage_name(&name.text), binding);
        let mut scope = scope.clone();
        scope.insert(stored.clone());
        let mut tail = self.lower_ctor_stmts(rest, &env, &scope, tail_fn)?;
        tail.expr = let_in(stored, value, tail.expr);
        Ok(tail)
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
                for module in self.with_auto_opened(p) {
                    self.declare_open(module.clone());
                    self.opens.push(module);
                }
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

    /// Declare the case `name` of a type or an exception, in scope after the offset `from`.
    fn declare_case(&mut self, name: String, from: usize, start: usize, case: Case) {
        self.declare(&name, from, start, Meaning::Case(case.clone()));
        self.known_ctors.insert(name, case);
    }

    /// The name `name` of `module`, which can be private when `private` is set. The order of the
    /// files is not known, so a case that two files declare has no meaning (ADR 0324).
    fn exported(&self, module: &ModulePath, name: &str, private: bool) -> Option<Resolved> {
        let found = if private {
            self.env.lookup(module, name)?
        } else {
            self.env.lookup_public(module, name)?
        };
        if !matches!(found.kind, NameKind::Constructor { .. }) {
            return self.resolved_of(found);
        }
        let is_other = |n: &ExportedName| {
            n.name == name
                && n.symbol != found.symbol
                && (private || n.public)
                && matches!(n.kind, NameKind::Constructor { .. })
        };
        let names = self.env.names(module)?;
        (!names.iter().any(is_other)).then(|| self.resolved_of(found))?
    }

    /// Resolve a reference that is not a local variable, by the place that is read (ADR 0325).
    pub(crate) fn resolve_name(&self, path: &[String]) -> Option<Resolved> {
        self.find_name(path, Usage::Expression)
            .or_else(|| self.find_name(&self.with_type_key(path)?, Usage::Expression))
    }

    /// Resolve a constructor in a pattern, then builtin fixed-tag constructors.
    pub(crate) fn resolve_ctor(&self, path: &[String]) -> Option<(String, u32, usize)> {
        let found = self.find_name(path, Usage::Pattern);
        match found.or_else(|| self.find_name(&self.with_type_key(path)?, Usage::Pattern)) {
            Some(Resolved::Ctor { sym, tag, arity }) => Some((sym, tag, arity)),
            Some(Resolved::Func { .. }) => None,
            None => builtin_ctor(path),
        }
    }

    /// The case that `path` names in a pattern. `T.Case` is that of the last type `T` that has
    /// the case (ADR 0324).
    pub(crate) fn resolve_pattern_ctor(&self, path: &[String]) -> Option<(String, u32, usize)> {
        if let [module @ .., name, case] = path {
            let last = pattern_case(name, case);
            let path: Vec<String> = module.iter().cloned().chain([last]).collect();
            if let Some(Resolved::Ctor { sym, tag, arity }) = self.find_name(&path, Usage::Pattern)
            {
                return Some((sym, tag, arity));
            }
            if self.type_counts(module, name).len() > 1 {
                return None;
            }
        }
        self.resolve_ctor(path)
    }

    /// The value of a resolved name used without arguments: a constructor without fields, a
    /// closure over a function or constructor with parameters, or a call of a value.
    fn resolved_value(&mut self, r: Resolved) -> TypedExpr {
        match r {
            Resolved::Ctor { sym, arity: 0, .. } if exceptions::is_declared(&sym) => {
                TypedExpr::scalar(app(sym, Vec::new()))
            }
            Resolved::Ctor { sym, arity, .. } if exceptions::is_declared(&sym) => {
                let param = self.fresh.fresh("_cf");
                let body = self.declared_exception(sym, arity, vec![var(&param)]);
                let made = self.lift_closure(vec![param], body.expr, &BTreeSet::new());
                TypedExpr::scalar(made)
            }
            Resolved::Ctor { sym, tag, arity: 0 } => {
                TypedExpr::scalar(make_con(tag, sym, Vec::new()))
            }
            Resolved::Ctor { sym, tag, arity: 1 } => {
                let param = self.fresh.fresh("_cf");
                let body = make_con(tag, sym, vec![var(&param)]);
                TypedExpr::scalar(self.lift_closure(vec![param], body, &BTreeSet::new()))
            }
            Resolved::Ctor { sym, tag, arity } => {
                let tup_param = self.fresh.fresh("_ct");
                let (tup_tag, tup_name) = tuple_ctor_for_len(arity, &mut self.ctors.borrow_mut());
                let fields: Vec<String> = (0..arity).map(|_| self.fresh.fresh("_cf")).collect();
                let body = case_expr(
                    var(&tup_param),
                    vec![FrontendAlt {
                        tag: tup_tag,
                        ctor_name: tup_name,
                        bindings: fields.clone(),
                        body: make_con(tag, sym, fields.iter().map(var).collect()),
                    }],
                    None,
                );
                TypedExpr::scalar(self.lift_closure(vec![tup_param], body, &BTreeSet::new()))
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
        let aps = binding_head(b).map(|head| head.params).unwrap_or_default();
        self.prepare_param_patterns(&aps, env, scope)
    }

    fn prepare_param_patterns(
        &mut self,
        aps: &[&CstNode],
        env: &mut BTreeMap<String, Binding>,
        scope: &mut BTreeSet<String>,
    ) -> Result<PreparedParams, String> {
        let mut pvars = Vec::new();
        let mut complex_pats = Vec::new();
        for &ap in aps {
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

    fn prepare_fn_or_lambda_params(
        &mut self,
        b: &CstNode,
        is_lambda_rhs: bool,
        env: &mut BTreeMap<String, Binding>,
        scope: &mut BTreeSet<String>,
    ) -> Result<PreparedParams, String> {
        if !is_lambda_rhs {
            return self.prepare_fn_params(b, env, scope);
        }
        let blk = b
            .child_rule("Block")
            .ok_or_else(|| unsupported_declaration(b))?;
        let ke = crate::typeck::inside_parens(blk);
        if ke.has_token("function") {
            let pv = self.fresh.fresh("_m");
            scope.insert(pv.clone());
            return Ok((vec![pv], Vec::new()));
        }
        self.prepare_param_patterns(&ke.child_rules("AtomicPattern"), env, scope)
    }

    fn lower_fn_or_lambda_body(
        &mut self,
        b: &CstNode,
        is_lambda_rhs: bool,
        pvars: &[String],
        complex_pats: &[(String, Pat)],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        if !is_lambda_rhs {
            return self.lower_fn_block(b, complex_pats, env, scope);
        }
        let blk = b
            .child_rule("Block")
            .ok_or_else(|| unsupported_declaration(b))?;
        let ke = crate::typeck::inside_parens(blk);
        if ke.has_token("function") {
            let clauses = ke
                .child_rule("Clauses")
                .ok_or_else(|| unsupported_expression(ke))?;
            let param = pvars.first().ok_or_else(|| unsupported_expression(ke))?;
            return self.lower_clauses(param, clauses, None, incomplete_match(), env, scope);
        }
        let ba = ke
            .child_rule("BlockAt")
            .ok_or_else(|| unsupported_expression(ke))?;
        if complex_pats.is_empty() {
            return Ok(self.lower_block_at(ba, env, scope)?.expr);
        }
        let body = Body::Block(ba.clone());
        self.lower_lambda_with_pats(complex_pats, &body, incomplete_match(), env, scope)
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
        let body = Body::Block(ba.clone());
        self.lower_lambda_with_pats(complex_pats, &body, incomplete_match(), env, scope)
    }

    fn lower_top_binding(
        &mut self,
        b: &CstNode,
        is_entry: bool,
        has_entry_attr: bool,
    ) -> Result<(), String> {
        if is_pattern_binding(b) {
            return self.define_pattern(b);
        }
        let Some((fname, params, ret_f, is_attr_entry)) = parse_binding_head(b) else {
            return Err(unsupported_declaration(b));
        };
        self.check_binding_head(b, &fname)?;
        let is_entry_pt = has_entry_attr || is_attr_entry;
        if is_entry_pt && !is_entry {
            let first = &self.env.inference.first_input;
            let why = format!("the entry point must be in the first input, `{first}`");
            return Err(error_at(b.child_rule("HeadPattern").unwrap_or(b), &why));
        }
        let sym = self.top_sym(&fname);
        self.fn_ret_float.insert(sym.clone(), ret_f);
        self.fn_arities.insert(sym.clone(), params.len());

        let mut env = BTreeMap::new();
        let mut scope = BTreeSet::new();
        let (pvars, complex_pats) = self.prepare_fn_params(b, &mut env, &mut scope)?;
        if !is_entry_pt {
            self.record_inline_def(b, &sym, &params, complex_pats.is_empty());
        }
        if !self.is_stdlib_unit
            && b.has_token("inline")
            && self.inline_defs.contains_key(&sym)
            && binding_has_srtp_trait_call(b)
        {
            // SRTP `let inline` functions have no standalone polymorphic body; defer lowering
            // until specialized at a concrete call site via `InlineTypeck` (ADR 0470).
            return Ok(());
        }
        let body = self.lower_fn_block(b, &complex_pats, &env, &scope)?;
        let is_mutable = b.has_token("mutable");
        let is_generic = !written_type_params(b).is_empty();
        if is_mutable && is_generic {
            return Err(unsupported_declaration(b));
        }
        if pvars.is_empty()
            && !is_generic
            && !is_entry_pt
            && binding_active_pattern(b).is_none()
            && b.child_rule("Block")
                .is_some_and(|block| self.is_computed_once(block, is_mutable))
        {
            let setter = is_mutable.then(|| values::setter_symbol(&sym));
            self.define_value(&sym, setter, body);
            return Ok(());
        }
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
            // The items after `let ... in block` are outside the scope of the names.
            if in_block.is_some() && !rest.is_empty() {
                return Err(unsupported_expression(item));
            }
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

        // `let!` and `and!` belong to a computation expression.
        let keywords = [la.child_rules("LetKw"), la.child_rules("AndKw")].concat();
        if keywords.iter().any(|k| k.collect_text().contains('!')) {
            return Err(unsupported_expression(la));
        }
        if keywords.iter().any(|k| is_use(k)) {
            return self.lower_use(la, env, scope, tail_fn, |ctx, body, dispose, _| {
                Ok(ctx.finally(body, || dispose.clone()))
            });
        }

        let bindings = la.child_rules("Binding");
        let is_generic = |b: &&&CstNode| !written_type_params(b).is_empty();
        if let Some(b) = bindings.iter().find(is_generic) {
            let why = "explicit type parameters are only allowed on the bindings of a module and on members";
            return Err(error_at(b.child_rule("HeadPattern").unwrap_or(b), why));
        }
        let is_rec = la.has_token("rec");
        let mut fn_entries = Vec::new();
        let mut val_entries = Vec::new();
        for b in bindings {
            if is_fn_binding(b) {
                let (fname, params, ret_f, _) =
                    parse_binding_head(b).ok_or_else(|| unsupported_declaration(b))?;
                self.check_binding_head(b, &fname)?;
                fn_entries.push((b, fname, params.len(), ret_f, false));
            } else if is_rec && is_rec_lambda_binding(b) {
                let (fname, _, ret_f, _) =
                    parse_binding_head(b).ok_or_else(|| unsupported_declaration(b))?;
                self.check_binding_head(b, &fname)?;
                let blk = b
                    .child_rule("Block")
                    .ok_or_else(|| unsupported_declaration(b))?;
                let ke = crate::typeck::inside_parens(blk);
                let arity = if ke.has_token("function") {
                    1
                } else {
                    ke.child_rules("AtomicPattern").len().max(1)
                };
                fn_entries.push((b, fname, arity, ret_f, true));
            } else {
                val_entries.push(b);
            }
        }
        // A value is computed where the names of its group are not in scope yet.
        if is_rec && let Some(value) = val_entries.first() {
            return Err(unsupported_declaration(value));
        }

        if !fn_entries.is_empty() {
            // The functions of the group may call one another, so the captures of one include
            // those of every function it reaches. The first pass passes a marker variable for the
            // captures of each function; the second passes the captures. A function that is alone
            // reaches only itself and needs no marker.
            let alone = fn_entries.len() == 1;
            let mut group = Vec::with_capacity(fn_entries.len());
            for (b, fname, arity, ret_f, is_lambda_rhs) in &fn_entries {
                let sym = self.fresh.fresh(&clean_sym(fname));
                let marker = (!alone).then(|| format!("{sym}__caps"));
                env_after.insert(
                    fname.clone(),
                    Binding::LocalFn {
                        sym: sym.clone(),
                        caps: marker.iter().cloned().collect(),
                        ret_float: *ret_f,
                        arity: *arity,
                    },
                );
                group.push((*b, fname.clone(), *ret_f, sym, marker, *is_lambda_rhs));
            }
            let markers: Vec<String> = group.iter().filter_map(|g| g.4.clone()).collect();
            let mut first_pass = Vec::with_capacity(group.len());
            let mut free = Vec::with_capacity(group.len());
            for (b, fname, .., is_lambda_rhs) in &group {
                let mut inner_env = env_after.clone();
                // Without `rec`, the body of `let (+) a b = ...` calls the `+` before it.
                if fname.starts_with('(') && !is_rec {
                    match env.get(fname) {
                        Some(before) => inner_env.insert(fname.clone(), before.clone()),
                        None => inner_env.remove(fname),
                    };
                }
                let mut inner_scope = scope_after.clone();
                inner_scope.extend(markers.iter().cloned());
                let (pvars, complex_pats) = self.prepare_fn_or_lambda_params(
                    b,
                    *is_lambda_rhs,
                    &mut inner_env,
                    &mut inner_scope,
                )?;
                let first_inner = self.funcs.borrow().len();
                let body = self.lower_fn_or_lambda_body(
                    b,
                    *is_lambda_rhs,
                    &pvars,
                    &complex_pats,
                    &inner_env,
                    &inner_scope,
                )?;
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
            for (k, (_, fname, ret_f, sym, _, _)) in group.iter().enumerate() {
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
                let (b, _, ret_f, sym, _, is_lambda_rhs) = &group[k];
                let relower =
                    !group_caps[k].is_empty() || free[k].iter().any(|v| markers.contains(v));
                // The functions of the first pass call this one without its captures.
                if !relower {
                    self.funcs.borrow_mut().extend(inner_funcs);
                }
                let body = if relower {
                    self.lower_fn_or_lambda_body(
                        b,
                        *is_lambda_rhs,
                        &pvars,
                        &complex_pats,
                        &inner_env,
                        &inner_scope,
                    )?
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
        let Some(value) = ae.child_rule("AssignExpr") else {
            return self.lower_tuple_expr(lhs_te, env, scope);
        };
        if ae.has_token(":=") {
            let target = self.lower_tuple_expr(lhs_te, env, scope)?;
            let value = self.lower_assign_expr(value, env, scope)?;
            return self.call_operator(ae, "(:=)".to_owned(), vec![target, value], env, scope);
        }
        self.lower_assignment(lhs_te, value, env, scope)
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
        let bounds = node.child_rules("OrExpr");
        let dots = node.children.iter().filter(|c| c.text == "..").count();
        // `a ..` is a slice.
        if dots >= bounds.len() {
            return Err(unsupported_expression(node));
        }
        if let [e] = bounds[..] {
            return self.lower_or_expr(e, env, scope);
        }
        let range = self.lower_range(node, env, scope)?;
        self.sequence_of_range(node, range)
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
                ("AppType", Some(x), _)
                    if self.type_at(part).as_ref().is_some_and(boxes::is_object) =>
                {
                    let ty = x.ty.clone().unwrap_or_else(|| self.type_before(node, part));
                    Some(self.as_object(&ty, x.expr))
                }
                ("AppType", Some(x), _) => {
                    Some(match self.interface_cast(x.clone(), part, scope)? {
                        Some(cast) => cast,
                        None => self.sequence_cast(x, node, part),
                    })
                }
                (_, x, _) => x,
            };
        }
        cur.ok_or_else(|| "CompareExpr missing HatExpr".to_owned())
    }

    /// `x :?> T`. A value does not have its type at run time, so the cast is only done when `T`
    /// is the type that the inference gives `x`.
    fn checked_cast(&mut self, x: TypedExpr, target: &CstNode) -> Result<TypedExpr, String> {
        if x.ty.as_ref().is_some_and(boxes::is_object) {
            return self.cast_object(x.expr, target);
        }
        if x.type_name.as_deref() == Some(crate::typeck::IDICTIONARY)
            && self.type_head(target).as_deref() == Some(crate::typeck::DICTIONARY)
        {
            return Ok(match self.type_at(target) {
                Some(ty) => x.of_type(&ty),
                None => x.with_type_name(Some(crate::typeck::DICTIONARY.to_owned())),
            });
        }
        match self.test_of(x.ty.as_ref(), target) {
            Some(Test::Always) => return Ok(x),
            Some(Test::Call(test)) => {
                let is_exception = x.ty == Some(Ty::con(EXN));
                let cast = self.tested_cast(x.expr, test, is_exception, target);
                let e = TypedExpr::scalar(cast);
                return Ok(match self.type_at(target) {
                    Some(ty) => e.of_type(&ty),
                    None => e,
                });
            }
            None => {}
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
                let known = l.ty.as_ref().or(r.ty.as_ref());
                let is_unsigned = known.is_some_and(integer::is_unsigned_64);
                let is_exact = known.is_some_and(integer::is_exact);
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
                    ("<", false) if is_unsigned => PrimOp::ULt,
                    ("<=", false) if is_unsigned => PrimOp::ULe,
                    (">", false) if is_unsigned => PrimOp::UGt,
                    (">=", false) if is_unsigned => PrimOp::UGe,
                    ("<", false) => PrimOp::Lt,
                    ("<=", false) => PrimOp::Le,
                    (">", false) => PrimOp::Gt,
                    (">=", false) => PrimOp::Ge,
                    // `=`
                    _ => PrimOp::Eq,
                };
                TypedExpr::scalar(if is_exact {
                    exact::ex(prim_op, le, re)
                } else {
                    prim(prim_op, vec![le, re])
                })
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
            if op == "@" && !env.contains_key(name) && !self.defines_operator(name) {
                if let Some(r) = self.library_item("List", "append") {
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

    /// `x :? T`. The test has a result when `x` is an exception or an instance of a class, or when
    /// `T`, a class whose values are not `null`, is the type that the inference gives `x`.
    fn type_test(&mut self, x: TypedExpr, target: &CstNode) -> Result<TypedExpr, String> {
        if x.ty.as_ref().is_some_and(boxes::is_object) {
            return self.test_object(x.expr, target);
        }
        match self.test_of(x.ty.as_ref(), target) {
            None => Err(unsupported_type_test(target)),
            Some(Test::Always) => {
                let value = self.fresh.fresh("_tested");
                let test = let_in(value, x.expr, bool_lit(true));
                Ok(TypedExpr::scalar(test))
            }
            Some(Test::Call(function)) => Ok(TypedExpr::scalar(app(function, vec![x.expr]))),
        }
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
            let body = self.lower_clauses(&sv, cs, None, incomplete_match(), env, &s2)?;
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
                let env = with_caught(env, &ex_v);
                let handler_e = self.lower_clauses(&ex_v, cs, None, again, &env, &s2)?;
                try_t.expr = try_catch(try_t.expr, ex_v, handler_e);
                return Ok(try_t);
            }
            let Some(last) = bas.get(1) else {
                return Err(unsupported_expression(ke));
            };
            // The block after `finally` runs after the value of `try` and before an exception
            // goes on.
            let last = self.lower_block_at(last, env, scope)?.expr;
            let param = self.fresh.fresh("__unit");
            let last = self.lift_closure(vec![param], last, scope);
            let finally = self.fresh.fresh("_finally");
            let run = || mimoid_lang_common::ir::call_closure(var(&finally), vec![unit()]);
            let guarded = self.finally(try_t.expr, run);
            try_t.expr = let_in(&finally, last, guarded);
            return Ok(try_t);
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
                // The operands come before the body, whose variables they do not see.
                let range = range_of(over).filter(|_| !env.contains_key("seq"));
                let range = range
                    .map(|range| self.lower_range(range, env, scope))
                    .transpose()?;
                let seq_t = match range {
                    None => Some(self.lower_block_at(over, env, scope)?),
                    Some(_) => None,
                };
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
                            &Body::Block(body_ba.clone()),
                            unit(),
                            env,
                            scope,
                        )?;
                        (pv, body_e)
                    }
                };
                let clo = self.lift_closure(vec![pv], body_e, scope);
                return match (range, seq_t) {
                    (Some(range), _) => {
                        let each = self.each_in_range(over, range, clo)?;
                        Ok(TypedExpr::scalar(each))
                    }
                    (None, Some(items)) => self.each(over, items, clo),
                    (None, None) => Err(unsupported_expression(over)),
                };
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
                let body = Body::Block(ba.clone());
                self.lower_lambda_with_pats(
                    &complex_pats,
                    &body,
                    incomplete_match(),
                    &env2,
                    &scope2,
                )?
            };
            return Ok(TypedExpr::scalar(self.lift_closure(pvars, body_e, scope)));
        }

        if ke.has_token("function")
            && let Some(clauses) = ke.child_rule("Clauses")
        {
            let param = self.fresh.fresh("_m");
            let mut inner = scope.clone();
            inner.insert(param.clone());
            let unmatched = incomplete_match();
            let body = self.lower_clauses(&param, clauses, None, unmatched, env, &inner)?;
            return Ok(TypedExpr::scalar(self.lift_closure(
                vec![param],
                body,
                scope,
            )));
        }

        // `fixed`
        Err(unsupported_expression(ke))
    }

    /// Call the function `path` of the embedded library for the expression at `node`.
    fn call_library(
        &mut self,
        node: &CstNode,
        path: [&str; 2],
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let f = self
            .library_item(path[0], path[1])
            .ok_or_else(|| unresolved_at(node, &path.join(".")))?;
        Ok(self.apply_resolved(f, args))
    }

    /// `body` with the variables of `pats`, or `unmatched` when a value does not match its pattern.
    fn lower_lambda_with_pats(
        &mut self,
        pats: &[(String, Pat)],
        body: &Body,
        unmatched: FrontendExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let Some(((sv, pat), rest)) = pats.split_first() else {
            return self.lower_body(body, env, scope);
        };
        let mut s2 = scope.clone();
        s2.insert(sv.clone());
        let base = LowerCtx {
            entry_target: None,
            ..self.clone()
        };
        let env_c = env.clone();
        let rest_owned: Vec<(String, Pat)> = rest.to_vec();
        let body = body.clone();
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
                let res =
                    sub.lower_lambda_with_pats(&rest_owned, &body, unmatched_rest, &env2, &scope2);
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
        arms: Vec<PatArm<'_>>,
        unmatched: FrontendExpr,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let none = BTreeMap::new();
        let compiled = compile_pat_arms_or(sv, arms, unmatched, &none, scope, &mut self.fresh);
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
            let items = bb
                .child_rule("BlockAt")
                .map(|b| b.child_rules("SeqItem"))
                .unwrap_or_default();
            return self.lower_computation(builder_te, ae, &items, env, scope);
        }

        if let Some(at) = ah.child_rule("Atomic") {
            let head_path = self.simple_path(at);
            if let Some(path) = head_path.filter(|_| !self.is_force(at))
                && self.known_function(at, env)?.is_none()
                && let Some(r) = self.resolve_name(&path)
                && let Some(specs) = self.lookup_param_specs(r.symbol())
            {
                let raw_args: Vec<&CstNode> = if let [only] = arg_nodes.as_slice()
                    && let Some(pb) = crate::typeck::core_of(only).child_rule("ParenBody")
                {
                    paren_body_arg_nodes(pb)
                } else {
                    arg_nodes.clone()
                };
                if specs.iter().any(|s| s.optional) || args_have_named_arg(&raw_args, &specs) {
                    let call_args =
                        self.lower_call_args_with_specs(ae, &specs, &raw_args, env, scope)?;
                    return Ok(self.apply_resolved(r, call_args));
                }
            }
        }

        let mut args = Vec::with_capacity(arg_nodes.len());
        for an in arg_nodes {
            args.push(self.lower_arg_expr(an, env, scope)?);
        }

        if let Some(at) = ah.child_rule("Atomic") {
            let head_path = self.simple_path(at);
            if let Some(path) = head_path.filter(|_| !self.is_force(at)) {
                if let Some((f, _)) = self.known_function(at, env)? {
                    let args = args.into_iter().map(|a| a.expr).collect();
                    let call = mimoid_lang_common::ir::call_closure(f.expr, args);
                    return Ok(TypedExpr::scalar(call));
                }
                if let Some(f) = self.partial_format(at, &path, &args, self.type_at(ae), env)? {
                    return Ok(f);
                }
                let expected_ret = self.type_at(ae).filter(is_determined);
                return self.lower_fsharp_call(at, &path, args, expected_ret.as_ref(), env, scope);
            }
        }

        let callee = self.lower_app_head(ah, env, scope)?;
        Ok(TypedExpr::scalar(mimoid_lang_common::ir::call_closure(
            callee.expr,
            args.into_iter().map(|a| a.expr).collect(),
        )))
    }

    /// A call `path args`: a local function or closure, then a name resolved against the
    /// modules (ADR 0052), then a builtin; anything else is an `unresolved name` error at
    /// `node`.
    fn lower_fsharp_call(
        &mut self,
        node: &CstNode,
        path: &[String],
        args: Vec<TypedExpr>,
        expected_ret: Option<&Ty>,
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
                let mut args = args;
                let rest = args.split_off(arity);
                let mut call_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
                call_args.extend(args.into_iter().map(|a| a.expr));
                let call = TypedExpr {
                    expr: app(sym, call_args),
                    is_float: ret_float,
                    is_array: false,
                    is_string: false,
                    type_name: None,
                    ty: None,
                };
                return Ok(apply_result(call, rest));
            }
            if let Some(
                b @ (Binding::Val { .. } | Binding::MutCell { .. } | Binding::InlineVal(_)),
            ) = env.get(raw)
            {
                let callee = self.eval_binding(b);
                return Ok(TypedExpr::scalar(mimoid_lang_common::ir::call_closure(
                    callee.expr,
                    args.into_iter().map(|a| a.expr).collect(),
                )));
            }
            if !self.is_stdlib_unit && !self.is_defined(raw) && is_builtin_call(path, args.len()) {
                return self.builtin_call(node, path, args);
            }
        }
        if path.len() >= 2
            && let Some(mut recv) = env.get(&path[0]).map(|b| self.eval_binding(b)).or_else(|| {
                if self.resolve_name(path).is_some() {
                    return None;
                }
                self.resolve_name(&path[..1])
                    .filter(|r| matches!(r, Resolved::Func { arity: 0, .. }))
                    .map(|r| self.resolved_value(r))
            })
        {
            let recv_node = node.child_rule("AtomCore").unwrap_or(node);
            let start = place_of(node).0;
            let dot_pfs: Vec<&CstNode> = node
                .child_rules("PostFix")
                .into_iter()
                .filter(|p| p.child_rule("DotTarget").is_some())
                .collect();
            recv = self.typed(place_of(recv_node), recv);
            let mut recv_place = place_of(recv_node);
            for (idx, member) in path[1..path.len() - 1].iter().enumerate() {
                recv = self.resolve_dot_member(node, recv, member, scope)?;
                if let Some(pf) = dot_pfs.get(idx) {
                    recv_place = (start, place_of(pf).1);
                    recv = self.typed(recv_place, recv);
                }
            }
            let last = path.last().unwrap();
            if last == "Equals" && recv.is_string && args.len() == 1 {
                return self.string_equals_instance(node, recv, args.into_iter().next().unwrap());
            }
            if matches!(last.as_str(), "StartsWith" | "EndsWith")
                && recv.is_string
                && args.len() == 1
            {
                return Ok(self.string_starts_or_ends(
                    recv,
                    args.into_iter().next().unwrap(),
                    last == "EndsWith",
                ));
            }
            if last == "Split" && recv.is_string && args.len() == 1 {
                return Ok(self.string_split_instance(recv, args.into_iter().next().unwrap()));
            }
            if recv.ty.as_ref() == Some(&Ty::con(REGEX)) {
                match (last.as_str(), args.as_slice()) {
                    ("IsMatch", [arg]) => return Ok(self.regex_is_match(recv, arg.clone())),
                    ("Match", [arg]) => return Ok(self.regex_match(recv, arg.clone())),
                    ("Replace", [arg]) => return Ok(self.regex_replace(recv, arg.clone())),
                    _ => {}
                }
            }
            if recv
                .ty
                .as_ref()
                .and_then(|t| argument_of(t, HASH_SET))
                .is_some()
            {
                match (last.as_str(), args.as_slice()) {
                    ("Add", [arg]) => return Ok(self.hash_set_add(recv, arg.clone())),
                    ("Contains", [arg]) => return Ok(self.hash_set_contains(recv, arg.clone())),
                    ("Remove", [arg]) => return Ok(self.hash_set_remove(recv, arg.clone())),
                    ("Clear", [_]) => return Ok(self.hash_set_clear(recv)),
                    _ => {}
                }
            }
            if recv.ty.as_ref() == Some(&Ty::con(CULTURE_INFO))
                && matches!((last.as_str(), args.as_slice()), ("ToString", [_]))
            {
                return Ok(self.culture_info_to_string(recv));
            }
            if recv.ty.as_ref() == Some(&Ty::con(STRING_BUILDER)) {
                match (last.as_str(), args.as_slice()) {
                    ("Append", [arg]) => {
                        return self.string_builder_append(recv, arg.clone(), false);
                    }
                    ("AppendLine", [arg]) => {
                        return self.string_builder_append(recv, arg.clone(), true);
                    }
                    ("AppendFormat", [arg]) => {
                        return self.string_builder_append_format(node, recv, arg.clone());
                    }
                    ("Remove", [arg]) => {
                        return Ok(self.string_builder_remove(recv, arg.clone()));
                    }
                    ("ToString", [_]) => {
                        return Ok(self.string_builder_to_string(recv));
                    }
                    ("Clear", [_]) => {
                        return Ok(self.string_builder_clear(recv));
                    }
                    _ => {}
                }
            }
            if recv.ty.as_ref() == Some(&Ty::con(TEXT_READER)) {
                match (last.as_str(), args.as_slice()) {
                    ("Peek", [_]) => return Ok(self.text_reader_step(recv, false)),
                    ("Read", [_]) => return Ok(self.text_reader_step(recv, true)),
                    _ => {}
                }
            }
            if recv
                .ty
                .as_ref()
                .and_then(|t| argument_of(t, RESIZE_ARRAY))
                .is_some()
            {
                match (last.as_str(), args.as_slice()) {
                    ("Add", [arg]) => return Ok(self.resize_array_add(recv, arg.clone())),
                    ("Clear", [_]) => return Ok(self.resize_array_clear(recv)),
                    ("ToArray", [_]) => return Ok(self.resize_array_to_array(recv)),
                    _ => {}
                }
            }
            if is_dictionary_expr(&recv) {
                match (last.as_str(), args.as_slice()) {
                    ("TryGetValue", [arg]) => {
                        return Ok(self.dictionary_try_get(recv, arg.clone()));
                    }
                    ("Add", [arg]) => return Ok(self.dictionary_add(recv, arg.clone())),
                    ("ContainsKey", [arg]) => {
                        return Ok(self.dictionary_contains_key(recv, arg.clone()));
                    }
                    ("Remove", [arg]) => return Ok(self.dictionary_remove(recv, arg.clone())),
                    ("Clear", [_]) => return Ok(self.dictionary_clear(recv)),
                    _ => {}
                }
            }
            if last == "GetEnumerator"
                && args.len() == 1
                && self.is_enumerable_at(recv_place, &recv)
            {
                return Ok(self
                    .call_library(node, ["__Sequence", "__getEnumerator"], vec![recv])?
                    .with_type_name(Some(ENUMERATOR.to_owned())));
            }
            if last == "HasFlag"
                && self.is_enum_expr(&recv)
                && let [flag] = args.as_slice()
            {
                return Ok(self.enum_has_flag(recv, flag.clone()));
            }
            if let [arg] = args.as_slice()
                && let Some(ref tname) = recv.type_name
                && let Some(ti) = self.owner_of(tname, last)
                && let Some((fn_sym, _, false, false)) = self.resolve_overload(&ti, last, arg)
            {
                let ret_ty = self.lookup_ret_type(&fn_sym);
                let call = app(fn_sym, vec![recv.expr, arg.expr.clone()]);
                return Ok(TypedExpr::scalar(call).with_type_name(ret_ty));
            }
            recv = self.resolve_dot_member(node, recv, last, scope)?;
            return Ok(TypedExpr::scalar(mimoid_lang_common::ir::call_closure(
                recv.expr,
                args.into_iter().map(|a| a.expr).collect(),
            )));
        }
        if !self.is_stdlib_unit
            && matches!(path, [m, f] if m == "Printf" && f != "failwithf" && format::PRINTERS.contains(&f.as_str()))
        {
            return self.builtin_call(node, &path[1..], args);
        }
        if let [name] = path
            && let [l, r] = args.as_slice()
            && !self.is_defined(name)
            && let Some(e) = self.choose_order(name, l, r)
        {
            return Ok(e);
        }
        if let Some(r) = self.resolve_name(path) {
            if let Resolved::Func { ref sym, arity, .. } = r
                && args.len() == arity
                && self.inline_depth < 8
            {
                let arg_tys: Option<Vec<Ty>> = args
                    .iter()
                    .map(|a| a.ty.clone().filter(is_determined))
                    .collect();
                if let Some(arg_tys) = arg_tys
                    && (self.inline_defs.contains_key(sym)
                        || (!self.is_stdlib_unit && self.env.inference.needs.contains_key(sym)))
                    && let Some((spec_sym, ret_ty)) =
                        self.specialize_inline_fn(sym, &arg_tys, expected_ret)?
                {
                    let call_args = args.into_iter().map(|a| a.expr).collect();
                    let is_float = ret_ty == Ty::con(FLOAT) || ret_ty == Ty::con(FLOAT32);
                    let is_string = ret_ty == Ty::con(STRING);
                    let out = TypedExpr {
                        expr: app(spec_sym, call_args),
                        is_float,
                        is_array: ret_ty.head_con() == Some(crate::typeck::ARRAY),
                        is_string,
                        type_name: None,
                        ty: is_determined(&ret_ty).then_some(ret_ty),
                    };
                    return Ok(out);
                }
                if args
                    .iter()
                    .all(|a| a.ty.is_some() || a.is_float || a.is_string)
                    && let Some((params, blk)) = self.inline_fns.get(sym).cloned()
                {
                    let mut inl_env = BTreeMap::new();
                    let mut inl_scope = BTreeSet::new();
                    let mut bindings = Vec::with_capacity(args.len());
                    for (pname, arg) in params.into_iter().zip(args) {
                        let tmp = self.fresh.fresh("_inl");
                        let val = TypedExpr {
                            expr: var(&tmp),
                            ..arg.clone()
                        };
                        inl_scope.insert(tmp.clone());
                        inl_env.insert(pname, Binding::InlineVal(val));
                        bindings.push((tmp, arg.expr));
                    }
                    self.inline_depth += 1;
                    let res = self.lower_block(&blk, &inl_env, &inl_scope);
                    self.inline_depth -= 1;
                    let mut out = res?;
                    for (tmp, expr) in bindings.into_iter().rev() {
                        out.expr = let_in(tmp, expr, out.expr);
                    }
                    return Ok(out);
                }
            }
            return Ok(self.apply_resolved(r, args));
        }
        if !self.is_stdlib_unit && qualified_failwithf(path) {
            return self.builtin_call(node, &path[path.len() - 1..], args);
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
        if let ([name], [argument]) = (path, args.as_slice()) {
            if name == "reraise"
                && let Some(exception) = env.get(CAUGHT)
            {
                let exception = self.eval_binding(exception).expr;
                return Ok(TypedExpr::scalar(throw_expr(exception)));
            }
            if name == "Failure" {
                let message = argument.expr.clone();
                let made = exceptions::exception(str_lit(exceptions::ROOT), message);
                return Ok(TypedExpr::scalar(made).of_type(&Ty::con(EXN)));
            }
        }
        if is_builtin_call(path, args.len()) {
            return self.builtin_call(node, path, args);
        }
        if !self.is_stdlib_unit && is_string_join(path) && self.resolve_name(path).is_none() {
            return self.string_join(node, args);
        }
        if !self.is_stdlib_unit && is_string_concat(path) && self.resolve_name(path).is_none() {
            return self.string_concat(node, args);
        }
        if !self.is_stdlib_unit && is_string_format(path) && self.resolve_name(path).is_none() {
            return self.string_format(node, args);
        }
        if !self.is_stdlib_unit
            && is_object_reference_equals(path)
            && self.resolve_name(path).is_none()
        {
            return self.object_reference_equals(node, args);
        }
        if !self.is_stdlib_unit && is_string_equals(path) && self.resolve_name(path).is_none() {
            return self.string_equals(node, args);
        }
        if !self.is_stdlib_unit
            && let Some(upper) = char_change_case(path)
            && self.resolve_name(path).is_none()
            && let [arg] = args.as_slice()
        {
            return Ok(self.char_change_case_expr(upper, arg.clone()));
        }
        if !self.is_stdlib_unit
            && let Some(pred) = double_predicate(path)
            && self.resolve_name(path).is_none()
            && let [arg] = args.as_slice()
        {
            return Ok(self.double_predicate_expr(pred, arg.clone()));
        }
        if !self.is_stdlib_unit
            && is_char_get_unicode_category(path)
            && self.resolve_name(path).is_none()
            && let [arg] = args.as_slice()
        {
            return Ok(self.char_get_unicode_category_expr(arg.clone()));
        }
        if !self.is_stdlib_unit
            && is_string_is_null_or_empty(path)
            && self.resolve_name(path).is_none()
            && let [arg] = args.as_slice()
        {
            return Ok(self.string_is_null_or_empty_expr(arg.clone()));
        }
        if !self.is_stdlib_unit
            && let Some(pred) = char_predicate(path)
            && self.resolve_name(path).is_none()
            && let [arg] = args.as_slice()
        {
            return Ok(self.char_predicate_expr(pred, arg.clone()));
        }
        if !self.is_stdlib_unit
            && let Some(target) = try_parse_target(path)
            && self.resolve_name(path).is_none()
            && let [arg] = args.as_slice()
        {
            let parts = arg
                .ty
                .as_ref()
                .and_then(crate::typeck::tuple_items)
                .unwrap_or_default();
            if parts.len() == 3
                || matches!(
                    &arg.expr,
                    FrontendExpr::MakeCon {
                        tag: TAG_TUPLE3,
                        fields,
                        ..
                    } if fields.len() == 3
                )
            {
                return match &arg.expr {
                    FrontendExpr::MakeCon {
                        tag: TAG_TUPLE3,
                        fields,
                        ..
                    } if fields.len() == 3 => Ok(self.try_parse_styled_expr(
                        target,
                        fields[0].clone(),
                        fields[1].clone(),
                        fields[2].clone(),
                    )),
                    _ => {
                        let [sv, stv, pv] = ["_tps", "_tpst", "_tpp"].map(|n| self.fresh.fresh(n));
                        let body = self
                            .try_parse_styled_expr(target, var(&sv), var(&stv), var(&pv))
                            .expr;
                        Ok(TypedExpr::scalar(case_expr(
                            arg.expr.clone(),
                            vec![FrontendAlt {
                                tag: TAG_TUPLE3,
                                ctor_name: "_Tuple3".to_owned(),
                                bindings: vec![sv, stv, pv],
                                body,
                            }],
                            None,
                        ))
                        .of_type(&crate::typeck::tuple(vec![
                            Ty::con(crate::typeck::BOOL),
                            Ty::con(target),
                        ])))
                    }
                };
            }
            return Ok(self.try_parse_expr(target, arg.clone()));
        }
        if !self.is_stdlib_unit && self.is_regex_path(path) && self.resolve_name(path).is_none() {
            return self.new_regex(node, args);
        }
        if !self.is_stdlib_unit
            && matches!(
                path.iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .as_slice(),
                ["lock"]
                    | ["Operators", "lock"]
                    | ["Microsoft", "FSharp", "Core", "Operators", "lock"]
            )
            && self.resolve_name(path).is_none()
            && let [lock_obj, action] = args.as_slice()
        {
            let lv = self.fresh.fresh("_lock");
            let body = mimoid_lang_common::ir::call_closure(action.expr.clone(), vec![unit()]);
            let out = TypedExpr::scalar(let_in(lv, lock_obj.expr.clone(), body));
            return Ok(match self.type_at(node) {
                Some(ty) => out.of_type(&ty),
                None => out,
            });
        }
        if !self.is_stdlib_unit
            && matches!(
                path.iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .as_slice(),
                ["sign"]
                    | ["Operators", "sign"]
                    | ["Microsoft", "FSharp", "Core", "Operators", "sign"]
            )
            && self.resolve_name(path).is_none()
            && let [arg] = args.as_slice()
        {
            return Ok(self.sign_expr(arg.clone()));
        }
        if !self.is_stdlib_unit && is_hash_set(path) && self.resolve_name(path).is_none() {
            let expected = self.type_at(node);
            return self.new_hash_set(node, args, expected.as_ref());
        }
        if !self.is_stdlib_unit && is_resize_array(path) && self.resolve_name(path).is_none() {
            let expected = self.type_at(node);
            return self.new_resize_array(node, args, expected.as_ref());
        }
        if !self.is_stdlib_unit && is_dictionary(path) && self.resolve_name(path).is_none() {
            let expected = self.type_at(node);
            return self.new_dictionary(node, args, expected.as_ref());
        }
        if !self.is_stdlib_unit && is_system_string_ctor(path) && self.resolve_name(path).is_none()
        {
            return self.new_system_string(node, args);
        }
        if !self.is_stdlib_unit && is_string_builder(path) && self.resolve_name(path).is_none() {
            let args = match args.as_slice() {
                [a] if a.ty.as_ref() == Some(&Ty::con(crate::typeck::UNIT))
                    || matches!(a.expr, FrontendExpr::MakeCon { tag: 0, ref fields, .. } if fields.is_empty()) =>
                {
                    Vec::new()
                }
                _ => args,
            };
            return self.new_string_builder(node, args);
        }
        if !self.is_stdlib_unit
            && is_string_reader(path)
            && self.resolve_name(path).is_none()
            && let [arg] = args.as_slice()
        {
            return Ok(self.new_string_reader(arg.clone()));
        }
        if let Some(name) = self.exception_named(path) {
            return self.new_exception(node, name, args);
        }
        Err(self.unresolved(node, path))
    }

    /// Apply a resolved constructor or function to `args`.
    fn apply_resolved(&mut self, r: Resolved, args: Vec<TypedExpr>) -> TypedExpr {
        match r {
            Resolved::Ctor { sym, arity, .. } if exceptions::is_declared(&sym) => {
                let mut args: Vec<FrontendExpr> = args.into_iter().map(|a| a.expr).collect();
                if arity > 1
                    && let [FrontendExpr::MakeCon { fields, .. }] = args.as_slice()
                    && fields.len() == arity
                {
                    args = fields.clone();
                }
                self.declared_exception(sym, arity, args)
            }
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
                let mut args = args;
                let mut rest = args.split_off(arity);
                if !rest.is_empty() && self.is_class_constructor(&sym) {
                    // `T()` of a class whose constructor has no parameters
                    rest.clear();
                }
                let call = TypedExpr {
                    is_array: is_fsharp_core_array_ret(&sym),
                    is_string: is_fsharp_core_string_ret(&sym),
                    type_name: self.lookup_ret_type(&sym),
                    ty: None,
                    expr: app(sym, args.into_iter().map(|a| a.expr).collect()),
                    is_float: ret_float,
                };
                apply_result(call, rest)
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
            raise(exceptions::ARGUMENT, message),
            prim(PrimOp::ArrayNew, vec![var(&n), int(0)]),
        );
        let_in(n, count, body)
    }

    /// The call of the builtin `path` at `node`, which stops when it needs the type of a number
    /// that is not known (ADR 0303, 5).
    fn builtin_call(
        &mut self,
        node: &CstNode,
        path: &[String],
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let name = path.join(".");
        if let Some(e) = self.format_call(node, &name, &args)? {
            return Ok(e);
        }
        if let ("raise", [e]) = (name.as_str(), args.as_slice()) {
            return self.raise_value(node, e.clone());
        }
        let is_number = integer::conversion(&name).is_some()
            || ["float", "double", "abs", "sqrt"].contains(&name.as_str());
        let operands: Vec<&TypedExpr> = args.iter().collect();
        let is_unknown = is_number && self.is_undetermined(&operands);
        self.lower_builtin_call(path, args)
            .or_else(|why| self.stop_at(node, &name, is_unknown, &why))
    }

    fn lower_builtin_call(
        &mut self,
        path: &[String],
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let joined = path.join(".");
        if joined == "string" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            return Ok(TypedExpr::string(self.string_of("string", "", a)?));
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
        if let Some(to) = integer::conversion(&joined)
            && args.len() == 1
        {
            return self.convert(&joined, to, args.into_iter().next().unwrap());
        }
        if (joined == "float" || joined == "double") && args.len() == 1 {
            return self.float_of(&joined, args.into_iter().next().unwrap());
        }
        if (joined == "float32" || joined == "single") && args.len() == 1 {
            return self.single_of(args.into_iter().next().unwrap());
        }
        if joined == "abs" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            if a.is_float {
                return Ok(TypedExpr::float(prim(PrimOp::FAbs, vec![a.expr])));
            }
            return self.integer_magnitude(a);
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
        if joined == "sqrt" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            if !a.is_float
                && let Some(ty) = &a.ty
            {
                return Err(operators::unsupported("sqrt", ty));
            }
            let single = self.is_single("sqrt", &a)?;
            let root = prim(PrimOp::FSqrt, vec![a.expr]);
            return Ok(TypedExpr::float(if single {
                self.round_to_single(root)
            } else {
                root
            }));
        }
        if joined == "isNull" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            return Ok(self.test_is_null(a));
        }
        if joined == "fst" && args.len() == 1 {
            return Ok(self.extract_tuple_elem(args.into_iter().next().unwrap().expr, 0));
        }
        if joined == "snd" && args.len() == 1 {
            return Ok(self.extract_tuple_elem(args.into_iter().next().unwrap().expr, 1));
        }
        if let ("failwith", [message]) = (joined.as_str(), args.as_slice()) {
            let error = raise(exceptions::ROOT, message.expr.clone());
            return Ok(TypedExpr::scalar(error));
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
            let unsupported = || error_at(ah, "unsupported cast `downcast`");
            let e = ah.child_rule("AppExpr").ok_or_else(unsupported)?;
            let ty = self.type_at(ah).ok_or_else(unsupported)?;
            let x = self.lower_app_expr(e, env, scope)?;
            let is_object = x.ty.as_ref().is_some_and(boxes::is_object);
            let x = is_object.then_some(x.expr).ok_or_else(unsupported)?;
            return self.downcast_object(x, &ty, ah).ok_or_else(unsupported);
        }
        if ah.has_token("upcast")
            && let Some(e) = ah.child_rule("AppExpr")
        {
            return self.lower_app_expr(e, env, scope);
        }
        if let Some(new) = ah.child_rule("NewExpr") {
            return self.lower_new(new, env, scope);
        }
        if ah.has_token("lazy")
            && let Some(e) = ah.child_rule("AppExpr")
        {
            let value = self.lower_app_expr(e, env, scope)?;
            return Ok(self.lazy_value(value.expr));
        }
        if ah.has_token("lazy")
            && let Some(e) = ah.child_rule("KeywordExpr")
        {
            let value = self.lower_keyword_expr(e, env, scope)?;
            return Ok(self.lazy_value(value.expr));
        }
        // `assert`
        Err(unsupported_expression(ah))
    }

    fn lower_atomic(
        &mut self,
        at: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        self.lower_atomic_to(at, &at.child_rules("PostFix"), env, scope)
    }

    /// The part of the expression `at` that ends with the last of `pfs`, its first postfixes.
    fn lower_atomic_to(
        &mut self,
        at: &CstNode,
        pfs: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let ac = at.child_rule("AtomCore").ok_or("Atomic missing AtomCore")?;
        // The place of the expression that ends with a postfix.
        let place_to = |pf: &CstNode| (place_of(at).0, place_of(pf).1);
        if let Some((f, taken)) = self.known_function(at, env)?
            && taken <= pfs.len()
        {
            let mut result = f;
            for pf in &pfs[taken..] {
                let e = self.apply_postfix(result, pf, env, scope)?;
                result = self.typed(place_to(pf), e);
            }
            return Ok(result);
        }
        if pfs.is_empty() {
            return self.lower_atom_core(ac, env, scope);
        }

        let mut start_override: Option<(TypedExpr, usize)> = None;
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
            let parts = self.path_of_names(base_tok, &pfs[..n_static]);
            let rest = &pfs[n_static..];
            // `Node(B, l, k, v, r)` / `Util.T(1, 2)` / `myRegex.Match(s)`: a call whose argument is
            // parenthesized.
            if let Some(paren) = rest.first()
                && paren.has_token("(")
            {
                if parts.len() >= 2
                    && self.resolve_name(&parts).is_none()
                    && let Some(prefix_r) = self.resolve_name(&parts[..parts.len() - 1])
                    && let Some(last_name) = parts.last()
                    && let Some(ba) = paren
                        .child_rule("ParenBody")
                        .and_then(|pb| pb.child_rule("BlockAt"))
                {
                    let recv_place = if n_static >= 2 {
                        (place_of(ac).0, place_of(pfs[n_static - 2]).1)
                    } else {
                        place_of(ac)
                    };
                    let val = self.resolved_value(prefix_r);
                    let recv = self.typed(recv_place, val);
                    if recv.ty.as_ref() == Some(&Ty::con(REGEX)) {
                        let arg = self.lower_block_at(ba, env, scope)?;
                        let next = match last_name.as_str() {
                            "IsMatch" => Some(self.regex_is_match(recv, arg)),
                            "Match" => Some(self.regex_match(recv, arg)),
                            "Replace" => Some(self.regex_replace(recv, arg)),
                            _ => None,
                        };
                        if let Some(e) = next {
                            let mut res = self.typed(place_to(paren), e);
                            for pf in &rest[1..] {
                                let e = self.apply_postfix(res, pf, env, scope)?;
                                res = self.typed(place_to(pf), e);
                            }
                            return Ok(res);
                        }
                    }
                }
                if !self.is_stdlib_unit
                    && is_object_reference_equals(&parts)
                    && self.resolve_name(&parts).is_none()
                    && let Some(pb) = paren.child_rule("ParenBody")
                    && let Some(ba) = pb.child_rule("BlockAt")
                    && let core = crate::typeck::core_of(ba)
                    && core.kind == "TupleExpr"
                    && let items = core.child_rules("RangeExpr")
                    && items.len() == 2
                {
                    let a = self.lower_range_expr(items[0], env, scope)?;
                    let b = self.lower_range_expr(items[1], env, scope)?;
                    let e = self.object_reference_equals_pair(
                        a.expr,
                        a.ty.as_ref(),
                        b.expr,
                        b.ty.as_ref(),
                    );
                    let mut res = self.typed(place_to(paren), e);
                    for pf in &rest[1..] {
                        let e = self.apply_postfix(res, pf, env, scope)?;
                        res = self.typed(place_to(pf), e);
                    }
                    return Ok(res);
                }
                if !self.is_stdlib_unit
                    && is_string_format(&parts)
                    && self.resolve_name(&parts).is_none()
                    && let Some(pb) = paren.child_rule("ParenBody")
                    && let Some(ba) = pb.child_rule("BlockAt")
                    && let core = crate::typeck::core_of(ba)
                    && core.kind == "TupleExpr"
                    && let items = core.child_rules("RangeExpr")
                    && items.len() >= 2
                {
                    let fmt = self.lower_range_expr(items[0], env, scope)?;
                    let mut rest_items = Vec::with_capacity(items.len() - 1);
                    for item in &items[1..] {
                        let lowered = self.lower_range_expr(item, env, scope)?;
                        rest_items.push((lowered.expr, lowered.ty));
                    }
                    let e = self.format_composite_parts(fmt.expr, rest_items)?;
                    let mut res = self.typed(place_to(paren), e);
                    for pf in &rest[1..] {
                        let e = self.apply_postfix(res, pf, env, scope)?;
                        res = self.typed(place_to(pf), e);
                    }
                    return Ok(res);
                }
                if let Some(r) = self.resolve_name(&parts)
                    && let Some(specs) = self.lookup_param_specs(r.symbol())
                    && (specs.iter().any(|s| s.optional)
                        || args_have_named_arg(&paren_arg_nodes(paren), &specs))
                {
                    let raw_args = paren_arg_nodes(paren);
                    let arg_t =
                        self.lower_call_args_with_specs(paren, &specs, &raw_args, env, scope)?;
                    let res = self.apply_resolved(r, arg_t);
                    let mut res = self.typed(place_to(paren), res);
                    for pf in &rest[1..] {
                        let e = self.apply_postfix(res, pf, env, scope)?;
                        res = self.typed(place_to(pf), e);
                    }
                    return Ok(res);
                }
                if parts.len() >= 2
                    && self.resolve_name(&parts).is_none()
                    && builtin_ctor(&parts).is_none()
                    && let Some(lit) = self
                        .lookup_literal(&parts[..parts.len() - 1], false)
                        .and_then(literal_to_typed_expr)
                {
                    let last_dot_idx = pfs[..n_static]
                        .iter()
                        .rposition(|pf| pf.has_token("."))
                        .unwrap_or(0);
                    let prev_end = pfs[..last_dot_idx]
                        .iter()
                        .rposition(|pf| pf.has_token("."))
                        .map_or(place_of(ac).1, |idx| place_of(pfs[idx]).1);
                    start_override =
                        Some((self.typed((place_of(ac).0, prev_end), lit), last_dot_idx));
                }
                if start_override.is_none() {
                    let arg_t = if let Some(pb) = paren.child_rule("ParenBody")
                        && let Some(ba) = pb.child_rule("BlockAt")
                    {
                        vec![self.lower_block_at(ba, env, scope)?]
                    } else if let Some(Resolved::Func { .. }) = self.resolve_name(&parts) {
                        vec![TypedExpr::scalar(unit())]
                    } else {
                        Vec::new()
                    };
                    let ty = self.type_at_place(place_to(paren));
                    let res = match self.partial_format(ac, &parts, &arg_t, ty.clone(), env)? {
                        Some(f) => f,
                        None => self.lower_fsharp_call(
                            ac,
                            &parts,
                            arg_t,
                            ty.as_ref().filter(|t| is_determined(t)),
                            env,
                            scope,
                        )?,
                    };
                    let mut res = self.typed(place_to(paren), res);
                    for pf in &rest[1..] {
                        let e = self.apply_postfix(res, pf, env, scope)?;
                        res = self.typed(place_to(pf), e);
                    }
                    return Ok(res);
                }
            }
            if start_override.is_none()
                && rest.is_empty()
                && parts.len() >= 2
                && let Some(last) = pfs.last()
            {
                let place = place_to(last);
                if let Some(e) = self
                    .lookup_literal(&parts, false)
                    .and_then(literal_to_typed_expr)
                {
                    return Ok(self.typed(place, e));
                }
                if is_invariant_culture(&parts) && self.resolve_name(&parts).is_none() {
                    return Ok(self.typed(place, self.invariant_culture_expr()));
                }
                if let Some(value) = self.builtin_enum_member(&parts)
                    && self.resolve_name(&parts).is_none()
                {
                    return Ok(self.typed(place, TypedExpr::scalar(int(value))));
                }
                if let Some((ty, bound)) = numeric_bound_value(&parts)
                    && self.resolve_name(&parts).is_none()
                {
                    let e = match bound {
                        NumericBound::Int(v) => TypedExpr::scalar(int(v)).of_type(&Ty::con(ty)),
                        NumericBound::Char(v) => {
                            TypedExpr::scalar(int(i64::from(v))).of_type(&Ty::con(ty))
                        }
                        NumericBound::Float(v) => {
                            TypedExpr::float(float_lit(v)).of_type(&Ty::con(ty))
                        }
                        NumericBound::Float32(v) => {
                            TypedExpr::float(float_lit(f64::from(v))).of_type(&Ty::con(ty))
                        }
                    };
                    return Ok(self.typed(place, e));
                }
                if is_object_reference_equals(&parts) && self.resolve_name(&parts).is_none() {
                    let pv = self.fresh.fresh("_rep");
                    let [av, bv] = ["_rea", "_reb"].map(|n| self.fresh.fresh(n));
                    let body = self
                        .object_reference_equals_pair(var(&av), None, var(&bv), None)
                        .expr;
                    let match_body = case_expr(
                        var(&pv),
                        vec![FrontendAlt {
                            tag: TAG_TUPLE2,
                            ctor_name: "_Tuple2".to_owned(),
                            bindings: vec![av, bv],
                            body,
                        }],
                        None,
                    );
                    let clo = self.lift_closure(vec![pv], match_body, &BTreeSet::new());
                    return Ok(self.typed(place, TypedExpr::scalar(clo)));
                }
                if let Some(target) = try_parse_target(&parts)
                    && self.resolve_name(&parts).is_none()
                {
                    let av = self.fresh.fresh("_tp");
                    let body = self.try_parse_expr(target, TypedExpr::string(var(&av)));
                    let clo = self.lift_closure(vec![av], body.expr, &BTreeSet::new());
                    return Ok(self.typed(place, TypedExpr::scalar(clo)));
                }
                if let Some(r) = self.resolve_name(&parts) {
                    if let Resolved::Func { ref sym, arity, .. } = r
                        && let Some(ty) = self.type_at_place(place)
                        && let Some(spec) = self.specialize_inline_value(sym, arity, &ty)?
                    {
                        return Ok(self.typed(place, spec));
                    }
                    let e = self.resolved_value(r);
                    return Ok(self.typed(place, e));
                }
                if let Some((sym, tag, arity)) = builtin_ctor(&parts) {
                    let e = self.resolved_value(Resolved::Ctor { sym, tag, arity });
                    return Ok(self.typed(place, e));
                }
                if let Some(lit) = self
                    .lookup_literal(&parts[..parts.len() - 1], false)
                    .and_then(literal_to_typed_expr)
                {
                    let last_dot_idx = pfs[..n_static]
                        .iter()
                        .rposition(|pf| pf.has_token("."))
                        .unwrap_or(0);
                    let prev_end = pfs[..last_dot_idx]
                        .iter()
                        .rposition(|pf| pf.has_token("."))
                        .map_or(place_of(ac).1, |idx| place_of(pfs[idx]).1);
                    start_override =
                        Some((self.typed((place_of(ac).0, prev_end), lit), last_dot_idx));
                } else if self.resolve_name(&parts[..1]).is_none()
                    && builtin_ctor(&parts[..1]).is_none()
                {
                    return Err(self.unresolved(ac, &parts));
                }
            }
        }

        let (mut cur, mut i) = match start_override {
            Some(pair) => pair,
            None => (self.lower_atom_core(ac, env, scope)?, 0),
        };
        while i < pfs.len() {
            if let Some(dt) = pfs[i].child_rule("DotTarget")
                && let Some(call) = pfs.get(i + 1)
                && call.has_token("(")
                && dot_target_name(dt) == "Split"
                && cur.is_string
            {
                let arg = if let Some(pb) = call.child_rule("ParenBody")
                    && let Some(ba) = pb.child_rule("BlockAt")
                {
                    self.lower_block_at(ba, env, scope)?
                } else {
                    TypedExpr::scalar(unit()).of_type(&Ty::con(crate::typeck::UNIT))
                };
                let e = self.string_split_instance(cur, arg);
                cur = self.typed(place_to(call), e);
                i += 2;
                continue;
            }
            if let Some(dt) = pfs[i].child_rule("DotTarget")
                && let Some(call) = pfs.get(i + 1)
                && call.has_token("(")
                && matches!(dot_target_name(dt).as_str(), "StartsWith" | "EndsWith")
                && cur.is_string
                && let Some(ba) = call
                    .child_rule("ParenBody")
                    .and_then(|pb| pb.child_rule("BlockAt"))
            {
                let arg = self.lower_block_at(ba, env, scope)?;
                let e = self.string_starts_or_ends(cur, arg, dot_target_name(dt) == "EndsWith");
                cur = self.typed(place_to(call), e);
                i += 2;
                continue;
            }
            if let Some(dt) = pfs[i].child_rule("DotTarget")
                && let Some(call) = pfs.get(i + 1)
                && call.has_token("(")
                && dot_target_name(dt) == "Equals"
                && cur.is_string
            {
                let arg = if let Some(pb) = call.child_rule("ParenBody")
                    && let Some(ba) = pb.child_rule("BlockAt")
                {
                    self.lower_block_at(ba, env, scope)?
                } else {
                    TypedExpr::scalar(unit())
                };
                let e = self.string_equals_instance(dt, cur, arg)?;
                cur = self.typed(place_to(call), e);
                i += 2;
                continue;
            }
            if let Some(dt) = pfs[i].child_rule("DotTarget")
                && let Some(call) = pfs.get(i + 1)
                && call.has_token("(")
                && cur.ty.as_ref() == Some(&Ty::con(REGEX))
                && let Some(ba) = call
                    .child_rule("ParenBody")
                    .and_then(|pb| pb.child_rule("BlockAt"))
            {
                let name = dot_target_name(dt);
                let arg = self.lower_block_at(ba, env, scope)?;
                let next = match name.as_str() {
                    "IsMatch" => Some(self.regex_is_match(cur.clone(), arg)),
                    "Match" => Some(self.regex_match(cur.clone(), arg)),
                    "Replace" => Some(self.regex_replace(cur.clone(), arg)),
                    _ => None,
                };
                if let Some(e) = next {
                    cur = self.typed(place_to(call), e);
                    i += 2;
                    continue;
                }
            }
            if let Some(dt) = pfs[i].child_rule("DotTarget")
                && let Some(call) = pfs.get(i + 1)
                && call.has_token("(")
                && cur
                    .ty
                    .as_ref()
                    .and_then(|t| argument_of(t, HASH_SET))
                    .is_some()
            {
                let name = dot_target_name(dt);
                let is_empty_call = call
                    .child_rule("ParenBody")
                    .and_then(|pb| pb.child_rule("BlockAt"))
                    .is_none();
                let arg = if is_empty_call {
                    TypedExpr::scalar(unit()).of_type(&Ty::con(crate::typeck::UNIT))
                } else {
                    let ba = call
                        .child_rule("ParenBody")
                        .and_then(|pb| pb.child_rule("BlockAt"))
                        .unwrap();
                    self.lower_block_at(ba, env, scope)?
                };
                let next = match name.as_str() {
                    "Add" if !is_empty_call => Some(self.hash_set_add(cur.clone(), arg)),
                    "Contains" if !is_empty_call => Some(self.hash_set_contains(cur.clone(), arg)),
                    "Remove" if !is_empty_call => Some(self.hash_set_remove(cur.clone(), arg)),
                    "Clear" if is_empty_call => Some(self.hash_set_clear(cur.clone())),
                    _ => None,
                };
                if let Some(e) = next {
                    cur = self.typed(place_to(call), e);
                    i += 2;
                    continue;
                }
            }
            if let Some(dt) = pfs[i].child_rule("DotTarget")
                && let Some(call) = pfs.get(i + 1)
                && call.has_token("(")
                && cur.ty.as_ref() == Some(&Ty::con(STRING_BUILDER))
            {
                let name = dot_target_name(dt);
                let is_empty_call = call
                    .child_rule("ParenBody")
                    .and_then(|pb| pb.child_rule("BlockAt"))
                    .is_none();
                let arg = if is_empty_call {
                    TypedExpr::scalar(unit()).of_type(&Ty::con(crate::typeck::UNIT))
                } else {
                    let ba = call
                        .child_rule("ParenBody")
                        .and_then(|pb| pb.child_rule("BlockAt"))
                        .unwrap();
                    self.lower_block_at(ba, env, scope)?
                };
                let next = match name.as_str() {
                    "Append" => Some(self.string_builder_append(cur.clone(), arg, false)?),
                    "AppendLine" => Some(self.string_builder_append(cur.clone(), arg, true)?),
                    "AppendFormat" => {
                        Some(self.string_builder_append_format(call, cur.clone(), arg)?)
                    }
                    "Remove" if !is_empty_call => {
                        Some(self.string_builder_remove(cur.clone(), arg))
                    }
                    "ToString" if is_empty_call => Some(self.string_builder_to_string(cur.clone())),
                    "Clear" if is_empty_call => Some(self.string_builder_clear(cur.clone())),
                    _ => None,
                };
                if let Some(e) = next {
                    cur = self.typed(place_to(call), e);
                    i += 2;
                    continue;
                }
            }
            if let Some(dt) = pfs[i].child_rule("DotTarget")
                && let Some(call) = pfs.get(i + 1)
                && call.has_token("(")
                && cur.ty.as_ref() == Some(&Ty::con(TEXT_READER))
                && call
                    .child_rule("ParenBody")
                    .and_then(|pb| pb.child_rule("BlockAt"))
                    .is_none()
            {
                let next = match dot_target_name(dt).as_str() {
                    "Peek" => Some(self.text_reader_step(cur.clone(), false)),
                    "Read" => Some(self.text_reader_step(cur.clone(), true)),
                    _ => None,
                };
                if let Some(e) = next {
                    cur = self.typed(place_to(call), e);
                    i += 2;
                    continue;
                }
            }
            if let Some(dt) = pfs[i].child_rule("DotTarget")
                && let Some(call) = pfs.get(i + 1)
                && call.has_token("(")
                && cur
                    .ty
                    .as_ref()
                    .and_then(|t| argument_of(t, RESIZE_ARRAY))
                    .is_some()
            {
                let name = dot_target_name(dt);
                let is_empty_call = call
                    .child_rule("ParenBody")
                    .and_then(|pb| pb.child_rule("BlockAt"))
                    .is_none();
                let arg = if is_empty_call {
                    TypedExpr::scalar(unit()).of_type(&Ty::con(crate::typeck::UNIT))
                } else {
                    let ba = call
                        .child_rule("ParenBody")
                        .and_then(|pb| pb.child_rule("BlockAt"))
                        .unwrap();
                    self.lower_block_at(ba, env, scope)?
                };
                let next = match name.as_str() {
                    "Add" if !is_empty_call => Some(self.resize_array_add(cur.clone(), arg)),
                    "Clear" if is_empty_call => Some(self.resize_array_clear(cur.clone())),
                    "ToArray" if is_empty_call => Some(self.resize_array_to_array(cur.clone())),
                    _ => None,
                };
                if let Some(e) = next {
                    cur = self.typed(place_to(call), e);
                    i += 2;
                    continue;
                }
            }
            if let Some(dt) = pfs[i].child_rule("DotTarget")
                && let Some(call) = pfs.get(i + 1)
                && call.has_token("(")
                && is_dictionary_expr(&cur)
            {
                let name = dot_target_name(dt);
                let is_empty_call = call
                    .child_rule("ParenBody")
                    .and_then(|pb| pb.child_rule("BlockAt"))
                    .is_none();
                let arg = if is_empty_call {
                    TypedExpr::scalar(unit()).of_type(&Ty::con(crate::typeck::UNIT))
                } else {
                    let ba = call
                        .child_rule("ParenBody")
                        .and_then(|pb| pb.child_rule("BlockAt"))
                        .unwrap();
                    self.lower_block_at(ba, env, scope)?
                };
                let next = match name.as_str() {
                    "TryGetValue" if !is_empty_call => {
                        Some(self.dictionary_try_get(cur.clone(), arg))
                    }
                    "Add" if !is_empty_call => Some(self.dictionary_add(cur.clone(), arg)),
                    "ContainsKey" if !is_empty_call => {
                        Some(self.dictionary_contains_key(cur.clone(), arg))
                    }
                    "Remove" if !is_empty_call => Some(self.dictionary_remove(cur.clone(), arg)),
                    "Clear" if is_empty_call => Some(self.dictionary_clear(cur.clone())),
                    _ => None,
                };
                if let Some(e) = next {
                    cur = self.typed(place_to(call), e);
                    i += 2;
                    continue;
                }
            }
            if let Some(dt) = pfs[i].child_rule("DotTarget")
                && let Some(call) = pfs.get(i + 1)
                && call.has_token("(")
                && dot_target_name(dt) == "GetEnumerator"
                && self.is_enumerable_at(
                    if i == 0 {
                        place_of(ac)
                    } else {
                        place_to(pfs[i - 1])
                    },
                    &cur,
                )
                && call
                    .child_rule("ParenBody")
                    .and_then(|pb| pb.child_rule("BlockAt"))
                    .is_none()
            {
                let e = self
                    .call_library(call, ["__Sequence", "__getEnumerator"], vec![cur.clone()])?
                    .with_type_name(Some(ENUMERATOR.to_owned()));
                cur = self.typed(place_to(call), e);
                i += 2;
                continue;
            }
            if let Some(dt) = pfs[i].child_rule("DotTarget")
                && let Some(call) = pfs.get(i + 1)
                && call.has_token("(")
                && dot_target_name(dt) == "HasFlag"
                && self.is_enum_expr(&cur)
                && let Some(ba) = call
                    .child_rule("ParenBody")
                    .and_then(|pb| pb.child_rule("BlockAt"))
            {
                let flag = self.lower_block_at(ba, env, scope)?;
                let e = self.enum_has_flag(cur.clone(), flag);
                cur = self.typed(place_to(call), e);
                i += 2;
                continue;
            }
            if let Some(dt) = pfs[i].child_rule("DotTarget")
                && let Some(call) = pfs.get(i + 1)
                && call.has_token("(")
                && cur.ty.as_ref() == Some(&Ty::con(CULTURE_INFO))
                && dot_target_name(dt) == "ToString"
                && call
                    .child_rule("ParenBody")
                    .and_then(|pb| pb.child_rule("BlockAt"))
                    .is_none()
            {
                let e = self.culture_info_to_string(cur.clone());
                cur = self.typed(place_to(call), e);
                i += 2;
                continue;
            }
            if let Some(dt) = pfs[i].child_rule("DotTarget")
                && let Some(call) = pfs.get(i + 1)
                && call.has_token("(")
                && let Some(ref tname) = cur.type_name
                && let Some(ti) = self.owner_of(tname, &dot_target_name(dt))
            {
                let mname = dot_target_name(dt);
                if ti.methods.contains_key(&overload_method_key(&mname, 1))
                    && let Some(ba) = call
                        .child_rule("ParenBody")
                        .and_then(|pb| pb.child_rule("BlockAt"))
                {
                    let arg = self.lower_block_at(ba, env, scope)?;
                    if let Some((fn_sym, _, false, false)) =
                        self.resolve_overload(&ti, &mname, &arg)
                    {
                        let ret_ty = self.lookup_ret_type(&fn_sym);
                        let e = TypedExpr::scalar(app(fn_sym, vec![cur.expr, arg.expr]))
                            .with_type_name(ret_ty);
                        cur = self.typed(place_to(call), e);
                        i += 2;
                        continue;
                    }
                }
                if let Some((fn_sym, _, false, false)) = ti.methods.get(&mname).cloned()
                    && let Some(specs) = self.lookup_param_specs(&fn_sym)
                {
                    let raw_args = paren_arg_nodes(call);
                    if specs.iter().any(|s| s.optional) || args_have_named_arg(&raw_args, &specs) {
                        let arg_t =
                            self.lower_call_args_with_specs(call, &specs, &raw_args, env, scope)?;
                        let ret_ty = self.lookup_ret_type(&fn_sym);
                        let mut call_args = vec![cur.expr];
                        call_args.extend(arg_t.into_iter().map(|a| a.expr));
                        let e = TypedExpr::scalar(app(&fn_sym, call_args)).with_type_name(ret_ty);
                        cur = self.typed(place_to(call), e);
                        i += 2;
                        continue;
                    }
                }
            }
            let e = self.apply_postfix(cur, pfs[i], env, scope)?;
            cur = self.typed(place_to(pfs[i]), e);
            i += 1;
        }
        Ok(cur)
    }

    /// `s.[first..last]` of a string, where a bound may be left out.
    fn text_slice(
        &mut self,
        s: TypedExpr,
        (first, last): (Option<&CstNode>, Option<&CstNode>),
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let mut bound = |bound: Option<&CstNode>, open: i64| match bound {
            Some(e) => Ok::<_, String>(self.lower_or_expr(e, env, scope)?.expr),
            None => Ok(int(open)),
        };
        let args = vec![s.expr, bound(first, 0)?, bound(last, i64::from(i32::MAX))?];
        let slice = app(choose::library("__textSlice"), args);
        Ok(TypedExpr::string(slice).of_type(&Ty::con(STRING)))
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
            if let Some(read) = self.lower_indexer(&recv, pf, env, scope)? {
                return Ok(read);
            }
            if recv.is_string
                && let Some(bounds) = slice_of(pf)
            {
                return self.text_slice(recv, bounds, env, scope);
            }
            let index = single_index(pf).ok_or_else(|| unsupported_expression(pf))?;
            if recv
                .ty
                .as_ref()
                .and_then(|t| argument_of(t, RESIZE_ARRAY))
                .is_some()
            {
                let index = self.lower_range_expr(index, env, scope)?;
                return Ok(self.resize_array_get(recv, index));
            }
            if is_dictionary_expr(&recv) {
                let index = self.lower_range_expr(index, env, scope)?;
                return Ok(self.dictionary_get(recv, index));
            }
            let is_list = |ty: &Ty| argument_of(ty, LIST).is_some();
            let function = if recv.is_array {
                Some("__arrayItem")
            } else if recv.is_string {
                Some("__unitItem")
            } else if recv.ty.as_ref().is_some_and(is_list) {
                None
            } else {
                let why = "unsupported index of a value that is not an array, a string or a list";
                return Err(error_at(pf, why));
            };
            let index = self.lower_range_expr(index, env, scope)?;
            return match function {
                Some(function) => {
                    let args = vec![recv.expr, index.expr];
                    Ok(TypedExpr::scalar(app(choose::library(function), args)))
                }
                None => self.call_library(pf, ["__CoreList", "__listItem"], vec![recv, index]),
            };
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
        let in_scope = |type_name: Option<&dyn Fn(&str) -> bool>| {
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
        let in_module = |path: &[String], type_name: Option<&dyn Fn(&str) -> bool>| {
            self.record_of(
                &self.resolve_module_ref(path, false)?,
                false,
                type_name,
                fields,
            )
        };
        let last = qual.last();
        let is_named = |key: &str| last.is_some_and(|name| name == plain_name(key));
        let (module, record) = match qual {
            [] => in_scope(None),
            [_] => in_module(qual, None).or_else(|| in_scope(Some(&is_named))),
            [module @ .., _] => {
                in_module(qual, None).or_else(|| in_module(module, Some(&is_named)))
            }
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
        type_name: Option<&dyn Fn(&str) -> bool>,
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
            .filter(|(_, name, _)| type_name.is_none_or(|is_named| is_named(name)))
            .max_by_key(|(_, _, (decl, ..))| *decl)?;
        let record = RecordDef {
            name: name.clone(),
            ctor: ctor.to_owned(),
            tag,
            mutable: self.mutable_fields(ctor, names.len()),
            fields: names.into_values().collect(),
            private: false,
            start: 0,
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
        if let Some(member) = self.lazy_member(&recv, prop, scope) {
            return Ok(member);
        }
        if let Some(ref tname) = recv.type_name
            && let Some(ti) = self.owner_of(tname, prop)
        {
            let ti = if ti.is_interface {
                self.interface_layout(ti)
                    .map_err(|why| error_at(node, &why))?
            } else {
                ti
            };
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
                let slot = case_expr(
                    recv.expr,
                    vec![FrontendAlt {
                        tag: vtag,
                        ctor_name: vsym.clone(),
                        bindings: binds,
                        body: var(slot_v),
                    }],
                    None,
                );
                let getter = ti.methods.get(prop).is_some_and(|m| m.2);
                return Ok(TypedExpr::scalar(if getter {
                    mimoid_lang_common::ir::call_closure(slot, vec![unit()])
                } else {
                    slot
                }));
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
        if prop == "Message" && recv.ty == Some(Ty::con(EXN)) {
            let message = exceptions::message(recv.expr);
            return Ok(TypedExpr::scalar(message).of_type(&Ty::con(STRING)));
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
        if recv.is_string && matches!(prop, "ToLowerInvariant" | "ToUpperInvariant") {
            let helper = self.string_change_case(prop == "ToUpperInvariant");
            let rv = self.fresh.fresh("_this_v");
            let u = self.fresh.fresh("_mp");
            let mut cap_scope = scope.clone();
            cap_scope.insert(rv.clone());
            let clo = self.lift_closure(vec![u], app(helper, vec![var(&rv)]), &cap_scope);
            return Ok(TypedExpr::scalar(let_in(rv, recv.expr, clo)));
        }
        if recv.is_string && matches!(prop, "StartsWith" | "EndsWith") {
            let rv = self.fresh.fresh("_this_v");
            let arg_v = self.fresh.fresh("_mp");
            let body = self.string_starts_or_ends(
                TypedExpr::string(var(&rv)),
                TypedExpr::string(var(&arg_v)),
                prop == "EndsWith",
            );
            let mut cap_scope = scope.clone();
            cap_scope.insert(rv.clone());
            let clo = self.lift_closure(vec![arg_v], body.expr, &cap_scope);
            return Ok(TypedExpr::scalar(let_in(rv, recv.expr, clo)));
        }
        if recv.is_string && prop == "Equals" {
            let rv = self.fresh.fresh("_this_v");
            let arg_v = self.fresh.fresh("_mp");
            let body = self.string_equals_instance(
                node,
                TypedExpr::string(var(&rv)),
                TypedExpr::scalar(var(&arg_v)),
            )?;
            let mut cap_scope = scope.clone();
            cap_scope.insert(rv.clone());
            let clo = self.lift_closure(vec![arg_v], body.expr, &cap_scope);
            return Ok(TypedExpr::scalar(let_in(rv, recv.expr, clo)));
        }
        if recv.is_string && prop == "Split" {
            let rv = self.fresh.fresh("_this_v");
            let arg_v = self.fresh.fresh("_mp");
            let body = self
                .string_split_instance(TypedExpr::string(var(&rv)), TypedExpr::scalar(var(&arg_v)));
            let mut cap_scope = scope.clone();
            cap_scope.insert(rv.clone());
            let clo = self.lift_closure(vec![arg_v], body.expr, &cap_scope);
            return Ok(TypedExpr::scalar(let_in(rv, recv.expr, clo)));
        }
        if recv.ty.as_ref() == Some(&Ty::con(REGEX_MATCH))
            && let Some(e) = self.regex_match_member(recv.clone(), prop)
        {
            return Ok(e);
        }
        if recv.ty.as_ref() == Some(&Ty::con(REGEX)) {
            match prop {
                "IsMatch" | "Match" | "Replace" => {
                    let rv = self.fresh.fresh("_this_v");
                    let arg_v = self.fresh.fresh("_mp");
                    let mut cap_scope = scope.clone();
                    cap_scope.insert(rv.clone());
                    let body = match prop {
                        "IsMatch" => self.regex_is_match(
                            TypedExpr::scalar(var(&rv)),
                            TypedExpr::string(var(&arg_v)),
                        ),
                        "Match" => self.regex_match(
                            TypedExpr::scalar(var(&rv)),
                            TypedExpr::string(var(&arg_v)),
                        ),
                        _ => self.regex_replace(
                            TypedExpr::scalar(var(&rv)),
                            TypedExpr::scalar(var(&arg_v)),
                        ),
                    };
                    let clo = self.lift_closure(vec![arg_v], body.expr, &cap_scope);
                    return Ok(TypedExpr::scalar(let_in(rv, recv.expr, clo)));
                }
                _ => {}
            }
        }
        if recv
            .ty
            .as_ref()
            .and_then(|t| argument_of(t, HASH_SET))
            .is_some()
        {
            match prop {
                "Count" => return Ok(self.hash_set_count(recv)),
                "Clear" => {
                    let rv = self.fresh.fresh("_this_v");
                    let u = self.fresh.fresh("_mp");
                    let mut cap_scope = scope.clone();
                    cap_scope.insert(rv.clone());
                    let body = self.hash_set_clear(TypedExpr::scalar(var(&rv)));
                    let clo = self.lift_closure(vec![u], body.expr, &cap_scope);
                    return Ok(TypedExpr::scalar(let_in(rv, recv.expr, clo)));
                }
                "Add" | "Contains" | "Remove" => {
                    let elem_ty = recv
                        .ty
                        .as_ref()
                        .and_then(|t| argument_of(t, HASH_SET))
                        .cloned();
                    let rv = self.fresh.fresh("_this_v");
                    let arg_v = self.fresh.fresh("_mp");
                    let mut cap_scope = scope.clone();
                    cap_scope.insert(rv.clone());
                    let set_expr = TypedExpr {
                        expr: var(&rv),
                        ty: recv.ty.clone(),
                        ..TypedExpr::scalar(var(&rv))
                    };
                    let item_expr = match elem_ty {
                        Some(ty) => TypedExpr::scalar(var(&arg_v)).of_type(&ty),
                        None => TypedExpr::scalar(var(&arg_v)),
                    };
                    let body = match prop {
                        "Add" => self.hash_set_add(set_expr, item_expr),
                        "Contains" => self.hash_set_contains(set_expr, item_expr),
                        _ => self.hash_set_remove(set_expr, item_expr),
                    };
                    let clo = self.lift_closure(vec![arg_v], body.expr, &cap_scope);
                    return Ok(TypedExpr::scalar(let_in(rv, recv.expr, clo)));
                }
                _ => {}
            }
        }
        if recv
            .ty
            .as_ref()
            .and_then(|t| argument_of(t, RESIZE_ARRAY))
            .is_some()
            && prop == "Count"
        {
            return Ok(self.resize_array_count(recv));
        }
        if is_dictionary_expr(&recv) && prop == "Count" {
            return Ok(self.dictionary_count(recv));
        }
        if recv.ty.as_ref() == Some(&Ty::con(CULTURE_INFO)) {
            if prop == "ToString" {
                let rv = self.fresh.fresh("_this_v");
                let u = self.fresh.fresh("_mp");
                let mut cap_scope = scope.clone();
                cap_scope.insert(rv.clone());
                let body = self.culture_info_to_string(TypedExpr::scalar(var(&rv)));
                let clo = self.lift_closure(vec![u], body.expr, &cap_scope);
                return Ok(TypedExpr::scalar(let_in(rv, recv.expr, clo)));
            }
            if let Some(e) = self.culture_info_prop(recv.clone(), prop) {
                return Ok(e);
            }
        }
        if recv.ty.as_ref() == Some(&Ty::con(STRING_BUILDER)) {
            match prop {
                "Length" => return Ok(self.string_builder_length(recv)),
                "ToString" => {
                    let rv = self.fresh.fresh("_this_v");
                    let u = self.fresh.fresh("_mp");
                    let mut cap_scope = scope.clone();
                    cap_scope.insert(rv.clone());
                    let body = self.string_builder_to_string(TypedExpr::scalar(var(&rv)));
                    let clo = self.lift_closure(vec![u], body.expr, &cap_scope);
                    return Ok(TypedExpr::scalar(let_in(rv, recv.expr, clo)));
                }
                "Clear" => {
                    let rv = self.fresh.fresh("_this_v");
                    let u = self.fresh.fresh("_mp");
                    let mut cap_scope = scope.clone();
                    cap_scope.insert(rv.clone());
                    let body = self.string_builder_clear(TypedExpr::scalar(var(&rv)));
                    let clo = self.lift_closure(vec![u], body.expr, &cap_scope);
                    return Ok(TypedExpr::scalar(let_in(rv, recv.expr, clo)));
                }
                "Append" | "AppendLine" => {
                    let rv = self.fresh.fresh("_this_v");
                    let arg_v = self.fresh.fresh("_mp");
                    let mut cap_scope = scope.clone();
                    cap_scope.insert(rv.clone());
                    let body = self.string_builder_append(
                        TypedExpr::scalar(var(&rv)),
                        TypedExpr::scalar(var(&arg_v)),
                        prop == "AppendLine",
                    )?;
                    let clo = self.lift_closure(vec![arg_v], body.expr, &cap_scope);
                    return Ok(TypedExpr::scalar(let_in(rv, recv.expr, clo)));
                }
                _ => {}
            }
        }
        let cands = self.records_with_field(prop);
        if !cands.is_empty() {
            let mut alts = Vec::with_capacity(cands.len());
            for (cname, tag, arity, idx) in &cands {
                let binds: Vec<String> = (0..*arity).map(|_| self.fresh.fresh("_rf")).collect();
                let field = var(&binds[*idx]);
                let body = if self.holds_cell(cname, *idx) {
                    prim(PrimOp::RefGet, vec![field])
                } else {
                    field
                };
                alts.push(FrontendAlt {
                    tag: *tag,
                    ctor_name: cname.clone(),
                    bindings: binds,
                    body,
                });
            }
            return Ok(TypedExpr::scalar(case_expr(recv.expr, alts, None)));
        }
        if prop == "Dispose" {
            return Ok(TypedExpr::scalar(self.dispose_member(node, recv.expr)));
        }
        Err(unresolved_at(node, prop))
    }

    fn is_enumerable_at(&self, place: mimoid_lang_common::infer::Place, recv: &TypedExpr) -> bool {
        self.is_enumerable_expr(recv)
            || self
                .active_table()
                .and_then(|t| t.get(place))
                .and_then(|t| t.head_con())
                .is_some_and(|c| matches!(c, SEQ | LIST | ARRAY | "Set" | HASH_SET | RESIZE_ARRAY))
    }

    fn is_enumerable_expr(&self, recv: &TypedExpr) -> bool {
        recv.is_array
            || recv.ty.as_ref().is_some_and(|t| {
                [SEQ, LIST, ARRAY, "Set", HASH_SET, RESIZE_ARRAY]
                    .iter()
                    .any(|c| argument_of(t, c).is_some())
            })
    }

    fn is_enum_expr(&self, recv: &TypedExpr) -> bool {
        recv.ty
            .as_ref()
            .and_then(|t| t.head_con())
            .is_some_and(|con| {
                matches!(
                    con,
                    STRING_COMPARISON
                        | STRING_SPLIT_OPTIONS
                        | REGEX_OPTIONS
                        | NUMBER_STYLES
                        | UNICODE_CATEGORY
                ) || self
                    .env
                    .inference
                    .runtime_types
                    .get(con)
                    .is_some_and(|r| matches!(r.kind, RuntimeKind::Enum { .. }))
            })
    }

    fn enum_has_flag(&mut self, recv: TypedExpr, flag: TypedExpr) -> TypedExpr {
        let [rv, fv] = ["_hfr", "_hff"].map(|n| self.fresh.fresh(n));
        let test = prim(
            PrimOp::Eq,
            vec![prim(PrimOp::BitAnd, vec![var(&rv), var(&fv)]), var(&fv)],
        );
        let body = let_in(rv, recv.expr, let_in(fv, flag.expr, test));
        TypedExpr::scalar(body).of_type(&Ty::con(BOOL))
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
        if (is_array_form(ac) || is_list_form(ac))
            && let Some(ba) = ac.child_rule("BlockAt")
            && !has_only_elements(ba)
        {
            return self.lower_comprehension(ac, ba, env, scope);
        }
        if is_array_form(ac) {
            let elems = self.lower_elements(ac, env, scope)?;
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
        if is_list_form(ac) {
            let elems = self.lower_elements(ac, env, scope)?;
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
        if is_unit_form(ac) || ac.has_token("begin") {
            return Ok(TypedExpr::scalar(unit()));
        }
        if let Some(bb) = ac.child_rule("BraceBody") {
            if let Some(oe) = bb.child_rule("ObjectExpr") {
                return self.lower_object_expr(oe, env, scope);
            }
            return self.lower_record(ac, bb, env, scope);
        }
        if let Some(c) = ac.child_rule("Const") {
            return match c.collect_text().trim() {
                "null" => Ok(self.null_value(ac)),
                _ => lower_const(c),
            };
        }
        if let Some(ka) = ac.child_rule("KeywordAtom") {
            let txt = ka.collect_text();
            return Ok(match txt.trim() {
                "true" => TypedExpr::scalar(bool_lit(true)),
                "false" => TypedExpr::scalar(bool_lit(false)),
                "null" => self.null_value(ac),
                // `base`, `global` and `_`
                _ => return Err(unsupported_expression(ac)),
            });
        }
        if let Some(id) = &atomic_base_ident(ac) {
            if let Some(b) = env.get(id) {
                return Ok(self.eval_binding(b));
            }
            if let Some(e) = self
                .lookup_literal(std::slice::from_ref(id), false)
                .and_then(literal_to_typed_expr)
            {
                return Ok(e);
            }
            if !self.is_defined(id)
                && let Some(ty) = self.type_at(ac)
                && let Some(f) = self
                    .function_value(id, &ty)
                    .map_err(|why| error_at(ac, &why))?
            {
                return Ok(f);
            }
            // ADR 0052, ADR 0079: this module, opened modules, then builtin constructors.
            if let Some(r) = self.resolve_name(std::slice::from_ref(id)) {
                if let Resolved::Func { ref sym, arity, .. } = r
                    && let Some(ty) = self.type_at(ac)
                    && let Some(spec) = self.specialize_inline_value(sym, arity, &ty)?
                {
                    return Ok(spec);
                }
                return Ok(self.resolved_value(r));
            }
            if let Some((sym, tag, arity)) = builtin_ctor(std::slice::from_ref(id)) {
                return Ok(self.resolved_value(Resolved::Ctor { sym, tag, arity }));
            }
            // The functions like `string` have an operation for each type.
            if matches!(id.as_str(), "float" | "double") {
                let param = self.fresh.fresh("_a");
                let message = format!(
                    "{}:{}",
                    self.file,
                    error_at(ac, &operators::undetermined(id))
                );
                let stop = mimoid_lang_common::ir::unsupported(&mut self.fresh, &message);
                let clo = self.lift_closure(vec![param], stop, &BTreeSet::new());
                return Ok(TypedExpr::scalar(clo));
            }
            return Err(if choose::is_chosen_by_argument(id) {
                error_at(ac, &operators::undetermined(id))
            } else {
                self.unresolved(ac, std::slice::from_ref(id))
            });
        }
        if ac.child_rule("ConstraintTypars").is_some() {
            return self.lower_srtp_trait_call(ac, env, scope);
        }
        // Quotations, anonymous records, active pattern names and the like
        Err(unsupported_expression(ac))
    }

    fn lower_srtp_trait_call(
        &mut self,
        ac: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let member = ac
            .child_rule("IdentOrOp")
            .map(|n| n.collect_text().trim().to_owned())
            .unwrap_or_default();
        let is_static = ac
            .children
            .iter()
            .take_while(|c| c.kind != "IdentOrOp")
            .any(|c| {
                c.collect_text()
                    .split_whitespace()
                    .any(|w| w.trim_start_matches('(') == "static")
            });
        if is_static
            && member == "TryParse"
            && let Some(arg_expr) = ac.child_rule("TypedExpr")
            && let Some((str_node, out_node)) = crate::typeck::unwrap_srtp_tuple_pair(arg_expr)
        {
            let out_text = out_node.collect_text();
            let out_name = out_text.trim().strip_prefix('&').map(str::trim);
            let Some(name) = out_name else {
                return Err(error_at(
                    out_node,
                    "unsupported SRTP `TryParse` out argument (expected `&var`)",
                ));
            };
            let Some(Binding::MutCell { cell, .. }) = env.get(name) else {
                return Err(error_at(
                    out_node,
                    &format!(
                        "unsupported SRTP `TryParse` out variable `{name}` (expected mutable local)"
                    ),
                ));
            };
            let resolved_ty = self.type_at(out_node).or_else(|| self.type_at(ac));
            let Some(target) = resolved_ty.as_ref().and_then(|ty| match ty {
                Ty::Con(c) => match c.as_str() {
                    "bool" => Some(crate::typeck::BOOL),
                    "sbyte" => Some("sbyte"),
                    "byte" => Some("byte"),
                    "int16" => Some("int16"),
                    "uint16" => Some("uint16"),
                    "int" | "int32" => Some(crate::typeck::INT),
                    "uint32" => Some("uint32"),
                    "int64" => Some("int64"),
                    "uint64" => Some("uint64"),
                    "float" | "double" => Some(crate::typeck::FLOAT),
                    "float32" | "single" => Some(crate::typeck::FLOAT32),
                    "char" => Some(crate::typeck::CHAR),
                    _ => None,
                },
                _ => None,
            }) else {
                return Err(error_at(
                    ac,
                    &format!("unsupported SRTP `TryParse` target type `{resolved_ty:?}`"),
                ));
            };
            let cell = cell.clone();
            let str_te = self.lower_range_expr(str_node, env, scope)?;
            let parsed = self.try_parse_expr(target, str_te);
            let ok_v = self.fresh.fresh("_srtp_ok");
            let val_v = self.fresh.fresh("_srtp_val");
            let set_v = self.fresh.fresh("_srtp_set");
            let body = case_expr(
                parsed.expr,
                vec![FrontendAlt {
                    tag: TAG_TUPLE2,
                    ctor_name: "_Tuple2".to_owned(),
                    bindings: vec![ok_v.clone(), val_v.clone()],
                    body: let_in(
                        set_v,
                        prim(PrimOp::RefSet, vec![var(&cell), var(&val_v)]),
                        var(&ok_v),
                    ),
                }],
                None,
            );
            return Ok(TypedExpr::scalar(body).of_type(&Ty::con(crate::typeck::BOOL)));
        }
        Err(unsupported_expression(ac))
    }

    fn lower_object_expr(
        &mut self,
        oe: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let tname = oe
            .child_rule("AppType")
            .map(|at| written_key(&at.collect_text()))
            .unwrap_or_default();
        // Only `System.IDisposable` and an interface of the inputs have a table of their members,
        // and the table has the members of one interface.
        let interface = oe.child_rule("AppType").map(CstNode::collect_text);
        let is_disposable = interface.is_some_and(|name| self.is_disposable(&name));
        let info = if is_disposable {
            Some(Self::disposable_info())
        } else {
            self.lookup_type_info(&tname)
        };
        let info = info
            .map(|i| self.interface_layout(i))
            .transpose()
            .map_err(|why| error_at(oe, &why))?;
        let Some(TypeMemberInfo {
            vtable_sym: Some(sym),
            vtable_tag: Some(tag),
            vtable_slots: slots,
            methods,
            ..
        }) = info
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
            let member = mb.and_then(|mb| {
                let parsed = parse_member_binding_head(mb, false)?;
                let matches = methods
                    .get(&parsed.mname)
                    .is_some_and(|m| m.2 == parsed.is_prop);
                matches.then_some((parsed, mb.child_rule("Block")?))
            });
            let Some((parsed, blk)) = member else {
                return Err(unsupported_expression(md));
            };
            let mut env2 = env.clone();
            let mut scope2 = scope.clone();
            let mut pvars = Vec::new();
            let mut complex_pats = Vec::new();
            if parsed.is_prop {
                pvars.push(self.fresh.fresh("_unit"));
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
                let body = Body::Block(ba.clone());
                self.lower_lambda_with_pats(
                    &complex_pats,
                    &body,
                    incomplete_match(),
                    &env2,
                    &scope2,
                )?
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
            Binding::InlineVal(t) => t.clone(),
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
        builder: Option<&Builder>,
        unmatched: FrontendExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let ca = cs.child_rule("ClausesAt").unwrap();
        let mut steps: Vec<ClauseStep<'_>> = Vec::new();
        fn push_group<'a>(
            steps: &mut Vec<ClauseStep<'a>>,
            active: Option<(String, Vec<FrontendExpr>)>,
            pat: Pat,
            cl: &'a CstNode,
        ) {
            match steps.last_mut() {
                Some(ClauseStep::Group(g))
                    if match (&g.active, &active) {
                        (None, None) => true,
                        (Some((f, a)), Some((h, b))) => f == h && a.is_empty() && b.is_empty(),
                        _ => false,
                    } =>
                {
                    g.clauses.push((pat, cl));
                }
                _ => steps.push(ClauseStep::Group(ClauseGroup {
                    active,
                    clauses: vec![(pat, cl)],
                })),
            }
        }
        for cl in ca.child_rules("Clause") {
            if let Some((name, caps, case, aps)) = self.clause_active_case(cl, env) {
                let mut nested = Vec::new();
                let (fn_sym, mut args, pat) =
                    self.lower_active_clause(&name, case, &aps, cl, env, Some(&mut nested))?;
                let mut full_args = caps.clone();
                full_args.append(&mut args);
                if nested.is_empty() {
                    push_group(&mut steps, Some((fn_sym, full_args)), pat, cl);
                } else {
                    let ph = self.fresh.fresh("_na");
                    let mut all_nested = Vec::with_capacity(1 + nested.len());
                    all_nested.push(NestedActive {
                        placeholder: ph.clone(),
                        fn_sym,
                        caps,
                        args,
                        result_pat: pat,
                    });
                    all_nested.extend(nested);
                    steps.push(ClauseStep::Nested {
                        outer_pat: Pat::Var(ph),
                        nested: all_nested,
                        cl,
                    });
                }
                continue;
            }
            let pn = cl.child_rule("Pattern").unwrap();
            let top_po = pn
                .child_rule("Pattern")
                .is_none()
                .then(|| pn.child_rule("PatternOr"))
                .flatten();
            let top_ands = top_po
                .map(|po| po.child_rules("PatternAnd"))
                .unwrap_or_default();
            if top_ands.len() > 1 {
                let mut branches = Vec::with_capacity(top_ands.len());
                let mut any_nested = false;
                for and_n in top_ands {
                    let mut nested = Vec::new();
                    let pat = {
                        let mut ctx = PatExtract {
                            env,
                            nested: &mut nested,
                        };
                        self.lower_pattern_and_in(and_n, Some(&mut ctx))?
                    };
                    any_nested |= !nested.is_empty();
                    branches.push((pat, nested));
                }
                if !any_nested {
                    let mut iter = branches.into_iter().map(|(p, _)| p);
                    let first = iter.next().unwrap();
                    let pat = iter.fold(first, |acc, p| Pat::Or(Box::new(acc), Box::new(p)));
                    push_group(&mut steps, None, pat, cl);
                } else {
                    for (pat, nested) in branches {
                        if nested.is_empty() {
                            push_group(&mut steps, None, pat, cl);
                        } else {
                            steps.push(ClauseStep::Nested {
                                outer_pat: pat,
                                nested,
                                cl,
                            });
                        }
                    }
                }
                continue;
            }
            let mut nested = Vec::new();
            let pat = {
                let mut ctx = PatExtract {
                    env,
                    nested: &mut nested,
                };
                self.lower_pattern_in(pn, Some(&mut ctx))?
            };
            if nested.is_empty() {
                push_group(&mut steps, None, pat, cl);
            } else {
                steps.push(ClauseStep::Nested {
                    outer_pat: pat,
                    nested,
                    cl,
                });
            }
        }
        let mut rest = unmatched;
        for step in steps.into_iter().rev() {
            match step {
                ClauseStep::Group(g) => {
                    let target = match g.active {
                        Some(_) => self.fresh.fresh("_ap"),
                        None => sv.to_owned(),
                    };
                    let mut s2 = scope.clone();
                    s2.insert(target.clone());
                    let arms: Vec<PatArm<'static>> = g
                        .clauses
                        .into_iter()
                        .map(|(pat, cl)| self.clause_arm(pat, cl, builder, env))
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
                ClauseStep::Nested {
                    outer_pat,
                    nested,
                    cl,
                } => {
                    let u = self.fresh.fresh("_fu");
                    let fail_clo = self.lift_closure(vec![u], rest, scope);
                    let fail_v = self.fresh.fresh("_fail");
                    let fail_call =
                        mimoid_lang_common::ir::call_closure(var(&fail_v), vec![unit()]);
                    let mut s2 = scope.clone();
                    s2.insert(fail_v.clone());
                    let guard_te = cl.child_rule("TypedExpr").cloned();
                    let body = cl.child_rule("BlockAt").map(|b| Body::of_block(b, builder));
                    let missing = unsupported_expression(cl);
                    let base = LowerCtx {
                        entry_target: None,
                        ..self.clone()
                    };
                    let oe = env.clone();
                    let fail_call_c = fail_call.clone();
                    let arm: PatArm<'static> = (
                        outer_pat,
                        None,
                        Box::new(move |p_env, p_scope, fr| {
                            let mut sub = LowerCtx {
                                fresh: fr.clone(),
                                ..base
                            };
                            let mut env2 = oe;
                            for (k, v) in p_env {
                                env2.insert(
                                    k.clone(),
                                    Binding::val(v.clone(), false, false, false),
                                );
                            }
                            let e = sub.chain_nested_actives(
                                0,
                                &nested,
                                guard_te.as_ref(),
                                body.as_ref(),
                                &missing,
                                &fail_call_c,
                                &env2,
                                p_scope,
                            );
                            *fr = sub.fresh.clone();
                            e.unwrap_or_else(|err| {
                                sub.record_error(err);
                                unit()
                            })
                        }),
                    );
                    let matched = self.match_value(sv, vec![arm], fail_call, &s2)?;
                    rest = let_in(fail_v, fail_clo, matched);
                }
            }
        }
        Ok(rest)
    }

    #[allow(clippy::too_many_arguments)]
    fn chain_nested_actives(
        &mut self,
        idx: usize,
        nested: &[NestedActive],
        guard: Option<&CstNode>,
        body: Option<&Body>,
        missing: &str,
        fail_call: &FrontendExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        if idx >= nested.len() {
            let body_e = match body {
                Some(b) => self.lower_body(b, env, scope)?,
                None => return Err(missing.to_owned()),
            };
            return Ok(match guard {
                Some(g) => {
                    let g_e = self.lower_typed_expr(g, env, scope)?;
                    if_else(g_e.expr, body_e, fail_call.clone())
                }
                None => body_e,
            });
        }
        let na = &nested[idx];
        let input_e = match env.get(&na.placeholder) {
            Some(b) => self.eval_binding(b).expr,
            None => var(&na.placeholder),
        };
        let mut call_args = na.caps.clone();
        call_args.extend(na.args.iter().cloned());
        call_args.push(input_e);
        let ap_res = self.fresh.fresh("_nap");
        let mut s2 = scope.clone();
        s2.insert(ap_res.clone());
        let base = LowerCtx {
            entry_target: None,
            ..self.clone()
        };
        let oe = env.clone();
        let nested_rem = nested.to_vec();
        let guard_c = guard.cloned();
        let body_c = body.cloned();
        let missing_c = missing.to_owned();
        let fail_c = fail_call.clone();
        let arm: PatArm<'static> = (
            na.result_pat.clone(),
            None,
            Box::new(move |p_env, p_scope, fr| {
                let mut sub = LowerCtx {
                    fresh: fr.clone(),
                    ..base
                };
                let mut env2 = oe;
                for (k, v) in p_env {
                    env2.insert(k.clone(), Binding::val(v.clone(), false, false, false));
                }
                let e = sub.chain_nested_actives(
                    idx + 1,
                    &nested_rem,
                    guard_c.as_ref(),
                    body_c.as_ref(),
                    &missing_c,
                    &fail_c,
                    &env2,
                    p_scope,
                );
                *fr = sub.fresh.clone();
                e.unwrap_or_else(|err| {
                    sub.record_error(err);
                    unit()
                })
            }),
        );
        let matched = self.match_value(&ap_res, vec![arm], fail_call.clone(), &s2)?;
        Ok(let_in(ap_res, app(&na.fn_sym, call_args), matched))
    }

    /// The arm of one clause with the pattern `pat`.
    fn clause_arm(
        &self,
        pat: Pat,
        cl: &CstNode,
        builder: Option<&Builder>,
        env: &BTreeMap<String, Binding>,
    ) -> PatArm<'static> {
        let block = cl.child_rule("BlockAt");
        let body = block.map(|b| Body::of_block(b, builder));
        let missing = unsupported_expression(cl);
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
                let e = match &body {
                    Some(body) => sub.lower_body(body, &env2, p_scope),
                    None => Err(missing),
                };
                *fr = sub.fresh.clone();
                e.unwrap_or_else(|e| {
                    sub.record_error(e);
                    unit()
                })
            }),
        )
    }

    fn resolve_active_in_env(
        &self,
        env: &BTreeMap<String, Binding>,
        name: &str,
    ) -> Option<(Vec<FrontendExpr>, ActiveCase)> {
        if !name.contains('.') {
            if let Some(Binding::LocalFn {
                sym, caps, arity, ..
            }) = env.get(&format!("(|{name}|_|)"))
            {
                return Some((
                    caps.iter().map(var).collect(),
                    ActiveCase {
                        fn_sym: sym.clone(),
                        params: *arity,
                        kind: ActiveKind::Partial,
                    },
                ));
            }
            if let Some(Binding::LocalFn {
                sym, caps, arity, ..
            }) = env.get(&format!("(|{name}|)"))
            {
                return Some((
                    caps.iter().map(var).collect(),
                    ActiveCase {
                        fn_sym: sym.clone(),
                        params: *arity,
                        kind: ActiveKind::Single,
                    },
                ));
            }
        }
        self.active_case(name).map(|ac| (Vec::new(), ac))
    }

    /// The case and the argument patterns of a clause whose whole pattern is a case of an
    /// active pattern of this module, such as `A`, `A x` or `Div 3 x` (ADR 0063).
    fn clause_active_case<'a>(
        &self,
        cl: &'a CstNode,
        env: &BTreeMap<String, Binding>,
    ) -> Option<(String, Vec<FrontendExpr>, ActiveCase, Vec<&'a CstNode>)> {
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
        self.resolve_active_in_env(env, &name)
            .map(|(caps, case)| (name, caps, case, aps))
    }

    fn build_active_result_pat(
        ac: ActiveCase,
        mut pats: Vec<Pat>,
        cl: &CstNode,
        name: &str,
    ) -> Result<Pat, String> {
        match ac.kind {
            ActiveKind::Choice { ctor, tag, arity } => {
                if pats.len() == 1
                    && arity > 1
                    && let Pat::Con { args: tup, .. } = &pats[0]
                    && tup.len() == arity
                {
                    pats = tup.clone();
                }
                Ok(Pat::Con {
                    ctor,
                    tag,
                    args: pats,
                })
            }
            ActiveKind::Partial if pats.len() <= 1 => Ok(Pat::Con {
                ctor: "Some".to_owned(),
                tag: TAG_SOME,
                args: vec![pats.pop().unwrap_or(Pat::Wild)],
            }),
            ActiveKind::Single if pats.len() <= 1 => Ok(pats.pop().unwrap_or(Pat::Wild)),
            ActiveKind::Partial | ActiveKind::Single => Err(unsupported_active_pattern(cl, name)),
        }
    }

    /// The function, the arguments before the matched value, and the pattern of a clause
    /// of the active pattern case `name` with the argument patterns `aps` (ADR 0063).
    fn lower_active_clause(
        &mut self,
        name: &str,
        ac: ActiveCase,
        aps: &[&CstNode],
        cl: &CstNode,
        env: &BTreeMap<String, Binding>,
        mut nested: Option<&mut Vec<NestedActive>>,
    ) -> Result<(String, Vec<FrontendExpr>, Pat), String> {
        let n_args = ac.params.saturating_sub(1);
        if aps.len() < n_args {
            return Err(unsupported_active_pattern(cl, name));
        }
        let (arg_pats, result_aps) = aps.split_at(n_args);
        let args = arg_pats
            .iter()
            .map(|ap| self.active_pattern_argument(ap, env))
            .collect::<Result<Vec<_>, _>>()?;
        let mut pats = Vec::with_capacity(result_aps.len());
        for ap in result_aps {
            let mut ctx_opt = nested.as_deref_mut().map(|n| PatExtract { env, nested: n });
            pats.push(self.lower_atomic_pattern_in(ap, ctx_opt.as_mut())?);
        }
        let fn_sym = ac.fn_sym.clone();
        let pat = Self::build_active_result_pat(ac, pats, cl, name)?;
        Ok((fn_sym, args, pat))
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
        self.lower_pattern_in(pn, None)
    }

    fn lower_pattern_in(
        &mut self,
        pn: &CstNode,
        mut ctx: Option<&mut PatExtract<'_, '_>>,
    ) -> Result<Pat, String> {
        let left = pn.child_rule("PatternOr").unwrap();
        // `:? T as p` for an `obj`: the value that passes the test is in the object.
        if let (Some(target), Some(inner)) = (whole_type_test(left), pn.child_rule("Pattern"))
            && self.type_at(left).as_ref().is_some_and(boxes::is_object)
        {
            let inner = self.lower_pattern_in(inner, ctx)?;
            return self.object_pattern(target, inner);
        }
        let p = self.lower_pattern_or_in(left, ctx.as_deref_mut())?;
        if let Some(sub_p) = pn.child_rule("Pattern") {
            return Ok(match self.lower_pattern_in(sub_p, ctx)? {
                Pat::Var(name) => Pat::As(name, Box::new(p)),
                Pat::Wild => p,
                sub => Pat::And(Box::new(p), Box::new(sub)),
            });
        }
        Ok(p)
    }

    fn lower_pattern_or_in(
        &mut self,
        po: &CstNode,
        ctx: Option<&mut PatExtract<'_, '_>>,
    ) -> Result<Pat, String> {
        let ands = po.child_rules("PatternAnd");
        let Some(ctx) = ctx else {
            let mut iter = ands.into_iter().map(|a| self.lower_pattern_and_in(a, None));
            let first = iter.next().ok_or_else(|| unsupported_pattern(po))??;
            return iter.try_fold(first, |acc, n| Ok(Pat::Or(Box::new(acc), Box::new(n?))));
        };
        if ands.len() <= 1 {
            let a = ands
                .into_iter()
                .next()
                .ok_or_else(|| unsupported_pattern(po))?;
            return self.lower_pattern_and_in(a, Some(ctx));
        }
        let mut iter = ands.into_iter().map(|a| {
            let mut branch_nested = Vec::new();
            let mut bctx = PatExtract {
                env: ctx.env,
                nested: &mut branch_nested,
            };
            let pat = self.lower_pattern_and_in(a, Some(&mut bctx))?;
            if !branch_nested.is_empty() {
                return Err(unsupported_pattern(a));
            }
            Ok(pat)
        });
        let first = iter.next().ok_or_else(|| unsupported_pattern(po))??;
        iter.try_fold(first, |acc, n| Ok(Pat::Or(Box::new(acc), Box::new(n?))))
    }

    fn lower_pattern_and_in(
        &mut self,
        pa: &CstNode,
        mut ctx: Option<&mut PatExtract<'_, '_>>,
    ) -> Result<Pat, String> {
        let tups = pa.child_rules("PatternTuple");
        let mut iter = tups
            .into_iter()
            .map(|t| self.lower_pattern_tuple_in(t, ctx.as_deref_mut()));
        let first = iter.next().ok_or_else(|| unsupported_pattern(pa))??;
        iter.try_fold(first, |acc, n| Ok(Pat::And(Box::new(acc), Box::new(n?))))
    }

    fn lower_pattern_tuple_in(
        &mut self,
        pt: &CstNode,
        mut ctx: Option<&mut PatExtract<'_, '_>>,
    ) -> Result<Pat, String> {
        let items = pt.child_rules("PatternTyped");
        if items.len() == 1 {
            return self.lower_pattern_typed_in(items[0], ctx);
        }
        let mut args = Vec::with_capacity(items.len());
        for it in items {
            args.push(self.lower_pattern_typed_in(it, ctx.as_deref_mut())?);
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

    fn lower_pattern_typed_in(
        &mut self,
        pt: &CstNode,
        ctx: Option<&mut PatExtract<'_, '_>>,
    ) -> Result<Pat, String> {
        self.lower_pattern_cons_in(pt.child_rule("PatternCons").unwrap(), ctx)
    }

    fn lower_pattern_cons_in(
        &mut self,
        pc: &CstNode,
        mut ctx: Option<&mut PatExtract<'_, '_>>,
    ) -> Result<Pat, String> {
        let pa =
            self.lower_pattern_app_in(pc.child_rule("PatternApp").unwrap(), ctx.as_deref_mut())?;
        if let Some(tail) = pc.child_rule("PatternCons") {
            let t = self.lower_pattern_cons_in(tail, ctx)?;
            return Ok(Pat::Con {
                ctor: "_Cons".to_owned(),
                tag: TAG_CONS,
                args: vec![pa, t],
            });
        }
        Ok(pa)
    }

    fn lower_pattern_app_in(
        &mut self,
        pa: &CstNode,
        mut ctx: Option<&mut PatExtract<'_, '_>>,
    ) -> Result<Pat, String> {
        if let Some(ph) = pa.child_rule("PatternHead") {
            let raw = ph.collect_text().trim().to_owned();
            let aps = pa.child_rules("AtomicPattern");
            let path: Vec<String> = raw.split('.').map(|p| p.trim().to_owned()).collect();
            if let Some(ctx_ref) = ctx.as_deref_mut()
                && let Some((caps, ac)) = self.resolve_active_in_env(ctx_ref.env, &raw)
            {
                let n_args = ac.params.saturating_sub(1);
                if aps.len() < n_args {
                    return Err(unsupported_active_pattern(ph, &raw));
                }
                let (arg_pats, result_aps) = aps.split_at(n_args);
                let args = arg_pats
                    .iter()
                    .map(|ap| self.active_pattern_argument(ap, ctx_ref.env))
                    .collect::<Result<Vec<_>, _>>()?;
                let placeholder = self.fresh.fresh("_na");
                let slot = ctx_ref.nested.len();
                ctx_ref.nested.push(NestedActive {
                    placeholder: placeholder.clone(),
                    fn_sym: ac.fn_sym.clone(),
                    caps,
                    args,
                    result_pat: Pat::Wild,
                });
                let mut pats = Vec::with_capacity(result_aps.len());
                for a in result_aps {
                    pats.push(self.lower_atomic_pattern_in(a, Some(&mut *ctx_ref))?);
                }
                let result_pat = Self::build_active_result_pat(ac, pats, ph, &raw)?;
                ctx_ref.nested[slot].result_pat = result_pat;
                return Ok(Pat::Var(placeholder));
            }
            if self.active_case(&raw).is_some() {
                return Err(unsupported_active_pattern(ph, &raw));
            }
            let mut arg_pats = Vec::with_capacity(aps.len());
            for a in aps {
                arg_pats.push(self.lower_atomic_pattern_in(a, ctx.as_deref_mut())?);
            }
            if let Some(pat) = self.lazy_pattern(&path, &arg_pats) {
                return Ok(pat);
            }
            let known = self.resolve_pattern_ctor(&path);
            if known.is_none()
                && raw == "Failure"
                && let [message] = arg_pats.as_slice()
            {
                return Ok(exceptions::failure(message.clone()));
            }
            let (cname, tag, arity) = known.ok_or_else(|| self.unresolved(ph, &path))?;
            if arg_pats.len() == 1
                && arity > 1
                && let Pat::Con { args: tup_args, .. } = &arg_pats[0]
                && tup_args.len() == arity
            {
                arg_pats = tup_args.clone();
            }
            return Ok(exceptions::case(cname, tag, arg_pats));
        }
        // `C<int> x` has a name with type arguments, which is not read.
        match pa.child_rule("AtomicPattern") {
            Some(ap) if pa.child_rule("LongIdentNoSp").is_none() => {
                self.lower_atomic_pattern_in(ap, ctx)
            }
            _ => Err(unsupported_pattern(pa)),
        }
    }

    /// The pattern `:? T`, at `ap`. A value does not have its type at run time, so the pattern
    /// has a result only when every value of the type that the inference gives passes the test.
    fn type_test_pattern(&mut self, ap: &CstNode, target: &CstNode) -> Result<Pat, String> {
        let value = self.type_at(ap);
        if value.as_ref().is_some_and(boxes::is_object) {
            return self.object_pattern(target, Pat::Wild);
        }
        self.test_pattern(value.as_ref(), target)
            .ok_or_else(|| unsupported_type_test(target))
    }

    fn lower_atomic_pattern(&mut self, ap: &CstNode) -> Result<Pat, String> {
        self.lower_atomic_pattern_in(ap, None)
    }

    fn lower_atomic_pattern_in(
        &mut self,
        ap: &CstNode,
        mut ctx: Option<&mut PatExtract<'_, '_>>,
    ) -> Result<Pat, String> {
        if let Some(name) = operator_name(ap) {
            return Ok(Pat::Var(name));
        }
        if let Some(fields) = ap.child_rule("FieldPatterns") {
            return self.lower_field_patterns(ap, fields);
        }
        if is_array_form(ap) {
            let items = ap
                .child_rule("PatternList")
                .map(|l| l.child_rules("Pattern"))
                .unwrap_or_default();
            let mut out = Vec::with_capacity(items.len());
            for p in items {
                out.push(self.lower_pattern_in(p, ctx.as_deref_mut())?);
            }
            return Ok(Pat::Array(out));
        }
        if let Some(target) = ap.child_rule("AppType") {
            return self.type_test_pattern(ap, target);
        }
        if let Some(inner) = ap.child_rule("AtomicPattern") {
            return self.lower_atomic_pattern_in(inner, ctx);
        }
        if is_list_form(ap) {
            let mut elem_pats = Vec::new();
            if let Some(pl) = ap.child_rule("PatternList") {
                for p in pl.child_rules("Pattern") {
                    elem_pats.push(self.lower_pattern_in(p, ctx.as_deref_mut())?);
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
            return self.lower_pattern_in(p, ctx);
        }
        if let [sc, rest @ ..] = ap.child_rules("SConst").as_slice() {
            // The text of a byte array is not a string.
            let is_bytes =
                find_first_token_kind(sc, "StringLit").is_some_and(|text| text.text.ends_with('B'));
            if !rest.is_empty() || is_bytes {
                return Err(unsupported_pattern(ap));
            }
            if sc.collect_text().trim() == "null" {
                return Ok(self.null_pattern(ap));
            }
            return expr_to_literal(&lower_sconst(sc)?.expr)
                .and_then(literal_pattern)
                .ok_or_else(|| unsupported_pattern(ap));
        }
        if let Some(li) = ap.child_rule("LongIdent") {
            let txt = li.collect_text().trim().to_owned();
            let path: Vec<String> = txt.split('.').map(|p| p.trim().to_owned()).collect();
            if let Some(ctx_ref) = ctx
                && let Some((caps, ac)) = self.resolve_active_in_env(ctx_ref.env, &txt)
            {
                if ac.params > 1 {
                    return Err(unsupported_active_pattern(li, &txt));
                }
                let placeholder = self.fresh.fresh("_na");
                let fn_sym = ac.fn_sym.clone();
                let result_pat = Self::build_active_result_pat(ac, Vec::new(), li, &txt)?;
                ctx_ref.nested.push(NestedActive {
                    placeholder: placeholder.clone(),
                    fn_sym,
                    caps,
                    args: Vec::new(),
                    result_pat,
                });
                return Ok(Pat::Var(placeholder));
            }
            if self.active_case(&txt).is_some() {
                return Err(unsupported_active_pattern(li, &txt));
            }
            if let Some(lit) = self.lookup_literal(&path, true) {
                return literal_pattern(lit).ok_or_else(|| unsupported_pattern(ap));
            }
            if let Some(value) = self.builtin_enum_member(&path)
                && self.resolve_name(&path).is_none()
            {
                return Ok(Pat::Int(value));
            }
            if let Some((cname, tag, _)) = self.resolve_pattern_ctor(&path) {
                return Ok(exceptions::case(cname, tag, Vec::new()));
            }
            // A qualified name must be a constructor (ADR 0052); a plain one binds a variable.
            if path.len() > 1 || self.is_in_two_files(&path) {
                return Err(self.unresolved(li, &path));
            }
            // `Lazy` without a pattern is `Lazy ()`, not a variable (ADR 0298).
            if txt == LAZY {
                return Err(unsupported_pattern(ap));
            }
            return Ok(Pat::Var(txt));
        }
        if self.in_method_params
            && ap.has_token("?")
            && let Some(tok) = ap.child_rule("IdentTok")
        {
            return Ok(Pat::Var(tok.collect_text().trim().to_owned()));
        }
        match ap
            .collect_text()
            .split_whitespace()
            .collect::<String>()
            .as_str()
        {
            "_" | "()" => Ok(Pat::Wild),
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

impl LowerCtx {
    fn lower_mimoid_primitive(&mut self, name: &str, args: &[TypedExpr]) -> Option<TypedExpr> {
        if let ("__mimoid_dispose", [value]) = (name, args) {
            let resource = self.fresh.fresh("_resource");
            let dispose = self.dispose(&resource, String::new());
            let e = let_in(resource, value.expr.clone(), dispose);
            return Some(TypedExpr::scalar(e));
        }
        if let Some(e) = self.lower_sequence_primitive(name, args) {
            return Some(e);
        }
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
            ("__mimoid_exn", 2) => TypedExpr::scalar(exceptions::exception(a(0), a(1))),
            ("__mimoid_throw", 1) => TypedExpr::scalar(throw_expr(a(0))),
            _ => return None,
        })
    }
}

/// The builtins that a call `path` with `argc` arguments lowers to (looked up after the
/// names of the modules, ADR 0052).
fn is_builtin_call(path: &[String], argc: usize) -> bool {
    match path.join(".").as_str() {
        "printf" | "printfn" | "sprintf" | "failwithf" | "Array.zeroCreate" => true,
        "failwith" | "raise" => argc == 1,
        "Array.length" | "fst" | "snd" | "Some" => argc == 1,
        name => argc == 1 && choose::is_chosen_by_argument(name),
    }
}

pub(crate) fn qualified_failwithf(path: &[String]) -> bool {
    let [qualifier @ .., name] = path else {
        return false;
    };
    name == "failwithf"
        && (matches!(qualifier, [m] if m == "Printf" || m == "ExtraTopLevelOperators")
            || matches!(qualifier, [vendor, lang, core, module]
                if vendor == "Microsoft" && lang == "FSharp" && core == "Core"
                    && (module == "Printf" || module == "ExtraTopLevelOperators")))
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
        let s = tok.text.as_str();
        // `"a"B` is an array of bytes.
        if s.ends_with('B') {
            return Err(unsupported_expression(c));
        }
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
        Value::Exact { negative, words } => {
            let e = exact::lit_words(negative, words);
            TypedExpr::scalar(e).of_type(&Ty::con(BIGINT))
        }
    }
}

/// A constant of a pattern or of an enumeration, whose number may have a sign.
fn lower_sconst(sc: &CstNode) -> Result<TypedExpr, String> {
    match sc.child_rule("Const") {
        Some(c) if c.span.start == sc.span.start => lower_const(c),
        _ => lower_const_text(&sc.collect_text()).map_err(|why| error_at(sc, &why)),
    }
}

/// Whether the expression or the pattern `n` is a list. Brackets with nothing between them, not
/// even a space, are one token.
pub(crate) fn is_list_form(n: &CstNode) -> bool {
    n.has_token("[") || n.has_token("[]")
}

/// Whether the expression or the pattern `n` is an array.
pub(crate) fn is_array_form(n: &CstNode) -> bool {
    n.has_token("[|") || n.has_token("[||]")
}

/// Whether the expression or the pattern `n` is `()`.
pub(crate) fn is_unit_form(n: &CstNode) -> bool {
    n.collect_text().trim() == "()"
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
    binding_head(b).is_some_and(|head| !head.params.is_empty())
}

pub(crate) fn is_rec_lambda_binding(b: &CstNode) -> bool {
    !is_fn_binding(b)
        && b.child_rule("Block").is_some_and(crate::typeck::is_lambda)
        && parse_binding_head(b)
            .is_some_and(|(name, params, ..)| params.is_empty() && has_plain_head(b, &name))
}

/// The names of the type parameters that the head of the binding `b` writes (ADR 0326).
fn written_type_params(b: &CstNode) -> Vec<String> {
    binding_head(b)
        .map(|head| head.type_params)
        .unwrap_or_default()
}

/// The head of a binding or a member.
pub(crate) struct BindingHead<'a> {
    /// The name of an operator is `(+)`, and that of a member is `this.Name`.
    pub(crate) name: String,
    /// The type parameters that the head writes, without `'` and `^` (ADR 0326).
    pub(crate) type_params: Vec<String>,
    pub(crate) params: Vec<&'a CstNode>,
}

/// The head of the binding or the member `b`, when it can define a function or one value.
pub(crate) fn binding_head(b: &CstNode) -> Option<BindingHead<'_>> {
    let app = b.child_rule("HeadPattern")?.find_first("PatternApp")?;
    let text = |n: &CstNode| n.collect_text().trim().to_owned();
    if let Some(called) = app.child_rule("PatternHead") {
        let name = match active_pattern_cases(called) {
            Some((cases, partial)) => active_pattern_fn_name(&cases, partial),
            None => operator_name(called).unwrap_or_else(|| text(called)),
        };
        return Some(BindingHead {
            name,
            type_params: Vec::new(),
            params: app.child_rules("AtomicPattern"),
        });
    }
    if let Some(called) = app.child_rule("LongIdentNoSp") {
        return Some(BindingHead {
            name: text(called),
            type_params: app
                .child_rule("TypeArgsAdj")
                .map(type_parameter_names)
                .unwrap_or_default(),
            params: app.child_rules("AtomicPattern"),
        });
    }
    let atom = app.child_rule("AtomicPattern")?;
    Some(BindingHead {
        name: operator_name(atom).unwrap_or_else(|| text(atom)),
        type_params: Vec::new(),
        params: Vec::new(),
    })
}

/// The names in the list `<'a, 'b when ...>` of type parameters.
pub(crate) fn type_parameter_names(list: &CstNode) -> Vec<String> {
    let args = list
        .child_rule("TypeArgList")
        .map(|args| args.child_rules("TypeArg"))
        .unwrap_or_default();
    args.into_iter()
        .filter_map(|arg| arg.find_first("Typar"))
        .map(|name| {
            name.collect_text()
                .trim_matches(['\'', '^', ' '])
                .to_owned()
        })
        .collect()
}

/// Whether the pattern at the head of `b` is only the name `name`, with its parameters and the
/// type of the result if it has them.
pub(crate) fn has_plain_head(b: &CstNode, name: &str) -> bool {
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
    is_annotated
        && (is_fn_binding(b)
            || bound.trim() == name
            || is_operator()
            || !written_type_params(b).is_empty())
}

/// Whether `b` binds the variables of a pattern, and not one name or a function.
pub(crate) fn is_pattern_binding(b: &CstNode) -> bool {
    !is_fn_binding(b) && !parse_binding_head(b).is_some_and(|(name, ..)| has_plain_head(b, &name))
}

/// The names of the pattern `n` that can be variables: those that are not applied.
fn pattern_names(n: &CstNode) -> Vec<String> {
    let own = (n.kind == "AtomicPattern")
        .then(|| Some(n.child_rule("LongIdent")?.collect_text().trim().to_owned()))
        .flatten()
        .filter(|name| !name.contains('.'));
    let inner = n.children.iter().flat_map(pattern_names);
    own.into_iter().chain(inner).collect()
}

/// Whether `item` is an expression, and not a form that only a computation expression has.
fn is_expression(item: &CstNode) -> bool {
    let mut inner = item.children.iter().filter(|c| !c.is_token);
    inner.next().is_some_and(|c| c.kind == "TypedExpr")
}

/// The bounds of `s.[first..last]`, `s.[first..]`, `s.[..last]` and `s.[*]`.
fn slice_of(postfix: &CstNode) -> Option<(Option<&CstNode>, Option<&CstNode>)> {
    let elem = only_child_rule(postfix.child_rule("IndexArgs")?, "IndexElem")?;
    if elem.has_token("^") {
        return None;
    }
    let Some(range) = elem.child_rule("RangeExpr") else {
        return Some((None, elem.child_rule("OrExpr")));
    };
    let is_range = range.has_token("..") || elem.has_token("..");
    match range.child_rules("OrExpr")[..] {
        [first, last] if !elem.has_token("..") => Some((Some(first), Some(last))),
        [first] if is_range => Some((Some(first), None)),
        _ => None,
    }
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

/// `scope` with the variable `name`.
fn with_name(scope: &BTreeSet<String>, name: Option<&String>) -> BTreeSet<String> {
    scope.iter().chain(name).cloned().collect()
}

/// `env` in the handler of the exception that the variable `exception` holds.
fn with_caught(env: &BTreeMap<String, Binding>, exception: &str) -> BTreeMap<String, Binding> {
    let mut env = env.clone();
    let binding = Binding::val(exception.to_owned(), false, false, false);
    env.insert(CAUGHT.to_owned(), binding);
    env
}

/// The interface that the member `mc` of a type implements by the method `Dispose` alone.
fn disposal(mc: &CstNode) -> Option<&CstNode> {
    let interface = mc
        .child_rule("Type")
        .filter(|_| mc.has_token("interface"))?;
    disposal_binding(mc).map(|_| interface)
}

fn interface_implementation(mc: &CstNode) -> Option<(String, Vec<&CstNode>)> {
    let interface = mc
        .child_rule("Type")
        .filter(|_| mc.has_token("interface"))?;
    let members = mc.child_rule("MembersAt")?;
    let bindings = members
        .child_rules("MemberDefn")
        .into_iter()
        .filter_map(|m| m.child_rule("MemberCore")?.child_rule("MemberBinding"))
        .collect();
    Some((written_key(&interface.collect_text()), bindings))
}

/// The method `Dispose` of the implementation of an interface that has no other member.
fn disposal_binding(mc: &CstNode) -> Option<&CstNode> {
    let [member] = mc.child_rule("MembersAt")?.child_rules("MemberDefn")[..] else {
        return None;
    };
    let binding = member
        .child_rule("MemberCore")?
        .child_rule("MemberBinding")?;
    let head = parse_member_binding_head(binding, false)?;
    let is_dispose = head.mname == "Dispose" && !head.is_prop && head.extra_arity == 1;
    is_dispose.then_some(binding)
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
    if !is_missing("AutoProperty") {
        return None;
    }
    if !is_missing("AbstractSig") {
        return (is_static || !is_interface).then_some("an abstract member of a class");
    }
    if let Some(member) = mc.child_rule("MemberBinding") {
        let Some(head) = parse_member_binding_head(member, is_static) else {
            return Some("a member without a name");
        };
        let accessors = member.child_rules("Accessor").len();
        let get = usize::from(getter_of(member).is_some());
        let set = setter_of(member);
        let has_index = |s: &Accessor| s.params.len() == head.param_aps.len() + 1;
        if get + usize::from(set.is_some()) != accessors || !set.iter().all(has_index) {
            return Some("this form of the accessors of a property");
        }
        // The operator `=` compares the structure of the values.
        let is_override = mc
            .child_rule("MemberKw")
            .is_some_and(|k| k.collect_text().trim() == "override");
        return (is_override && head.mname == "Equals").then_some("a definition of equality");
    }
    if !is_missing("LetAt") || !is_missing("BlockAt") {
        return is_static.then_some("a static `let` or `do`");
    }
    Some("a field or a signature")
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

/// `get` or `set` of a property.
pub(crate) struct Accessor<'a> {
    pub(crate) params: Vec<&'a CstNode>,
    pub(crate) block: &'a CstNode,
}

/// The accessor `name` of the member `mb`.
fn accessor<'a>(mb: &'a CstNode, name: &str) -> Option<Accessor<'a>> {
    mb.child_rules("Accessor").into_iter().find_map(|a| {
        let head = a.child_rule("HeadPattern")?.find_first("PatternApp")?;
        let (called, params) = match head.child_rule("PatternHead") {
            Some(called) => (called, head.child_rules("AtomicPattern")),
            None => (head.child_rule("AtomicPattern")?, Vec::new()),
        };
        (called.collect_text().trim() == name).then_some(())?;
        let block = a.child_rule("Block")?;
        Some(Accessor { params, block })
    })
}

/// `get` of the member `mb`. The `()` of `get ()` is not a parameter.
pub(crate) fn getter_of(mb: &CstNode) -> Option<Accessor<'_>> {
    let mut get = accessor(mb, "get")?;
    if let [only] = get.params[..]
        && only.collect_text().trim() == "()"
    {
        get.params.clear();
    }
    Some(get)
}

/// `set` of the member `mb`, whose last parameter is the value.
pub(crate) fn setter_of(mb: &CstNode) -> Option<Accessor<'_>> {
    accessor(mb, "set")
}

/// The name of the method that sets the property `name`.
fn setter_name(name: &str) -> String {
    format!("set_{name}")
}

/// The name of the field with the value of `member val name`. No source can have this name.
fn storage_name(name: &str) -> String {
    format!("{name}@")
}

/// Whether the property `member val N = e with get, set` at `ap` has `set`.
fn has_setter(ap: &CstNode) -> bool {
    ap.child_rule("AccessorSig")
        .is_some_and(|a| a.collect_tokens().iter().any(|(_, t)| *t == "set"))
}

/// The name of the property when `mc` is `member val` of an instance, whether it has `set`, and
/// its value.
fn own_storage(mc: &CstNode) -> Option<(String, bool, &CstNode)> {
    let property = mc
        .child_rule("AutoProperty")
        .filter(|_| !mc.has_token("static"))?;
    let name = find_first_token_kind(property, "IdentText")?.text.clone();
    Some((name, has_setter(property), property.child_rule("Block")?))
}

/// For each type of the declaration `d`, whether it is `[<Struct>]`. An attribute before `type`
/// is that of the first type.
fn structures(d: &CstNode, tds: &CstNode) -> Vec<bool> {
    let is_struct = |a: &CstNode| has_attribute_in(a, "Struct");
    let mut before = d.child_rule("Attributes").is_some_and(is_struct);
    let mut found = Vec::new();
    let at = tds.child_rule("TypeDefnsAt").unwrap_or(tds);
    for child in &at.children {
        if child.kind == "Attributes" {
            before |= is_struct(child);
        } else if child.kind == "TypeDefn" {
            found.push(before || has_attribute(child, "Struct"));
            before = false;
        }
    }
    found
}

pub(crate) struct ParsedMemberHead<'a> {
    pub(crate) self_name: Option<String>,
    pub(crate) mname: String,
    /// The type parameters that the head writes.
    pub(crate) type_params: Vec<String>,
    pub(crate) param_aps: Vec<&'a CstNode>,
    extra_arity: usize,
    is_prop: bool,
    ret_type_name: Option<String>,
}

pub(crate) fn parse_member_binding_head<'a>(
    mb: &'a CstNode,
    is_static: bool,
) -> Option<ParsedMemberHead<'a>> {
    let p_typed = mb.child_rule("HeadPattern")?.find_first("PatternTyped")?;
    let ret_type_name = p_typed
        .child_rule("TypeWithConstraints")
        .and_then(|twc| extract_named_type(&twc.collect_text()));
    let BindingHead {
        name: raw_head,
        type_params,
        params: param_aps,
    } = binding_head(mb)?;
    let (self_name, mname) = if !is_static {
        if let Some((s, m)) = raw_head.split_once('.') {
            (Some(s.trim().to_owned()), m.trim().to_owned())
        } else {
            (None, raw_head)
        }
    } else {
        (None, raw_head)
    };
    // An index of a property is a parameter of both accessors.
    let acc_aps: Vec<&CstNode> = if mb.child_rule("Block").is_some() {
        param_aps
    } else if let Some(get) = getter_of(mb) {
        get.params
    } else {
        let mut params = setter_of(mb).map(|set| set.params).unwrap_or_default();
        params.pop();
        params
    };
    let is_prop = acc_aps.is_empty();
    let extra_arity = acc_aps.len();
    Some(ParsedMemberHead {
        self_name,
        mname,
        type_params,
        param_aps: acc_aps,
        extra_arity,
        is_prop,
        ret_type_name,
    })
}

fn param_specs_key(sym: &str) -> String {
    format!("#params:{sym}")
}

fn param_type_key(sym: &str) -> String {
    format!("#param_ty:{sym}")
}

fn overload_method_key(name: &str, idx: usize) -> String {
    format!("#overload:{name}:{idx}")
}

fn param_type_annotation(param_aps: &[&CstNode]) -> Option<String> {
    let [ap] = param_aps else {
        return None;
    };
    let p = ap.child_rule("Pattern")?;
    let ptup = p.find_first("PatternTuple")?;
    let ptyped = only_child_rule(ptup, "PatternTyped")?;
    let twc = ptyped.child_rule("TypeWithConstraints")?;
    Some(twc.collect_text().trim().to_owned())
}

fn encode_param_specs(specs: &[ParamSpec]) -> String {
    specs
        .iter()
        .map(|s| format!("{}:{}", s.name, u8::from(s.optional)))
        .collect::<Vec<_>>()
        .join(",")
}

fn decode_param_specs(encoded: &str) -> Vec<ParamSpec> {
    if encoded.is_empty() {
        return Vec::new();
    }
    encoded
        .split(',')
        .filter_map(|part| {
            let (name, opt) = part.split_once(':')?;
            Some(ParamSpec {
                name: name.to_owned(),
                optional: opt == "1",
            })
        })
        .collect()
}

fn extract_param_specs_from_pattern(p: &CstNode) -> Option<Vec<ParamSpec>> {
    if p.collect_text().trim() == "()" {
        return Some(Vec::new());
    }
    let ptup = p.find_first("PatternTuple")?;
    let mut specs = Vec::new();
    for pt in ptup.child_rules("PatternTyped") {
        let Some(pc_inner) = pt.child_rule("PatternCons") else {
            specs.push(ParamSpec {
                name: String::new(),
                optional: false,
            });
            continue;
        };
        let Some(pa) = pc_inner.child_rule("PatternApp") else {
            specs.push(ParamSpec {
                name: String::new(),
                optional: false,
            });
            continue;
        };
        let Some(ap) = pa.child_rule("AtomicPattern") else {
            specs.push(ParamSpec {
                name: String::new(),
                optional: false,
            });
            continue;
        };
        if ap.has_token("?")
            && let Some(tok) = ap.child_rule("IdentTok")
        {
            specs.push(ParamSpec {
                name: tok.collect_text().trim().to_owned(),
                optional: true,
            });
        } else if let Some(li) = ap.child_rule("LongIdent") {
            let txt = li.collect_text().trim().to_owned();
            let name = if txt.contains('.') {
                String::new()
            } else {
                txt
            };
            specs.push(ParamSpec {
                name,
                optional: false,
            });
        } else {
            specs.push(ParamSpec {
                name: String::new(),
                optional: false,
            });
        }
    }
    Some(specs)
}

pub(crate) fn extract_primary_ctor_param_specs(pc: &CstNode) -> Option<Vec<ParamSpec>> {
    let p = pc.child_rule("Pattern")?;
    extract_param_specs_from_pattern(p)
}

pub(crate) fn extract_member_param_specs(param_aps: &[&CstNode]) -> Option<Vec<ParamSpec>> {
    let [ap] = param_aps else {
        return None;
    };
    if ap.collect_text().trim() == "()" {
        return Some(Vec::new());
    }
    if let Some(p) = ap.child_rule("Pattern") {
        return extract_param_specs_from_pattern(p);
    }
    if ap.has_token("?")
        && let Some(tok) = ap.child_rule("IdentTok")
    {
        return Some(vec![ParamSpec {
            name: tok.collect_text().trim().to_owned(),
            optional: true,
        }]);
    }
    if let Some(li) = ap.child_rule("LongIdent") {
        let txt = li.collect_text().trim().to_owned();
        if !txt.contains('.') {
            return Some(vec![ParamSpec {
                name: txt,
                optional: false,
            }]);
        }
    }
    None
}

pub(crate) fn paren_body_arg_nodes(pb: &CstNode) -> Vec<&CstNode> {
    let Some(ba) = pb.child_rule("BlockAt") else {
        return Vec::new();
    };
    let core = crate::typeck::core_of(ba);
    if core.kind == "TupleExpr" {
        return core.child_rules("RangeExpr");
    }
    vec![ba]
}

pub(crate) fn paren_arg_nodes(paren: &CstNode) -> Vec<&CstNode> {
    paren
        .child_rule("ParenBody")
        .map(paren_body_arg_nodes)
        .unwrap_or_default()
}

pub(crate) fn parse_named_arg(node: &CstNode) -> Option<(String, bool, &CstNode)> {
    let cmp = crate::typeck::core_of(node);
    if cmp.kind != "CompareExpr" {
        return None;
    }
    let [left, right] = cmp.child_rules("HatExpr")[..] else {
        return None;
    };
    let [op] = cmp.child_rules("CompareOp")[..] else {
        return None;
    };
    if op.collect_text().trim() != "=" {
        return None;
    }
    let left_core = crate::typeck::core_of(left);
    if left_core.kind != "AtomCore" {
        return None;
    }
    if left_core.has_token("?")
        && let Some(tok) = find_first_token_kind(left_core, "IdentText")
    {
        return Some((tok.text.clone(), true, right));
    }
    atomic_base_ident(left_core).map(|name| (name, false, right))
}

fn args_have_named_arg(args: &[&CstNode], specs: &[ParamSpec]) -> bool {
    args.iter().any(|a| {
        parse_named_arg(a)
            .is_some_and(|(name, is_opt_q, _)| is_opt_q || specs.iter().any(|s| s.name == name))
    })
}

impl LowerCtx {
    fn lookup_param_specs(&self, sym: &str) -> Option<Vec<ParamSpec>> {
        let key = param_specs_key(sym);
        self.fn_ret_type
            .get(&key)
            .map(String::as_str)
            .or_else(|| self.env.lookup_ret_type(&key))
            .map(decode_param_specs)
    }

    fn lookup_param_type(&self, sym: &str) -> Option<String> {
        let key = param_type_key(sym);
        self.fn_ret_type
            .get(&key)
            .map(String::as_str)
            .or_else(|| self.env.lookup_ret_type(&key))
            .map(str::to_owned)
    }

    fn resolve_overload(
        &self,
        ti: &TypeMemberInfo,
        mname: &str,
        arg: &TypedExpr,
    ) -> Option<(String, usize, bool, bool)> {
        if !ti.methods.contains_key(&overload_method_key(mname, 1)) {
            return None;
        }
        let mut cands = Vec::new();
        for idx in 0.. {
            let Some(entry) = ti.methods.get(&overload_method_key(mname, idx)) else {
                break;
            };
            cands.push(entry.clone());
        }
        let matches_param = |pt: &str| -> bool {
            let pt = pt.trim();
            match pt {
                "string" => arg.is_string || arg.ty.as_ref() == Some(&Ty::con(STRING)),
                "char" => arg.ty.as_ref() == Some(&Ty::con(CHAR)),
                "int" => arg.ty.as_ref() == Some(&Ty::con(INT)),
                "bool" => arg.ty.as_ref() == Some(&Ty::con(BOOL)),
                "float" | "double" => arg.is_float,
                _ if pt.contains("[]") || pt.ends_with("array") => {
                    arg.is_array || arg.ty.as_ref().is_some_and(|t| t.head_con() == Some(ARRAY))
                }
                _ if pt.ends_with("list") || pt.starts_with("list<") => {
                    arg.ty.as_ref().is_some_and(|t| t.head_con() == Some(LIST))
                }
                _ => {
                    let target = self
                        .type_abbrevs
                        .get(pt)
                        .and_then(|p| p.last())
                        .map(String::as_str)
                        .unwrap_or(pt);
                    arg.type_name
                        .as_deref()
                        .is_some_and(|tn| plain_name(tn) == plain_name(target))
                        || arg
                            .ty
                            .as_ref()
                            .and_then(|t| t.head_con())
                            .is_some_and(|c| plain_name(c) == plain_name(target))
                }
            }
        };
        let mut matched = Vec::new();
        let mut unannotated = Vec::new();
        for entry in cands {
            match self.lookup_param_type(&entry.0) {
                Some(pt) if matches_param(&pt) => matched.push(entry),
                Some(_) => {}
                None => unannotated.push(entry),
            }
        }
        if matched.len() == 1 {
            return matched.into_iter().next();
        }
        if matched.is_empty() && unannotated.len() == 1 {
            return unannotated.into_iter().next();
        }
        None
    }

    fn lower_cst_arg(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        match node.kind.as_str() {
            "BlockAt" => self.lower_block_at(node, env, scope),
            "RangeExpr" => self.lower_range_expr(node, env, scope),
            "HatExpr" => self.lower_hat_expr(node, env, scope),
            "ArgExpr" => self.lower_arg_expr(node, env, scope),
            _ => Err(unsupported_expression(node)),
        }
    }

    fn lower_call_args_with_specs(
        &mut self,
        call_node: &CstNode,
        specs: &[ParamSpec],
        raw_args: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<TypedExpr>, String> {
        let mut slots: Vec<Option<(String, bool)>> = vec![None; specs.len()];
        let mut eval_bindings: Vec<(String, FrontendExpr)> = Vec::new();
        let mut pos_idx = 0usize;
        let mut single_passthrough: Option<TypedExpr> = None;

        for &arg in raw_args {
            if let Some((name, is_opt_q, val_node)) = parse_named_arg(arg)
                && (is_opt_q || specs.iter().any(|s| s.name == name))
            {
                let Some(slot) = specs.iter().position(|s| s.name == name) else {
                    return Err(error_at(
                        arg,
                        &format!("no parameter named `{name}` in call"),
                    ));
                };
                if slots[slot].is_some() {
                    return Err(error_at(arg, &format!("duplicate argument `{name}`")));
                }
                let lowered = self.lower_cst_arg(val_node, env, scope)?;
                let tmp = self.fresh.fresh("_arg");
                eval_bindings.push((tmp.clone(), lowered.expr));
                slots[slot] = Some((tmp, is_opt_q));
            } else {
                if pos_idx >= specs.len() {
                    return Err(error_at(arg, "too many arguments in call"));
                }
                if slots[pos_idx].is_some() {
                    return Err(error_at(
                        arg,
                        "parameter passed both positionally and by name",
                    ));
                }
                let lowered = self.lower_cst_arg(arg, env, scope)?;
                if specs.len() == 1 && raw_args.len() == 1 && !specs[0].optional {
                    single_passthrough = Some(lowered.clone());
                }
                let tmp = self.fresh.fresh("_arg");
                eval_bindings.push((tmp.clone(), lowered.expr));
                slots[pos_idx] = Some((tmp, false));
                pos_idx += 1;
            }
        }

        if let Some(te) = single_passthrough {
            return Ok(vec![te]);
        }

        let mut slot_exprs = Vec::with_capacity(specs.len());
        for (spec, assigned) in specs.iter().zip(slots) {
            let expr = match assigned {
                Some((v, true)) => var(&v),
                Some((v, false)) => {
                    if spec.optional {
                        make_con(TAG_SOME, "Some", vec![var(&v)])
                    } else {
                        var(&v)
                    }
                }
                None => {
                    if spec.optional {
                        make_con(TAG_NONE, "None", Vec::new())
                    } else {
                        return Err(error_at(
                            call_node,
                            &format!("missing required argument `{}`", spec.name),
                        ));
                    }
                }
            };
            slot_exprs.push(expr);
        }

        let mut body = if slot_exprs.len() == 1 {
            slot_exprs.pop().unwrap()
        } else {
            let k = slot_exprs.len();
            let (tag, nm) = match k {
                2 => (TAG_TUPLE2, "_Tuple2".to_owned()),
                3 => (TAG_TUPLE3, "_Tuple3".to_owned()),
                4 => (TAG_TUPLE4, "_Tuple4".to_owned()),
                _ => {
                    let nm = format!("_Tuple{k}");
                    let t = self.ctors.borrow_mut().get_or_register(&nm, k);
                    (t, nm)
                }
            };
            make_con(tag, nm, slot_exprs)
        };
        for (tmp, e) in eval_bindings.into_iter().rev() {
            body = let_in(tmp, e, body);
        }
        Ok(vec![TypedExpr::scalar(body)])
    }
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
    Some(written_key(tr))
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
                let name = name.unwrap_or_else(|| io.collect_text().trim().to_owned());
                if vs.has_token("mutable") {
                    out.insert(format!("{name}{}", values::SETTER));
                }
                out.insert(name);
            }
        } else if let Some(tds) = core.child_rule("TypeDefns") {
            for td in tds.find_all("TypeDefn") {
                if let Some(tn) = td.child_rule("TypeName")
                    && let Some(tname) = declared_key(tn)
                {
                    out.insert(tname.clone());
                    for uc in td.find_all("UnionCase") {
                        if let Some(tok) = find_first_token_kind(uc, "IdentText") {
                            out.insert(tok.text.clone());
                            out.insert(format!("{tname}.{}", tok.text));
                            out.insert(pattern_case(plain_name(&tname), &tok.text));
                        }
                    }
                    for rf in td.find_all("RecordField") {
                        if let Some(tok) = find_first_token_kind(rf, "IdentText") {
                            out.insert(tok.text.clone());
                        }
                    }
                    for mc in td.find_all("MemberCore") {
                        if let Some(mb) = mc.child_rule("MemberBinding")
                            && let Some(io) = mb.child_rule("IdentOrOp")
                        {
                            let mname = operator_name(io)
                                .unwrap_or_else(|| io.collect_text().trim().to_owned());
                            out.insert(format!("{tname}.{mname}"));
                        } else if let Some(ap) = mc.child_rule("AutoProperty")
                            && let Some(tok) = find_first_token_kind(ap, "IdentText")
                        {
                            out.insert(format!("{tname}.{}", tok.text));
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
    let has_entry = has_attribute(b, "EntryPoint");
    let hp = b.child_rule("HeadPattern")?;
    let p_typed = hp.find_first("PatternTyped")?;
    let ret_f = p_typed
        .child_rule("TypeWithConstraints")
        .is_some_and(|twc| is_float_ty(&twc.collect_text()));

    let head = binding_head(b)?;
    if !head.params.is_empty() || !head.type_params.is_empty() {
        let mut params = Vec::new();
        for ap in head.params {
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
        return Some((head.name, params, ret_f, has_entry));
    }

    // 0-arg top-level value binding like `let x = ...`
    let p_app = hp.find_first("PatternApp")?;
    if let Some(ap) = p_app.child_rule("AtomicPattern")
        && let Some(name) =
            operator_name(ap).or_else(|| Some(find_first_token_kind(ap, "IdentText")?.text.clone()))
    {
        return Some((name, Vec::new(), ret_f, has_entry));
    }
    None
}

/// The case names of an active pattern node `(|A|B|)` or `( |A|_| )`, and whether it is partial (ADR 0063).
fn active_pattern_cases_of(apn: &CstNode) -> Option<(Vec<String>, bool)> {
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

/// The case names of an active pattern name `(|A|B|)` or `( |A|_| )` at the head of a
/// pattern, and whether it is partial (ADR 0063).
fn active_pattern_cases(ph: &CstNode) -> Option<(Vec<String>, bool)> {
    active_pattern_cases_of(ph.child_rule("ActivePatternName")?)
}

fn active_pattern_node_name(apn: &CstNode) -> Option<String> {
    let (cases, partial) = active_pattern_cases_of(apn)?;
    Some(active_pattern_fn_name(&cases, partial))
}

/// The name of the function of an active pattern, the same however the source spaces it.
fn active_pattern_fn_name(cases: &[String], partial: bool) -> String {
    let wild = if partial { "|_" } else { "" };
    format!("(|{}{wild}|)", cases.join("|"))
}

/// The active pattern that a `let` binding defines, if it defines one.
pub(crate) fn binding_active_pattern(b: &CstNode) -> Option<(Vec<String>, bool)> {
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

/// The identifier of an `AtomCore` that is nothing but an identifier or active pattern name.
pub(crate) fn atomic_base_ident(ac: &CstNode) -> Option<String> {
    if let Some(apn) = ac.child_rule("ActivePatternName")
        && let Some(name) = active_pattern_node_name(apn)
    {
        return Some(name);
    }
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
    if let Some(apn) = dt.child_rule("ActivePatternName")
        && let Some(name) = active_pattern_node_name(apn)
    {
        return name;
    }
    if let Some(name) = operator_name(dt) {
        return name;
    }
    find_first_token_kind(dt, "IdentText")
        .map(|t| t.text.clone())
        .unwrap_or_else(|| dt.collect_text().trim().to_owned())
}

fn binding_has_srtp_trait_call(b: &CstNode) -> bool {
    let Some(block) = b.child_rule("Block") else {
        return false;
    };
    block
        .find_all("AtomCore")
        .iter()
        .any(|ac| ac.child_rule("ConstraintTypars").is_some())
}
