//! Embedded Scala 3 standard library core compiled from `languages/scala3/lib/` (ADR 0072).

use crate::lower::{SCALA3_GRAMMAR, compile_source, parse_tree};
use mimoid::frontend_ir::{FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc};
use mimoid_lang_common::library_tree::LibraryTrees;
use mimoid_lang_common::names::{ExportedName, ModuleEntry, ModuleInterface, ModulePath, NameEnv};
use mimoid_lang_common::peghs::CstNode;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, OnceLock};

pub const EMBEDDED: &[(&str, &str)] = &[
    ("scala/Base.scala", include_str!("../lib/scala/Base.scala")),
    (
        "scala/Predef.scala",
        include_str!("../lib/scala/Predef.scala"),
    ),
    (
        "scala/Option.scala",
        include_str!("../lib/scala/Option.scala"),
    ),
    (
        "scala/Either.scala",
        include_str!("../lib/scala/Either.scala"),
    ),
    ("scala/Try.scala", include_str!("../lib/scala/Try.scala")),
    ("scala/List.scala", include_str!("../lib/scala/List.scala")),
    ("scala/Math.scala", include_str!("../lib/scala/Math.scala")),
    (
        "scala/BigInt.scala",
        include_str!("../lib/scala/BigInt.scala"),
    ),
    (
        "scala/Numbers.scala",
        include_str!("../lib/scala/Numbers.scala"),
    ),
    (
        "scala/Collections.scala",
        include_str!("../lib/scala/Collections.scala"),
    ),
    (
        "scala/Format.scala",
        include_str!("../lib/scala/Format.scala"),
    ),
    (
        "scala/StringOrder.scala",
        include_str!("../lib/scala/StringOrder.scala"),
    ),
    (
        "scala/ByteArrayOutputStream.scala",
        include_str!("../lib/scala/ByteArrayOutputStream.scala"),
    ),
    (
        "scala/JdkCompat.scala",
        include_str!("../lib/scala/JdkCompat.scala"),
    ),
    ("scala/Maps.scala", include_str!("../lib/scala/Maps.scala")),
    (
        "scala/CollectionCompat.scala",
        include_str!("../lib/scala/CollectionCompat.scala"),
    ),
    (
        "scala/Random.scala",
        include_str!("../lib/scala/Random.scala"),
    ),
    ("scala/Sys.scala", include_str!("../lib/scala/Sys.scala")),
    (
        "scala/Source.scala",
        include_str!("../lib/scala/Source.scala"),
    ),
    (
        "scala/Regex.scala",
        include_str!("../lib/scala/Regex.scala"),
    ),
];

/// The files below `trees`, which `cargo run --example gen_library_trees` writes (ADR 0484).
pub fn library_trees() -> &'static LibraryTrees {
    static TREES: OnceLock<LibraryTrees> = OnceLock::new();
    TREES.get_or_init(|| {
        LibraryTrees::new(
            SCALA3_GRAMMAR,
            include!(concat!(env!("OUT_DIR"), "/library_trees.rs")),
        )
    })
}

/// The name of the tree of a file of [`EMBEDDED`].
fn tree_name(rel: &str) -> &str {
    rel.strip_suffix(".scala").unwrap_or(rel)
}

/// The texts that have a tree, by the name of the tree.
pub fn library_texts() -> impl Iterator<Item = (&'static str, &'static str)> {
    EMBEDDED.iter().map(|(rel, src)| (tree_name(rel), *src))
}

pub(crate) const STDLIB_INPUT_BASE: usize = 10_000;

struct ParsedLib {
    csts: Vec<CstNode>,
    ifaces: Vec<ModuleInterface>,
    all_symbols: BTreeSet<String>,
}

fn parsed_lib() -> Result<&'static ParsedLib, String> {
    static PARSED: OnceLock<Result<ParsedLib, String>> = OnceLock::new();
    PARSED
        .get_or_init(|| {
            let mut ifaces = Vec::with_capacity(EMBEDDED.len());
            let mut all_symbols = BTreeSet::new();
            let mut csts = Vec::with_capacity(EMBEDDED.len());
            for (i, (rel, src)) in EMBEDDED.iter().enumerate() {
                let mut cst = library_trees()
                    .read_or_parse(tree_name(rel), src, &mut parse_tree)
                    .map_err(|e| format!("stdlib {rel}: {e}"))?;
                crate::comprehensions::rewrite(&mut cst);
                let mut iface =
                    crate::lower::collect_interface(Path::new(rel), &cst, STDLIB_INPUT_BASE + i)
                        .map_err(|e| format!("stdlib {rel}: {e}"))?;
                add_stdlib_aliases(&mut iface);
                for m in &iface.modules {
                    for n in &m.names {
                        if !n.name.starts_with('%') {
                            all_symbols.insert(n.symbol.clone());
                        }
                    }
                }
                ifaces.push(iface);
                csts.push(cst);
            }
            Ok(ParsedLib {
                csts,
                ifaces,
                all_symbols,
            })
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Expose standard Scala re-exports (`Left`/`Right` in `scala` and `scala.util`,
/// `Success`/`Failure` in `scala.util`, and `List` in `scala`).
fn add_stdlib_aliases(iface: &mut ModuleInterface) {
    let mut extras: BTreeMap<ModulePath, Vec<ExportedName>> = BTreeMap::new();
    for m in &iface.modules {
        if m.path == ModulePath::from_dotted("scala.Either") {
            for n in &m.names {
                if matches!(n.name.as_str(), "Left" | "Right") {
                    extras
                        .entry(ModulePath::from_dotted("scala"))
                        .or_default()
                        .push(n.clone());
                    extras
                        .entry(ModulePath::from_dotted("scala.util"))
                        .or_default()
                        .push(n.clone());
                }
            }
        } else if m.path == ModulePath::from_dotted("scala.util.Try") {
            for n in &m.names {
                if matches!(n.name.as_str(), "Success" | "Failure") {
                    extras
                        .entry(ModulePath::from_dotted("scala.util"))
                        .or_default()
                        .push(n.clone());
                }
            }
        } else if m.path == ModulePath::from_dotted("scala") {
            for n in &m.names {
                let other = match n.name.as_str() {
                    "BigInt" => "scala.math",
                    "Range" | "Vector" => "scala.collection.immutable",
                    _ => continue,
                };
                extras
                    .entry(ModulePath::from_dotted(other))
                    .or_default()
                    .push(n.clone());
            }
        } else if m.path == ModulePath::from_dotted("scala.collection.immutable") {
            for n in &m.names {
                if matches!(n.name.as_str(), "List" | "Map" | "Set") {
                    extras
                        .entry(ModulePath::from_dotted("scala"))
                        .or_default()
                        .push(n.clone());
                }
            }
        } else if m.path == ModulePath::from_dotted("scala.collection.immutable.Map") {
            extras
                .entry(ModulePath::from_dotted("scala.Map"))
                .or_default()
                .extend(m.names.iter().cloned());
        } else if m.path == ModulePath::from_dotted("scala.collection.immutable.Set") {
            extras
                .entry(ModulePath::from_dotted("scala.Set"))
                .or_default()
                .extend(m.names.iter().cloned());
        } else if m.path == ModulePath::from_dotted("scala.collection") {
            for n in &m.names {
                if matches!(n.name.as_str(), "Iterator" | "Iterable") {
                    extras
                        .entry(ModulePath::from_dotted("scala"))
                        .or_default()
                        .push(n.clone());
                }
            }
        }
    }
    for (p, ns) in extras {
        if let Some(existing) = iface.modules.iter_mut().find(|m| m.path == p) {
            existing.names.extend(ns);
        } else {
            iface.modules.push(ModuleEntry::new(p, ns));
        }
    }
}

/// The syntax trees of [`EMBEDDED`], in its order.
pub(crate) fn library_csts() -> Option<&'static [CstNode]> {
    parsed_lib().ok().map(|lib| &lib.csts[..])
}

fn hidden_target_symbol(n: &ExportedName) -> Option<&str> {
    if let Some(rest) = n.name.strip_prefix("%sig:") {
        Some(rest)
    } else if let Some(rest) = n.name.strip_prefix("%val:") {
        Some(rest)
    } else if let Some(rest) = n.name.strip_prefix("%vis:") {
        Some(rest)
    } else if let Some(rest) = n.name.strip_prefix("%class:") {
        Some(rest)
    } else if n.name.starts_with("%lists:") {
        Some(n.symbol.as_str())
    } else {
        None
    }
}

/// Merge user `NameEnv` with embedded standard library interfaces, giving user-defined
/// symbols and modules strict precedence (ADR 0072 `I2`).
pub fn merge_env(user_env: &NameEnv) -> NameEnv {
    let Ok(lib) = parsed_lib() else {
        return user_env.clone();
    };
    let mut user_names: BTreeSet<(ModulePath, String)> = BTreeSet::new();
    let mut user_symbols: BTreeSet<String> = BTreeSet::new();
    let mut ifaces: Vec<ModuleInterface> = Vec::new();
    let mut user_mods = Vec::new();
    for (path, entry) in &user_env.modules {
        for n in &entry.names {
            if !n.name.starts_with('%') {
                user_names.insert((path.clone(), n.name.clone()));
                user_symbols.insert(n.symbol.clone());
            }
        }
        user_mods.push(entry.clone());
    }
    ifaces.push(ModuleInterface {
        input_index: 0,
        modules: user_mods,
    });
    for iface in &lib.ifaces {
        let mut filtered_mods = Vec::new();
        for m in &iface.modules {
            let mut filtered_names = Vec::new();
            for n in &m.names {
                if let Some(target_sym) = hidden_target_symbol(n) {
                    if user_symbols.contains(target_sym) {
                        continue;
                    }
                } else if !n.name.starts_with('%')
                    && user_names.contains(&(m.path.clone(), n.name.clone()))
                {
                    continue;
                }
                filtered_names.push(n.clone());
            }
            if !filtered_names.is_empty() {
                filtered_mods.push(ModuleEntry::new(m.path.clone(), filtered_names));
            }
        }
        if !filtered_mods.is_empty() {
            ifaces.push(ModuleInterface {
                input_index: iface.input_index,
                modules: filtered_mods,
            });
        }
    }
    NameEnv {
        inference: user_env.inference.clone(),
        ..NameEnv::from_interfaces(&ifaces)
    }
}

fn compile_all_embedded(env: &NameEnv) -> Result<Vec<FrontendCoreModule>, String> {
    let env = &NameEnv {
        inference: Arc::new(crate::typeck::infer::infer_library(env)),
        ..env.clone()
    };
    let mut out = Vec::with_capacity(EMBEDDED.len());
    for (i, ((rel, _), cst)) in EMBEDDED.iter().zip(&parsed_lib()?.csts).enumerate() {
        let m = compile_source(Path::new(rel), cst, STDLIB_INPUT_BASE + i, false, env)
            .map_err(|e| format!("stdlib {rel}: {e}"))?;
        out.push(m);
    }
    Ok(out)
}

fn default_compiled_stdlib() -> Result<&'static Vec<FrontendCoreModule>, String> {
    static COMPILED: OnceLock<Result<Vec<FrontendCoreModule>, String>> = OnceLock::new();
    COMPILED
        .get_or_init(|| {
            let env = merge_env(&NameEnv::default());
            compile_all_embedded(&env)
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn has_user_override(user_env: &NameEnv) -> bool {
    let Ok(lib) = parsed_lib() else {
        return false;
    };
    user_env.modules.values().any(|m| {
        m.names
            .iter()
            .any(|n| !n.name.starts_with('%') && lib.all_symbols.contains(&n.symbol))
    })
}

fn collect_expr_refs(e: &FrontendExpr, fn_refs: &mut Vec<String>, ctor_refs: &mut Vec<String>) {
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
            FrontendExpr::Let { value, body, .. } => {
                stack.push(value);
                stack.push(body);
            }
            FrontendExpr::LetThunk { value, body, .. } => {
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
            | FrontendExpr::Assume { body: inner, .. }
            | FrontendExpr::Throw(inner) => stack.push(inner),
            FrontendExpr::Join { body, cont, .. } => {
                stack.push(body);
                stack.push(cont);
            }
            FrontendExpr::Jump { args, .. }
            | FrontendExpr::Prim { args, .. }
            | FrontendExpr::BuiltinCall { args, .. }
            | FrontendExpr::HostCall { args, .. } => {
                for a in args {
                    stack.push(a);
                }
            }
            FrontendExpr::Perform { eff, op, args, .. } => {
                if eff.is_none()
                    && let Some(base) = op
                        .strip_suffix(crate::classes::VAL_GET_OP_SUFFIX)
                        .or_else(|| op.strip_suffix(crate::classes::VAL_SET_OP_SUFFIX))
                {
                    fn_refs.push(format!("{base}{}", crate::classes::VAL_INIT_SUFFIX));
                }
                for a in args {
                    stack.push(a);
                }
            }
            FrontendExpr::MakeCon {
                ctor_name, fields, ..
            } => {
                ctor_refs.push(ctor_name.clone());
                for f in fields {
                    stack.push(f);
                }
            }
            FrontendExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                stack.push(scrutinee);
                for a in alts {
                    ctor_refs.push(a.ctor_name.clone());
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
            FrontendExpr::App { func, args, .. }
            | FrontendExpr::Closure {
                func,
                captures: args,
            } => {
                fn_refs.push(func.clone());
                for a in args {
                    stack.push(a);
                }
            }
            FrontendExpr::CallClosure { closure, args, .. } => {
                stack.push(closure);
                for a in args {
                    stack.push(a);
                }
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
                if let Some((_, rb)) = ret {
                    stack.push(rb);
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

/// Append all embedded standard library functions and constructors reachable from `mods`
/// that are not already defined by user inputs.
pub fn link_reachable_stdlib(
    user_env: &NameEnv,
    mut mods: Vec<FrontendCoreModule>,
) -> Result<Vec<FrontendCoreModule>, String> {
    let mut user_funcs: BTreeSet<String> = BTreeSet::new();
    let mut user_ctors: BTreeSet<String> = BTreeSet::new();
    let mut queue: Vec<String> = Vec::new();
    let mut ctor_needed: BTreeSet<String> = BTreeSet::new();
    for m in &mods {
        for c in &m.ctors {
            user_ctors.insert(c.name.clone());
        }
        for f in &m.funcs {
            user_funcs.insert(f.name.clone());
            let mut frefs = Vec::new();
            let mut crefs = Vec::new();
            collect_expr_refs(&f.body, &mut frefs, &mut crefs);
            queue.extend(frefs);
            ctor_needed.extend(crefs);
        }
    }

    let needs_stdlib = queue
        .iter()
        .any(|s| s.starts_with("scala__") && !user_funcs.contains(s))
        || ctor_needed
            .iter()
            .any(|c| c.starts_with("scala__") && !user_ctors.contains(c));
    if !needs_stdlib {
        return Ok(mods);
    }

    let std_mods_owned;
    let std_mods: &[FrontendCoreModule] = if has_user_override(user_env) {
        let full_env = merge_env(user_env);
        std_mods_owned = compile_all_embedded(&full_env)?;
        &std_mods_owned
    } else {
        default_compiled_stdlib()?
    };

    let mut std_fn_map: BTreeMap<String, FrontendFunc> = BTreeMap::new();
    let mut std_ctor_map: BTreeMap<String, FrontendCtor> = BTreeMap::new();
    for sm in std_mods {
        for c in &sm.ctors {
            if !user_ctors.contains(&c.name) {
                std_ctor_map
                    .entry(c.name.clone())
                    .or_insert_with(|| c.clone());
            }
        }
        for f in &sm.funcs {
            if !user_funcs.contains(&f.name) {
                std_fn_map
                    .entry(f.name.clone())
                    .or_insert_with(|| f.clone());
            }
        }
    }

    let mut seen_funcs: BTreeSet<String> = BTreeSet::new();
    let mut linked_funcs: Vec<FrontendFunc> = Vec::new();
    while let Some(sym) = queue.pop() {
        if user_funcs.contains(&sym) || !seen_funcs.insert(sym.clone()) {
            continue;
        }
        if let Some(f) = std_fn_map.get(&sym) {
            let mut frefs = Vec::new();
            let mut crefs = Vec::new();
            collect_expr_refs(&f.body, &mut frefs, &mut crefs);
            queue.extend(frefs);
            ctor_needed.extend(crefs);
            linked_funcs.push(f.clone());
        }
    }

    let linked_ctors: Vec<FrontendCtor> = ctor_needed
        .into_iter()
        .filter_map(|cn| std_ctor_map.get(&cn).cloned())
        .collect();

    if !linked_funcs.is_empty() || !linked_ctors.is_empty() {
        if let Some(first) = mods.first_mut() {
            first.ctors.extend(linked_ctors);
            first.funcs.extend(linked_funcs);
        } else {
            let mut m = mimoid_lang_common::ir::make_module(
                "scala3",
                mimoid_lang_common::ir::CtorRegistry::new(),
                linked_funcs,
            );
            m.ctors.extend(linked_ctors);
            mods.push(m);
        }
    }
    Ok(mods)
}
